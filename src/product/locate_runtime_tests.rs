//! The look for an engine's program in a picked folder (`product::locate_runtime`): what is found
//! and in which order, how deep the search goes, what is never run, how a version is read, and the
//! words of the two refusals. The processes of the version probes are answered by a host the test
//! owns; one test runs a real script through the product's own host.

use super::locate_runtime::{LocateError, locate_runtime};
use crate::backend_kind::BackendKind;
use crate::backends::adapter::adapter;
use crate::backends::builds::ProbeHold;
use crate::backends::program::{Hosting, ProgramSpec, VersionRead};
use crate::testkit::TempDir;

fn llama() -> &'static ProgramSpec {
    adapter(BackendKind::LlamaCpp).program()
}

#[test]
fn a_path_that_is_not_there_is_refused_with_the_path_in_the_words() {
    let temp = TempDir::new("locate-missing");
    let missing = temp.join("nothing-here");
    let error = locate_runtime("llama-cpp", &missing, || ProbeHold::Run)
        .expect_err("a missing folder is refused");
    assert!(matches!(error, LocateError::Unreadable { .. }), "{error}");
    assert!(
        error.to_string().contains("nothing-here"),
        "the words name what was picked: {error}"
    );
}

#[test]
fn an_engine_that_is_none_is_refused_by_name() {
    let temp = TempDir::new("locate-unknown");
    let error =
        locate_runtime("no-such-engine", temp.path(), || ProbeHold::Run).expect_err("an unknown");
    assert!(
        matches!(&error, LocateError::UnknownBackend { name } if name == "no-such-engine"),
        "{error}"
    );
    assert_eq!(
        error.to_string(),
        "`no-such-engine` is not an engine this version of Inference Brain knows"
    );
}

#[test]
fn every_engine_declares_a_program_to_look_for() {
    for kind in BackendKind::ALL {
        let spec = adapter(kind).program();
        assert!(!spec.names.is_empty(), "{} names no program", kind.as_str());
        // An interpreter is asked for a package's version or not run at all; it is never asked
        // for a build number, which only a native program prints.
        if spec.hosting == Hosting::PythonEnvironment {
            assert!(
                matches!(
                    spec.version,
                    VersionRead::Unread | VersionRead::PythonDistribution { .. }
                ),
                "{}",
                kind.as_str()
            );
        }
        // The arguments of a read are never refused for a name the adapter declares.
        if let VersionRead::PythonDistribution { .. } = spec.version {
            assert!(spec.version.args().is_some(), "{}", kind.as_str());
        }
    }
    assert_eq!(llama().file_names().len(), 1);
}

/// WIN-111: the folder of a FreeToken runtime the product installed on Windows holds its
/// interpreter as `python/python.exe`, with no `pyvenv.cfg`. The folder is offered as a pick of the
/// file is: the interpreter, and its own folder as the runtime directory.
#[cfg(windows)]
#[test]
fn the_portable_windows_python_of_an_installed_runtime_is_found_in_its_folder() {
    let canonical = |path: &std::path::Path| crate::platform::fs::canonical_path(path).ok();
    let temp = TempDir::new("locate-windows-python");
    let program = temp.write("0.2.2/python/python.exe", "MZ");
    temp.write("0.2.2/python/Lib/site-packages/README.txt", "synthetic");
    let found = locate_runtime("freetoken", temp.path(), || ProbeHold::Run).expect("a folder");
    assert!(!found.blocked, "{found:?}");
    let [candidate] = found.candidates.as_slice() else {
        panic!("one interpreter is offered: {found:?}");
    };
    assert_eq!(canonical(&candidate.program), canonical(&program));
    assert_eq!(candidate.runtime_dir.file_name(), Some("python".as_ref()));
    let picked = locate_runtime("freetoken", &program, || ProbeHold::Run).expect("a file");
    assert_eq!(
        canonical(&picked.candidates[0].runtime_dir),
        canonical(&candidate.runtime_dir),
        "the folder and the file register the same runtime directory"
    );
}

