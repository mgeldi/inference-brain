//! The cache directory in a per-user default location (`/tmp/inference-brain-<uid>/...`): created
//! private, and refused instead of used when someone else prepared it. The locations are
//! injected (`platform::paths::use_roots`), so nothing is made below the real `/tmp`.
use super::*;
use crate::platform::fs::UserDirError;
use crate::platform::paths::use_roots;
use crate::testkit::TempDir;
use std::os::unix::fs::{MetadataExt, symlink};

fn mode_of(path: &Path) -> u32 {
    fs::symlink_metadata(path).unwrap().mode() & 0o7777
}

fn directory_with_mode(path: &Path, mode: u32) {
    fs::create_dir(path).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
}

fn refused(result: Result<(), CacheError>, named: &Path) {
    let error = result.unwrap_err();
    assert!(
        matches!(
            &error,
            CacheError::Directory(DirectoryError::UserDirectory(_))
        ),
        "{error}"
    );
    assert!(
        error.to_string().contains(&named.display().to_string()),
        "{error}"
    );
}

fn settings_in(dir: &Path) -> PromptCacheSettings {
    PromptCacheSettings {
        enabled: true,
        dir: dir.to_path_buf(),
        timeout: Duration::from_secs(2),
        max_entries: 1,
        max_bytes: 1024,
    }
}

#[test]
fn a_default_cache_directory_is_created_private_together_with_its_user_root() {
    let temp = TempDir::new("cache-default");
    let root = temp.join("inference-brain-1000");
    let dir = root.join("slot-cache");
    let _roots = use_roots(vec![root.clone()]);

    private_directory(&dir, DirectoryMode::Private).unwrap();

    assert_eq!((mode_of(&root), mode_of(&dir)), (0o700, 0o700));
}

#[test]
fn a_user_root_open_to_others_is_refused_and_nothing_is_made_in_it() {
    let temp = TempDir::new("cache-default-exposed");
    let root = temp.join("inference-brain-1000");
    directory_with_mode(&root, 0o777);
    let _roots = use_roots(vec![root.clone()]);

    refused(
        private_directory(&root.join("slot-cache"), DirectoryMode::Private),
        &root,
    );

    assert!(!root.join("slot-cache").exists());
    assert_eq!(mode_of(&root), 0o777, "a refused root is not repaired");
}

#[test]
fn a_user_root_that_is_a_link_is_refused_and_never_followed() {
    let temp = TempDir::new("cache-default-link");
    let elsewhere = temp.join("elsewhere");
    directory_with_mode(&elsewhere, 0o700);
    let root = temp.join("inference-brain-1000");
    symlink(&elsewhere, &root).unwrap();
    let _roots = use_roots(vec![root.clone()]);

    refused(
        private_directory(&root.join("slot-cache"), DirectoryMode::Private),
        &root,
    );

    assert!(!elsewhere.join("slot-cache").exists());
}

#[test]
fn a_user_root_owned_by_another_user_is_refused() {
    // `/` belongs to root: standing in for a root a stranger created first.
    let stranger = Path::new("/");
    if fs::symlink_metadata(stranger).unwrap().uid() == crate::platform::fs::effective_uid() {
        crate::testkit::skip("`/` is owned by the user this test runs as");
        return;
    }
    let _roots = use_roots(vec![stranger.to_path_buf()]);

    let result = private_directory(stranger, DirectoryMode::Private);

    assert!(
        matches!(
            result,
            Err(CacheError::Directory(DirectoryError::UserDirectory(
                UserDirError::Foreign { .. }
            )))
        ),
        "{result:?}"
    );
}

#[test]
fn a_default_cache_directory_with_group_bits_is_refused_not_chmodded() {
    let temp = TempDir::new("cache-default-leaf");
    let root = temp.join("inference-brain-1000");
    let dir = root.join("slot-cache");
    directory_with_mode(&root, 0o700);
    directory_with_mode(&dir, 0o750);
    let _roots = use_roots(vec![root]);

    refused(private_directory(&dir, DirectoryMode::Private), &dir);

    assert_eq!(mode_of(&dir), 0o750);
}

#[test]
fn every_way_into_the_cache_directory_refuses_a_squatted_default() {
    let temp = TempDir::new("cache-default-entries");
    let root = temp.join("inference-brain-1000");
    let dir = root.join("slot-cache");
    directory_with_mode(&root, 0o770);
    let _roots = use_roots(vec![root.clone()]);

    refused(maintain(&settings_in(&dir), DirectoryMode::Private), &root);
    refused(validate_archive_directory(&dir), &root);
    refused(
        conversation_directory(&dir, DirectoryMode::ArchivePrivate),
        &root,
    );

    assert!(!dir.exists());
}

#[test]
fn a_directory_the_operator_named_keeps_the_older_rule_of_a_chmod_and_no_refusal() {
    let temp = TempDir::new("cache-explicit");
    let root = temp.join("inference-brain-1000");
    let explicit = temp.join("operator-cache");
    directory_with_mode(&explicit, 0o755);
    let _roots = use_roots(vec![root.clone()]);

    private_directory(&explicit, DirectoryMode::Private).unwrap();

    assert_eq!(mode_of(&explicit), 0o700);
    assert!(!root.exists(), "an explicit directory creates no user root");
}

#[test]
fn a_refused_default_names_the_way_out() {
    let temp = TempDir::new("cache-default-way-out");
    let root = temp.join("inference-brain-1000");
    directory_with_mode(&root, 0o777);
    let _roots = use_roots(vec![root.clone()]);

    let error = private_directory(&root.join("slot-cache"), DirectoryMode::Private).unwrap_err();

    let text = error.to_string();
    assert!(text.contains(&root.display().to_string()), "{text}");
    for way_out in ["prompt_cache_dir", "prompt_cache_stage_dir"] {
        assert!(text.contains(way_out), "{text}");
    }
}
