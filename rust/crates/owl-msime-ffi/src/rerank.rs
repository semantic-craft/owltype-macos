//! Optional neural candidate reranking for the Owltype C ABI.
//!
//! Models load on workers: the keyboard model runs on every key, while the desktop model runs
//! only after a pause. Configuration and the first key never read a model file, and a missing or
//! malformed model leaves the ordinary input session usable.

use std::collections::HashMap;
use std::fs;
use std::io::Read;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, Mutex, OnceLock, Weak};

use msime_engine::host::Session as EngineSession;
use msime_input_runtime::{
    score_settled_rerank_cancellable, Reranker, Runtime, SentenceModel, SettledRerankRequest,
    SettledRerankScore,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

type OwlRuntime = Runtime<EngineSession>;

const MAX_MODEL_BYTES: u64 = 64 * 1024 * 1024;
static MODEL_CACHE: OnceLock<Mutex<HashMap<PathBuf, Weak<LoadedModel>>>> = OnceLock::new();
static NEXT_JOB_TOKEN: AtomicUsize = AtomicUsize::new(1);

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Eq)]
struct ModelSetting {
    #[serde(default)]
    enabled: bool,
    #[serde(default)]
    path: String,
    #[serde(default)]
    source: String,
    #[serde(default)]
    version: String,
    #[serde(default)]
    expected_sha256: String,
}

#[derive(Debug, Default, Deserialize)]
struct RerankConfig {
    #[serde(default)]
    keyboard: ModelSetting,
    #[serde(default)]
    settled: ModelSetting,
}

#[derive(Clone, Debug)]
struct LoadedModel {
    model: Arc<SentenceModel>,
    sha256: String,
    size: u64,
    license: String,
    attribution: String,
}

#[derive(Clone, Debug)]
struct ModelFailure {
    state: &'static str,
    reason: String,
}

impl ModelFailure {
    fn missing(reason: impl Into<String>) -> Self {
        Self {
            state: "missing",
            reason: reason.into(),
        }
    }

    fn oversized(reason: impl Into<String>) -> Self {
        Self {
            state: "oversized",
            reason: reason.into(),
        }
    }

    fn corrupt(reason: impl Into<String>) -> Self {
        Self {
            state: "corrupt",
            reason: reason.into(),
        }
    }

    fn error(reason: impl Into<String>) -> Self {
        Self {
            state: "error",
            reason: reason.into(),
        }
    }
}

struct LoadSlot {
    #[cfg(test)]
    completed: std::sync::Condvar,
    result: Mutex<Option<Result<Arc<LoadedModel>, ModelFailure>>>,
}

impl LoadSlot {
    fn new() -> Self {
        Self {
            #[cfg(test)]
            completed: std::sync::Condvar::new(),
            result: Mutex::new(None),
        }
    }

    fn take(&self) -> Option<Result<Arc<LoadedModel>, ModelFailure>> {
        self.result
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .take()
    }

    fn finish(self: &Arc<Self>, result: Result<Arc<LoadedModel>, ModelFailure>) {
        *self
            .result
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(result);
        #[cfg(test)]
        self.completed.notify_all();
    }
}

#[derive(Clone, Copy)]
enum ModelKind {
    Keyboard,
    Settled,
}

#[derive(Default)]
struct Preference {
    setting: ModelSetting,
    loading: Option<Arc<LoadSlot>>,
    ready: Option<Arc<LoadedModel>>,
    failure: Option<ModelFailure>,
    attached: bool,
}

#[derive(Serialize)]
struct ModelStatus {
    enabled: bool,
    state: &'static str,
    path: Option<String>,
    source: Option<String>,
    version: Option<String>,
    expected_sha256: Option<String>,
    sha256: Option<String>,
    size: Option<u64>,
    license: Option<String>,
    attribution: Option<String>,
    attached: bool,
    error: Option<String>,
}

struct SettledJob {
    #[cfg(test)]
    completed: std::sync::Condvar,
    token: u64,
    presentation_epoch: u64,
    cancelled: Arc<AtomicBool>,
    inner: Mutex<SettledPhase>,
}

enum SettledPhase {
    Running,
    Ready(Box<SettledRerankScore>),
    Done,
    Failed(String),
}

impl SettledJob {
    fn new(token: u64, presentation_epoch: u64) -> Self {
        Self {
            #[cfg(test)]
            completed: std::sync::Condvar::new(),
            token,
            presentation_epoch,
            cancelled: Arc::new(AtomicBool::new(false)),
            inner: Mutex::new(SettledPhase::Running),
        }
    }

    fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }

    fn score(&self, request: SettledRerankRequest) {
        let result = catch_unwind(AssertUnwindSafe(|| {
            score_settled_rerank_cancellable(request, &|| self.cancelled.load(Ordering::Acquire))
        }))
        .map_err(|_| "settled rerank worker panicked".to_owned());
        self.finish(result);
    }

    fn finish_cancelled(&self, request: SettledRerankRequest) {
        let result = catch_unwind(AssertUnwindSafe(|| {
            score_settled_rerank_cancellable(request, &|| true)
        }))
        .map_err(|_| "settled rerank worker panicked".to_owned());
        self.finish(result);
    }

    fn can_retire(&self) -> bool {
        matches!(
            *self.inner.lock().unwrap_or_else(|error| error.into_inner()),
            SettledPhase::Done | SettledPhase::Failed(_)
        )
    }

    #[cfg(test)]
    fn wait_for_completion(&self) {
        let _guard = self.completed.wait_while(self.inner.lock().unwrap(), |phase| {
            matches!(phase, SettledPhase::Running)
        }).unwrap();
    }

    fn take(&self) -> SettledPhase {
        let mut phase = self.inner.lock().unwrap_or_else(|error| error.into_inner());
        // Only completed scores transfer ownership back from the worker.
        if matches!(*phase, SettledPhase::Running) {
            SettledPhase::Running
        } else {
            std::mem::replace(&mut *phase, SettledPhase::Done)
        }
    }

    fn finish(&self, result: Result<SettledRerankScore, String>) {
        let next = match result {
            Ok(score) => SettledPhase::Ready(Box::new(score)),
            Err(reason) => SettledPhase::Failed(reason),
        };
        *self.inner.lock().unwrap_or_else(|error| error.into_inner()) = next;
        #[cfg(test)]
        self.completed.notify_all();
    }
}

struct SettledWorker {
    sender: mpsc::Sender<(Arc<SettledJob>, SettledRerankRequest)>,
    thread: std::thread::JoinHandle<()>,
}

impl SettledWorker {
    fn spawn() -> Result<Self, std::io::Error> {
        let (sender, receiver) = mpsc::channel::<(Arc<SettledJob>, SettledRerankRequest)>();
        let thread = std::thread::Builder::new()
            .name("owltype-settled-rerank".into())
            .spawn(move || {
                while let Ok((job, request)) = receiver.recv() {
                    if job.cancelled.load(Ordering::Acquire) {
                        job.finish_cancelled(request);
                        continue;
                    }
                    job.score(request);
                }
            })?;
        Ok(Self { sender, thread })
    }
}

#[derive(Default)]
pub(super) struct RerankState {
    keyboard: Preference,
    settled: Preference,
    job: Option<Arc<SettledJob>>,
    settled_worker: Option<SettledWorker>,
    suspended: bool,
    presentation_epoch: u64,
}

impl Drop for RerankState {
    fn drop(&mut self) {
        if let Some(job) = self.job.take() {
            job.cancel();
            if let SettledPhase::Ready(score) = job.take() {
                drop(score);
            }
        }
        self.settled_worker = None;
    }
}

impl RerankState {
    pub(super) fn release_idle(&mut self, runtime: &mut OwlRuntime) {
        if let Some(job) = self.job.take() {
            job.cancel();
        }
        if let Some(worker) = self.settled_worker.take() {
            drop(worker.sender);
            let _ = worker.thread.join();
        }
        // Drop the runtime's own model references too. No candidate generation
        // needs to be published when detaching from an empty composition.
        if self.keyboard.attached {
            runtime.set_reranker(None);
        }
        if self.settled.attached {
            runtime.set_settled_reranker(None);
            runtime.set_settled_rerank_enabled(false);
        }
        for preference in [&mut self.keyboard, &mut self.settled] {
            if preference.ready.is_some() || preference.loading.is_some() {
                preference.ready = None;
                preference.loading = None;
                preference.attached = false;
                self.suspended = true;
            }
        }
    }

    pub(super) fn resume_if_typing(&mut self, runtime: &OwlRuntime) {
        if self.suspended && !runtime.is_idle() {
            self.suspended = false;
            for preference in [&mut self.keyboard, &mut self.settled] {
                if preference.setting.enabled && preference.failure.is_none() {
                    preference.start_loading();
                }
            }
        }
    }

