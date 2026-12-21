//! Strata's Linux recipe: the plan carries the pinned digests of the release feed for the build the PC
//! runs, the choice follows the cards, and every refusal comes with words. The digests below are
//! written out here a second time, from the release's `SHA256SUMS.txt`, so that a typo in the
//! recipe fails a test instead of an install.
use super::*;
use crate::backend_kind::BackendKind;
use crate::product::recipes::{TestPc, find_on, support_matrix_for, tested_version};
use crate::product::{ComputeCap, HardwareInventory};
use std::path::Path;

const CONTROL_URL: &str = "https://github.com/Niko1221/Strata/releases/download/v0.2.35/strata-control-0.1.85-linux-x86_64.tar.gz";

/// The pinned Control version is the one the files of both platforms carry: a bump of one without
/// the other would leave the offer of a newer Control comparing against a version no file has.
#[test]
fn the_pinned_control_version_is_the_one_the_control_files_carry() {
    for name in [CONTROL.name, super::windows::CONTROL_NAME] {
        assert!(
            name.contains(CONTROL_VERSION),
            "{name} does not carry {CONTROL_VERSION}"
        );
    }
}
const CONTROL_SHA: &str = "bd4875799f35bba0c9a32992ad6aa3f14248453a839629cdfed51ab17c23b51b";
const CUDA13_URL: &str = "https://github.com/Niko1221/Strata/releases/download/v0.2.34/strata-engine-0.1.84-linux-x86_64-cuda-cuda13.tar.gz";
const CUDA13_SHA: &str = "795996ff0d4f898b98787f64796f189d7ca868287444a2b5678756da54c1ee28";
const CUDA12_URL: &str = "https://github.com/Niko1221/Strata/releases/download/v0.2.34/strata-engine-0.1.84-linux-x86_64-cuda-cuda12.tar.gz";
const CUDA12_SHA: &str = "222fa2d30899b44011e771a5b18c25b0f146fb2fe61e1be1a4e1830a04ff8620";

fn card(name: &str, driver: Option<&str>, capability: Option<(u8, u8)>) -> GpuDevice {
    GpuDevice {
        name: name.to_owned(),
        memory_mib: Some(16_384),
        driver: driver.map(str::to_owned),
        compute_cap: capability.map(|(major, minor)| ComputeCap::new(major, minor)),
    }
}

fn rtx_5090() -> GpuDevice {
    card("NVIDIA GeForce RTX 5090", Some("615.78.08"), Some((12, 0)))
}

fn rtx_3060() -> GpuDevice {
    card("NVIDIA GeForce RTX 3060", Some("580.65.06"), Some((8, 6)))
}

fn gtx_1080() -> GpuDevice {
    card("NVIDIA GeForce GTX 1080", Some("575.51.03"), Some((6, 1)))
}

fn pc(cards: Vec<GpuDevice>) -> TestPc {
    TestPc {
        hardware: HardwareInventory {
            gpu: cards,
            ..HardwareInventory::default()
        },
        ..TestPc::default()
    }
}

fn plan_for(cards: Vec<GpuDevice>) -> Result<InstallPlan, RecipeError> {
    plan(&pc(cards).facts())
}

/// The parts of a plan: URL, digest, bytes and where each is unpacked.
fn parts_of(plan: &InstallPlan) -> Vec<(String, String, Option<u64>, PathBuf)> {
    let InstallSource::Archives { parts, .. } = &plan.source else {
        panic!("Strata installs from several archives");
    };
    parts
        .iter()
        .map(|part| {
            assert!(matches!(part.format, ArchiveFormat::TarGz));
            assert_eq!(part.strip_components, 0, "{}: no top folder", part.url);
            assert!(part.include.is_empty(), "{}: all of it", part.url);
            (
                part.url.clone(),
                part.sha256.clone(),
                part.bytes,
                part.dest.clone(),
            )
        })
        .collect()
}

