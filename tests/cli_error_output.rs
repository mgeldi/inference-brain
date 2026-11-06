#![allow(clippy::unwrap_used, clippy::expect_used)] // a failed unwrap is the test failing
#![cfg_attr(test, allow(clippy::too_many_lines))] // linear scenario bodies
#![cfg(unix)]
//! What `ib` prints and the status it ends with for the failures a user can cause: stdout,
//! stderr and the exit code of the real binary, case by case. The expected texts are the ones the
//! command line produced before its errors were typed, so a change of wording, of the stream a
//! message goes to or of the exit code fails here.
//!
//! Every case runs against a temporary directory and a socket path in it that nothing listens on
//! (or, where a case needs an answer, a one-shot fake daemon). Nothing starts a model or a daemon.

use std::io::{Read, Write};
use std::os::unix::net::UnixListener;
use std::process::Command;

mod common;

use common::tempdir::TempDir;

/// What one run of `ib` left behind.
struct Outcome {
    stdout: String,
    stderr: String,
    code: Option<i32>,
}

/// What a run is expected to leave behind: the stdout (empty for a failure), the stderr line
/// `error: <message>` (empty for a success) and the exit code. `{dir}` stands for the workspace.
#[derive(Clone, Copy)]
struct Expected<'a> {
    stdout: &'a str,
    stderr: &'a str,
    code: i32,
}

/// A directory with a catalog (one model, a backend program that does not exist), the weights of
/// that model, and an empty directory to run the commands that need no catalog from.
struct Workspace {
    dir: TempDir,
}

impl Workspace {
    fn new() -> Self {
        let dir = TempDir::new("cli-errors");
        dir.write("primary.gguf", "weights");
        std::fs::create_dir(dir.join("empty")).unwrap();
        let catalog = format!(
            r#"
[settings]
default_model = "primary"
fallback_model = "primary"
default_preset = "balanced"
default_port = 18081
model_dir = {dir:?}
prompt_cache = false

[backends.llama-cpp]
kind = "llama-cpp"
program = "{dir}/missing-server"

[presets.balanced]
args = []

[[models]]
key = "primary"
file = "primary.gguf"
alias = "primary"
purpose = "test"
context = 4096
quant = "Q4"
kv = "q8_0"
backend = "llama-cpp"
hint = "test"
args = []
"#,
            dir = dir.path().display()
        );
        dir.write("catalog.toml", catalog);
        Self { dir }
    }

    fn root(&self) -> String {
        self.dir.path().display().to_string()
    }

    fn socket(&self) -> std::path::PathBuf {
        self.dir.join("none.sock")
    }