    #[cfg(test)]
    pub(super) fn wait_for_load(&self, model: &str) {
        let preference = match model {
            "keyboard" => &self.keyboard,
            "settled" => &self.settled,
            _ => panic!("unknown model {model}"),
        };
        if let Some(slot) = &preference.loading {
            let _guard = slot.completed.wait_while(slot.result.lock().unwrap(), |v| v.is_none()).unwrap();
        }
    }

    #[cfg(test)]
    pub(super) fn wait_for_job(&self, token: u64) {
        if let Some(job) = self.job.as_ref().filter(|job| job.token == token) {
            job.wait_for_completion();
        }
    }

    pub(super) fn configure(
        &mut self,
        runtime: &mut OwlRuntime,
        input: &str,
    ) -> Result<(), String> {
        let config: RerankConfig = serde_json::from_str(input)
            .map_err(|error| format!("invalid rerank config: {error}"))?;
        let keyboard = validated(config.keyboard)?;
        let settled = validated(config.settled)?;
        self.suspended = false;
        self.invalidate(runtime);
        self.reconfigure(ModelKind::Keyboard, keyboard, runtime)?;
        self.reconfigure(ModelKind::Settled, settled, runtime)?;
        self.apply_pending(runtime)
    }

    pub(super) fn engine_replaced(&mut self, runtime: &mut OwlRuntime) -> Result<(), String> {
        self.keyboard.attached = false;
        self.attach(ModelKind::Keyboard, runtime)
    }

    pub(super) fn status(&mut self, runtime: &mut OwlRuntime) -> Value {
        if let Err(error) = self.apply_pending(runtime) {
            return json!({"ok": false, "error": error});
        }
        json!({
            "ok": true,
            "keyboard": self.preference(ModelKind::Keyboard).status(),
            "settled": self.preference(ModelKind::Settled).status(),
        })
    }

    pub(super) fn apply_pending(&mut self, runtime: &mut OwlRuntime) -> Result<(), String> {
        self.collect(ModelKind::Keyboard);
        self.collect(ModelKind::Settled);
        self.attach(ModelKind::Keyboard, runtime)?;
        self.attach(ModelKind::Settled, runtime)
    }

    pub(super) fn invalidate(&mut self, runtime: &mut OwlRuntime) {
        self.presentation_epoch = self.presentation_epoch.wrapping_add(1);
        let Some(job) = self.job.as_ref() else {
            return;
        };
        job.cancel();
        match job.take() {
            SettledPhase::Running => return,
            SettledPhase::Ready(score) => runtime.discard_settled_rerank(*score),
            SettledPhase::Done | SettledPhase::Failed(_) => {}
        }
        self.job = None;
    }

    pub(super) fn start_settled(&mut self, runtime: &mut OwlRuntime) -> Value {
        if let Err(error) = self.apply_pending(runtime) {
            return json!({"status": "done", "current": false, "moved": false, "error": error});
        }
        self.invalidate_done();
        if let Some(job) = &self.job {
            return json!({"status": "pending", "token": job.token});
        }
        let Some(request) = runtime.begin_settled_rerank() else {
            let moved = runtime.rerank_settled();
            return json!({"status": "done", "current": true, "moved": moved});
        };
        let token = next_job_token();
        let job = Arc::new(SettledJob::new(token, self.presentation_epoch));
        let mut pending = (Arc::clone(&job), request);
        let worker = match self.settled_worker.as_ref() {
            Some(worker) => worker,
            None => match SettledWorker::spawn() {
                Ok(worker) => self.settled_worker.insert(worker),
                Err(_) => {
                    drop(pending);
                    return self
                        .settled_worker_failure(runtime, "cannot start settled rerank worker");
                }
            },
        };
        if let Err(error) = worker.sender.send(pending) {
            pending = error.0;
            self.settled_worker = None;
            let Ok(worker) = SettledWorker::spawn() else {
                drop(pending);
                return self.settled_worker_failure(runtime, "cannot start settled rerank worker");
            };
            let worker = self.settled_worker.insert(worker);
            if let Err(error) = worker.sender.send(pending) {
                drop(error.0);
                self.settled_worker = None;
                return self.settled_worker_failure(runtime, "settled rerank worker exited");
            }
        }
        self.job = Some(job);
        json!({"status": "pending", "token": token})
    }

