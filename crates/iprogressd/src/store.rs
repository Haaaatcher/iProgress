//! In-memory run store and the single point of state ownership.

use chrono::{DateTime, Duration, Utc};
use iprogress_core::{
    AcceptedEvent, Event, EventType, FINISHED_RUN_RETENTION_SECS, LeaseInfo, LeaseRequest,
    MAX_EVENTS_PER_RUN, MAX_GLOBAL_EVENT_BYTES, MAX_GLOBAL_EVENTS, MAX_RUNS, RunEventsResponse,
    RunStatus, RunSummary, StoredEvent, UiSnapshot, ValidationError,
};
use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;
use tokio::sync::broadcast;

/// Maximum number of UI clients (SSE subscriptions) the broadcast channel keeps
/// buffered before a slow client is told to resynchronise.
const BROADCAST_CAPACITY: usize = 256;

#[derive(Debug, Clone)]
pub enum ServerMessage {
    Snapshot(Box<UiSnapshot>),
    Run(Box<RunSummary>),
    Removed(String),
}

#[derive(Debug, thiserror::Error)]
pub enum IngestError {
    #[error("{0}")]
    Invalid(#[from] ValidationError),
    #[error("{0}")]
    InvalidLease(String),
    #[error("run not found: {0}")]
    NotFound(String),
    #[error("{0}")]
    Conflict(String),
    #[error("run limit reached ({MAX_RUNS}); finish an existing run first")]
    RunLimit,
}

#[derive(Debug)]
struct RunRecord {
    summary: RunSummary,
    events: VecDeque<StoredEvent>,
}

#[derive(Debug, Default)]
struct Inner {
    runs: HashMap<String, RunRecord>,
    insertion_order: VecDeque<String>,
    event_ids: HashMap<String, (String, u64)>,
    total_events: usize,
    total_event_bytes: usize,
    lease: Option<LeaseInfo>,
    revision: u64,
}

pub struct Store {
    inner: Mutex<Inner>,
    sender: broadcast::Sender<ServerMessage>,
}

impl Store {
    pub fn new() -> Self {
        let (sender, _) = broadcast::channel(BROADCAST_CAPACITY);
        Self {
            inner: Mutex::new(Inner::default()),
            sender,
        }
    }

    pub fn subscribe(&self) -> broadcast::Receiver<ServerMessage> {
        self.sender.subscribe()
    }

    fn notify(&self, message: ServerMessage) {
        let _ = self.sender.send(message);
    }

    /// Ingests an event (or detects a duplicate) and updates run state.
    pub fn ingest(&self, event: Event) -> Result<AcceptedEvent, IngestError> {
        event.validate()?;
        let mut inner = self.inner.lock().expect("store mutex poisoned");
        let PruneOutcome {
            mut removed,
            lease_cleared,
        } = prune_locked(&mut inner);

        if let Some((run_id, seq)) = inner.event_ids.get(&event.event_id) {
            let status = inner
                .runs
                .get(run_id)
                .map(|r| r.summary.status.clone())
                .unwrap_or(RunStatus::Running);
            let accepted = AcceptedEvent::new(run_id.clone(), *seq, status, true);
            drop(inner);
            for id in removed {
                self.notify(ServerMessage::Removed(id));
            }
            return Ok(accepted);
        }

        let now = Utc::now();
        let (run_id, seq) = match event.event_type {
            EventType::RunStarted => self.start_run(&mut inner, &event, now)?,
            _ => self.append_event(&mut inner, &event, now)?,
        };
        inner.revision = inner.revision.wrapping_add(1);
        let summary = inner
            .runs
            .get(&run_id)
            .expect("run exists after ingest")
            .summary
            .clone();
        removed.extend(enforce_global_limits(&mut inner));
        let lease_snapshot = lease_cleared.then(|| snapshot_locked(&inner));

        // Keep the lock released while broadcasting so slow subscribers cannot
        // stall ingest.
        drop(inner);
        self.notify(ServerMessage::Run(Box::new(summary.clone())));
        for id in removed {
            self.notify(ServerMessage::Removed(id));
        }
        if let Some(snapshot) = lease_snapshot {
            self.notify(ServerMessage::Snapshot(Box::new(snapshot)));
        }
        Ok(AcceptedEvent::new(run_id, seq, summary.status, false))
    }