    /// The command for `ib` with `args`, from `directory`, in an environment that holds nothing
    /// but `PATH`, a home inside the workspace and the control socket path.
    fn command(
        &self,
        directory: &std::path::Path,
        socket: &std::path::Path,
        args: &[&str],
    ) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_ib"));
        command
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("HOME", self.dir.path())
            .env("INFERENCE_BRAIN_SOCKET", socket)
            .current_dir(directory)
            .args(args);
        command
    }

    /// `ib` with `args`, from `directory`, run to its end.
    fn run_in(
        &self,
        directory: &std::path::Path,
        socket: &std::path::Path,
        args: &[&str],
    ) -> Outcome {
        self.run_in_with(directory, socket, args, None)
    }

    /// [`Self::run_in`], with `local_config` named as the local overlay when given.
    fn run_in_with(
        &self,
        directory: &std::path::Path,
        socket: &std::path::Path,
        args: &[&str],
        local_config: Option<&std::path::Path>,
    ) -> Outcome {
        let mut command = self.command(directory, socket, args);
        if let Some(local_config) = local_config {
            command.env("INFERENCE_BRAIN_LOCAL_CONFIG", local_config);
        }
        let output = command.output().unwrap();
        Outcome {
            stdout: String::from_utf8(output.stdout).unwrap(),
            stderr: String::from_utf8(output.stderr).unwrap(),
            code: output.status.code(),
        }
    }

    /// `ib args...` with its standard error a pipe whose read end is already closed when the
    /// process starts: the owner of the stream is gone (the app that started a daemon died, and
    /// the daemon's lines go to that pipe), so the first line it writes meets an `EPIPE`. stdout
    /// and stdin are the null device, so nothing of the run is read and nothing waits.
    fn run_with_stderr_closed(&self, args: &[&str]) -> Outcome {
        let (reader, writer) = std::io::pipe().unwrap();
        drop(reader);
        let status = self
            .command(self.dir.path(), &self.socket(), args)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(writer)
            .status()
            .unwrap();
        Outcome {
            stdout: String::new(),
            stderr: String::new(),
            code: status.code(),
        }
    }

    /// `ib --config <the catalog> args...` with nothing listening on the control socket.
    fn run(&self, args: &[&str]) -> Outcome {
        let catalog = self.dir.join("catalog.toml");
        let mut all = vec!["--config", catalog.to_str().unwrap()];
        all.extend_from_slice(args);
        self.run_in(self.dir.path(), &self.socket(), &all)
    }

    /// [`Self::run`] with an overlay that pins the thread counts llama.cpp gets: they are host
    /// settings, and without them the launch takes one thread per physical core of this machine.
    fn run_with_pinned_threads(&self, args: &[&str]) -> Outcome {
        let overlay = self.dir.write(
            "pinned-threads.local.toml",
            "[settings]\nthreads = 15\nthreads_batch = 15\n",
        );
        let catalog = self.dir.join("catalog.toml");
        let mut all = vec!["--config", catalog.to_str().unwrap()];
        all.extend_from_slice(args);
        self.run_in_with(self.dir.path(), &self.socket(), &all, Some(&overlay))
    }

    /// `ib args...` without `--config`, nothing listening on the control socket.
    fn run_plain(&self, args: &[&str]) -> Outcome {
        self.run_in(self.dir.path(), &self.socket(), args)
    }

    /// Replaces `{dir}` in an expected text with the workspace path.
    fn expand(&self, template: &str) -> String {
        template.replace("{dir}", &self.root())
    }

    /// Checks one run against what it was expected to leave behind.
    fn expect(&self, outcome: &Outcome, label: &str, expected: Expected<'_>) {
        assert_eq!(
            outcome.stdout,
            self.expand(expected.stdout),
            "{label}: stdout"
        );
        assert_eq!(
            outcome.stderr,
            self.expand(expected.stderr),
            "{label}: stderr"
        );
        assert_eq!(outcome.code, Some(expected.code), "{label}: exit code");
    }

    /// A failing run: nothing on stdout, `error: <message>` on stderr, exit code 1.
    fn expect_error(&self, outcome: &Outcome, label: &str, message: &str) {
        self.expect(
            outcome,
            label,
            Expected {
                stdout: "",
                stderr: &format!("error: {message}\n"),
                code: 1,
            },
        );
    }
}

const NO_SOCKET: &str = "connect {dir}/none.sock: No such file or directory (os error 2)";

