//! The read-only look for installs of other programs: synthetic trees only, and the promises of
//! `desktop::scan` that make it safe to point at a real home directory.
//!
//! Every test builds a fake install tree under a [`TempDir`] and hands the scanner the roots of
//! that tree: the real home directory is never scanned here, because the roots are parameters
//! ([`ScanRoots`]). The promises pinned: it finds an LM Studio layout and a Hugging Face cache, it
//! reads nothing outside the roots it was given, a link out of a root is ignored, a root that is
//! not there is not an error, and the tree is left exactly as it was found. The roots themselves
//! are resolved by `platform::paths`, which is where the literals that name them live:
//! `windows_roots_resolve_through_the_platform_paths_module` checks that layout's shapes on any
//! host, and `the_vendor_roots_are_built_below_the_home_of_the_layout` the XDG ones and the `PATH`
//! directories, each from an injected environment and never from the real one.

use super::scan::{FoundInstall, InstallKind, ScanRoots, scan};
use crate::platform::fs::canonical_path;
use crate::platform::paths::{ConfigLayout, InstallRoots, install_roots_in};
use crate::testkit::{TempDir, environment};
use std::path::{Path, PathBuf};

/// The size of every model file of the fixture: two of them, so a count and a sum differ.
const SMALL: usize = 512;
const LARGE: usize = 1024;

/// The synthetic tree, its roots, and the decoy of the same shapes outside every root.
struct Tree {
    temp: TempDir,
    roots: ScanRoots,
    /// A tree with model folders, a hub cache and a `llama-server`, in none of the roots.
    decoy: PathBuf,
    /// The models folder of the LM Studio layout.
    models: PathBuf,
    /// The hub cache of the layout.
    hub: PathBuf,
}

impl Tree {
    /// The tree under a temporary directory named `label`.
    fn new(label: &str) -> Self {
        let temp = TempDir::new(label);
        let lm_studio = "home/.lmstudio";
        let hub = "home/.cache/huggingface/hub";
        // Two models and a README of an invented public repository.
        temp.write(
            format!("{lm_studio}/models/beech-test/slate-7b/slate-7b-Q4_K_M.gguf"),
            vec![b'g'; LARGE],
        );
        temp.write(
            format!("{lm_studio}/models/beech-test/slate-7b/slate-7b-IQ2_XXS.gguf"),
            vec![b'g'; SMALL],
        );
        temp.write(
            format!("{lm_studio}/models/beech-test/slate-7b/README.md"),
            vec![b'r'; 64],
        );
        // Its runtimes: one build with its program, one with the program below `bin`.
        temp.write(
            format!("{lm_studio}/server-builds/b1/llama-server"),
            vec![b'e'; 32],
        );
        temp.write(
            format!("{lm_studio}/server-builds/b1/build-info.txt"),
            vec![b'i'; 8],
        );
        temp.write(
            format!("{lm_studio}/extensions/llama/b2/bin/llama-server"),
            vec![b'e'; 32],
        );
        // One repository in the hub cache, and one with no GGUF file.
        temp.write(
            format!("{hub}/models--beech-test--slate-7b/snapshots/abc123/slate-7b-Q4_K_M.gguf"),
            vec![b'g'; SMALL],
        );
        temp.write(
            format!("{hub}/models--beech-test--slate-7b/refs/main"),
            vec![b'r'; 40],
        );
        temp.write(
            format!("{hub}/models--beech-test--no-gguf/snapshots/abc123/config.json"),
            vec![b'j'; 40],
        );
        // A `llama-server` on the path, beside a program that is not one.
        temp.write("bin/llama-server", vec![b'e'; 32]);
        temp.write("bin/python3", vec![b'e'; 32]);
        // The decoy: the same shapes, in no root.
        temp.write(
            "decoy/models/beech-test/deep/deep-7b-Q4_K_M.gguf",
            vec![b'g'; LARGE],
        );
        temp.write(
            "decoy/hub/models--beech-test--deep/snapshots/abc123/deep-Q4_K_M.gguf",
            vec![b'g'; LARGE],
        );
        temp.write("decoy/bin/llama-server", vec![b'e'; 32]);
        Self {
            models: under(temp.path(), &format!("{lm_studio}/models")),
            hub: under(temp.path(), hub),
            decoy: temp.join("decoy"),
            roots: ScanRoots {
                lm_studio_models: vec![under(temp.path(), &format!("{lm_studio}/models"))],
                lm_studio_runtimes: vec![
                    under(temp.path(), &format!("{lm_studio}/server-builds")),
                    under(temp.path(), &format!("{lm_studio}/extensions/llama")),
                ],
                huggingface_hub: vec![under(temp.path(), hub)],
                path_dirs: vec![temp.join("bin")],
            },
            temp,
        }
    }

