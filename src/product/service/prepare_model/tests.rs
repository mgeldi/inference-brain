//! The steps of a preparation against invented tools: the check of the tool, the marker that says a
//! step is done, the flags and the log; and the action itself, which names a candidate and a
//! runtime and nothing else. The portable cases start the test binary as the interpreter, which ends
//! with success when given a filter that matches nothing and with failure on an unknown flag.

use super::super::{PersistedState, ProductService, storage};
use super::{Interpreter, PrepareError, REMOVED, environment, marker_of, prepare};
use crate::product::fetch::range_server_tests::{Behavior, RangeServer};
use crate::product::gguf_py::{Pinned, UseSource};
use crate::product::jobs::{JobHandle, JobStore};
use crate::product::pairs::Run;
use crate::product::types::{RuntimeOwnership, RuntimeRegistration};
use crate::product::{ProductAction, ProductPaths};
use crate::testkit::TempDir;
use std::path::{Path, PathBuf};

struct Fixture {
    tmp: TempDir,
    job: JobHandle,
    store: JobStore,
}

impl Fixture {
    fn new(name: &str) -> Self {
        let tmp = TempDir::new(name);
        let store = JobStore::default();
        let job = store.create("prepare", tmp.join("job.log"));
        Self { tmp, job, store }
    }

    fn runtime(&self) -> PathBuf {
        self.tmp.join("runtime")
    }

    fn work(&self) -> PathBuf {
        self.tmp.join("models").join("m.prepared")
    }

    /// A tool file of the runtime, so that the step can start.
    fn tool(&self, name: &str) -> String {
        self.tmp
            .write(format!("runtime/tools/{name}"), b"# a tool\n");
        format!("tools/{name}")
    }

    fn run(&self, tool: &str, args: &[&str], makes: &str) -> Run {
        Run {
            tool: tool.to_owned(),
            args: args.iter().map(|arg| (*arg).to_owned()).collect(),
            makes: self.work().join(makes),
            members: Vec::new(),
            optional: false,
            gguf_py: true,
            download_bytes: None,
        }
    }

    fn prepare(
        &self,
        program: &Path,
        flags: &[&str],
        runs: &[Run],
    ) -> Result<(usize, usize), PrepareError> {
        let python = Interpreter {
            program,
            flags,
            env: &[],
            before_step: None,
        };
        prepare(&python, &self.runtime(), &self.work(), runs, &self.job)
            .map(|done| (done.ran, done.skipped))
    }
}

pub(super) fn this_binary() -> PathBuf {
    std::env::current_exe().expect("the test binary has a path")
}

#[test]
fn a_step_with_its_file_and_its_marker_is_skipped_and_nothing_is_started() {
    let fixture = Fixture::new("prepare-skip");
    let run = fixture.run("tools/pack.py", &[], "out");
    std::fs::create_dir_all(fixture.work()).unwrap();
    std::fs::write(&run.makes, b"done").unwrap();
    std::fs::write(marker_of(&run.makes), b"done\n").unwrap();
    // The program does not exist: starting it would fail.
    let never = fixture.tmp.join("never-started");
    assert_eq!(fixture.prepare(&never, &[], &[run]).unwrap(), (0, 1));
}

#[test]
fn a_file_without_a_marker_is_removed_and_made_again() {
    let fixture = Fixture::new("prepare-partial");
    let run = fixture.run(&fixture.tool("pack.py"), &[], "out");
    std::fs::create_dir_all(&run.makes).unwrap();
    std::fs::write(run.makes.join("half"), b"partial").unwrap();
    // The tool starts (so the leftover must have been taken away first) and makes nothing.
    let error = fixture
        .prepare(&this_binary(), &[], std::slice::from_ref(&run))
        .unwrap_err();
    assert!(
        matches!(error, PrepareError::MakesMissing { step: 1, .. }),
        "{error}"
    );
    assert!(!run.makes.exists());
}

#[test]
fn a_tool_that_ends_well_without_making_its_file_is_an_error_and_leaves_no_marker() {
    let fixture = Fixture::new("prepare-nothing-made");
    let run = fixture.run(&fixture.tool("pack.py"), &[], "out");
    let error = fixture
        .prepare(&this_binary(), &[], std::slice::from_ref(&run))
        .unwrap_err();
    assert!(
        error.to_string().contains("ended without making"),
        "{error}"
    );
    assert!(!marker_of(&run.makes).exists());
}

