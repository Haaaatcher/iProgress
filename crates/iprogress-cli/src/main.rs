//! `iprogress` - the read-only local CLI used by the iProgress Skill.
//!
//! The CLI is deliberately small: it starts `iprogressd` when needed and
//! queries the same loopback HTTP API that the SDKs and viewer use. It never
//! writes progress events and never prints the bearer token.

use anyhow::{Context, Result, bail};
use chrono::{DateTime, SecondsFormat, Utc};
use iprogress_core::{
    ErrorBody, ListRunsResponse, Progress, RunEventsResponse, RunStatus, RunSummary, StoredEvent,
    UiSnapshot, base_url, create_private_dir, data_dir, load_token,
};
use serde::{Serialize, de::DeserializeOwned};
use serde_json::json;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Duration;

const EVENTS_DEFAULT_LIMIT: usize = 100;

fn main() {
    if let Err(error) = run() {
        eprintln!("error: {error:#}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let options = Options::parse()?;
    match options.command {
        CliCommand::Help => {
            print!("{}", help_text());
            return Ok(());
        }
        CliCommand::Version => {
            println!("iprogress {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        _ => {}
    }

    let service = Service::new();
    service.ensure(options.no_start)?;
    match options.command {
        CliCommand::Help | CliCommand::Version => unreachable!(),
        CliCommand::Ensure => {
            if options.json {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&json!({
                        "status": "ok",
                        "url": service.base,
                    }))?
                );
            } else {
                println!("iprogressd ready at {}", service.base);
            }
        }
        CliCommand::Runs { status, limit } => {
            let path = runs_path(status.as_deref(), limit)?;
            let response: ListRunsResponse = service.get(&path)?;
            if options.json {
                print_json(&response)?;
            } else {
                print_runs(&response.runs);
            }
        }
        CliCommand::Run { run_id } => {
            let run: RunSummary = service.get(&format!("/v1/runs/{}", urlencode(&run_id)))?;
            if options.json {
                print_json(&run)?;
            } else {
                print_runs(std::slice::from_ref(&run));
            }
        }
        CliCommand::Events {
            run_id,
            since_seq,
            limit,
            all,
        } => {
            let mut path = format!("/v1/runs/{}/events", urlencode(&run_id));
            if let Some(seq) = since_seq {
                path.push_str(&format!("?since_seq={seq}"));
            }
            let response: RunEventsResponse = service.get(&path)?;
            let total = response.events.len();
            let events = if all {
                response.events
            } else {
                let keep = limit.min(total);
                response.events.into_iter().skip(total - keep).collect()
            };
            if options.json {
                print_json(&EventsOutput {
                    run_id,
                    total,
                    truncated: !all && events.len() < total,
                    events,
                })?;
            } else {
                print_events(&run_id, total, &events, !all && events.len() < total);
            }
        }
        CliCommand::Snapshot => {
            let snapshot: UiSnapshot = service.get("/v1/ui-snapshot")?;
            if options.json {
                print_json(&snapshot)?;
            } else {
                println!(
                    "{} active run(s), {} retained run(s), generated {}",
                    snapshot.active_count,
                    snapshot.runs.len(),
                    format_time(snapshot.generated_at)
                );
                print_runs(&snapshot.runs);
            }
        }
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Argument parsing
// ---------------------------------------------------------------------------

#[derive(Debug)]
struct Options {
    command: CliCommand,
    json: bool,
    no_start: bool,
}

#[derive(Debug)]
enum CliCommand {
    Help,
    Version,
    Ensure,
    Runs {
        status: Option<String>,
        limit: Option<usize>,
    },
    Run {
        run_id: String,
    },
    Events {
        run_id: String,
        since_seq: Option<u64>,
        limit: usize,
        all: bool,
    },
    Snapshot,
}

impl Options {
    fn parse() -> Result<Self> {
        let mut json = false;
        let mut no_start = false;
        let mut command: Option<String> = None;
        let mut positional: Vec<String> = Vec::new();
        let mut status: Option<String> = None;
        let mut limit: Option<usize> = None;
        let mut since_seq: Option<u64> = None;
        let mut all = false;
        let mut args = std::env::args().skip(1);

        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--json" => json = true,
                "--no-start" => no_start = true,
                "--all" => all = true,
                "--help" | "-h" => {
                    return Ok(Self {
                        command: CliCommand::Help,
                        json,
                        no_start,
                    });
                }
                "--version" | "-V" => {
                    return Ok(Self {
                        command: CliCommand::Version,
                        json,
                        no_start,
                    });
                }
                "--status" => {
                    status = Some(args.next().context("--status requires a value")?);
                }
                "--limit" => {
                    let value = args.next().context("--limit requires a number")?;
                    limit = Some(
                        value
                            .parse()
                            .context("--limit must be a positive integer")?,
                    );
                }
                "--since-seq" => {
                    let value = args.next().context("--since-seq requires a number")?;
                    since_seq = Some(value.parse().context("--since-seq must be an integer")?);
                }
                value if value.starts_with("--status=") => {
                    status = Some(value["--status=".len()..].to_string());
                }
                value if value.starts_with("--limit=") => {
                    limit = Some(
                        value["--limit=".len()..]
                            .parse()
                            .context("--limit must be a positive integer")?,
                    );
                }
                value if value.starts_with("--since-seq=") => {
                    since_seq = Some(
                        value["--since-seq=".len()..]
                            .parse()
                            .context("--since-seq must be an integer")?,
                    );
                }
                value if value.starts_with('-') => bail!("unknown option: {value}"),
                value => {
                    if command.is_none() {
                        command = Some(value.to_string());
                    } else {
                        positional.push(value.to_string());
                    }
                }
            }
        }

        let Some(name) = command else {
            return Ok(Self {
                command: CliCommand::Help,
                json,
                no_start,
            });
        };
        let command = match name.as_str() {
            "ensure" => {
                expect_positionals(&positional, 0, "ensure")?;
                CliCommand::Ensure
            }
            "snapshot" => {
                expect_positionals(&positional, 0, "snapshot")?;
                CliCommand::Snapshot
            }
            "runs" => {
                expect_positionals(&positional, 0, "runs")?;
                if let Some(status) = status.as_deref()
                    && !matches!(status, "running" | "completed" | "failed")
                {
                    bail!("--status must be running, completed or failed");
                }
                if limit.is_some_and(|limit| limit == 0) {
                    bail!("--limit must be greater than zero");
                }
                CliCommand::Runs { status, limit }
            }
            "run" => {
                expect_positionals(&positional, 1, "run <run_id>")?;
                CliCommand::Run {
                    run_id: positional[0].clone(),
                }
            }
            "events" => {
                expect_positionals(&positional, 1, "events <run_id>")?;
                if limit.is_some_and(|limit| limit == 0) {
                    bail!("--limit must be greater than zero");
                }
                CliCommand::Events {
                    run_id: positional[0].clone(),
                    since_seq,
                    limit: limit.unwrap_or(EVENTS_DEFAULT_LIMIT),
                    all,
                }
            }
            other => bail!("unknown command: {other} (try --help)"),
        };
        Ok(Self {
            command,
            json,
            no_start,
        })
    }
}

fn expect_positionals(positional: &[String], expected: usize, usage: &str) -> Result<()> {
    if positional.len() != expected {
        bail!("usage: iprogress {usage} [options]");
    }
    Ok(())
}

fn runs_path(status: Option<&str>, limit: Option<usize>) -> Result<String> {
    if let Some(status) = status
        && !matches!(status, "running" | "completed" | "failed")
    {
        bail!("--status must be running, completed or failed");
    }
    let mut params = Vec::new();
    if let Some(status) = status {
        params.push(format!("status={status}"));
    }
    if let Some(limit) = limit {
        params.push(format!("limit={limit}"));
    }
    Ok(if params.is_empty() {
        "/v1/runs".to_string()
    } else {
        format!("/v1/runs?{}", params.join("&"))
    })
}

// ---------------------------------------------------------------------------
// HTTP client and service lifecycle
// ---------------------------------------------------------------------------

struct Service {
    http: reqwest::blocking::Client,
    base: String,
}

impl Service {
    fn new() -> Self {
        let http = reqwest::blocking::Client::builder()
            .timeout(Duration::from_secs(5))
            .build()
            .expect("build local HTTP client");
        Self {
            http,
            base: base_url(),
        }
    }

    fn token() -> Result<String> {
        if let Ok(token) = std::env::var("IPROGRESS_TOKEN") {
            let token = token.trim().to_string();
            if !token.is_empty() {
                return Ok(token);
            }
        }
        load_token().context("bearer token not found; start iprogressd once to create it")
    }

    fn health(&self) -> bool {
        let Ok(token) = Self::token() else {
            return false;
        };
        self.http
            .get(format!("{}/v1/health", self.base))
            .bearer_auth(token)
            .timeout(Duration::from_millis(700))
            .send()
            .map(|response| response.status().is_success())
            .unwrap_or(false)
    }

    fn ensure(&self, no_start: bool) -> Result<()> {
        if self.health() {
            return Ok(());
        }
        if no_start {
            bail!(
                "iprogressd is not reachable at {}; remove --no-start or start it manually",
                self.base
            );
        }
        let Some(port) = local_base_port(&self.base) else {
            bail!(
                "iprogressd is not reachable at {}; automatic start only supports loopback HTTP URLs",
                self.base
            );
        };
        spawn_daemon(port)?;
        for _ in 0..40 {
            std::thread::sleep(Duration::from_millis(200));
            if self.health() {
                return Ok(());
            }
        }
        bail!(
            "iprogressd did not become healthy at {}; see {}",
            self.base,
            data_dir().join("daemon.log").display()
        )
    }

    fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        let token = Self::token()?;
        let url = format!("{}{}", self.base, path);
        let response = self
            .http
            .get(&url)
            .bearer_auth(token)
            .send()
            .with_context(|| format!("cannot reach iprogressd at {}", self.base))?;
        let status = response.status();
        let bytes = response.bytes().context("read response from iprogressd")?;
        if !status.is_success() {
            let message = serde_json::from_slice::<ErrorBody>(&bytes)
                .map(|body| body.error)
                .unwrap_or_else(|_| String::from_utf8_lossy(&bytes).to_string());
            bail!("iprogressd returned {status}: {message}");
        }
        serde_json::from_slice(&bytes).context("decode iprogressd response")
    }
}

fn local_base_port(base: &str) -> Option<u16> {
    let url = reqwest::Url::parse(base).ok()?;
    if url.scheme() != "http" {
        return None;
    }
    let host = url.host_str()?;
    if !matches!(host, "127.0.0.1" | "localhost" | "::1" | "[::1]") {
        return None;
    }
    Some(url.port().unwrap_or(80))
}

fn spawn_daemon(port: u16) -> Result<()> {
    let binary = daemon_binary();
    let dir = data_dir();
    create_private_dir(&dir)?;
    let log_path = dir.join("daemon.log");
    let log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&log_path)
        .ok();
    let stderr = log
        .as_ref()
        .and_then(|file| file.try_clone().ok())
        .map(Stdio::from)
        .unwrap_or_else(Stdio::null);
    let stdout = log
        .as_ref()
        .and_then(|file| file.try_clone().ok())
        .map(Stdio::from)
        .unwrap_or_else(Stdio::null);
    let mut command = Command::new(&binary);
    command
        .env("IPROGRESS_DATA_DIR", &dir)
        .env("IPROGRESS_PORT", port.to_string())
        .stdin(Stdio::null())
        .stdout(stdout)
        .stderr(stderr);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x0000_0008 | 0x0000_0200);
    }
    let child = command
        .spawn()
        .with_context(|| format!("spawn {}", binary.display()))?;
    eprintln!(
        "iProgress: started iprogressd (pid {}, log {})",
        child.id(),
        log_path.display()
    );
    Ok(())
}