    /// Every root the scan was given, as the operating system names it after its own links.
    fn allowed(&self) -> Vec<PathBuf> {
        self.roots
            .lm_studio_models
            .iter()
            .chain(&self.roots.lm_studio_runtimes)
            .chain(&self.roots.huggingface_hub)
            .chain(&self.roots.path_dirs)
            .filter_map(|root| canonical_path(root).ok())
            .collect()
    }
}

/// The one finding of `kind`, with the whole answer in the message when there is not exactly one.
fn only(found: &[FoundInstall], kind: InstallKind) -> FoundInstall {
    let matches: Vec<&FoundInstall> = found.iter().filter(|f| f.kind == kind).collect();
    assert_eq!(
        matches.len(),
        1,
        "expected exactly one {kind} finding, got {matches:?} of {found:?}"
    );
    (*matches[0]).clone()
}

/// The findings of `kind`, in the order the scan answered them.
fn of(found: &[FoundInstall], kind: InstallKind) -> Vec<FoundInstall> {
    found.iter().filter(|f| f.kind == kind).cloned().collect()
}

#[test]
fn finds_a_synthetic_lm_studio_layout_and_a_hf_cache() {
    let tree = Tree::new("desktop-scan-finds");
    let outcome = scan(&tree.roots);

    let models = only(&outcome.installs, InstallKind::LmStudioModels);
    assert_eq!(models.path, tree.models);
    assert_eq!(
        models.model_count, 2,
        "two GGUF files, and the README is not one"
    );
    assert_eq!(models.bytes, u64::try_from(LARGE + SMALL).unwrap());

    let hub = only(&outcome.installs, InstallKind::HuggingFaceCache);
    assert_eq!(hub.path, tree.hub.join("models--beech-test--slate-7b"));
    assert_eq!(hub.model_count, 1);
    assert_eq!(hub.bytes, u64::try_from(SMALL).unwrap());

    let builds = of(&outcome.installs, InstallKind::LmStudioRuntime);
    assert_eq!(
        paths_of(&builds),
        vec![
            under(tree.temp.path(), "home/.lmstudio/extensions/llama/b2"),
            under(tree.temp.path(), "home/.lmstudio/server-builds/b1")
        ],
        "one finding per build that has a program, in the scan's one order: {builds:?}"
    );
    for build in &builds {
        assert_eq!(build.model_count, 0, "a runtime has no model of its own");
        assert_eq!(build.bytes, 0, "and nothing to adopt beside the program");
    }

    let server = only(&outcome.installs, InstallKind::LlamaServerPath);
    assert_eq!(server.path, under(tree.temp.path(), "bin/llama-server"));

    for found in &outcome.installs {
        assert_eq!(
            found.engine_hint,
            Some(crate::backend_kind::BackendKind::LlamaCpp)
        );
    }
    assert_eq!(outcome.installs.len(), 5, "{:?}", outcome.installs);
}

#[test]
fn reads_nothing_outside_the_known_roots() {
    let tree = Tree::new("desktop-scan-roots");
    let outcome = scan(&tree.roots);
    let allowed = tree.allowed();

    // The whole audit: every path the scan asked about is inside a root it was given.
    for read in &outcome.reads {
        assert!(
            allowed.iter().any(|root| read.starts_with(root)),
            "the scan read {}, which is below none of {allowed:?}",
            read.display()
        );
    }
    assert!(
        !outcome
            .reads
            .iter()
            .any(|read| read.starts_with(&tree.decoy)),
        "the scan read the decoy tree: {:?}",
        outcome.reads
    );
    assert!(
        outcome
            .installs
            .iter()
            .all(|f| !f.path.starts_with(&tree.decoy)),
        "the scan found the decoy tree: {:?}",
        outcome.installs
    );
    assert!(outcome.reads.len() > 4, "the audit lists the reads it made");
}