/// WIN-134: the folder of a vLLM the product installed on Windows holds the pip console script
/// `python\Scripts\vllm.exe`, which names the interpreter it was installed with by its absolute
/// path, a staging folder that is gone. The folder search offers the portable interpreter beside it,
/// the program the product's own installation runs, with the version of its package.
#[cfg(windows)]
#[test]
fn a_vllm_folder_offers_the_portable_interpreter_and_not_its_console_script() {
    let canonical = |path: &std::path::Path| crate::platform::fs::canonical_path(path).ok();
    let temp = TempDir::new("locate-windows-vllm");
    let python = temp.write("vllm-0.29.0/python/python.exe", "MZ");
    temp.write("vllm-0.29.0/python/Scripts/vllm.exe", "MZ");
    temp.write(
        "vllm-0.29.0/python/Lib/site-packages/vllm-0.29.0.dist-info/METADATA",
        "Name: vllm\nVersion: 0.29.0\n",
    );
    let found = locate_runtime("vllm", temp.path(), || ProbeHold::Run).expect("a folder");
    let [candidate] = found.candidates.as_slice() else {
        panic!("one program is offered: {found:?}");
    };
    assert_eq!(canonical(&candidate.program), canonical(&python));
    assert_eq!(candidate.version.as_deref(), Some("0.29.0"));
}

#[cfg(unix)]
mod on_unix {
    use super::super::locate_runtime::{
        Expects, LocateError, LocatedRuntime, MAX_CANDIDATES, MAX_DEPTH, MAX_LISTINGS, Picked,
    };
    use super::*;
    use crate::backends::builds::{ProbeCtx, ProbeHold, ProbeHost, ProbeOutput, SystemProbeHost};
    use crate::backends::program::RuntimeDir;
    use crate::platform::fs::canonical_path;
    use crate::sync::LockExt;
    use crate::testkit::backend::write_fake_server;
    use std::io;
    use std::os::unix::fs::symlink;
    use std::path::{Path, PathBuf};
    use std::sync::Mutex;
    use std::time::Duration;

    /// How a test host answers a probe: from the program that was run.
    type Answer = Box<dyn Fn(&Path) -> io::Result<ProbeOutput> + Send + Sync>;

    /// A host that answers each probe from a function of the program, and remembers what was run.
    struct Host {
        answer: Answer,
        ran: Mutex<Vec<(PathBuf, Vec<String>)>>,
    }

    impl Host {
        fn answering(
            answer: impl Fn(&Path) -> io::Result<ProbeOutput> + Send + Sync + 'static,
        ) -> Self {
            Self {
                answer: Box::new(answer),
                ran: Mutex::new(Vec::new()),
            }
        }

        /// Every program prints `text` and exits well.
        fn printing(text: &'static str) -> Self {
            Self::answering(move |_| {
                Ok(ProbeOutput {
                    success: true,
                    text: text.to_owned(),
                })
            })
        }

        fn ran(&self) -> Vec<PathBuf> {
            self.ran
                .lock_recover()
                .iter()
                .map(|(program, _)| program.clone())
                .collect()
        }
    }

    impl ProbeHost for Host {
        fn run(
            &self,
            program: &Path,
            args: &[&str],
            _deadline: Duration,
        ) -> io::Result<ProbeOutput> {
            self.ran.lock_recover().push((
                program.to_path_buf(),
                args.iter().map(|arg| (*arg).to_owned()).collect(),
            ));
            (self.answer)(program)
        }
    }

    const LLAMA_LINE: &str = "ggml_cuda_init: found 1 CUDA devices\nversion: 6871 (e4e915912)\n";

    /// The look while no model serves.
    fn locate_with(
        host: &dyn ProbeHost,
        spec: &ProgramSpec,
        path: &Path,
    ) -> Result<LocatedRuntime, LocateError> {
        locate_while(host, false, spec, path)
    }

    /// The look while a model serves, or does not.
    fn locate_while(
        host: &dyn ProbeHost,
        serving: bool,
        spec: &ProgramSpec,
        path: &Path,
    ) -> Result<LocatedRuntime, LocateError> {
        super::super::locate_runtime::locate_with(host, &ProbeCtx::new(move || serving), spec, path)
    }

    /// The folder `temp` as the search names it (after the system's own links).
    fn root_of(temp: &TempDir) -> PathBuf {
        canonical_path(temp.path()).expect("the temporary folder is there")
    }