#[test]
fn a_failing_tool_names_its_step_and_stops() {
    let fixture = Fixture::new("prepare-fail");
    let runs = [
        fixture.run(&fixture.tool("two.py"), &["--no-such-flag"], "two"),
        fixture.run(&fixture.tool("three.py"), &[], "three"),
    ];
    let error = fixture.prepare(&this_binary(), &[], &runs).unwrap_err();
    let PrepareError::Step { step, tool, .. } = &error else {
        panic!("not a step failure: {error}");
    };
    assert_eq!((*step, tool.as_ref()), (1, "tools/two.py"));
}

/// An optional step that fails (the draft layers of a Strata model) leaves the model ready: it
/// and the optional steps after it are left out, the log says so, and nothing is an error.
#[test]
fn a_failing_optional_step_leaves_the_model_ready_without_it_and_the_rest() {
    let fixture = Fixture::new("prepare-optional");
    let done = fixture.run("tools/pack.py", &[], "pack");
    std::fs::create_dir_all(fixture.work()).unwrap();
    std::fs::write(&done.makes, b"pack").unwrap();
    std::fs::write(
        marker_of(&done.makes),
        b"done
",
    )
    .unwrap();
    let optional = |tool: &str, makes: &str| Run {
        optional: true,
        ..fixture.run(&fixture.tool(tool), &["--no-such-flag"], makes)
    };
    let runs = [
        done,
        optional("mtp_fetch.py", "mtp/a"),
        optional("mtp_rt.py", "mtp/b"),
    ];
    let python = Interpreter {
        program: &this_binary(),
        flags: &[],
        env: &[],
        before_step: None,
    };
    let prepared = prepare(
        &python,
        &fixture.runtime(),
        &fixture.work(),
        &runs,
        &fixture.job,
    )
    .expect("an optional failure is no error");
    assert_eq!(
        (prepared.ran, prepared.skipped, prepared.left_out),
        (0, 1, 2)
    );
    let why = prepared.why.expect("why the optional step failed");
    assert!(why.starts_with("tools/mtp_fetch.py: "), "{why}");
    assert!(!marker_of(&fixture.work().join("mtp/a")).exists());
}

#[test]
fn a_tool_that_is_not_a_file_inside_the_runtime_is_refused() {
    let fixture = Fixture::new("prepare-outside");
    let never = fixture.tmp.join("never-started");
    fixture.tmp.write("outside.py", b"# not the runtime's\n");
    fixture.tool("real.py");
    std::fs::create_dir_all(fixture.runtime().join("tools/dir")).unwrap();
    for tool in [
        "tools/../../outside.py",
        "tools/missing.py",
        "tools/dir",
        "tools",
        "/etc/passwd",
    ] {
        let error = fixture
            .prepare(&never, &[], &[fixture.run(tool, &[], "out")])
            .unwrap_err();
        assert!(
            matches!(error, PrepareError::ToolOutside { step: 1, .. }),
            "{tool}: {error}"
        );
    }
}

#[cfg(unix)]
#[test]
fn a_symlink_out_of_the_runtime_is_refused() {
    let fixture = Fixture::new("prepare-symlink");
    fixture.tmp.write("outside.py", b"# not the runtime's\n");
    fixture.tool("real.py");
    std::os::unix::fs::symlink(
        fixture.tmp.join("outside.py"),
        fixture.runtime().join("tools/link.py"),
    )
    .unwrap();
    let never = fixture.tmp.join("never-started");
    let error = fixture
        .prepare(&never, &[], &[fixture.run("tools/link.py", &[], "out")])
        .unwrap_err();
    assert!(matches!(error, PrepareError::ToolOutside { .. }), "{error}");
}

/// A fake interpreter: the shell script `body` at `name` below the temporary folder.
#[cfg(unix)]
fn interpreter(fixture: &Fixture, name: &str, body: &str) -> PathBuf {
    let path = fixture.tmp.join(name);
    crate::testkit::backend::write_fake_server(&path, &format!("#!/bin/sh\n{body}\n"));
    path
}

