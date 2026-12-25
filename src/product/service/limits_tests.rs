//! The helpers the action methods were split into: each carries a rule, and each is checked on
//! its own here.
use super::actions::registered_artifact;
use super::runtime_actions::{
    forget_kept_install_markers, install_executable, managed_registration, remove_runtime_files,
    restore_previous_revision, revisions_after_install, take_kept_revision, validate_install_plan,
};
use super::*;
use crate::product::{
    ArchiveFormat, InstallPlan, InstallSource, ProductPlatform, RuntimeOwnership, RuntimeRevision,
};
use crate::testkit::TempDir;

// ---- the weights file of a registered model -----------------------------------------------

const CATALOG: &str = r#"
[settings]
model_dir = "/srv/models"

[[models]]
key = "relative"
file = "sub/relative.gguf"

[[models]]
key = "absolute"
file = "/elsewhere/absolute.gguf"

[[models]]
key = "no-file"
"#;

#[test]
fn a_relative_weights_file_is_under_the_model_directory() {
    assert_eq!(
        registered_artifact(CATALOG, "relative"),
        Some(PathBuf::from("/srv/models/sub/relative.gguf"))
    );
}

#[test]
fn an_absolute_weights_file_is_kept_as_it_is() {
    assert_eq!(
        registered_artifact(CATALOG, "absolute"),
        Some(PathBuf::from("/elsewhere/absolute.gguf"))
    );
}

#[test]
fn a_model_the_catalog_does_not_name_fully_has_no_weights_file() {
    assert_eq!(registered_artifact(CATALOG, "no-file"), None);
    assert_eq!(registered_artifact(CATALOG, "unknown"), None);
    assert_eq!(registered_artifact("not [ toml", "relative"), None);
    assert_eq!(
        registered_artifact("[[models]]\nkey = \"a\"\nfile = \"a.gguf\"\n", "a"),
        None,
        "without a model directory a relative file has no home"
    );
}

// ---- how the service stands to the supervisor --------------------------------------------

fn open_service(label: &str) -> (TempDir, ProductService) {
    let tmp = TempDir::new(label);
    let service = ProductService::open(
        ProductPaths::from_root(tmp.join("app")),
        "unused-control-binary".into(),
    )
    .unwrap();
    (tmp, service)
}

#[test]
fn the_link_to_a_supervisor_sets_ownership_and_lifecycle_permission_together() {
    let (_tmp, service) = open_service("limits-link");
    let cases = [
        (SupervisorLink::Owned, true, true),
        (
            SupervisorLink::Attached {
                lifecycle_allowed: false,
            },
            false,
            false,
        ),
        (
            SupervisorLink::Attached {
                lifecycle_allowed: true,
            },
            false,
            true,
        ),
    ];
    for (link, owns, lifecycle) in cases {
        service.update_ownership(link);
        let snapshot = service.snapshot();
        assert_eq!(snapshot.owns_supervisor, owns, "{link:?}");
        assert_eq!(snapshot.attached_lifecycle_allowed, lifecycle, "{link:?}");
    }
}

// ---- the revisions kept for a rollback ---------------------------------------------------

fn revision(version: &str, program: &Path) -> RuntimeRevision {
    RuntimeRevision {
        version: version.into(),
        program: program.to_owned(),
        runtime_dir: Some(PathBuf::from(format!("/runtimes/demo/{version}"))),
        source: Some(format!("source-{version}")),
        integrity: Some(format!("sha256:{version}")),
        label: None,
    }
}

fn registration(
    ownership: RuntimeOwnership,
    version: &str,
    program: &Path,
    previous: Vec<RuntimeRevision>,
) -> RuntimeRegistration {
    RuntimeRegistration {
        id: "demo".into(),
        backend: "llama-cpp".into(),
        label: "demo runtime".into(),
        version: version.into(),
        program: program.to_owned(),
        runtime_dir: Some(PathBuf::from(format!("/runtimes/demo/{version}"))),
        ownership,
        source: Some(format!("source-{version}")),
        integrity: Some(format!("sha256:{version}")),
        previous,
    }
}

fn versions(revisions: &[RuntimeRevision]) -> Vec<&str> {
    revisions
        .iter()
        .map(|revision| revision.version.as_str())
        .collect()
}