    fn program(temp: &TempDir, relative: &str) -> PathBuf {
        let path = temp.join(relative);
        write_fake_server(&path, "#!/bin/sh\nexit 0\n");
        path
    }

    #[test]
    fn the_program_in_a_source_build_is_found_and_its_build_number_read() {
        let temp = TempDir::new("locate-build");
        program(&temp, "build/bin/llama-server");
        let host = Host::printing(LLAMA_LINE);

        let located = locate_with(&host, llama(), temp.path()).expect("the folder is there");

        let root = root_of(&temp);
        assert_eq!(located.picked, Picked::Folder);
        assert_eq!(located.expected, ["llama-server"]);
        assert!(!located.more);
        assert_eq!(located.candidates.len(), 1, "{located:?}");
        let found = &located.candidates[0];
        assert_eq!(found.program, root.join("build/bin/llama-server"));
        assert_eq!(
            found.runtime_dir,
            root.join("build/bin"),
            "the libraries sit beside the program"
        );
        assert_eq!(found.version.as_deref(), Some("b6871"));
        assert_eq!(
            host.ran.lock_recover().clone(),
            [(
                root.join("build/bin/llama-server"),
                vec!["--version".to_owned()]
            )],
            "the program was run once, with the version flag"
        );
    }

    #[test]
    fn several_programs_are_listed_shallowest_first_each_with_its_own_version() {
        let temp = TempDir::new("locate-several");
        program(&temp, "build/bin/Release/llama-server");
        program(&temp, "llama-b9/llama-server");
        program(&temp, "bin/llama-server");
        let host = Host::answering(|program| {
            let build = if program.ends_with("bin/llama-server")
                && !program.ends_with("Release/llama-server")
            {
                "version: 100 (aaa)"
            } else {
                "version: 200 (bbb)"
            };
            Ok(ProbeOutput {
                success: true,
                text: build.to_owned(),
            })
        });

        let located = locate_with(&host, llama(), temp.path()).expect("the folder is there");

        let root = root_of(&temp);
        let order = located
            .candidates
            .iter()
            .map(|candidate| {
                candidate
                    .program
                    .strip_prefix(&root)
                    .expect("inside")
                    .to_owned()
            })
            .collect::<Vec<_>>();
        assert_eq!(
            order,
            [
                PathBuf::from("bin/llama-server"),
                PathBuf::from("llama-b9/llama-server"),
                PathBuf::from("build/bin/Release/llama-server"),
            ]
        );
        let versions = located
            .candidates
            .iter()
            .map(|candidate| candidate.version.clone())
            .collect::<Vec<_>>();
        assert_eq!(
            versions,
            [
                Some("b100".to_owned()),
                Some("b200".to_owned()),
                Some("b200".to_owned())
            ]
        );
    }

    #[test]
    fn the_search_goes_three_levels_down_and_no_further() {
        let temp = TempDir::new("locate-depth");
        assert_eq!(MAX_DEPTH, 3);
        program(&temp, "a/b/c/llama-server");
        program(&temp, "a/b/c/d/llama-server");
        let host = Host::printing(LLAMA_LINE);

        let located = locate_with(&host, llama(), temp.path()).expect("the folder is there");

        let root = root_of(&temp);
        let found = located
            .candidates
            .iter()
            .map(|candidate| candidate.program.clone())
            .collect::<Vec<_>>();
        assert_eq!(found, [root.join("a/b/c/llama-server")]);
    }

    #[test]
    fn a_folder_without_the_program_finds_nothing_and_runs_nothing() {
        let temp = TempDir::new("locate-none");
        temp.write("README.txt", "not an engine");
        program(&temp, "bin/llama-cli");
        // A file of the right name that may not be run is not a program.
        temp.write("bin/llama-server", "plain data");
        let host = Host::printing(LLAMA_LINE);

        let located = locate_with(&host, llama(), temp.path()).expect("the folder is there");

        assert!(located.candidates.is_empty(), "{located:?}");
        assert_eq!(
            located.expected,
            ["llama-server"],
            "the words can name the file"
        );
        assert_eq!(located.expects, Expects::Program);
        assert!(
            located.blocked,
            "a file of that name is there, and the answer says it cannot be used"
        );
        assert!(!located.cut);
        assert!(host.ran().is_empty(), "nothing was run");
    }

