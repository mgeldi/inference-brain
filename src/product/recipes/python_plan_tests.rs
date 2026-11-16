//! The plans of the Python engines (vLLM, FreeToken): the pin and the hash lock come from
//! `python-locks/spec.toml`, the interpreter is chosen before anything is downloaded, and the
//! sentences the window shows are plain. Nothing here runs an interpreter.
use super::*;
use crate::testkit::TempDir;

/// The plan of a Python engine for a Linux PC, whatever system the test runs on: the recipe is
/// Linux-only, and a test that asked for `ProductPlatform::current()` would get a refusal on Windows.
fn plan(backend: &str, interpreter: &str) -> Result<InstallPlan, RecipeError> {
    find_on(
        ProductPlatform::Linux,
        "x86_64",
        backend,
        Some(interpreter),
        &llama_build::TestPc::default().facts(),
    )
}

#[test]
fn a_plan_carries_the_lock_of_its_pin_and_nothing_else() {
    let tmp = TempDir::new("python-plan-lock");
    let interpreter = tmp.write("python3.12", b"x");
    for backend in ["freetoken", "vllm"] {
        let plan = plan(backend, interpreter.to_str().unwrap()).unwrap();
        let lock = python_lock::for_engine(backend).unwrap();
        let InstallSource::PythonEnvironment {
            packages,
            lock: reference,
            ..
        } = plan.source
        else {
            panic!("{backend}: a Python environment");
        };
        assert_eq!(reference, lock.reference(), "{backend}");
        assert_eq!(packages, [lock.requirement], "{backend}");
        assert_eq!(plan.version, lock.version, "{backend}");
        assert_eq!(
            plan.validation_args[1],
            format!(
                "import {0}; print(getattr({0}, '__version__', '{1}'))",
                lock.distribution, lock.version
            )
        );
    }
}

#[test]
fn a_plan_is_named_by_the_engine_and_its_version_like_every_other_build() {
    // The window shows the label without the engine's name and version as the build's name: a
    // bracketed note ("(isolated Python environment)") used to become that name.
    let tmp = TempDir::new("python-plan-label");
    let interpreter = tmp.write("python3.12", b"x");
    for (backend, label) in [("freetoken", "FreeToken 0.1.3"), ("vllm", "vLLM 0.29.0")] {
        let plan = plan(backend, interpreter.to_str().unwrap()).unwrap();
        assert_eq!(plan.label, label, "{backend}");
        assert!(!plan.label.contains('('), "{backend}: {}", plan.label);
    }
}

#[test]
fn the_pins_are_versions_that_exist_on_the_package_index() {
    // Checked against the index when the lock was written (`scripts/generate-python-locks.py`,
    // which resolves the pin and fails when it does not exist); this pins the values so a change
    // of either needs a deliberate edit of both.
    assert_eq!(python_lock::pinned_version("freetoken"), Some("0.1.3"));
    assert_eq!(python_lock::pinned_version("vllm"), Some("0.29.0"));
}

#[test]
fn an_interpreter_the_engine_has_no_wheels_for_is_refused_with_the_range_in_words() {
    let tmp = TempDir::new("python-plan-range");
    let new = tmp.write("python3.14", b"x");
    let error = plan("freetoken", new.to_str().unwrap()).unwrap_err();
    assert_eq!(
        error.to_string(),
        "Python 3.14 cannot run this engine; it needs Python 3.10 to 3.13"
    );
    assert_eq!(error.fault_code(), Some("python_unsupported"));
    let old = tmp.write("python3.9", b"x");
    assert!(plan("vllm", old.to_str().unwrap()).is_err());
}

#[test]
fn the_plan_says_in_plain_words_where_the_bytes_come_from_and_where_they_go() {
    let tmp = TempDir::new("python-plan-words");
    let interpreter = tmp.write("python3.12", b"x");
    let plan = plan("vllm", interpreter.to_str().unwrap()).unwrap();
    assert_eq!(
        plan.requirements,
        [
            "Python 3.10 to 3.13 must be installed on this PC.",
            "The install downloads the engine and the NVIDIA libraries it needs from the Python package index (PyPI). That is several gigabytes.",
            "The engine gets its own Python environment in Inference Brain’s data folder; your own Python stays as it is.",
        ]
    );
}