#[test]
fn a_managed_runtime_keeps_its_old_self_for_the_next_rollback() {
    let old = registration(
        RuntimeOwnership::Managed,
        "2.0",
        Path::new("/p/2"),
        vec![revision("1.0", Path::new("/p/1"))],
    );
    let kept = revisions_after_install(Some(&old));
    assert_eq!(versions(&kept), ["1.0", "2.0"]);
    assert_eq!(kept[1].program, Path::new("/p/2"));
    assert_eq!(kept[1].source.as_deref(), Some("source-2.0"));
    assert_eq!(kept[1].integrity.as_deref(), Some("sha256:2.0"));
}

#[test]
fn an_adopted_runtime_is_not_a_revision_to_return_to() {
    let adopted = registration(
        RuntimeOwnership::Adopted,
        "9.9",
        Path::new("/usr/bin/tool"),
        vec![revision("1.0", Path::new("/p/1"))],
    );
    assert_eq!(versions(&revisions_after_install(Some(&adopted))), ["1.0"]);
    assert!(revisions_after_install(None).is_empty());
}

#[test]
fn a_rollback_swaps_the_current_revision_with_the_newest_previous_one() {
    let tmp = TempDir::new("limits-rollback");
    let one = tmp.write("one", "x");
    let two = tmp.write("two", "x");
    let three = tmp.write("three", "x");
    let mut runtime = registration(
        RuntimeOwnership::Managed,
        "3.0",
        &three,
        vec![revision("1.0", &one), revision("2.0", &two)],
    );

    restore_previous_revision(&mut runtime).unwrap();

    assert_eq!(runtime.version, "2.0");
    assert_eq!(runtime.program, two);
    assert_eq!(runtime.source.as_deref(), Some("source-2.0"));
    assert_eq!(runtime.integrity.as_deref(), Some("sha256:2.0"));
    assert_eq!(versions(&runtime.previous), ["1.0", "3.0"]);
    assert_eq!(runtime.previous[1].program, three);
}

#[test]
fn a_rollback_refuses_what_it_cannot_restore() {
    let tmp = TempDir::new("limits-rollback-refused");
    let present = tmp.write("present", "x");

    let mut adopted = registration(RuntimeOwnership::Adopted, "2.0", &present, Vec::new());
    assert!(matches!(
        restore_previous_revision(&mut adopted),
        Err(ProductError::RuntimeNotManaged)
    ));

    let mut first = registration(RuntimeOwnership::Managed, "1.0", &present, Vec::new());
    assert!(matches!(
        restore_previous_revision(&mut first),
        Err(ProductError::NoPreviousRevision { .. })
    ));

    let mut gone = registration(
        RuntimeOwnership::Managed,
        "2.0",
        &present,
        vec![revision("1.0", Path::new("/no/such/program"))],
    );
    assert!(matches!(
        restore_previous_revision(&mut gone),
        Err(ProductError::PreviousProgramMissing { .. })
    ));
}

#[test]
fn an_install_of_the_kept_revision_returns_to_it_and_keeps_the_current_one() {
    // The "Update" after a roll back: the build the plan installs is the revision kept for the
    // roll back (same folder, program, version, digests), so it becomes current again.
    let tmp = TempDir::new("limits-kept-revision");
    let old = tmp.write("old", "x");
    let new = tmp.write("new", "x");
    let mut runtime = registration(
        RuntimeOwnership::Managed,
        "b11960",
        &old,
        vec![revision("b12359", &new)],
    );
    let mut wanted = registration(RuntimeOwnership::Managed, "b12359", &new, Vec::new());
    wanted.label = "llama.cpp cuda-13.5 (b12359)".into();
    wanted.runtime_dir = runtime.previous[0].runtime_dir.clone();
    wanted.integrity = runtime.previous[0].integrity.clone();

    assert!(take_kept_revision(&mut runtime, &wanted));
    assert_eq!(runtime.version, "b12359");
    assert_eq!(runtime.program, new);
    assert_eq!(runtime.label, "llama.cpp cuda-13.5 (b12359)");
    assert_eq!(versions(&runtime.previous), ["b11960"]);

    // Other digests, an adopted runtime or a program that is gone: not the kept build.
    let mut other = registration(
        RuntimeOwnership::Managed,
        "b11960",
        &old,
        vec![revision("b12359", &new)],
    );
    let mut changed = wanted.clone();
    changed.integrity = Some("sha256:other".into());
    assert!(!take_kept_revision(&mut other, &changed));
    assert_eq!(other.version, "b11960");
    let mut adopted = registration(
        RuntimeOwnership::Adopted,
        "b11960",
        &old,
        vec![revision("b12359", &new)],
    );
    assert!(!take_kept_revision(&mut adopted, &wanted));
    let mut gone = registration(
        RuntimeOwnership::Managed,
        "b11960",
        &old,
        vec![revision("b12359", Path::new("/no/such/program"))],
    );
    let mut gone_wanted = wanted.clone();
    gone_wanted.program = PathBuf::from("/no/such/program");
    gone_wanted.runtime_dir = gone.previous[0].runtime_dir.clone();
    assert!(!take_kept_revision(&mut gone, &gone_wanted));
}