    #[test]
    fn a_folder_that_has_no_file_of_the_name_is_not_blocked() {
        let temp = TempDir::new("locate-empty");
        program(&temp, "bin/llama-cli");
        let located = locate_with(&Host::printing(LLAMA_LINE), llama(), temp.path())
            .expect("the folder is there");
        assert!(located.candidates.is_empty());
        assert!(!located.blocked, "{located:?}");
    }

    #[test]
    fn a_link_out_of_the_folder_is_neither_offered_nor_run() {
        let outside = TempDir::new("locate-outside");
        program(&outside, "llama-server");
        program(&outside, "inner/llama-server");
        let temp = TempDir::new("locate-links");
        std::fs::create_dir_all(temp.join("bin")).expect("create bin");
        symlink(outside.join("llama-server"), temp.join("bin/llama-server")).expect("link a file");
        symlink(outside.path(), temp.join("linked")).expect("link a folder");
        let host = Host::printing(LLAMA_LINE);

        let located = locate_with(&host, llama(), temp.path()).expect("the folder is there");

        assert!(located.candidates.is_empty(), "{located:?}");
        assert!(
            located.blocked,
            "the link that leaves the folder is said, not hidden"
        );
        assert!(host.ran().is_empty(), "nothing outside the folder was run");
    }

    #[test]
    fn a_link_inside_the_folder_offers_its_program_once_and_a_loop_ends() {
        let temp = TempDir::new("locate-inside");
        let real = program(&temp, "real/llama-server");
        std::fs::create_dir_all(temp.join("bin")).expect("create bin");
        symlink(&real, temp.join("bin/llama-server")).expect("link the program");
        symlink(temp.path(), temp.join("loop")).expect("link the folder to itself");
        symlink("loop", temp.join("again")).expect("link the link");
        let host = Host::printing(LLAMA_LINE);

        let located = locate_with(&host, llama(), temp.path()).expect("the folder is there");

        assert_eq!(
            located.candidates.len(),
            1,
            "two names, one program: {located:?}"
        );
        assert_eq!(host.ran().len(), 1, "and it is read once");
    }

    #[test]
    fn a_version_the_program_does_not_state_stays_empty() {
        let temp = TempDir::new("locate-noversion");
        program(&temp, "llama-server");
        for host in [
            Host::printing("version: 0 (unknown)"),
            Host::printing("usage: llama-server"),
            Host::answering(|_| Err(io::Error::from(io::ErrorKind::TimedOut))),
            Host::answering(|_| {
                Ok(ProbeOutput {
                    success: false,
                    text: LLAMA_LINE.to_owned(),
                })
            }),
        ] {
            let located = locate_with(&host, llama(), temp.path()).expect("the folder is there");
            assert_eq!(located.candidates.len(), 1);
            assert_eq!(located.candidates[0].version, None);
        }
    }

    #[test]
    fn more_programs_than_the_answer_holds_are_cut_and_said() {
        let temp = TempDir::new("locate-more");
        for index in 0..=MAX_CANDIDATES {
            program(&temp, &format!("build-{index}/llama-server"));
        }
        let host = Host::printing(LLAMA_LINE);

        let located = locate_with(&host, llama(), temp.path()).expect("the folder is there");

        assert_eq!(located.candidates.len(), MAX_CANDIDATES);
        assert!(located.more);
        assert_eq!(
            host.ran().len(),
            MAX_CANDIDATES,
            "only the ones shown are run"
        );
    }

    #[test]
    fn ninfer_without_a_version_in_its_files_is_never_run_and_is_still_offered() {
        let temp = TempDir::new("locate-ninfer");
        program(&temp, "bin/ninfer-serve");
        let host = Host::printing("ninfer-serve 0.3.1\n");

        let located = locate_runtime_with(&host, BackendKind::NInfer, temp.path());

        let root = root_of(&temp);
        assert_eq!(located.expected, ["ninfer-serve"]);
        assert!(
            located.version_held.is_none(),
            "nothing would have been run"
        );
        assert_eq!(located.candidates.len(), 1);
        assert_eq!(located.candidates[0].program, root.join("bin/ninfer-serve"));
        assert_eq!(located.candidates[0].version, None);
        assert!(host.ran().is_empty(), "NInfer is never started to ask it");
    }