    pub(super) fn poll_settled(
        &mut self,
        runtime: &mut OwlRuntime,
        token: u64,
        accept: bool,
    ) -> Value {
        if let Err(error) = self.apply_pending(runtime) {
            return json!({"status": "done", "current": false, "moved": false, "error": error});
        }
        let Some(job) = self.job.as_ref().filter(|job| job.token == token) else {
            return json!({"status": "done", "current": false, "moved": false});
        };
        let accept = accept
            && job.presentation_epoch == self.presentation_epoch
            && !job.cancelled.load(Ordering::Acquire);
        if !accept {
            job.cancel();
        }
        match job.take() {
            SettledPhase::Running => {
                json!({"status": "pending", "token": token})
            }
            SettledPhase::Ready(score) => {
                self.job = None;
                if accept {
                    let applied = runtime.apply_settled_rerank(*score);
                    json!({
                        "status": "done",
                        "current": applied.current,
                        "moved": applied.moved,
                    })
                } else {
                    runtime.discard_settled_rerank(*score);
                    json!({"status": "done", "current": false, "moved": false})
                }
            }
            SettledPhase::Done => {
                self.job = None;
                json!({"status": "done", "current": false, "moved": false})
            }
            SettledPhase::Failed(error) => {
                self.job = None;
                json!({"status": "done", "current": false, "moved": false, "error": error})
            }
        }
    }

    fn invalidate_done(&mut self) {
        if self.job.as_deref().is_some_and(SettledJob::can_retire) {
            self.job = None;
        }
    }

    fn reconfigure(
        &mut self,
        kind: ModelKind,
        setting: ModelSetting,
        runtime: &mut OwlRuntime,
    ) -> Result<(), String> {
        detach(kind, runtime)?;
        let preference = self.preference_mut(kind);
        let reload = preference.setting.enabled != setting.enabled
            || preference.setting.path != setting.path
            || preference.setting.expected_sha256 != setting.expected_sha256;
        preference.setting = setting;
        preference.attached = false;

        if !preference.setting.enabled {
            preference.loading = None;
            preference.ready = None;
            preference.failure = None;
            if matches!(kind, ModelKind::Settled) {
                self.settled_worker = None;
            }
            return Ok(());
        }
        if !reload && (preference.loading.is_some() || preference.ready.is_some()) {
            return Ok(());
        }

        preference.start_loading();
        Ok(())
    }

    fn collect(&mut self, kind: ModelKind) {
        let Some(result) = self
            .preference(kind)
            .loading
            .as_ref()
            .and_then(|slot| slot.take())
        else {
            return;
        };
        let preference = self.preference_mut(kind);
        preference.loading = None;
        match result {
            Ok(model) => {
                preference.ready = Some(model);
                preference.failure = None;
            }
            Err(error) => {
                preference.ready = None;
                preference.failure = Some(error);
            }
        }
    }

    fn attach(&mut self, kind: ModelKind, runtime: &mut OwlRuntime) -> Result<(), String> {
        let preference = self.preference(kind);
        if !preference.setting.enabled || preference.attached {
            return Ok(());
        }
        let Some(model) = preference.ready.as_ref() else {
            return Ok(());
        };
        match kind {
            ModelKind::Keyboard => {
                let reranker = Some(Reranker::new(Arc::clone(&model.model)));
                self.invalidate(runtime);
                if runtime.has_composition() || runtime.shows_prediction() {
                    // A pending load can finish just before a click. Keep the displayed
                    // rows and their generation intact until the next candidate refresh.
                    runtime.set_reranker(reranker);
                } else {
                    runtime
                        .set_live_reranker(reranker)
                        .map_err(|error| error.to_string())?;
                }
            }
            ModelKind::Settled => {
                runtime.set_settled_reranker(Some(Reranker::new(Arc::clone(&model.model))));
                runtime.set_settled_rerank_enabled(true);
                if self.settled_worker.is_none() {
                    self.settled_worker = SettledWorker::spawn().ok();
                }
            }
        }
        self.preference_mut(kind).attached = true;
        Ok(())
    }

    fn settled_worker_failure(&mut self, runtime: &mut OwlRuntime, reason: &str) -> Value {
        self.settled.attached = false;
        let error = match self.attach(ModelKind::Settled, runtime) {
            Ok(()) => reason.to_owned(),
            Err(error) => format!("{reason}: {error}"),
        };
        json!({"status": "done", "current": false, "error": error})
    }

