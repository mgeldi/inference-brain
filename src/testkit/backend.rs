//! A catalog whose llama.cpp backends all launch one fake server script.

use super::TempDir;
pub(crate) use super::isolate_cache_dirs;
use crate::backend_kind::BackendKind;
use crate::config::{Config, parse_config};
use crate::launch::quote::shell_quote;
use crate::units::Port;
use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

/// Writes `script` to `path` (creating missing parent directories) and makes it executable. The
/// script can be run as soon as this returns, even while other test threads are forking.
///
/// A child process writes the file. A descriptor opened for writing in this process can be copied
/// into a child that another test thread forks, and that copy lives until the child's exec; the
/// kernel counts it as a writer, so running the script in that window fails with "Text file
/// busy" even after this process closed its own descriptor. Renaming or re-opening the file does
/// not help (it is the same file); never opening it for writing here does. The writer renames a
/// finished, executable file into place, so no other process sees a partial script either.
pub(crate) fn write_fake_server(path: &Path, script: &str) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("create the directory of a fake server");
    }
    let mut writer = Command::new("sh")
        .args([
            "-c",
            r#"cat > "$1.tmp" && chmod 755 "$1.tmp" && mv "$1.tmp" "$1""#,
            "sh",
        ])
        .arg(path)
        .stdin(Stdio::piped())
        .spawn()
        .expect("start the process that writes a fake server");
    writer
        .stdin
        .take()
        .expect("the writer's standard input is piped")
        .write_all(script.as_bytes())
        .expect("send a fake server to its writer");
    let status = writer.wait().expect("wait for the writer of a fake server");
    assert!(status.success(), "writing a fake server failed: {status}");
}

/// The same two settings as `[settings]` lines, for a catalog a test writes to disk and the code
/// under test loads (a reload re-reads the file, so `isolate_cache_dirs` on the first load is not
/// enough). Ends with a newline.
pub(crate) fn cache_dir_settings(temp: &TempDir) -> String {
    format!(
        "prompt_cache_dir = {:?}\nprompt_cache_stage_dir = {:?}\n",
        temp.join("prompt-cache"),
        temp.join("cache-staging")
    )
}

/// The usual fake server for `config_with_fake_server`: it appends `fake <launch arguments>` to
/// `log`, prints the two lines a llama.cpp server logs when it is up, and stays alive. A test
/// waits for a launch with `wait_for_file_contains(log, "fake")`, and a test that counts launches
/// counts the log's lines starting with `fake `.
pub(crate) fn ready_script(log: &Path) -> String {
    format!(
        "#!/usr/bin/env bash\necho fake \"$@\" >> {}\necho 'main: starting the main loop...' >&2\necho 'srv  update_slots: all slots are idle' >&2\nsleep 60\n",
        shell_quote(&log.display().to_string(), &[])
    )
}

/// The supervisor test catalog (`tests/fixtures/supervisor-catalog.toml`) with every
/// llama.cpp-kind backend pointed at one fake server running `script`, under `temp`:
///
/// - the server is `fake-llama/build/bin/llama-server`, so tests do not depend on which
///   fork a model uses;
/// - `model_dir` is `models/`, holding an empty file per model and its vision projector, as a
///   launch validates they exist;
/// - ports are `0` (the OS picks) and the prompt cache is off, because it talks HTTP to the
///   outgoing model; a test that wants it enables it. Its two directories already point into
///   `temp` (`prompt-cache/` and `cache-staging/`, created on use), so enabling it writes
///   nothing outside `temp`; a test may still set either to another path;
/// - the `fast` preset exists, as an empty argument list.
///
/// The catalog comes from the embedded text, not from `Config::load`, so neither the working
/// directory nor a local overlay nor the environment can change it. The script gets the
/// launch arguments as `$@`; a test that needs to see them writes them to a file under `temp`.
pub(crate) fn config_with_fake_server(temp: &TempDir, script: &str) -> Config {
    config_with_fake_server_from(
        temp,
        script,
        include_str!("../../tests/fixtures/supervisor-catalog.toml"),
    )
}

/// The same treatment of a catalog the test supplies: `catalog` is parsed as the supervisor's
/// fixture is, so a test that needs one row, one profile table or one role the fixture does not
/// have writes the text it needs and gets the same temporary machine around it.
pub(crate) fn config_with_fake_server_from(temp: &TempDir, script: &str, catalog: &str) -> Config {
    let mut config = parse_config(catalog).expect("parse the test catalog");
    config.presets.entry("fast".into()).or_default();
    let fake_server = temp.join("fake-llama/build/bin/llama-server");
    config.settings.prompt_cache = false;
    isolate_cache_dirs(&mut config, temp);
    for backend in config.backends.values_mut() {
        if backend.kind == BackendKind::LlamaCpp {
            backend.program = fake_server.clone();
        }
    }
    config.settings.model_dir = temp.join("models");
    config.settings.default_port = Port::from(0);
    config.settings.approval_port = Port::from(0);
    write_fake_server(&fake_server, script);
    for model in &config.models {
        touch(&config.settings.model_dir.join(&model.file));
        if let Some(mmproj) = model.mmproj_path(&config.settings.model_dir) {
            touch(&mmproj);
        }
    }
    config
}

/// An empty file at `path`, creating its directories.
fn touch(path: &Path) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).expect("create the directory of a fixture file");
    }
    fs::write(path, "").expect("write a fixture file");
}