    #[test]
    fn a_native_engine_whose_files_state_the_version_is_not_run() {
        let temp = TempDir::new("locate-ninfer-files");
        program(&temp, "build/bin/ninfer-serve");
        temp.write(
            "CMakeLists.txt",
            "project(ninfer VERSION 0.4.0 LANGUAGES CXX)\n",
        );
        let host = Host::printing("ninfer-serve 9.9.9\n");

        let located = locate_runtime_with(&host, BackendKind::NInfer, temp.path());

        assert_eq!(located.candidates[0].version.as_deref(), Some("0.4.0"));
        assert!(host.ran().is_empty(), "the files came first");
    }

    #[test]
    fn a_folder_with_no_version_anywhere_still_offers_the_program() {
        let temp = TempDir::new("locate-ninfer-none");
        program(&temp, "bin/ninfer-serve");
        let host = Host::printing("usage: ninfer-serve [options]\n");

        let located = locate_runtime_with(&host, BackendKind::NInfer, temp.path());

        assert_eq!(located.candidates.len(), 1);
        assert_eq!(located.candidates[0].version, None);
        assert!(located.version_held.is_none(), "nothing held it back");
    }

    fn locate_runtime_with(host: &Host, kind: BackendKind, path: &Path) -> LocatedRuntime {
        locate_with(host, adapter(kind).program(), path).expect("the path is there")
    }

    #[test]
    fn the_interpreter_of_a_python_environment_is_found_through_its_link_and_its_name_kept() {
        let system = TempDir::new("locate-system");
        let interpreter = program(&system, "python3");
        let temp = TempDir::new("locate-checkout");
        temp.write(".venv/pyvenv.cfg", "home = /usr/bin\n");
        std::fs::create_dir_all(temp.join(".venv/bin")).expect("create bin");
        symlink(&interpreter, temp.join(".venv/bin/python")).expect("link the interpreter");
        // A `python` that no environment holds is not the engine's.
        program(&temp, "tools/bin/python");
        let host = Host::printing(LLAMA_LINE);

        let located = locate_runtime_with(&host, BackendKind::Strata, temp.path());

        let root = root_of(&temp);
        assert_eq!(located.candidates.len(), 1, "{located:?}");
        assert_eq!(
            located.candidates[0].program,
            root.join(".venv/bin/python"),
            "the environment's own name, not the system interpreter it links to"
        );
        assert_eq!(
            located.candidates[0].runtime_dir, root,
            "the checkout is the runtime directory"
        );
        assert_eq!(
            located.candidates[0].version, None,
            "a checkout with no build record states no version"
        );
        assert!(
            host.ran().is_empty(),
            "Strata is used from its checkout: its version is a file's, no interpreter is run"
        );
    }

    #[test]
    fn a_picked_file_of_the_programs_name_is_offered_and_read_and_nothing_beside_it_is_looked_at() {
        let temp = TempDir::new("locate-file");
        let chosen = program(&temp, "custom/llama-server");
        program(&temp, "custom/bin/llama-server");
        let host = Host::printing(LLAMA_LINE);

        let located = locate_with(&host, llama(), &chosen).expect("the file is there");

        assert_eq!(located.picked, Picked::File);
        assert_eq!(located.path, chosen);
        assert_eq!(located.candidates.len(), 1);
        assert_eq!(located.candidates[0].program, chosen);
        assert_eq!(located.candidates[0].runtime_dir, temp.join("custom"));
        assert_eq!(located.candidates[0].version.as_deref(), Some("b6871"));
        assert_eq!(host.ran(), [chosen], "only the picked file was run");
    }

    #[test]
    fn a_picked_file_of_another_name_is_offered_without_a_version_and_never_run() {
        let temp = TempDir::new("locate-other-name");
        let chosen = program(&temp, "custom/my-server");
        let host = Host::printing(LLAMA_LINE);

        let located = locate_with(&host, llama(), &chosen).expect("the file is there");

        assert_eq!(located.candidates.len(), 1);
        assert_eq!(located.candidates[0].program, chosen);
        assert_eq!(located.candidates[0].version, None);
        assert!(
            located.version_held.is_none(),
            "nothing held it back: it is not asked"
        );
        assert!(host.ran().is_empty(), "a file of another name is not run");
    }

