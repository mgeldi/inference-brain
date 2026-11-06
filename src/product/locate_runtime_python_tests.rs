//! The version of an engine that lives in a Python environment, read when its folder is adopted.
//! FreeToken: the interpreter the search found is asked once, in isolated mode, for the version of
//! the engine's package; these tests pin what is run (only that interpreter, only with those
//! arguments), when nothing is run (a model serves, another name, no environment of its own, an
//! engine that declares no package), and what a run that prints no version leaves behind.
//! Strata is used from its checkout and has no package: its version is the one its build record
//! states (`engine/BUILD.json`), read from the file with no process at all.

use super::locate_runtime::{LocatedRuntime, Picked, locate_with};
use crate::backend_kind::BackendKind;
use crate::backends::adapter::adapter;
use crate::backends::builds::{ProbeCtx, ProbeHost, ProbeOutput, SystemProbeHost};
use crate::platform::fs::canonical_path;
use crate::sync::LockExt;
use crate::testkit::TempDir;
use crate::testkit::backend::write_fake_server;
use std::io;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Duration;

/// The arguments a Python environment is asked with.
fn asked(package: &str) -> Vec<String> {
    vec![
        "-I".to_owned(),
        "-c".to_owned(),
        format!("import importlib.metadata as m; print(m.version('{package}'))"),
    ]
}

/// A host that prints `text` (and exits well, or not) for every probe and remembers what was run.
struct Host {
    text: &'static str,
    success: bool,
    ran: Mutex<Vec<(PathBuf, Vec<String>)>>,
}

impl Host {
    fn printing(text: &'static str) -> Self {
        Self {
            text,
            success: true,
            ran: Mutex::new(Vec::new()),
        }
    }

    fn failing(text: &'static str) -> Self {
        Self {
            success: false,
            ..Self::printing(text)
        }
    }

    fn ran(&self) -> Vec<(PathBuf, Vec<String>)> {
        self.ran.lock_recover().clone()
    }
}

impl ProbeHost for Host {
    fn run(&self, program: &Path, args: &[&str], _deadline: Duration) -> io::Result<ProbeOutput> {
        self.ran.lock_recover().push((
            program.to_path_buf(),
            args.iter().map(|arg| (*arg).to_owned()).collect(),
        ));
        Ok(ProbeOutput {
            success: self.success,
            text: self.text.to_owned(),
        })
    }
}

/// A checkout with a Python environment whose `python` is a link to an interpreter elsewhere.
struct Checkout {
    _system: TempDir,
    temp: TempDir,
}

impl Checkout {
    fn new() -> Self {
        let system = TempDir::new("locate-python-system");
        let interpreter = system.join("python3");
        write_fake_server(&interpreter, "#!/bin/sh\nexit 0\n");
        let temp = TempDir::new("locate-python-checkout");
        temp.write(".venv/pyvenv.cfg", "home = /usr/bin\n");
        std::fs::create_dir_all(temp.join(".venv/bin")).expect("create bin");
        symlink(&interpreter, temp.join(".venv/bin/python")).expect("link the interpreter");
        Self {
            _system: system,
            temp,
        }
    }

    fn root(&self) -> PathBuf {
        canonical_path(self.temp.path()).expect("the checkout is there")
    }

    fn interpreter(&self) -> PathBuf {
        self.root().join(".venv/bin/python")
    }
}

fn look(host: &Host, serving: bool, kind: BackendKind, path: &Path) -> LocatedRuntime {
    locate_with(
        host,
        &ProbeCtx::new(move || serving),
        adapter(kind).program(),
        path,
    )
    .expect("the path is there")
}

#[test]
fn the_interpreter_is_asked_in_isolated_mode_for_the_package_of_the_engine() {
    let checkout = Checkout::new();
    let host = Host::printing("0.1.44\n");

    let located = look(&host, false, BackendKind::FreeToken, checkout.temp.path());

    assert_eq!(located.candidates.len(), 1, "{located:?}");
    assert_eq!(located.candidates[0].version.as_deref(), Some("0.1.44"));
    assert!(located.version_held.is_none());
    assert_eq!(
        host.ran(),
        [(checkout.interpreter(), asked("freetoken"))],
        "one run, of the environment's own interpreter, with these arguments"
    );
}

