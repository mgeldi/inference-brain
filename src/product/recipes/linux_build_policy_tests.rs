//! The Linux build policy (docs/backend-installers.md, "Linux build policy") and the three Linux
//! source recipes: where a maker publishes a Linux binary the setup installs that, and only Edge0,
//! PolyStrata and NInfer are built from a pinned source on the PC, with the PC's own tools, which the
//! install judges before it downloads anything. Synthetic inventories only; nothing is fetched or
//! compiled.
use super::llama_build::TestPc;
use super::*;
use crate::backend_kind::GpuVendor;
use crate::product::ComputeCap;
use crate::product::archive::validate_plan;
use crate::product::types::{BuildNeeds, BuildStep, GpuDevice, HardwareInventory, ValidationCheck};

const BUILT: [&str; 3] = ["edge0", "polystrata", "ninfer"];

fn card(name: &str, driver: &str, cap: ComputeCap) -> GpuDevice {
    GpuDevice {
        name: name.into(),
        memory_mib: Some(24_576),
        driver: Some(driver.into()),
        compute_cap: Some(cap),
    }
}

fn rtx_5090(driver: &str) -> GpuDevice {
    card("NVIDIA GeForce RTX 5090", driver, ComputeCap::new(12, 0))
}

fn pc(cards: Vec<GpuDevice>) -> TestPc {
    TestPc {
        hardware: HardwareInventory {
            gpu: cards,
            ..HardwareInventory::default()
        },
        stack: GpuStack {
            vulkan_loader: true,
            vulkan_drivers: vec![GpuVendor::Nvidia],
            ..GpuStack::default()
        },
    }
}

fn linux(backend: &str, pc: &TestPc) -> Result<InstallPlan, RecipeError> {
    find_on(ProductPlatform::Linux, "x86_64", backend, None, &pc.facts())
}

/// The pieces of a `SourceBuild` plan.
struct Built<'a> {
    parts: &'a [ArchivePart],
    needs: &'a BuildNeeds,
    steps: &'a [BuildStep],
    required_files: &'a [std::path::PathBuf],
    checks: &'a [ValidationCheck],
}

fn built(plan: &InstallPlan) -> Built<'_> {
    let InstallSource::SourceBuild {
        parts,
        needs,
        steps,
        required_files,
        checks,
        ..
    } = &plan.source
    else {
        panic!("{}: a source build", plan.id);
    };
    Built {
        parts,
        needs,
        steps,
        required_files,
        checks,
    }
}

#[test]
fn each_engine_with_no_linux_binary_is_a_pinned_source_build_on_an_rtx_5090() {
    let pc = pc(vec![rtx_5090("580.95")]);
    // (backend, version, parts, steps, checks, the files its runtime must hold)
    let expected = [
        ("edge0", "0.3.0", 4, 4, 3, 7),
        ("polystrata", "0.1.45-poly.9", 3, 2, 1, 3),
        ("ninfer", "64d10fb", 1, 2, 1, 1),
    ];
    for (backend, version, parts, steps, checks, files) in expected {
        let plan = linux(backend, &pc).unwrap_or_else(|error| panic!("{backend}: {error}"));
        assert_eq!(plan.version, version, "{backend}");
        assert_eq!(
            (plan.id.as_str(), plan.platform.clone()),
            (backend, ProductPlatform::Linux)
        );
        assert!(plan.label.contains(version), "{backend}: {}", plan.label);
        assert!(plan.validation_args.is_empty() && plan.build.is_none() && plan.variant.is_none());
        let built = built(&plan);
        assert_eq!(built.parts.len(), parts, "{backend}");
        assert_eq!(built.steps.len(), steps, "{backend}");
        assert_eq!(built.checks.len(), checks, "{backend}");
        assert_eq!(built.required_files.len(), files, "{backend}");
        let sum: u64 = built.parts.iter().filter_map(|part| part.bytes).sum();
        assert_eq!(plan.known_download_bytes, Some(sum), "{backend}");
        validate_plan(&plan).unwrap_or_else(|error| panic!("{backend}: {error}"));
        assert!(!plan.requirements.is_empty(), "{backend}");
    }
}