// ---- the plan an install starts from -----------------------------------------------------

fn archive_plan() -> InstallPlan {
    InstallPlan {
        id: "demo".into(),
        backend: "llama-cpp".into(),
        label: "demo runtime".into(),
        version: "1.0".into(),
        platform: ProductPlatform::current(),
        architecture: std::env::consts::ARCH.into(),
        source: InstallSource::Archive {
            url: "https://downloads.example.invalid/demo.tar.gz".into(),
            sha256: "ab".repeat(32),
            format: ArchiveFormat::TarGz,
            executable: PathBuf::from("bin/tool"),
            required_files: Vec::new(),
            strip_components: 1,
        },
        validation_args: vec!["--version".into()],
        known_download_bytes: None,
        requirements: Vec::new(),
        build: None,
        variant: None,
    }
}

#[test]
fn a_plan_for_another_architecture_or_with_an_unsafe_id_does_not_validate() {
    validate_install_plan(&archive_plan()).unwrap();

    let other_architecture = InstallPlan {
        architecture: "not-this-host".into(),
        ..archive_plan()
    };
    assert!(matches!(
        validate_install_plan(&other_architecture),
        Err(ProductError::PlatformMismatch)
    ));

    for id in ["", "../escape", "a/b"] {
        let unsafe_id = InstallPlan {
            id: id.into(),
            ..archive_plan()
        };
        assert!(
            matches!(
                validate_install_plan(&unsafe_id),
                Err(ProductError::Identifier(_))
            ),
            "{id:?}"
        );
    }
}

#[test]
fn the_installed_program_is_the_executable_of_either_kind_of_source() {
    assert_eq!(install_executable(&archive_plan()), Path::new("bin/tool"));
    let python = InstallPlan {
        source: InstallSource::PythonEnvironment {
            python: PathBuf::from("/usr/bin/python3"),
            packages: vec!["demo==1.0".into()],
            executable: PathBuf::from("bin/python"),
            lock: crate::product::recipes::python_lock::test_reference(),
        },
        ..archive_plan()
    };
    assert_eq!(install_executable(&python), Path::new("bin/python"));
}

#[test]
fn a_managed_registration_records_where_the_files_came_from() {
    let root = Path::new("/runtimes/demo/1.0");
    let archive = managed_registration(&archive_plan(), root, Vec::new());
    assert_eq!(archive.ownership, RuntimeOwnership::Managed);
    assert_eq!(archive.program, root.join("bin/tool"));
    assert_eq!(archive.runtime_dir.as_deref(), Some(root));
    assert_eq!(
        archive.source.as_deref(),
        Some("https://downloads.example.invalid/demo.tar.gz")
    );
    assert_eq!(
        archive.integrity.as_deref(),
        Some(format!("sha256:{}", "ab".repeat(32)).as_str())
    );

    let python = InstallPlan {
        source: InstallSource::PythonEnvironment {
            python: PathBuf::from("/usr/bin/python3"),
            packages: vec!["demo==1.0".into(), "extra==2".into()],
            executable: PathBuf::from("bin/python"),
            lock: crate::product::recipes::python_lock::test_reference(),
        },
        ..archive_plan()
    };
    let registered = managed_registration(&python, root, vec![revision("0.9", Path::new("/p"))]);
    assert_eq!(
        registered.source.as_deref(),
        Some("PyPI: demo==1.0, extra==2")
    );
    assert_eq!(
        registered.integrity,
        Some(format!(
            "lock:sha256:{}",
            crate::product::recipes::python_lock::test_reference().sha256
        ))
    );
    assert_eq!(versions(&registered.previous), ["0.9"]);
}