#[test]
fn cli_error_output_is_unchanged() {
    let workspace = Workspace::new();
    let empty = workspace.dir.join("empty");

    // A catalog that cannot be read is reported before the command is looked at.
    // Where no place of the lookup names a catalog, a `note:` says how to name one, before the error.
    let missing = workspace.run_in(&empty, &workspace.socket(), &["frobnicate"]);
    workspace.expect(
        &missing,
        "no catalog",
        Expected {
            stdout: "",
            stderr: &format!(
                "note: no catalog found: name one with --config PATH or INFERENCE_BRAIN_CONFIG, or run where inference-brain.models.toml is\nerror: read {}/inference-brain.models.toml: No such file or directory (os error 2)\n",
                empty.display()
            ),
            code: 1,
        },
    );
    let unreadable = workspace.run_plain(&[
        "--config",
        "{dir}/absent.toml"
            .replace("{dir}", &workspace.root())
            .as_str(),
        "models",
    ]);
    workspace.expect_error(
        &unreadable,
        "--config names no file",
        "read {dir}/absent.toml: No such file or directory (os error 2)",
    );
    let valueless = workspace.run_plain(&["--config"]);
    workspace.expect_error(
        &valueless,
        "--config alone",
        "option --config needs a value",
    );

    // Cases that start at the catalog: (arguments after `--config <catalog>`, message).
    let after_catalog: &[(&[&str], &str)] = &[
        (&["frobnicate"], "unknown command: frobnicate"),
        (&["launch"], "launch needs a model"),
        (&["launch", "--port", "abc", "primary"], "invalid port: abc"),
        (
            &["launch", "--port", "99999", "primary"],
            "invalid port: 99999",
        ),
        (&["launch", "--preset"], "option --preset needs a value"),
        (&["dry-run", "nothere"], "unknown model: nothere"),
        (
            &["dry-run", "--preset", "nope", "primary"],
            "unknown preset: nope",
        ),
        (
            &["launch", "primary"],
            "model `primary` backend executable missing or not executable: {dir}/missing-server",
        ),
        (&["doctor", "--bogus"], "unknown doctor option: --bogus"),
        (
            // A model the catalog does not hold: the refusal alone is what a failed doctor
            // prints — no line of the report.
            &["doctor", "nothere"],
            "unknown model: nothere",
        ),
    ];
    for (args, message) in after_catalog {
        let outcome = workspace.run(args);
        workspace.expect_error(&outcome, &args.join(" "), &workspace.expand(message));
    }

    // A failed `doctor` prints its report first and the failure on stderr.
    let doctor = workspace.run(&["doctor"]);
    workspace.expect(
        &doctor,
        "doctor",
        Expected {
            stdout: "CONFIG={dir}/catalog.toml\n\
         DEFAULT_MODEL=primary\n\
         DEFAULT_PRESET=balanced\n\
         DEFAULT_PORT=18081\n\
         APPROVAL_MODEL=\n\
         APPROVAL_PRESET=balanced\n\
         APPROVAL_PORT=8091\n\
         MODEL_DIR={dir}\n\
         LOCAL_CONFIG={dir}/inference-brain.local.toml\n\
         LOCAL_CONFIG_STATUS=missing\n\
         BACKEND_RUNTIME id=llama-cpp kind=llama-cpp program={dir}/missing-server executable=false\n\
         SOCKET={dir}/none.sock\n\
         LOG_DIR={dir}/.local/state/inference-brain/logs\n\
         FALLBACK_MODEL=primary\n\
         checks:\n  \
         model_dir_exists=true\n  \
         missing_projectors=0\n  \
         model primary backend=llama-cpp runtime=llama-cpp backend_program={dir}/missing-server backend_executable=false source=primary.gguf artifact_required=true artifact_kind=file artifact_available=true local_file=true local_directory=false\n  \
         model primary request_telemetry=engine request_telemetry_source=llama-cpp-metrics\n",
            stderr: "error: doctor validation failed: primary: model `primary` backend executable missing or not executable: {dir}/missing-server\n",
            code: 1,
        },
    );

    // Successes keep their stdout and an empty stderr.
    let dry_run = workspace.run_with_pinned_threads(&["dry-run", "primary"]);
    workspace.expect(
        &dry_run,
        "dry-run",
        Expected {
            stdout: "{dir}/missing-server -m {dir}/primary.gguf --alias primary -c 4096 -t 15 -tb 15 --port 18081\n",
            stderr: "",
            code: 0,
        },
    );
    let models = workspace.run(&["models"]);
    workspace.expect(
        &models,
        "models",
        Expected {
            stdout: "primary\tprimary.gguf\tllama-cpp\ttest\tctx=4096\tq8_0\ttest\n",
            stderr: "",
            code: 0,
        },
    );
    let health = workspace.run(&["health"]);
    workspace.expect(
        &health,
        "health",
        Expected {
            stdout: "operator_health:\n  daemon: unavailable\n  model: unavailable\n  approval: unavailable\n  \
         gpu: unavailable\n  fallback: primary not_ready\n  config_reload: ok\n  last_event: unknown\n  \
         recent_errors: unavailable\n  warnings: unavailable\n",
            stderr: "",
            code: 0,
        },
    );
}