#[test]
fn a_run_that_fails_or_prints_no_version_leaves_the_version_empty() {
    let checkout = Checkout::new();
    let traceback = "Traceback (most recent call last):\n  File \"<string>\", line 1, in <module>\nimportlib.metadata.PackageNotFoundError: No package metadata was found for strata\n";
    for host in [
        Host::failing(traceback),
        Host::failing("0.1.44\n"),
        Host::printing(traceback),
        Host::printing(""),
    ] {
        let located = look(&host, false, BackendKind::FreeToken, checkout.temp.path());
        assert_eq!(located.candidates.len(), 1, "{located:?}");
        assert_eq!(located.candidates[0].version, None);
        assert_eq!(host.ran().len(), 1, "the run was tried once");
    }
}

#[test]
fn nothing_is_run_while_a_model_serves_and_the_answer_says_why() {
    let checkout = Checkout::new();
    let host = Host::printing("0.1.44\n");

    let held = look(&host, true, BackendKind::FreeToken, checkout.temp.path());

    assert_eq!(held.candidates.len(), 1, "the interpreter is still found");
    assert_eq!(held.candidates[0].version, None);
    assert!(held.version_held.is_some());
    assert!(host.ran().is_empty(), "no process starts next to a model");
}

#[test]
fn an_engine_that_declares_no_package_is_not_run() {
    let checkout = Checkout::new();
    let host = Host::printing("0.1.44\n");

    let located = look(&host, false, BackendKind::PolyStrata, checkout.temp.path());

    assert_eq!(located.candidates.len(), 1, "{located:?}");
    assert_eq!(located.candidates[0].version, None);
    assert!(host.ran().is_empty());
}

#[test]
fn a_picked_interpreter_is_asked_only_in_an_environment_and_under_the_declared_name() {
    let checkout = Checkout::new();
    let host = Host::printing("0.1.44\n");

    // The environment's interpreter, picked as a file, is read like a found one.
    let picked = look(
        &host,
        false,
        BackendKind::FreeToken,
        &checkout.interpreter(),
    );
    assert_eq!(picked.picked, Picked::File);
    assert_eq!(picked.candidates[0].version.as_deref(), Some("0.1.44"));
    assert_eq!(host.ran().len(), 1);

    // A `python` that no environment holds is offered, but never started: it is not in an
    // environment of its own, so no version is read for it. The environment's interpreter under
    // another name is offered and never started, too.
    write_fake_server(
        &checkout.temp.join("tools/bin/python"),
        "#!/bin/sh\nexit 0\n",
    );
    write_fake_server(
        &checkout.temp.join(".venv/bin/python3.12"),
        "#!/bin/sh\nexit 0\n",
    );
    let outside_host = Host::printing("0.1.44\n");
    let outside = look(
        &outside_host,
        false,
        BackendKind::FreeToken,
        &checkout.root().join("tools/bin/python"),
    );
    assert_eq!(outside.candidates.len(), 1, "{outside:?}");
    assert_eq!(
        outside.candidates[0].version, None,
        "it is not in an environment of its own, so it is not started"
    );
    assert!(
        outside_host.ran().is_empty(),
        "the file no environment holds was not started"
    );
    let quiet = Host::printing("0.1.44\n");
    let other_name = look(
        &quiet,
        false,
        BackendKind::FreeToken,
        &checkout.root().join(".venv/bin/python3.12"),
    );
    assert_eq!(other_name.candidates.len(), 1, "{other_name:?}");
    assert_eq!(other_name.candidates[0].version, None);
    assert!(
        quiet.ran().is_empty(),
        "the file of another name was not started"
    );
}

