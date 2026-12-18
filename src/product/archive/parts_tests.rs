//! `install` of an `InstallSource::Archives` plan: two archives (the synthetic Strata layout of
//! `strata_layout_tests`) served by loopback servers, staged under one payload, verified one after
//! the other and checked as a whole. Nothing here touches the network beyond loopback, and every
//! directory is a `TempDir`.
//!
//! The run is Unix-only where a check runs a script; the refusals of a plan are portable.

use super::strata_layout_tests::{
    self as layout, ENGINE_BROKEN, ENGINE_OK, archive_of, control_members, engine_members,
};
use super::{ArchiveError, Cache, LoopbackHttp, Site, install, install_on};
use crate::product::jobs::{JobHandle, JobStore};
use crate::product::types::{
    ArchiveFormat, ArchivePart, InstallPlan, InstallSource, SystemRequirement, ValidationCheck,
};
use crate::testkit::TempDir;
use std::path::{Path, PathBuf};

const NO_SUCH_HOST: &str = "https://downloads.example.invalid/strata.tar.gz";

/// A plan whose two archives are never fetched: it is judged, not run.
fn plan_on_paper() -> InstallPlan {
    layout::plan(
        "0.2.9",
        [NO_SUCH_HOST.to_owned(), NO_SUCH_HOST.to_owned()],
        ["ab".repeat(32), "cd".repeat(32)],
    )
}

fn parts_of(plan: &mut InstallPlan) -> &mut Vec<ArchivePart> {
    let InstallSource::Archives { parts, .. } = &mut plan.source else {
        panic!("not an Archives plan");
    };
    parts
}

fn checks_of(plan: &mut InstallPlan) -> &mut Vec<ValidationCheck> {
    let InstallSource::Archives { checks, .. } = &mut plan.source else {
        panic!("not an Archives plan");
    };
    checks
}

// ---- the plan is judged before anything is fetched ---------------------------------------

/// `install` must refuse `plan` with `expected` in the message before it creates the stage.
fn assert_refused(plan: &InstallPlan, expected: &str, what: &str) {
    let tmp = TempDir::new("parts-plan");
    let stage = tmp.join("stage");
    let job = JobStore::default().create("plan", tmp.join("job.log"));

    let error = install(plan, &stage, &job).unwrap_err().to_string();

    assert!(error.contains(expected), "{what}: {error}");
    assert!(!stage.exists(), "{what}: the stage was created");
}

#[test]
fn a_plan_that_is_incomplete_or_unsafe_is_refused_before_the_stage_exists() {
    type Edit = fn(&mut InstallPlan);
    let cases: [(&str, &str, Edit); 15] = [
        ("an empty id", "missing a safe ID", |plan| plan.id.clear()),
        ("no archive", "missing a safe ID", |plan| {
            parts_of(plan).clear();
        }),
        ("no check", "missing a safe ID", |plan| {
            checks_of(plan).clear();
        }),
        ("plain http", "must use HTTPS", |plan| {
            parts_of(plan)[1].url = "http://downloads.example.invalid/e.tar.gz".into();
        }),
        (
            "loopback http without the guard",
            "must use HTTPS",
            |plan| {
                parts_of(plan)[0].url = "http://127.0.0.1:1/c.tar.gz".into();
            },
        ),
        ("a short digest", "64-digit SHA-256", |plan| {
            parts_of(plan)[1].sha256 = "ab".into();
        }),
        ("a raw executable", "ZIP or TAR archive", |plan| {
            parts_of(plan)[0].format = ArchiveFormat::RawExecutable;
        }),
        (
            "a folder that climbs",
            "relative and contain no traversal",
            |plan| {
                parts_of(plan)[1].dest = PathBuf::from("../engine");
            },
        ),
        (
            "an absolute include",
            "relative and contain no traversal",
            |plan| {
                parts_of(plan)[0].include = vec![PathBuf::from("/python")];
            },
        ),
        (
            "an absolute exclude",
            "relative and contain no traversal",
            |plan| {
                parts_of(plan)[0].exclude = vec![PathBuf::from("/python")];
            },
        ),
        (
            "a program that climbs",
            "relative and contain no traversal",
            |plan| {
                let InstallSource::Archives { executable, .. } = &mut plan.source else {
                    return;
                };
                *executable = PathBuf::from("../python3");
            },
        ),
        (
            "a check program that climbs",
            "relative and contain no traversal",
            |plan| {
                checks_of(plan)[1].program = PathBuf::from("/bin/true");
            },
        ),
        ("a check without a label", "missing a safe ID", |plan| {
            checks_of(plan)[0].label = "  ".into();
        }),
        ("a NUL in a check argument", "missing a safe ID", |plan| {
            checks_of(plan)[1].args.push("a\0b".into());
        }),
        (
            "a requirement that is no version",
            "is not a version",
            |plan| {
                let InstallSource::Archives {
                    system_requirements,
                    ..
                } = &mut plan.source
                else {
                    return;
                };
                *system_requirements = vec![SystemRequirement::Glibcxx {
                    minimum: "twelve".into(),
                }];
            },
        ),
    ];
    for (what, expected, edit) in cases {
        let mut plan = plan_on_paper();
        edit(&mut plan);
        assert_refused(&plan, expected, what);
    }
}