    fn preference(&self, kind: ModelKind) -> &Preference {
        match kind {
            ModelKind::Keyboard => &self.keyboard,
            ModelKind::Settled => &self.settled,
        }
    }

    fn preference_mut(&mut self, kind: ModelKind) -> &mut Preference {
        match kind {
            ModelKind::Keyboard => &mut self.keyboard,
            ModelKind::Settled => &mut self.settled,
        }
    }
}

impl Preference {
    fn start_loading(&mut self) {
        self.ready = None;
        self.failure = None;
        let slot = Arc::new(LoadSlot::new());
        self.loading = Some(Arc::clone(&slot));
        let path = PathBuf::from(&self.setting.path);
        let expected = self.setting.expected_sha256.clone();
        if std::thread::Builder::new()
            .name("owltype-rerank-model".into())
            .spawn(move || {
                let result = catch_unwind(AssertUnwindSafe(|| load_shared(&path, &expected)))
                    .unwrap_or_else(|_| Err(ModelFailure::error("rerank model loader panicked")));
                slot.finish(result);
            })
            .is_err()
        {
            self.loading = None;
            self.failure = Some(ModelFailure::error(
                "cannot start rerank model loader worker",
            ));
        }
    }

    fn status(&self) -> ModelStatus {
        let setting = &self.setting;
        let mut status = ModelStatus {
            enabled: setting.enabled,
            state: if !setting.enabled {
                "disabled"
            } else if self.loading.is_some() {
                "loading"
            } else if self.ready.is_some() {
                "ready"
            } else if let Some(failure) = &self.failure {
                failure.state
            } else {
                "idle"
            },
            path: nonempty(&setting.path),
            source: nonempty(&setting.source),
            version: nonempty(&setting.version),
            expected_sha256: nonempty(&setting.expected_sha256),
            sha256: None,
            size: None,
            license: None,
            attribution: None,
            attached: self.attached,
            error: self.failure.as_ref().map(|failure| failure.reason.clone()),
        };
        if let Some(model) = &self.ready {
            status.sha256 = Some(model.sha256.clone());
            status.size = Some(model.size);
            status.license = nonempty(&model.license);
            status.attribution = nonempty(&model.attribution);
        }
        status
    }
}

fn detach(kind: ModelKind, runtime: &mut OwlRuntime) -> Result<(), String> {
    match kind {
        ModelKind::Keyboard => {
            if runtime.has_reranker() {
                runtime
                    .set_live_reranker(None)
                    .map_err(|error| error.to_string())?;
            }
        }
        ModelKind::Settled => {
            runtime.set_settled_reranker(None);
            runtime.set_settled_rerank_enabled(false);
        }
    }
    Ok(())
}

fn validated(mut setting: ModelSetting) -> Result<ModelSetting, String> {
    if !setting.enabled {
        return Ok(setting);
    }
    if setting.path.trim().is_empty() {
        return Err("enabled rerank model requires a path".to_owned());
    }
    if !Path::new(&setting.path).is_absolute() {
        return Err(format!(
            "rerank model path must be absolute: {}",
            setting.path
        ));
    }
    setting.expected_sha256 = setting.expected_sha256.trim().to_ascii_lowercase();
    if !setting.expected_sha256.is_empty()
        && (setting.expected_sha256.len() != 64
            || !setting
                .expected_sha256
                .bytes()
                .all(|byte| byte.is_ascii_hexdigit()))
    {
        return Err("expected_sha256 must be 64 hexadecimal characters".to_owned());
    }
    Ok(setting)
}

fn nonempty(value: &str) -> Option<String> {
    (!value.trim().is_empty()).then(|| value.to_owned())
}

fn load_shared(path: &Path, expected_sha256: &str) -> Result<Arc<LoadedModel>, ModelFailure> {
    let cache = MODEL_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let mut cache = cache.lock().unwrap_or_else(|error| error.into_inner());
    cache.retain(|_, weak| weak.strong_count() != 0);
    if let Some(model) = cache.get(path).and_then(Weak::upgrade) {
        if expected_sha256.is_empty() || model.sha256 == expected_sha256 {
            return Ok(model);
        }
    }
    let model = Arc::new(load_model(path, expected_sha256)?);
    cache.insert(path.to_path_buf(), Arc::downgrade(&model));
    Ok(model)
}

