//! What a status publishes about the catalogs, and what the link settles on for it: the pure half
//! of `catalog_link`, with no socket and no thread, so that it runs on every platform. A path the
//! daemon wrote is read the way it travels, as JSON text (a Windows path has its backslashes
//! escaped there), and is used only when it is absolute and plain.

use super::catalog_link::{Held, Published, Refusal, Standing, published_by, settle};
use crate::product::{CatalogBinding, UserCatalog};
use crate::protocol::status::StatusDto;
use serde_json::json;
use std::path::{Path, PathBuf};

/// The status a daemon writes, read back from its JSON as a client reads it.
fn status_of(catalog: &serde_json::Value, user_catalog: &serde_json::Value) -> StatusDto {
    serde_json::from_value(json!({
        "state": "running",
        "configuration": {
            "generation": 1,
            "catalog_path": catalog,
            "local_config_path": null,
            "user_catalog_path": user_catalog,
        }
    }))
    .expect("a status")
}

/// An absolute path of this platform: below `/tmp` here, below a drive on Windows.
fn absolute(name: &str) -> PathBuf {
    std::env::temp_dir().join("ib-catalog-link").join(name)
}

#[test]
fn an_absolute_plain_path_is_the_catalog_and_the_user_catalog_beside_it() {
    let catalog = absolute("inference-brain.models.toml");
    let user = absolute("user/catalog.toml");
    let status = status_of(
        &json!(catalog.display().to_string()),
        &json!(user.display().to_string()),
    );
    assert_eq!(
        published_by(&status),
        Published::Catalog {
            catalog,
            user_catalog: Some(user),
            local_config: None,
        }
    );
}

#[test]
fn a_user_catalog_that_is_not_usable_is_not_published() {
    let catalog = absolute("inference-brain.models.toml");
    let status = status_of(
        &json!(catalog.display().to_string()),
        &json!("relative/user.toml"),
    );
    assert_eq!(
        published_by(&status),
        Published::Catalog {
            catalog,
            user_catalog: None,
            local_config: None,
        },
        "a role has no file to go to, and is refused for it"
    );
}

#[test]
fn a_daemon_that_names_no_catalog_is_told_apart_by_what_it_did_write() {
    let older: StatusDto = serde_json::from_value(json!({"state": "running"})).expect("a status");
    assert_eq!(
        published_by(&older),
        Published::Older,
        "no `configuration`: older than T-09D"
    );
    assert_eq!(
        published_by(&status_of(&json!(null), &json!(null))),
        Published::NoCatalogFile,
        "a `configuration` with a null path: no catalog file"
    );
    assert_eq!(
        published_by(&status_of(&json!(""), &json!(null))),
        Published::NoCatalogFile,
        "an empty path names nothing either"
    );
}

#[test]
fn a_path_that_is_not_absolute_and_plain_is_unusable_with_its_reason() {
    let base = absolute("inference-brain.models.toml");
    let separator = std::path::MAIN_SEPARATOR;
    let cases = [
        ("relative/x.toml".to_owned(), "not an absolute path"),
        ("x.toml".to_owned(), "not an absolute path"),
        (
            format!(
                "{}{separator}..{separator}x.toml",
                base.parent().expect("a parent").display()
            ),
            "a path with a `.` or `..` part",
        ),
        (
            format!(
                "{}{separator}.{separator}x.toml",
                base.parent().expect("a parent").display()
            ),
            "a path with a `.` or `..` part",
        ),
    ];
    for (text, why) in cases {
        assert_eq!(
            published_by(&status_of(&json!(text), &json!(null))),
            Published::Unusable { path: text, why },
        );
    }
}

#[cfg(windows)]
#[test]
fn a_windows_path_crosses_json_with_its_backslashes_and_is_used() {
    let wire = r#"{"state":"running","configuration":{"catalog_path":"C:\\ib-test\\ib.models.toml","user_catalog_path":"C:\\ib-test\\roaming\\inference-brain\\catalog.toml"}}"#;
    let status: StatusDto = serde_json::from_str(wire).expect("a status");
    assert_eq!(
        published_by(&status),
        Published::Catalog {
            catalog: PathBuf::from(r"C:\ib-test\ib.models.toml"),
            user_catalog: Some(PathBuf::from(
                r"C:\ib-test\roaming\inference-brain\catalog.toml"
            )),
            local_config: None,
        }
    );
}

fn on(catalog: &Path, user_catalog: UserCatalog) -> CatalogBinding {
    CatalogBinding {
        catalog: catalog.to_path_buf(),
        user_catalog,
        local_config: None,
    }
}

