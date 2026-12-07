//! The row the images switch writes is a row whose launch really does or does not read images:
//! the edit is applied to the fixture catalogs of each engine as text, the result is loaded as the
//! daemon loads a catalog, and `launch::vision::reads` is asked of the launch it builds. A switch
//! that wrote a row the adapter refuses, or one that left the launch reading what it was told to
//! stop reading, fails here.

use super::catalog::row_table;
use super::vision::Change;
use super::vision_edit::{Edit, edit_text};
use crate::backend_kind::BackendKind;
use crate::backends::builds::EngineBuilds;
use crate::config::parse_config;
use crate::launch::LaunchRequest;
use crate::launch::plan::{LaunchPlan, LaunchRole};
use crate::launch::vision::reads;
use std::path::PathBuf;

const CATALOG: &str = include_str!("../../tests/fixtures/catalog.toml");
const FIT_CATALOG: &str = include_str!("../../tests/fixtures/fit-catalog.toml");

/// Whether the launch of `key` in the catalog `text` reads images.
fn reads_in(text: &str, key: &str) -> Option<bool> {
    let config = parse_config(text).expect("the edited catalog loads");
    let request = LaunchRequest {
        model: key.to_owned(),
        preset: "balanced".to_owned(),
        port: None,
        extra_args: Vec::new(),
    };
    let plan = LaunchPlan::resolve(
        &config,
        &EngineBuilds::static_only(),
        &request,
        LaunchRole::Preview,
    )
    .unwrap_or_else(|error| panic!("the edited launch of {key} resolves: {error}"));
    reads(&plan)
}

/// The catalog `text` with the row `key` switched as `change` asks.
fn switched(text: &str, key: &str, kind: BackendKind, change: &Change) -> String {
    let before = row_table(text, key).expect("the row");
    let edit = Edit {
        switch: kind.capabilities().vision,
        change,
        reserve_mib: 2_717,
    };
    edit_text(text, key, &before, &edit)
        .expect("the edit applies")
        .unwrap_or_else(|| text.to_owned())
}

fn on(reader: &str) -> Change {
    Change::On {
        reader: Some(PathBuf::from(reader)),
    }
}

#[test]
fn a_strata_row_without_images_reads_them_once_on_and_stops_when_off() {
    assert_eq!(reads_in(FIT_CATALOG, "strata-auto"), Some(false));

    let with = switched(
        FIT_CATALOG,
        "strata-auto",
        BackendKind::Strata,
        &on("/m/mmproj.gguf"),
    );
    assert_eq!(
        reads_in(&with, "strata-auto"),
        Some(true),
        "on builds a launch with a reader"
    );

    let without = switched(&with, "strata-auto", BackendKind::Strata, &Change::Off);
    assert_eq!(
        reads_in(&without, "strata-auto"),
        Some(false),
        "off stops it"
    );
    assert!(
        without.contains("mmproj = \"/m/mmproj.gguf\""),
        "the reader stays for the next on"
    );
}

#[test]
fn a_strata_row_that_reads_images_by_hand_is_switched_off_and_on_in_place() {
    assert_eq!(reads_in(FIT_CATALOG, "strata-vision"), Some(true));

    let off = switched(
        FIT_CATALOG,
        "strata-vision",
        BackendKind::Strata,
        &Change::Off,
    );
    assert_eq!(reads_in(&off, "strata-vision"), Some(false));

    let again = switched(
        &off,
        "strata-vision",
        BackendKind::Strata,
        &Change::On { reader: None },
    );
    assert_eq!(reads_in(&again, "strata-vision"), Some(true));
}

#[test]
#[cfg_attr(
    windows,
    ignore = "Windows: the expected path is a Unix one; on Windows the parts join with a backslash"
)]
fn a_llama_cpp_row_reads_images_once_it_names_a_reader_and_stops_with_the_typed_off() {
    let schema_2 = format!("schema = 2\n{CATALOG}");
    assert_eq!(reads_in(&schema_2, "llama-test"), Some(false));

    let with = switched(
        &schema_2,
        "llama-test",
        BackendKind::LlamaCpp,
        &on("/m/mmproj.gguf"),
    );
    assert_eq!(reads_in(&with, "llama-test"), Some(true));

    let off = switched(&with, "llama-test", BackendKind::LlamaCpp, &Change::Off);
    assert_eq!(
        reads_in(&off, "llama-test"),
        Some(false),
        "the typed off, the reader still named"
    );

    let back = switched(
        &off,
        "llama-test",
        BackendKind::LlamaCpp,
        &Change::On { reader: None },
    );
    assert_eq!(reads_in(&back, "llama-test"), Some(true));
}

