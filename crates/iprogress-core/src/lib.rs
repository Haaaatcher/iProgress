//! Shared protocol types and local-file helpers for iProgress.
//!
//! This crate is the single source of truth for the wire contract used by the
//! daemon, the CLI, the viewer and both SDKs. Changes here must be reflected in
//! `contracts/v1/event.schema.json` and the contract fixtures.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fmt;
use std::fs;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

pub const EVENT_VERSION: u32 = 1;
pub const DEFAULT_PORT: u16 = 43127;
pub const MAX_RUNS: usize = 500;
pub const MAX_EVENTS_PER_RUN: usize = 1_000;
pub const MAX_MESSAGE_CHARS: usize = 4_096;
pub const MAX_GLOBAL_EVENTS: usize = 50_000;
pub const MAX_GLOBAL_EVENT_BYTES: usize = 64 * 1024 * 1024;
pub const FINISHED_RUN_RETENTION_SECS: i64 = 24 * 60 * 60;

// ---------------------------------------------------------------------------
// Event contract
// ---------------------------------------------------------------------------

/// The lifecycle event kinds accepted by `POST /v1/events`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EventType {
    #[serde(rename = "run.started")]
    RunStarted,
    #[serde(rename = "progress.updated")]
    ProgressUpdated,
    #[serde(rename = "log")]
    Log,
    #[serde(rename = "run.completed")]
    RunCompleted,
    #[serde(rename = "run.failed")]
    RunFailed,
}

impl EventType {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::RunStarted => "run.started",
            Self::ProgressUpdated => "progress.updated",
            Self::Log => "log",
            Self::RunCompleted => "run.completed",
            Self::RunFailed => "run.failed",
        }
    }

    pub fn is_terminal(self) -> bool {
        matches!(self, Self::RunCompleted | Self::RunFailed)
    }
}

impl fmt::Display for EventType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Optional numeric progress for an event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub struct Progress {
    #[serde(default)]
    pub current: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub total: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
}

impl Progress {
    pub fn new(current: u64, total: Option<u64>, unit: Option<String>) -> Self {
        Self {
            current,
            total,
            unit,
        }
    }

    /// Fraction in `[0, 1]`, or `None` when the total is unknown/zero.
    pub fn fraction(&self) -> Option<f32> {
        match self.total {
            Some(total) if total > 0 => {
                Some((self.current as f64 / total as f64).clamp(0.0, 1.0) as f32)
            }
            _ => None,
        }
    }

    pub fn percent(&self) -> Option<f64> {
        self.fraction().map(|f| (f as f64) * 100.0)
    }
}

/// A single durable progress event.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Event {
    pub version: u32,
    pub event_id: String,
    pub run_id: String,
    #[serde(rename = "type")]
    pub event_type: EventType,
    pub timestamp: DateTime<Utc>,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub progress: Option<Progress>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

impl Event {
    pub fn new(
        run_id: impl Into<String>,
        event_type: EventType,
        message: impl Into<String>,
    ) -> Self {
        Self {
            version: EVENT_VERSION,
            event_id: uuid::Uuid::new_v4().to_string(),
            run_id: run_id.into(),
            event_type,
            timestamp: Utc::now(),
            message: message.into(),
            progress: None,
            data: None,
        }
    }

    pub fn with_progress(mut self, progress: Progress) -> Self {
        self.progress = Some(progress);
        self
    }

    pub fn with_data(mut self, data: Value) -> Self {
        self.data = Some(data);
        self
    }

    /// Validates the transport-independent contract invariants.
    pub fn validate(&self) -> Result<(), ValidationError> {
        validate_event(self)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum RunStatus {
    #[serde(rename = "running")]
    Running,
    #[serde(rename = "completed")]
    Completed,
    #[serde(rename = "failed")]
    Failed,
}

impl RunStatus {
    pub fn is_terminal(&self) -> bool {
        !matches!(self, Self::Running)
    }
}

impl fmt::Display for RunStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let s = match self {
            Self::Running => "running",
            Self::Completed => "completed",
            Self::Failed => "failed",
        };
        f.write_str(s)
    }
}