fn load_model(path: &Path, expected_sha256: &str) -> Result<LoadedModel, ModelFailure> {
    let parent = path
        .parent()
        .ok_or_else(|| ModelFailure::error("rerank model path has no parent directory"))?;
    msime_path_trust::reject_symlinked_components(parent)
        .map_err(|error| ModelFailure::error(format!("unsafe model path: {error}")))?;
    let metadata = fs::symlink_metadata(path).map_err(|error| {
        if error.kind() == std::io::ErrorKind::NotFound {
            ModelFailure::missing(format!("model is missing at {}: {error}", path.display()))
        } else {
            ModelFailure::error(format!("cannot inspect {}: {error}", path.display()))
        }
    })?;
    if metadata.file_type().is_symlink() {
        return Err(ModelFailure::error("model file must not be a symlink"));
    }
    if !metadata.file_type().is_file() {
        return Err(ModelFailure::error("model path is not a regular file"));
    }
    if metadata.len() > MAX_MODEL_BYTES {
        return Err(ModelFailure::oversized(format!(
            "model is {} bytes; maximum is {MAX_MODEL_BYTES}",
            metadata.len()
        )));
    }
    let mut file = fs::File::open(path)
        .map_err(|error| ModelFailure::error(format!("cannot open {}: {error}", path.display())))?;
    let mut bytes = Vec::with_capacity(metadata.len() as usize);
    file.by_ref()
        .take(MAX_MODEL_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|error| ModelFailure::error(format!("cannot read {}: {error}", path.display())))?;
    if bytes.len() as u64 > MAX_MODEL_BYTES {
        return Err(ModelFailure::oversized(format!(
            "model grew past {MAX_MODEL_BYTES} bytes while being read"
        )));
    }
    let digest = Sha256::digest(&bytes)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    if !expected_sha256.is_empty() && digest != expected_sha256 {
        return Err(ModelFailure::corrupt(format!(
            "model digest {digest} does not match expected {expected_sha256}"
        )));
    }
    let model = SentenceModel::load(&bytes)
        .map_err(|error| ModelFailure::corrupt(format!("cannot parse model: {error}")))?;
    let license = model.license().to_owned();
    let attribution = model.attribution().to_owned();
    Ok(LoadedModel {
        model: Arc::new(model),
        sha256: digest,
        size: bytes.len() as u64,
        license,
        attribution,
    })
}