#[test]
fn the_plan_of_a_cuda13_pc_pins_the_control_bundle_and_the_cuda13_engine_by_digest() {
    let plan = plan_for(vec![rtx_5090()]).unwrap();

    assert_eq!(
        parts_of(&plan),
        [
            (
                CONTROL_URL.to_owned(),
                CONTROL_SHA.to_owned(),
                Some(96_941_706),
                PathBuf::new()
            ),
            (
                CUDA13_URL.to_owned(),
                CUDA13_SHA.to_owned(),
                Some(648_208_822),
                PathBuf::from("engine")
            ),
        ]
    );
    assert_eq!(plan.known_download_bytes, Some(96_941_706 + 648_208_822));
    assert_eq!(
        (
            plan.id.as_str(),
            plan.backend.as_str(),
            plan.version.as_str()
        ),
        ("strata", "strata", "0.1.84")
    );
    assert_eq!(plan.label, "Strata 0.1.84 (cuda13)");
    assert_eq!(plan.variant.as_deref(), Some("cuda13"));
    assert_eq!(plan.folder(), "0.1.84-cuda13");
    assert_eq!(plan.platform, ProductPlatform::Linux);
    assert_eq!(plan.architecture, "x86_64");
    assert!(
        plan.build.is_none(),
        "a build of llama.cpp is not a build of Strata"
    );
}

#[test]
fn the_plan_of_a_cuda12_pc_swaps_only_the_engine() {
    let plan = plan_for(vec![gtx_1080()]).unwrap();

    assert_eq!(
        parts_of(&plan),
        [
            (
                CONTROL_URL.to_owned(),
                CONTROL_SHA.to_owned(),
                Some(96_941_706),
                PathBuf::new()
            ),
            (
                CUDA12_URL.to_owned(),
                CUDA12_SHA.to_owned(),
                Some(865_142_529),
                PathBuf::from("engine")
            ),
        ]
    );
    assert_eq!(plan.known_download_bytes, Some(96_941_706 + 865_142_529));
    assert_eq!(plan.label, "Strata 0.1.84 (cuda12)");
    assert_eq!(plan.folder(), "0.1.84-cuda12");
    assert_eq!(
        plan.requirements[0],
        "An NVIDIA graphics card with driver 575.51 or newer."
    );
}

#[test]
fn the_plan_names_the_program_the_files_the_host_and_the_three_checks_that_load_no_model() {
    let plan = plan_for(vec![rtx_5090()]).unwrap();
    let InstallSource::Archives {
        executable,
        required_files,
        checks,
        system_requirements,
        ..
    } = &plan.source
    else {
        panic!("Strata installs from several archives");
    };

    assert_eq!(executable, Path::new("python/bin/python3"));
    for file in [
        "bin/strata",
        "serve/server.py",
        "data/expert-profile.bin",
        "engine/strata",
        "engine/strata-vision",
        "engine/BUILD.json",
    ] {
        assert!(required_files.contains(&PathBuf::from(file)), "{file}");
    }
    assert_eq!(
        system_requirements,
        &[SystemRequirement::Glibcxx {
            minimum: "3.4.30".into()
        }]
    );
    let seen: Vec<(&str, &Path, Vec<&str>)> = checks
        .iter()
        .map(|check| {
            (
                check.label.as_str(),
                check.program.as_path(),
                check.args.iter().map(String::as_str).collect(),
            )
        })
        .collect();
    assert_eq!(
        seen,
        [
            (
                "the bundled Python packages",
                Path::new("python/bin/python3"),
                vec![
                    "-I",
                    "-c",
                    "import numpy, jinja2, regex, yaml, psutil, requests, PIL"
                ]
            ),
            (
                "the Strata control program",
                Path::new("bin/strata"),
                vec!["--version"]
            ),
            ("the engine", Path::new("engine/strata"), vec!["--version"]),
        ]
    );
    assert!(plan.validation_args.is_empty(), "the checks are the list");
}

#[test]
fn the_requirements_say_in_plain_words_what_the_pc_needs_and_what_the_install_takes() {
    let newer = plan_for(vec![rtx_5090()]).unwrap();
    assert_eq!(
        newer.requirements,
        [
            "An NVIDIA graphics card with driver 580.65 or newer.",
            "A reasonably recent Linux, such as Ubuntu 22.04 or newer. This is checked before anything is downloaded.",
            "About 1.3 GiB of disk space once installed, 1.9 GiB while it installs.",
            "Strata brings its own Python. No compiler, CUDA toolkit or administrator rights are needed, and no model is downloaded or started.",
        ]
    );
    let older = plan_for(vec![gtx_1080()]).unwrap();
    assert_eq!(
        older.requirements[0],
        "An NVIDIA graphics card with driver 575.51 or newer."
    );
    assert_eq!(
        older.requirements[2],
        "About 1.7 GiB of disk space once installed, 2.5 GiB while it installs."
    );
}