// ---- removing the files of a runtime -----------------------------------------------------

#[test]
fn removing_the_files_takes_the_current_and_the_superseded_versions() {
    let tmp = TempDir::new("limits-remove-files");
    let root = tmp.join("runtimes");
    let current = root.join("demo/2.0");
    let superseded = root.join("demo/1.0");
    for directory in [&current, &superseded] {
        std::fs::create_dir_all(directory).unwrap();
        std::fs::write(directory.join("tool"), "x").unwrap();
    }
    let mut runtime = registration(RuntimeOwnership::Managed, "2.0", &current.join("tool"), {
        let mut old = revision("1.0", &superseded.join("tool"));
        old.runtime_dir = Some(superseded.clone());
        vec![old]
    });
    runtime.runtime_dir = Some(current.clone());

    let warnings = remove_runtime_files(&root, runtime);

    assert!(warnings.is_empty(), "{warnings:?}");
    assert!(!current.exists());
    assert!(!superseded.exists());
}

#[test]
fn a_superseded_version_that_cannot_be_removed_is_a_warning_not_a_failure() {
    let tmp = TempDir::new("limits-remove-warning");
    let root = tmp.join("runtimes");
    std::fs::create_dir_all(root.join("demo/2.0")).unwrap();
    let outside = tmp.join("elsewhere");
    std::fs::create_dir_all(&outside).unwrap();
    let mut old = revision("1.0", Path::new("/p/1"));
    old.runtime_dir = Some(outside.clone());
    let mut runtime = registration(
        RuntimeOwnership::Managed,
        "2.0",
        Path::new("/p/2"),
        vec![old],
    );
    runtime.runtime_dir = Some(root.join("demo/2.0"));

    let warnings = remove_runtime_files(&root, runtime);

    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(
        outside.exists(),
        "a directory outside the runtimes is never removed"
    );
}

/// A file a program holds open stays on Windows: the folder is said to be left, and carries the marker
/// that lets the same version be installed over it.
#[cfg(windows)]
#[test]
fn a_version_that_is_held_open_is_a_warning_and_can_be_installed_over() {
    use std::os::windows::fs::OpenOptionsExt;
    let tmp = TempDir::new("limits-remove-held");
    let root = tmp.join("runtimes");
    let current = root.join("demo/2.0");
    std::fs::create_dir_all(&current).unwrap();
    let tool = current.join("tool");
    std::fs::write(&tool, "x").unwrap();
    let held = std::fs::OpenOptions::new()
        .read(true)
        .share_mode(0)
        .open(&tool)
        .unwrap();
    let mut runtime = registration(RuntimeOwnership::Managed, "2.0", &tool, Vec::new());
    runtime.runtime_dir = Some(current.clone());

    let warnings = remove_runtime_files(&root, runtime);

    drop(held);
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(super::InstallMarker::read(&current).is_some_and(|marker| !marker.installer_running()));
}

#[test]
fn keeping_the_files_forgets_the_install_marker_of_each_kept_directory() {
    let tmp = TempDir::new("limits-markers");
    let current = tmp.join("demo/2.0");
    let superseded = tmp.join("demo/1.0");
    for directory in [&current, &superseded] {
        std::fs::create_dir_all(directory).unwrap();
        InstallMarker::current().write(directory).unwrap();
    }
    let mut old = revision("1.0", Path::new("/p/1"));
    old.runtime_dir = Some(superseded.clone());
    let mut runtime = registration(
        RuntimeOwnership::Managed,
        "2.0",
        Path::new("/p/2"),
        vec![old],
    );
    runtime.runtime_dir = Some(current.clone());

    let warnings = forget_kept_install_markers(&runtime);

    assert!(warnings.is_empty(), "{warnings:?}");
    assert!(InstallMarker::read(&current).is_none());
    assert!(InstallMarker::read(&superseded).is_none());
    assert!(current.is_dir() && superseded.is_dir(), "the files stay");
}

// ---- what the host reports ---------------------------------------------------------------