#[cfg(unix)]
#[test]
fn a_symlink_leaving_a_root_is_ignored() {
    let tree = Tree::new("desktop-scan-symlink");
    let outside = tree.temp.join("outside");
    std::fs::create_dir_all(&outside).unwrap();
    std::fs::write(outside.join("leaked-7b-Q4_K_M.gguf"), vec![b'g'; 4096]).unwrap();
    std::fs::write(outside.join("deep-7b-Q4_K_M.gguf"), vec![b'g'; 4096]).unwrap();
    let models = tree.temp.join("home/.lmstudio/models");
    std::os::unix::fs::symlink(
        outside.join("leaked-7b-Q4_K_M.gguf"),
        models.join("leaked-7b-Q4_K_M.gguf"),
    )
    .unwrap();
    std::os::unix::fs::symlink(&outside, models.join("tree")).unwrap();

    let outcome = scan(&tree.roots);
    let models = only(&outcome.installs, InstallKind::LmStudioModels);
    assert_eq!(
        models.model_count, 2,
        "the two real files, and neither link that leaves the root"
    );
    assert_eq!(models.bytes, u64::try_from(LARGE + SMALL).unwrap());
    assert!(
        !outcome.reads.iter().any(|read| read.starts_with(&outside)),
        "the scan read through a link out of the root: {:?}",
        outcome.reads
    );
}

#[cfg(unix)]
#[test]
fn an_in_root_link_is_followed_once() {
    // A Hugging Face snapshot is links into `../blobs`: that is what makes the files of a
    // repository there countable at all, and the blob below it must not count twice.
    let temp = TempDir::new("desktop-scan-inroot-link");
    let repo = temp.join("hub/models--beech-test--linked");
    std::fs::create_dir_all(repo.join("blobs")).unwrap();
    std::fs::create_dir_all(repo.join("snapshots/abc123")).unwrap();
    std::fs::write(repo.join("blobs/sha256-0001"), vec![b'g'; SMALL]).unwrap();
    std::os::unix::fs::symlink(
        "../../blobs/sha256-0001",
        repo.join("snapshots/abc123/linked-7b-Q4_K_M.gguf"),
    )
    .unwrap();
    let roots = ScanRoots {
        huggingface_hub: vec![temp.join("hub")],
        ..ScanRoots::default()
    };

    let outcome = scan(&roots);
    let hub = only(&outcome.installs, InstallKind::HuggingFaceCache);
    assert_eq!(hub.path, repo);
    assert_eq!(
        hub.model_count, 1,
        "the snapshot entry counts, the blob by its name does not"
    );
    assert_eq!(hub.bytes, u64::try_from(SMALL).unwrap());
}

#[test]
fn missing_roots_are_not_errors() {
    let temp = TempDir::new("desktop-scan-missing");
    std::fs::create_dir_all(temp.path()).unwrap();
    temp.write("afile", vec![b'f'; 8]);
    let roots = ScanRoots {
        lm_studio_models: vec![temp.join("nowhere/models"), temp.join("afile")],
        lm_studio_runtimes: vec![temp.join("nowhere/server-builds")],
        huggingface_hub: vec![temp.join("nowhere/hub")],
        path_dirs: vec![temp.join("nowhere/bin")],
    };
    let outcome = scan(&roots);
    assert_eq!(
        outcome.installs,
        vec![],
        "nothing is installed below roots that are not there"
    );
    assert!(
        !outcome.reads.is_empty(),
        "the scan still looked at the roots it was given"
    );
}

#[test]
fn a_models_folder_without_a_gguf_file_reports_nothing() {
    let temp = TempDir::new("desktop-scan-no-gguf");
    temp.write("models/beech-test/slate-7b/config.json", vec![b'j'; 8]);
    temp.write(
        "models/beech-test/slate-7b/slate-7b-Q4_K_M.bin",
        vec![b'g'; 8],
    );
    let roots = ScanRoots {
        lm_studio_models: vec![temp.join("models")],
        ..ScanRoots::default()
    };
    assert_eq!(scan(&roots).installs, vec![]);
}

// --- the rest: the walk's bounds, the answers' shape, and where the roots come from -------

#[test]
fn the_scan_writes_nothing() {
    let tree = Tree::new("desktop-scan-writes");
    let before = snapshot(tree.temp.path());
    let outcome = scan(&tree.roots);
    let after = snapshot(tree.temp.path());
    assert_eq!(
        outcome.installs.len(),
        5,
        "the fixture is there, or this comparison proves nothing"
    );
    assert_eq!(
        before, after,
        "the scan changed the tree it was asked to read"
    );
}