fn daemon_binary() -> PathBuf {
    if let Some(path) = std::env::var_os("IPROGRESS_DAEMON_BIN") {
        return PathBuf::from(path);
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        let name = if cfg!(windows) {
            "iprogressd.exe"
        } else {
            "iprogressd"
        };
        let candidate = dir.join(name);
        if candidate.exists() {
            return candidate;
        }
    }
    PathBuf::from(if cfg!(windows) {
        "iprogressd.exe"
    } else {
        "iprogressd"
    })
}

fn urlencode(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(byte as char)
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

// ---------------------------------------------------------------------------
// Output
// ---------------------------------------------------------------------------

#[derive(Serialize)]
struct EventsOutput {
    run_id: String,
    total: usize,
    truncated: bool,
    events: Vec<StoredEvent>,
}

fn print_json(value: &impl Serialize) -> Result<()> {
    println!("{}", serde_json::to_string_pretty(value)?);
    Ok(())
}

fn print_runs(runs: &[RunSummary]) {
    if runs.is_empty() {
        println!("No runs.");
        return;
    }
    for (index, run) in runs.iter().enumerate() {
        if index > 0 {
            println!();
        }
        println!("{}  {}", status_label(&run.status), run.title);
        println!("  run_id:   {}", run.run_id);
        println!("  progress: {}", progress_text(run.progress.as_ref()));
        println!("  updated:  {}", format_time(run.updated_at));
        if !run.message.trim().is_empty() && run.message != run.title {
            println!("  message:  {}", truncate(&run.message, 160));
        }
        println!("  events:   {}", run.event_count);
    }
}

fn print_events(run_id: &str, total: usize, events: &[StoredEvent], truncated: bool) {
    println!("Run {run_id}: {total} event(s)");
    if truncated {
        println!(
            "Showing the latest {}, use --all for the complete history.",
            events.len()
        );
    }
    for stored in events {
        let progress = stored
            .event
            .progress
            .as_ref()
            .map(|progress| format!(" [{}]", progress_text(Some(progress))))
            .unwrap_or_default();
        println!(
            "#{:<5} {:<17} {}{}  {}",
            stored.seq,
            stored.event.event_type.as_str(),
            format_time(stored.event.timestamp),
            progress,
            truncate(&stored.event.message, 160)
        );
    }
}

fn status_label(status: &RunStatus) -> &'static str {
    match status {
        RunStatus::Running => "RUNNING  ",
        RunStatus::Completed => "COMPLETED",
        RunStatus::Failed => "FAILED   ",
    }
}