#[cfg(unix)]
#[test]
fn steps_run_in_order_with_the_isolating_flags_and_one_log_and_leave_markers() {
    let fixture = Fixture::new("prepare-order");
    let args = fixture.tmp.join("args");
    let python = interpreter(
        &fixture,
        "python",
        &format!(
            "echo \"$1 $2 $3 $5\" >> '{}'; echo \"output of $5\"; touch \"$6\"",
            args.display()
        ),
    );
    let runs = [
        fixture.run(&fixture.tool("one.py"), &["one", "BASE"], "a"),
        fixture.run(&fixture.tool("two.py"), &["two words", "BASE"], "b"),
    ];
    // `$5` is the made file: the fake makes it from the argument that names it.
    let runs = runs.map(|mut run| {
        run.args[1] = run.makes.to_string_lossy().into_owned();
        run
    });
    std::fs::create_dir_all(fixture.work()).unwrap();
    assert_eq!(
        fixture.prepare(&python, &super::ISOLATED, &runs).unwrap(),
        (2, 0)
    );
    let seen = std::fs::read_to_string(&args).unwrap();
    assert_eq!(seen, "-B -E -s one\n-B -E -s two words\n");
    for run in &runs {
        assert!(marker_of(&run.makes).exists());
    }
    let log = std::fs::read_to_string(fixture.tmp.join("job.log")).unwrap();
    let (first, second) = (log.find("output of one"), log.find("output of two words"));
    assert!(first.is_some() && second > first, "{log}");
    assert_eq!(log.matches("Running ").count(), 2, "{log}");
    // A second run finds both steps done.
    let never = fixture.tmp.join("never-started");
    assert_eq!(fixture.prepare(&never, &[], &runs).unwrap(), (0, 2));
}

#[test]
fn a_step_is_never_given_the_variables_that_would_choose_its_sources() {
    let env = environment(None);
    for name in [
        "STRATA_GGUF_PY",
        "STRATA_MTP_REVISION",
        "STRATA_SOURCE",
        "STRATA_ALLOW_UNPINNED",
        "HF_ENDPOINT",
        "MODELSCOPE_ENDPOINT",
    ] {
        assert!(env.contains(&(name, None)), "{name}: {env:?}");
    }
    assert_eq!(env.len(), REMOVED.len());
}

#[cfg(unix)]
#[test]
fn a_step_gets_the_variables_it_is_given_and_not_those_it_is_denied() {
    let fixture = Fixture::new("prepare-environment");
    let seen = fixture.tmp.join("seen");
    // `HOME` is set in the test's own environment: removing it is what proves the denial.
    let python = interpreter(
        &fixture,
        "python",
        &format!(
            "echo \"${{HOME-unset}} $IB_PREPARE_GIVEN\" > '{}'; touch \"$2\"",
            seen.display()
        ),
    );
    let mut run = fixture.run(&fixture.tool("one.py"), &["BASE"], "made");
    run.args[0] = run.makes.to_string_lossy().into_owned();
    let given = std::ffi::OsStr::new("given");
    let env = [("HOME", None), ("IB_PREPARE_GIVEN", Some(given))];
    let python = Interpreter {
        program: &python,
        flags: &[],
        env: &env,
        before_step: None,
    };
    let runs = [run];
    prepare(
        &python,
        &fixture.runtime(),
        &fixture.work(),
        &runs,
        &fixture.job,
    )
    .unwrap();
    assert_eq!(std::fs::read_to_string(&seen).unwrap(), "unset given\n");
    let log = std::fs::read_to_string(fixture.tmp.join("job.log")).unwrap();
    assert!(log.contains("With IB_PREPARE_GIVEN=given"), "{log}");
}

/// A service whose state registers `runtime`, on a data root with one prepared candidate.
pub(super) fn service_with(temp: &TempDir, runtime: RuntimeRegistration) -> ProductService {
    service_with_tail(
        temp,
        runtime,
        crate::product::pairs::synthetic::PREPARED_TAIL,
    )
}

/// [`service_with`], the candidate ending in `tail`.
fn service_with_tail(temp: &TempDir, runtime: RuntimeRegistration, tail: &str) -> ProductService {
    let paths = ProductPaths::from_root(temp.join("app"));
    storage::ensure_private_layout(&paths).expect("the layout");
    storage::write_json_atomic(
        &paths.state,
        &PersistedState {
            runtimes: vec![runtime],
            autostart_enabled: true,
            offer_untested_engines: false,
        },
    )
    .expect("the state file");
    temp.write(
        "app/pairs/prepared.toml",
        crate::product::pairs::synthetic::prepared_file(tail),
    );
    ProductService::open(paths, "unused-control-binary".into()).expect("a service")
}