#[test]
fn a_walk_stops_at_its_depth_bound() {
    let temp = TempDir::new("desktop-scan-depth");
    let path = (0..=(super::scan::MAX_DEPTH + 1))
        .map(|_| "d")
        .collect::<Vec<&str>>()
        .join("/");
    temp.write(
        format!("models/{path}/deep-7b-Q4_K_M.gguf"),
        vec![b'g'; SMALL],
    );
    temp.write("models/here-7b-Q4_K_M.gguf", vec![b'g'; SMALL]);
    let roots = ScanRoots {
        lm_studio_models: vec![temp.join("models")],
        ..ScanRoots::default()
    };
    let models = only(&scan(&roots).installs, InstallKind::LmStudioModels);
    assert_eq!(
        models.model_count, 1,
        "the file at the top of the tree, and none below the walk's depth bound"
    );
}

#[cfg(unix)]
#[test]
fn a_directory_loop_inside_a_root_is_walked_once() {
    let tree = Tree::new("desktop-scan-loop");
    let models = tree.temp.join("home/.lmstudio/models");
    std::os::unix::fs::symlink(&models, models.join("loop")).unwrap();
    let outcome = scan(&tree.roots);
    let models = only(&outcome.installs, InstallKind::LmStudioModels);
    assert_eq!(
        models.model_count, 2,
        "the loop returns to a directory the walk already entered"
    );
}

#[test]
fn a_runtime_is_found_beside_the_root_and_below_its_bin() {
    let temp = TempDir::new("desktop-scan-runtime");
    temp.write("builds/b1/llama-server", vec![b'e'; 32]);
    temp.write("builds/b2/bin/llama-server", vec![b'e'; 32]);
    temp.write("builds/b3/nothing-here.txt", vec![b'n'; 8]);
    temp.write("bin/llama-server", vec![b'e'; 32]);
    let roots = ScanRoots {
        lm_studio_runtimes: vec![temp.join("builds"), temp.join("bin")],
        ..ScanRoots::default()
    };
    let builds = of(&scan(&roots).installs, InstallKind::LmStudioRuntime);
    assert_eq!(
        paths_of(&builds),
        vec![
            temp.join("bin"),
            under(temp.path(), "builds/b1"),
            under(temp.path(), "builds/b2")
        ],
        "the root that is itself a build, and every build folder with a program in it"
    );
}

#[test]
fn a_path_program_is_reported_once_per_directory() {
    let temp = TempDir::new("desktop-scan-path");
    temp.write("first/llama-server", vec![b'e'; 32]);
    temp.write("second/llama-server", vec![b'e'; 32]);
    temp.write("second/python3", vec![b'e'; 32]);
    let roots = ScanRoots {
        path_dirs: vec![
            temp.join("first"),
            temp.join("second"),
            temp.join("third"),
            temp.join("first"),
        ],
        ..ScanRoots::default()
    };
    let found = of(&scan(&roots).installs, InstallKind::LlamaServerPath);
    assert_eq!(
        paths_of(&found),
        vec![
            under(temp.path(), "first/llama-server"),
            under(temp.path(), "second/llama-server")
        ],
        "a directory the program is not in answers nothing, and a root named twice is reported once"
    );
}

#[cfg(unix)]
#[test]
fn an_unreadable_root_reports_nothing() {
    use std::os::unix::fs::PermissionsExt;
    let temp = TempDir::new("desktop-scan-unreadable");
    let models = temp.join("models");
    temp.write("models/locked/here-7b-Q4_K_M.gguf", vec![b'g'; SMALL]);
    std::fs::set_permissions(&models, std::fs::Permissions::from_mode(0o000)).unwrap();
    let roots = ScanRoots {
        lm_studio_models: vec![models.clone()],
        ..ScanRoots::default()
    };
    let outcome = scan(&roots);
    // A root the scan may not open is not a finding and not a failure: the wizard's answer is
    // "nothing found", which is the same words a missing root gets.
    assert_eq!(outcome.installs, vec![]);
    std::fs::set_permissions(&models, std::fs::Permissions::from_mode(0o700)).unwrap();
}

