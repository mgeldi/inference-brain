//! `storage`: atomic replacement, private directories, JSON state files and the guard around
//! deleting managed runtime trees.

use super::storage::{
    read_json_or, read_or_empty, remove_managed_tree, write_json_atomic, write_private,
};
use crate::testkit::{PATIENCE, TempDir, entry_names};
use serde::{Deserialize, Serialize};
use std::path::Path;

#[cfg(unix)]
fn mode_of(path: &Path) -> u32 {
    use std::os::unix::fs::PermissionsExt;
    std::fs::metadata(path).unwrap().permissions().mode() & 0o7777
}

// ---- write_private -----------------------------------------------------------------------

#[test]
fn write_atomic_replaces_the_content_and_leaves_no_temporary_file() {
    let tmp = TempDir::new("product-storage-replace");
    let target = tmp.join("catalog.toml");

    write_private(&target, b"old content").unwrap();
    write_private(&target, b"new content").unwrap();

    assert_eq!(std::fs::read(&target).unwrap(), b"new content");
    assert_eq!(entry_names(tmp.path()), ["catalog.toml"]);
}

#[test]
fn storage_write_keeps_old_content_when_interrupted() {
    // A directory at the target makes the final rename fail after the temporary file is fully
    // written, the point at which a crash would also leave the target as it was.
    let tmp = TempDir::new("product-storage-interrupted");
    let target = tmp.join("catalog.toml");
    tmp.write("catalog.toml/keep.txt", b"previous");

    let error = write_private(&target, b"replacement")
        .unwrap_err()
        .to_string();

    assert!(error.contains("atomically"), "{error}");
    assert_eq!(std::fs::read(target.join("keep.txt")).unwrap(), b"previous");
    assert_eq!(
        entry_names(tmp.path()),
        ["catalog.toml"],
        "the temporary file was left behind"
    );
}

#[test]
#[cfg_attr(
    windows,
    ignore = "Windows: replacing a file that a reader holds open is refused with Access denied (MoveFileExW); a possible product gap for the native Windows run (M5)"
)]
fn readers_see_the_old_or_the_new_content_never_a_mixture() {
    let tmp = TempDir::new("product-storage-readers");
    let target = tmp.join("state.bin");
    let (old, new) = (vec![b'a'; 512 * 1024], vec![b'b'; 768 * 1024]);
    write_private(&target, &old).unwrap();
    let (writer_target, writer_old, writer_new) = (target.clone(), old.clone(), new.clone());
    let writer = std::thread::spawn(move || {
        for round in 0..60 {
            let bytes = if round % 2 == 0 {
                &writer_new
            } else {
                &writer_old
            };
            write_private(&writer_target, bytes).unwrap();
        }
    });

    let deadline = std::time::Instant::now() + PATIENCE;
    while !writer.is_finished() && std::time::Instant::now() < deadline {
        let seen = std::fs::read(&target).unwrap();
        assert!(
            seen == old || seen == new,
            "a partial write was visible ({} bytes)",
            seen.len()
        );
    }
    writer.join().unwrap();
}

#[test]
fn write_atomic_refuses_a_path_without_a_parent() {
    let error = write_private(Path::new(""), b"x").unwrap_err().to_string();
    assert!(error.contains("no parent directory"), "{error}");
}

#[cfg(unix)]
#[test]
fn storage_creates_private_directories() {
    let tmp = TempDir::new("product-storage-private");
    let target = tmp.join("a/b/state.json");

    write_private(&target, b"{}").unwrap();

    assert_eq!(mode_of(&tmp.join("a")), 0o700);
    assert_eq!(mode_of(&tmp.join("a/b")), 0o700);
    assert_eq!(mode_of(&target), 0o600);
}

// ---- ensure_private_layout --------------------------------------------------------------

#[cfg(unix)]
mod layout {
    use super::mode_of;
    use crate::product::ProductPaths;
    use crate::product::storage::ensure_private_layout;
    use crate::testkit::{TempDir, entry_names};

