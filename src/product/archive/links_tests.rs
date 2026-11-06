//! Hostile archives against the symbolic-link rules of `archive::links`: which links are kept,
//! and that no entry is written through one that leaves the payload. The archives are built in
//! memory, unpacked into a `payload` folder of a `TempDir` that also holds an `outside` folder
//! with a file in it, and every test checks that `outside` is as it was.
//!
//! The link rules are Unix rules; Windows refuses every symbolic link of a tar archive, and one
//! test says so.

use super::archive_tests::{TarMember, file, symlink, tar_of};
use super::{ArchiveError, ArchiveFormat, Extraction, extract};
use crate::product::jobs::{JobHandle, JobStore};
use crate::testkit::TempDir;
use std::path::{Path, PathBuf};

/// A temporary directory with a `payload` to unpack into and an `outside` that must stay as it is.
struct Tree {
    tmp: TempDir,
    _store: JobStore,
    job: JobHandle,
}

impl Tree {
    fn new() -> Self {
        let tmp = TempDir::new("archive-links");
        std::fs::create_dir(tmp.join("payload")).unwrap();
        tmp.write("outside/secret", b"secret");
        let store = JobStore::default();
        let job = store.create("links", tmp.join("job.log"));
        Self {
            tmp,
            _store: store,
            job,
        }
    }

    fn payload(&self) -> PathBuf {
        self.tmp.join("payload")
    }

    fn outside(&self) -> PathBuf {
        self.tmp.join("outside")
    }

    fn unpack(&self, members: Vec<TarMember>) -> Result<(), ArchiveError> {
        self.unpack_bytes(&tar_of(members))
    }

    fn unpack_bytes(&self, archive: &[u8]) -> Result<(), ArchiveError> {
        let archive = self.tmp.write("archive.tar", archive);
        extract(&Extraction {
            archive: &archive,
            destination: &self.payload(),
            format: &ArchiveFormat::Tar,
            executable: Path::new("tool"),
            strip: 0,
            job: &self.job,
        })
    }

    /// Nothing was written outside the payload, and the file there was not touched.
    fn assert_outside_untouched(&self, what: &str) {
        assert_eq!(
            std::fs::read(self.outside().join("secret")).unwrap(),
            b"secret",
            "{what}"
        );
        let mut found = std::fs::read_dir(self.outside())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect::<Vec<_>>();
        found.sort();
        assert_eq!(found, ["secret"], "{what}: something was created outside");
    }
}

/// An archive of `members` followed by links and files whose names or targets are longer than
/// a tar header holds (the GNU long-name extension).
#[cfg(unix)]
fn archive_with_long_names(
    members: Vec<TarMember>,
    links: &[(&str, &str)],
    files: &[(&str, &[u8])],
) -> Vec<u8> {
    let mut builder = tar::Builder::new(Vec::new());
    for (header, data) in members {
        builder.append(&header, data.as_slice()).unwrap();
    }
    for (name, target) in links {
        let mut header = tar::Header::new_gnu();
        header.set_entry_type(tar::EntryType::Symlink);
        header.set_size(0);
        header.set_mode(0o777);
        builder.append_link(&mut header, name, target).unwrap();
    }
    for (name, data) in files {
        let mut header = tar::Header::new_gnu();
        header.set_size(data.len() as u64);
        header.set_mode(0o644);
        header.set_cksum();
        builder.append_data(&mut header, name, *data).unwrap();
    }
    builder.into_inner().unwrap()
}

#[cfg(unix)]
mod unix {
    use super::super::archive_tests::{directory, special};
    use super::super::links::{self, Disk, Probe, Refusal};
    use super::*;
    use std::io;

    fn exists(path: &Path) -> bool {
        std::fs::symlink_metadata(path).is_ok()
    }

    #[test]
    fn links_to_a_sibling_and_to_a_cousin_folder_are_kept() {
        let tree = Tree::new();

        tree.unpack(vec![
            file("python/share/terminfo/a/adm1178", 0o644, b"terminfo"),
            symlink("python/share/terminfo/1/1178", "../a/adm1178"),
            symlink("python/share/terminfo/a/adm", "adm1178"),
        ])
        .unwrap();

        let base = tree.payload().join("python/share/terminfo");
        assert_eq!(
            std::fs::read_link(base.join("1/1178")).unwrap(),
            Path::new("../a/adm1178")
        );
        assert_eq!(std::fs::read(base.join("1/1178")).unwrap(), b"terminfo");
        assert_eq!(std::fs::read(base.join("a/adm")).unwrap(), b"terminfo");
        tree.assert_outside_untouched("kept links");
    }