    #[test]
    fn a_picked_script_is_not_started_by_the_look() {
        let temp = TempDir::new("locate-uninstall");
        let marker = temp.join("it-ran");
        let script = temp.join("tools/uninstall.sh");
        write_fake_server(
            &script,
            &format!(
                "#!/bin/sh\ntouch '{}'\necho 'version: 6871 (abc)'\n",
                marker.display()
            ),
        );

        let located = locate_with(&SystemProbeHost, llama(), &script).expect("the file is there");

        assert!(!marker.exists(), "the script was started");
        assert_eq!(
            located.candidates.len(),
            1,
            "it is still offered, as the person chose it"
        );
        assert_eq!(located.candidates[0].version, None);
    }

    #[test]
    fn a_picked_file_that_cannot_be_run_is_left_out_and_said() {
        let temp = TempDir::new("locate-not-runnable");
        let plain = temp.write("custom/llama-server", "plain data");
        let host = Host::printing(LLAMA_LINE);

        let located = locate_with(&host, llama(), &plain).expect("the file is there");

        assert!(located.candidates.is_empty(), "{located:?}");
        assert!(located.blocked);
        assert_eq!(located.picked, Picked::File);
        assert!(host.ran().is_empty());
    }

    #[test]
    fn nothing_is_run_while_a_model_serves_and_the_answer_says_why_the_version_is_empty() {
        let temp = TempDir::new("locate-serving");
        program(&temp, "bin/llama-server");
        let host = Host::printing(LLAMA_LINE);

        let held = locate_while(&host, true, llama(), temp.path()).expect("the folder is there");

        assert_eq!(held.candidates.len(), 1, "the program is still found");
        assert_eq!(held.candidates[0].version, None);
        assert!(held.version_held.is_some());
        assert!(host.ran().is_empty(), "no process starts next to a model");

        let free = locate_while(&host, false, llama(), temp.path()).expect("the folder is there");
        assert!(free.version_held.is_none());
        assert_eq!(free.candidates[0].version.as_deref(), Some("b6871"));
    }

    #[test]
    fn a_search_that_ran_out_of_listings_says_so_instead_of_reading_as_none() {
        let temp = TempDir::new("locate-cut");
        for index in 0..=MAX_LISTINGS {
            std::fs::create_dir_all(temp.join(format!("d{index:04}"))).expect("create a folder");
        }
        // Sorted after every other folder, so the walk is out of listings before it gets here.
        program(&temp, "zz/bin/llama-server");
        let host = Host::printing(LLAMA_LINE);

        let located = locate_with(&host, llama(), temp.path()).expect("the folder is there");

        assert!(located.candidates.is_empty(), "{located:?}");
        assert!(located.cut, "the answer says the end was not reached");
        assert!(!located.blocked);
    }

    #[test]
    fn a_search_that_reached_the_end_is_not_cut_and_skips_the_folders_that_hold_no_engine() {
        let temp = TempDir::new("locate-skipped");
        program(&temp, ".git/hooks/llama-server");
        program(&temp, "node_modules/pkg/llama-server");
        program(&temp, "real/llama-server");
        let host = Host::printing(LLAMA_LINE);

        let located = locate_with(&host, llama(), temp.path()).expect("the folder is there");

        let root = root_of(&temp);
        let found = located
            .candidates
            .iter()
            .map(|candidate| candidate.program.clone())
            .collect::<Vec<_>>();
        assert_eq!(found, [root.join("real/llama-server")]);
        assert!(!located.cut);
    }

    #[test]
    fn a_picked_folder_that_is_a_link_is_answered_by_the_folder_the_programs_are_below() {
        let temp = TempDir::new("locate-linked-root");
        program(&temp, "real/bin/llama-server");
        symlink(temp.join("real"), temp.join("alias")).expect("link the folder");
        let host = Host::printing(LLAMA_LINE);

        let located =
            locate_with(&host, llama(), &temp.join("alias")).expect("the folder is there");

        let real = root_of(&temp).join("real");
        assert_eq!(
            located.path, real,
            "the window shows the programs relative to this"
        );
        assert!(located.candidates[0].program.starts_with(&located.path));
    }