    #[test]
    fn the_product_layout_is_owner_only_and_a_wider_directory_is_tightened() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = TempDir::new("product-layout");
        let paths = ProductPaths::from_root(tmp.join("app"));
        std::fs::create_dir_all(&paths.logs).unwrap();
        std::fs::set_permissions(&paths.logs, std::fs::Permissions::from_mode(0o755)).unwrap();

        ensure_private_layout(&paths).unwrap();
        ensure_private_layout(&paths).unwrap();

        for directory in [
            &paths.root,
            &paths.runtimes,
            &paths.models,
            &paths.staging,
            &paths.logs,
        ] {
            assert_eq!(mode_of(directory), 0o700, "{}", directory.display());
        }
    }

    #[test]
    fn the_product_layout_refuses_a_symlinked_directory() {
        let tmp = TempDir::new("product-layout-link");
        let elsewhere = tmp.join("elsewhere");
        std::fs::create_dir(&elsewhere).unwrap();
        std::fs::create_dir(tmp.join("app")).unwrap();
        let paths = ProductPaths::from_root(tmp.join("app"));
        std::os::unix::fs::symlink(&elsewhere, &paths.runtimes).unwrap();

        let error = ensure_private_layout(&paths).unwrap_err().to_string();

        assert!(error.contains("private directory"), "{error}");
        assert!(entry_names(&elsewhere).is_empty());
    }
}

// ---- state files ------------------------------------------------------------------------

#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
struct State {
    runtimes: Vec<String>,
    autostart_enabled: bool,
}

#[test]
fn state_round_trips() {
    let tmp = TempDir::new("product-state");
    let path = tmp.join("product-state.json");
    let state = State {
        runtimes: vec!["llama-cpp".into(), "vllm".into()],
        autostart_enabled: true,
    };

    write_json_atomic(&path, &state).unwrap();

    assert_eq!(read_json_or::<State>(&path).unwrap(), state);
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.ends_with("}\n"), "one trailing newline: {text:?}");
    assert!(text.contains("\n  \"runtimes\""), "pretty-printed: {text}");

    write_json_atomic(&path, &State::default()).unwrap();
    assert_eq!(read_json_or::<State>(&path).unwrap(), State::default());
}

#[test]
fn a_missing_state_file_reads_as_the_default() {
    let tmp = TempDir::new("product-state-missing");

    assert_eq!(
        read_json_or::<State>(&tmp.join("absent.json")).unwrap(),
        State::default()
    );
    assert_eq!(read_or_empty(&tmp.join("absent.toml")).unwrap(), "");
}

#[test]
fn corrupt_state_is_reported_not_overwritten() {
    let tmp = TempDir::new("product-state-corrupt");
    for (name, content) in [
        ("truncated", &b"{\"runtimes\": [\"llama-cpp\""[..]),
        ("empty", &b""[..]),
        ("wrong type", &b"{\"runtimes\": 5}"[..]),
        ("binary", &b"\xff\xfe\x00"[..]),
    ] {
        let path = tmp.write(format!("{name}.json"), content);

        let error = read_json_or::<State>(&path).unwrap_err().to_string();

        assert!(
            error.starts_with(&format!("parse {}", path.display())),
            "{name}: {error}"
        );
        assert_eq!(
            std::fs::read(&path).unwrap(),
            content,
            "{name}: the file was modified"
        );
    }
}

#[test]
fn an_unreadable_state_path_is_an_error_not_an_empty_state() {
    let tmp = TempDir::new("product-state-unreadable");
    let directory = tmp.join("is-a-directory");
    std::fs::create_dir(&directory).unwrap();

    assert!(
        read_json_or::<State>(&directory)
            .unwrap_err()
            .to_string()
            .starts_with("read ")
    );
    assert!(
        read_or_empty(&directory)
            .unwrap_err()
            .to_string()
            .starts_with("read ")
    );
}