#[test]
fn cli_error_output_for_the_control_commands_is_unchanged() {
    let workspace = Workspace::new();
    let cases: &[(&[&str], &str)] = &[
        (&["switch"], "switch needs a model"),
        (&["switch", "--port", "x", "model"], "invalid port: x"),
        (&["switch", "--preset"], "option --preset needs a value"),
        (&["switch", "--port"], "option --port needs a value"),
        (&["switch", "some-model"], NO_SOCKET),
        (
            &["mode"],
            "mode needs fast, coding, thinking, deep, instruct, or manual",
        ),
        (
            &["mode", "manual"],
            "manual mode needs at least one parameter",
        ),
        (
            &["mode", "manual", "--temp"],
            "mode manual option --temp needs a value",
        ),
        (
            &["mode", "manual", "--temp", "abc"],
            "--temp needs a numeric value",
        ),
        (
            &["mode", "manual", "--top-k", "-1"],
            "--top-k needs an unsigned integer value",
        ),
        (
            &["mode", "manual", "--reasoning", "maybe"],
            "--reasoning needs `on` or `off`",
        ),
        (
            &["mode", "manual", "--reasoning-effort", "max"],
            "--reasoning-effort needs low, medium, or xhigh",
        ),
        (
            &["mode", "manual", "--preserve-thinking", "x"],
            "--preserve-thinking needs `true` or `false`",
        ),
        (
            &["mode", "manual", "--bogus", "1"],
            "unsupported manual mode option --bogus",
        ),
        (
            &["mode", "fast", "extra"],
            "preset mode only accepts optional --preserve-thinking true|false",
        ),
        (
            &["mode", "fast", "--preserve-thinking", "maybe"],
            "--preserve-thinking needs `true` or `false`",
        ),
        (&["mode", "fast", "--preserve-thinking", "true"], NO_SOCKET),
        (&["status"], NO_SOCKET),
        (&["stop"], NO_SOCKET),
        (&["unload"], NO_SOCKET),
        (&["hibernation"], NO_SOCKET),
        (&["hibernation", "settings"], NO_SOCKET),
    ];
    for (args, message) in cases {
        let outcome = workspace.run_plain(args);
        workspace.expect_error(&outcome, &args.join(" "), &workspace.expand(message));
    }
}

