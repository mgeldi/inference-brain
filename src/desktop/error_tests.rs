//! Which refusals a window words for itself instead of showing the sentence of the core.

use super::DesktopError;
use std::path::PathBuf;

fn socket() -> PathBuf {
    PathBuf::from("/run/example/control.sock")
}

fn catalog() -> PathBuf {
    PathBuf::from("/opt/example/catalog.toml")
}

#[test]
fn the_refusals_of_the_catalog_fall_in_five_ways_a_window_words() {
    use super::CatalogRefusal::{File, Foreign, Missing, Moved, Silent};
    let rows = [
        (
            DesktopError::AttachedCatalogUnknown {
                socket: socket(),
                catalog: catalog(),
            },
            Foreign,
        ),
        (
            DesktopError::DaemonWithoutCatalogFile { socket: socket() },
            Foreign,
        ),
        (
            DesktopError::CatalogPathUnusable {
                socket: socket(),
                path: "catalog.toml".to_owned(),
                why: "relative",
            },
            Foreign,
        ),
        (
            DesktopError::UserCatalogUnknown { socket: socket() },
            Foreign,
        ),
        (DesktopError::CatalogNotOurs { path: catalog() }, File),
        (DesktopError::CatalogReadOnly { path: catalog() }, File),
        (
            DesktopError::AttachedDaemonSilent { socket: socket() },
            Silent,
        ),
        (
            DesktopError::CatalogMoved {
                from: catalog(),
                to: PathBuf::from("/opt/example/other.toml"),
            },
            Moved,
        ),
        (DesktopError::CatalogMissing { path: catalog() }, Missing),
    ];
    for (refusal, way) in rows {
        assert_eq!(refusal.catalog_refusal(), Some(way), "{refusal}");
    }
}

#[test]
fn every_other_refusal_keeps_its_own_sentence() {
    let others = [
        DesktopError::Refused {
            action: "request",
            reason: "a raw control request is not part of what a window may ask for",
        },
        DesktopError::AlreadyStopping,
        DesktopError::NoDaemonStart {
            reason: "this window was opened to attach only",
        },
    ];
    for refusal in others {
        assert_eq!(refusal.catalog_refusal(), None, "{refusal}");
    }
}
