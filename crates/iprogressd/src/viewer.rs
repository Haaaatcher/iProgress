//! Starts and stops the standalone viewer process.

use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};
use tracing::{info, warn};

/// Minimum delay between spawn attempts (including retries after a failure).
const RESPAWN_COOLDOWN: Duration = Duration::from_secs(3);

pub struct ViewerSupervisor {
    enabled: bool,
    data_dir: PathBuf,
    token: String,
    port: u16,
    child: Option<Child>,
    last_spawn: Option<Instant>,
    last_active: bool,
    last_leased: bool,
    retry_spawn: bool,
    warned_missing: Option<Instant>,
}

impl ViewerSupervisor {
    pub fn new(enabled: bool, data_dir: PathBuf, token: String, port: u16) -> Self {
        Self {
            enabled,
            data_dir,
            token,
            port,
            child: None,
            last_spawn: None,
            last_active: false,
            last_leased: false,
            retry_spawn: false,
            warned_missing: None,
        }
    }

    /// Called from the daemon maintenance loop. `active` is the number of
    /// running tasks; `leased` means a host plugin currently owns the display.
    ///
    /// The viewer has no lifetime timer: once started it stays open until the
    /// user closes it or a lease takes over. We only start it when a run
    /// begins, when a lease ends while a run is still active, or when a
    /// previous spawn attempt failed. A viewer the user closed is not
    /// respawned for the same run.
    pub fn tick(&mut self, active: usize, leased: bool) {
        self.reap();

        let active_now = active > 0;
        let was_active = self.last_active;
        let was_leased = self.last_leased;
        self.last_active = active_now;
        self.last_leased = leased;

        if !self.enabled {
            self.stop();
            self.retry_spawn = false;
            return;
        }

        if leased {
            // A host plugin is drawing progress; the standalone viewer must not
            // compete with it.
            self.stop();
            return;
        }

        if self.child.is_some() || !active_now {
            return;
        }

        let run_just_started = !was_active && active_now;
        let lease_just_ended = was_leased && !leased;
        if !(run_just_started || lease_just_ended || self.retry_spawn) {
            // The viewer was closed by the user during this run; leave it closed.
            return;
        }
        if let Some(last) = self.last_spawn
            && last.elapsed() < RESPAWN_COOLDOWN
        {
            // Remember that a spawn is still owed; the lease-ended transition
            // only lasts for one tick, so dropping it here would strand the
            // viewer until the next run.
            self.retry_spawn = true;
            return;
        }
        self.last_spawn = Some(Instant::now());
        self.retry_spawn = !self.spawn();
    }

    pub fn stop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
            info!("viewer stopped");
        }
    }

    fn reap(&mut self) {
        let exited = match self.child.as_mut() {
            Some(child) => match child.try_wait() {
                Ok(Some(status)) => {
                    info!(?status, "viewer exited");
                    true
                }
                Ok(None) => false,
                Err(error) => {
                    warn!(%error, "failed to poll viewer process");
                    true
                }
            },
            None => false,
        };
        if exited {
            self.child = None;
        }
    }

    fn spawn(&mut self) -> bool {
        let Some(binary) = viewer_binary() else {
            self.warn_missing("viewer binary not found");
            return false;
        };
        let mut command = Command::new(&binary);
        command
            .env("IPROGRESS_DATA_DIR", &self.data_dir)
            .env("IPROGRESS_PORT", self.port.to_string())
            .env("IPROGRESS_URL", format!("http://127.0.0.1:{}", self.port))
            .env("IPROGRESS_TOKEN", &self.token)
            .env("IPROGRESS_VIEWER_MANAGED", "1")
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            // DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP: the viewer must
            // survive its parent shell and must not share the daemon console.
            command.creation_flags(0x0000_0008 | 0x0000_0200);
        }
        match command.spawn() {
            Ok(child) => {
                info!(pid = child.id(), path = %binary.display(), "viewer started");
                self.child = Some(child);
                true
            }
            Err(error) => {
                self.warn_missing(&format!(
                    "failed to start viewer at {}: {error}",
                    binary.display()
                ));
                false
            }
        }
    }

    fn warn_missing(&mut self, message: &str) {
        let now = Instant::now();
        if self
            .warned_missing
            .is_some_and(|last| now.duration_since(last) < Duration::from_secs(60))
        {
            return;
        }
        self.warned_missing = Some(now);
        warn!("{message}; progress will still be available via HTTP/CLI");
    }
}

fn viewer_binary() -> Option<PathBuf> {
    if let Some(path) = std::env::var_os("IPROGRESS_VIEWER_BIN") {
        return Some(PathBuf::from(path));
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let name = if cfg!(windows) {
            "iprogress-viewer.exe"
        } else {
            "iprogress-viewer"
        };
        let candidate = dir.join(name);
        if candidate.exists() {
            return Some(candidate);
        }
    }
    Some(PathBuf::from(if cfg!(windows) {
        "iprogress-viewer.exe"
    } else {
        "iprogress-viewer"
    }))
}

pub fn viewer_disabled_by_env() -> bool {
    matches!(
        std::env::var("IPROGRESS_DISABLE_VIEWER")
            .unwrap_or_default()
            .to_ascii_lowercase()
            .as_str(),
        "1" | "true" | "yes" | "on"
    )
}