#[test]
fn cli_error_output_for_performance_run_app_and_daemon_is_unchanged() {
    let workspace = Workspace::new();
    let catalog = workspace.dir.join("catalog.toml");
    let catalog = catalog.to_str().unwrap();

    // `performance-run` reads no catalog: its failures come before any `--config` is looked at.
    for (args, message) in [
        (
            &["performance-run"][..],
            "performance-run requires -- COMMAND [ARGS...]",
        ),
        (
            &["performance-run", "--"],
            "performance-run needs a command",
        ),
        (
            &["performance-run", "--bogus", "--", "x"],
            "unknown performance-run option: --bogus",
        ),
        (
            &["performance-run", "--reason"],
            "performance-run requires -- COMMAND [ARGS...]",
        ),
        (
            &["performance-run", "--reason", "--", "x"],
            "option --reason needs a value",
        ),
    ] {
        let outcome = workspace.run_plain(args);
        workspace.expect_error(&outcome, &args.join(" "), message);
    }

    // `--config` before `performance-run` is refused with the rule, whether or not the catalog
    // exists: the command reads none.
    for config in [catalog, "/no/such/catalog.toml"] {
        let outcome =
            workspace.run_plain(&["--config", config, "performance-run", "--", "/bin/true"]);
        workspace.expect_error(
            &outcome,
            "--config before performance-run",
            "performance-run must be the first argument and takes no --config: it reads no catalog",
        );
    }

    // `ib app` options and its configuration file; none of these gets as far as the state
    // directory or a daemon.
    let bad_app = workspace
        .dir
        .write("bad-app.toml", "autostart = \"maybe\"\n");
    let no_catalog_app = workspace.dir.write(
        "app-without-catalog.toml",
        format!("config = \"{}/nope.toml\"\n", workspace.root()),
    );
    let app_cases: Vec<(Vec<String>, String)> = vec![
        (
            vec!["app".into(), "--bogus".into()],
            "unknown app argument: --bogus".into(),
        ),
        (
            vec!["app".into(), "--app-config".into()],
            "option --app-config needs a value".into(),
        ),
        (
            vec![
                "app".into(),
                "--check-config".into(),
                "--app-config".into(),
                no_catalog_app.display().to_string(),
            ],
            "read {dir}/nope.toml: No such file or directory (os error 2)".into(),
        ),
    ];
    for (args, message) in app_cases {
        let args = args.iter().map(String::as_str).collect::<Vec<_>>();
        let outcome = workspace.run_plain(&args);
        workspace.expect_error(&outcome, &args.join(" "), &workspace.expand(&message));
    }
    // A configuration file that is not valid: the TOML parser's own multi-line report.
    let invalid = workspace.run_plain(&[
        "app",
        "--check-config",
        "--app-config",
        bad_app.to_str().unwrap(),
    ]);
    workspace.expect(
        &invalid,
        "invalid app.toml",
        Expected {
            stdout: "",
            stderr: "error: {dir}/bad-app.toml: TOML parse error at line 1, column 13\n  \
         |\n1 | autostart = \"maybe\"\n  |             ^^^^^^^\n\
         invalid type: string \"maybe\", expected a boolean\n\n",
            code: 1,
        },
    );

    // `ib daemon` options and a socket directory that cannot be made: the daemon stops before it
    // serves anything.
    let blocker = workspace.dir.write("blocker", "a file, not a directory");
    let blocked = format!("{}/sock", blocker.display());
    let last_model = workspace.dir.join("last-model");
    for (args, message) in [
        (
            vec![catalog, "daemon", "--socket"],
            "option --socket needs a value".to_string(),
        ),
        (
            vec![catalog, "daemon", "--log-dir"],
            "option --log-dir needs a value".to_string(),
        ),
        (
            vec![
                catalog,
                "daemon",
                "--last-model-file",
                last_model.to_str().unwrap(),
                "--socket",
                &blocked,
            ],
            "refusing to use {dir}/blocker: it is not a directory (a symbolic link is refused too); remove or fix it as its owner (or root), or set INFERENCE_BRAIN_SOCKET (or pass --socket) to a path in a directory of your own".to_string(),
        ),
    ] {
        let mut all = vec!["--config"];
        all.extend(args.iter().copied());
        let outcome = workspace.run_plain(&all);
        workspace.expect_error(&outcome, &args[1..].join(" "), &workspace.expand(&message));
    }
}

/// One request answered by a fake daemon: the reply status line and body.
fn reply_once(socket: &std::path::Path, status: &str, body: &str) -> std::thread::JoinHandle<()> {
    let listener = UnixListener::bind(socket).unwrap();
    let reply = format!(
        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream
            .set_read_timeout(Some(std::time::Duration::from_secs(3)))
            .unwrap();
        let mut request = String::new();
        stream.read_to_string(&mut request).unwrap();
        stream.write_all(reply.as_bytes()).unwrap();
    })
}

