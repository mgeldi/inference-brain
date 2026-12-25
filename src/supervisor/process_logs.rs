//! Watching a child's output: each line is filtered into the raw logs, echoed to the terminal
//! when the daemon is not quiet, and read for the start-up markers that advance readiness.

use crate::platform::stdio::{error_line, out_line};
use crate::protocol::status::TransitionPhase;
use crate::raw_logs::{LogRole, LogSource, LogStream, RawLogStore};
use crate::readiness::LaunchReporter;
use crate::sync::LockExt;
use crate::telemetry::{EventKind, EventSeverity};
use crate::units::Pid;
use std::io::{BufRead, BufReader, Read};
use std::process::Child;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const ROUTINE_ENDPOINT_PATHS: [&str; 5] = ["/slots", "/health", "/metrics", "/props", "/v1/models"];
const IMPORTANT_LOG_TERMS: [&str; 13] = [
    "error",
    "warn",
    "fail",
    "panic",
    "exception",
    "abort",
    "cuda",
    "vram",
    "loaded",
    "loading",
    "ready",
    "main loop",
    "update_slots",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum TerminalLogStream {
    Stdout,
    Stderr,
}

fn terminal_echo_for_child_log(
    stream: LogStream,
    terminal_output: bool,
) -> Option<TerminalLogStream> {
    if !terminal_output {
        return None;
    }
    match stream {
        LogStream::Stdout => Some(TerminalLogStream::Stdout),
        LogStream::Stderr => Some(TerminalLogStream::Stderr),
    }
}

fn should_capture_child_log(line: &str) -> bool {
    if is_routine_slots_idle_log(line) || is_ninfer_throughput_record(line) {
        return false;
    }
    !is_routine_endpoint_poll(line) || has_important_log_signal(line)
}

/// How often one of NInfer's throughput lines is kept in the raw logs as a trace of them.
const THROUGHPUT_TRACE_INTERVAL: Duration = Duration::from_secs(30);

/// Lets one throughput line through per [`THROUGHPUT_TRACE_INTERVAL`].
#[derive(Default)]
struct ThroughputTrace {
    last_kept: Option<Instant>,
}

impl ThroughputTrace {
    fn keep(&mut self, line: &str, now: Instant) -> bool {
        if !is_ninfer_throughput_record(line) {
            return false;
        }
        let due = self
            .last_kept
            .is_none_or(|last| now.saturating_duration_since(last) >= THROUGHPUT_TRACE_INTERVAL);
        if due {
            self.last_kept = Some(now);
        }
        due
    }
}

/// One of NInfer's throughput records (`--log-stats-interval-ms`, twice a second while it is
/// busy), in either of the forms it writes: the JSON record in the request log, and the plain
/// `throughput | 500 ms | decode …` line on stderr behind the logger's
/// `date time  LEVEL  ` prefix. The live speed is made of the JSON ones, so they are read where
/// they are written, but a line that reaches the raw logs would push the lines worth reading
/// out of its ring.
fn is_ninfer_throughput_record(line: &str) -> bool {
    let line = line.trim_start();
    if line.starts_with('{') {
        return line.contains("ninfer_serve_request_log")
            && serde_json::from_str::<serde_json::Value>(line)
                .is_ok_and(|record| record["event"] == "throughput");
    }
    ninfer_log_message(line).starts_with("throughput | ")
}

/// The message of a line behind NInfer's `2026-09-26 04:22:44.402  INFO  ` prefix; a line
/// that has no such prefix is its own message.
fn ninfer_log_message(line: &str) -> &str {
    let mut rest = line;
    let mut tokens = [""; 3];
    for token in &mut tokens {
        let Some((head, tail)) = rest.split_once(char::is_whitespace) else {
            return line;
        };
        *token = head;
        rest = tail.trim_start();
    }
    let [date, time, level] = tokens;
    let date_shaped = date.len() == 10 && date.as_bytes()[4] == b'-';
    let time_shaped = time.contains(':') && time.contains('.');
    let level_shaped = !level.is_empty() && level.bytes().all(|byte| byte.is_ascii_alphabetic());
    if date_shaped && time_shaped && level_shaped {
        rest
    } else {
        line
    }
}

fn is_routine_slots_idle_log(line: &str) -> bool {
    line.to_ascii_lowercase()
        .contains("update_slots: all slots are idle")
}

fn is_routine_endpoint_poll(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    let mentions_routine_path = ROUTINE_ENDPOINT_PATHS
        .iter()
        .any(|path| lower.contains(path));
    if !mentions_routine_path {
        return false;
    }
    ["get ", "post ", "head ", "options "]
        .iter()
        .any(|method| lower.contains(method))
        || lower.contains("request")
        || lower.contains("http/")
        || lower.contains(" 200 ")
        || lower.ends_with(" 200")
}

fn has_important_log_signal(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    IMPORTANT_LOG_TERMS.iter().any(|term| lower.contains(term))
        || lower
            .split(|ch: char| !ch.is_ascii_digit())
            .filter(|token| token.len() == 3)
            .filter_map(|token| token.parse::<u16>().ok())
            .any(|status| (400..=599).contains(&status))
}

#[derive(Clone)]
pub(super) struct LogWatcherContext {
    pub(super) stream: LogStream,
    pub(super) role: LogRole,
    pub(super) pid: Option<Pid>,
    pub(super) raw_logs: Arc<Mutex<RawLogStore>>,
    /// The launch the lines belong to: its model, start-up state, event log and console.
    pub(super) reporter: LaunchReporter,
    /// Present when this launch can restore a saved prompt cache.
    pub(super) restore: Option<crate::prompt_cache::CacheLaunch>,
}

/// Starts a watcher thread on each of the child's output pipes; `context.stream` is replaced by
/// the pipe's own.
pub(super) fn watch_child_output(child: &mut Child, context: &LogWatcherContext) {
    if let Some(stdout) = child.stdout.take() {
        spawn_log_watcher(stdout, context.on(LogStream::Stdout));
    }
    if let Some(stderr) = child.stderr.take() {
        spawn_log_watcher(stderr, context.on(LogStream::Stderr));
    }
}

fn spawn_log_watcher<R>(reader: R, context: LogWatcherContext)
where
    R: Read + Send + 'static,
{
    std::thread::spawn(move || watch_lines(reader, &context));
}

/// Reads `reader` line by line until it closes: keeps the lines worth reading, and advances the
/// start-up state with the markers in them. A line that is not UTF-8 (a Python engine writes in the
/// machine's code page) is read with its odd bytes replaced: a watcher that ended there would close
/// the engine's pipe and miss the line that says it is ready.
fn watch_lines<R: Read>(reader: R, context: &LogWatcherContext) {
    let mut throughput_trace = ThroughputTrace::default();
    for bytes in BufReader::new(reader).split(b'\n').map_while(Result::ok) {
        let text = String::from_utf8_lossy(&bytes);
        let line = text.strip_suffix('\r').unwrap_or(&text);
        if should_capture_child_log(line) || throughput_trace.keep(line, Instant::now()) {
            context.capture(line);
        }
        if let Some(reason) = context.observe_refusal(line) {
            context.record_refusal(&reason);
        }
        let (event, claimed_restore) = context.observe_startup(line);
        if claimed_restore {
            context.start_cache_restore();
        }
        if let Some(event) = event {
            context.record_startup_marker(event);
        }
    }
}

impl LogWatcherContext {
    fn on(&self, stream: LogStream) -> Self {
        Self {
            stream,
            ..self.clone()
        }
    }

    /// Echoes the line to the terminal (unless the daemon is quiet) and keeps it in the raw logs.
    fn capture(&self, line: &str) {
        match terminal_echo_for_child_log(self.stream, self.reporter.terminal_output) {
            Some(TerminalLogStream::Stdout) => out_line!("{line}"),
            Some(TerminalLogStream::Stderr) => error_line!("{line}"),
            None => {}
        }
        let source = LogSource {
            role: self.role,
            stream: self.stream,
            model: self.reporter.model.clone(),
            pid: self.pid,
        };
        self.raw_logs.lock_recover().record(source, line);
    }

    /// The start-up marker in `line`, if any, and whether it was the "ready" one that claimed the
    /// cache restore. One lock covers observing the marker and claiming the restore, so no
    /// status read can slip between "ready" and "restore pending".
    fn observe_startup(&self, line: &str) -> (Option<String>, bool) {
        let mut progress = self.reporter.progress.lock_recover();
        let event = progress.observe_line(line);
        let ready_marker = event
            .as_deref()
            .is_some_and(|event| event.contains("startup_marker=ready"));
        let claimed = ready_marker && self.restore.is_some() && progress.begin_cache_restore();
        if ready_marker && !claimed && progress.is_ready() {
            progress.publish(TransitionPhase::Ready, None);
        }
        (event, claimed)
    }

    /// The reason `line` states when it is the engine's own refusal of this launch's start
    /// (`readiness::StartupProgress::observe_refusal`): `Some` once per launch.
    fn observe_refusal(&self, line: &str) -> Option<String> {
        self.reporter.progress.lock_recover().observe_refusal(line)
    }

    /// The refusal as an event of the launch: an error, so the window shows it beside the exit.
    fn record_refusal(&self, reason: &str) {
        self.reporter.announce(
            EventKind::ModelStartRefused,
            EventSeverity::Error,
            format!("the engine refused the start: {reason}"),
        );
    }

    fn start_cache_restore(&self) {
        if let Some(restore) = self.restore.clone() {
            crate::readiness::spawn_cache_restore(restore, self.reporter.clone(), None);
        }
    }

    fn record_startup_marker(&self, event: String) {
        self.reporter
            .announce(EventKind::StartupMarker, EventSeverity::Info, event);
    }
}

#[cfg(test)]
mod refusal_tests;

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn quiet_daemon_does_not_echo_child_logs_to_terminal() {
        assert_eq!(
            terminal_echo_for_child_log(crate::raw_logs::LogStream::Stdout, false),
            None
        );
        assert_eq!(
            terminal_echo_for_child_log(crate::raw_logs::LogStream::Stderr, false),
            None
        );
    }

    #[test]
    fn normal_daemon_echoes_child_logs_to_matching_streams() {
        assert_eq!(
            terminal_echo_for_child_log(crate::raw_logs::LogStream::Stdout, true),
            Some(TerminalLogStream::Stdout)
        );
        assert_eq!(
            terminal_echo_for_child_log(crate::raw_logs::LogStream::Stderr, true),
            Some(TerminalLogStream::Stderr)
        );
    }

    #[test]
    fn routine_endpoint_poll_logs_are_suppressed_from_raw_capture() {
        assert!(!should_capture_child_log(
            "srv  request: GET /slots HTTP/1.1 200 OK"
        ));
        assert!(!should_capture_child_log(
            "srv  request: GET /metrics HTTP/1.1 200 OK"
        ));
        assert!(!should_capture_child_log(
            "srv  request: GET /props HTTP/1.1 200 OK"
        ));
        assert!(!should_capture_child_log(
            "srv  request: GET /v1/models HTTP/1.1 200 OK"
        ));
        assert!(!should_capture_child_log(
            "srv  request: GET /health HTTP/1.1 200 OK"
        ));
        assert!(!should_capture_child_log(
            "0.02.686 I srv  update_slots: all slots are idle"
        ));
    }

    #[test]
    fn ninfer_throughput_records_stay_out_of_the_raw_logs_and_other_records_do_not() {
        let record = |event: &str| {
            serde_json::json!({
                "artifact_type": "ninfer_serve_request_log",
                "schema_version": 20,
                "server_instance_id": "s",
                "event": event,
                "interval_seconds": 0.5,
                "throughput_tokens_per_second": {"prefill": 0.0, "decode": 291.0},
            })
            .to_string()
        };
        assert!(!should_capture_child_log(&record("throughput")));
        // Indented, or not compact JSON, it is the same record.
        assert!(!should_capture_child_log(&format!(
            "  {}",
            record("throughput").replace(',', ", ")
        )));
        // The request and server events are worth reading; so is JSON of something else.
        // (The plain `throughput | …` stderr lines have their own test.)
        assert!(should_capture_child_log(&record("request_error")));
        assert!(should_capture_child_log(&record("server_start")));
        assert!(should_capture_child_log(r#"{"event":"throughput"}"#));
    }

    #[test]
    fn ninfer_plain_throughput_lines_stay_out_of_the_raw_logs() {
        // The lines NInfer writes to stderr, as captured from a real run.
        for line in [
            "2026-09-26 04:22:44.402  INFO  throughput | 5.0s | decode 175.0 tok/s (875 tok) | running 1 (decode-ready 1) | batch 1.00 | host 0.1% (6.20 ms)",
            "2026-09-26 04:22:44.402  INFO  throughput | 500 ms | prefill 3,120 tok/s (1,560 tok) | running 1 (prefill 1) | host 2.0% (10.0 ms)",
            "2026-09-26 04:22:44.402  INFO  throughput | 500 ms | running 0 | host 0.0% (0.0 ms)",
            "  throughput | 500 ms | decode 291 tok/s (145 tok) | running 1",
        ] {
            assert!(!should_capture_child_log(line), "{line}");
            assert!(is_ninfer_throughput_record(line), "{line}");
        }
        // Everything else NInfer says stays, including a line that only mentions throughput.
        for line in [
            "2026-09-26 04:22:44.402  INFO  engine ready | qwen3.8-27b/nvfp4 | total 5.4s",
            "2026-09-26 04:22:44.402  WARN  req#7 failed during decode | chat",
            "2026-09-26 04:22:44.402  ERROR  CUDA out of memory | throughput | decode",
            "2026-09-26 04:22:44.402  INFO  the throughput | is low",
            "throughput of the engine fell",
            "bad line: throughput | 500 ms",
        ] {
            assert!(should_capture_child_log(line), "{line}");
            assert!(!is_ninfer_throughput_record(line), "{line}");
        }
    }

    #[test]
    fn throughput_trace_keeps_one_line_per_interval_and_only_throughput_lines() {
        let line = "2026-09-26 04:22:44.402  INFO  throughput | 500 ms | decode 291 tok/s (145 tok) | running 1";
        let start = Instant::now();
        let mut trace = ThroughputTrace::default();
        assert!(trace.keep(line, start), "the first one is the trace");
        assert!(!trace.keep(line, start + Duration::from_millis(500)));
        assert!(!trace.keep(
            line,
            start + THROUGHPUT_TRACE_INTERVAL.saturating_sub(Duration::from_millis(1))
        ));
        assert!(trace.keep(line, start + THROUGHPUT_TRACE_INTERVAL));
        assert!(!trace.keep(
            line,
            start + THROUGHPUT_TRACE_INTERVAL + Duration::from_secs(1)
        ));
        assert!(
            !trace.keep(
                "2026-09-26 04:22:44.402  INFO  engine ready",
                start + THROUGHPUT_TRACE_INTERVAL * 5
            ),
            "other lines are not the trace's business"
        );
    }

    #[test]
    fn important_endpoint_logs_remain_visible() {
        assert!(should_capture_child_log(
            "srv  request: GET /slots HTTP/1.1 500 error"
        ));
        assert!(should_capture_child_log("CUDA loaded model, VRAM 25 GiB"));
    }
}