// ---- remove_managed_tree ----------------------------------------------------------------

struct Managed {
    tmp: TempDir,
}

impl Managed {
    fn new() -> Self {
        let tmp = TempDir::new("product-managed");
        tmp.write("runtimes/llama-cpp/b1/bin/tool", b"x");
        tmp.write("runtimes/llama-cpp/b1/lib/libx.so", b"x");
        tmp.write("outside/precious.txt", b"keep me");
        Self { tmp }
    }

    fn root(&self) -> std::path::PathBuf {
        self.tmp.join("runtimes")
    }

    fn assert_outside_intact(&self) {
        assert_eq!(
            std::fs::read(self.tmp.join("outside/precious.txt")).unwrap(),
            b"keep me"
        );
    }
}

#[test]
fn a_managed_tree_below_the_root_is_removed_whole() {
    let managed = Managed::new();

    remove_managed_tree(&managed.root(), &managed.root().join("llama-cpp/b1")).unwrap();

    assert!(!managed.root().join("llama-cpp/b1").exists());
    assert!(
        managed.root().join("llama-cpp").is_dir(),
        "only the targeted tree goes"
    );
    managed.assert_outside_intact();
}

#[test]
fn the_root_itself_and_paths_outside_it_are_never_removed() {
    let managed = Managed::new();
    let escape = managed.root().join("llama-cpp/../../outside");
    for target in [managed.root(), managed.tmp.join("outside"), escape] {
        let error = remove_managed_tree(&managed.root(), &target)
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("outside the managed runtime directory"),
            "{error}"
        );
    }

    assert!(managed.root().join("llama-cpp/b1/bin/tool").is_file());
    managed.assert_outside_intact();
}

#[cfg(unix)]
#[test]
fn a_symlink_that_leaves_the_root_does_not_carry_the_removal_with_it() {
    let managed = Managed::new();
    let link = managed.root().join("llama-cpp/escape");
    std::os::unix::fs::symlink(managed.tmp.join("outside"), &link).unwrap();

    let error = remove_managed_tree(&managed.root(), &link)
        .unwrap_err()
        .to_string();

    assert!(
        error.contains("outside the managed runtime directory"),
        "{error}"
    );
    managed.assert_outside_intact();
}

#[test]
fn removing_a_missing_managed_path_is_an_error() {
    let managed = Managed::new();

    let error = remove_managed_tree(&managed.root(), &managed.root().join("llama-cpp/b2"))
        .unwrap_err()
        .to_string();

    assert!(error.contains("resolve managed path"), "{error}");
}

// ---- sweep_abandoned_stages --------------------------------------------------------------

#[test]
fn the_staging_of_a_job_whose_process_ended_is_removed_and_nothing_else() {
    let temp = TempDir::new("storage-sweep");
    let staging = temp.join("staging");
    // The process of this id has ended: the test names it, since whether the system still lists a
    // process is `platform::process`'s question (`try_birth`), tested there.
    let ended = "4000000000";
    let own = std::process::id();
    let gone = [
        format!("llama-cpp-b11960-b11960-1731400000000-{ended}-3"),
        format!("gguf-py-3cf0325-1731400000000-{ended}-4"),
    ];
    let kept = [
        format!("llama-cpp-b11960-b11960-1731400000000-{own}-5"),
        "unsloth".to_owned(),
        format!("1731400000000-{ended}-6"),
    ];
    for name in gone.iter().chain(&kept) {
        std::fs::create_dir_all(staging.join(name).join("part")).unwrap();
    }
    std::fs::write(staging.join("unsloth/part/model.gguf.part"), b"resumable").unwrap();

    super::storage::sweep_stages_of_ended(&staging, |pid| {
        pid == crate::units::Pid::from(4_000_000_000)
    });

    let mut left = entry_names(&staging);
    left.sort();
    let mut expected = kept.to_vec();
    expected.sort();
    assert_eq!(left, expected, "only the stages of the ended process go");
}
