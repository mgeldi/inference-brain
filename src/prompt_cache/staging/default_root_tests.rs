//! The staging root in a per-user default location (`/tmp/inference-brain-<uid>/cache-staging`):
//! created link by link and private, refused when someone else prepared it. The locations are
//! injected (`platform::paths::use_roots`), so nothing is made below the real `/tmp`.

use super::*;
use crate::platform::paths::use_roots;
use crate::prompt_cache::{DirectoryError, prepare, trust_stage_filesystems};
use crate::testkit::TempDir;
use crate::units::Port;
use std::os::unix::fs::{MetadataExt, symlink};

fn launch_with_durable(durable: PathBuf) -> CacheLaunch {
    let command = crate::launch::LaunchCommand {
        program: "/nonexistent/python".into(),
        args: vec![],
        env: vec![],
        model_key: "parent".into(),
        port: Port::from(0),
        backend: BackendKind::Strata,
        backend_label: "strata".into(),
    };
    prepare(
        crate::config::PromptCacheSettings {
            enabled: true,
            dir: durable,
            timeout: Duration::from_secs(2),
            max_entries: 1,
            max_bytes: 16 * GIB,
        },
        &crate::testkit::plan_of(&command),
    )
}

fn mode_of(path: &Path) -> u32 {
    fs::symlink_metadata(path).unwrap().mode() & 0o7777
}

#[test]
fn a_default_staging_root_is_made_private_below_a_private_user_root() {
    let temp = TempDir::new("stage-default");
    let user_root = temp.join("inference-brain-1000");
    let stage_root = user_root.join("cache-staging");
    trust_stage_filesystems(&stage_root);
    let _roots = use_roots(vec![user_root.clone()]);
    let launch = launch_with_durable(temp.join("durable"));

    let stage = create_stage_directory(&launch, &stage_root).unwrap();

    assert_eq!(stage.parent(), Some(stage_root.as_path()));
    for path in [&user_root, &stage_root, &stage] {
        assert_eq!(mode_of(path), 0o700, "{}", path.display());
    }
}

#[test]
fn a_user_root_open_to_others_gets_no_stage_directory() {
    let temp = TempDir::new("stage-default-exposed");
    let user_root = temp.join("inference-brain-1000");
    fs::create_dir(&user_root).unwrap();
    fs::set_permissions(&user_root, fs::Permissions::from_mode(0o777)).unwrap();
    let stage_root = user_root.join("cache-staging");
    trust_stage_filesystems(&stage_root);
    let _roots = use_roots(vec![user_root.clone()]);
    let launch = launch_with_durable(temp.join("durable"));

    let error = create_stage_directory(&launch, &stage_root).unwrap_err();

    assert!(
        matches!(
            &error,
            CacheError::Directory(DirectoryError::UserDirectory(_))
        ),
        "{error}"
    );
    assert!(error.to_string().contains(&user_root.display().to_string()));
    assert!(!stage_root.exists(), "nothing is made in a squatted root");
    assert_eq!(mode_of(&user_root), 0o777);
}

#[test]
fn a_user_root_that_is_a_link_is_never_followed_for_staging() {
    let temp = TempDir::new("stage-default-link");
    let elsewhere = temp.join("elsewhere");
    fs::create_dir(&elsewhere).unwrap();
    fs::set_permissions(&elsewhere, fs::Permissions::from_mode(0o700)).unwrap();
    let user_root = temp.join("inference-brain-1000");
    symlink(&elsewhere, &user_root).unwrap();
    let stage_root = user_root.join("cache-staging");
    trust_stage_filesystems(&stage_root);
    let _roots = use_roots(vec![user_root]);
    let launch = launch_with_durable(temp.join("durable"));

    let error = create_stage_directory(&launch, &stage_root).unwrap_err();

    assert!(
        matches!(
            &error,
            CacheError::Directory(DirectoryError::UserDirectory(_))
        ),
        "{error}"
    );
    assert!(!elsewhere.join("cache-staging").exists());
}