fn next_job_token() -> u64 {
    loop {
        let token = NEXT_JOB_TOKEN.fetch_add(1, Ordering::Relaxed) as u64;
        if token != 0 {
            return token;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_bad_oversized_and_symlink_models_are_classified() {
        let root = tempfile::Builder::new()
            .prefix("owl-rerank-model-test-")
            .tempdir_in("/private/tmp")
            .unwrap();
        let missing = load_model(&root.path().join("missing.safetensors"), "");
        assert_eq!(missing.unwrap_err().state, "missing");

        let bad = root.path().join("bad.safetensors");
        fs::write(&bad, b"not a model").unwrap();
        assert_eq!(load_model(&bad, "").unwrap_err().state, "corrupt");

        let oversized = root.path().join("oversized.safetensors");
        let file = fs::File::create(&oversized).unwrap();
        file.set_len(MAX_MODEL_BYTES + 1).unwrap();
        assert_eq!(load_model(&oversized, "").unwrap_err().state, "oversized");

        #[cfg(unix)]
        {
            let link = root.path().join("link.safetensors");
            std::os::unix::fs::symlink(&bad, &link).unwrap();
            assert!(load_model(&link, "").is_err());
        }
    }

    #[test]
    fn the_pinned_model_reports_its_provenance_when_available() {
        let Some(directory) = std::env::var_os("MSIME_NEURAL_MODEL_DIR").map(PathBuf::from) else {
            eprintln!("skipping: MSIME_NEURAL_MODEL_DIR is not set");
            return;
        };
        let path = directory.join("sentence-model.safetensors");
        if !path.is_file() {
            eprintln!("skipping: {} is absent", path.display());
            return;
        }
        let model = load_model(
            &path,
            "86ac529510cb3b4968a5e6ade83ec8080f5b34a0a681e75c362accbbd387d1c1",
        )
        .unwrap();
        assert_eq!(model.size, 4_486_280);
        assert_eq!(model.license, "Apache-2.0");
        assert!(model.attribution.contains("LCCC"));
    }

    #[test]
    fn settled_job_stops_on_foreground_invalidation_without_losing_its_model() {
        use crate::ffi_tests::support::{
            build_minimal_test_pinyin_db, call_action, create_with_explicit_roots,
        };
        use crate::{owl_msime_session_destroy, sessions::with_session};
        use msime_input_runtime::CandidateScorer;
        use rusqlite::Connection;

        struct Scorer(Arc<AtomicUsize>);
        impl CandidateScorer for Scorer {
            fn context_length(&self) -> usize {
                32
            }
            fn log_probabilities(&mut self, _: &str, candidates: &[&str]) -> Vec<f32> {
                self.0.fetch_add(candidates.len(), Ordering::Relaxed);
                (0..candidates.len()).map(|index| -(index as f32)).collect()
            }
        }

        let root = tempfile::tempdir().unwrap();
        let pinyin = root.path().join("pinyin.db");
        build_minimal_test_pinyin_db(&pinyin);
        Connection::open(&pinyin)
            .unwrap()
            .execute("DELETE FROM tbl_2_n", [])
            .unwrap();
        let (handle, error) = create_with_explicit_roots(
            &pinyin,
            &root.path().join("resources"),
            &root.path().join("user"),
            &root.path().join("cache"),
            &root.path().join("dictionaries"),
        );
        assert!(error.is_none(), "{error:?}");
        for ch in "nihao".chars() {
            assert!(call_action(handle, &format!(r#"{{"op":"insert","ch":"{ch}"}}"#)).ok);
        }

        // Hold a request before scoring to control the race without wall-clock sleeps.
        let evaluations = Arc::new(AtomicUsize::new(0));
        let (job, request) = with_session(handle, |session| {
            session
                .runtime
                .set_settled_candidate_scorer(Some(Box::new(Scorer(Arc::clone(&evaluations)))));
            let request = session.runtime.begin_settled_rerank().unwrap();
            let job = Arc::new(SettledJob::new(1, session.rerank.presentation_epoch));
            session.rerank.job = Some(Arc::clone(&job));
            (job, request)
        })
        .unwrap();
        assert!(call_action(handle, r#"{"op":"peek_candidates","start":0,"count":1}"#).ok);
        assert!(!job.cancelled.load(Ordering::Acquire));
        assert!(call_action(handle, r#"{"op":"insert","ch":"a"}"#).ok);
        assert!(job.cancelled.load(Ordering::Acquire));
        with_session(handle, |session| {
            assert_eq!(session.start_settled_rerank()["token"], 1);
            job.score(request);
            assert_eq!(evaluations.load(Ordering::Relaxed), 0);
            let discarded = session.poll_settled_rerank(1, true);
            assert_eq!(discarded["current"], false);
            assert_eq!(discarded["moved"], false);

            // The next job needs the returned runtime model, not a preference-based reload.
            assert!(session.handle_action_json(r#"{"op":"backspace"}"#).ok);
            let request = session.runtime.begin_settled_rerank().unwrap();
            let applied = session
                .runtime
                .apply_settled_rerank(msime_input_runtime::score_settled_rerank(request));
            assert!(applied.current);
            assert!(evaluations.load(Ordering::Relaxed) >= 2);
        })
        .unwrap();
        owl_msime_session_destroy(handle);
    }

    #[test]
    fn settled_model_is_reattached_after_worker_launch_failure() {
        use crate::ffi_tests::support::{
            build_minimal_test_pinyin_db, call_action, configure_rerank, create_with_explicit_roots,
            rerank_status, start_settled_rerank, wait_for_rerank_state, wait_for_settled_job,
        };
        use crate::{owl_msime_session_destroy, sessions::with_session};
        use rusqlite::Connection;
        use tempfile::TempDir;

        let Some(directory) = std::env::var_os("MSIME_NEURAL_MODEL_DIR").map(PathBuf::from) else {
            eprintln!("skipping: MSIME_NEURAL_MODEL_DIR is not set");
            return;
        };
        let desktop = directory.join("sentence-model-desktop.safetensors");
        if !desktop.is_file() {
            eprintln!("skipping: desktop sentence model is absent from {directory:?}");
            return;
        }

        let tmp = TempDir::new().unwrap();
        let pinyin = tmp.path().join("test-pinyin.db");
        build_minimal_test_pinyin_db(&pinyin);
        Connection::open(&pinyin)
            .unwrap()
            .execute("DELETE FROM tbl_2_n", [])
            .unwrap();
        let resources = tmp.path().join("resources");
        let user = tmp.path().join("user");
        let cache = tmp.path().join("cache");
        let dictionaries = tmp.path().join("dictionaries");
        let (session, error) =
            create_with_explicit_roots(&pinyin, &resources, &user, &cache, &dictionaries);
        assert!(error.is_none(), "{error:?}");
        assert!(!session.is_null());
        let config = json!({
            "keyboard": {"enabled": false},
            "settled": {
                "enabled": true,
                "path": desktop.to_string_lossy(),
                "expected_sha256": "0a6ecba69bf1d39c7eb49549c716477dd6c03fdf05757773e1f50435262fb469"
            }
        });
        let configured = configure_rerank(session, &config.to_string());
        assert_eq!(configured["ok"], true, "{configured}");
        wait_for_rerank_state(session, "settled", "ready");

        // Simulate begin_settled_rerank taking the model while worker creation then fails.
        with_session(session, |session| {
            session.runtime.set_settled_reranker(None);
            let failure = session
                .rerank
                .settled_worker_failure(&mut session.runtime, "cannot start settled rerank worker");
            assert_eq!(failure["status"], "done");
            assert_eq!(failure["current"], false);
            assert_eq!(failure["error"], "cannot start settled rerank worker");
        })
        .unwrap();
        assert_eq!(rerank_status(session)["settled"]["attached"], true);

        for ch in ["n", "i", "h", "a", "o"] {
            assert!(call_action(session, &format!(r#"{{"op":"insert","ch":"{ch}"}}"#)).ok);
        }
        let started = start_settled_rerank(session);
        assert_eq!(started["status"], "pending", "{started}");
        let token = started["token"].as_u64().unwrap();
        let discarded = wait_for_settled_job(session, token, false);
        assert_eq!(discarded["current"], false);
        owl_msime_session_destroy(session);
    }

    #[test]
    fn persistent_settled_worker_reuses_one_thread_across_jobs() {
        use crate::ffi_tests::support::{
            build_minimal_test_pinyin_db, call_action, create_with_explicit_roots,
            start_settled_rerank, wait_for_settled_job,
        };
        use crate::{owl_msime_session_destroy, sessions::with_session};
        use msime_input_runtime::CandidateScorer;
        use rusqlite::Connection;
        use std::thread::ThreadId;

        struct RecordingScorer(Arc<Mutex<Vec<ThreadId>>>);
        impl CandidateScorer for RecordingScorer {
            fn context_length(&self) -> usize {
                32
            }
            fn log_probabilities(&mut self, _: &str, candidates: &[&str]) -> Vec<f32> {
                self.0
                    .lock()
                    .unwrap()
                    .push(std::thread::current().id());
                (0..candidates.len()).map(|i| -(i as f32)).collect()
            }
        }

        let root = tempfile::tempdir().unwrap();
        let pinyin = root.path().join("pinyin.db");
        build_minimal_test_pinyin_db(&pinyin);
        Connection::open(&pinyin)
            .unwrap()
            .execute("DELETE FROM tbl_2_n", [])
            .unwrap();
        let (handle, error) = create_with_explicit_roots(
            &pinyin,
            &root.path().join("resources"),
            &root.path().join("user"),
            &root.path().join("cache"),
            &root.path().join("dictionaries"),
        );
        assert!(error.is_none(), "{error:?}");
        let threads = Arc::new(Mutex::new(Vec::new()));
        with_session(handle, |session| {
            session
                .runtime
                .set_settled_candidate_scorer(Some(Box::new(RecordingScorer(Arc::clone(
                    &threads,
                )))));
        })
        .unwrap();

        for _ in 0..3 {
            for ch in "nihao".chars() {
                assert!(call_action(handle, &format!(r#"{{"op":"insert","ch":"{ch}"}}"#)).ok);
            }
            let started = start_settled_rerank(handle);
            assert_eq!(started["status"], "pending", "{started}");
            let token = started["token"].as_u64().unwrap();
            let done = wait_for_settled_job(handle, token, true);
            assert_eq!(done["status"], "done");
            assert_eq!(done["current"], true);
            assert!(call_action(handle, r#"{"op":"clear"}"#).ok);
        }

        let seen = threads.lock().unwrap().clone();
        assert_eq!(seen.len(), 3, "expected 3 settled jobs, saw {seen:?}");
        assert!(
            seen.iter().all(|id| *id == seen[0]),
            "persistent worker must reuse one thread across jobs: {seen:?}"
        );
        owl_msime_session_destroy(handle);
    }
}

#[cfg(test)]
#[path = "ffi_tests/idle_memory.rs"]
mod idle_memory;