#[test]
fn the_disk_sentences_state_the_sizes_of_the_pinned_archives() {
    // The bytes the release's feed states for each archive once unpacked, and the size of the
    // downloads: the Control bundle is unpacked and its archive gone before the engine is fetched,
    // so the peak holds the unpacked Control, the engine's archive and the engine's files.
    const CONTROL_INSTALLED: u64 = 341_721_591;
    for (sentence, engine_archive, engine_installed) in [
        (notes::STRATA_DISK_NEWER, 648_208_822, 1_028_181_770),
        (notes::STRATA_DISK_OLDER, 865_142_529, 1_446_777_085),
    ] {
        assert_eq!(
            sentence,
            format!(
                "About {} of disk space once installed, {} while it installs.",
                crate::human::bytes(CONTROL_INSTALLED + engine_installed),
                crate::human::bytes(CONTROL_INSTALLED + engine_archive + engine_installed)
            )
        );
    }
    // The driver sentences name the floors `strata_variant` judges by.
    assert!(notes::STRATA_DRIVER_NEWER.contains(&StrataVariant::Cuda13.driver_floor().to_string()));
    assert!(notes::STRATA_DRIVER_OLDER.contains(&StrataVariant::Cuda12.driver_floor().to_string()));
    assert!(notes::NVIDIA_STRATA.contains(&StrataVariant::oldest_driver().to_string()));
}

#[test]
fn the_build_follows_the_card_through_strata_variant() {
    for (cards, expected) in [
        (vec![rtx_5090()], "cuda13"),
        (vec![rtx_3060()], "cuda13"),
        (vec![gtx_1080()], "cuda12"),
        // 8.0 has no machine code in the CUDA 13 package: the CUDA 12 one holds sm_80.
        (
            vec![card("NVIDIA A100", Some("580.65"), Some((8, 0)))],
            "cuda12",
        ),
        // The driver that cannot run CUDA 13 can run CUDA 12 on a card both cover.
        (
            vec![card(
                "NVIDIA GeForce RTX 3060",
                Some("575.51"),
                Some((8, 6)),
            )],
            "cuda12",
        ),
    ] {
        let plan = plan_for(cards.clone()).unwrap();
        assert_eq!(plan.variant.as_deref(), Some(expected), "{cards:?}");
    }
}

#[test]
fn several_cards_get_the_one_build_that_runs_on_all_of_them() {
    let both_new = plan_for(vec![rtx_5090(), rtx_3060()]).unwrap();
    assert_eq!(both_new.variant.as_deref(), Some("cuda13"));

    // One old card takes the whole PC to the CUDA 12 engine, which holds code for the new one too.
    for cards in [vec![rtx_5090(), gtx_1080()], vec![gtx_1080(), rtx_5090()]] {
        let mixed = plan_for(cards).unwrap();
        assert_eq!(mixed.variant.as_deref(), Some("cuda12"));
    }
}

#[test]
fn a_card_of_another_maker_does_not_count_and_does_not_hide_the_nvidia_one() {
    let radeon = card("AMD Radeon RX 7900 XTX", Some("24.30"), None);
    let with_nvidia = plan_for(vec![radeon.clone(), rtx_5090()]).unwrap();
    assert_eq!(with_nvidia.variant.as_deref(), Some("cuda13"));

    for cards in [vec![], vec![radeon]] {
        let error = plan_for(cards).unwrap_err();
        assert!(matches!(error, RecipeError::StrataNeedsNvidia), "{error}");
    }
}

/// The names the Linux `sysfs` reader writes for an AMD card: the marketing names of one PCI row,
/// the name of a processor's own graphics, and the fallback of a card no PCI database named.
const AMD_NAMES: [&str; 3] = [
    "AMD Radeon RX 7900 XT/7900 XTX/7900 GRE/7900M",
    "AMD Radeon 610M",
    "AMD graphics card 0x744c",
];

#[test]
fn an_amd_card_the_sysfs_reader_lists_is_refused_in_the_words_that_name_no_nvidia_card() {
    for name in AMD_NAMES {
        let error = plan_for(vec![card(name, Some("24.30"), None)]).unwrap_err();
        assert!(
            matches!(error, RecipeError::StrataNeedsNvidia),
            "{name}: {error}"
        );
        assert_eq!(
            error.to_string(),
            "Strata's engine runs on NVIDIA graphics cards, and none was found on this PC. You can adopt an existing Strata installation."
        );
    }
}