#[test]
fn the_download_of_each_plan_is_the_sum_of_its_pinned_files() {
    let pc = pc(vec![rtx_5090("580.95")]);
    let bytes = |backend| linux(backend, &pc).unwrap().known_download_bytes;
    // the source, the ggml source, the Python of Strata's Control bundle and, for Edge0, the
    // archive that holds the picture reader
    assert_eq!(
        bytes("edge0"),
        Some(38_455_402 + 37_513_049 + 100_087_576 + 205_418_395)
    );
    assert_eq!(
        bytes("polystrata"),
        Some(28_612_239 + 37_513_049 + 100_087_576)
    );
    assert_eq!(bytes("ninfer"), Some(11_275_102));
}

/// Whether a step argument would let CMake or a tool fetch something that no digest pins.
fn fetches(argument: &str) -> bool {
    let lower = argument.to_lowercase();
    ["fetchcontent", "http", "git", "pip", "uv "]
        .iter()
        .any(|fetch| lower.contains(fetch))
}

#[test]
fn every_part_is_https_and_pinned_by_its_digest_and_no_step_fetches_anything() {
    let pc = pc(vec![rtx_5090("580.95")]);
    for backend in BUILT {
        let plan = linux(backend, &pc).unwrap();
        let built = built(&plan);
        for part in built.parts {
            assert!(part.url.starts_with("https://"), "{backend}: {}", part.url);
            assert_eq!(part.sha256.len(), 64, "{backend}: {}", part.url);
            assert!(
                part.sha256
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)),
                "{backend}: {}",
                part.sha256
            );
            assert!(part.bytes.is_some_and(|bytes| bytes > 0), "{backend}");
        }
        for step in built.steps {
            assert!(!step.label.is_empty() && (1..=21_600).contains(&step.seconds));
            for argument in &step.args {
                assert!(!fetches(argument), "{backend}: {argument}");
            }
            // every run is cmake's; the only placeholders are the two the install fills in
            assert!(step.args.iter().all(|argument| {
                !argument
                    .replace("{work}", "")
                    .replace("{nvcc}", "")
                    .contains(['{', '}'])
            }));
        }
    }
}

#[test]
fn the_pins_are_the_commits_the_windows_and_gguf_pins_name() {
    let pc = pc(vec![rtx_5090("580.95")]);
    let url = |backend: &str, index: usize| {
        built(&linux(backend, &pc).unwrap()).parts[index]
            .url
            .clone()
    };
    // Edge0 and PolyStrata build the commit of their Windows release; both Strata engines are
    // compiled against the ggml commit the product pins for gguf-py.
    assert!(url("edge0", 0).ends_with("/bc2dc409d420097b4e864d511901180d7c2c6bac"));
    assert!(url("polystrata", 0).ends_with("/83a7a33272413bf87b8d2742dc557c165e2cb2d2"));
    for backend in ["edge0", "polystrata"] {
        assert!(url(backend, 1).ends_with("/3cf03257f219afbe7334045ff7c6a06ac68c627d"));
    }
    assert!(url("ninfer", 0).ends_with("/64d10fbf9f8e6bfc79ab0570b94674c5b9997929"));
}