#[test]
fn the_product_host_runs_the_interpreter_with_the_arguments_and_reads_what_it_prints() {
    let system = TempDir::new("locate-python-real-system");
    let interpreter = system.join("python3");
    // A stand-in that answers only to the arguments of the read, and ignores anything else.
    write_fake_server(
        &interpreter,
        "#!/bin/sh\n[ \"$1\" = \"-I\" ] && [ \"$2\" = \"-c\" ] && echo \"0.2.9\"\nexit 0\n",
    );
    let temp = TempDir::new("locate-python-real");
    temp.write("freetoken/.venv/pyvenv.cfg", "home = /usr/bin\n");
    std::fs::create_dir_all(temp.join("freetoken/.venv/bin")).expect("create bin");
    symlink(&interpreter, temp.join("freetoken/.venv/bin/python")).expect("link the interpreter");

    let located = locate_with(
        &SystemProbeHost,
        &ProbeCtx::new(|| false),
        adapter(BackendKind::FreeToken).program(),
        temp.path(),
    )
    .expect("the folder is there");

    assert_eq!(located.candidates.len(), 1, "{located:?}");
    assert_eq!(located.candidates[0].version.as_deref(), Some("0.2.9"));
}

/// A Strata checkout states its version in `engine/BUILD.json`.
fn strata_with_record(text: &str) -> (Checkout, Host) {
    let checkout = Checkout::new();
    checkout.temp.write("engine/BUILD.json", text);
    (checkout, Host::printing("must not be asked\n"))
}

#[test]
fn strata_reads_the_version_of_its_build_record_and_runs_nothing() {
    let (checkout, host) = strata_with_record(r#"{"source": "local", "version": "0.1.55"}"#);

    let located = look(&host, false, BackendKind::Strata, checkout.temp.path());

    assert_eq!(located.candidates.len(), 1, "{located:?}");
    assert_eq!(located.candidates[0].version.as_deref(), Some("0.1.55"));
    assert_eq!(located.candidates[0].runtime_dir, checkout.root());
    assert!(host.ran().is_empty(), "a file is read, no program is run");
    // The picked interpreter finds the record of its checkout the same way.
    let picked = look(&host, false, BackendKind::Strata, &checkout.interpreter());
    assert_eq!(picked.picked, Picked::File);
    assert_eq!(picked.candidates[0].version.as_deref(), Some("0.1.55"));
    assert!(host.ran().is_empty());
}

#[test]
fn a_record_is_read_while_a_model_serves_because_it_is_no_process() {
    let (checkout, host) = strata_with_record(r#"{"version": "0.1.55"}"#);

    let located = look(&host, true, BackendKind::Strata, checkout.temp.path());

    assert_eq!(located.candidates[0].version.as_deref(), Some("0.1.55"));
    assert!(located.version_held.is_none(), "nothing was held back");
}

#[test]
fn a_record_that_states_no_usable_version_leaves_the_version_empty() {
    for text in [
        "",
        "{ not json",
        "{}",
        r#"{"version": ""}"#,
        r#"{"version": 5}"#,
        r#"{"version": "0.1.55 beta"}"#,
        r#"{"version": "v0.1.55"}"#,
        r#"{"version": "0.1.55; rm -rf"}"#,
    ] {
        let (checkout, host) = strata_with_record(text);
        let located = look(&host, false, BackendKind::Strata, checkout.temp.path());
        assert_eq!(located.candidates.len(), 1, "{text:?}: {located:?}");
        assert_eq!(located.candidates[0].version, None, "{text:?}");
    }
}

#[test]
fn a_file_of_another_name_reads_the_record_and_is_never_run() {
    let (checkout, host) = strata_with_record(r#"{"version": "0.1.55"}"#);
    write_fake_server(
        &checkout.temp.join(".venv/bin/python3.12"),
        "#!/bin/sh\nexit 0\n",
    );

    let located = look(
        &host,
        false,
        BackendKind::Strata,
        &checkout.root().join(".venv/bin/python3.12"),
    );

    assert_eq!(located.candidates.len(), 1, "{located:?}");
    assert_eq!(located.candidates[0].version.as_deref(), Some("0.1.55"));
    assert!(
        host.ran().is_empty(),
        "a file of another name is not started"
    );
}

#[test]
fn polystrata_reads_the_record_of_the_server_it_ships_and_runs_nothing() {
    let (checkout, host) = strata_with_record(r#"{"version": "0.1.55"}"#);

    let located = look(&host, false, BackendKind::PolyStrata, checkout.temp.path());

    assert_eq!(located.candidates[0].version.as_deref(), Some("0.1.55"));
    assert!(host.ran().is_empty());
}