#[test]
fn more_archives_than_an_install_takes_are_refused() {
    let mut plan = plan_on_paper();
    let first = parts_of(&mut plan)[0].clone();
    parts_of(&mut plan).extend(std::iter::repeat_n(first, 8));

    assert_refused(
        &plan,
        "more archives than an install takes",
        "nine archives",
    );
}

#[test]
fn a_plan_of_one_archive_still_reads_as_it_always_did() {
    let old = r#"{
        "id": "demo", "backend": "llama-cpp", "label": "demo", "version": "b1",
        "platform": "linux", "architecture": "x86_64",
        "source": {"kind": "archive", "url": "https://x.invalid/a.tar.gz",
                   "sha256": "ab", "format": "tar_gz", "executable": "bin/tool"},
        "validation_args": ["--version"], "known_download_bytes": null, "requirements": []
    }"#;

    let plan: InstallPlan = serde_json::from_str(old).unwrap();

    let InstallSource::Archive {
        strip_components,
        required_files,
        ..
    } = &plan.source
    else {
        panic!("{:?}", plan.source);
    };
    assert_eq!((*strip_components, required_files.len()), (0, 0));
}

#[test]
fn a_plan_of_several_archives_round_trips_and_leaves_out_what_is_default() {
    let plan = plan_on_paper();
    let text = serde_json::to_string(&plan).unwrap();

    let back: InstallPlan = serde_json::from_str(&text).unwrap();
    let minimal = r#"{"kind": "archives",
        "parts": [{"url": "https://x.invalid/a.tar.gz", "sha256": "ab", "format": "tar_gz"}],
        "executable": "bin/tool",
        "checks": [{"label": "tool", "program": "bin/tool", "args": ["--version"]}]}"#;
    let source: InstallSource = serde_json::from_str(minimal).unwrap();

    assert!(text.contains(r#""kind":"archives""#), "{text}");
    let InstallSource::Archives { parts, .. } = &back.source else {
        panic!("{:?}", back.source);
    };
    assert_eq!(parts.len(), 2);
    assert_eq!(parts[1].dest, Path::new("engine"));
    let InstallSource::Archives {
        parts,
        required_files,
        system_requirements,
        ..
    } = source
    else {
        panic!("not Archives");
    };
    assert_eq!(parts[0].strip_components, 0);
    assert!(parts[0].dest.as_os_str().is_empty());
    assert!(parts[0].include.is_empty() && parts[0].bytes.is_none());
    assert!(required_files.is_empty() && system_requirements.is_empty());
}

#[test]
fn the_unpacked_bytes_of_all_parts_count_against_one_limit() {
    use super::{Extraction, MAX_EXTRACTED_BYTES, Scope, extract_scoped};
    let tmp = TempDir::new("parts-budget");
    let archive = tmp.write(
        "a.tar",
        super::archive_tests::tar_of(vec![super::archive_tests::file("f", 0o644, b"ab")]),
    );
    let payload = tmp.join("payload");
    std::fs::create_dir(&payload).unwrap();
    let job = JobStore::default().create("budget", tmp.join("job.log"));
    let extraction = Extraction {
        archive: &archive,
        destination: &payload,
        format: &ArchiveFormat::Tar,
        executable: Path::new(""),
        strip: 0,
        job: &job,
    };

    let error = extract_scoped(
        &extraction,
        &Scope {
            root: &payload,
            include: &[],
            exclude: &[],
            unpacked: MAX_EXTRACTED_BYTES - 1,
        },
    )
    .unwrap_err()
    .to_string();

    assert_eq!(
        error,
        "runtime archive exceeds the extracted size safety limit"
    );
}

#[test]
fn a_zip_part_goes_below_its_folder_and_takes_only_what_the_filter_names() {
    use super::archive_tests::{ZipMember, zip_of};
    use super::{Extraction, Scope, extract_scoped};
    let tmp = TempDir::new("parts-zip");
    let archive = tmp.write(
        "a.zip",
        zip_of(&[
            ZipMember::File("top/lib/a.txt", b"a"),
            ZipMember::File("top/doc/b.txt", b"b"),
            ZipMember::File("top/lib/deep/c.txt", b"c"),
            ZipMember::Directory("top/lib/empty/"),
        ]),
    );
    let payload = tmp.join("payload");
    std::fs::create_dir_all(payload.join("z")).unwrap();
    let job = JobStore::default().create("zip", tmp.join("job.log"));

    extract_scoped(
        &Extraction {
            archive: &archive,
            destination: &payload.join("z"),
            format: &ArchiveFormat::Zip,
            executable: Path::new(""),
            strip: 1,
            job: &job,
        },
        &Scope {
            root: &payload,
            include: &[PathBuf::from("lib")],
            exclude: &[],
            unpacked: 0,
        },
    )
    .unwrap();

    assert!(payload.join("z/lib/a.txt").is_file());
    assert!(payload.join("z/lib/deep/c.txt").is_file());
    assert!(payload.join("z/lib/empty").is_dir());
    assert!(!payload.join("z/doc").exists());
    assert!(!payload.join("lib").exists());
}

#[test]
fn an_exclude_filter_skips_entries_the_include_filter_would_take() {
    use super::archive_tests::{file, tar_of};
    use super::{Extraction, Scope, extract_scoped};
    let tmp = TempDir::new("parts-exclude");
    let archive = tmp.write(
        "a.tar",
        tar_of(vec![
            file("python/lib/site-packages/PIL/__init__.py", 0o644, b"old"),
            file(
                "python/lib/site-packages/pillow-13.0.0.dist-info/METADATA",
                0o644,
                b"old",
            ),
            file("python/lib/site-packages/numpy/__init__.py", 0o644, b"keep"),
        ]),
    );
    let payload = tmp.join("payload");
    std::fs::create_dir(&payload).unwrap();
    let job = JobStore::default().create("exclude", tmp.join("job.log"));
    let site = "python/lib/site-packages";
    let keep = PathBuf::from(site);
    let exclude = [
        format!("{site}/PIL"),
        format!("{site}/pillow-13.0.0.dist-info"),
    ]
    .map(PathBuf::from);

    extract_scoped(
        &Extraction {
            archive: &archive,
            destination: &payload,
            format: &ArchiveFormat::Tar,
            executable: Path::new(""),
            strip: 0,
            job: &job,
        },
        &Scope {
            root: &payload,
            include: std::slice::from_ref(&keep),
            exclude: &exclude,
            unpacked: 0,
        },
    )
    .unwrap();

    assert!(payload.join(site).join("numpy/__init__.py").is_file());
    assert!(!payload.join(site).join("PIL").exists());
    assert!(!payload.join(site).join("pillow-13.0.0.dist-info").exists());
}

// ---- the install, against servers ----------------------------------------------------------

#[cfg(unix)]
mod served {
    use super::*;
    use crate::product::Cancelled;
    use crate::product::fetch::range_server_tests::{Behavior, RangeServer};
    use crate::product::types::JobStage;
    use crate::testkit::{PATIENCE, wait_until};
    use std::os::unix::fs::PermissionsExt;

    /// Two archives behind two loopback servers, a job and a stage to install into.
    struct Release {
        tmp: TempDir,
        store: JobStore,
        job: JobHandle,
        control: RangeServer,
        engine: RangeServer,
        control_digest: String,
        engine_digest: String,
        /// The folder of the download cache, where an install of these archives writes its part.
        downloads: PathBuf,
        _loopback: LoopbackHttp,
    }

    impl Release {
        fn new() -> Self {
            Self::serving(
                &archive_of(control_members()),
                &archive_of(engine_members(ENGINE_OK)),
                Behavior::Serve { cut: None },
            )
        }

        fn serving(control: &[u8], engine: &[u8], engine_behavior: Behavior) -> Self {
            let tmp = TempDir::new("parts-install");
            let store = JobStore::default();
            let job = store.create("install", tmp.join("job.log"));
            let downloads = tmp.join("downloads");
            Self {
                tmp,
                store,
                job,
                control_digest: layout::digest(control),
                engine_digest: layout::digest(engine),
                control: RangeServer::start(control, vec![Behavior::Serve { cut: None }]),
                engine: RangeServer::start(engine, vec![engine_behavior]),
                downloads,
                _loopback: LoopbackHttp::allow(),
            }
        }

        fn plan(&self) -> InstallPlan {
            layout::plan(
                "0.2.9",
                [self.control.url(), self.engine.url()],
                [self.control_digest.clone(), self.engine_digest.clone()],
            )
        }

        fn stage(&self) -> PathBuf {
            self.tmp.join("stage")
        }

        /// The download cache of these installs, at the folder `serving` gave it.
        fn cache(&self) -> Cache {
            Cache::new(self.downloads.clone())
        }

        fn payload(&self) -> PathBuf {
            self.stage().join("payload")
        }

        /// The install on a host with no system library folder at all, which no plan of these
        /// tests asks about unless it says so.
        fn install(&self, plan: &InstallPlan) -> Result<PathBuf, ArchiveError> {
            self.install_with_libraries(plan, &[])
        }

        fn install_with_libraries(
            &self,
            plan: &InstallPlan,
            library_dirs: &[PathBuf],
        ) -> Result<PathBuf, ArchiveError> {
            let (stage, cache) = (self.stage(), self.cache());
            install_on(
                plan,
                &Site::new(&stage, &cache),
                &self.job,
                None,
                library_dirs,
            )
        }
    }

    fn mode_of(path: &Path) -> u32 {
        std::fs::metadata(path).unwrap().permissions().mode() & 0o7777
    }

    #[test]
    fn two_archives_end_in_one_payload_with_their_links_and_modes() {
        let release = Release::new();

        let payload = release.install(&release.plan()).unwrap();

        assert_eq!(payload, release.payload());
        for member in [
            "bin/strata",
            "serve/server.py",
            "python/bin/python3",
            "engine/strata",
            "engine/BUILD.json",
            "engine/SYSTEM-LIBS.txt",
        ] {
            assert!(payload.join(member).is_file(), "{member}");
        }
        assert!(
            !payload.join("BUILD.json").exists(),
            "the engine went below engine/"
        );
        assert_eq!(
            std::fs::read_link(payload.join("python/share/terminfo/0/00")).unwrap(),
            Path::new("../a/aterm")
        );
        assert_eq!(
            std::fs::read(payload.join("python/share/terminfo/0/00")).unwrap(),
            b"terminfo"
        );
        assert_eq!(
            std::fs::read_link(payload.join("python/bin/pydoc3")).unwrap(),
            Path::new("pydoc3.12")
        );
        assert_eq!(mode_of(&payload.join("bin/strata")), 0o700);
        assert_eq!(mode_of(&payload.join("engine/libcudart.so.13")), 0o700);
        assert_eq!(mode_of(&payload.join("README.txt")), 0o600);
        let left = std::fs::read_dir(release.stage())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|name| name.ends_with(".download"))
            .collect::<Vec<_>>();
        assert!(
            left.is_empty(),
            "the archives were removed once unpacked: {left:?}"
        );
        assert_eq!(release.control.requests().len(), 1);
        assert_eq!(release.engine.requests().len(), 1);
    }

    #[test]
    fn the_job_tells_which_archive_it_is_on_and_which_check_it_runs() {
        let release = Release::new();

        release.install(&release.plan()).unwrap();

        let last = release.store.snapshots().remove(0);
        assert_eq!(last.stage, JobStage::Validating);
        assert_eq!(last.message, "Checking the engine");
    }

    #[test]
    fn the_checks_run_in_order_and_the_first_failure_is_named() {
        let broken_python = control_members()
            .into_iter()
            .filter(|(header, _)| {
                !header
                    .path()
                    .unwrap()
                    .to_string_lossy()
                    .contains("site-packages/numpy/")
            })
            .collect::<Vec<_>>();
        let release = Release::serving(
            &archive_of(broken_python),
            &archive_of(engine_members(ENGINE_BROKEN)),
            Behavior::Serve { cut: None },
        );

        let error = release.install(&release.plan()).unwrap_err();

        let text = error.to_string();
        assert!(
            text.starts_with("check \"the bundled Python packages\" failed: "),
            "{text}"
        );
        assert!(text.contains("stopped with exit code 1"), "{text}");
    }

    #[test]
    fn a_broken_engine_fails_the_second_check() {
        let release = Release::serving(
            &archive_of(control_members()),
            &archive_of(engine_members(ENGINE_BROKEN)),
            Behavior::Serve { cut: None },
        );

        let error = release.install(&release.plan()).unwrap_err().to_string();

        assert!(
            error.starts_with("check \"the engine\" failed: "),
            "{error}"
        );
    }

    #[test]
    fn a_tree_without_its_program_or_required_file_is_not_installed() {
        let without_server = control_members()
            .into_iter()
            .filter(|(header, _)| header.path().unwrap().to_string_lossy() != "serve/server.py")
            .collect::<Vec<_>>();
        let release = Release::serving(
            &archive_of(without_server),
            &archive_of(engine_members(ENGINE_OK)),
            Behavior::Serve { cut: None },
        );

        let error = release.install(&release.plan()).unwrap_err().to_string();

        assert_eq!(
            error,
            "runtime archive is missing required file serve/server.py"
        );
    }

    #[test]
    fn a_bad_digest_on_the_second_archive_is_named_and_extracts_none_of_it() {
        let mut release = Release::new();
        release.engine_digest = "0".repeat(64);

        let error = release.install(&release.plan()).unwrap_err();

        let ArchiveError::Part {
            number,
            count,
            source,
            ..
        } = &error
        else {
            panic!("{error:?}");
        };
        assert_eq!((*number, *count), (2, 2));
        assert!(matches!(**source, ArchiveError::ChecksumMismatch { .. }));
        let text = error.to_string();
        assert!(
            text.starts_with("archive 2 of 2 (runtime.tar.gz): SHA-256 mismatch: expected 000"),
            "{text}"
        );
        assert!(
            release.payload().join("bin/strata").is_file(),
            "the first archive is unpacked"
        );
        assert!(
            !release.payload().join("engine").exists(),
            "nothing of the second is"
        );
    }

    #[test]
    fn a_bad_digest_on_the_first_archive_fetches_no_second_one() {
        let mut release = Release::new();
        release.control_digest = "0".repeat(64);

        let error = release.install(&release.plan()).unwrap_err().to_string();

        assert!(
            error.starts_with("archive 1 of 2 (runtime.tar.gz): SHA-256 mismatch"),
            "{error}"
        );
        assert!(release.engine.requests().is_empty());
        assert!(
            std::fs::read_dir(release.payload())
                .unwrap()
                .next()
                .is_none(),
            "nothing was unpacked"
        );
    }

    #[test]
    fn a_cancel_between_the_archives_ends_the_install_and_is_not_blamed_on_one() {
        let release = Release::serving(
            &archive_of(control_members()),
            &archive_of(engine_members(ENGINE_OK)),
            Behavior::Gated { first: 16 },
        );
        let plan = release.plan();
        let (stage, job, downloads) = (
            release.stage(),
            release.job.clone(),
            release.cache().directory().to_path_buf(),
        );
        let installing = std::thread::spawn(move || {
            let _loopback = LoopbackHttp::allow();
            let cache = Cache::new(downloads);
            install_on(&plan, &Site::new(&stage, &cache), &job, None, &[])
        });
        wait_until("the second archive to be asked for", PATIENCE, || {
            !release.engine.requests().is_empty()
        });

        release.store.cancel(release.job.id()).unwrap();
        release.engine.release();
        let error = installing.join().unwrap().unwrap_err();

        assert!(
            matches!(error, ArchiveError::Cancelled(Cancelled)),
            "{error:?}"
        );
        assert!(
            release.payload().join("bin/strata").is_file(),
            "the first archive was in"
        );
        assert!(!release.payload().join("engine/strata").exists());
    }

    #[test]
    fn a_hostile_name_in_a_later_archive_is_refused_as_it_is_in_the_first() {
        for name in ["../evil", "engine/../../evil", "/tmp/evil", "x/C:/evil"] {
            let mut members = engine_members(ENGINE_OK);
            members.push(layout_file(name));
            let release = Release::serving(
                &archive_of(control_members()),
                &archive_of(members),
                Behavior::Serve { cut: None },
            );

            let error = release.install(&release.plan()).unwrap_err();

            let ArchiveError::Part { number, source, .. } = &error else {
                panic!("{name}: {error:?}");
            };
            assert_eq!(*number, 2, "{name}");
            assert!(
                matches!(
                    **source,
                    ArchiveError::UnsafePath { .. }
                        | ArchiveError::AbsolutePath { .. }
                        | ArchiveError::DriveLetterPath { .. }
                ),
                "{name}: {source:?}"
            );
            assert!(!release.stage().join("evil").exists(), "{name}");
            assert!(!release.tmp.join("evil").exists(), "{name}");
        }
    }

    fn layout_file(name: &str) -> super::super::archive_tests::TarMember {
        super::super::archive_tests::file(name, 0o644, b"evil")
    }

    #[test]
    fn a_later_archive_cannot_replace_a_file_an_earlier_one_made() {
        let mut members = engine_members(ENGINE_OK);
        members.push(layout_file("bin/strata"));
        let release = Release::serving(
            &archive_of(control_members()),
            &archive_of(members),
            Behavior::Serve { cut: None },
        );
        let mut plan = release.plan();
        parts_of(&mut plan)[1].dest = PathBuf::new();

        let error = release.install(&plan).unwrap_err().to_string();

        assert_eq!(
            error,
            "archive 2 of 2 (runtime.tar.gz): runtime archive entry bin/strata would replace a \
             file or link that is already there"
        );
        let original = std::fs::read(release.payload().join("bin/strata")).unwrap();
        assert_eq!(original, layout::CONTROL_STRATA);
    }

    #[test]
    fn a_later_archive_that_turns_an_earlier_link_outward_is_found_by_the_audit() {
        use super::super::archive_tests::{file, symlink};
        let first = vec![
            file("python/bin/python3", 0o755, b"#!/bin/sh\n"),
            symlink("a/l", "p/../../q"),
        ];
        let second = vec![symlink("a/p", "..")];
        let release = Release::serving(
            &archive_of(first),
            &archive_of(second),
            Behavior::Serve { cut: None },
        );
        let mut plan = release.plan();
        parts_of(&mut plan)[1].dest = PathBuf::new();

        let error = release.install(&plan).unwrap_err().to_string();

        assert_eq!(
            error,
            "runtime archive symbolic link a/l -> p/../../q leads outside the runtime"
        );
    }

    #[test]
    fn a_later_archive_cannot_be_unpacked_below_a_link_an_earlier_one_turned_outward() {
        // After the two links of the first archive, `a/l` reads `<payload>/../q`: the folder
        // `q` beside the payload. The second archive asks to go to `a/l/sub`.
        use super::super::archive_tests::symlink;
        let release = Release::serving(
            &archive_of(vec![symlink("a/l", "p/../../q"), symlink("a/p", "..")]),
            &archive_of(engine_members(ENGINE_OK)),
            Behavior::Serve { cut: None },
        );
        release.tmp.write("stage/q/keep", b"mine");
        let mut plan = release.plan();
        parts_of(&mut plan)[1].dest = PathBuf::from("a/l/sub");

        let error = release.install(&plan).unwrap_err().to_string();

        assert_eq!(
            error,
            "archive 2 of 2 (runtime.tar.gz): runtime archive entry a/l/sub would be written \
             through a symbolic link that leaves the runtime"
        );
        assert!(!release.stage().join("q/sub").exists());
        assert_eq!(
            std::fs::read_dir(release.stage().join("q"))
                .unwrap()
                .count(),
            1,
            "nothing was made beside the payload"
        );
    }

    #[test]
    fn dest_include_and_strip_are_the_parts_own() {
        let release = Release::serving(
            &archive_of(control_members()),
            &archive_of(control_members()),
            Behavior::Serve { cut: None },
        );
        let mut plan = release.plan();
        {
            let parts = parts_of(&mut plan);
            parts[0].include = vec![PathBuf::from("python")];
            parts[1].dest = PathBuf::from("copy");
            parts[1].include = vec![PathBuf::from("bin"), PathBuf::from("VERSION")];
        }
        let InstallSource::Archives {
            required_files,
            checks,
            ..
        } = &mut plan.source
        else {
            panic!("not Archives");
        };
        *required_files = vec![PathBuf::from("copy/bin/strata")];
        checks.truncate(1);

        let payload = release.install(&plan).unwrap();

        assert!(payload.join("python/bin/python3").is_file());
        assert!(
            !payload.join("bin").exists(),
            "the first part took only python/"
        );
        assert!(!payload.join("serve").exists());
        assert!(payload.join("copy/bin/strata").is_file());
        assert!(payload.join("copy/VERSION").is_file());
        assert!(
            !payload.join("copy/python").exists(),
            "the second part took only bin/ and VERSION"
        );
    }

    #[test]
    fn a_part_larger_than_the_size_the_release_states_is_refused() {
        let release = Release::new();
        let mut plan = release.plan();
        parts_of(&mut plan)[1].bytes = Some(64);

        let error = release.install(&plan).unwrap_err().to_string();

        assert_eq!(
            error,
            "archive 2 of 2 (runtime.tar.gz): the archive is larger than the 64 bytes the release states"
        );
    }

    #[test]
    fn a_part_of_exactly_the_stated_size_is_taken() {
        let release = Release::new();
        let mut plan = release.plan();
        let length = archive_of(engine_members(ENGINE_OK)).len() as u64;
        parts_of(&mut plan)[1].bytes = Some(length);

        release.install(&plan).unwrap();
    }

    /// A plan that needs `GLIBCXX_<minimum>`.
    fn needing(release: &Release, minimum: &str) -> InstallPlan {
        let mut plan = release.plan();
        let InstallSource::Archives {
            system_requirements,
            ..
        } = &mut plan.source
        else {
            panic!("not Archives");
        };
        *system_requirements = vec![SystemRequirement::Glibcxx {
            minimum: minimum.into(),
        }];
        plan
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_host_with_an_old_cxx_runtime_is_refused_before_a_byte_is_fetched() {
        use crate::product::glibcxx::glibcxx_tests::{folder, library};
        let release = Release::new();
        let libraries = TempDir::new("parts-libraries");
        let dirs = [folder(&libraries, "lib", &library(&["GLIBCXX_3.4.29"]))];

        let error = release
            .install_with_libraries(&needing(&release, "3.4.30"), &dirs)
            .unwrap_err();

        assert!(
            matches!(error, ArchiveError::SystemRequirement(_)),
            "{error:?}"
        );
        let text = error.to_string();
        assert!(
            text.contains("libstdc++ is too old for the engine"),
            "{text}"
        );
        assert!(text.contains("GLIBCXX_3.4.29 at most"), "{text}");
        assert!(release.control.requests().is_empty());
        assert!(release.engine.requests().is_empty());
        assert!(!release.stage().exists());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_host_without_a_cxx_runtime_is_refused_before_a_byte_is_fetched() {
        let release = Release::new();

        let error = release
            .install_with_libraries(&needing(&release, "3.4.30"), &[])
            .unwrap_err();

        assert!(
            error
                .to_string()
                .starts_with("This system has no libstdc++"),
            "{error}"
        );
        assert!(release.control.requests().is_empty());
        assert!(!release.stage().exists());
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_host_with_a_new_enough_cxx_runtime_installs() {
        use crate::product::glibcxx::glibcxx_tests::{folder, library};
        let release = Release::new();
        let libraries = TempDir::new("parts-libraries");
        let dirs = [folder(&libraries, "lib", &library(&["GLIBCXX_3.4.31"]))];

        release
            .install_with_libraries(&needing(&release, "3.4.30"), &dirs)
            .unwrap();
    }
}