#[test]
fn both_strata_configure_steps_say_where_ggml_is() {
    let pc = pc(vec![rtx_5090("580.95")]);
    for backend in ["edge0", "polystrata"] {
        let plan = linux(backend, &pc).unwrap();
        let steps = built(&plan).steps;
        let configure = &steps[0];
        let ggml = configure
            .args
            .iter()
            .find(|argument| argument.starts_with("-DSTRATA_GGML_DIR="))
            .unwrap_or_else(|| panic!("{backend} does not name -DSTRATA_GGML_DIR"));
        assert!(ggml.contains("{work}/") && ggml.ends_with("third_party/llama.cpp"));
        assert!(
            configure
                .args
                .iter()
                .any(|a| a == "-DCMAKE_CUDA_COMPILER={nvcc}")
        );
        // the only target built is the engine's: Edge0's default target fails on GCC 16
        let targets: Vec<&str> = steps
            .iter()
            .filter(|step| step.args.first().is_some_and(|first| first == "--build"))
            .filter_map(|step| {
                step.args
                    .iter()
                    .position(|a| a == "--target")
                    .map(|at| step.args[at + 1].as_str())
            })
            .collect();
        match backend {
            "edge0" => assert_eq!(targets, ["strata", "edge0-infer"]),
            _ => assert_eq!(targets, ["strata-poly"]),
        }
    }
}

#[test]
fn a_driver_below_580_65_is_refused_before_a_download() {
    for backend in BUILT {
        for (driver, accepted) in [
            ("580.64", false),
            ("580.65", true),
            ("580.65.06", true),
            ("575.51", false),
        ] {
            let plan = linux(backend, &pc(vec![rtx_5090(driver)]));
            assert_eq!(plan.is_ok(), accepted, "{backend} on {driver}: {plan:?}");
        }
        let mut unstated = rtx_5090("580.95");
        unstated.driver = None;
        assert!(linux(backend, &pc(vec![unstated])).is_err(), "{backend}");
    }
}

#[test]
fn a_pc_without_an_nvidia_card_or_with_an_unsupported_one_is_refused_in_words() {
    let none = pc(Vec::new());
    let pascal = pc(vec![card(
        "NVIDIA GeForce GTX 1080",
        "580.95",
        ComputeCap::new(6, 1),
    )]);
    let mut unstated = rtx_5090("580.95");
    unstated.compute_cap = None;
    let unstated = pc(vec![unstated]);
    for backend in BUILT {
        for pc in [&none, &pascal, &unstated] {
            let error = linux(backend, pc).unwrap_err();
            assert!(
                matches!(error, RecipeError::CudaEngine { .. }),
                "{backend}: {error}"
            );
            assert!(error.to_string().contains("580.65 or newer"), "{error}");
        }
    }
}

#[test]
fn ninfer_is_refused_on_an_rtx_5080_and_edge0_and_polystrata_are_not() {
    let pc = pc(vec![card(
        "NVIDIA GeForce RTX 5080",
        "580.95",
        ComputeCap::new(12, 0),
    )]);
    let error = linux("ninfer", &pc).unwrap_err();
    assert_eq!(
        error.to_string(),
        "the pinned NInfer build needs the following hardware and driver: Linux on a 64-bit PC and an NVIDIA GeForce RTX 5090 with driver 580.65 or newer."
    );
    for backend in ["edge0", "polystrata"] {
        assert!(linux(backend, &pc).is_ok(), "{backend}");
    }
    // a 5090 whose capability is not 12.0 (a figure the card does not state) is not the card either
    let odd = self::pc(vec![card(
        "NVIDIA GeForce RTX 5090",
        "580.95",
        ComputeCap::new(9, 0),
    )]);
    assert!(linux("ninfer", &odd).is_err());
}

