//! A step whose file lies in a folder the launch checks (Strata's draft layers: `rt/dense.txt` with
//! `dense.bin` and `experts.bin`) is done only while all the folder's files are there with bytes in
//! them, as the launch asks of the folder; a folder that was damaged after the setup is made again,
//! and a complete one is not. The tool is a fake interpreter, a shell script.

use super::{Interpreter, marker_of, prepare};
use crate::product::jobs::{JobHandle, JobStore};
use crate::product::pairs::Run;
use crate::testkit::TempDir;
use std::path::PathBuf;

/// A fake interpreter's script that writes the three files of the folder it is given.
const WRITES_THE_FOLDER: &str =
    "mkdir -p \"$2\" && for f in experts.bin dense.bin dense.txt; do echo made > \"$2/$f\"; done";

struct Folder {
    tmp: TempDir,
    job: JobHandle,
    _store: JobStore,
}

impl Folder {
    /// A work folder whose `mtp/rt` holds the three files and the marker of a finished step.
    fn finished() -> Self {
        let tmp = TempDir::new("prepare-beside");
        let store = JobStore::default();
        let job = store.create("prepare", tmp.join("job.log"));
        tmp.write("runtime/tools/mtp_rt.py", b"# a tool\n");
        let folder = Self {
            tmp,
            job,
            _store: store,
        };
        for name in ["dense.txt", "dense.bin", "experts.bin"] {
            folder
                .tmp
                .write(format!("m.prepared/mtp/rt/{name}"), b"made\n");
        }
        std::fs::write(marker_of(&folder.rt().join("dense.txt")), b"done\n").unwrap();
        folder
    }

    fn rt(&self) -> PathBuf {
        self.tmp.join("m.prepared/mtp/rt")
    }

    fn run(&self) -> Run {
        Run {
            tool: "tools/mtp_rt.py".to_owned(),
            args: vec![self.rt().to_string_lossy().into_owned()],
            makes: self.rt().join("dense.txt"),
            members: ["dense.txt", "dense.bin", "experts.bin"]
                .map(|name| self.rt().join(name))
                .to_vec(),
            optional: true,
            gguf_py: false,
            download_bytes: None,
        }
    }

    /// The step prepared with a fake interpreter whose script is `body`: how many ran and were skipped.
    fn prepare(&self, body: &str) -> Result<(usize, usize), super::PrepareError> {
        self.prepare_run(body, self.run())
    }

    /// [`Folder::prepare`] with the step `run`.
    fn prepare_run(&self, body: &str, run: Run) -> Result<(usize, usize), super::PrepareError> {
        let program = self.tmp.join("python");
        crate::testkit::backend::write_fake_server(&program, &format!("#!/bin/sh\n{body}\n"));
        let python = Interpreter {
            program: &program,
            flags: &[],
            env: &[],
            before_step: None,
        };
        let work = self.tmp.join("m.prepared");
        prepare(&python, &self.tmp.join("runtime"), &work, &[run], &self.job)
            .map(|done| (done.ran, done.skipped))
    }

    /// Whether the three files have bytes and the step has its marker.
    fn whole(&self) -> bool {
        let bytes = |name: &str| std::fs::read(self.rt().join(name)).is_ok_and(|b| !b.is_empty());
        ["dense.txt", "dense.bin", "experts.bin"]
            .iter()
            .all(|name| bytes(name))
            && marker_of(&self.rt().join("dense.txt")).exists()
    }
}

#[test]
fn a_complete_folder_is_skipped_and_nothing_is_started() {
    let folder = Folder::finished();
    // A start would fail: the script ends with an error.
    assert_eq!(folder.prepare("exit 1").unwrap(), (0, 1));
    assert!(folder.whole());
}

#[test]
fn a_folder_that_lost_a_file_beside_the_made_one_is_made_again() {
    let folder = Folder::finished();
    std::fs::remove_file(folder.rt().join("experts.bin")).unwrap();
    assert_eq!(folder.prepare(WRITES_THE_FOLDER).unwrap(), (1, 0));
    assert!(folder.whole());
    // Made whole, it is skipped the next time.
    assert_eq!(folder.prepare("exit 1").unwrap(), (0, 1));
}

#[test]
fn a_file_beside_the_made_one_that_is_empty_counts_as_missing() {
    let folder = Folder::finished();
    std::fs::write(folder.rt().join("dense.bin"), b"").unwrap();
    assert_eq!(folder.prepare(WRITES_THE_FOLDER).unwrap(), (1, 0));
    assert!(folder.whole());
}

#[test]
fn a_rerun_that_is_cut_short_leaves_no_marker_of_the_run_before() {
    let folder = Folder::finished();
    std::fs::remove_file(folder.rt().join("experts.bin")).unwrap();
    // The step is optional, as the real one: its failure leaves it out, and no error.
    let cut = "echo half > \"$2/dense.txt\"; exit 1";
    assert_eq!(folder.prepare(cut).unwrap(), (0, 0));
    assert!(!marker_of(&folder.rt().join("dense.txt")).exists());
    // What the failed run left is no finished step: it is made again.
    assert_eq!(folder.prepare(WRITES_THE_FOLDER).unwrap(), (1, 0));
}

/// The launch drops a folder whose `dense.txt` has no bytes, so the file the step makes is held to
/// it as well: power lost after the tool leaves the marker and an empty file.
#[test]
fn an_empty_file_the_step_made_is_made_again() {
    let folder = Folder::finished();
    std::fs::write(folder.rt().join("dense.txt"), b"").unwrap();
    assert_eq!(folder.prepare(WRITES_THE_FOLDER).unwrap(), (1, 0));
    assert!(folder.whole());
}

/// A step whose file is in no folder the launch checks stays done by its file and its marker.
#[test]
fn a_step_in_no_launch_folder_is_done_by_its_file_and_marker_alone() {
    let folder = Folder::finished();
    std::fs::write(folder.rt().join("dense.txt"), b"").unwrap();
    let run = Run {
        members: Vec::new(),
        ..folder.run()
    };
    assert_eq!(folder.prepare_run("exit 1", run).unwrap(), (0, 1));
}