    #[test]
    fn a_pick_above_two_checkouts_registers_each_checkout_not_the_folder_above() {
        let system = TempDir::new("locate-two-system");
        let interpreter = program(&system, "python3");
        let temp = TempDir::new("locate-two-checkouts");
        for checkout in ["alpha", "beta"] {
            temp.write(format!("{checkout}/.venv/pyvenv.cfg"), "home = /usr/bin\n");
            std::fs::create_dir_all(temp.join(format!("{checkout}/.venv/bin")))
                .expect("create bin");
            symlink(
                &interpreter,
                temp.join(format!("{checkout}/.venv/bin/python")),
            )
            .expect("link the interpreter");
        }
        let host = Host::printing(LLAMA_LINE);

        let located = locate_runtime_with(&host, BackendKind::Strata, temp.path());

        let root = root_of(&temp);
        let pairs = located
            .candidates
            .iter()
            .map(|candidate| (candidate.program.clone(), candidate.runtime_dir.clone()))
            .collect::<Vec<_>>();
        assert_eq!(
            pairs,
            [
                (root.join("alpha/.venv/bin/python"), root.join("alpha")),
                (root.join("beta/.venv/bin/python"), root.join("beta")),
            ]
        );
        assert_eq!(located.expects, Expects::Environment);
    }

    #[test]
    fn a_picked_interpreter_keeps_the_folder_that_holds_its_environment() {
        let system = TempDir::new("locate-holder-system");
        let interpreter = program(&system, "python3");
        let temp = TempDir::new("locate-holder");
        temp.write("strata/.venv/pyvenv.cfg", "home = /usr/bin\n");
        std::fs::create_dir_all(temp.join("strata/.venv/bin")).expect("create bin");
        let python = temp.join("strata/.venv/bin/python");
        symlink(&interpreter, &python).expect("link the interpreter");
        let host = Host::printing(LLAMA_LINE);

        let picked = locate_runtime_with(&host, BackendKind::Strata, &python);

        assert_eq!(picked.picked, Picked::File);
        assert_eq!(
            picked.candidates[0].runtime_dir,
            temp.join("strata"),
            "the checkout, not the environment, is registered"
        );
    }

    #[test]
    fn a_venv_checkout_with_no_build_record_is_offered_picked_and_searched_for_both_engines() {
        // A checkout of Strata or PolyStrata that was not built here has an environment and no
        // `engine/BUILD.json`: every release accepted it, as a picked file and in a folder search.
        for kind in [BackendKind::Strata, BackendKind::PolyStrata] {
            let system = TempDir::new("locate-no-record-system");
            let interpreter = program(&system, "python3");
            let temp = TempDir::new("locate-no-record");
            temp.write("checkout/.venv/pyvenv.cfg", "home = /usr/bin\n");
            std::fs::create_dir_all(temp.join("checkout/.venv/bin")).expect("create bin");
            let python = temp.join("checkout/.venv/bin/python");
            symlink(&interpreter, &python).expect("link the interpreter");
            let host = Host::printing(LLAMA_LINE);

            let picked = locate_runtime_with(&host, kind, &python);
            let searched = locate_runtime_with(&host, kind, temp.path());

            let name = kind.as_str();
            for (located, checkout) in [
                (&picked, temp.join("checkout")),
                (&searched, root_of(&temp).join("checkout")),
            ] {
                assert!(
                    !located.blocked && !located.outside_environment,
                    "{name}: {located:?}"
                );
                assert_eq!(located.candidates.len(), 1, "{name}: {located:?}");
                assert_eq!(located.candidates[0].runtime_dir, checkout, "{name}");
                assert_eq!(located.candidates[0].version, None, "{name}: no record");
            }
            assert!(host.ran().is_empty(), "{name}: nothing is run");
        }
    }

