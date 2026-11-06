//! `[settings].backend_memory_high_mib` of the local overlay: the memory level, in MiB, above which
//! the kernel throttles the systemd scope each backend runs in (`platform::scope`). A fact of this
//! machine, so the overlay may name it and the committed catalog may not.
use super::*;
use crate::testkit::TempDir;
use std::fs;

const CATALOG: &str = include_str!("../../tests/fixtures/catalog.toml");

/// The fixture catalog loaded from a directory, with `overlay` as the local overlay beside it.
fn load(overlay: Option<&str>) -> Result<Config, ConfigError> {
    let temp = TempDir::new("backend-scope");
    let catalog = temp.join("inference-brain.models.toml");
    fs::write(&catalog, CATALOG).unwrap();
    if let Some(text) = overlay {
        fs::write(temp.join("inference-brain.local.toml"), text).unwrap();
    }
    Config::load_with_env(&catalog, |_| None)
}

#[test]
fn without_the_key_no_level_is_set() {
    for overlay in [None, Some(""), Some("[settings]\nthreads = 4\n")] {
        let config = load(overlay).unwrap();
        assert_eq!(config.host.backend_memory_high_mib, None, "{overlay:?}");
    }
}

#[test]
fn the_overlay_names_the_level_in_mebibytes() {
    let config = load(Some("[settings]\nbackend_memory_high_mib = 49152\n")).unwrap();

    assert_eq!(config.host.backend_memory_high_mib, Some(49152));
    // the other host settings are untouched by it
    assert_eq!(config.host.gpu, None);
    assert_eq!(config.host.threads, None);
}

#[test]
fn a_level_of_zero_or_a_word_is_refused_with_the_key_named() {
    for bad in ["0", "-5", "\"lots\"", "1.5"] {
        let error = load(Some(&format!(
            "[settings]\nbackend_memory_high_mib = {bad}\n"
        )))
        .expect_err(bad);
        assert!(
            error.to_string().contains("backend_memory_high_mib"),
            "{bad}: {error}"
        );
    }
}

#[test]
fn the_catalog_cannot_name_it() {
    let in_catalog = CATALOG.replacen(
        "[settings]\n",
        "[settings]\nbackend_memory_high_mib = 1024\n",
        1,
    );

    assert!(parse_config(&in_catalog).is_err());
}
