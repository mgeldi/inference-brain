//! The steps of a preparation against invented tools: the checks that come first, the skip of a
//! step whose file is there, and the order. The portable cases start the test binary itself, which
//! ends with success when given a filter that matches nothing and with failure on an unknown flag.

use super::{PrepareError, check_work, prepare};
use crate::product::jobs::{JobHandle, JobStore};
use crate::product::types::PrepareRun;
use crate::testkit::TempDir;
use std::path::{Path, PathBuf};

struct Fixture {
    tmp: TempDir,
    job: JobHandle,
}

impl Fixture {
    fn new(name: &str) -> Self {
        let tmp = TempDir::new(name);
        let job = JobStore::default().create("prepare", tmp.join("job.log"));
        Self { tmp, job }
    }

    fn runtime(&self) -> PathBuf {
        self.tmp.join("runtime")
    }

    fn models(&self) -> PathBuf {
        self.tmp.join("models")
    }

    fn work(&self) -> PathBuf {
        self.models().join("m.prepared")
    }

    fn run(&self, tool: &str, args: &[&str], makes: &str) -> PrepareRun {
        PrepareRun {
            tool: tool.to_owned(),
            args: args.iter().map(|arg| (*arg).to_owned()).collect(),
            makes: self.work().join(makes),
        }
    }

    fn prepare(&self, program: &Path, runs: &[PrepareRun]) -> Result<(usize, usize), PrepareError> {
        prepare(program, &self.runtime(), &self.work(), runs, &self.job)
    }
}

fn this_binary() -> PathBuf {
    std::env::current_exe().expect("the test binary has a path")
}

#[test]
fn a_step_whose_file_exists_is_skipped_and_nothing_is_started() {
    let fixture = Fixture::new("prepare-skip");
    std::fs::create_dir_all(fixture.work()).unwrap();
    std::fs::write(fixture.work().join("out"), b"done").unwrap();
    let runs = [fixture.run("tools/pack.py", &[], "out")];
    // The program does not exist: starting it would fail.
    let never = fixture.tmp.join("never-started");
    assert_eq!(fixture.prepare(&never, &runs).unwrap(), (0, 1));
}

#[test]
fn a_step_that_is_not_done_runs_the_program() {
    let fixture = Fixture::new("prepare-run");
    let runs = [fixture.run("tools/pack.py", &[], "out")];
    assert_eq!(fixture.prepare(&this_binary(), &runs).unwrap(), (1, 0));
    assert!(fixture.work().is_dir());
}

#[test]
fn a_failing_tool_names_its_step_and_stops() {
    let fixture = Fixture::new("prepare-fail");
    let runs = [
        fixture.run("tools/one.py", &[], "one"),
        fixture.run("tools/two.py", &["--no-such-flag"], "two"),
        fixture.run("tools/three.py", &[], "three"),
    ];
    let error = fixture.prepare(&this_binary(), &runs).unwrap_err();
    let PrepareError::Step { step, tool, .. } = &error else {
        panic!("not a step failure: {error}");
    };
    assert_eq!((*step, tool.as_str()), (2, "tools/two.py"));
    assert!(error.to_string().contains("step 2 (`tools/two.py`)"));
}

#[test]
fn nothing_starts_when_a_path_is_outside() {
    let fixture = Fixture::new("prepare-outside");
    let never = fixture.tmp.join("never-started");
    let good = fixture.run("tools/pack.py", &[], "out");
    for tool in [
        "tools/../../evil.py",
        "tools/../x.py",
        "other/pack.py",
        "/etc/passwd",
        "tools",
    ] {
        let runs = [good.clone(), fixture.run(tool, &[], "out2")];
        let error = fixture.prepare(&never, &runs).unwrap_err();
        assert!(
            matches!(error, PrepareError::ToolOutside { step: 2, .. }),
            "{tool}: {error}"
        );
    }
    let mut escaping = good.clone();
    escaping.makes = fixture.models().join("elsewhere");
    assert!(matches!(
        fixture.prepare(&never, &[escaping]).unwrap_err(),
        PrepareError::MakesOutside { step: 1, .. }
    ));
    let mut climbing = good;
    climbing.makes = fixture.work().join("..").join("elsewhere");
    assert!(matches!(
        fixture.prepare(&never, &[climbing]).unwrap_err(),
        PrepareError::MakesOutside { .. }
    ));
    assert!(!fixture.work().exists());
}

#[cfg(unix)]
#[test]
fn steps_run_in_order_with_their_arguments() {
    let fixture = Fixture::new("prepare-order");
    let tools = fixture.runtime().join("tools");
    std::fs::create_dir_all(&tools).unwrap();
    std::fs::write(tools.join("note.sh"), "echo \"$1\" >> \"$2\"\n").unwrap();
    let log = fixture.tmp.join("order.log");
    let log = log.to_str().unwrap();
    let runs = [
        fixture.run("tools/note.sh", &["one", log], "one"),
        fixture.run("tools/note.sh", &["two words", log], "two"),
    ];
    let program = Path::new("/bin/sh");
    assert_eq!(fixture.prepare(program, &runs).unwrap(), (2, 0));
    assert_eq!(std::fs::read_to_string(log).unwrap(), "one\ntwo words\n");
}

#[test]
fn a_work_folder_outside_the_models_folder_is_refused() {
    let fixture = Fixture::new("prepare-work");
    assert!(check_work(&fixture.models(), &fixture.work()).is_ok());
    for work in [
        fixture.tmp.join("elsewhere"),
        fixture.models(),
        fixture.models().join("..").join("elsewhere"),
    ] {
        assert!(matches!(
            check_work(&fixture.models(), &work),
            Err(PrepareError::WorkOutside { .. })
        ));
    }
}