#[test]
fn a_catalog_the_daemon_names_is_bound_whoever_started_the_daemon() {
    let own = absolute("own.toml");
    let named = absolute("named.toml");
    let user = absolute("user.toml");
    for held in [Held::Ours, Held::Foreign, Held::Nobody] {
        let published = Published::Catalog {
            catalog: named.clone(),
            user_catalog: Some(user.clone()),
            local_config: None,
        };
        assert_eq!(
            settle(Some(published), held, &own),
            (
                Standing::Named,
                Some(on(&named, UserCatalog::Named(user.clone())))
            ),
            "{held:?}"
        );
    }
}

#[test]
fn a_daemon_this_core_started_that_names_nothing_usable_runs_on_the_file_of_app_toml() {
    let own = absolute("own.toml");
    let unusable = Published::Unusable {
        path: "x".into(),
        why: "not an absolute path",
    };
    for published in [
        Some(Published::Older),
        Some(Published::NoCatalogFile),
        Some(unusable),
    ] {
        assert_eq!(
            settle(published.clone(), Held::Ours, &own),
            (Standing::Own, Some(on(&own, UserCatalog::Unknown))),
            "{published:?}"
        );
    }
}

#[test]
fn a_look_that_got_no_answer_leaves_the_binding_where_it_was() {
    let own = absolute("own.toml");
    for held in [Held::Ours, Held::Nobody] {
        assert_eq!(
            settle(None, held, &own),
            (Standing::Own, None),
            "a slow daemon does not move the window off its file ({held:?})"
        );
    }
    assert_eq!(
        settle(None, Held::Foreign, &own),
        (Standing::Refused(Refusal::Silent), None),
        "an attached daemon that is gone is refused, and the window still shows its file"
    );
}

#[test]
fn a_daemon_somebody_else_started_is_refused_with_the_reason_it_gives() {
    let own = absolute("own.toml");
    let unusable = Published::Unusable {
        path: "x".into(),
        why: "not an absolute path",
    };
    let cases = [
        (Some(Published::Older), Refusal::Older),
        (Some(Published::NoCatalogFile), Refusal::NoCatalogFile),
        (
            Some(unusable),
            Refusal::Unusable {
                path: "x".into(),
                why: "not an absolute path",
            },
        ),
    ];
    for held in [Held::Foreign] {
        for (published, refusal) in cases.clone() {
            let (standing, binding) = settle(published, held, &own);
            assert_eq!(standing, Standing::Refused(refusal));
            assert_eq!(binding, Some(on(&own, UserCatalog::Unknown)));
        }
    }
    // an answer with no handle at all is a daemon somebody else started after ours exited
    assert_eq!(
        settle(Some(Published::Older), Held::Nobody, &own).0,
        Standing::Refused(Refusal::Older)
    );
}

#[cfg(unix)]
mod on_unix {
    use super::super::catalog_link::ensure_rewritable;
    use crate::desktop::error::DesktopError;
    use crate::platform::fs::{effective_uid, use_effective_uid};
    use crate::testkit::TempDir;

    #[test]
    fn a_file_of_another_user_is_not_ours_to_rewrite() {
        let tmp = TempDir::new("link-not-ours");
        let catalog = tmp.write("catalog.toml", "[settings]\n");
        assert!(ensure_rewritable(&catalog).is_ok(), "our own file is");
        // the file was made by the real user; this thread claims to be somebody else
        let someone_else = use_effective_uid(effective_uid().wrapping_add(1));
        match ensure_rewritable(&catalog) {
            Err(DesktopError::CatalogNotOurs { path }) => assert_eq!(path, catalog),
            other => panic!("a catalog of another user keeps its owner: {other:?}"),
        }
        drop(someone_else);
    }

    #[test]
    fn a_symlink_is_judged_by_the_file_it_points_at() {
        let tmp = TempDir::new("link-symlink");
        let target = tmp.write("dotfiles/catalog.toml", "[settings]\n");
        let link = tmp.join("catalog.toml");
        std::os::unix::fs::symlink(&target, &link).expect("a link");
        assert!(ensure_rewritable(&link).is_ok());
    }
}

#[test]
fn the_daemons_configuration_generation_is_a_change_only_when_it_moves_after_the_first_look() {
    let watch = super::catalog_link::GenerationWatch::default();

    assert!(!watch.moved(None), "a status with none says nothing");
    assert!(!watch.moved(Some(4)), "the first one seen is a start");
    assert!(!watch.moved(Some(4)), "the same again is no change");
    assert!(
        !watch.moved(None),
        "and a status with none does not forget it"
    );
    assert!(watch.moved(Some(5)), "the daemon reloaded");
    assert!(!watch.moved(Some(5)));
}