    #[test]
    fn a_link_may_point_at_the_root_itself_or_at_a_name_that_is_not_there_yet() {
        let tree = Tree::new();

        tree.unpack(vec![
            symlink("d/root", ".."),
            symlink("d/later", "../not-yet"),
            file("not-yet", 0o644, b"now"),
        ])
        .unwrap();

        assert_eq!(
            std::fs::read(tree.payload().join("d/later")).unwrap(),
            b"now"
        );
        assert!(tree.payload().join("d/root/d/later").exists());
        links::audit(&tree.payload()).unwrap();
    }

    #[test]
    fn a_link_that_climbs_out_of_the_root_is_refused_at_any_depth() {
        for (name, target) in [
            ("link", ".."),
            ("link", "../outside/secret"),
            ("link", "../outside"),
            ("d/link", "../../outside/secret"),
            ("d/e/link", "../../../outside"),
            ("d/link", "a/../../../outside"),
            ("d/link", "./../../outside"),
        ] {
            let tree = Tree::new();

            let error = tree
                .unpack(vec![symlink(name, target)])
                .unwrap_err()
                .to_string();

            assert!(
                error.contains("leads outside the runtime"),
                "{name} -> {target}: {error}"
            );
            assert!(!exists(&tree.payload().join(name)), "{name} -> {target}");
            tree.assert_outside_untouched(target);
        }
    }

    #[test]
    fn an_absolute_target_is_refused_whatever_it_names() {
        let tree = Tree::new();
        for target in ["/outside/secret", "/tool", "/"] {
            let error = tree
                .unpack(vec![file("tool", 0o755, b"x"), symlink("link", target)])
                .unwrap_err()
                .to_string();

            assert!(
                error.contains("relative and contain no traversal"),
                "{target}: {error}"
            );
            assert!(!exists(&tree.payload().join("link")));
            std::fs::remove_file(tree.payload().join("tool")).unwrap();
        }
        tree.assert_outside_untouched("absolute targets");
    }

    #[test]
    fn a_link_through_a_link_that_escapes_is_refused() {
        // `a/b` is the root, so `a/b/../..` is two folders above it. Folded as text the target
        // `a/b/../..` is the root and looks harmless; followed the way a path is opened it leaves.
        let tree = Tree::new();

        let error = tree
            .unpack(vec![symlink("a/b", ".."), symlink("c", "a/b/../..")])
            .unwrap_err()
            .to_string();

        assert!(error.contains("leads outside the runtime"), "{error}");
        assert!(
            exists(&tree.payload().join("a/b")),
            "the first link is fine"
        );
        assert!(!exists(&tree.payload().join("c")));
        tree.assert_outside_untouched("chained link");
    }

    #[test]
    fn a_link_made_inside_a_folder_that_is_a_link_is_judged_from_the_real_folder() {
        // `a/b` is the root, so the link `a/b/c` is made in the root and `../../x` from there
        // leaves it, while the text `a/b` says it is two folders deep.
        let tree = Tree::new();

        let error = tree
            .unpack(vec![symlink("a/b", ".."), symlink("a/b/c", "../../x")])
            .unwrap_err()
            .to_string();

        assert!(error.contains("leads outside the runtime"), "{error}");
        assert!(!exists(&tree.payload().join("c")));
        tree.assert_outside_untouched("link in a linked folder");
    }

    #[test]
    fn nothing_is_written_through_a_link_a_later_entry_turned_outward() {
        // `a/l` points at `a/p/../../q`, which is `q` while `a/p` does not exist; the next entry
        // makes `a/p` the root, and `a/l` then reads `<root>/../q`. Writing `a/l/evil` would
        // create a file in the folder `q` beside the payload.
        let tree = Tree::new();
        tree.tmp.write("q/keep", b"mine");

        let error = tree
            .unpack(vec![
                symlink("a/l", "p/../../q"),
                symlink("a/p", ".."),
                file("a/l/evil", 0o644, b"evil"),
            ])
            .unwrap_err()
            .to_string();

        assert!(
            error.contains("written through a symbolic link that leaves the runtime"),
            "{error}"
        );
        assert!(!tree.tmp.join("q/evil").exists());
        assert_eq!(std::fs::read(tree.tmp.join("q/keep")).unwrap(), b"mine");
        tree.assert_outside_untouched("write through a redirected link");
    }