#[test]
fn a_ninfer_row_reads_images_with_the_flag_and_stops_without_it() {
    assert_eq!(reads_in(CATALOG, "ninfer-test"), Some(false));

    let with = switched(
        CATALOG,
        "ninfer-test",
        BackendKind::NInfer,
        &Change::On { reader: None },
    );
    assert_eq!(reads_in(&with, "ninfer-test"), Some(true));

    let off = switched(&with, "ninfer-test", BackendKind::NInfer, &Change::Off);
    assert_eq!(reads_in(&off, "ninfer-test"), Some(false));
}

#[test]
fn a_llama_cpp_row_on_a_catalog_without_schema_2_stops_reading_when_its_key_leaves() {
    // The fixture catalog is the v1 form.
    let with = switched(
        CATALOG,
        "llama-test",
        BackendKind::LlamaCpp,
        &on("/m/mmproj.gguf"),
    );
    assert_eq!(reads_in(&with, "llama-test"), Some(true));

    let off = switched(&with, "llama-test", BackendKind::LlamaCpp, &Change::Off);
    assert_eq!(reads_in(&off, "llama-test"), Some(false));
    assert!(!off.contains("mmproj ="), "the key left the row");

    let back = switched(
        &off,
        "llama-test",
        BackendKind::LlamaCpp,
        &on("/m/mmproj.gguf"),
    );
    assert_eq!(reads_in(&back, "llama-test"), Some(true));
}

#[test]
fn a_llama_cpp_row_that_names_its_reader_by_url_stops_reading_when_off() {
    let by_url = CATALOG.replacen(
        "args = [\"-n\", \"32768\", \"-b\", \"2048\"",
        "args = [\"--mmproj-url\", \"https://example.invalid/mm.gguf\", \"-n\", \"32768\", \"-b\", \"2048\"",
        1,
    );
    assert_ne!(by_url, CATALOG, "the fixture row states the URL now");
    assert_eq!(
        reads_in(&by_url, "llama-test"),
        Some(true),
        "the URL is a reader"
    );

    let off = switched(&by_url, "llama-test", BackendKind::LlamaCpp, &Change::Off);

    assert_eq!(reads_in(&off, "llama-test"), Some(false));
}

#[test]
#[cfg_attr(
    windows,
    ignore = "Windows: the expected path is a Unix one; on Windows the parts join with a backslash"
)]
fn the_row_says_two_requests_at_once_keep_the_reader_on_the_card_as_the_launch_does() {
    use crate::launch::projector::stands_on_card;
    use crate::product::vision::RowView;
    let schema_2 = format!("schema = 2\n{FIT_CATALOG}");
    // Raw `--batch` in the arguments, and the typed `slots` of the profile, which renders as one.
    let raw = |count: u32| {
        schema_2.replace(
            "    \"--vision\",\n]",
            &format!("    \"--vision\", \"--batch\", \"{count}\",\n]"),
        )
    };
    let typed = |count: u32| {
        schema_2.replace(
            "    \"--vision\",\n]",
            &format!("    \"--vision\",\n]\n[models.profile]\nslots = {count}"),
        )
    };
    for (text, together) in [
        (raw(1), false),
        (raw(2), true),
        (raw(4), true),
        (typed(1), false),
        (typed(2), true),
        (typed(4), true),
    ] {
        let config = parse_config(&text).expect("the catalog loads");
        let request = LaunchRequest {
            model: "strata-vision".to_owned(),
            preset: "balanced".to_owned(),
            port: None,
            extra_args: Vec::new(),
        };
        let plan = LaunchPlan::resolve(
            &config,
            &EngineBuilds::static_only(),
            &request,
            LaunchRole::Preview,
        )
        .expect("the launch resolves");
        let row = row_table(&text, "strata-vision").expect("the row");
        let view = RowView::of(&toml::Value::Table(row), std::path::Path::new("/models"));
        assert_eq!(stands_on_card(&plan), together, "the launch: {text}");
        assert_eq!(view.decodes_together(), together, "the row: {text}");
    }
}