fn progress_text(progress: Option<&Progress>) -> String {
    let Some(progress) = progress else {
        return "-".to_string();
    };
    let unit = progress
        .unit
        .as_deref()
        .filter(|unit| !unit.is_empty())
        .map(|unit| format!(" {unit}"))
        .unwrap_or_default();
    match progress.total {
        Some(total) => {
            let percent = progress.percent().unwrap_or(0.0);
            format!("{} / {}{} ({percent:.0}%)", progress.current, total, unit)
        }
        None => format!("{}{}", progress.current, unit),
    }
}

fn format_time(time: DateTime<Utc>) -> String {
    time.to_rfc3339_opts(SecondsFormat::Secs, true)
}

fn truncate(text: &str, max_chars: usize) -> String {
    let mut chars = text.chars();
    let mut out: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() {
        out.push_str("...");
    }
    out
}

fn help_text() -> &'static str {
    "iprogress - read-only CLI for local iProgress runs\n\
     \n\
     Usage: iprogress <command> [options]\n\
     \n\
     Commands:\n\
       ensure                         Start iprogressd if needed\n\
       runs                           List runs\n\
       run <run_id>                   Show one run\n\
       events <run_id>                Show event history\n\
       snapshot                       Show the UI snapshot\n\
     \n\
     Options:\n\
       --json                         Machine-readable output (stdout)\n\
       --status <running|completed|failed>   Filter runs\n\
       --limit <n>                    Limit runs, or events (default 100)\n\
       --since-seq <n>                Events with sequence greater than n\n\
       --all                          Return all events instead of the latest 100\n\
       --no-start                     Do not start iprogressd automatically\n\
       -h, --help                     Print help\n\
       -V, --version                  Print version\n\
     \n\
     Environment: IPROGRESS_URL, IPROGRESS_PORT, IPROGRESS_DATA_DIR,\n\
                  IPROGRESS_TOKEN, IPROGRESS_DAEMON_BIN\n"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn event_limit_keeps_latest_events() {
        let events: Vec<u64> = (1..=5).collect();
        let total = events.len();
        let keep = 2usize.min(total);
        let tail: Vec<u64> = events.into_iter().skip(total - keep).collect();
        assert_eq!(tail, vec![4, 5]);
    }

    #[test]
    fn progress_text_formats_known_and_unknown_totals() {
        assert_eq!(
            progress_text(Some(&Progress::new(5, Some(10), Some("files".into())))),
            "5 / 10 files (50%)"
        );
        assert_eq!(
            progress_text(Some(&Progress::new(3, None, Some("steps".into())))),
            "3 steps"
        );
        assert_eq!(progress_text(None), "-");
    }

    #[test]
    fn urlencode_escapes_path_segments() {
        assert_eq!(urlencode("a b/c"), "a%20b%2Fc");
        assert_eq!(urlencode("abc-123_."), "abc-123_.");
    }

    #[test]
    fn local_base_port_only_accepts_loopback_http_urls() {
        assert_eq!(local_base_port("http://127.0.0.1:5000"), Some(5000));
        assert_eq!(local_base_port("http://localhost:43127"), Some(43127));
        assert_eq!(local_base_port("http://127.0.0.1"), Some(80));
        assert_eq!(local_base_port("http://192.168.1.5:5000"), None);
        assert_eq!(local_base_port("https://example.com"), None);
        assert_eq!(local_base_port("not a url"), None);
    }
}