#[test]
fn cli_prints_what_the_daemon_answers_as_it_was_sent() {
    // (command, status line, body, expected stdout, expected stderr, exit code)
    let cases: &[(&str, &str, &str, &str, &str, i32)] = &[
        (
            "status",
            "200 OK",
            r#"{"state":"idle"}"#,
            "{\"state\":\"idle\"}\n",
            "",
            0,
        ),
        (
            "stop",
            "409 Conflict",
            r#"{"ok":false,"error":"GPU is lent"}"#,
            "",
            "error: {\"ok\":false,\"error\":\"GPU is lent\"}\n",
            1,
        ),
        (
            "status",
            "503 Service Unavailable",
            r#"{"error":"too many connections"}"#,
            "",
            "error: {\"error\":\"too many connections\"}\n",
            1,
        ),
        (
            "restart",
            "500 Internal Server Error",
            "plain text",
            "",
            "error: plain text\n",
            1,
        ),
    ];
    for (command, status, body, stdout, stderr, code) in cases {
        let workspace = Workspace::new();
        let socket = workspace.dir.join("daemon.sock");
        let server = reply_once(&socket, status, body);
        let outcome = workspace.run_in(workspace.dir.path(), &socket, &[command]);
        server.join().unwrap();
        workspace.expect(
            &outcome,
            &format!("{command} {status}"),
            Expected {
                stdout,
                stderr,
                code: *code,
            },
        );
    }
}

/// A socket path longer than `sun_path` (108 bytes on Linux) is refused by `ib daemon` itself
/// before it makes a directory, takes the lock or binds, in words that name the length and the
/// limit, and not by the bind that fails on it ("path must be shorter than SUN_LEN").
#[cfg(target_os = "linux")]
#[test]
fn ib_daemon_refuses_a_socket_path_longer_than_sun_path_and_names_the_limit() {
    let workspace = Workspace::new();
    let catalog = workspace.dir.join("catalog.toml");
    let last_model = workspace.dir.join("last-model");
    let log_dir = workspace.dir.join("logs");
    let too_long = format!("{}/{}/control.sock", workspace.root(), "s".repeat(120));

    let outcome = workspace.run_plain(&[
        "--config",
        catalog.to_str().unwrap(),
        "daemon",
        "--idle",
        "--socket",
        &too_long,
        "--last-model-file",
        last_model.to_str().unwrap(),
        "--log-dir",
        log_dir.to_str().unwrap(),
    ]);

    workspace.expect_error(
        &outcome,
        "a socket path of more than 107 bytes",
        &format!(
            "the control socket path {too_long} is {} bytes long, and a socket path can have at most 107 bytes on this platform; use a shorter one (the `socket` setting of app.toml, --socket, or INFERENCE_BRAIN_SOCKET)",
            too_long.len()
        ),
    );
    assert!(
        !std::path::Path::new(&too_long).parent().unwrap().exists(),
        "no directory was made for a socket that cannot be bound"
    );
}

/// `ib daemon` and `ib app` keep SIGPIPE ignored (a daemon and a terminal UI must survive losing
/// their output), so the failure they report can land on a stream that is already closed: the app
/// that started a daemon read its standard error through a pipe, and the owner's death closed the
/// read end. An `eprintln!` of that failure panics on the `EPIPE` and the process leaves with 101
/// after its cleanup ran; the line writer of `platform::stdio` drops the line, and the status
/// stays the 1 of a reported failure.
#[test]
fn a_failure_written_to_a_closed_pipe_leaves_status_1_and_not_the_panic_status() {
    let workspace = Workspace::new();
    let catalog = workspace.dir.join("catalog.toml");
    let blocker = workspace.dir.write("blocker", "a file, not a directory");
    let blocked = format!("{}/sock", blocker.display());
    let bad_app = workspace
        .dir
        .write("bad-app.toml", "autostart = \"maybe\"\n");

    // A daemon that stops before it serves, told by the refusal of the socket directory, and an
    // app whose app.toml does not parse: each prints `error: <text>` and leaves with 1.
    for args in [
        vec![
            "--config",
            catalog.to_str().unwrap(),
            "daemon",
            "--socket",
            &blocked,
        ],
        vec![
            "app",
            "--check-config",
            "--app-config",
            bad_app.to_str().unwrap(),
        ],
    ] {
        let outcome = workspace.run_with_stderr_closed(&args);
        assert_eq!(
            outcome.code,
            Some(1),
            "{} on a closed standard error: a panic on the line leaves 101, a SIGPIPE death leaves no code",
            args.join(" ")
        );
    }
}
