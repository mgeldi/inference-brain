//! `InstallSource::SourceBuild`: the plan on the wire and on paper, and the install against a
//! source archive served over loopback and a fake `cmake` that records its arguments and makes the
//! files a build would. No network beyond loopback, no real CMake or CUDA, every directory a
//! `TempDir`.
//!
//! The judging of a plan and its wire shape are portable; the run is Unix only, because the tools
//! are shell scripts.

use super::{ArchiveError, install, validate_plan};
use crate::product::jobs::JobStore;
use crate::product::types::{
    ArchiveFormat, ArchivePart, BuildLibrary, BuildNeeds, BuildOutput, BuildStep, CudaSpan,
    InstallPlan, InstallSource, JobStage, ProductPlatform, ValidationCheck,
};
use crate::testkit::TempDir;
use std::path::PathBuf;

const NO_SUCH_HOST: &str = "https://downloads.example.invalid/engine-1.0.tar.gz";

/// A source build of one archive, never fetched: it is judged, not run.
fn on_paper() -> InstallPlan {
    plan(NO_SUCH_HOST.to_owned(), "ab".repeat(32))
}

/// The plan every test starts from: the sources of an engine at `url` (one top folder, stripped),
/// two steps of `cmake`, three outputs, and one check of the program.
fn plan(url: String, sha256: String) -> InstallPlan {
    let step = |label: &str, args: &[&str]| BuildStep {
        label: label.into(),
        args: args.iter().map(|arg| (*arg).to_owned()).collect(),
        seconds: 60,
    };
    let output = |from: &str, to: &str| BuildOutput {
        from: PathBuf::from(from),
        to: PathBuf::from(to),
    };
    InstallPlan {
        id: "engine".into(),
        backend: "edge0".into(),
        label: "Engine".into(),
        version: "1.0".into(),
        platform: ProductPlatform::current(),
        architecture: std::env::consts::ARCH.into(),
        source: InstallSource::SourceBuild {
            parts: vec![ArchivePart {
                url,
                sha256,
                bytes: None,
                format: ArchiveFormat::TarGz,
                dest: PathBuf::new(),
                strip_components: 1,
                include: Vec::new(),
                exclude: Vec::new(),
            }],
            needs: Box::new(BuildNeeds {
                cmake: "3.24".into(),
                cuda: "13.0".into(),
                cuda_refused: None,
                libraries: Vec::new(),
            }),
            steps: vec![
                step(
                    "Configuring",
                    &[
                        "-S",
                        "{work}",
                        "-B",
                        "{work}/build",
                        "-DCMAKE_CUDA_COMPILER={nvcc}",
                    ],
                ),
                step(
                    "Compiling the engine",
                    &["--build", "{work}/build", "--target", "engine"],
                ),
            ],
            outputs: vec![
                output("build/engine", "bin/engine"),
                output("build/libkq.so", "lib/libkq.so"),
                output("LICENSE", "LICENSE"),
            ],
            executable: PathBuf::from("bin/engine"),
            required_files: vec![PathBuf::from("lib/libkq.so")],
            checks: vec![ValidationCheck {
                label: "the engine".into(),
                program: PathBuf::from("bin/engine"),
                args: vec!["--version".into()],
            }],
        },
        validation_args: Vec::new(),
        known_download_bytes: None,
        requirements: Vec::new(),
        build: None,
        variant: None,
    }
}

fn parts_of(plan: &mut InstallPlan) -> &mut Vec<ArchivePart> {
    let InstallSource::SourceBuild { parts, .. } = &mut plan.source else {
        panic!("not a SourceBuild plan");
    };
    parts
}

fn needs_of(plan: &mut InstallPlan) -> &mut BuildNeeds {
    let InstallSource::SourceBuild { needs, .. } = &mut plan.source else {
        panic!("not a SourceBuild plan");
    };
    needs
}

fn steps_of(plan: &mut InstallPlan) -> &mut Vec<BuildStep> {
    let InstallSource::SourceBuild { steps, .. } = &mut plan.source else {
        panic!("not a SourceBuild plan");
    };
    steps
}

fn outputs_of(plan: &mut InstallPlan) -> &mut Vec<BuildOutput> {
    let InstallSource::SourceBuild { outputs, .. } = &mut plan.source else {
        panic!("not a SourceBuild plan");
    };
    outputs
}

fn checks_of(plan: &mut InstallPlan) -> &mut Vec<ValidationCheck> {
    let InstallSource::SourceBuild { checks, .. } = &mut plan.source else {
        panic!("not a SourceBuild plan");
    };
    checks
}

// ---- the plan on the wire ------------------------------------------------------------------