#[test]
fn the_notes_are_plain() {
    let matrix = support_matrix_for(&ProductPlatform::Linux);
    let row = |backend: &str| matrix.iter().find(|row| row.backend == backend).unwrap();
    for row in &matrix {
        assert_eq!(
            row.limitations[0], "Not every model has been tried with this engine on every PC.",
            "{}",
            row.backend
        );
    }
    assert_eq!(
        row("strata").limitations[1],
        "Inference Brain installs Strata and its engine, but no model. A model still has to be prepared for Strata before it can run."
    );
    let windows = support_matrix_for(&ProductPlatform::Windows);
    assert_eq!(
        windows
            .iter()
            .find(|row| row.backend == "strata")
            .unwrap()
            .limitations[1],
        notes::STRATA_RUNTIME_ONLY
    );
    for backend in ["vllm", "freetoken"] {
        assert_eq!(
            row(backend).requirements,
            ["Linux on a 64-bit PC and an NVIDIA graphics card with driver 580 or newer."]
        );
    }
    // The three engines built on the PC say what the PC needs and what the build costs; the window
    // words each of these lines by its exact text (`noteWords`).
    let building = "Inference Brain downloads the engine’s source and builds it on this PC. That takes several minutes and keeps every processor core busy. The engine then uses the CUDA libraries of that toolkit, so the toolkit has to stay installed.";
    let tools = "The CUDA Toolkit 13 (nvcc), CMake 3.24 or newer, Ninja and a C++ compiler must be installed on this PC. Inference Brain installs none of them.";
    let rtx = "Linux on a 64-bit PC and an NVIDIA RTX 20, 30, 40 or 50 series card with driver 580.65 or newer.";
    for backend in ["edge0", "polystrata"] {
        assert_eq!(row(backend).requirements, [rtx, tools], "{backend}");
    }
    assert_eq!(
        row("edge0").limitations[1..],
        [
            "Inference Brain builds edge0-infer and its edge0-strata engine, but installs no model. The Edge0 model folder is a separate download of about 98 GB.",
            building
        ]
    );
    assert_eq!(row("polystrata").limitations[1..], [building]);
    assert_eq!(
        row("ninfer").requirements,
        [
            "Linux on a 64-bit PC and an NVIDIA GeForce RTX 5090 with driver 580.65 or newer.",
            "The CUDA Toolkit 13.1 or newer (nvcc), CMake 3.28 or newer, Ninja, a C++20 compiler, pkg-config and the development packages of FFmpeg, hwloc, liburing and libcurl must be installed on this PC. Inference Brain installs none of them.",
        ]
    );
    assert_eq!(
        row("ninfer").limitations[1..],
        [
            "This build requires a version 3 .ninfer model artifact.",
            building
        ]
    );
    // No sentence of the matrix or of a plan is written for a developer.
    let words = [
        "qualif",
        "withheld",
        "upstream",
        "recipe",
        "couples",
        "CUDA dependencies",
    ];
    for row in &matrix {
        for line in row.requirements.iter().chain(&row.limitations) {
            for word in words {
                // Two lines of the matrix are older than this rule and are left as they were.
                let kept = line.starts_with("Official upstream build")
                    || line.starts_with("The adapter targets");
                assert!(kept || !line.contains(word), "{}: {line}", row.backend);
            }
        }
    }
}

#[test]
fn the_plan_installs_the_program_the_engines_adapter_launches() {
    let tmp = TempDir::new("python-plan-program");
    let interpreter = tmp.write("python3.12", b"x");
    // vLLM's adapter runs `vllm serve ...`; FreeToken's starts its server with `python -c ...`.
    for (backend, kind, program) in [
        ("vllm", BackendKind::Vllm, "bin/vllm"),
        ("freetoken", BackendKind::FreeToken, "bin/python"),
    ] {
        let plan = plan(backend, interpreter.to_str().unwrap()).unwrap();
        let InstallSource::PythonEnvironment { executable, .. } = plan.source else {
            panic!("{backend}: a Python environment");
        };
        assert_eq!(executable, std::path::Path::new(program), "{backend}");
        let declared = crate::backends::adapter::adapter(kind).program().names[0];
        assert_eq!(executable.file_name().unwrap(), declared, "{backend}");
    }
}