    #[test]
    fn a_picked_console_script_keeps_the_environment_that_holds_its_program() {
        let temp = TempDir::new("locate-console-env");
        temp.write("vllm-env/.venv/pyvenv.cfg", "home = /usr/bin\n");
        let vllm = program(&temp, "vllm-env/.venv/bin/vllm");
        let host = Host::printing(LLAMA_LINE);

        let script = locate_runtime_with(&host, BackendKind::Vllm, &vllm);

        assert_eq!(
            script.candidates[0].runtime_dir,
            temp.join("vllm-env/.venv"),
            "the environment is this engine's installation folder"
        );
        assert_eq!(
            adapter(BackendKind::Vllm).program().runtime_dir,
            RuntimeDir::Environment
        );
    }

    #[test]
    fn the_product_host_runs_a_real_program_and_reads_its_build_number() {
        let temp = TempDir::new("locate-real");
        write_fake_server(
            &temp.join("bin/llama-server"),
            "#!/bin/sh\necho 'version: 6871 (abc1234)' >&2\necho 'built with a fake compiler'\n",
        );

        let located = locate_with(&SystemProbeHost, llama(), temp.path()).expect("the folder");

        assert_eq!(located.candidates.len(), 1, "{located:?}");
        assert_eq!(located.candidates[0].version.as_deref(), Some("b6871"));
    }

    #[test]
    fn the_answer_is_what_the_window_reads() {
        let temp = TempDir::new("locate-wire");
        program(&temp, "bin/llama-server");
        let host = Host::printing(LLAMA_LINE);

        let located = locate_with(&host, llama(), temp.path()).expect("the folder is there");
        let wire = serde_json::to_value(&located).expect("the answer is JSON");

        assert_eq!(wire["picked"], "folder");
        assert_eq!(wire["expects"], "program");
        assert_eq!(wire["expected"], serde_json::json!(["llama-server"]));
        for flag in ["more", "cut", "blocked", "outside_environment"] {
            assert_eq!(wire[flag], false, "{flag}");
        }
        assert_eq!(
            wire["version_held"],
            serde_json::Value::Null,
            "nothing held the probe, so it says why not"
        );
        assert_eq!(wire["candidates"][0]["version"], "b6871");
        assert!(wire["candidates"][0]["program"].is_string());
        assert!(wire["candidates"][0]["runtime_dir"].is_string());
    }

    #[test]
    fn a_picked_system_interpreter_is_left_out_and_named() {
        let temp = TempDir::new("locate-system-python");
        let python = program(&temp, "usr/bin/python");

        let located = locate_runtime("strata", &python, || ProbeHold::Run)
            .expect("a file no environment holds is left out, not registered above it");

        assert_eq!(located.picked, Picked::File);
        assert!(located.candidates.is_empty(), "nothing is offered");
        assert!(located.blocked, "the answer says the file was left out");
        assert!(
            located.outside_environment,
            "the reason is that the file is not in an environment of its own"
        );
        assert!(
            located.version_held.is_none(),
            "nothing was run, so nothing was held"
        );
    }

    #[test]
    fn a_pick_of_a_venv_folder_registers_the_venv_itself() {
        let temp = TempDir::new("locate-venv-folder");
        temp.write("pyvenv.cfg", "home = /usr/bin\n");
        program(&temp, "bin/vllm");
        let host = Host::printing("");

        let located = locate_with(&host, adapter(BackendKind::Vllm).program(), temp.path())
            .expect("the folder is there");

        assert_eq!(located.candidates.len(), 1, "{located:?}");
        assert_eq!(
            located.candidates[0].runtime_dir,
            root_of(&temp),
            "the venv is the installation folder, and nothing above it is registered"
        );
    }

    #[test]
    fn a_picked_venv_interpreter_keeps_the_venv_that_holds_it() {
        let temp = TempDir::new("locate-bare-venv");
        temp.write("pyvenv.cfg", "home = /usr/bin\n");
        let python = program(&temp, "bin/python");
        let host = Host::printing("");

        let located = locate_with(&host, adapter(BackendKind::FreeToken).program(), &python)
            .expect("the file is there");

        assert_eq!(located.picked, Picked::File);
        assert_eq!(
            located.candidates[0].runtime_dir,
            root_of(&temp),
            "the venv is the installation folder, and nothing above it is registered"
        );
    }
}