pub(super) fn registration(temp: &TempDir, backend: &str, program: PathBuf) -> RuntimeRegistration {
    RuntimeRegistration {
        id: "rt".to_owned(),
        backend: backend.to_owned(),
        label: backend.to_owned(),
        version: "1.0".to_owned(),
        program,
        runtime_dir: Some(temp.join("runtime")),
        ownership: RuntimeOwnership::Adopted,
        source: None,
        integrity: None,
        previous: Vec::new(),
    }
}

fn act(service: &ProductService, temp: &TempDir, pair: &str) -> String {
    let action = ProductAction::PrepareModel {
        pair: pair.to_owned(),
        runtime: "rt".to_owned(),
    };
    act_on(service, temp, action)
}

fn act_on(service: &ProductService, temp: &TempDir, action: ProductAction) -> String {
    let job = service.inner.jobs.create("prepare", temp.join("job.log"));
    match service.run_action(action, &job) {
        Ok((result, _)) => result.to_string(),
        Err(error) => error.to_string(),
    }
}

#[test]
fn an_unknown_pair_a_wrong_engine_and_a_pair_without_steps_are_refused() {
    let temp = TempDir::new("prepare-refused");
    let service = service_with(&temp, registration(&temp, "llama-cpp", temp.join("python")));
    assert!(act(&service, &temp, "no-such-pair").contains("no candidate `no-such-pair`"));
    // The candidate is Strata's: a llama.cpp runtime may not run its steps.
    let words = act(&service, &temp, "example-prepared");
    assert!(
        words.contains("a llama-cpp runtime") && words.contains("needs strata"),
        "{words}"
    );
    let shipped = service
        .inner
        .rankings
        .offers(&service.inner.paths.root)
        .into_iter()
        .find(|offer| !offer.prepares())
        .expect("a shipped candidate without steps");
    assert!(act(&service, &temp, &shipped.id).contains("has no prepare steps"));
}