#[test]
fn an_amd_card_the_sysfs_reader_lists_beside_an_nvidia_one_changes_nothing() {
    for name in AMD_NAMES {
        let plan = plan_for(vec![card(name, Some("24.30"), None), rtx_5090()]).unwrap();
        assert_eq!(plan.variant.as_deref(), Some("cuda13"), "{name}");
    }
}

#[test]
fn the_refusals_say_what_is_wrong_and_that_an_existing_installation_can_be_adopted() {
    let refused = |cards: Vec<GpuDevice>| plan_for(cards).unwrap_err().to_string();

    assert_eq!(
        refused(vec![]),
        "Strata's engine runs on NVIDIA graphics cards, and none was found on this PC. You can adopt an existing Strata installation."
    );
    assert_eq!(
        refused(vec![card(
            "NVIDIA GeForce RTX 3060",
            Some("570.86.16"),
            Some((8, 6))
        )]),
        "NVIDIA driver 570.86 is older than 575.51, the oldest driver a Strata engine runs on; update the driver to 575.51 or newer; existing installations can still be adopted"
    );
    assert_eq!(
        refused(vec![card(
            "NVIDIA GeForce GTX 970",
            Some("580.65"),
            Some((5, 2))
        )]),
        "a card with compute capability 5.2 is older than any Strata engine is built for (compute capability 6.0 or newer); existing installations can still be adopted"
    );
    assert_eq!(
        refused(vec![card("NVIDIA GeForce RTX 3060", None, Some((8, 6)))]),
        "the NVIDIA driver version could not be read, so no Strata engine can be chosen for this card; existing installations can still be adopted"
    );
    assert_eq!(
        refused(vec![card("NVIDIA GeForce RTX 3060", Some("580.65"), None)]),
        "the card's compute capability could not be read, so no Strata engine can be chosen for this card; existing installations can still be adopted"
    );
}

#[test]
fn one_card_that_no_build_serves_ends_the_choice_even_beside_a_good_one() {
    let error = plan_for(vec![
        rtx_5090(),
        card("NVIDIA GeForce GTX 970", Some("615.78"), Some((5, 2))),
    ])
    .unwrap_err();
    assert!(
        error
            .to_string()
            .starts_with("a card with compute capability 5.2"),
        "{error}"
    );
}

#[test]
fn find_installs_strata_on_linux_and_asks_nothing_of_a_named_variant() {
    let pc = pc(vec![rtx_5090()]);
    let facts = pc.facts();

    let plan = find_on(ProductPlatform::Linux, "x86_64", "strata", None, &facts).unwrap();
    assert_eq!(plan.variant.as_deref(), Some("cuda13"));
    // A name meant for another engine (the interpreter of a Python backend) changes nothing.
    let named = find_on(
        ProductPlatform::Linux,
        "x86_64",
        "strata",
        Some("/usr/bin/python3"),
        &facts,
    )
    .unwrap();
    assert_eq!(parts_of(&named), parts_of(&plan));

    let error = find_on(ProductPlatform::Other, "x86_64", "strata", None, &facts)
        .unwrap_err()
        .to_string();
    assert_eq!(
        error,
        "strata has no verified automatic installer for Other yet; existing installations can still be adopted"
    );
    let error = find_on(ProductPlatform::Linux, "aarch64", "strata", None, &facts)
        .unwrap_err()
        .to_string();
    assert_eq!(
        error,
        "the current install recipes are x86-64 only; found aarch64"
    );
}

#[test]
fn the_support_rows_offer_installation_and_explain_model_preparation() {
    let row = |platform: ProductPlatform| {
        support_matrix_for(&platform)
            .into_iter()
            .find(|row| row.backend == "strata")
            .unwrap()
    };

    let linux = row(ProductPlatform::Linux);
    assert!(linux.native_supported && linux.install_available);
    assert!(
        !linux.locally_qualified,
        "availability is not qualification"
    );
    assert_eq!(
        linux.requirements,
        ["Linux on a 64-bit PC and an NVIDIA graphics card with driver 575.51 or newer."]
    );
    assert_eq!(
        linux.limitations,
        [
            "Not every model has been tried with this engine on every PC.",
            "Inference Brain installs Strata and its engine, but no model. A model still has to be prepared for Strata before it can run.",
        ]
    );

    let windows = row(ProductPlatform::Windows);
    assert!(windows.native_supported && windows.install_available && !windows.locally_qualified);
    assert_eq!(windows.requirements, [notes::NVIDIA_STRATA_WINDOWS]);
    assert_eq!(windows.limitations, linux.limitations);
    assert!(
        linux
            .limitations
            .iter()
            .chain(&windows.limitations)
            .all(|text| !text.contains("withheld")),
        "nothing says the setup is held back any more"
    );
}