#[test]
fn both_strata_engines_are_built_for_every_card_they_support() {
    for backend in ["edge0", "polystrata"] {
        let architectures = |cards: Vec<GpuDevice>| {
            let plan = linux(backend, &pc(cards)).unwrap();
            let configure = &built(&plan).steps[0];
            // never `native`, which compiles for every visible card, a GTX 1080 included
            assert!(
                configure
                    .args
                    .iter()
                    .all(|argument| !argument.contains("native")),
                "{backend}: {:?}",
                configure.args
            );
            configure
                .args
                .iter()
                .find_map(|argument| argument.strip_prefix("-DCMAKE_CUDA_ARCHITECTURES="))
                .map(str::to_owned)
                .expect("the configure step names the architectures")
        };
        let rtx_3090 = || card("NVIDIA GeForce RTX 3090", "580.95", ComputeCap::new(8, 6));
        assert_eq!(architectures(vec![rtx_5090("580.95")]), "120", "{backend}");
        assert_eq!(
            architectures(vec![rtx_3090(), rtx_5090("580.95")]),
            "86;120",
            "{backend}"
        );
        assert_eq!(
            architectures(vec![rtx_5090("580.95"), rtx_3090()]),
            "86;120",
            "{backend}"
        );
        assert_eq!(
            architectures(vec![rtx_3090(), rtx_3090()]),
            "86",
            "{backend}"
        );
        // a card the recipe does not build for is left out of the list, not passed to CMake
        let pascal = card("NVIDIA GeForce GTX 1080", "580.95", ComputeCap::new(6, 1));
        assert_eq!(architectures(vec![pascal, rtx_3090()]), "86", "{backend}");
    }
}

#[test]
fn a_card_of_capability_12_refuses_the_cuda_13_2_compilers_that_miscompile_for_it() {
    let needs = |backend: &str, cards: Vec<GpuDevice>| {
        built(&linux(backend, &pc(cards)).unwrap()).needs.clone()
    };
    let ada = card("NVIDIA GeForce RTX 4090", "580.95", ComputeCap::new(8, 9));
    for backend in ["edge0", "polystrata"] {
        let blackwell = needs(backend, vec![rtx_5090("580.95")]);
        let span = blackwell
            .cuda_refused
            .expect("a 12.0 card refuses the span");
        assert_eq!(
            (span.from.as_str(), span.below.as_str()),
            ("13.2.0", "13.2.86")
        );
        let older = needs(backend, vec![ada.clone()]);
        assert!(older.cuda_refused.is_none(), "{backend}");
        assert!(older.libraries.is_empty(), "{backend}");
        assert_eq!(
            (older.cmake.as_str(), older.cuda.as_str()),
            ("3.24", "13.0")
        );
    }
    // NInfer is built for the one card of that class
    let ninfer = needs("ninfer", vec![rtx_5090("580.95")]);
    assert!(ninfer.cuda_refused.is_some());
    assert_eq!(
        (ninfer.cmake.as_str(), ninfer.cuda.as_str()),
        ("3.28", "13.1")
    );
}

#[test]
fn ninfer_names_the_libraries_its_build_asks_pkg_config_for() {
    let plan = linux("ninfer", &pc(vec![rtx_5090("580.95")])).unwrap();
    let libraries: Vec<(&str, Option<&str>)> = built(&plan)
        .needs
        .libraries
        .iter()
        .map(|library| (library.module.as_str(), library.minimum.as_deref()))
        .collect();
    assert_eq!(
        libraries,
        [
            ("hwloc", Some("2.5")),
            ("liburing", Some("2.5")),
            ("libavformat", None),
            ("libavcodec", None),
            ("libavutil", None),
            ("libswscale", None),
            ("libcurl", Some("7.85")),
        ]
    );
}

#[test]
fn the_plans_publish_the_tree_the_adapters_expect() {
    let pc = pc(vec![rtx_5090("580.95")]);
    let outputs = |backend: &str| {
        let plan = linux(backend, &pc).unwrap();
        let InstallSource::SourceBuild {
            outputs,
            executable,
            ..
        } = plan.source
        else {
            panic!("{backend}: a source build");
        };
        let to: Vec<String> = outputs
            .iter()
            .map(|output| output.to.to_string_lossy().into_owned())
            .collect();
        (to, executable)
    };
    let (edge0, program) = outputs("edge0");
    assert_eq!(program, std::path::Path::new("edge0-infer"));
    for path in [
        "edge0-infer",
        "edge0-strata/build/strata",
        "edge0-strata/.venv",
    ] {
        assert!(
            edge0.iter().any(|to| to == path),
            "edge0 does not publish {path}"
        );
    }
    let (poly, program) = outputs("polystrata");
    assert_eq!(program, std::path::Path::new("python/bin/python3"));
    for path in ["engine-poly/strata-poly", "serve", "python"] {
        assert!(
            poly.iter().any(|to| to == path),
            "polystrata does not publish {path}"
        );
    }
    let (ninfer, program) = outputs("ninfer");
    assert_eq!(program, std::path::Path::new("bin/ninfer-serve"));
    assert!(ninfer.iter().any(|to| to == "bin/ninfer-serve"));
}