#[cfg(unix)]
#[test]
fn the_action_resolves_its_steps_from_the_candidate_and_runs_them() {
    let temp = TempDir::new("prepare-action");
    let python = temp.join("python");
    // The made file is `{work}/pack`: the seventh argument is the work folder.
    crate::testkit::backend::write_fake_server(&python, "#!/bin/sh\ntouch \"$7/pack\"\n");
    temp.write("runtime/tools/pack.py", b"# a tool\n");
    let service = service_with(&temp, registration(&temp, "strata", python));
    let result = act(&service, &temp, "example-prepared");
    assert_eq!(result, r#"{"ran":1,"skipped":0,"left_out":0}"#);
}

/// The synthetic candidate with its step needing llama.cpp's gguf-py.
fn needing_gguf_py() -> String {
    let tail = crate::product::pairs::synthetic::PREPARED_TAIL;
    let needs = tail.replace(
        "makes = \"{work}/pack\"\n",
        "makes = \"{work}/pack\"\nneeds = [\"gguf-py\"]\n",
    );
    assert_ne!(needs, tail);
    needs
}

/// What the loopback server serves for every file of a package of two.
pub(super) const MODULE: &[u8] = b"# a module\n";

/// A package of two files of [`MODULE`]; with `wrong`, the second is pinned to other bytes.
pub(super) fn package(wrong: bool) -> Vec<Pinned> {
    let digest = |bytes: &[u8]| {
        let found = crate::product::archive::digest_of(bytes, || false).unwrap();
        &*Box::leak(found.unwrap().into_boxed_str())
    };
    let second = if wrong {
        digest(b"other")
    } else {
        digest(MODULE)
    };
    let bytes = MODULE.len() as u64;
    vec![
        Pinned {
            path: "LICENSE",
            bytes,
            sha256: digest(MODULE),
        },
        Pinned {
            path: "gguf/__init__.py",
            bytes,
            sha256: second,
        },
    ]
}

#[test]
fn a_need_is_fetched_by_its_own_action_and_a_wrong_file_stops_the_preparation_before_step_1() {
    let temp = TempDir::new("prepare-needs");
    let server = RangeServer::start(MODULE, vec![Behavior::Serve { cut: None }]);
    let base = format!("http://127.0.0.1:{}", server.port);
    let runtime = registration(&temp, "strata", temp.join("never-started"));
    let service = service_with_tail(&temp, runtime, &needing_gguf_py());
    let fetch = || ProductAction::FetchPrepareNeeds {
        pair: "example-prepared".to_owned(),
    };

    let source = UseSource::new(base.clone(), package(false));
    let result = act_on(&service, &temp, fetch());
    let folder = service
        .inner
        .paths
        .root
        .join("support/gguf-py-3cf0325/gguf-py");
    assert!(result.contains("gguf_py"), "{result}");
    assert_eq!(
        std::fs::read(folder.join("gguf/__init__.py")).unwrap(),
        MODULE
    );
    assert_eq!(server.requests().len(), 2);
    drop(source);

    std::fs::remove_dir_all(&folder).unwrap();
    let _source = UseSource::new(base, package(true));
    let words = act(&service, &temp, "example-prepared");
    assert!(
        words.contains("gguf/__init__.py") && words.contains("nothing was installed"),
        "{words}"
    );
    assert!(!folder.exists());
}

#[test]
fn a_candidate_that_needs_nothing_more_fetches_nothing() {
    let temp = TempDir::new("prepare-needs-nothing");
    let service = service_with(&temp, registration(&temp, "strata", temp.join("python")));
    let action = ProductAction::FetchPrepareNeeds {
        pair: "example-prepared".to_owned(),
    };
    assert_eq!(act_on(&service, &temp, action), "{}");
    assert!(!service.inner.paths.root.join("support").exists());
}

#[cfg(unix)]
#[test]
fn the_steps_of_a_candidate_that_needs_gguf_py_get_its_folder() {
    let temp = TempDir::new("prepare-needs-env");
    let server = RangeServer::start(MODULE, vec![Behavior::Serve { cut: None }]);
    let _source = UseSource::new(format!("http://127.0.0.1:{}", server.port), package(false));
    let python = temp.join("python");
    let seen = temp.join("seen");
    let script = format!(
        "#!/bin/sh\nprintf %s \"$STRATA_GGUF_PY\" > '{}'\ntouch \"$7/pack\"\n",
        seen.display()
    );
    crate::testkit::backend::write_fake_server(&python, &script);
    temp.write("runtime/tools/pack.py", b"# a tool\n");
    let runtime = registration(&temp, "strata", python);
    let service = service_with_tail(&temp, runtime, &needing_gguf_py());

    assert_eq!(
        act(&service, &temp, "example-prepared"),
        r#"{"ran":1,"skipped":0,"left_out":0}"#
    );
    let folder = service
        .inner
        .paths
        .root
        .join("support/gguf-py-3cf0325/gguf-py");
    assert_eq!(
        std::fs::read_to_string(&seen).unwrap(),
        folder.display().to_string()
    );
}

/// [`needing_gguf_py`] with a second step.
#[cfg(unix)]
fn two_steps_needing_gguf_py() -> String {
    let step = "[[candidate.prepare]]
tool = \"tools/pack.py\"
args = [\"{model}\", \"{extra0}\", \"{work}\"]
makes = \"{work}/pack\"
needs = [\"gguf-py\"]
";
    let second = step.replace("{work}/pack\"", "{work}/pack2\"");
    needing_gguf_py().replacen(
        "
[candidate.floor]",
        &format!(
            "
{second}
[candidate.floor]"
        ),
        1,
    )
}

#[cfg(unix)]
#[test]
fn the_package_is_checked_again_before_every_step_and_the_job_log_says_so() {
    let temp = TempDir::new("prepare-needs-each-step");
    let server = RangeServer::start(MODULE, vec![Behavior::Serve { cut: None }]);
    let base = format!("http://127.0.0.1:{}", server.port);
    let _source = UseSource::new(base.clone(), package(false));
    let python = temp.join("python");
    // Each step damages the package, as a tool that ran for an hour might.
    let script = "#!/bin/sh
printf changed > \"$STRATA_GGUF_PY/gguf/__init__.py\"
touch \"$7/pack\" \"$7/pack2\"
";
    crate::testkit::backend::write_fake_server(&python, script);
    temp.write(
        "runtime/tools/pack.py",
        b"# a tool
",
    );
    let runtime = registration(&temp, "strata", python);
    let service = service_with_tail(&temp, runtime, &two_steps_needing_gguf_py());

    assert_eq!(
        act(&service, &temp, "example-prepared"),
        r#"{"ran":2,"skipped":0,"left_out":0}"#
    );

    // Two requests for the first fetch, none before step 1 (whole), two before step 2 (changed).
    assert_eq!(server.requests().len(), 4);
    let log = std::fs::read_to_string(temp.join("job.log")).unwrap();
    let line = format!("from {base}/3cf03257f219afbe7334045ff7c6a06ac68c627d/gguf-py");
    assert_eq!(log.matches(&line).count(), 2, "{log}");
    assert!(log.contains("is in place"), "{log}");
}

/// The draft of a model file added for `backend`, its arguments `args`.
#[allow(clippy::needless_pass_by_value)] // why: every caller passes `json!` literals
fn added(
    temp: &TempDir,
    backend: &str,
    file: &str,
    args: serde_json::Value,
) -> crate::product::types::ModelDraft {
    temp.write(file, b"GGUF");
    crate::product::types::ModelDraft {
        key: "poly".to_owned(),
        display_name: "Poly".to_owned(),
        backend: backend.to_owned(),
        runtime_id: "rt".to_owned(),
        artifact: temp.join(file),
        model_ref: None,
        context: 8192,
        fields: serde_json::json!({ "args": args }),
    }
}

/// Only a PolyStrata GGUF that names no tokenizer folder runs the tool; any other draft is
/// registered as it came, and nothing is started for it.
#[test]
fn a_draft_that_needs_no_tokenizer_is_left_as_it_came() {
    let temp = TempDir::new("poly-tokenizer-left");
    let never = temp.join("never-started");
    let service = service_with(&temp, registration(&temp, "polystrata", never));
    let job = service.inner.jobs.create("add", temp.join("job.log"));
    for draft in [
        added(&temp, "llama-cpp", "m.gguf", serde_json::json!([])),
        added(
            &temp,
            "polystrata",
            "m.gguf",
            serde_json::json!(["--tokenizer", "/t"]),
        ),
        added(
            &temp,
            "polystrata",
            "folder/config.json",
            serde_json::json!([]),
        ),
    ] {
        let kept = service
            .with_poly_tokenizer(&draft, &job)
            .expect("no tool runs");
        assert_eq!(kept.fields, draft.fields);
    }
}

/// The tool is the runtime's own and runs through the preparation runner: one that fails stops the
/// add with the step's words, and no row is written with a folder that was not made.
#[test]
fn a_polystrata_gguf_runs_the_runtimes_tokenizer_tool() {
    let temp = TempDir::new("poly-tokenizer-fails");
    temp.write("runtime/tools/strata_tokenizer.py", b"# a tool\n");
    // The test binary refuses the interpreter's flags: the step fails.
    let service = service_with(&temp, registration(&temp, "polystrata", this_binary()));
    let job = service.inner.jobs.create("add", temp.join("job.log"));
    let draft = added(&temp, "polystrata", "m.gguf", serde_json::json!([]));
    let words = service
        .with_poly_tokenizer(&draft, &job)
        .expect_err("the tool failed")
        .to_string();
    assert!(words.contains("tools/strata_tokenizer.py"), "{words}");
}

#[cfg(unix)]
#[test]
fn the_row_of_a_polystrata_gguf_names_the_folder_the_tool_wrote() {
    let temp = TempDir::new("poly-tokenizer-row");
    let python = temp.join("python");
    // -B -E -s <tool> --gguf <model> --out <work>: as the real tool, it writes `<work>/tokenizer/`.
    crate::testkit::backend::write_fake_server(
        &python,
        "#!/bin/sh\nmkdir -p \"$8/tokenizer\" && touch \"$8/tokenizer/vocab.json\"\n",
    );
    temp.write("runtime/terminal/serve/server.py", b"# a server\n");
    temp.write("runtime/terminal/tools/strata_tokenizer.py", b"# a tool\n");
    let service = service_with(&temp, registration(&temp, "polystrata", python));
    let job = service.inner.jobs.create("add", temp.join("job.log"));
    let draft = added(
        &temp,
        "polystrata",
        "m.gguf",
        serde_json::json!(["--threads", "8"]),
    );
    let folder = service
        .inner
        .paths
        .models
        .join("poly.prepared")
        .join("tokenizer");

    let row = service
        .with_poly_tokenizer(&draft, &job)
        .expect("the tool ran");

    assert_eq!(
        row.fields,
        serde_json::json!({ "args": ["--threads", "8", "--tokenizer", folder] })
    );
    assert!(
        folder.join("vocab.json").is_file(),
        "the row names the folder that holds the files"
    );
}

/// A preparation whose only steps that need gguf-py are optional ones (the draft layers of a model
/// set up earlier) gives them the folder too: before, it was set only when a required step needed
/// it, and `mtp_pack.py` failed with "gguf-py was not found" after the package had been fetched.
#[test]
fn optional_steps_that_need_gguf_py_are_given_its_folder() {
    let temp = TempDir::new("prepare-needs-optional-folder");
    let paths = ProductPaths::from_root(temp.join("root"));
    assert_eq!(
        super::steps_gguf_py(&paths, true),
        Some(paths.root.join("support/gguf-py-3cf0325/gguf-py"))
    );
    assert_eq!(super::steps_gguf_py(&paths, false), None);
}

/// [`needing_gguf_py`] with the step that needs it optional, after a required one that does not:
/// only optional steps are left that need the package.
#[cfg(unix)]
fn optional_step_needing_gguf_py() -> String {
    let tail = crate::product::pairs::synthetic::PREPARED_TAIL;
    let optional = "[[candidate.prepare]]
tool = \"tools/pack.py\"
args = [\"{model}\", \"{extra0}\", \"{work}\"]
makes = \"{work}/pack2\"
needs = [\"gguf-py\"]
optional = true
";
    tail.replacen(
        "\n[candidate.floor]",
        &format!("\n{optional}\n[candidate.floor]"),
        1,
    )
}

#[cfg(unix)]
#[test]
fn an_optional_step_that_needs_gguf_py_gets_its_folder_when_no_required_step_does() {
    let temp = TempDir::new("prepare-needs-optional-env");
    let server = RangeServer::start(MODULE, vec![Behavior::Serve { cut: None }]);
    let _source = UseSource::new(format!("http://127.0.0.1:{}", server.port), package(false));
    let python = temp.join("python");
    let seen = temp.join("seen");
    let script = format!(
        "#!/bin/sh\nprintf %s \"$STRATA_GGUF_PY\" > '{}'\ntouch \"$7/pack\" \"$7/pack2\"\n",
        seen.display()
    );
    crate::testkit::backend::write_fake_server(&python, &script);
    temp.write("runtime/tools/pack.py", b"# a tool\n");
    let runtime = registration(&temp, "strata", python);
    let service = service_with_tail(&temp, runtime, &optional_step_needing_gguf_py());

    assert_eq!(
        act(&service, &temp, "example-prepared"),
        r#"{"ran":2,"skipped":0,"left_out":0}"#
    );
    let folder = service
        .inner
        .paths
        .root
        .join("support/gguf-py-3cf0325/gguf-py");
    assert_eq!(
        std::fs::read_to_string(&seen).unwrap(),
        folder.display().to_string()
    );
}

/// A step that fetches nothing shows that it prepares, also after the gguf-py its need fetched
/// right before it (the fresh setup's pack step): the job's stage is not left on that download.
#[test]
fn a_step_after_a_need_was_fetched_shows_it_prepares() {
    let fixture = Fixture::new("prepare-stage-after-need");
    let run = fixture.run(
        &fixture.tool("mtp_pack.py"),
        &["--no-such-flag"],
        "mtp/pack",
    );
    let job = fixture.job.clone();
    let fetched = move |_: &crate::product::archive::ToolLog| {
        job.progress(
            crate::product::types::JobStage::Downloading,
            41,
            Some(41),
            "Fetching llama.cpp's gguf-py",
        );
        Ok(())
    };
    let python = Interpreter {
        program: &this_binary(),
        flags: &[],
        env: &[],
        before_step: Some(&fetched),
    };
    let _ = prepare(
        &python,
        &fixture.runtime(),
        &fixture.work(),
        &[run],
        &fixture.job,
    );
    let stage = fixture
        .store
        .snapshots()
        .into_iter()
        .map(|job| job.stage)
        .next();
    assert_eq!(stage, Some(crate::product::types::JobStage::Preparing));
}
