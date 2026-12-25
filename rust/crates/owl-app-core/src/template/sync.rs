//! Deterministic LWW + tombstone synchronization for Owltype Quick Snippets.
//! Pure merge logic with explicit clock injection (zero `SystemTime::now()`),
//! strict module DAG (never imports `transaction.rs`), and machine-local `exposedToAgents`.

use super::library::{
    decode_id, decode_optional_id, encoded, same, valid_id, validate, AutomaticConflictTracker,
    Entry, Invocation, Library,
};
use crate::storage::host::{
    checkpoint, decode, effect, hash, locked, next_uuid_v4, read, write, Host, Result,
};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};

pub const FORMAT_VERSION: u32 = 1;
pub const TOMBSTONE_TTL_MS: u64 = 90 * 24 * 60 * 60 * 1000;

const LIBRARY_FILE: &str = "owl_templates.json";
const STATE_FILE: &str = "owl_template_sync_state.json";
const STATE_REBUILT_WARNING: &str = "本地同步状态已自动重建";

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncEntryMeta {
    pub updated_at_ms: u64,
    #[serde(deserialize_with = "decode_id")]
    pub updated_by_device_id: String,
    pub content_hash: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncTombstoneMeta {
    pub deleted_at_ms: u64,
    #[serde(deserialize_with = "decode_id")]
    pub deleted_by_device_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncState {
    pub format_version: u32,
    #[serde(deserialize_with = "decode_id")]
    pub device_id: String,
    #[serde(default)]
    pub entries: BTreeMap<String, SyncEntryMeta>,
    #[serde(default)]
    pub tombstones: BTreeMap<String, SyncTombstoneMeta>,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplicaEntry {
    pub entry: Entry,
    pub updated_at_ms: u64,
    #[serde(deserialize_with = "decode_id")]
    pub updated_by_device_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplicaTombstone {
    #[serde(deserialize_with = "decode_id")]
    pub id: String,
    pub deleted_at_ms: u64,
    #[serde(deserialize_with = "decode_id")]
    pub deleted_by_device_id: String,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplicaEnvelope {
    pub format_version: u32,
    #[serde(deserialize_with = "decode_id")]
    pub device_id: String,
    pub device_name: String,
    pub exported_at_ms: u64,
    #[serde(default)]
    pub entries: Vec<ReplicaEntry>,
    #[serde(default)]
    pub tombstones: Vec<ReplicaTombstone>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteReplicaInput {
    pub file_name: String,
    #[serde(default)]
    pub raw_json: Option<String>,
    #[serde(default)]
    pub read_error: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncSummary {
    pub remote_replicas_read: usize,
    pub remote_replicas_skipped: usize,
    pub added_count: usize,
    pub updated_count: usize,
    pub deleted_count: usize,
    pub deduplicated_count: usize,
    pub trigger_conflicts_demoted: usize,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncMergeInput {
    pub local_library: Library,
    #[serde(default)]
    pub local_state: Option<SyncState>,
    #[serde(default)]
    pub local_library_mtime_ms: Option<u64>,
    #[serde(deserialize_with = "decode_id")]
    pub device_id: String,
    pub device_name: String,
    pub now_ms: u64,
    #[serde(default)]
    pub own_replica_raw: Option<String>,
    #[serde(default)]
    pub remote_replicas: Vec<RemoteReplicaInput>,
    #[serde(default)]
    pub evicted_placeholder_count: usize,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncMergeOutput {
    pub device_id: String,
    pub merged_library: Library,
    pub next_state: SyncState,
    pub local_library_changed: bool,
    pub local_state_changed: bool,
    pub replica_should_write: bool,
    pub replica_file_name: String,
    pub replica_json: String,
    pub summary: SyncSummary,
    pub warnings: Vec<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReconcileStorageArgs {
    #[serde(default, deserialize_with = "decode_optional_id")]
    device_id: Option<String>,
    #[serde(default)]
    device_name: String,
    now_ms: u64,
    #[serde(default)]
    local_library_mtime_ms: Option<u64>,
    #[serde(default)]
    replicas: Vec<RemoteReplicaInput>,
    #[serde(default)]
    evicted_placeholder_count: usize,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SemanticReplicaPayload<'a> {
    format_version: u32,
    entries: &'a [ReplicaEntry],
    tombstones: &'a [ReplicaTombstone],
}

#[derive(Clone, PartialEq)]
enum Phase1Candidate {
    Live {
        entry: Box<Entry>,
        updated_at_ms: u64,
        updated_by_device_id: String,
        content_hash: String,
    },
    Tombstone {
        deleted_at_ms: u64,
        deleted_by_device_id: String,
    },
}

impl Phase1Candidate {
    fn version_key(&self) -> (u64, u8, &str, &str) {
        match self {
            Self::Live {
                updated_at_ms,
                updated_by_device_id,
                content_hash,
                ..
            } => (
                *updated_at_ms,
                1,
                updated_by_device_id.as_str(),
                content_hash.as_str(),
            ),
            Self::Tombstone {
                deleted_at_ms,
                deleted_by_device_id,
            } => (*deleted_at_ms, 0, deleted_by_device_id.as_str(), ""),
        }
    }
}

struct LiveWinner {
    entry: Entry,
    updated_at_ms: u64,
    updated_by_device_id: String,
    content_hash: String,
}

fn normalized_entry(entry: &Entry) -> Entry {
    let mut copy = entry.clone();
    copy.id = copy.id.to_uppercase();
    copy.exposed_to_agents = None;
    copy
}

/// SHA-256 hex digest of canonical JSON of `Entry` with uppercase `id` and `exposed_to_agents = None`.
pub fn canonical_entry_hash(entry: &Entry) -> String {
    let normalized = normalized_entry(entry);
    let bytes = serde_json::to_vec(&normalized).unwrap_or_default();
    hash(&bytes)
}

/// SHA-256 hex digest of canonical content fields excluding `id` and `exposed_to_agents`.
pub fn semantic_identity_key(entry: &Entry) -> String {
    let mut normalized = normalized_entry(entry);
    normalized.id.clear();
    let bytes = serde_json::to_vec(&normalized).unwrap_or_default();
    hash(&bytes)
}

fn semantic_replica_digest(entries: &[ReplicaEntry], tombstones: &[ReplicaTombstone]) -> String {
    let payload = SemanticReplicaPayload {
        format_version: FORMAT_VERSION,
        entries,
        tombstones,
    };
    let bytes = serde_json::to_vec(&payload).unwrap_or_default();
    hash(&bytes)
}

fn validate_sync_state(state: &SyncState) -> Result<SyncState> {
    if state.format_version != FORMAT_VERSION || !valid_id(&state.device_id) {
        return Err("invalid_payload".into());
    }
    let mut entries = BTreeMap::new();
    for (id, meta) in &state.entries {
        if !valid_id(id) || !valid_id(&meta.updated_by_device_id) {
            return Err("invalid_payload".into());
        }
        let key = id.to_uppercase();
        if entries
            .insert(
                key,
                SyncEntryMeta {
                    updated_at_ms: meta.updated_at_ms,
                    updated_by_device_id: meta.updated_by_device_id.to_uppercase(),
                    content_hash: meta.content_hash.clone(),
                },
            )
            .is_some()
        {
            return Err("invalid_payload".into());
        }
    }
    let mut tombstones = BTreeMap::new();
    for (id, meta) in &state.tombstones {
        if !valid_id(id) || !valid_id(&meta.deleted_by_device_id) {
            return Err("invalid_payload".into());
        }
        let key = id.to_uppercase();
        if entries.contains_key(&key)
            || tombstones
                .insert(
                    key,
                    SyncTombstoneMeta {
                        deleted_at_ms: meta.deleted_at_ms,
                        deleted_by_device_id: meta.deleted_by_device_id.to_uppercase(),
                    },
                )
                .is_some()
        {
            return Err("invalid_payload".into());
        }
    }
    Ok(SyncState {
        format_version: FORMAT_VERSION,
        device_id: state.device_id.to_uppercase(),
        entries,
        tombstones,
    })
}

fn parse_and_validate_replica(raw: &str, require_clean_exposed: bool) -> Result<ReplicaEnvelope> {
    let mut envelope: ReplicaEnvelope =
        serde_json::from_str(raw).map_err(|_| "invalid_replica".to_string())?;
    if envelope.format_version != FORMAT_VERSION || !valid_id(&envelope.device_id) {
        return Err("invalid_replica".into());
    }
    envelope.device_id = envelope.device_id.to_uppercase();

    let mut seen_entries = BTreeSet::new();
    for re in &mut envelope.entries {
        if require_clean_exposed && re.entry.exposed_to_agents.is_some() {
            return Err("invalid_replica".into());
        }
        if !valid_id(&re.entry.id) || !valid_id(&re.updated_by_device_id) {
            return Err("invalid_replica".into());
        }
        re.entry.id = re.entry.id.to_uppercase();
        re.entry.exposed_to_agents = None;
        re.updated_by_device_id = re.updated_by_device_id.to_uppercase();
        if !seen_entries.insert(re.entry.id.clone()) {
            return Err("invalid_replica".into());
        }
        validate(&Library {
            format_version: FORMAT_VERSION,
            entries: vec![re.entry.clone()],
        })?;
    }

    let mut seen_tombstones = BTreeSet::new();
    for rt in &mut envelope.tombstones {
        if !valid_id(&rt.id) || !valid_id(&rt.deleted_by_device_id) {
            return Err("invalid_replica".into());
        }
        rt.id = rt.id.to_uppercase();
        rt.deleted_by_device_id = rt.deleted_by_device_id.to_uppercase();
        if !seen_tombstones.insert(rt.id.clone()) || seen_entries.contains(&rt.id) {
            return Err("invalid_replica".into());
        }
    }
    Ok(envelope)
}

fn own_replica_semantic_digest(raw: Option<&str>, device_id: &str) -> Option<String> {
    let mut env = parse_and_validate_replica(raw?, true).ok()?;
    if env.device_id != device_id {
        return None;
    }
    env.entries.sort_by(|a, b| a.entry.id.cmp(&b.entry.id));
    env.tombstones.sort_by(|a, b| a.id.cmp(&b.id));
    Some(semantic_replica_digest(&env.entries, &env.tombstones))
}

fn capture_local_diff(
    local_entries_by_id: &BTreeMap<String, Entry>,
    prev_state: Option<&SyncState>,
    local_library_mtime_ms: Option<u64>,
    device_id: &str,
    now_ms: u64,
) -> SyncState {
    match prev_state {
        None => {
            let seed_ts = local_library_mtime_ms
                .map(|m| if now_ms == 0 { 0 } else { m.clamp(1, now_ms) })
                .unwrap_or(now_ms);
            let entries = local_entries_by_id
                .iter()
                .map(|(id, entry)| {
                    (
                        id.clone(),
                        SyncEntryMeta {
                            updated_at_ms: seed_ts,
                            updated_by_device_id: device_id.to_owned(),
                            content_hash: canonical_entry_hash(entry),
                        },
                    )
                })
                .collect();
            SyncState {
                format_version: FORMAT_VERSION,
                device_id: device_id.to_owned(),
                entries,
                tombstones: BTreeMap::new(),
            }
        }
        Some(prev) => {
            let mut state = prev.clone();
            state.device_id = device_id.to_owned();
            for (id, entry) in local_entries_by_id {
                let h = canonical_entry_hash(entry);
                if let Some(meta) = state.entries.get_mut(id) {
                    if meta.content_hash != h {
                        meta.updated_at_ms = now_ms.max(meta.updated_at_ms.saturating_add(1));
                        meta.updated_by_device_id = device_id.to_owned();
                        meta.content_hash = h;
                    }
                } else {
                    let min_ts = state
                        .tombstones
                        .remove(id)
                        .map(|t| t.deleted_at_ms.saturating_add(1))
                        .unwrap_or(0);
                    state.entries.insert(
                        id.clone(),
                        SyncEntryMeta {
                            updated_at_ms: now_ms.max(min_ts),
                            updated_by_device_id: device_id.to_owned(),
                            content_hash: h,
                        },
                    );
                }
            }
            for (id, prev_meta) in &prev.entries {
                if !local_entries_by_id.contains_key(id) {
                    state.entries.remove(id);
                    state.tombstones.insert(
                        id.clone(),
                        SyncTombstoneMeta {
                            deleted_at_ms: now_ms.max(prev_meta.updated_at_ms.saturating_add(1)),
                            deleted_by_device_id: device_id.to_owned(),
                        },
                    );
                }
            }
            state
        }
    }
}

fn insert_candidate(
    map: &mut BTreeMap<String, Phase1Candidate>,
    id: String,
    candidate: Phase1Candidate,
) {
    match map.get(&id) {
        Some(existing) if existing.version_key() >= candidate.version_key() => {}
        _ => {
            map.insert(id, candidate);
        }
    }
}

fn join_phase1(
    left: &BTreeMap<String, Phase1Candidate>,
    right: &BTreeMap<String, Phase1Candidate>,
) -> BTreeMap<String, Phase1Candidate> {
    let mut joined = left.clone();
    for (id, cand) in right {
        insert_candidate(&mut joined, id.clone(), cand.clone());
    }
    joined
}

fn state_to_phase1(
    state: &SyncState,
    entries_by_id: &BTreeMap<String, Entry>,
) -> BTreeMap<String, Phase1Candidate> {
    let mut map = BTreeMap::new();
    for (id, meta) in &state.entries {
        if let Some(entry) = entries_by_id.get(id) {
            insert_candidate(
                &mut map,
                id.clone(),
                Phase1Candidate::Live {
                    entry: Box::new(entry.clone()),
                    updated_at_ms: meta.updated_at_ms,
                    updated_by_device_id: meta.updated_by_device_id.clone(),
                    content_hash: meta.content_hash.clone(),
                },
            );
        }
    }
    for (id, tomb) in &state.tombstones {
        insert_candidate(
            &mut map,
            id.clone(),
            Phase1Candidate::Tombstone {
                deleted_at_ms: tomb.deleted_at_ms,
                deleted_by_device_id: tomb.deleted_by_device_id.clone(),
            },
        );
    }
    map
}

fn replica_to_phase1(replica: &ReplicaEnvelope) -> BTreeMap<String, Phase1Candidate> {
    let mut map = BTreeMap::new();
    for re in &replica.entries {
        insert_candidate(
            &mut map,
            re.entry.id.clone(),
            Phase1Candidate::Live {
                entry: Box::new(re.entry.clone()),
                updated_at_ms: re.updated_at_ms,
                updated_by_device_id: re.updated_by_device_id.clone(),
                content_hash: canonical_entry_hash(&re.entry),
            },
        );
    }
    for rt in &replica.tombstones {
        insert_candidate(
            &mut map,
            rt.id.clone(),
            Phase1Candidate::Tombstone {
                deleted_at_ms: rt.deleted_at_ms,
                deleted_by_device_id: rt.deleted_by_device_id.clone(),
            },
        );
    }
    map
}

fn deduplicate_exact_content(
    winners: &mut BTreeMap<String, Phase1Candidate>,
    summary: &mut SyncSummary,
) -> BTreeMap<String, Vec<String>> {
    let mut by_semantic: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (id, cand) in winners.iter() {
        if let Phase1Candidate::Live { entry, .. } = cand {
            by_semantic
                .entry(semantic_identity_key(entry))
                .or_default()
                .push(id.clone());
        }
    }

    let mut dedup_groups = BTreeMap::new();
    for ids in by_semantic.into_values() {
        if ids.len() < 2 {
            continue;
        }
        let min_id = ids[0].clone();
        let mut best_meta: Option<(u64, String)> = None;
        for id in &ids {
            if let Some(Phase1Candidate::Live {
                updated_at_ms,
                updated_by_device_id,
                ..
            }) = winners.get(id)
            {
                let pair = (*updated_at_ms, updated_by_device_id.clone());
                if best_meta.as_ref().is_none_or(|cur| pair > *cur) {
                    best_meta = Some(pair);
                }
            }
        }
        if let (Some((best_ts, best_dev)), Some(Phase1Candidate::Live {
            updated_at_ms,
            updated_by_device_id,
            ..
        })) = (best_meta, winners.get_mut(&min_id))
        {
            *updated_at_ms = best_ts;
            *updated_by_device_id = best_dev;
        }
        for loser_id in &ids[1..] {
            if let Some(Phase1Candidate::Live {
                updated_at_ms,
                updated_by_device_id,
                ..
            }) = winners.get(loser_id).cloned()
            {
                summary.deduplicated_count += 1;
                winners.insert(
                    loser_id.clone(),
                    Phase1Candidate::Tombstone {
                        deleted_at_ms: updated_at_ms.saturating_add(1),
                        deleted_by_device_id: updated_by_device_id,
                    },
                );
            }
        }
        dedup_groups.insert(min_id, ids);
    }
    dedup_groups
}

fn project_conflicts(
    live_map: &mut BTreeMap<String, LiveWinner>,
    local_entries_by_id: &BTreeMap<String, Entry>,
    summary: &mut SyncSummary,
    warnings: &mut Vec<String>,
) {
    let mut order: Vec<String> = live_map.keys().cloned().collect();
    order.sort_by(|a, b| {
        let wa = &live_map[a];
        let wb = &live_map[b];
        wb.updated_at_ms
            .cmp(&wa.updated_at_ms)
            .then_with(|| wb.updated_by_device_id.cmp(&wa.updated_by_device_id))
            .then_with(|| a.cmp(b))
    });

    let mut tracker = AutomaticConflictTracker::new();
    for id in order {
        let item = live_map.get_mut(&id).unwrap();
        let prev_local = local_entries_by_id.get(&id);
        let already_search_only =
            prev_local.is_some_and(|e| e.invocation_mode == Invocation::SearchOnly);
        match item.entry.invocation_mode {
            Invocation::SearchOnly => {
                item.entry.candidate_aliases.clear();
            }
            Invocation::Candidate => {
                let trig = item.entry.trigger.clone().unwrap_or_default();
                let (ok, dropped) =
                    tracker.try_register_candidate(&trig, &mut item.entry.candidate_aliases);
                if !ok {
                    item.entry.invocation_mode = Invocation::SearchOnly;
                    item.entry.candidate_aliases.clear();
                    if !already_search_only {
                        summary.trigger_conflicts_demoted += 1;
                        warnings.push(format!(
                            "触发词冲突，已将「{}」（{}）降级为仅搜索",
                            item.entry.title, trig
                        ));
                    }
                } else if !dropped.is_empty() {
                    let already_dropped = prev_local.is_some_and(|e| {
                        e.invocation_mode == Invocation::Candidate
                            && e.candidate_aliases == item.entry.candidate_aliases
                    });
                    if !already_dropped {
                        warnings.push(format!(
                            "候选别名冲突，已移除「{}」的冲突别名：{}",
                            item.entry.title,
                            dropped.join("、")
                        ));
                    }
                }
            }
            Invocation::Automatic => {
                let trig = item.entry.trigger.clone().unwrap_or_default();
                let pending = item.entry.review_state.is_some();
                if !tracker.try_register_automatic(&trig, item.entry.expansion_mode, pending) {
                    item.entry.invocation_mode = Invocation::SearchOnly;
                    item.entry.candidate_aliases.clear();
                    if !already_search_only {
                        summary.trigger_conflicts_demoted += 1;
                        warnings.push(format!(
                            "自动触发词冲突，已将「{}」（{}）降级为仅搜索",
                            item.entry.title, trig
                        ));
                    }
                } else {
                    item.entry.candidate_aliases.clear();
                }
            }
        }
        item.content_hash = canonical_entry_hash(&item.entry);
    }
}

fn assemble_merged_library(
    live_map: &BTreeMap<String, LiveWinner>,
    pre_phase2_semantic_keys: &BTreeMap<String, String>,
    raw_tombstones: &BTreeMap<String, SyncTombstoneMeta>,
    dedup_groups: &BTreeMap<String, Vec<String>>,
    local_order: &[String],
    local_entries_by_id: &BTreeMap<String, Entry>,
    local_exposed: &BTreeMap<String, Option<bool>>,
) -> Result<Library> {
    // Preserve local exposedToAgents when a locally-live exposed entry was tombstoned
    // (e.g. Phase 1.5 convergence tombstone from another Mac) and a newly-arrived surviving
    // entry carries the exact same semantic content (§1.3).
    let tombstoned_local_exposed_keys: BTreeSet<String> = local_entries_by_id
        .iter()
        .filter(|(id, _)| {
            local_exposed.get(*id) == Some(&Some(true))
                && !live_map.contains_key(*id)
                && raw_tombstones.contains_key(*id)
        })
        .map(|(_, entry)| semantic_identity_key(entry))
        .collect();

    let mut ordered_ids = Vec::with_capacity(live_map.len());
    let mut placed = BTreeSet::new();
    for id in local_order {
        if live_map.contains_key(id) && placed.insert(id.clone()) {
            ordered_ids.push(id.clone());
        }
    }
    for id in live_map.keys() {
        if placed.insert(id.clone()) {
            ordered_ids.push(id.clone());
        }
    }

    let mut merged_entries = Vec::with_capacity(ordered_ids.len());
    for id in &ordered_ids {
        let mut entry = live_map[id].entry.clone();
        let exposed = if dedup_groups.get(id).is_some_and(|group| {
            group
                .iter()
                .any(|member| local_exposed.get(member) == Some(&Some(true)))
        }) {
            Some(true)
        } else if let Some(&local_value) = local_exposed.get(id) {
            local_value
        } else if pre_phase2_semantic_keys
            .get(id)
            .is_some_and(|key| tombstoned_local_exposed_keys.contains(key))
        {
            Some(true)
        } else {
            None
        };
        entry.exposed_to_agents = exposed;
        merged_entries.push(entry);
    }

    let merged_library = Library {
        format_version: FORMAT_VERSION,
        entries: merged_entries,
    };
    validate(&merged_library)?;
    Ok(merged_library)
}

fn prune_tombstones(
    raw_tombstones: BTreeMap<String, SyncTombstoneMeta>,
    valid_remotes: &[ReplicaEnvelope],
    now_ms: u64,
    incomplete_remote_view: bool,
) -> BTreeMap<String, SyncTombstoneMeta> {
    if incomplete_remote_view {
        return raw_tombstones;
    }
    let mut retained = BTreeMap::new();
    for (id, tomb) in raw_tombstones {
        let expired = now_ms.saturating_sub(tomb.deleted_at_ms) > TOMBSTONE_TTL_MS;
        let blocked_by_remote = expired
            && valid_remotes.iter().any(|remote| {
                remote
                    .entries
                    .iter()
                    .any(|re| re.entry.id == id && re.updated_at_ms <= tomb.deleted_at_ms)
            });
        if !expired || blocked_by_remote {
            retained.insert(id, tomb);
        }
    }
    retained
}

fn build_replica_output(
    device_id: &str,
    device_name: String,
    now_ms: u64,
    own_replica_raw: Option<&str>,
    live_map: BTreeMap<String, LiveWinner>,
    retained_tombstones: &BTreeMap<String, SyncTombstoneMeta>,
) -> Result<(bool, String)> {
    let replica_entries: Vec<ReplicaEntry> = live_map
        .into_values()
        .map(|w| ReplicaEntry {
            entry: normalized_entry(&w.entry),
            updated_at_ms: w.updated_at_ms,
            updated_by_device_id: w.updated_by_device_id,
        })
        .collect();
    let replica_tombstones: Vec<ReplicaTombstone> = retained_tombstones
        .iter()
        .map(|(id, t)| ReplicaTombstone {
            id: id.clone(),
            deleted_at_ms: t.deleted_at_ms,
            deleted_by_device_id: t.deleted_by_device_id.clone(),
        })
        .collect();

    let merged_digest = semantic_replica_digest(&replica_entries, &replica_tombstones);
    let on_disk_digest = own_replica_semantic_digest(own_replica_raw, device_id);
    let replica_should_write = on_disk_digest.as_deref() != Some(merged_digest.as_str());

    let envelope = ReplicaEnvelope {
        format_version: FORMAT_VERSION,
        device_id: device_id.to_owned(),
        device_name,
        exported_at_ms: now_ms,
        entries: replica_entries,
        tombstones: replica_tombstones,
    };
    let mut replica_json =
        serde_json::to_string_pretty(&envelope).map_err(|_| "invalid_payload".to_string())?;
    replica_json.push('\n');
    Ok((replica_should_write, replica_json))
}

pub fn reconcile_in_memory(input: SyncMergeInput) -> Result<SyncMergeOutput> {
    if !valid_id(&input.device_id) {
        return Err("invalid_payload".into());
    }
    validate(&input.local_library)?;
    let device_id = input.device_id.to_uppercase();
    let prev_state = input
        .local_state
        .as_ref()
        .map(validate_sync_state)
        .transpose()?;

    // Step 0: Local diff capture & monotonic clock floor.
    let mut local_exposed = BTreeMap::new();
    let mut local_order = Vec::with_capacity(input.local_library.entries.len());
    let mut local_entries_by_id = BTreeMap::new();
    for entry in &input.local_library.entries {
        let id = entry.id.to_uppercase();
        local_exposed.insert(id.clone(), entry.exposed_to_agents);
        local_order.push(id.clone());
        local_entries_by_id.insert(id, normalized_entry(entry));
    }
    let local_state = capture_local_diff(
        &local_entries_by_id,
        prev_state.as_ref(),
        input.local_library_mtime_ms,
        &device_id,
        input.now_ms,
    );

    // Step 1: Remote replica validation.
    let mut summary = SyncSummary::default();
    let mut warnings = Vec::new();
    let mut valid_remotes = Vec::new();
    for remote in &input.remote_replicas {
        if remote.read_error.is_some() || remote.raw_json.is_none() {
            summary.remote_replicas_skipped += 1;
            warnings.push(format!("已跳过损坏的远端副本：{}", remote.file_name));
            continue;
        }
        match parse_and_validate_replica(remote.raw_json.as_deref().unwrap_or(""), false) {
            Ok(env) => {
                summary.remote_replicas_read += 1;
                valid_remotes.push(env);
            }
            Err(_) => {
                summary.remote_replicas_skipped += 1;
                warnings.push(format!("已跳过损坏的远端副本：{}", remote.file_name));
            }
        }
    }

    // Step 2 (Phase 1): Per-ID LWW + Tombstone Join.
    let mut winners = state_to_phase1(&local_state, &local_entries_by_id);
    for remote in &valid_remotes {
        winners = join_phase1(&winners, &replica_to_phase1(remote));
    }

    // Step 3 (Phase 1.5): Cross-UUID exact-content deduplication.
    let dedup_groups = deduplicate_exact_content(&mut winners, &mut summary);

    // Separate surviving Live winners and winning Tombstones.
    let mut live_map: BTreeMap<String, LiveWinner> = BTreeMap::new();
    let mut raw_tombstones: BTreeMap<String, SyncTombstoneMeta> = BTreeMap::new();
    for (id, cand) in winners {
        match cand {
            Phase1Candidate::Live {
                entry,
                updated_at_ms,
                updated_by_device_id,
                content_hash,
            } => {
                live_map.insert(
                    id,
                    LiveWinner {
                        entry: *entry,
                        updated_at_ms,
                        updated_by_device_id,
                        content_hash,
                    },
                );
            }
            Phase1Candidate::Tombstone {
                deleted_at_ms,
                deleted_by_device_id,
            } => {
                raw_tombstones.insert(
                    id,
                    SyncTombstoneMeta {
                        deleted_at_ms,
                        deleted_by_device_id,
                    },
                );
            }
        }
    }

    let pre_phase2_semantic_keys: BTreeMap<String, String> = live_map
        .iter()
        .map(|(id, w)| (id.clone(), semantic_identity_key(&w.entry)))
        .collect();

    // Step 4 (Phase 2): Deterministic trigger / alias / prefix conflict projection.
    project_conflicts(
        &mut live_map,
        &local_entries_by_id,
        &mut summary,
        &mut warnings,
    );

    let merged_library = assemble_merged_library(
        &live_map,
        &pre_phase2_semantic_keys,
        &raw_tombstones,
        &dedup_groups,
        &local_order,
        &local_entries_by_id,
        &local_exposed,
    )?;

    // Compute diff counts against input local library.
    for (id, winner) in &live_map {
        match local_entries_by_id.get(id) {
            None => summary.added_count += 1,
            Some(local_entry) => {
                if canonical_entry_hash(local_entry) != winner.content_hash {
                    summary.updated_count += 1;
                }
            }
        }
    }
    for id in local_entries_by_id.keys() {
        if !live_map.contains_key(id) {
            summary.deleted_count += 1;
        }
    }

    // Step 5: Safe 90-day tombstone GC (skipped whenever remote visibility is incomplete).
    let incomplete_remote_view =
        input.evicted_placeholder_count > 0 || summary.remote_replicas_skipped > 0;
    let retained_tombstones = prune_tombstones(
        raw_tombstones,
        &valid_remotes,
        input.now_ms,
        incomplete_remote_view,
    );

    // Step 6: Build next_state, ReplicaEnvelope & write-storm digest comparison.
    let next_state = SyncState {
        format_version: FORMAT_VERSION,
        device_id: device_id.clone(),
        entries: live_map
            .iter()
            .map(|(id, w)| {
                (
                    id.clone(),
                    SyncEntryMeta {
                        updated_at_ms: w.updated_at_ms,
                        updated_by_device_id: w.updated_by_device_id.clone(),
                        content_hash: w.content_hash.clone(),
                    },
                )
            })
            .collect(),
        tombstones: retained_tombstones.clone(),
    };

    let (replica_should_write, replica_json) = build_replica_output(
        &device_id,
        input.device_name,
        input.now_ms,
        input.own_replica_raw.as_deref(),
        live_map,
        &retained_tombstones,
    )?;

    let local_library_changed = !same(&merged_library, &input.local_library);
    let local_state_changed = prev_state.as_ref() != Some(&next_state);
    let replica_file_name = format!("{device_id}.json");

    Ok(SyncMergeOutput {
        device_id,
        merged_library,
        next_state,
        local_library_changed,
        local_state_changed,
        replica_should_write,
        replica_file_name,
        replica_json,
        summary,
        warnings,
    })
}

pub fn dispatch_rule(args: Value) -> Result<Value> {
    let input: SyncMergeInput = decode(args)?;
    let output = reconcile_in_memory(input)?;
    Ok(json!(output))
}

pub(crate) fn record_local_mutation_if_present<H: Host>(
    host: &mut H,
    library: &Library,
    now_ms: Option<u64>,
) {
    let Some(now_ms) = now_ms else {
        return;
    };
    let Ok(Some(bytes)) = read(host, STATE_FILE) else {
        return;
    };
    let Ok(parsed) = serde_json::from_slice::<SyncState>(&bytes) else {
        return;
    };
    let Ok(prev_state) = validate_sync_state(&parsed) else {
        return;
    };
    let local_entries_by_id: BTreeMap<String, Entry> = library
        .entries
        .iter()
        .map(|e| (e.id.to_uppercase(), normalized_entry(e)))
        .collect();
    let next_state = capture_local_diff(
        &local_entries_by_id,
        Some(&prev_state),
        None,
        &prev_state.device_id,
        now_ms,
    );
    if next_state != prev_state {
        if let Ok(mut out) = serde_json::to_vec_pretty(&next_state) {
            out.push(b'\n');
            let _ = write(host, STATE_FILE, &out, Some(0o600));
        }
    }
}

fn load_library_for_sync<H: Host>(host: &mut H) -> Result<Library> {
    match read(host, LIBRARY_FILE) {
        Ok(None) => Ok(Library::default()),
        Ok(Some(bytes)) => {
            let library: Library =
                serde_json::from_slice(&bytes).map_err(|_| "library_unavailable".to_string())?;
            validate(&library).map_err(|_| "library_unavailable".to_string())?;
            Ok(library)
        }
        Err(_) => Err("library_unavailable".into()),
    }
}

fn load_state_for_sync<H: Host>(host: &mut H) -> (Option<SyncState>, Option<String>) {
    match read(host, STATE_FILE) {
        Ok(None) => (None, None),
        Ok(Some(bytes)) => match serde_json::from_slice::<SyncState>(&bytes)
            .ok()
            .and_then(|s| validate_sync_state(&s).ok())
        {
            Some(state) => (Some(state), None),
            None => (None, Some(STATE_REBUILT_WARNING.to_owned())),
        },
        Err(_) => (None, Some(STATE_REBUILT_WARNING.to_owned())),
    }
}

pub fn dispatch_storage<H: Host>(host: &mut H, operation: &str, args: Value) -> Result<Value> {
    if operation != "template_sync_reconcile" {
        return Err("unknown_operation".into());
    }
    let req: ReconcileStorageArgs = decode(args)?;
    locked(host, |host| {
        let local_library = load_library_for_sync(host)?;
        let (existing_state, state_warning) = load_state_for_sync(host);
        let device_id = existing_state
            .as_ref()
            .map(|s| s.device_id.clone())
            .or(req.device_id)
            .unwrap_or_else(next_uuid_v4);

        let own_file_name = format!("{device_id}.json");
        let mut own_replica_raw = None;
        let mut remote_replicas = Vec::with_capacity(req.replicas.len());
        for replica in req.replicas {
            if replica.file_name.eq_ignore_ascii_case(&own_file_name) {
                if replica.read_error.is_none() {
                    own_replica_raw = replica.raw_json;
                }
            } else {
                remote_replicas.push(replica);
            }
        }

        let mut output = reconcile_in_memory(SyncMergeInput {
            local_library,
            local_state: existing_state,
            local_library_mtime_ms: req.local_library_mtime_ms,
            device_id,
            device_name: req.device_name,
            now_ms: req.now_ms,
            own_replica_raw,
            remote_replicas,
            evicted_placeholder_count: req.evicted_placeholder_count,
        })?;

        if let Some(warning) = state_warning {
            output.warnings.insert(0, warning);
        }

        if output.local_library_changed {
            let mut bytes = encoded(&output.merged_library)?;
            bytes.push(b'\n');
            checkpoint(host, LIBRARY_FILE, "sync")?;
            write(host, LIBRARY_FILE, &bytes, Some(0o600))?;
            effect(host, "library_committed", json!({}))?;
        }
        if output.local_state_changed {
            let mut bytes = serde_json::to_vec_pretty(&output.next_state)
                .map_err(|_| "invalid_payload".to_string())?;
            bytes.push(b'\n');
            write(host, STATE_FILE, &bytes, Some(0o600))?;
        }

        Ok(json!({
            "deviceId": output.device_id,
            "localLibraryChanged": output.local_library_changed,
            "localStateChanged": output.local_state_changed,
            "replicaShouldWrite": output.replica_should_write,
            "replicaFileName": output.replica_file_name,
            "replicaJson": if output.replica_should_write { Value::String(output.replica_json) } else { Value::Null },
            "summary": output.summary,
            "warnings": output.warnings,
        }))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::template::library::{same, Expansion};

    const DEV_A: &str = "AAAAAAAA-AAAA-4AAA-8AAA-AAAAAAAAAAAA";
    const DEV_B: &str = "BBBBBBBB-BBBB-4BBB-8BBB-BBBBBBBBBBBB";
    const DEV_C: &str = "CCCCCCCC-CCCC-4CCC-8CCC-CCCCCCCCCCCC";

    const ID_1: &str = "11111111-1111-4111-8111-111111111111";
    const ID_2: &str = "22222222-2222-4222-8222-222222222222";
    const ID_3: &str = "33333333-3333-4333-8333-333333333333";
    const ID_4: &str = "44444444-4444-4444-8444-444444444444";

    fn make_entry(
        id: &str,
        title: &str,
        body: &str,
        trigger: Option<&str>,
        invocation: Invocation,
        expansion: Expansion,
    ) -> Entry {
        let mut e = Entry::new(id.to_owned(), title.to_owned(), body.to_owned());
        e.trigger = trigger.map(str::to_owned);
        e.invocation_mode = invocation;
        e.expansion_mode = expansion;
        e
    }

    fn make_replica_json(
        device_id: &str,
        entries: Vec<ReplicaEntry>,
        tombstones: Vec<ReplicaTombstone>,
    ) -> String {
        let env = ReplicaEnvelope {
            format_version: 1,
            device_id: device_id.to_owned(),
            device_name: "TestMac".to_owned(),
            exported_at_ms: 1_700_000_000_000,
            entries,
            tombstones,
        };
        serde_json::to_string_pretty(&env).unwrap()
    }

    fn live_cand(entry: Entry, ts: u64, dev: &str) -> Phase1Candidate {
        let content_hash = canonical_entry_hash(&entry);
        Phase1Candidate::Live {
            entry: Box::new(entry),
            updated_at_ms: ts,
            updated_by_device_id: dev.to_owned(),
            content_hash,
        }
    }

    fn tomb_cand(ts: u64, dev: &str) -> Phase1Candidate {
        Phase1Candidate::Tombstone {
            deleted_at_ms: ts,
            deleted_by_device_id: dev.to_owned(),
        }
    }

    // R1: Commutativity across all 3! = 6 permutations of (A, B, C).
    #[test]
    fn r1_commutativity_all_six_permutations() {
        let e1_old = make_entry(ID_1, "One", "v1", Some(";one"), Invocation::Automatic, Expansion::Immediate);
        let e1_new = make_entry(ID_1, "One", "v2", Some(";one"), Invocation::Automatic, Expansion::Immediate);
        let e2 = make_entry(ID_2, "Two", "body2", Some(";two"), Invocation::Automatic, Expansion::Immediate);
        let e3 = make_entry(ID_3, "Three", "body3", Some(";three"), Invocation::Automatic, Expansion::Immediate);

        let r_a = RemoteReplicaInput {
            file_name: format!("{DEV_A}.json"),
            raw_json: Some(make_replica_json(
                DEV_A,
                vec![
                    ReplicaEntry { entry: e1_old, updated_at_ms: 100, updated_by_device_id: DEV_A.into() },
                    ReplicaEntry { entry: e2, updated_at_ms: 150, updated_by_device_id: DEV_A.into() },
                ],
                vec![],
            )),
            read_error: None,
        };
        let r_b = RemoteReplicaInput {
            file_name: format!("{DEV_B}.json"),
            raw_json: Some(make_replica_json(
                DEV_B,
                vec![
                    ReplicaEntry { entry: e1_new, updated_at_ms: 200, updated_by_device_id: DEV_B.into() },
                ],
                vec![ReplicaTombstone { id: ID_2.into(), deleted_at_ms: 250, deleted_by_device_id: DEV_B.into() }],
            )),
            read_error: None,
        };
        let r_c = RemoteReplicaInput {
            file_name: format!("{DEV_C}.json"),
            raw_json: Some(make_replica_json(
                DEV_C,
                vec![
                    ReplicaEntry { entry: e3, updated_at_ms: 300, updated_by_device_id: DEV_C.into() },
                ],
                vec![],
            )),
            read_error: None,
        };

        let all = [r_a, r_b, r_c];
        let perms = [
            [0, 1, 2],
            [0, 2, 1],
            [1, 0, 2],
            [1, 2, 0],
            [2, 0, 1],
            [2, 1, 0],
        ];
        let mut baseline: Option<SyncMergeOutput> = None;
        for p in perms {
            let out = reconcile_in_memory(SyncMergeInput {
                local_library: Library::default(),
                local_state: None,
                local_library_mtime_ms: None,
                device_id: "DDDDDDDD-DDDD-4DDD-8DDD-DDDDDDDDDDDD".into(),
                device_name: "Observer".into(),
                now_ms: 1_000,
                own_replica_raw: None,
                remote_replicas: vec![all[p[0]].clone(), all[p[1]].clone(), all[p[2]].clone()],
                evicted_placeholder_count: 0,
            })
            .unwrap();
            if let Some(ref base) = baseline {
                assert!(same(&base.merged_library, &out.merged_library));
                assert_eq!(base.replica_json, out.replica_json);
                assert_eq!(base.next_state, out.next_state);
            } else {
                assert_eq!(out.merged_library.entries.len(), 2);
                assert!(out.merged_library.entries.iter().any(|e| e.id == ID_1 && e.body == "v2"));
                assert!(out.merged_library.entries.iter().any(|e| e.id == ID_3));
                baseline = Some(out);
            }
        }
    }

    // R2: Associativity of Phase 1 join: join(join(A, B), C) == join(A, join(B, C)).
    #[test]
    fn r2_phase1_associativity() {
        let e1a = make_entry(ID_1, "A", "a", None, Invocation::SearchOnly, Expansion::DelimiterDrop);
        let e1b = make_entry(ID_1, "B", "b", None, Invocation::SearchOnly, Expansion::DelimiterDrop);
        let e2 = make_entry(ID_2, "Two", "2", None, Invocation::SearchOnly, Expansion::DelimiterDrop);
        let e3 = make_entry(ID_3, "Three", "3", None, Invocation::SearchOnly, Expansion::DelimiterDrop);

        let mut a = BTreeMap::new();
        a.insert(ID_1.into(), live_cand(e1a, 100, DEV_A));
        a.insert(ID_2.into(), tomb_cand(200, DEV_A));

        let mut b = BTreeMap::new();
        b.insert(ID_1.into(), live_cand(e1b, 100, DEV_B));
        b.insert(ID_2.into(), live_cand(e2, 200, DEV_B));
        b.insert(ID_3.into(), tomb_cand(50, DEV_B));

        let mut c = BTreeMap::new();
        c.insert(ID_1.into(), tomb_cand(100, DEV_C));
        c.insert(ID_3.into(), live_cand(e3, 300, DEV_C));

        let left = join_phase1(&join_phase1(&a, &b), &c);
        let right = join_phase1(&a, &join_phase1(&b, &c));
        assert!(left == right);
    }

    // R3: Idempotency & zero write storm.
    #[test]
    fn r3_idempotency_and_zero_write_storm() {
        let e1 = make_entry(ID_1, "Hello", "world", Some(";hi"), Invocation::Automatic, Expansion::Immediate);
        let first = reconcile_in_memory(SyncMergeInput {
            local_library: Library {
                format_version: 1,
                entries: vec![e1],
            },
            local_state: None,
            local_library_mtime_ms: Some(1_000),
            device_id: DEV_A.into(),
            device_name: "MacA".into(),
            now_ms: 2_000,
            own_replica_raw: None,
            remote_replicas: vec![],
            evicted_placeholder_count: 0,
        })
        .unwrap();
        assert!(!first.local_library_changed);
        assert!(first.local_state_changed);
        assert!(first.replica_should_write);

        // Even with advancing clock and changed deviceName, semantic digest matches -> zero writes.
        let second = reconcile_in_memory(SyncMergeInput {
            local_library: first.merged_library.clone(),
            local_state: Some(first.next_state.clone()),
            local_library_mtime_ms: Some(1_000),
            device_id: DEV_A.into(),
            device_name: "MacA-Renamed".into(),
            now_ms: 9_999,
            own_replica_raw: Some(first.replica_json.clone()),
            remote_replicas: vec![],
            evicted_placeholder_count: 0,
        })
        .unwrap();
        assert!(!second.local_library_changed);
        assert!(!second.local_state_changed);
        assert!(!second.replica_should_write);
    }

    // R4: LWW tie-breakers & clock-skew floor.
    #[test]
    fn r4_lww_tie_breakers_and_clock_skew_floor() {
        let e_old = make_entry(ID_1, "Old", "old", None, Invocation::SearchOnly, Expansion::DelimiterDrop);
        let e_new = make_entry(ID_1, "New", "new", None, Invocation::SearchOnly, Expansion::DelimiterDrop);

        // (a) Larger timestamp wins.
        let out_a = reconcile_in_memory(SyncMergeInput {
            local_library: Library { format_version: 1, entries: vec![e_old.clone()] },
            local_state: Some(SyncState {
                format_version: 1,
                device_id: DEV_A.into(),
                entries: BTreeMap::from([(
                    ID_1.into(),
                    SyncEntryMeta {
                        updated_at_ms: 100,
                        updated_by_device_id: DEV_A.into(),
                        content_hash: canonical_entry_hash(&e_old),
                    },
                )]),
                tombstones: BTreeMap::new(),
            }),
            local_library_mtime_ms: None,
            device_id: DEV_A.into(),
            device_name: "MacA".into(),
            now_ms: 500,
            own_replica_raw: None,
            remote_replicas: vec![RemoteReplicaInput {
                file_name: format!("{DEV_B}.json"),
                raw_json: Some(make_replica_json(
                    DEV_B,
                    vec![ReplicaEntry { entry: e_new.clone(), updated_at_ms: 200, updated_by_device_id: DEV_B.into() }],
                    vec![],
                )),
                read_error: None,
            }],
            evicted_placeholder_count: 0,
        })
        .unwrap();
        assert_eq!(out_a.merged_library.entries[0].body, "new");

        // (b) Exact-ms tie: Live (1) beats Tombstone (0).
        let out_b = reconcile_in_memory(SyncMergeInput {
            local_library: Library { format_version: 1, entries: vec![e_old.clone()] },
            local_state: Some(SyncState {
                format_version: 1,
                device_id: DEV_A.into(),
                entries: BTreeMap::from([(
                    ID_1.into(),
                    SyncEntryMeta {
                        updated_at_ms: 200,
                        updated_by_device_id: DEV_A.into(),
                        content_hash: canonical_entry_hash(&e_old),
                    },
                )]),
                tombstones: BTreeMap::new(),
            }),
            local_library_mtime_ms: None,
            device_id: DEV_A.into(),
            device_name: "MacA".into(),
            now_ms: 500,
            own_replica_raw: None,
            remote_replicas: vec![RemoteReplicaInput {
                file_name: format!("{DEV_B}.json"),
                raw_json: Some(make_replica_json(
                    DEV_B,
                    vec![],
                    vec![ReplicaTombstone { id: ID_1.into(), deleted_at_ms: 200, deleted_by_device_id: DEV_C.into() }],
                )),
                read_error: None,
            }],
            evicted_placeholder_count: 0,
        })
        .unwrap();
        assert_eq!(out_b.merged_library.entries.len(), 1);
        assert_eq!(out_b.merged_library.entries[0].body, "old");

        // (c) Same ms + Live: greater device_id wins (DEV_B > DEV_A).
        let out_c = reconcile_in_memory(SyncMergeInput {
            local_library: Library { format_version: 1, entries: vec![e_old.clone()] },
            local_state: Some(SyncState {
                format_version: 1,
                device_id: DEV_A.into(),
                entries: BTreeMap::from([(
                    ID_1.into(),
                    SyncEntryMeta {
                        updated_at_ms: 200,
                        updated_by_device_id: DEV_A.into(),
                        content_hash: canonical_entry_hash(&e_old),
                    },
                )]),
                tombstones: BTreeMap::new(),
            }),
            local_library_mtime_ms: None,
            device_id: DEV_A.into(),
            device_name: "MacA".into(),
            now_ms: 500,
            own_replica_raw: None,
            remote_replicas: vec![RemoteReplicaInput {
                file_name: format!("{DEV_B}.json"),
                raw_json: Some(make_replica_json(
                    DEV_B,
                    vec![ReplicaEntry { entry: e_new.clone(), updated_at_ms: 200, updated_by_device_id: DEV_B.into() }],
                    vec![],
                )),
                read_error: None,
            }],
            evicted_placeholder_count: 0,
        })
        .unwrap();
        assert_eq!(out_c.merged_library.entries[0].body, "new");

        // (d) Same ms + same device_id: greater content_hash wins.
        let h_old = canonical_entry_hash(&e_old);
        let h_new = canonical_entry_hash(&e_new);
        let expected_body = if h_old > h_new { "old" } else { "new" };
        let out_d = reconcile_in_memory(SyncMergeInput {
            local_library: Library { format_version: 1, entries: vec![e_old] },
            local_state: Some(SyncState {
                format_version: 1,
                device_id: DEV_A.into(),
                entries: BTreeMap::from([(
                    ID_1.into(),
                    SyncEntryMeta {
                        updated_at_ms: 200,
                        updated_by_device_id: DEV_A.into(),
                        content_hash: h_old,
                    },
                )]),
                tombstones: BTreeMap::new(),
            }),
            local_library_mtime_ms: None,
            device_id: DEV_A.into(),
            device_name: "MacA".into(),
            now_ms: 500,
            own_replica_raw: None,
            remote_replicas: vec![RemoteReplicaInput {
                file_name: format!("{DEV_B}.json"),
                raw_json: Some(make_replica_json(
                    DEV_B,
                    vec![ReplicaEntry { entry: e_new.clone(), updated_at_ms: 200, updated_by_device_id: DEV_A.into() }],
                    vec![],
                )),
                read_error: None,
            }],
            evicted_placeholder_count: 0,
        })
        .unwrap();
        assert_eq!(out_d.merged_library.entries[0].body, expected_body);

        // (e) Lagging local clock (now_ms < prev_ts) still stamps prev_ts + 1 and wins.
        let e_local_edit = make_entry(ID_1, "Edited", "lagging-edit", None, Invocation::SearchOnly, Expansion::DelimiterDrop);
        let out_e = reconcile_in_memory(SyncMergeInput {
            local_library: Library { format_version: 1, entries: vec![e_local_edit] },
            local_state: Some(SyncState {
                format_version: 1,
                device_id: DEV_A.into(),
                entries: BTreeMap::from([(
                    ID_1.into(),
                    SyncEntryMeta {
                        updated_at_ms: 5_000,
                        updated_by_device_id: DEV_B.into(),
                        content_hash: canonical_entry_hash(&e_new),
                    },
                )]),
                tombstones: BTreeMap::new(),
            }),
            local_library_mtime_ms: None,
            device_id: DEV_A.into(),
            device_name: "MacA".into(),
            now_ms: 1_000,
            own_replica_raw: None,
            remote_replicas: vec![RemoteReplicaInput {
                file_name: format!("{DEV_B}.json"),
                raw_json: Some(make_replica_json(
                    DEV_B,
                    vec![ReplicaEntry { entry: e_new, updated_at_ms: 5_000, updated_by_device_id: DEV_B.into() }],
                    vec![],
                )),
                read_error: None,
            }],
            evicted_placeholder_count: 0,
        })
        .unwrap();
        assert_eq!(out_e.merged_library.entries[0].body, "lagging-edit");
        assert_eq!(out_e.next_state.entries[ID_1].updated_at_ms, 5_001);
        assert_eq!(out_e.next_state.entries[ID_1].updated_by_device_id, DEV_A);
    }

    // R5: Delete vs edit vs re-create.
    #[test]
    fn r5_delete_vs_edit_vs_recreate() {
        let e1 = make_entry(ID_1, "T", "v1", None, Invocation::SearchOnly, Expansion::DelimiterDrop);
        let e1_v2 = make_entry(ID_1, "T", "v2", None, Invocation::SearchOnly, Expansion::DelimiterDrop);

        let del = reconcile_in_memory(SyncMergeInput {
            local_library: Library { format_version: 1, entries: vec![e1.clone()] },
            local_state: Some(SyncState {
                format_version: 1,
                device_id: DEV_A.into(),
                entries: BTreeMap::from([(
                    ID_1.into(),
                    SyncEntryMeta {
                        updated_at_ms: 100,
                        updated_by_device_id: DEV_A.into(),
                        content_hash: canonical_entry_hash(&e1),
                    },
                )]),
                tombstones: BTreeMap::new(),
            }),
            local_library_mtime_ms: None,
            device_id: DEV_A.into(),
            device_name: "MacA".into(),
            now_ms: 500,
            own_replica_raw: None,
            remote_replicas: vec![RemoteReplicaInput {
                file_name: format!("{DEV_B}.json"),
                raw_json: Some(make_replica_json(
                    DEV_B,
                    vec![],
                    vec![ReplicaTombstone { id: ID_1.into(), deleted_at_ms: 200, deleted_by_device_id: DEV_B.into() }],
                )),
                read_error: None,
            }],
            evicted_placeholder_count: 0,
        })
        .unwrap();
        assert!(del.merged_library.entries.is_empty());
        assert_eq!(del.next_state.tombstones[ID_1].deleted_at_ms, 200);
        assert_eq!(del.summary.deleted_count, 1);

        let rev = reconcile_in_memory(SyncMergeInput {
            local_library: del.merged_library.clone(),
            local_state: Some(del.next_state.clone()),
            local_library_mtime_ms: None,
            device_id: DEV_A.into(),
            device_name: "MacA".into(),
            now_ms: 600,
            own_replica_raw: Some(del.replica_json.clone()),
            remote_replicas: vec![RemoteReplicaInput {
                file_name: format!("{DEV_B}.json"),
                raw_json: Some(make_replica_json(
                    DEV_B,
                    vec![ReplicaEntry { entry: e1_v2.clone(), updated_at_ms: 300, updated_by_device_id: DEV_B.into() }],
                    vec![],
                )),
                read_error: None,
            }],
            evicted_placeholder_count: 0,
        })
        .unwrap();
        assert_eq!(rev.merged_library.entries.len(), 1);
        assert_eq!(rev.merged_library.entries[0].body, "v2");

        let recreated = reconcile_in_memory(SyncMergeInput {
            local_library: Library { format_version: 1, entries: vec![e1_v2] },
            local_state: Some(del.next_state.clone()),
            local_library_mtime_ms: None,
            device_id: DEV_A.into(),
            device_name: "MacA".into(),
            now_ms: 150,
            own_replica_raw: None,
            remote_replicas: vec![RemoteReplicaInput {
                file_name: format!("{DEV_B}.json"),
                raw_json: Some(make_replica_json(
                    DEV_B,
                    vec![],
                    vec![ReplicaTombstone { id: ID_1.into(), deleted_at_ms: 200, deleted_by_device_id: DEV_B.into() }],
                )),
                read_error: None,
            }],
            evicted_placeholder_count: 0,
        })
        .unwrap();
        assert_eq!(recreated.merged_library.entries.len(), 1);
        assert_eq!(recreated.next_state.entries[ID_1].updated_at_ms, 201);
        assert!(!recreated.next_state.tombstones.contains_key(ID_1));
    }

    // R6: Safe 90-day tombstone GC.
    #[test]
    fn r6_safe_90_day_tombstone_gc() {
        let deleted_at = 1_000_000u64;
        let stale_entry = make_entry(ID_1, "Stale", "old", None, Invocation::SearchOnly, Expansion::DelimiterDrop);
        let state = SyncState {
            format_version: 1,
            device_id: DEV_A.into(),
            entries: BTreeMap::new(),
            tombstones: BTreeMap::from([(
                ID_1.into(),
                SyncTombstoneMeta {
                    deleted_at_ms: deleted_at,
                    deleted_by_device_id: DEV_A.into(),
                },
            )]),
        };

        let exact = reconcile_in_memory(SyncMergeInput {
            local_library: Library::default(),
            local_state: Some(state.clone()),
            local_library_mtime_ms: None,
            device_id: DEV_A.into(),
            device_name: "MacA".into(),
            now_ms: deleted_at + TOMBSTONE_TTL_MS,
            own_replica_raw: None,
            remote_replicas: vec![],
            evicted_placeholder_count: 0,
        })
        .unwrap();
        assert!(exact.next_state.tombstones.contains_key(ID_1));

        let pruned = reconcile_in_memory(SyncMergeInput {
            local_library: Library::default(),
            local_state: Some(state.clone()),
            local_library_mtime_ms: None,
            device_id: DEV_A.into(),
            device_name: "MacA".into(),
            now_ms: deleted_at + TOMBSTONE_TTL_MS + 1,
            own_replica_raw: None,
            remote_replicas: vec![],
            evicted_placeholder_count: 0,
        })
        .unwrap();
        assert!(!pruned.next_state.tombstones.contains_key(ID_1));

        let retained = reconcile_in_memory(SyncMergeInput {
            local_library: Library::default(),
            local_state: Some(state),
            local_library_mtime_ms: None,
            device_id: DEV_A.into(),
            device_name: "MacA".into(),
            now_ms: deleted_at + TOMBSTONE_TTL_MS + 10_000,
            own_replica_raw: None,
            remote_replicas: vec![RemoteReplicaInput {
                file_name: format!("{DEV_B}.json"),
                raw_json: Some(make_replica_json(
                    DEV_B,
                    vec![ReplicaEntry {
                        entry: stale_entry,
                        updated_at_ms: deleted_at - 10,
                        updated_by_device_id: DEV_B.into(),
                    }],
                    vec![],
                )),
                read_error: None,
            }],
            evicted_placeholder_count: 0,
        })
        .unwrap();
        assert!(retained.merged_library.entries.is_empty());
        assert!(retained.next_state.tombstones.contains_key(ID_1));
    }

    // R7 & R8 quick unit smoke for cross-UUID dedup & trigger conflict projection.
    #[test]
    fn r7_and_r8_dedup_and_conflict_projection_unit() {
        let a = make_entry(ID_2, "Today", "{date}", Some(";today"), Invocation::Automatic, Expansion::Immediate);
        let b = make_entry(ID_1, "Today", "{date}", Some(";today"), Invocation::Automatic, Expansion::Immediate);
        let dedup = reconcile_in_memory(SyncMergeInput {
            local_library: Library { format_version: 1, entries: vec![a] },
            local_state: None,
            local_library_mtime_ms: Some(1_000),
            device_id: DEV_A.into(),
            device_name: "MacA".into(),
            now_ms: 2_000,
            own_replica_raw: None,
            remote_replicas: vec![RemoteReplicaInput {
                file_name: format!("{DEV_B}.json"),
                raw_json: Some(make_replica_json(
                    DEV_B,
                    vec![ReplicaEntry { entry: b, updated_at_ms: 1_500, updated_by_device_id: DEV_B.into() }],
                    vec![],
                )),
                read_error: None,
            }],
            evicted_placeholder_count: 0,
        })
        .unwrap();
        assert_eq!(dedup.merged_library.entries.len(), 1);
        assert_eq!(dedup.merged_library.entries[0].id, ID_1);
        assert_eq!(dedup.merged_library.entries[0].invocation_mode, Invocation::Automatic);
        assert_eq!(dedup.summary.deduplicated_count, 1);
        assert_eq!(dedup.summary.trigger_conflicts_demoted, 0);
        assert_eq!(dedup.next_state.tombstones[ID_2].deleted_at_ms, 1_001);

        let imm_short = make_entry(ID_1, "Short", "s", Some(";a"), Invocation::Automatic, Expansion::Immediate);
        let imm_long = make_entry(ID_2, "Long", "l", Some(";ab"), Invocation::Automatic, Expansion::Immediate);
        let mut cand_win = make_entry(ID_3, "WinMail", "w", Some("mail"), Invocation::Candidate, Expansion::DelimiterDrop);
        cand_win.candidate_aliases = vec!["vmail".into()];
        let mut cand_lose_alias = make_entry(ID_4, "OtherMail", "o", Some("mail2"), Invocation::Candidate, Expansion::DelimiterDrop);
        cand_lose_alias.candidate_aliases = vec!["vmail".into(), "vother".into()];

        let proj = reconcile_in_memory(SyncMergeInput {
            local_library: Library { format_version: 1, entries: vec![imm_long, cand_lose_alias] },
            local_state: None,
            local_library_mtime_ms: Some(100),
            device_id: DEV_A.into(),
            device_name: "MacA".into(),
            now_ms: 200,
            own_replica_raw: None,
            remote_replicas: vec![RemoteReplicaInput {
                file_name: format!("{DEV_B}.json"),
                raw_json: Some(make_replica_json(
                    DEV_B,
                    vec![
                        ReplicaEntry { entry: imm_short, updated_at_ms: 300, updated_by_device_id: DEV_B.into() },
                        ReplicaEntry { entry: cand_win, updated_at_ms: 300, updated_by_device_id: DEV_B.into() },
                    ],
                    vec![],
                )),
                read_error: None,
            }],
            evicted_placeholder_count: 0,
        })
        .unwrap();
        assert!(validate(&proj.merged_library).is_ok());
        assert_eq!(proj.summary.trigger_conflicts_demoted, 1);
        let e2 = proj.merged_library.entries.iter().find(|e| e.id == ID_2).unwrap();
        assert_eq!(e2.invocation_mode, Invocation::SearchOnly);
        assert_eq!(e2.trigger.as_deref(), Some(";ab"));
        assert_eq!(e2.body, "l");
        let e4 = proj.merged_library.entries.iter().find(|e| e.id == ID_4).unwrap();
        assert_eq!(e4.invocation_mode, Invocation::Candidate);
        assert_eq!(e4.candidate_aliases, vec!["vother".to_string()]);
        assert_eq!(proj.warnings.len(), 2);
    }

    // Regression (P0 #2): Tombstone GC must be skipped when evicted placeholders or unreadable remotes exist.
    #[test]
    fn regression_tombstone_gc_skipped_on_evicted_or_skipped_remotes() {
        let deleted_at = 1_000_000u64;
        let state = SyncState {
            format_version: 1,
            device_id: DEV_A.into(),
            entries: BTreeMap::new(),
            tombstones: BTreeMap::from([(
                ID_1.into(),
                SyncTombstoneMeta {
                    deleted_at_ms: deleted_at,
                    deleted_by_device_id: DEV_A.into(),
                },
            )]),
        };

        let with_evicted = reconcile_in_memory(SyncMergeInput {
            local_library: Library::default(),
            local_state: Some(state.clone()),
            local_library_mtime_ms: None,
            device_id: DEV_A.into(),
            device_name: "MacA".into(),
            now_ms: deleted_at + TOMBSTONE_TTL_MS + 10_000,
            own_replica_raw: None,
            remote_replicas: vec![],
            evicted_placeholder_count: 1,
        })
        .unwrap();
        assert!(
            with_evicted.next_state.tombstones.contains_key(ID_1),
            "Tombstone must not be pruned while an evicted .icloud placeholder exists"
        );

        let with_skipped = reconcile_in_memory(SyncMergeInput {
            local_library: Library::default(),
            local_state: Some(state),
            local_library_mtime_ms: None,
            device_id: DEV_A.into(),
            device_name: "MacA".into(),
            now_ms: deleted_at + TOMBSTONE_TTL_MS + 10_000,
            own_replica_raw: None,
            remote_replicas: vec![RemoteReplicaInput {
                file_name: format!("{DEV_B}.json"),
                raw_json: None,
                read_error: Some("read_failed".into()),
            }],
            evicted_placeholder_count: 0,
        })
        .unwrap();
        assert_eq!(with_skipped.summary.remote_replicas_skipped, 1);
        assert!(
            with_skipped.next_state.tombstones.contains_key(ID_1),
            "Tombstone must not be pruned while a remote replica is unreadable"
        );
    }

    // Regression (P1 #1): Sequential 2-Mac cross-UUID dedup preserves exposedToAgents on losing-UUID Mac.
    #[test]
    fn regression_sequential_dedup_preserves_exposed_to_agents_on_losing_mac() {
        // Mac B holds ID_2 (exposedToAgents = Some(true)) and exports B.json.
        let mut b_entry = make_entry(ID_2, "Shared", "exact-body", Some(";sh"), Invocation::Automatic, Expansion::Immediate);
        b_entry.exposed_to_agents = Some(true);
        let b1 = reconcile_in_memory(SyncMergeInput {
            local_library: Library { format_version: 1, entries: vec![b_entry] },
            local_state: None,
            local_library_mtime_ms: Some(200),
            device_id: DEV_B.into(),
            device_name: "MacB".into(),
            now_ms: 200,
            own_replica_raw: None,
            remote_replicas: vec![],
            evicted_placeholder_count: 0,
        })
        .unwrap();

        // Mac A holds ID_1 < ID_2 (unexposed) and merges B.json -> deduplicates onto ID_1 + tombstone ID_2(201, DEV_B).
        let a_entry = make_entry(ID_1, "Shared", "exact-body", Some(";sh"), Invocation::Automatic, Expansion::Immediate);
        let a1 = reconcile_in_memory(SyncMergeInput {
            local_library: Library { format_version: 1, entries: vec![a_entry] },
            local_state: None,
            local_library_mtime_ms: Some(150),
            device_id: DEV_A.into(),
            device_name: "MacA".into(),
            now_ms: 250,
            own_replica_raw: None,
            remote_replicas: vec![RemoteReplicaInput {
                file_name: format!("{DEV_B}.json"),
                raw_json: Some(b1.replica_json.clone()),
                read_error: None,
            }],
            evicted_placeholder_count: 0,
        })
        .unwrap();
        assert_eq!(a1.merged_library.entries.len(), 1);
        assert_eq!(a1.merged_library.entries[0].id, ID_1);
        assert_eq!(a1.merged_library.entries[0].exposed_to_agents, None);
        assert!(a1.next_state.tombstones.contains_key(ID_2));

        // Mac B now reconciles against A.json: Phase 1 tombstones ID_2 and introduces ID_1.
        // Mac B's local exposedToAgents == Some(true) MUST carry over to ID_1!
        let b2 = reconcile_in_memory(SyncMergeInput {
            local_library: b1.merged_library.clone(),
            local_state: Some(b1.next_state.clone()),
            local_library_mtime_ms: Some(200),
            device_id: DEV_B.into(),
            device_name: "MacB".into(),
            now_ms: 300,
            own_replica_raw: Some(b1.replica_json.clone()),
            remote_replicas: vec![RemoteReplicaInput {
                file_name: format!("{DEV_A}.json"),
                raw_json: Some(a1.replica_json.clone()),
                read_error: None,
            }],
            evicted_placeholder_count: 0,
        })
        .unwrap();
        assert_eq!(b2.merged_library.entries.len(), 1);
        assert_eq!(b2.merged_library.entries[0].id, ID_1);
        assert_eq!(
            b2.merged_library.entries[0].exposed_to_agents,
            Some(true),
            "Mac B must preserve local exposedToAgents after convergence tombstone replaces ID_2 with ID_1"
        );
    }

    // Regression (P2 #3): Polling with stale pre-demotion remote replica does not repeat demotion warnings.
    #[test]
    fn regression_stale_remote_pre_demotion_does_not_repeat_warnings() {
        let e1 = make_entry(ID_1, "Older", "body-old", Some(";dup"), Invocation::Automatic, Expansion::Immediate);
        let e2 = make_entry(ID_2, "Newer", "body-new", Some(";dup"), Invocation::Automatic, Expansion::Immediate);
        let remote_with_both_active = make_replica_json(
            DEV_B,
            vec![
                ReplicaEntry { entry: e1.clone(), updated_at_ms: 100, updated_by_device_id: DEV_A.into() },
                ReplicaEntry { entry: e2, updated_at_ms: 200, updated_by_device_id: DEV_B.into() },
            ],
            vec![],
        );

        let first = reconcile_in_memory(SyncMergeInput {
            local_library: Library { format_version: 1, entries: vec![e1] },
            local_state: None,
            local_library_mtime_ms: Some(100),
            device_id: DEV_A.into(),
            device_name: "MacA".into(),
            now_ms: 300,
            own_replica_raw: None,
            remote_replicas: vec![RemoteReplicaInput {
                file_name: format!("{DEV_B}.json"),
                raw_json: Some(remote_with_both_active.clone()),
                read_error: None,
            }],
            evicted_placeholder_count: 0,
        })
        .unwrap();
        assert_eq!(first.summary.trigger_conflicts_demoted, 1);
        assert_eq!(first.warnings.len(), 1);

        // Second poll while DEV_B still advertises pre-demotion Automatic ID_1:
        // must converge with zero demotion warnings even if H(Automatic) > H(SearchOnly).
        let second = reconcile_in_memory(SyncMergeInput {
            local_library: first.merged_library.clone(),
            local_state: Some(first.next_state.clone()),
            local_library_mtime_ms: Some(300),
            device_id: DEV_A.into(),
            device_name: "MacA".into(),
            now_ms: 400,
            own_replica_raw: Some(first.replica_json.clone()),
            remote_replicas: vec![RemoteReplicaInput {
                file_name: format!("{DEV_B}.json"),
                raw_json: Some(remote_with_both_active),
                read_error: None,
            }],
            evicted_placeholder_count: 0,
        })
        .unwrap();
        assert!(!second.local_library_changed);
        assert_eq!(second.summary.trigger_conflicts_demoted, 0);
        assert!(second.warnings.is_empty());
    }
}