#[test]
fn each_nvidia_smi_row_is_a_card_and_a_missing_column_is_unknown() {
    let gpus = parse_gpu_rows("NVIDIA RTX, 32768, 570.1\nSecond card\n");
    assert_eq!(gpus.len(), 2);
    assert_eq!(gpus[0].name, "NVIDIA RTX");
    assert_eq!(gpus[0].memory_mib, Some(32_768));
    assert_eq!(gpus[0].driver.as_deref(), Some("570.1"));
    assert_eq!(gpus[1].name, "Second card");
    assert_eq!(gpus[1].memory_mib, None);
    assert_eq!(gpus[1].driver, None);
    assert!(parse_gpu_rows("").is_empty());
}

#[test]
fn a_tool_is_the_first_file_of_its_name_on_the_path() {
    let tmp = TempDir::new("limits-tools");
    let first = tmp.join("first");
    let second = tmp.join("second");
    std::fs::create_dir_all(&first).unwrap();
    std::fs::create_dir_all(&second).unwrap();
    std::fs::write(second.join("git"), "x").unwrap();
    std::fs::write(first.join("uv"), "x").unwrap();
    std::fs::write(second.join("uv"), "x").unwrap();
    let path = std::env::join_paths([&first, &second]).unwrap();

    // The order of the path is what is tested here, so the files carry no suffix on any target; the
    // suffix has its own test below.
    let tools = locate_tools_with(&path, "");

    let names: Vec<&str> = tools.iter().map(|tool| tool.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "nvidia-smi",
            "python3",
            "python",
            "uv",
            "git",
            "cmake",
            "ninja"
        ]
    );
    let path_of = |name: &str| {
        tools
            .iter()
            .find(|tool| tool.name == name)
            .and_then(|tool| tool.path.clone())
    };
    assert_eq!(path_of("uv"), Some(first.join("uv")));
    assert_eq!(path_of("git"), Some(second.join("git")));
    assert_eq!(path_of("cmake"), None);
}

#[test]
fn a_program_is_found_by_its_executable_suffix_which_is_how_windows_names_nvidia_smi() {
    let tmp = TempDir::new("limits-tools-suffix");
    std::fs::write(tmp.join("nvidia-smi.exe"), "x").unwrap();
    std::fs::write(tmp.join("python3"), "x").unwrap();
    let path = std::env::join_paths([tmp.path()]).unwrap();
    let path_of = |tools: &[ToolAvailability], name: &str| {
        tools
            .iter()
            .find(|tool| tool.name == name)
            .and_then(|tool| tool.path.clone())
    };

    let windows = locate_tools_with(&path, ".exe");
    assert_eq!(
        path_of(&windows, "nvidia-smi"),
        Some(tmp.join("nvidia-smi.exe"))
    );
    // A file without the suffix is no program there: python3 is not python3.exe.
    assert_eq!(path_of(&windows, "python3"), None);

    let unix = locate_tools_with(&path, "");
    assert_eq!(path_of(&unix, "nvidia-smi"), None);
    assert_eq!(path_of(&unix, "python3"), Some(tmp.join("python3")));
}

#[test]
fn a_rollback_shows_the_name_of_the_build_it_returns_to() {
    // The Engines row read "0.1.59 (cuda13)" over version 0.1.57 after a roll back: the revision
    // kept no name. It keeps it now; a revision from an older state file keeps the current name.
    let tmp = TempDir::new("limits-rollback-label");
    let old = tmp.write("old", "x");
    let new = tmp.write("new", "x");
    let mut kept = revision("0.1.57", &old);
    kept.label = Some("Strata 0.1.57 (cuda13)".into());
    let mut runtime = registration(RuntimeOwnership::Managed, "0.1.59", &new, vec![kept]);
    runtime.label = "Strata 0.1.59 (cuda13)".into();

    restore_previous_revision(&mut runtime).unwrap();
    assert_eq!(runtime.label, "Strata 0.1.57 (cuda13)");
    assert_eq!(
        runtime.previous[0].label.as_deref(),
        Some("Strata 0.1.59 (cuda13)")
    );

    restore_previous_revision(&mut runtime).unwrap();
    assert_eq!(runtime.label, "Strata 0.1.59 (cuda13)");

    let mut unnamed = registration(
        RuntimeOwnership::Managed,
        "2.0",
        &new,
        vec![revision("1.0", &old)],
    );
    restore_previous_revision(&mut unnamed).unwrap();
    assert_eq!(unnamed.label, "demo runtime");
}