    fn start_run(
        &self,
        inner: &mut Inner,
        event: &Event,
        now: DateTime<Utc>,
    ) -> Result<(String, u64), IngestError> {
        if inner.runs.contains_key(&event.run_id) {
            return Err(IngestError::Conflict(format!(
                "run {} already exists; only one run.started event is allowed per run",
                event.run_id
            )));
        }
        while inner.runs.len() >= MAX_RUNS {
            if !evict_oldest_finished(inner) {
                return Err(IngestError::RunLimit);
            }
        }
        let title = if event.message.trim().is_empty() {
            event.run_id.clone()
        } else {
            event.message.clone()
        };
        let summary = RunSummary {
            run_id: event.run_id.clone(),
            title,
            status: RunStatus::Running,
            started_at: now,
            updated_at: now,
            ended_at: None,
            message: event.message.clone(),
            progress: event.progress.clone(),
            seq: 1,
            event_count: 1,
        };
        let stored = StoredEvent {
            seq: 1,
            event: event.clone(),
        };
        inner.total_events += 1;
        inner.total_event_bytes += event_len(event);
        inner
            .event_ids
            .insert(event.event_id.clone(), (event.run_id.clone(), 1));
        inner.insertion_order.push_back(event.run_id.clone());
        inner.runs.insert(
            event.run_id.clone(),
            RunRecord {
                summary,
                events: VecDeque::from([stored]),
            },
        );
        Ok((event.run_id.clone(), 1))
    }

    fn append_event(
        &self,
        inner: &mut Inner,
        event: &Event,
        now: DateTime<Utc>,
    ) -> Result<(String, u64), IngestError> {
        let record = inner
            .runs
            .get_mut(&event.run_id)
            .ok_or_else(|| IngestError::NotFound(event.run_id.clone()))?;
        if record.summary.status.is_terminal() {
            return Err(IngestError::Conflict(format!(
                "run {} already finished with status {}",
                event.run_id, record.summary.status
            )));
        }
        let seq = record.summary.seq + 1;
        if event.event_type.is_terminal() {
            record.summary.status = if event.event_type == EventType::RunCompleted {
                RunStatus::Completed
            } else {
                RunStatus::Failed
            };
            record.summary.ended_at = Some(now);
        }
        record.summary.seq = seq;
        record.summary.event_count += 1;
        record.summary.updated_at = now;
        if !event.message.is_empty() {
            record.summary.message = event.message.clone();
        }
        if let Some(progress) = &event.progress {
            record.summary.progress = Some(progress.clone());
        }
        record.events.push_back(StoredEvent {
            seq,
            event: event.clone(),
        });
        inner.total_events += 1;
        inner.total_event_bytes += event_len(event);
        inner
            .event_ids
            .insert(event.event_id.clone(), (event.run_id.clone(), seq));

        // Trim this run's history to its per-run cap. Collect first so the
        // mutable borrow of the run record ends before bookkeeping updates.
        let mut dropped = Vec::new();
        while record.events.len() > MAX_EVENTS_PER_RUN {
            if let Some(removed) = record.events.pop_front() {
                dropped.push(removed);
            }
        }
        for stored in dropped {
            drop_stored(
                &mut inner.event_ids,
                &mut inner.total_events,
                &mut inner.total_event_bytes,
                &stored,
            );
        }
        Ok((event.run_id.clone(), seq))
    }

    pub fn list_runs(&self) -> Vec<RunSummary> {
        let inner = self.inner.lock().expect("store mutex poisoned");
        sort_runs(inner.runs.values().map(|r| r.summary.clone()).collect())
    }

    pub fn get_run(&self, run_id: &str) -> Option<RunSummary> {
        let inner = self.inner.lock().expect("store mutex poisoned");
        inner.runs.get(run_id).map(|r| r.summary.clone())
    }

    pub fn get_events(&self, run_id: &str, since_seq: u64) -> Option<RunEventsResponse> {
        let inner = self.inner.lock().expect("store mutex poisoned");
        let record = inner.runs.get(run_id)?;
        let events = record
            .events
            .iter()
            .filter(|e| e.seq > since_seq)
            .cloned()
            .collect();
        Some(RunEventsResponse {
            run_id: run_id.to_string(),
            events,
        })
    }

    pub fn active_count(&self) -> usize {
        let inner = self.inner.lock().expect("store mutex poisoned");
        inner
            .runs
            .values()
            .filter(|r| r.summary.status == RunStatus::Running)
            .count()
    }

    pub fn active_runs(&self, limit: usize) -> Vec<RunSummary> {
        let inner = self.inner.lock().expect("store mutex poisoned");
        let mut runs: Vec<_> = inner
            .runs
            .values()
            .filter(|r| r.summary.status == RunStatus::Running)
            .map(|r| r.summary.clone())
            .collect();
        runs.sort_by_key(|run| std::cmp::Reverse(run.updated_at));
        runs.truncate(limit);
        runs
    }

