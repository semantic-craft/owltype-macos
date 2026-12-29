//! One-shot rendezvous for a specific dictionary. Never block with the
//! registry locked: the competing query must reach the load lock too.
use super::{lock, JapaneseDictionary, WARMING};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Condvar, LazyLock, Mutex};
use std::time::Duration;

const LIMIT: Duration = Duration::from_secs(5);
pub(super) static WARMED: Condvar = Condvar::new();
static PAUSES: LazyLock<Mutex<HashMap<PathBuf, Loader>>> = LazyLock::new(Mutex::default);

struct Loader {
    started: mpsc::Sender<()>,
    resume: mpsc::Receiver<()>,
}

static QUERIES: LazyLock<Mutex<HashMap<PathBuf, mpsc::Sender<()>>>> = LazyLock::new(Mutex::default);

pub(crate) struct LoadPause {
    path: PathBuf,
    started: mpsc::Receiver<()>,
    resume: mpsc::Sender<()>,
    query: mpsc::Receiver<()>,
}

impl LoadPause {
    pub(crate) fn wait_for_load(&self) {
        self.started
            .recv_timeout(LIMIT)
            .expect("load never started");
    }

    pub(super) fn wait_for_query(&self) {
        self.query
            .recv_timeout(LIMIT)
            .expect("query never missed the cache");
    }

    pub(crate) fn resume(self) {
        self.resume.send(()).expect("loader left before release");
    }
}

impl Drop for LoadPause {
    fn drop(&mut self) {
        lock(&PAUSES).remove(&self.path);
        lock(&QUERIES).remove(&self.path);
    }
}

impl JapaneseDictionary {
    pub(crate) fn pause_next_load(path: &Path) -> LoadPause {
        let (start, started) = mpsc::channel();
        let (resume, release) = mpsc::channel();
        let (miss, query) = mpsc::channel();
        lock(&PAUSES).insert(
            path.to_owned(),
            Loader {
                started: start,
                resume: release,
            },
        );
        lock(&QUERIES).insert(path.to_owned(), miss);
        LoadPause {
            path: path.to_owned(),
            started,
            resume,
            query,
        }
    }

    pub(crate) fn wait_until_warmed(path: &Path) {
        let (warming, _) = WARMED
            .wait_timeout_while(lock(&WARMING), LIMIT, |paths| paths.contains(path))
            .unwrap_or_else(|err| err.into_inner());
        assert!(!warming.contains(path), "warm-up did not finish");
    }
}

pub(super) fn before_read(path: &Path) {
    let loader = lock(&PAUSES).remove(path);
    if let Some(loader) = loader {
        loader.started.send(()).unwrap();
        loader
            .resume
            .recv_timeout(LIMIT)
            .expect("load never released");
    }
}

pub(super) fn before_lock(path: &Path) {
    if !lock(&PAUSES).contains_key(path) {
        if let Some(miss) = lock(&QUERIES).remove(path) {
            let _ = miss.send(());
        }
    }
}