#[test]
fn a_plan_says_what_the_pc_must_have_and_what_the_build_costs() {
    let pc = pc(vec![rtx_5090("580.95")]);
    for backend in BUILT {
        let plan = linux(backend, &pc).unwrap();
        let row = support_matrix_for(&ProductPlatform::Linux)
            .into_iter()
            .find(|row| row.backend == backend)
            .unwrap();
        // the plan's lines are the row's requirements and limitations (but for the general caveat)
        let said: Vec<&String> = row
            .requirements
            .iter()
            .chain(&row.limitations[1..])
            .collect();
        let planned: Vec<&String> = plan.requirements.iter().collect();
        assert_eq!(planned, said, "{backend}");
        assert!(
            plan.requirements
                .iter()
                .any(|line| line == notes::LINUX_BUILT_HERE)
        );
    }
}

#[test]
fn nothing_but_these_three_is_built_from_source_on_linux() {
    let pc = pc(vec![rtx_5090("615.78.08")]);
    for kind in BackendKind::ALL {
        let name = kind.as_str();
        // a Python engine needs an interpreter that this host may not have: it is skipped then
        let Ok(plan) = find_on(ProductPlatform::Linux, "x86_64", name, None, &pc.facts()) else {
            continue;
        };
        assert_eq!(
            matches!(plan.source, InstallSource::SourceBuild { .. }),
            BUILT.contains(&name),
            "{name}"
        );
    }
}

/// Whether `path` is `to`, or below it.
fn lands_in(path: &std::path::Path, to: &std::path::Path) -> bool {
    path.starts_with(to)
}

/// Whether `from`, a path of the build folder, is inside what a part unpacks: below its `dest`, and
/// below one of its `include` entries when it names any.
fn comes_from_a_part(from: &std::path::Path, parts: &[ArchivePart]) -> bool {
    parts.iter().any(|part| {
        from.strip_prefix(&part.dest).is_ok_and(|inside| {
            part.include.is_empty() || part.include.iter().any(|kept| inside.starts_with(kept))
        })
    })
}

#[test]
fn every_file_a_plan_requires_lands_in_the_runtime_by_an_output() {
    // Only the outputs of a build reach the runtime: the source tree is never published. A file the
    // plan requires, its program and the program of each check must therefore be an output or lie
    // below one, and every output must be made by a part (or by the build inside its tree).
    let pc = pc(vec![rtx_5090("580.95")]);
    for backend in BUILT {
        let plan = linux(backend, &pc).unwrap();
        let InstallSource::SourceBuild {
            parts,
            outputs,
            executable,
            required_files,
            checks,
            ..
        } = &plan.source
        else {
            panic!("{backend}: a source build");
        };
        let needed = required_files
            .iter()
            .chain(std::iter::once(executable))
            .chain(checks.iter().map(|check| &check.program));
        for path in needed {
            assert!(
                outputs.iter().any(|output| lands_in(path, &output.to)),
                "{backend}: no output lands {} in the runtime",
                path.display()
            );
        }
        for output in outputs {
            assert!(
                comes_from_a_part(&output.from, parts),
                "{backend}: no part unpacks {}",
                output.from.display()
            );
        }
        let mut targets: Vec<&std::path::Path> = outputs.iter().map(|o| o.to.as_path()).collect();
        targets.sort();
        targets.dedup();
        assert_eq!(
            targets.len(),
            outputs.len(),
            "{backend}: two outputs, one place"
        );
    }
}