#[test]
fn the_windows_recipe_chooses_the_driver_compatible_bundle_with_its_dlls() {
    for (driver, variant, dll, bytes) in [
        (
            "580.65",
            "cuda13",
            "engine/cublas64_13.dll",
            63_938_706 + 532_961_619,
        ),
        (
            "576.02",
            "cuda12",
            "engine/cudart64_12.dll",
            63_938_706 + 796_672_299,
        ),
    ] {
        let pc = pc(vec![card(
            "NVIDIA GeForce RTX 5090",
            Some(driver),
            Some((12, 0)),
        )]);
        let plan = find_on(
            ProductPlatform::Windows,
            "x86_64",
            "strata",
            None,
            &pc.facts(),
        )
        .unwrap();
        assert_eq!(plan.variant.as_deref(), Some(variant));
        assert_eq!(plan.known_download_bytes, Some(bytes));
        let InstallSource::Archives {
            parts,
            executable,
            required_files,
            ..
        } = plan.source
        else {
            panic!("Strata installs from several archives");
        };
        assert!(matches!(parts[0].format, ArchiveFormat::Zip));
        assert!(
            parts[1]
                .url
                .ends_with(&format!("windows-x86_64-cuda-{variant}.tar.gz"))
        );
        assert_eq!(executable, Path::new("python/python.exe"));
        assert!(required_files.iter().any(|path| path == Path::new(dll)));
        assert!(
            !required_files.contains(&std::path::PathBuf::from("engine/strata_kq.dll")),
            "the release no longer ships a separate quantization DLL"
        );
    }
    let pc = pc(vec![card(
        "NVIDIA GeForce RTX 5090",
        Some("575.51"),
        Some((12, 0)),
    )]);
    let error = find_on(
        ProductPlatform::Windows,
        "x86_64",
        "strata",
        None,
        &pc.facts(),
    )
    .unwrap_err();
    assert!(
        matches!(error, RecipeError::StrataEngine(crate::product::recipes::VariantRefusal::DriverTooOld { floor, .. }) if floor == DriverVersion::new(576, 2))
    );
}

#[test]
fn the_platforms_pin_the_version_the_plan_installs() {
    let plan = plan_for(vec![rtx_5090()]).unwrap();
    assert_eq!(
        tested_version(BackendKind::Strata, &ProductPlatform::Linux),
        Some(plan.version.as_str())
    );
    assert_eq!(
        tested_version(BackendKind::Strata, &ProductPlatform::Windows),
        Some(WINDOWS_VERSION)
    );
}

#[test]
fn every_refusal_names_a_code_and_the_figures_the_window_words_it_with() {
    let job_result = |cards: Vec<GpuDevice>| {
        let error = crate::product::ProductError::from(plan_for(cards).unwrap_err());
        (error.fault_code(), error.job_result())
    };

    assert_eq!(
        job_result(vec![]),
        (
            Some("strata_no_card"),
            Some(serde_json::json!({"error_code": "strata_no_card"}))
        )
    );
    assert_eq!(
        job_result(vec![card(
            "NVIDIA GeForce RTX 3060",
            Some("570.86.16"),
            Some((8, 6))
        )]),
        (
            Some("strata_driver_old"),
            Some(serde_json::json!({
                "error_code": "strata_driver_old",
                "found": "570.86",
                "wanted": "575.51"
            }))
        )
    );
    assert_eq!(
        job_result(vec![card(
            "NVIDIA GeForce GTX 970",
            Some("580.65"),
            Some((5, 2))
        )]),
        (
            Some("strata_card_old"),
            Some(serde_json::json!({"error_code": "strata_card_old", "found": "5.2"}))
        )
    );
    for cards in [
        vec![card("NVIDIA GeForce RTX 3060", None, Some((8, 6)))],
        vec![card("NVIDIA GeForce RTX 3060", Some("580.65"), None)],
    ] {
        assert_eq!(
            job_result(cards),
            (
                Some("strata_figures_unknown"),
                Some(serde_json::json!({"error_code": "strata_figures_unknown"}))
            )
        );
    }
}