    pub fn snapshot(&self) -> UiSnapshot {
        let inner = self.inner.lock().expect("store mutex poisoned");
        snapshot_locked(&inner)
    }

    pub fn set_lease(&self, request: LeaseRequest) -> Result<LeaseInfo, IngestError> {
        let host = request.host.trim();
        let client_id = request.client_id.trim();
        if host.is_empty() || client_id.is_empty() {
            return Err(IngestError::InvalidLease(
                "host and client_id must not be empty".to_string(),
            ));
        }
        for (field, value) in [("host", host), ("client_id", client_id)] {
            if value.chars().count() > 200 {
                return Err(IngestError::InvalidLease(format!(
                    "{field} must be at most 200 characters"
                )));
            }
            if value.chars().any(|c| c.is_control()) {
                return Err(IngestError::InvalidLease(format!(
                    "{field} must not contain control characters"
                )));
            }
        }
        let ttl = request.ttl_seconds.unwrap_or(3).clamp(1, 10);
        let lease = LeaseInfo {
            host: host.to_string(),
            client_id: client_id.to_string(),
            expires_at: Utc::now() + Duration::seconds(ttl as i64),
        };
        let (snapshot, lease) = {
            let mut inner = self.inner.lock().expect("store mutex poisoned");
            inner.lease = Some(lease.clone());
            inner.revision = inner.revision.wrapping_add(1);
            (snapshot_locked(&inner), lease)
        };
        self.notify(ServerMessage::Snapshot(Box::new(snapshot)));
        Ok(lease)
    }

    pub fn valid_lease(&self) -> Option<LeaseInfo> {
        let inner = self.inner.lock().expect("store mutex poisoned");
        valid_lease_locked(&inner)
    }