#[test]
fn the_findings_are_in_one_order_and_write_the_keys_the_window_reads() {
    let tree = Tree::new("desktop-scan-order");
    let mut roots = tree.roots.clone();
    // The models folder named a second time, in its own spelling: one root, one answer.
    roots
        .lm_studio_models
        .push(under(tree.temp.path(), "home/.lmstudio/models"));
    let outcome = scan(&roots);
    let keys: Vec<(String, String)> = outcome
        .installs
        .iter()
        .map(|f| (f.kind.as_str().to_owned(), f.path.display().to_string()))
        .collect();
    let mut sorted = keys.clone();
    sorted.sort();
    assert_eq!(
        keys, sorted,
        "one order, so two runs of the same tree answer the same"
    );
    assert_eq!(
        keys.len(),
        keys.iter().collect::<std::collections::HashSet<_>>().len(),
        "no finding is repeated: {keys:?}"
    );

    let finding = only(&outcome.installs, InstallKind::LlamaServerPath);
    let value = serde_json::to_value(&finding).unwrap();
    assert_eq!(value["kind"].as_str(), Some("llama-server-path"), "{value}");
    for key in ["kind", "path", "engine_hint", "model_count", "bytes"] {
        assert!(value.get(key).is_some(), "{key} is missing from {value}");
    }
}

#[test]
fn the_words_of_the_install_kinds_are_the_window_vocabulary() {
    let words: Vec<&str> = InstallKind::ALL.iter().map(|kind| kind.as_str()).collect();
    assert_eq!(
        words,
        [
            "lm-studio-models",
            "lm-studio-runtime",
            "huggingface-cache",
            "llama-server-path"
        ]
    );
    for kind in InstallKind::ALL {
        assert_eq!(kind.to_string(), kind.as_str());
    }
}

#[test]
fn windows_roots_resolve_through_the_platform_paths_module() {
    const HOME: &str = r"C:\Users\user";
    let roots = install_roots_in(
        ConfigLayout::WindowsAppData,
        environment(&[("USERPROFILE", HOME)]),
    );
    for expected in [
        r"C:\Users\user\.lmstudio\models",
        r"C:\Users\user\.cache\lm-studio\models",
    ] {
        assert!(
            roots.lm_studio_models.contains(&PathBuf::from(expected)),
            "{expected} is not in {:?}",
            roots.lm_studio_models
        );
    }
    assert!(
        roots
            .lm_studio_runtimes
            .contains(&PathBuf::from(r"C:\Users\user\.lmstudio\server-builds")),
        "the runtime folder of that layout is not in {:?}",
        roots.lm_studio_runtimes
    );
    assert_eq!(
        roots.huggingface_hub,
        vec![PathBuf::from(r"C:\Users\user\.cache\huggingface\hub")],
        "the cache of that layout is built below the home, with that layout's separator"
    );

    let with_hub = install_roots_in(
        ConfigLayout::WindowsAppData,
        environment(&[("USERPROFILE", HOME), ("HF_HUB_CACHE", r"D:\hf\hub")]),
    );
    assert_eq!(with_hub.huggingface_hub, vec![PathBuf::from(r"D:\hf\hub")]);
    let with_home_env = install_roots_in(
        ConfigLayout::WindowsAppData,
        environment(&[("USERPROFILE", HOME), ("HF_HOME", r"E:\hf")]),
    );
    assert_eq!(
        with_home_env.huggingface_hub,
        vec![PathBuf::from(r"E:\hf\hub")]
    );

    // A relative variable names no place, and an empty one is unset: no home, no roots, no error.
    let relative = install_roots_in(
        ConfigLayout::WindowsAppData,
        environment(&[("USERPROFILE", r"Users\user")]),
    );
    assert_eq!(relative, InstallRoots::default());
    let empty = install_roots_in(
        ConfigLayout::WindowsAppData,
        environment(&[("USERPROFILE", ""), ("HF_HUB_CACHE", r"D:\hf\hub")]),
    );
    assert_eq!(empty, InstallRoots::default());
}