    #[test]
    fn a_directory_entry_is_not_made_below_a_link_a_later_entry_turned_outward() {
        let tree = Tree::new();
        tree.tmp.write("q/keep", b"mine");

        let error = tree
            .unpack(vec![
                symlink("a/l", "p/../../q"),
                symlink("a/p", ".."),
                directory("a/l/made"),
            ])
            .unwrap_err()
            .to_string();

        assert!(
            error.contains("written through a symbolic link that leaves the runtime"),
            "{error}"
        );
        assert!(!tree.tmp.join("q/made").exists());
        assert_eq!(std::fs::read(tree.tmp.join("q/keep")).unwrap(), b"mine");
        tree.assert_outside_untouched("folder through a redirected link");
    }

    #[test]
    fn a_path_that_grows_past_the_limit_by_following_links_is_refused() {
        // `l1` stands for 850 folders and `l1/l2`, made in the last of them, points 850 folders
        // further: written, every name is short; followed, the path is far beyond what the walk
        // looks at, and past the point where a system call would no longer take it as a string.
        let tree = Tree::new();
        let first = "x/".repeat(850);
        let second = "y/".repeat(850);

        let error = tree
            .unpack_bytes(&archive_with_long_names(
                Vec::new(),
                &[("l1", first.as_str()), ("l1/l2", second.as_str())],
                &[],
            ))
            .unwrap_err()
            .to_string();

        assert!(error.contains("a path too long to be checked"), "{error}");
        assert!(error.contains("l1/l2"), "{error}");
        assert!(!exists(&tree.payload().join("l1/l2")));
        tree.assert_outside_untouched("grown path");
    }

    #[test]
    fn an_entry_named_with_a_path_past_the_limit_is_refused_before_anything_is_made() {
        let tree = Tree::new();
        let name = ("e".repeat(99) + "/").repeat(32) + "f";

        let error = tree
            .unpack_bytes(&archive_with_long_names(
                Vec::new(),
                &[],
                &[(name.as_str(), b"x")],
            ))
            .unwrap_err()
            .to_string();

        assert!(error.contains("a path too long to be checked"), "{error}");
        assert_eq!(
            std::fs::read_dir(tree.payload()).unwrap().count(),
            0,
            "no folder of the long path was made"
        );
    }

    /// Makes a folder unreadable and gives its mode back when it is dropped, so the test
    /// directory can be removed even when an assertion fails.
    struct Unreadable(PathBuf);