#[test]
fn a_source_build_plan_and_the_building_stage_round_trip() {
    let plan = on_paper();
    let text = serde_json::to_string(&plan).unwrap();

    let back: InstallPlan = serde_json::from_str(&text).unwrap();

    assert!(text.contains(r#""kind":"source_build""#), "{text}");
    assert_eq!(
        serde_json::to_value(&back).unwrap(),
        serde_json::to_value(&plan).unwrap()
    );
    let stage = serde_json::to_string(&JobStage::Building).unwrap();
    assert_eq!(stage, r#""building""#);
    assert_eq!(
        serde_json::from_str::<JobStage>(&stage).unwrap(),
        JobStage::Building
    );
}

#[test]
fn what_a_source_build_plan_leaves_out_is_the_default() {
    let minimal = r#"{"kind": "source_build",
        "parts": [{"url": "https://x.invalid/a.tar.gz", "sha256": "ab", "format": "tar_gz"}],
        "needs": {"cmake": "3.24", "cuda": "13.0"},
        "steps": [{"label": "Configuring", "args": ["-S", "{work}"], "seconds": 30}],
        "outputs": [{"from": "build/engine", "to": "engine"}],
        "executable": "engine",
        "checks": [{"label": "engine", "program": "engine", "args": ["--version"]}]}"#;

    let source: InstallSource = serde_json::from_str(minimal).unwrap();

    let InstallSource::SourceBuild {
        needs,
        required_files,
        steps,
        ..
    } = source
    else {
        panic!("not a SourceBuild plan");
    };
    assert_eq!(needs.cuda_refused, None);
    assert!(needs.libraries.is_empty() && required_files.is_empty());
    assert_eq!(steps[0].seconds, 30);
}

#[test]
fn the_needs_of_a_plan_keep_their_span_and_their_libraries() {
    let mut plan = on_paper();
    *needs_of(&mut plan) = BuildNeeds {
        cmake: "3.28".into(),
        cuda: "13.1".into(),
        cuda_refused: Some(CudaSpan {
            from: "13.2.0".into(),
            below: "13.2.86".into(),
        }),
        libraries: vec![BuildLibrary {
            module: "hwloc".into(),
            minimum: Some("2.5".into()),
        }],
    };

    let back: InstallPlan = serde_json::from_str(&serde_json::to_string(&plan).unwrap()).unwrap();

    let InstallSource::SourceBuild { needs, .. } = back.source else {
        panic!("not a SourceBuild plan");
    };
    assert_eq!(needs.cuda_refused.unwrap().below, "13.2.86");
    assert_eq!(needs.libraries[0].minimum.as_deref(), Some("2.5"));
}

// ---- the plan is judged before anything is fetched -------------------------------------------

/// `install` must refuse `plan` with `expected` in the message before it creates the stage.
fn assert_refused(plan: &InstallPlan, expected: &str, what: &str) {
    let tmp = TempDir::new("source-build-plan");
    let stage = tmp.join("stage");
    let job = JobStore::default().create("plan", tmp.join("job.log"));

    let error = install(plan, &stage, &job).unwrap_err().to_string();

    assert!(error.contains(expected), "{what}: {error}");
    assert!(!stage.exists(), "{what}: the stage was created");
}

#[test]
fn a_plan_on_paper_is_accepted_and_needs_no_validation_args() {
    validate_plan(&on_paper()).unwrap();
}

#[test]
fn a_plan_that_is_incomplete_or_unsafe_is_refused_before_the_stage_exists() {
    type Edit = fn(&mut InstallPlan);
    const SAFE_ID: &str = "missing a safe ID";
    const RELATIVE: &str = "relative and contain no traversal";
    let cases: [(&str, &str, Edit); 18] = [
        ("an empty id", SAFE_ID, |plan| plan.id.clear()),
        ("no archive", SAFE_ID, |plan| parts_of(plan).clear()),
        ("no step", SAFE_ID, |plan| steps_of(plan).clear()),
        ("no output", SAFE_ID, |plan| outputs_of(plan).clear()),
        ("no check", SAFE_ID, |plan| checks_of(plan).clear()),
        ("plain http", "must use HTTPS", |plan| {
            parts_of(plan)[0].url = "http://downloads.example.invalid/e.tar.gz".into();
        }),
        ("a short digest", "64-digit SHA-256", |plan| {
            parts_of(plan)[0].sha256 = "ab".into();
        }),
        ("an absolute output", RELATIVE, |plan| {
            outputs_of(plan)[0].to = PathBuf::from("/usr/bin/engine");
        }),
        ("an output that climbs", RELATIVE, |plan| {
            outputs_of(plan)[1].from = PathBuf::from("../../etc/passwd");
        }),
        ("a step without a label", SAFE_ID, |plan| {
            steps_of(plan)[0].label = " ".into();
        }),
        ("a NUL in an argument", SAFE_ID, |plan| {
            steps_of(plan)[1].args.push("a\0b".into());
        }),
        ("a step with no time", SAFE_ID, |plan| {
            steps_of(plan)[0].seconds = 0;
        }),
        ("a step of a week", SAFE_ID, |plan| {
            steps_of(plan)[0].seconds = 7 * 24 * 60 * 60;
        }),
        ("a CMake that is no version", "is not a version", |plan| {
            needs_of(plan).cmake = "latest".into();
        }),
        ("a refused span backwards", SAFE_ID, |plan| {
            needs_of(plan).cuda_refused = Some(CudaSpan {
                from: "13.2.86".into(),
                below: "13.2.0".into(),
            });
        }),
        ("a library that is an option", SAFE_ID, |plan| {
            needs_of(plan).libraries = vec![BuildLibrary {
                module: "--version".into(),
                minimum: None,
            }];
        }),
        ("a check program that climbs", RELATIVE, |plan| {
            checks_of(plan)[0].program = PathBuf::from("/bin/true");
        }),
        ("a program that climbs", RELATIVE, |plan| {
            let InstallSource::SourceBuild { executable, .. } = &mut plan.source else {
                return;
            };
            *executable = PathBuf::from("../engine");
        }),
    ];
    for (what, expected, edit) in cases {
        let mut plan = on_paper();
        edit(&mut plan);
        assert_refused(&plan, expected, what);
    }
}

#[test]
fn more_archives_than_an_install_takes_are_refused() {
    let mut plan = on_paper();
    let first = parts_of(&mut plan)[0].clone();
    parts_of(&mut plan).extend(std::iter::repeat_n(first, 8));

    assert_refused(
        &plan,
        "more archives than an install takes",
        "nine archives",
    );
}

// ---- the words ---------------------------------------------------------------------------------

#[test]
fn the_text_and_the_code_of_every_build_error_are_pinned() {
    use super::BuildError;
    let exited = ArchiveError::Io(std::io::Error::other("stopped"));
    let cases: Vec<(BuildError, &str, Option<&str>)> = vec![
        (
            BuildError::ToolsMissing {
                missing: vec!["nvcc".into(), "ninja".into()],
            },
            "building this engine needs tools that are missing on this PC: nvcc, ninja",
            Some("build_tools_missing"),
        ),
        (
            BuildError::ToolTooOld {
                found: "CMake 3.22.1".into(),
                wanted: "3.28".into(),
            },
            "CMake 3.22.1 is too old to build this engine; version 3.28 or newer is needed",
            Some("build_tool_old"),
        ),
        (
            BuildError::CompilerRefused {
                found: "13.2.51".into(),
                wanted: "13.2.86".into(),
            },
            "the CUDA compiler nvcc 13.2.51 makes faulty code for this PC's card; a toolkit whose nvcc is 13.2.86 or newer is needed",
            Some("build_compiler_refused"),
        ),
        (
            BuildError::LibrariesMissing {
                missing: vec!["hwloc >= 2.5".into()],
            },
            "building this engine needs development libraries that are missing on this PC: hwloc >= 2.5",
            Some("build_libraries_missing"),
        ),
        (
            BuildError::VersionUnreadable { tool: "nvcc" },
            "nvcc did not say which version it is",
            None,
        ),
        (
            BuildError::Probe {
                tool: "cmake",
                source: std::io::Error::other("denied"),
            },
            "run cmake: denied",
            None,
        ),
        (
            BuildError::StepFailed {
                label: "Compiling the engine".into(),
                source: Box::new(exited),
            },
            "build step \"Compiling the engine\" failed: stopped",
            Some("build_failed"),
        ),
        (
            BuildError::StepTimedOut {
                label: "Compiling the engine".into(),
                seconds: 600,
            },
            "build step \"Compiling the engine\" did not finish within 600 seconds",
            Some("install_timeout"),
        ),
        (
            BuildError::OutputMissing {
                path: PathBuf::from("build/engine"),
            },
            "the build did not make build/engine",
            None,
        ),
    ];
    for (error, text, code) in cases {
        assert_eq!(error.to_string(), text);
        assert_eq!(error.fault_code(), code, "{text}");
        let archive = ArchiveError::from(error);
        assert_eq!(archive.to_string(), text);
        assert_eq!(archive.fault_code(), code, "{text}");
    }
}

#[test]
fn the_window_is_told_what_is_missing_and_which_tool_is_too_old() {
    use super::BuildError;
    use crate::product::ProductError;
    let job = |error: BuildError| ProductError::from(ArchiveError::from(error)).job_result();

    let missing = job(BuildError::ToolsMissing {
        missing: vec!["nvcc".into(), "ninja".into()],
    });
    let libraries = job(BuildError::LibrariesMissing {
        missing: vec!["hwloc >= 2.5".into(), "libcurl".into()],
    });
    let old = job(BuildError::ToolTooOld {
        found: "CMake 3.22.1".into(),
        wanted: "3.28".into(),
    });
    let refused = job(BuildError::CompilerRefused {
        found: "13.2.51".into(),
        wanted: "13.2.86".into(),
    });
    let failed = job(BuildError::StepTimedOut {
        label: "Compiling".into(),
        seconds: 5,
    });

    assert_eq!(
        missing,
        Some(serde_json::json!({"error_code": "build_tools_missing", "wanted": "nvcc, ninja"}))
    );
    assert_eq!(
        libraries,
        Some(serde_json::json!({
            "error_code": "build_libraries_missing",
            "wanted": "hwloc >= 2.5, libcurl",
        }))
    );
    assert_eq!(
        old,
        Some(serde_json::json!({
            "error_code": "build_tool_old",
            "found": "CMake 3.22.1",
            "wanted": "3.28",
        }))
    );
    assert_eq!(
        refused,
        Some(serde_json::json!({
            "error_code": "build_compiler_refused",
            "found": "13.2.51",
            "wanted": "13.2.86",
        }))
    );
    assert_eq!(
        failed,
        Some(serde_json::json!({"error_code": "install_timeout"}))
    );
}

// ---- the install, against a server and a fake cmake -----------------------------------------

#[cfg(unix)]
mod served {
    use super::super::toolchain_tests::Machine;
    use super::super::{Cache, LoopbackHttp, Site, source_build};
    use super::*;
    use crate::platform::process::{Scope, Signal, signal_pid};
    use crate::product::Cancelled;
    use crate::product::archive::archive_tests::{file, gzip, tar_of};
    use crate::product::archive::strata_layout_tests::digest;
    use crate::product::fetch::range_server_tests::{Behavior, RangeServer};
    use crate::product::jobs::JobHandle;
    use crate::testkit::{PATIENCE, is_running, wait_until};
    use crate::units::Pid;
    use std::path::Path;

    /// What the fake `cmake` does for `--build`: make the files a compiler and a linker would.
    const MAKES_THE_ENGINE: &str = r#"
mkdir -p "$2/obj"
echo object > "$2/obj/a.o"
printf '#!/bin/sh\necho "engine 1.0"\n' > "$2/engine"
chmod 755 "$2/engine"
echo library > "$2/libkq.so"
"#;

    /// What the fake `cmake` does for `--build` when the engine it makes cannot start.
    const MAKES_A_BROKEN_ENGINE: &str = r#"
mkdir -p "$2"
printf '#!/bin/sh\necho "engine cannot start" >&2\nexit 1\n' > "$2/engine"
chmod 755 "$2/engine"
echo library > "$2/libkq.so"
"#;

    /// A `cmake` that answers `--version` as the real one does and otherwise records what it was
    /// asked, says something a compiler would, and runs `on_build` when it is asked to build.
    fn cmake(record: &Path, on_build: &str) -> String {
        format!(
            r#"#!/bin/sh
if [ "$1" = "--version" ]; then echo "cmake version 3.28.3"; exit 0; fi
echo "$*" >> '{record}'
echo "compiler says: $*"
if [ "$1" = "--build" ]; then
{on_build}
fi
exit 0
"#,
            record = record.display()
        )
    }

    /// The sources of the engine as the release ships them: one top folder.
    fn sources() -> Vec<u8> {
        gzip(&tar_of(vec![
            file("engine-1.0/CMakeLists.txt", 0o644, b"project(engine)\n"),
            file("engine-1.0/src/main.cpp", 0o644, b"int main() {}\n"),
            file("engine-1.0/LICENSE", 0o644, b"licence\n"),
        ]))
    }

    /// The PC, the server, the job and the stage of one install.
    struct Bench {
        tmp: TempDir,
        machine: Machine,
        store: JobStore,
        job: JobHandle,
        server: RangeServer,
        digest: String,
        _loopback: LoopbackHttp,
    }

    impl Bench {
        /// A PC whose `cmake` makes the engine when asked to build.
        fn new() -> Self {
            Self::with_build(MAKES_THE_ENGINE)
        }

        fn with_build(on_build: &str) -> Self {
            let tmp = TempDir::new("source-build");
            let machine = Machine::complete();
            machine.install("bin", "cmake", &cmake(&tmp.join("record"), on_build));
            let body = sources();
            let store = JobStore::default();
            let job = store.create("build", tmp.join("job.log"));
            Self {
                machine,
                digest: digest(&body),
                server: RangeServer::start(&body, vec![Behavior::Serve { cut: None }]),
                store,
                job,
                tmp,
                _loopback: LoopbackHttp::allow(),
            }
        }

        fn plan(&self) -> InstallPlan {
            plan(self.server.url(), self.digest.clone())
        }

        fn stage(&self) -> PathBuf {
            self.tmp.join("stage")
        }

        fn payload(&self) -> PathBuf {
            self.stage().join("payload")
        }

        /// What the fake `cmake` was asked, one run to a line.
        fn asked(&self) -> Vec<String> {
            std::fs::read_to_string(self.tmp.join("record"))
                .unwrap_or_default()
                .lines()
                .map(str::to_owned)
                .collect()
        }

        fn log(&self) -> String {
            std::fs::read_to_string(self.tmp.join("job.log")).unwrap_or_default()
        }

        fn install(&self, plan: &InstallPlan) -> Result<PathBuf, ArchiveError> {
            std::fs::create_dir_all(self.stage()).unwrap();
            let cache = Cache::new(self.tmp.join("downloads"));
            validate_plan(plan)?;
            source_build::install(
                plan,
                &Site::new(&self.stage(), &cache),
                &self.job,
                &self.machine.places(),
            )
        }
    }

    /// The files below `root`, as paths below it, sorted.
    fn files_below(root: &Path) -> Vec<String> {
        let mut found = Vec::new();
        add_files(root, root, &mut found);
        found.sort();
        found
    }

    fn add_files(root: &Path, folder: &Path, found: &mut Vec<String>) {
        for entry in std::fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                add_files(root, &path, found);
            } else {
                found.push(path.strip_prefix(root).unwrap().display().to_string());
            }
        }
    }

    #[test]
    fn the_placeholders_are_expanded_and_the_outputs_land_at_their_places() {
        let bench = Bench::new();

        let payload = bench.install(&bench.plan()).unwrap();

        let work = bench.stage().join("build/payload");
        let nvcc = bench.machine.found("nvcc").canonicalize().unwrap();
        assert_eq!(
            bench.asked(),
            [
                format!(
                    "-S {work} -B {work}/build -DCMAKE_CUDA_COMPILER={nvcc}",
                    work = work.display(),
                    nvcc = nvcc.display()
                ),
                format!("--build {}/build --target engine", work.display()),
            ]
        );
        assert_eq!(payload, bench.payload());
        assert_eq!(
            files_below(&payload),
            ["LICENSE", "bin/engine", "lib/libkq.so"],
            "only the outputs are in the runtime"
        );
        assert!(
            work.join("build/obj/a.o").is_file(),
            "the object files stay in the build folder"
        );
        assert!(
            work.join("src/main.cpp").is_file(),
            "the sources were unpacked there"
        );
        assert_eq!(bench.server.requests().len(), 1);
    }

    #[test]
    fn the_job_says_it_is_building_and_has_no_bytes_to_count() {
        let bench = Bench::with_build("echo failing >&2; exit 3");

        bench.install(&bench.plan()).unwrap_err();

        let job = bench.store.snapshots().remove(0);
        assert_eq!(job.stage, JobStage::Building);
        assert_eq!(job.message, "Compiling the engine (2 of 2)");
        assert_eq!(
            (job.downloaded_bytes, job.total_bytes, job.progress),
            (0, None, None)
        );
    }

    #[test]
    fn a_missing_output_is_named() {
        let bench = Bench::with_build("echo compiled nothing");

        let error = bench.install(&bench.plan()).unwrap_err();

        assert!(
            matches!(
                &error,
                ArchiveError::Build(super::super::BuildError::OutputMissing { path })
                    if path == Path::new("build/engine")
            ),
            "{error:?}"
        );
        assert_eq!(error.to_string(), "the build did not make build/engine");
    }

    #[test]
    fn a_failing_step_is_a_failed_build_and_its_output_stays_in_the_log() {
        let bench = Bench::with_build("echo 'error: no such file' >&2; exit 3");

        let error = bench.install(&bench.plan()).unwrap_err();

        assert!(
            matches!(
                &error,
                ArchiveError::Build(super::super::BuildError::StepFailed { label, .. })
                    if label == "Compiling the engine"
            ),
            "{error:?}"
        );
        assert_eq!(error.fault_code(), Some("build_failed"));
        let text = error.to_string();
        assert!(
            text.starts_with("build step \"Compiling the engine\" failed: ")
                && text.contains("exit code 3"),
            "{text}"
        );
        let log = bench.log();
        assert!(log.contains("compiler says: --build"), "{log}");
        assert!(log.contains("error: no such file"), "{log}");
        assert!(log.contains("Step finished after"), "{log}");
        assert!(
            !bench.payload().join("bin").exists(),
            "nothing was collected"
        );
    }

    #[test]
    fn the_compilers_output_is_still_in_the_log_after_the_checks_ran() {
        let bench = Bench::new();

        bench.install(&bench.plan()).unwrap();

        let log = bench.log();
        let compiled = log.find("compiler says: --build").expect(&log);
        let checked = log.find("Check finished").expect(&log);
        assert!(compiled < checked, "{log}");
        assert!(log.contains("engine 1.0"), "the check's own output: {log}");
        assert!(log.contains("Building with cmake"), "{log}");
    }

    #[test]
    fn a_check_that_fails_names_itself_and_keeps_the_compilers_output() {
        let bench = Bench::with_build(MAKES_A_BROKEN_ENGINE);

        let error = bench.install(&bench.plan()).unwrap_err();

        assert!(
            matches!(&error, ArchiveError::CheckFailed { label, .. } if label == "the engine"),
            "{error:?}"
        );
        let log = bench.log();
        assert!(log.contains("compiler says: --build"), "{log}");
        assert!(log.contains("engine cannot start"), "{log}");
    }

    #[test]
    fn a_step_past_its_deadline_is_stopped_and_named() {
        let bench = Bench::with_build("exec sleep 30");
        let mut plan = bench.plan();
        steps_of(&mut plan)[1].seconds = 1;

        let error = bench.install(&plan).unwrap_err();

        assert!(
            matches!(
                &error,
                ArchiveError::Build(super::super::BuildError::StepTimedOut { label, seconds: 1 })
                    if label == "Compiling the engine"
            ),
            "{error:?}"
        );
        assert_eq!(error.fault_code(), Some("install_timeout"));
    }

    #[test]
    fn a_cancel_during_a_step_ends_the_childs_whole_group() {
        let pid_file = TempDir::new("source-build-pid");
        let pid_path = pid_file.join("worker");
        let bench = Bench::with_build(&format!(
            "sleep 60 &\necho $! > '{}'\nwait",
            pid_path.display()
        ));
        let plan = bench.plan();
        let (stage, job, tools) = (bench.stage(), bench.job.clone(), bench.machine.places());
        let downloads = bench.tmp.join("downloads");
        let building = std::thread::spawn(move || {
            let _loopback = LoopbackHttp::allow();
            std::fs::create_dir_all(&stage).unwrap();
            let cache = Cache::new(downloads);
            source_build::install(&plan, &Site::new(&stage, &cache), &job, &tools)
        });
        let pid = wait_pid(&pid_path);

        bench.store.cancel(bench.job.id()).unwrap();
        let error = building.join().unwrap().unwrap_err();

        assert!(
            matches!(error, ArchiveError::Cancelled(Cancelled)),
            "{error:?}"
        );
        wait_until("the compiler's worker to be gone", PATIENCE, || {
            !is_running(pid)
        });
    }

    /// What the fake `cmake` does for `--build` the way `ninja` does: a compile job in a process
    /// group of its own (a shell with a `sleep` of its own), and a worker in a session of its own.
    /// Neither is in the group of `cmake`, so a signal to that group reaches neither. Each writes
    /// its process id into `dir` (`job`, `helper`, `session`).
    fn starts_jobs_of_their_own(dir: &Path) -> String {
        let dir = dir.display();
        format!(
            r#"set -m
sh -c 'echo $$ > "$0/job"; sleep 60 & echo $! > "$0/helper"; wait' '{dir}' &
set +m
setsid sh -c 'echo $$ > "$0/session"; exec sleep 60' '{dir}' &
wait"#
        )
    }

    /// The three process ids of [`starts_jobs_of_their_own`], once they are all written; each is
    /// ended when the guard is dropped, so a test that fails leaves no `sleep` for a minute.
    struct Jobs(Vec<u32>);

    impl Jobs {
        fn wait_for(dir: &Path) -> Self {
            Self(
                ["job", "helper", "session"]
                    .iter()
                    .map(|name| wait_pid(&dir.join(name)))
                    .collect(),
            )
        }

        fn all_gone(&self) -> bool {
            self.0.iter().all(|pid| !is_running(*pid))
        }
    }

    impl Drop for Jobs {
        fn drop(&mut self) {
            for pid in &self.0 {
                // best effort: a job that has ended already cannot be signalled again
                let _ = signal_pid(Pid::from(*pid), Scope::Process, Signal::Kill);
            }
        }
    }

    #[test]
    fn a_cancel_ends_the_jobs_that_left_the_group_of_cmake() {
        let pids = TempDir::new("source-build-jobs");
        let bench = Bench::with_build(&starts_jobs_of_their_own(pids.path()));
        let plan = bench.plan();
        let (stage, job, tools) = (bench.stage(), bench.job.clone(), bench.machine.places());
        let downloads = bench.tmp.join("downloads");
        let building = std::thread::spawn(move || {
            let _loopback = LoopbackHttp::allow();
            std::fs::create_dir_all(&stage).unwrap();
            let cache = Cache::new(downloads);
            source_build::install(&plan, &Site::new(&stage, &cache), &job, &tools)
        });
        let jobs = Jobs::wait_for(pids.path());

        bench.store.cancel(bench.job.id()).unwrap();
        let error = building.join().unwrap().unwrap_err();

        assert!(
            matches!(error, ArchiveError::Cancelled(Cancelled)),
            "{error:?}"
        );
        wait_until("every job of the build to be gone", PATIENCE, || {
            jobs.all_gone()
        });
    }

    #[test]
    fn a_step_past_its_deadline_ends_the_jobs_that_left_the_group_of_cmake() {
        let pids = TempDir::new("source-build-jobs-deadline");
        let bench = Bench::with_build(&starts_jobs_of_their_own(pids.path()));
        let mut plan = bench.plan();
        steps_of(&mut plan)[1].seconds = 2;

        let error = bench.install(&plan).unwrap_err();

        assert!(
            matches!(
                &error,
                ArchiveError::Build(super::super::BuildError::StepTimedOut { .. })
            ),
            "{error:?}"
        );
        let jobs = Jobs::wait_for(pids.path());
        wait_until("every job of the build to be gone", PATIENCE, || {
            jobs.all_gone()
        });
    }

    /// The process id the fake `cmake` wrote once the line is complete.
    fn wait_pid(path: &Path) -> u32 {
        let mut pid = None;
        wait_until("the worker's id", PATIENCE, || {
            pid = std::fs::read_to_string(path)
                .ok()
                .and_then(|text| text.trim().parse::<u32>().ok());
            pid.is_some()
        });
        pid.unwrap()
    }

    #[test]
    fn a_missing_tool_stops_the_install_before_the_first_request() {
        let bench = Bench::new();
        bench.machine.remove("ninja");

        let error = bench.install(&bench.plan()).unwrap_err();

        assert!(
            matches!(
                &error,
                ArchiveError::Build(super::super::BuildError::ToolsMissing { missing })
                    if missing == &["ninja"]
            ),
            "{error:?}"
        );
        assert!(bench.server.requests().is_empty(), "nothing was asked for");
        assert!(!bench.stage().join("build").exists());
        assert!(bench.asked().is_empty(), "no step ran");
    }

    #[test]
    fn a_tool_that_is_too_old_stops_the_install_before_the_first_request() {
        let bench = Bench::new();
        let mut plan = bench.plan();
        needs_of(&mut plan).cmake = "4.0".into();

        let error = bench.install(&plan).unwrap_err();

        assert_eq!(
            error.to_string(),
            "CMake 3.28.3 is too old to build this engine; version 4.0 or newer is needed"
        );
        assert!(bench.server.requests().is_empty());
    }

    #[test]
    fn a_digest_that_does_not_match_stops_before_any_step_runs() {
        let mut bench = Bench::new();
        bench.digest = "0".repeat(64);

        let error = bench.install(&bench.plan()).unwrap_err();

        assert!(
            error
                .to_string()
                .starts_with("archive 1 of 1 (runtime.tar.gz): SHA-256 mismatch"),
            "{error}"
        );
        assert!(bench.asked().is_empty());
    }

    #[test]
    fn an_output_name_that_is_taken_is_refused_and_not_replaced() {
        let bench = Bench::new();
        let mut plan = bench.plan();
        outputs_of(&mut plan).push(BuildOutput {
            from: PathBuf::from("CMakeLists.txt"),
            to: PathBuf::from("lib/libkq.so"),
        });

        let error = bench.install(&plan).unwrap_err();

        assert!(
            matches!(&error, ArchiveError::EntryExists { name } if name == "lib/libkq.so"),
            "{error:?}"
        );
        let kept = std::fs::read_to_string(bench.payload().join("lib/libkq.so")).unwrap();
        assert_eq!(kept, "library\n");
    }

    // ---- the PATH of the steps -------------------------------------------------------------------

    /// A bench whose fake `cmake` writes the `PATH` it was given into `path`.
    fn bench_that_records_the_path(path: &Path) -> Bench {
        Bench::with_build(&format!(
            "echo \"$PATH\" > '{}'\n{MAKES_THE_ENGINE}",
            path.display()
        ))
    }

    #[test]
    fn a_toolkit_found_outside_path_is_put_first_on_the_path_of_the_steps() {
        let seen = TempDir::new("source-build-path");
        let bench = bench_that_records_the_path(&seen.join("path"));
        bench.machine.remove("nvcc");
        bench.machine.install(
            "cuda-13.4/bin",
            "nvcc",
            &super::super::toolchain_tests::nvcc("13.4", "13.4.92"),
        );

        bench.install(&bench.plan()).unwrap();

        let toolkit = bench
            .machine
            .tmp
            .join("cuda-13.4/bin")
            .canonicalize()
            .unwrap();
        let inherited = std::env::var("PATH").unwrap_or_default();
        let given = std::fs::read_to_string(seen.join("path")).unwrap();
        assert_eq!(
            given.trim_end(),
            format!("{}:{inherited}", toolkit.display())
        );
        let log = bench.log();
        assert!(
            log.contains(&format!(
                "nvcc is not on PATH: {} is put first on the PATH of the build steps",
                toolkit.display()
            )),
            "{log}"
        );
    }

    #[test]
    fn a_toolkit_on_path_leaves_the_path_of_the_steps_as_it_is() {
        let seen = TempDir::new("source-build-path-kept");
        let bench = bench_that_records_the_path(&seen.join("path"));

        bench.install(&bench.plan()).unwrap();

        let inherited = std::env::var("PATH").unwrap_or_default();
        let given = std::fs::read_to_string(seen.join("path")).unwrap();
        assert_eq!(given.trim_end(), inherited);
        assert!(!bench.log().contains("is put first on the PATH"));
    }

    // ---- what the build makes is not trusted ------------------------------------------------------

    /// A folder outside the stage with a file in it, and builds that make a link below their build
    /// folder.
    struct Outside {
        folder: TempDir,
    }

    impl Outside {
        fn new() -> Self {
            let folder = TempDir::new("source-build-outside");
            std::fs::write(folder.join("precious"), "the person's own file\n").unwrap();
            Self { folder }
        }

        /// The folder outside, as the absolute target of a link.
        fn target(&self) -> String {
            self.folder.path().display().to_string()
        }

        /// A bench whose fake `cmake` makes the engine and a link `name` to `target`.
        fn bench_with_link(&self, name: &str, target: &str) -> Bench {
            Bench::with_build(&format!(
                "{MAKES_THE_ENGINE}\nln -s '{target}' \"$2/{name}\""
            ))
        }

        fn kept(&self) -> Vec<String> {
            let mut names: Vec<String> = std::fs::read_dir(self.folder.path())
                .unwrap()
                .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
                .collect();
            names.sort();
            names
        }
    }

    fn output(from: &str, to: &str) -> BuildOutput {
        BuildOutput {
            from: PathBuf::from(from),
            to: PathBuf::from(to),
        }
    }

    #[test]
    fn a_link_the_build_made_to_a_place_outside_is_refused_by_the_audit() {
        let outside = Outside::new();
        let bench = outside.bench_with_link("escape", &outside.target());
        let mut plan = bench.plan();
        outputs_of(&mut plan).push(output("build/escape", "lib/escape"));

        let error = bench.install(&plan).unwrap_err();

        assert!(
            matches!(&error, ArchiveError::PathNotRelative { path } if path == outside.folder.path()),
            "{error:?}"
        );
        assert_eq!(outside.kept(), ["precious"]);
    }

    #[test]
    fn a_link_the_build_made_that_climbs_out_of_the_runtime_is_refused_by_the_audit() {
        let outside = Outside::new();
        let bench = outside.bench_with_link("climb", "../../../outside");
        let mut plan = bench.plan();
        outputs_of(&mut plan).push(output("build/climb", "lib/climb"));

        let error = bench.install(&plan).unwrap_err();

        assert!(
            matches!(&error, ArchiveError::SymlinkEscapes { name, target } if name == "lib/climb" && target == "../../../outside"),
            "{error:?}"
        );
        assert_eq!(outside.kept(), ["precious"]);
    }

    #[test]
    fn an_output_below_a_link_the_build_made_is_refused_and_nothing_outside_moves() {
        let outside = Outside::new();
        let bench = outside.bench_with_link("elsewhere", &outside.target());
        let mut plan = bench.plan();
        outputs_of(&mut plan).push(output("build/elsewhere/precious", "lib/precious"));

        let error = bench.install(&plan).unwrap_err();

        assert!(
            matches!(&error, ArchiveError::EntryThroughLink { name } if name == "build/elsewhere/precious"),
            "{error:?}"
        );
        assert_eq!(outside.kept(), ["precious"], "the person's file stayed");
        assert!(!bench.payload().join("lib/precious").exists());
    }

    #[test]
    fn an_output_put_below_a_link_that_an_earlier_output_brought_is_refused() {
        let outside = Outside::new();
        let bench = outside.bench_with_link("outdir", &outside.target());
        let mut plan = bench.plan();
        // The first output brings the link into the runtime as `lib`; the next would be written
        // through it, to `<outside>/libkq.so`.
        outputs_of(&mut plan).insert(0, output("build/outdir", "lib"));

        let error = bench.install(&plan).unwrap_err();

        assert!(
            matches!(&error, ArchiveError::EntryThroughLink { name } if name == "lib/libkq.so"),
            "{error:?}"
        );
        assert_eq!(outside.kept(), ["precious"], "nothing was moved outside");
    }
}