#[test]
fn the_vendor_roots_are_built_below_the_home_of_the_layout() {
    let home = root("home/user");
    let xdg_cache = root("cache");
    let hf = root("hf");
    let home_cache = below(&home, &[".cache"]);
    let roots = install_roots_in(ConfigLayout::Xdg, environment(&[("HOME", home.as_str())]));
    assert_eq!(
        roots.lm_studio_models,
        vec![
            below(&home, &[".lmstudio", "models"]),
            below(&home_cache, &["lm-studio", "models"])
        ]
    );
    assert_eq!(
        roots.lm_studio_runtimes,
        vec![
            below(&home, &[".lmstudio", "server-builds"]),
            below(&home, &[".lmstudio", "extensions", "llama"]),
            below(&home, &[".lmstudio", "bin"])
        ]
    );
    assert_eq!(
        roots.huggingface_hub,
        vec![below(&home_cache, &["huggingface", "hub"])]
    );

    let moved = install_roots_in(
        ConfigLayout::Xdg,
        environment(&[
            ("HOME", home.as_str()),
            ("XDG_CACHE_HOME", xdg_cache.as_str()),
            ("HF_HOME", hf.as_str()),
        ]),
    );
    assert_eq!(
        moved.huggingface_hub,
        vec![below(&hf, &["hub"])],
        "the vendor's own variable wins over the cache default"
    );
    assert_eq!(
        moved.lm_studio_models[1],
        below(&xdg_cache, &["lm-studio", "models"])
    );

    // A relative home names no place, and no home means no vendor roots and no error.
    let relative = install_roots_in(ConfigLayout::Xdg, environment(&[("HOME", "relative/home")]));
    assert_eq!(relative, InstallRoots::default());

    // The `PATH` directories do not depend on a home: they are named on their own, split by the
    // host's own separator, and an empty entry names nothing.
    let with_path = install_roots_in(
        ConfigLayout::Xdg,
        environment(&[("PATH", path_of("first", "second").as_str())]),
    );
    assert!(
        with_path.lm_studio_models.is_empty(),
        "no home: no vendor roots"
    );
    assert_eq!(
        with_path.path_dirs,
        vec![PathBuf::from("first"), PathBuf::from("second")],
        "no home: no vendor roots, and the program directories the host names"
    );
    let trailing = install_roots_in(
        ConfigLayout::Xdg,
        environment(&[("PATH", path_of("first", "").as_str())]),
    );
    assert_eq!(trailing.path_dirs, vec![PathBuf::from("first")]);
}

/// A directory `Path::is_absolute` accepts on the target, spelled with slashes: `C:/home/user` on
/// Windows, `/home/user` elsewhere. `Path` answers for the host the test runs on, so a root that is
/// only unix-rooted counts as relative there and the resolver would answer nothing.
fn root(path: &str) -> String {
    if cfg!(windows) {
        format!("C:/{path}")
    } else {
        format!("/{path}")
    }
}

/// The place `leaf`'s components name, below `base`: joined the way `Path` joins on this host, as
/// the XDG layout builds it.
fn below(base: impl AsRef<Path>, leaf: &[&str]) -> PathBuf {
    leaf.iter()
        .fold(PathBuf::from(base.as_ref()), |path, part| path.join(part))
}

/// Two directories, spelled the way this host's `PATH` spells them.
fn path_of(first: &str, second: &str) -> String {
    std::env::join_paths([first, second])
        .expect("the host's separator joins two paths")
        .to_string_lossy()
        .into_owned()
}

/// Every path of `dir`, as one line each: its name below `dir`, its kind, its size and its
/// modification time. A write anywhere below `dir` changes at least one line; a read does not.
fn snapshot(dir: &Path) -> Vec<String> {
    let mut lines = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(current) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&current) else {
            continue;
        };
        for entry in entries {
            let entry = entry.expect("an entry of a tree the test built");
            let path = entry.path();
            let metadata = std::fs::symlink_metadata(&path).expect("the entry it just listed");
            lines.push(describe(dir, &path, &metadata));
            if metadata.is_dir() {
                stack.push(path);
            }
        }
    }
    lines.sort();
    lines
}

/// One line of [`snapshot`].
fn describe(dir: &Path, path: &Path, metadata: &std::fs::Metadata) -> String {
    let name = path.strip_prefix(dir).unwrap_or(path).display().to_string();
    let kind = if metadata.is_symlink() {
        "link"
    } else if metadata.is_dir() {
        "dir"
    } else {
        "file"
    };
    let time = metadata
        .modified()
        .map_or_else(|_| "none".to_owned(), |time| format!("{time:?}"));
    format!("{name}|{kind}|{}|{time}", metadata.len())
}

/// `relative`, written with `/` between its parts, below `base` one part at a time: the path a
/// finding is compared with is built from components, with no separator of one platform in it.
fn under(base: &Path, relative: &str) -> PathBuf {
    relative
        .split('/')
        .fold(base.to_path_buf(), |path, part| path.join(part))
}

/// The paths of findings, in the order they were answered.
fn paths_of(found: &[FoundInstall]) -> Vec<PathBuf> {
    found.iter().map(|f| f.path.clone()).collect()
}