    impl Unreadable {
        fn new(path: PathBuf) -> Self {
            use std::os::unix::fs::PermissionsExt;
            std::fs::create_dir(&path).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o000)).unwrap();
            Self(path)
        }
    }

    impl Drop for Unreadable {
        fn drop(&mut self) {
            use std::os::unix::fs::PermissionsExt;
            // best effort: the folder is removed with the test directory either way
            let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o700));
        }
    }

    #[test]
    fn an_entry_below_a_folder_the_system_will_not_show_is_refused_not_taken_as_plain() {
        if crate::platform::fs::effective_uid() == 0 {
            crate::testkit::skip("root reads a folder with mode 000");
            return;
        }
        let tree = Tree::new();
        let _closed = Unreadable::new(tree.payload().join("d"));

        let error = tree
            .unpack(vec![file("d/e/f", 0o644, b"x")])
            .unwrap_err()
            .to_string();

        assert!(
            error.starts_with(
                "runtime archive entry d/e/f could not be checked against symbolic links ("
            ),
            "{error}"
        );
        assert!(error.contains("Permission denied"), "{error}");
        let error = tree
            .unpack(vec![symlink("d/l", "x")])
            .unwrap_err()
            .to_string();
        assert!(error.contains("could not be checked"), "{error}");
        tree.assert_outside_untouched("closed folder");
    }

    /// Makes the error a script answers with.
    type Failure = fn() -> io::Error;

    /// A tree that answers from a script: names (below the root) that are links, and names whose
    /// examination fails.
    struct Scripted {
        root: PathBuf,
        links: Vec<(&'static str, &'static str)>,
        failing: Vec<(&'static str, Failure)>,
    }

    impl Probe for Scripted {
        fn link_at(&self, path: &Path) -> io::Result<Option<PathBuf>> {
            let name = path.strip_prefix(&self.root).unwrap();
            if let Some((_, error)) = self.failing.iter().find(|(at, _)| Path::new(at) == name) {
                return Err(error());
            }
            Ok(self
                .links
                .iter()
                .find(|(at, _)| Path::new(at) == name)
                .map(|(_, target)| PathBuf::from(target)))
        }
    }

    fn scripted(
        links: Vec<(&'static str, &'static str)>,
        failing: Vec<(&'static str, Failure)>,
    ) -> Scripted {
        Scripted {
            root: PathBuf::from("/payload"),
            links,
            failing,
        }
    }

    #[test]
    fn whatever_the_system_fails_with_refuses_the_walk() {
        let errors: [(&str, Failure); 4] = [
            ("denied", || {
                io::Error::from(io::ErrorKind::PermissionDenied)
            }),
            ("input/output", || io::Error::from_raw_os_error(libc::EIO)),
            ("name too long", || {
                io::Error::from_raw_os_error(libc::ENAMETOOLONG)
            }),
            ("too many levels", || {
                io::Error::from_raw_os_error(libc::ELOOP)
            }),
        ];
        for (what, error) in errors {
            let probe = scripted(Vec::new(), vec![("a/b", error)]);

            let refusal =
                links::resolve_with(&probe, Path::new("/payload"), Path::new("a/b/c")).unwrap_err();

            let Refusal::Unreadable { at, .. } = refusal else {
                panic!("{what}: {refusal:?}");
            };
            assert_eq!(at, Path::new("/payload/a/b"), "{what}");
        }
    }

    #[test]
    fn a_link_that_is_there_but_cannot_be_read_refuses_the_walk() {
        // The probe reports an error for a name the way `Disk` does when `readlink` fails after
        // `lstat` found a link.
        let probe = scripted(
            Vec::new(),
            vec![("d/l", || io::Error::from_raw_os_error(libc::EIO))],
        );

        let refusal =
            links::resolve_with(&probe, Path::new("/payload"), Path::new("d/l/x")).unwrap_err();

        assert!(matches!(refusal, Refusal::Unreadable { .. }), "{refusal:?}");
    }

    #[test]
    fn only_nothing_there_means_no_link() {
        let tree = Tree::new();
        tree.tmp.write("payload/f", b"a file");
        std::os::unix::fs::symlink("f", tree.payload().join("l")).unwrap();

        assert_eq!(Disk.link_at(&tree.payload().join("missing")).unwrap(), None);
        assert_eq!(Disk.link_at(&tree.payload().join("f")).unwrap(), None);
        assert_eq!(
            Disk.link_at(&tree.payload().join("f/below-a-file"))
                .unwrap(),
            None,
            "a file in the way is no link"
        );
        assert_eq!(
            Disk.link_at(&tree.payload().join("l")).unwrap(),
            Some(PathBuf::from("f"))
        );
    }

    #[test]
    fn a_walk_that_follows_links_still_finds_the_way() {
        let probe = scripted(vec![("a/b", ".."), ("c", "a/b")], Vec::new());

        let end = links::resolve_with(&probe, Path::new("/payload"), Path::new("c/x")).unwrap();

        assert_eq!(end, Path::new("x"));
    }

    #[test]
    fn the_audit_finds_a_link_a_later_entry_turned_outward() {
        let tree = Tree::new();
        tree.unpack(vec![symlink("a/l", "p/../../q"), symlink("a/p", "..")])
            .unwrap();

        let error = links::audit(&tree.payload()).unwrap_err().to_string();

        assert!(error.contains("a/l"), "{error}");
        assert!(error.contains("leads outside the runtime"), "{error}");
    }

    #[test]
    fn an_install_of_one_archive_audits_its_links_too() {
        use crate::product::types::{InstallPlan, InstallSource, ProductPlatform};
        let tree = Tree::new();
        let stage = tree.tmp.join("stage");
        std::fs::create_dir(&stage).unwrap();
        let archive = super::super::archive_tests::gzip(&tar_of(vec![
            file("tool", 0o755, b"#!/bin/sh\nexit 0\n"),
            symlink("a/l", "p/../../q"),
            symlink("a/p", ".."),
        ]));
        std::fs::write(stage.join("backend.download"), &archive).unwrap();
        let plan = InstallPlan {
            id: "demo".into(),
            backend: "llama-cpp".into(),
            label: "demo".into(),
            version: "b1".into(),
            platform: ProductPlatform::current(),
            architecture: "x86_64".into(),
            source: InstallSource::Archive {
                url: "https://downloads.example.invalid/demo.tar.gz".into(),
                sha256: super::super::strata_layout_tests::digest(&archive),
                format: ArchiveFormat::TarGz,
                executable: PathBuf::from("tool"),
                required_files: Vec::new(),
                strip_components: 0,
            },
            validation_args: vec!["--version".into()],
            known_download_bytes: None,
            requirements: Vec::new(),
            build: None,
            variant: None,
        };

        let error = super::super::install_downloaded(
            &plan,
            &stage.join("backend.download"),
            &stage,
            &tree.job,
        )
        .unwrap_err()
        .to_string();

        assert!(error.contains("leads outside the runtime"), "{error}");
    }

    #[test]
    fn the_audit_finds_links_that_loop() {
        let tree = Tree::new();
        tree.unpack(vec![
            symlink("a", "b"),
            symlink("b", "a"),
            symlink("c", "c"),
        ])
        .unwrap();

        let error = links::audit(&tree.payload()).unwrap_err().to_string();

        assert!(error.contains("too many links"), "{error}");
    }

    #[test]
    fn the_audit_passes_a_tree_of_links_that_stay_inside() {
        let tree = Tree::new();
        tree.unpack(vec![
            file("lib/libx.so.1", 0o644, b"x"),
            symlink("lib/libx.so", "libx.so.1"),
            symlink("share/lib", "../lib"),
            symlink("bin/x", "../share/lib/libx.so"),
        ])
        .unwrap();

        links::audit(&tree.payload()).unwrap();
        assert_eq!(std::fs::read(tree.payload().join("bin/x")).unwrap(), b"x");
    }

    #[test]
    fn a_file_cannot_be_written_over_a_link_and_the_link_target_keeps_its_bytes() {
        let tree = Tree::new();

        let error = tree
            .unpack(vec![
                file("lib/real", 0o644, b"original"),
                symlink("lib/alias", "real"),
                file("lib/alias", 0o644, b"evil"),
            ])
            .unwrap_err()
            .to_string();

        assert!(
            error.contains("would replace a file or link that is already there"),
            "{error}"
        );
        assert!(error.contains("lib/alias"), "{error}");
        assert_eq!(
            std::fs::read(tree.payload().join("lib/real")).unwrap(),
            b"original"
        );
        assert_eq!(
            std::fs::read_link(tree.payload().join("lib/alias")).unwrap(),
            Path::new("real")
        );
        tree.assert_outside_untouched("link then file");
    }

    #[test]
    fn a_link_cannot_replace_a_file_and_a_name_cannot_repeat() {
        let tree = Tree::new();
        for members in [
            vec![file("x", 0o644, b"1"), symlink("x", "y")],
            vec![file("x", 0o644, b"1"), file("x", 0o644, b"2")],
            vec![symlink("x", "y"), symlink("x", "z")],
        ] {
            let error = tree.unpack(members).unwrap_err().to_string();

            assert!(
                error.contains("would replace a file or link that is already there"),
                "{error}"
            );
            std::fs::remove_file(tree.payload().join("x")).unwrap();
        }
    }

    #[test]
    fn files_go_through_a_link_to_a_folder_inside_the_payload() {
        let tree = Tree::new();

        tree.unpack(vec![
            directory("sub"),
            symlink("d", "sub"),
            file("d/x", 0o644, b"in sub"),
        ])
        .unwrap();

        assert_eq!(
            std::fs::read(tree.payload().join("sub/x")).unwrap(),
            b"in sub"
        );
    }

    #[test]
    fn hard_links_are_refused_whatever_they_name() {
        for target in ["tool", "../outside/secret"] {
            let tree = Tree::new();

            let error = tree
                .unpack(vec![
                    file("tool", 0o755, b"x"),
                    special("alias", tar::EntryType::Link, Some(target)),
                ])
                .unwrap_err()
                .to_string();

            assert!(
                error.contains("hard link or special file"),
                "{target}: {error}"
            );
            assert!(!exists(&tree.payload().join("alias")), "{target}");
            tree.assert_outside_untouched(target);
        }
    }

    #[test]
    fn a_link_without_a_target_is_refused() {
        let tree = Tree::new();

        let error = tree
            .unpack(vec![special("l", tar::EntryType::Symlink, None)])
            .unwrap_err()
            .to_string();

        assert!(error.contains("symbolic link has no target"), "{error}");
    }
}

#[cfg(windows)]
#[test]
fn a_tar_symlink_is_refused_on_windows_even_one_that_stays_inside() {
    let tree = Tree::new();

    let error = tree
        .unpack(vec![
            file("lib/real", 0o644, b"x"),
            symlink("lib/alias", "real"),
        ])
        .unwrap_err()
        .to_string();

    assert_eq!(
        error,
        "symbolic links in runtime TAR archives are not supported on Windows"
    );
    tree.assert_outside_untouched("windows");
}