/// Public summary of a run. This is what `GET /v1/runs` returns.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RunSummary {
    pub run_id: String,
    pub title: String,
    pub status: RunStatus,
    pub started_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<DateTime<Utc>>,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub progress: Option<Progress>,
    /// Last per-run sequence number assigned by the service.
    pub seq: u64,
    pub event_count: u64,
}

/// An event as stored by the service, with its assigned per-run sequence.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StoredEvent {
    pub seq: u64,
    #[serde(flatten)]
    pub event: Event,
}

// ---------------------------------------------------------------------------
// HTTP request/response bodies
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AcceptedEvent {
    pub accepted: bool,
    pub duplicate: bool,
    pub run_id: String,
    pub seq: u64,
    pub status: RunStatus,
}

impl AcceptedEvent {
    pub fn new(run_id: String, seq: u64, status: RunStatus, duplicate: bool) -> Self {
        Self {
            accepted: !duplicate,
            duplicate,
            run_id,
            seq,
            status,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ListRunsResponse {
    pub runs: Vec<RunSummary>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RunEventsResponse {
    pub run_id: String,
    pub events: Vec<StoredEvent>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LeaseInfo {
    pub host: String,
    pub client_id: String,
    pub expires_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LeaseRequest {
    pub host: String,
    pub client_id: String,
    #[serde(default)]
    pub ttl_seconds: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LeaseResponse {
    pub lease: LeaseInfo,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UiSnapshot {
    pub generated_at: DateTime<Utc>,
    pub runs: Vec<RunSummary>,
    pub active_count: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lease: Option<LeaseInfo>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ErrorBody {
    pub error: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub code: Option<String>,
}

impl ErrorBody {
    pub fn new(code: impl Into<String>, error: impl Into<String>) -> Self {
        Self {
            error: error.into(),
            code: Some(code.into()),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HealthResponse {
    pub status: &'static str,
    pub service: &'static str,
    pub version: &'static str,
    pub pid: u32,
}

// ---------------------------------------------------------------------------
// Validation
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ValidationError {
    UnsupportedVersion(u32),
    EmptyEventId,
    EmptyRunId,
    IdentifierTooLong(&'static str),
    IdentifierHasControlChars(&'static str),
    ZeroTotal,
    CurrentExceedsTotal { current: u64, total: u64 },
    MessageTooLong,
    InvalidData,
}

impl fmt::Display for ValidationError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedVersion(v) => {
                write!(f, "unsupported event version {v}; expected {EVENT_VERSION}")
            }
            Self::EmptyEventId => f.write_str("event_id must not be empty"),
            Self::EmptyRunId => f.write_str("run_id must not be empty"),
            Self::IdentifierTooLong(field) => {
                write!(f, "{field} must be at most 200 characters")
            }
            Self::IdentifierHasControlChars(field) => {
                write!(f, "{field} must not contain control characters")
            }
            Self::ZeroTotal => f.write_str("progress.total must be greater than zero"),
            Self::CurrentExceedsTotal { current, total } => {
                write!(
                    f,
                    "progress.current ({current}) exceeds progress.total ({total})"
                )
            }
            Self::MessageTooLong => {
                write!(f, "message must be at most {MAX_MESSAGE_CHARS} characters")
            }
            Self::InvalidData => f.write_str("data must be a JSON object"),
        }
    }
}

impl std::error::Error for ValidationError {}

fn validate_identifier(field: &'static str, value: &str) -> Result<(), ValidationError> {
    if value.is_empty() {
        return Err(match field {
            "event_id" => ValidationError::EmptyEventId,
            _ => ValidationError::EmptyRunId,
        });
    }
    if value.chars().count() > 200 {
        return Err(ValidationError::IdentifierTooLong(field));
    }
    if value.chars().any(|c| c.is_control()) {
        return Err(ValidationError::IdentifierHasControlChars(field));
    }
    Ok(())
}

/// Validates transport-independent invariants of one event.
pub fn validate_event(event: &Event) -> Result<(), ValidationError> {
    if event.version != EVENT_VERSION {
        return Err(ValidationError::UnsupportedVersion(event.version));
    }
    validate_identifier("event_id", &event.event_id)?;
    validate_identifier("run_id", &event.run_id)?;
    if event.message.chars().count() > MAX_MESSAGE_CHARS {
        return Err(ValidationError::MessageTooLong);
    }
    if event.data.as_ref().is_some_and(|data| !data.is_object()) {
        return Err(ValidationError::InvalidData);
    }
    if let Some(progress) = &event.progress
        && let Some(total) = progress.total
    {
        if total == 0 {
            return Err(ValidationError::ZeroTotal);
        }
        if progress.current > total {
            return Err(ValidationError::CurrentExceedsTotal {
                current: progress.current,
                total,
            });
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Local file / environment helpers
// ---------------------------------------------------------------------------

/// Returns the iProgress data directory.
///
/// `IPROGRESS_DATA_DIR` wins. On Windows the default is
/// `%LOCALAPPDATA%\iProgress`; elsewhere `$XDG_DATA_HOME/iprogress` with
/// `~/.local/share/iprogress` as fallback.
pub fn data_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("IPROGRESS_DATA_DIR") {
        return PathBuf::from(dir);
    }
    #[cfg(windows)]
    {
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            return PathBuf::from(local).join("iProgress");
        }
    }
    if let Some(xdg) = std::env::var_os("XDG_DATA_HOME") {
        return PathBuf::from(xdg).join("iprogress");
    }
    if let Some(home) = std::env::var_os("HOME") {
        return PathBuf::from(home)
            .join(".local")
            .join("share")
            .join("iprogress");
    }
    std::env::temp_dir().join("iprogress")
}

pub fn token_path_in(dir: &Path) -> PathBuf {
    dir.join("token")
}

pub fn token_path() -> PathBuf {
    token_path_in(&data_dir())
}

/// Loads the bearer token, returning `None` when it does not exist yet.
pub fn load_token() -> Option<String> {
    fs::read_to_string(token_path())
        .ok()
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
}

/// Reads the token or creates a new one with a cryptographically random value.
///
/// The data directory is created on demand. On Unix the directory is mode 0700
/// and the token file 0600; on Windows the file inherits the current user's
/// profile ACL, which is not accessible to other non-admin users.
pub fn load_or_create_token(dir: &Path) -> io::Result<String> {
    create_private_dir(dir)?;
    let path = token_path_in(dir);
    match fs::read_to_string(&path) {
        Ok(existing) => {
            let token = existing.trim().to_string();
            if !token.is_empty() {
                return Ok(token);
            }
            // An empty token file would make the daemon accept an empty
            // bearer token. Treat it as a leftover from an interrupted write
            // and replace it, after a short grace period for a concurrent
            // writer.
            std::thread::sleep(std::time::Duration::from_millis(10));
            let still_empty = fs::read_to_string(&path)
                .map(|raw| raw.trim().is_empty())
                .unwrap_or(false);
            if still_empty {
                match fs::remove_file(&path) {
                    Ok(()) => {}
                    Err(err) if err.kind() == io::ErrorKind::NotFound => {}
                    Err(err) => return Err(err),
                }
            }
        }
        Err(err) if err.kind() == io::ErrorKind::NotFound => {}
        Err(err) => return Err(err),
    }

    let token = format!(
        "{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    );
    // Write the complete token to a private temp file first so no reader can
    // observe a partially written token, then publish it without replacing an
    // existing file. Only the winner of the race returns its own token; every
    // other process adopts the published file.
    let tmp = dir.join(format!(
        "token.tmp.{}.{}",
        std::process::id(),
        uuid::Uuid::new_v4().simple()
    ));
    write_token_file(&tmp, &token)?;
    let published = match fs::hard_link(&tmp, &path) {
        Ok(()) => Ok(true),
        Err(err) if err.kind() == io::ErrorKind::AlreadyExists => Ok(false),
        Err(_) => {
            // Some filesystems do not support hard links. Fall back to an
            // exclusive create of the destination file.
            match write_token_file(&path, &token) {
                Ok(()) => Ok(true),
                Err(err) if err.kind() == io::ErrorKind::AlreadyExists => Ok(false),
                Err(err) => Err(err),
            }
        }
    };
    let _ = fs::remove_file(&tmp);
    if published? {
        return Ok(token);
    }
    read_published_token(&path)
}

fn write_token_file(path: &Path, token: &str) -> io::Result<()> {
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    file.write_all(format!("{token}\n").as_bytes())?;
    file.sync_all()
}

/// Reads a token published by another process, tolerating the brief window
/// where a fallback writer has created the file but not finished writing it.
fn read_published_token(path: &Path) -> io::Result<String> {
    for attempt in 0..20 {
        match fs::read_to_string(path) {
            Ok(raw) => {
                let token = raw.trim();
                if !token.is_empty() {
                    return Ok(token.to_string());
                }
            }
            Err(err) if err.kind() == io::ErrorKind::NotFound => {}
            Err(err) => return Err(err),
        }
        if attempt < 19 {
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }
    Err(io::Error::new(
        io::ErrorKind::InvalidData,
        "token file exists but is empty",
    ))
}

pub fn create_private_dir(dir: &Path) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = fs::metadata(dir)?.permissions();
        perms.set_mode(0o700);
        fs::set_permissions(dir, perms)?;
    }
    Ok(())
}

/// TCP port used by the daemon. `IPROGRESS_PORT` exists for tests and
/// non-default installs; production defaults to 43127.
pub fn port() -> u16 {
    std::env::var("IPROGRESS_PORT")
        .ok()
        .and_then(|v| v.parse::<u16>().ok())
        .filter(|p| *p != 0)
        .unwrap_or(DEFAULT_PORT)
}

/// Base URL used by SDKs, viewers and the CLI.
pub fn base_url() -> String {
    if let Ok(url) = std::env::var("IPROGRESS_URL") {
        let url = url.trim().trim_end_matches('/').to_string();
        if !url.is_empty() {
            return url;
        }
    }
    format!("http://127.0.0.1:{}", port())
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn fixture(name: &str) -> Event {
        let path = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../contracts/v1/fixtures")
            .join(name);
        let raw =
            fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
        serde_json::from_str(&raw).unwrap_or_else(|e| panic!("parse {}: {e}", path.display()))
    }

    #[test]
    fn contract_fixtures_round_trip() {
        for name in [
            "run-started.json",
            "progress-updated.json",
            "log.json",
            "run-completed.json",
            "run-failed.json",
        ] {
            let event = fixture(name);
            validate_event(&event).unwrap_or_else(|e| panic!("{name}: {e}"));
            let encoded = serde_json::to_string(&event).unwrap();
            let decoded: Event = serde_json::from_str(&encoded).unwrap();
            assert_eq!(event, decoded, "{name}");
            assert_eq!(decoded.version, EVENT_VERSION);
        }
    }

    #[test]
    fn rejects_invalid_progress() {
        let mut event = Event::new("run", EventType::ProgressUpdated, "x")
            .with_progress(Progress::new(11, Some(10), None));
        assert!(matches!(
            validate_event(&event),
            Err(ValidationError::CurrentExceedsTotal { .. })
        ));
        event.progress = Some(Progress::new(0, Some(0), None));
        assert_eq!(validate_event(&event), Err(ValidationError::ZeroTotal));
    }

    #[test]
    fn rejects_unknown_version_and_empty_ids() {
        let mut event = Event::new("run", EventType::Log, "x");
        event.version = 2;
        assert_eq!(
            validate_event(&event),
            Err(ValidationError::UnsupportedVersion(2))
        );
        let event = Event::new("", EventType::Log, "x");
        assert_eq!(validate_event(&event), Err(ValidationError::EmptyRunId));
        let mut event = Event::new("run", EventType::Log, "x");
        event.data = Some(serde_json::json!([1, 2, 3]));
        assert_eq!(validate_event(&event), Err(ValidationError::InvalidData));
    }

    #[test]
    fn rejects_overlong_message_unknown_fields_and_missing_message() {
        let mut event = Event::new("run", EventType::Log, "x".repeat(MAX_MESSAGE_CHARS + 1));
        assert_eq!(validate_event(&event), Err(ValidationError::MessageTooLong));
        event.message = "x".repeat(MAX_MESSAGE_CHARS);
        validate_event(&event).unwrap();

        let missing_message = r#"{
            "version": 1,
            "event_id": "e1",
            "run_id": "r1",
            "type": "log",
            "timestamp": "2026-01-01T00:00:00Z"
        }"#;
        assert!(serde_json::from_str::<Event>(missing_message).is_err());

        let unknown_field = r#"{
            "version": 1,
            "event_id": "e1",
            "run_id": "r1",
            "type": "log",
            "timestamp": "2026-01-01T00:00:00Z",
            "message": "x",
            "extra": true
        }"#;
        assert!(serde_json::from_str::<Event>(unknown_field).is_err());

        let unknown_progress_field = r#"{
            "version": 1,
            "event_id": "e1",
            "run_id": "r1",
            "type": "log",
            "timestamp": "2026-01-01T00:00:00Z",
            "message": "x",
            "progress": { "current": 1, "extra": 2 }
        }"#;
        assert!(serde_json::from_str::<Event>(unknown_progress_field).is_err());
    }

    #[test]
    fn stored_event_round_trips_with_flattened_event() {
        let stored = StoredEvent {
            seq: 3,
            event: fixture("progress-updated.json"),
        };
        let encoded = serde_json::to_string(&stored).unwrap();
        let decoded: StoredEvent = serde_json::from_str(&encoded).unwrap();
        assert_eq!(stored, decoded);
    }

    #[test]
    fn progress_fraction_and_percent() {
        let p = Progress::new(3, Some(4), None);
        assert_eq!(p.percent(), Some(75.0));
        assert!((p.fraction().unwrap() - 0.75).abs() < f32::EPSILON);
        assert_eq!(Progress::new(3, None, None).fraction(), None);
    }

    #[test]
    fn event_json_uses_contract_type_name() {
        let event = Event::new("run-1", EventType::RunStarted, "demo");
        let value = serde_json::to_value(&event).unwrap();
        assert_eq!(value["type"], json!("run.started"));
        assert_eq!(value["version"], json!(1));
    }

    #[test]
    fn token_is_stable_and_private() {
        let dir = std::env::temp_dir().join(format!("iprogress-test-{}", uuid::Uuid::new_v4()));
        let first = load_or_create_token(&dir).unwrap();
        let second = load_or_create_token(&dir).unwrap();
        assert_eq!(first, second);
        assert!(first.len() >= 32);
        assert_eq!(load_or_create_token(&dir).unwrap(), first);
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn empty_token_file_is_replaced_with_a_real_token() {
        let dir = std::env::temp_dir().join(format!("iprogress-test-{}", uuid::Uuid::new_v4()));
        create_private_dir(&dir).unwrap();
        fs::write(token_path_in(&dir), "   \n").unwrap();
        let token = load_or_create_token(&dir).unwrap();
        assert!(token.len() >= 32);
        assert_eq!(load_or_create_token(&dir).unwrap(), token);
        assert_eq!(
            fs::read_to_string(token_path_in(&dir)).unwrap().trim(),
            token
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn concurrent_token_creation_agrees_on_one_token() {
        let dir = std::env::temp_dir().join(format!("iprogress-test-{}", uuid::Uuid::new_v4()));
        create_private_dir(&dir).unwrap();
        let handles: Vec<_> = (0..8)
            .map(|_| {
                let dir = dir.clone();
                std::thread::spawn(move || load_or_create_token(&dir).unwrap())
            })
            .collect();
        let tokens: Vec<String> = handles.into_iter().map(|h| h.join().unwrap()).collect();
        assert!(tokens.iter().all(|token| *token == tokens[0]));
        assert!(!tokens[0].is_empty());
        let _ = fs::remove_dir_all(&dir);
    }
}