    /// Drops expired finished runs and expired leases.
    pub fn prune(&self) {
        let (removed, snapshot) = {
            let mut inner = self.inner.lock().expect("store mutex poisoned");
            let PruneOutcome {
                removed,
                lease_cleared,
            } = prune_locked(&mut inner);
            let mut removed = removed;
            removed.extend(enforce_global_limits(&mut inner));
            let snapshot = lease_cleared.then(|| snapshot_locked(&inner));
            (removed, snapshot)
        };
        for id in removed {
            self.notify(ServerMessage::Removed(id));
        }
        if let Some(snapshot) = snapshot {
            self.notify(ServerMessage::Snapshot(Box::new(snapshot)));
        }
    }
}

impl Default for Store {
    fn default() -> Self {
        Self::new()
    }
}

fn valid_lease_locked(inner: &Inner) -> Option<LeaseInfo> {
    inner
        .lease
        .as_ref()
        .filter(|lease| lease.expires_at > Utc::now())
        .cloned()
}

fn snapshot_locked(inner: &Inner) -> UiSnapshot {
    let mut runs: Vec<_> = inner.runs.values().map(|r| r.summary.clone()).collect();
    runs.sort_by_key(|r| (r.status.is_terminal(), std::cmp::Reverse(r.updated_at)));
    let active_count = runs
        .iter()
        .filter(|r| r.status == RunStatus::Running)
        .count();
    UiSnapshot {
        generated_at: Utc::now(),
        runs,
        active_count,
        lease: valid_lease_locked(inner),
    }
}

fn sort_runs(mut runs: Vec<RunSummary>) -> Vec<RunSummary> {
    runs.sort_by_key(|r| (r.status.is_terminal(), std::cmp::Reverse(r.updated_at)));
    runs
}

fn event_len(event: &Event) -> usize {
    serde_json::to_vec(event).map(|v| v.len()).unwrap_or(0) + 64
}

fn drop_stored(
    event_ids: &mut HashMap<String, (String, u64)>,
    total_events: &mut usize,
    total_bytes: &mut usize,
    stored: &StoredEvent,
) {
    // Keep lifecycle event IDs for idempotency even if their payload is
    // trimmed; they are bounded by two per retained run.
    if !matches!(
        stored.event.event_type,
        EventType::RunStarted | EventType::RunCompleted | EventType::RunFailed
    ) {
        event_ids.remove(&stored.event.event_id);
    }
    *total_events = total_events.saturating_sub(1);
    *total_bytes = total_bytes.saturating_sub(event_len(&stored.event));
}

struct PruneOutcome {
    removed: Vec<String>,
    lease_cleared: bool,
}

fn prune_locked(inner: &mut Inner) -> PruneOutcome {
    let cutoff = Utc::now() - Duration::seconds(FINISHED_RUN_RETENTION_SECS);
    let expired: Vec<String> = inner
        .runs
        .iter()
        .filter_map(|(id, record)| {
            let ended = record.summary.ended_at?;
            (ended < cutoff).then(|| id.clone())
        })
        .collect();
    let mut removed = Vec::new();
    for id in expired {
        remove_run(inner, &id);
        removed.push(id);
    }
    let lease_cleared = inner
        .lease
        .as_ref()
        .is_some_and(|lease| lease.expires_at <= Utc::now());
    if lease_cleared {
        inner.lease = None;
    }
    PruneOutcome {
        removed,
        lease_cleared,
    }
}

fn remove_run(inner: &mut Inner, run_id: &str) {
    if let Some(record) = inner.runs.remove(run_id) {
        for stored in record.events {
            drop_stored(
                &mut inner.event_ids,
                &mut inner.total_events,
                &mut inner.total_event_bytes,
                &stored,
            );
        }
    }
    // Include lifecycle IDs whose payloads were trimmed from history.
    inner.event_ids.retain(|_, (id, _)| id != run_id);
    inner.insertion_order.retain(|id| id != run_id);
}

fn evict_oldest_finished(inner: &mut Inner) -> bool {
    let candidate = inner
        .insertion_order
        .iter()
        .find(|id| {
            inner
                .runs
                .get(*id)
                .is_some_and(|record| record.summary.status.is_terminal())
        })
        .cloned();
    if let Some(id) = candidate {
        remove_run(inner, &id);
        true
    } else {
        false
    }
}

/// Enforces the 50k-event / 64 MiB global history cap. Finished runs are trimmed
/// first; active runs are only trimmed when no finished history remains.
fn enforce_global_limits(inner: &mut Inner) -> Vec<String> {
    let mut removed_runs = Vec::new();
    while inner.total_events > MAX_GLOBAL_EVENTS || inner.total_event_bytes > MAX_GLOBAL_EVENT_BYTES
    {
        let candidate = inner
            .insertion_order
            .iter()
            .find(|id| {
                inner.runs.get(*id).is_some_and(|record| {
                    !record.events.is_empty() && record.summary.status.is_terminal()
                })
            })
            .cloned()
            .or_else(|| {
                inner
                    .insertion_order
                    .iter()
                    .find(|id| {
                        inner
                            .runs
                            .get(*id)
                            .is_some_and(|record| !record.events.is_empty())
                    })
                    .cloned()
            });
        let Some(run_id) = candidate else { break };
        let (removed, fully_empty) = {
            let Some(record) = inner.runs.get_mut(&run_id) else {
                break;
            };
            let removed = record.events.pop_front();
            let fully_empty = record.events.is_empty();
            (removed, fully_empty)
        };
        if let Some(removed) = removed {
            drop_stored(
                &mut inner.event_ids,
                &mut inner.total_events,
                &mut inner.total_event_bytes,
                &removed,
            );
        }
        if fully_empty
            && inner
                .runs
                .get(&run_id)
                .is_some_and(|record| record.summary.status.is_terminal())
        {
            remove_run(inner, &run_id);
            removed_runs.push(run_id);
        }
    }
    removed_runs
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Utc;
    use iprogress_core::Progress;

    fn started(run_id: &str, message: &str) -> Event {
        Event::new(run_id, EventType::RunStarted, message)
    }

    #[test]
    fn duplicate_event_is_idempotent() {
        let store = Store::new();
        let event = started("r1", "demo");
        let first = store.ingest(event.clone()).unwrap();
        assert!(!first.duplicate);
        let second = store.ingest(event).unwrap();
        assert!(second.duplicate);
        assert_eq!(second.seq, 1);
        assert_eq!(store.list_runs().len(), 1);
        assert_eq!(store.get_events("r1", 0).unwrap().events.len(), 1);
    }

    #[test]
    fn run_requires_started_first_and_terminal_freezes_it() {
        let store = Store::new();
        let progress = Event::new("r1", EventType::ProgressUpdated, "x");
        assert!(matches!(
            store.ingest(progress),
            Err(IngestError::NotFound(_))
        ));
        store.ingest(started("r1", "demo")).unwrap();
        store
            .ingest(Event::new("r1", EventType::RunCompleted, "done"))
            .unwrap();
        assert!(matches!(
            store.ingest(Event::new("r1", EventType::Log, "late")),
            Err(IngestError::Conflict(_))
        ));
        assert_eq!(store.list_runs()[0].status, RunStatus::Completed);
    }

    #[test]
    fn progress_updates_summary() {
        let store = Store::new();
        store.ingest(started("r1", "demo")).unwrap();
        store
            .ingest(
                Event::new("r1", EventType::ProgressUpdated, "half").with_progress(Progress::new(
                    5,
                    Some(10),
                    Some("items".into()),
                )),
            )
            .unwrap();
        let run = store.get_run("r1").unwrap();
        assert_eq!(run.progress.unwrap().percent(), Some(50.0));
        assert_eq!(run.seq, 2);
        assert_eq!(run.message, "half");
    }

    #[test]
    fn lease_expires() {
        let store = Store::new();
        let mut receiver = store.subscribe();
        let lease = store
            .set_lease(LeaseRequest {
                host: "test".into(),
                client_id: "c1".into(),
                ttl_seconds: Some(1),
            })
            .unwrap();
        assert!(lease.expires_at > Utc::now());
        assert!(store.valid_lease().is_some());
        match receiver.try_recv().unwrap() {
            ServerMessage::Snapshot(snapshot) => {
                assert_eq!(snapshot.lease.unwrap().client_id, "c1");
            }
            other => panic!("expected snapshot, got {other:?}"),
        }
    }

    #[test]
    fn invalid_lease_is_rejected() {
        let store = Store::new();
        for request in [
            LeaseRequest {
                host: " ".into(),
                client_id: "c1".into(),
                ttl_seconds: None,
            },
            LeaseRequest {
                host: "h".into(),
                client_id: "x".repeat(201),
                ttl_seconds: None,
            },
            LeaseRequest {
                host: "h\ni".into(),
                client_id: "c1".into(),
                ttl_seconds: None,
            },
        ] {
            assert!(matches!(
                store.set_lease(request),
                Err(IngestError::InvalidLease(_))
            ));
        }
    }

    #[test]
    fn pruning_removes_expired_runs_and_broadcasts_them() {
        let store = Store::new();
        store.ingest(started("old", "old")).unwrap();
        store
            .ingest(Event::new("old", EventType::RunCompleted, "done"))
            .unwrap();
        {
            let mut inner = store.inner.lock().unwrap();
            inner
                .runs
                .get_mut("old")
                .unwrap()
                .summary
                .ended_at = Some(Utc::now() - Duration::seconds(FINISHED_RUN_RETENTION_SECS + 1));
        }
        let mut receiver = store.subscribe();
        store.prune();
        let mut removed = false;
        while let Ok(message) = receiver.try_recv() {
            if let ServerMessage::Removed(id) = message {
                assert_eq!(id, "old");
                removed = true;
            }
        }
        assert!(removed);
        assert!(store.get_run("old").is_none());
    }

    #[test]
    fn per_run_history_is_capped_but_sequence_keeps_growing() {
        let store = Store::new();
        store.ingest(started("r1", "demo")).unwrap();
        for i in 0..1_100 {
            store
                .ingest(Event::new("r1", EventType::Log, format!("log {i}")))
                .unwrap();
        }
        let events = store.get_events("r1", 0).unwrap().events;
        assert_eq!(events.len(), MAX_EVENTS_PER_RUN);
        assert_eq!(events.last().unwrap().seq, 1_101);
        let run = store.get_run("r1").unwrap();
        assert_eq!(run.seq, 1_101);
        assert_eq!(run.event_count, 1_101);
    }

    #[test]
    fn lifecycle_ids_stay_idempotent_after_history_trimming() {
        let store = Store::new();
        let start = started("r1", "demo");
        store.ingest(start.clone()).unwrap();
        for i in 0..MAX_EVENTS_PER_RUN {
            store
                .ingest(Event::new("r1", EventType::Log, format!("log {i}")))
                .unwrap();
        }
        let duplicate = store.ingest(start).unwrap();
        assert!(duplicate.duplicate);
        assert_eq!(duplicate.seq, 1);
    }

    #[test]
    fn run_limit_rejects_new_runs_until_one_finishes() {
        let store = Store::new();
        for i in 0..MAX_RUNS {
            store.ingest(started(&format!("r{i}"), "demo")).unwrap();
        }
        assert!(matches!(
            store.ingest(started("overflow", "demo")),
            Err(IngestError::RunLimit)
        ));
        store
            .ingest(Event::new("r0", EventType::RunCompleted, "done"))
            .unwrap();
        store.ingest(started("replacement", "demo")).unwrap();
        assert_eq!(store.list_runs().len(), MAX_RUNS);
    }

    #[test]
    fn events_are_sorted_by_update_recency_and_active_first() {
        let store = Store::new();
        store.ingest(started("old", "old")).unwrap();
        std::thread::sleep(std::time::Duration::from_millis(5));
        store.ingest(started("new", "new")).unwrap();
        let runs = store.list_runs();
        assert_eq!(runs[0].run_id, "new");
    }
}
