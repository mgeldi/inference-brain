//! The catalog rules of the archived state and the recorded origin: what a row with
//! `[models.archive]` reads as, what the loader refuses because of it, and what every reader keeps
//! seeing. The catalogs are synthetic texts; no file is read and no model is launched.

use super::{Config, ConfigError, ModelSource, parse_config};

/// The archived state of the third row, as the text writes it.
const ARCHIVE: &str =
    "[models.archive]\narchived_at = \"2026-11-04T09:12:31Z\"\nfreed_bytes = 4096\n";
/// The origin of the third row, as the text writes it.
const SOURCE: &str = "[models.source]\nrepo = \"someone/something\"\nrevision = \"aabbcc\"\nfiles = [\"something-f16.gguf\"]\nsha256 = [\"e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855\"]\n";

/// A catalog of the rows `alpha`, `beta` and `gamma`. When `archived` names a key, **that** row
/// carries `[models.archive]`; `origin` adds a `[models.source]` table to it as well.
fn catalog(archived: Option<&str>, origin: bool) -> String {
    let tables = match (archived, origin) {
        (Some(_), true) => format!("{ARCHIVE}{SOURCE}"),
        (Some(_), false) => ARCHIVE.to_owned(),
        (None, _) => String::new(),
    };
    let row = |key: &str, hint: &str| {
        let extra = if archived == Some(key) {
            tables.as_str()
        } else {
            ""
        };
        format!(
            "[[models]]\nkey = \"{key}\"\nfile = \"{key}.gguf\"\nalias = \"{key},{key}alias\"\npurpose = \"test\"\ncontext = 8192\nquant = \"Q4\"\nkv = \"q8_0\"\nbackend = \"llama-cpp\"\nbackend_kind = \"llama-cpp\"\nhint = \"{hint}\"\nargs = []\n{extra}\n"
        )
    };
    format!(
        "schema = 2\n\n[settings]\ndefault_model = \"alpha\"\nfallback_model = \"beta\"\ndefault_preset = \"balanced\"\ndefault_port = 18081\nmodel_dir = \"models\"\n\n[backends.llama-cpp]\nkind = \"llama-cpp\"\nprogram = \"bin/server\"\n\n[presets.balanced]\nargs = []\n\n{}{}{}",
        row("alpha", "the first"),
        row("beta", "the fallback"),
        row("gamma", "a card of a model that is gone"),
    )
}

/// `text` with a `[roles]` table whose `coder` role names the row `gamma`.
fn with_role(text: &str) -> String {
    format!("{text}\n[roles]\ncoder = {{ model = \"gamma\" }}\n")
}

/// `text` with the row `key` naming a projector of its own.
fn with_projector(text: &str, key: &str) -> String {
    text.replace(
        &format!("key = \"{key}\"\nfile = \"{key}.gguf\""),
        &format!("key = \"{key}\"\nfile = \"{key}.gguf\"\nmmproj = \"{key}-mmproj.gguf\""),
    )
}

/// `text` with its `archived_at` value replaced by `value`, written as the file would state it.
fn with_timestamp(text: &str, value: &str) -> String {
    text.replace(
        "archived_at = \"2026-11-04T09:12:31Z\"",
        &format!("archived_at = {value}"),
    )
}

#[test]
fn an_archived_row_reads_as_archived_with_its_date_and_freed_bytes() {
    let config = parse_config(&catalog(Some("gamma"), true)).expect("the synthetic catalog loads");
    let row = config.model("gamma").expect("the card is listed");
    assert!(row.is_archived(), "the table is the state");
    let archive = row.archive.clone().expect("the archive table");
    assert_eq!(archive.archived_at, "2026-11-04T09:12:31Z");
    assert_eq!(archive.freed_bytes, 4096);
    let source = row.source.clone().expect("the recorded origin");
    assert_eq!(source.repo, "someone/something");
    assert_eq!(source.revision.as_deref(), Some("aabbcc"));
    assert_eq!(source.files, ["something-f16.gguf"]);
    assert_eq!(source.sha256.len(), 1);
    let live = config.model("alpha").expect("a live row");
    assert!(
        !live.is_archived() && live.source.is_none(),
        "a row without the tables is a live model with no origin"
    );
}

#[test]
fn an_archived_default_model_is_refused_by_name() {
    let text = catalog(Some("gamma"), false)
        .replace("default_model = \"alpha\"", "default_model = \"gamma\"");
    let error = parse_config(&text).expect_err("a card cannot be the model the catalog starts");
    assert!(
        matches!(&error, ConfigError::DefaultModelArchived { model } if model == "gamma"),
        "{error}"
    );
    assert!(error.to_string().contains("archived"), "{error}");
}

#[test]
fn an_archived_default_named_by_its_alias_is_refused_too() {
    // `default_model` names a row by any name the catalog resolves, so the alias of a card cannot
    // smuggle it into the setting: the refusal names the row the alias resolved to.
    let text = catalog(Some("gamma"), false).replace(
        "default_model = \"alpha\"",
        "default_model = \"gammaalias\"",
    );
    let error = parse_config(&text).expect_err("the alias resolves to the card");
    assert!(
        matches!(&error, ConfigError::DefaultModelArchived { model } if model == "gamma"),
        "{error}"
    );
}

#[test]
fn an_archived_fallback_model_is_refused_by_name() {
    let error = parse_config(&catalog(Some("beta"), false))
        .expect_err("a card cannot be the model a start falls back to");
    assert!(
        matches!(&error, ConfigError::FallbackModelArchived { model } if model == "beta"),
        "{error}"
    );
}

#[test]
fn a_role_naming_a_card_is_a_warning_and_no_refusal() {
    // The doctor warns (its own test); the loader keeps the catalog, because a role of a card is a
    // name that routes to nothing, not a catalog that cannot load.
    let config: Config = parse_config(&with_role(&catalog(Some("gamma"), false)))
        .expect("a role naming a card loads");
    let warnings = config.roles_naming_archived();
    assert_eq!(warnings.len(), 1, "the role of the card is the one warning");
    assert_eq!(warnings[0].0.name, "coder");
    assert_eq!(warnings[0].1.key, "gamma");
    assert!(
        parse_config(&with_role(&catalog(None, false)))
            .expect("a role naming a live row loads")
            .roles_naming_archived()
            .is_empty(),
        "a role of a live row says nothing"
    );
}

#[test]
fn a_digest_list_that_does_not_match_the_files_is_refused() {
    let text = catalog(Some("gamma"), true).replace(
        "files = [\"something-f16.gguf\"]",
        "files = [\"something-f16.gguf\", \"something-q4.gguf\"]",
    );
    let error = parse_config(&text).expect_err("one digest per file, or none");
    assert!(
        matches!(&error, ConfigError::SourceDigestCount { key, files, digests }
            if key == "gamma" && *files == 2 && *digests == 1),
        "{error}"
    );
}

#[test]
fn a_timestamp_that_is_no_utc_second_is_refused() {
    for value in [
        "\"2026-11-04 09:12:31Z\"",
        "\"2026-11-04T09:12:31\"",
        "\"2026-11-04T09:12:31+02:00\"",
        "\"2026-13-04T09:12:31Z\"",
        "\"yesterday\"",
    ] {
        let error = parse_config(&with_timestamp(&catalog(Some("gamma"), false), value))
            .expect_err("the field states a UTC second, and says so when it does not");
        assert!(
            matches!(&error, ConfigError::ArchivedTimestamp { key, .. } if key == "gamma"),
            "{value}: {error}"
        );
    }
    // The fractional form is the same instant, and a card written with it is a card.
    parse_config(&with_timestamp(
        &catalog(Some("gamma"), false),
        "\"2026-11-04T09:12:31.500Z\"",
    ))
    .expect("the fractional second loads");
}

#[test]
fn a_start_refuses_the_card_under_every_name_that_finds_it() {
    let config = parse_config(&catalog(Some("gamma"), false)).expect("the catalog loads");
    for name in ["gamma", "gammaalias", "gamma.gguf"] {
        let error = config
            .launchable_model(name)
            .expect_err("a card is not a model a start may name");
        assert!(
            matches!(&error, ConfigError::ModelArchived { model } if model == "gamma"),
            "{name}: {error}"
        );
    }
    assert_eq!(
        config
            .launchable_model("alpha")
            .expect("a live row starts")
            .key,
        "alpha"
    );
    assert_eq!(
        config
            .launchable_model("alphaalias")
            .expect("the alias of a live row starts")
            .key,
        "alpha"
    );
}

#[test]
fn a_reader_that_lists_the_catalog_still_resolves_the_card() {
    // The refusal belongs to a start. A listing asks `resolve_model` and sees the row, because a
    // card is a fact of the catalog and `GET /models` is where a person reads it.
    let config = parse_config(&catalog(Some("gamma"), true)).expect("the catalog loads");
    let row = config.resolve_model("gamma").expect("the card resolves");
    assert_eq!(row.file, "gamma.gguf");
    assert_eq!(config.archived_count(), 1);
    assert_eq!(
        config
            .archived()
            .iter()
            .map(|row| row.key.as_str())
            .collect::<Vec<_>>(),
        ["gamma"]
    );
}

#[test]
fn the_projector_of_a_card_is_no_missing_file() {
    // A live row whose projector is not on disk is a fact the diagnosis names. The same row
    // archived is not: the projector went with the weights, which is the state the owner chose.
    let live = parse_config(&with_projector(&catalog(None, false), "beta"))
        .expect("a live row with a projector loads");
    assert_eq!(
        live.missing_mmproj_files()
            .iter()
            .map(|(key, _)| key.as_str())
            .collect::<Vec<_>>(),
        ["beta"],
        "a projector that is not there is a fact of a live row"
    );
    let card = parse_config(&with_projector(&catalog(Some("gamma"), false), "gamma"))
        .expect("the card with a projector loads");
    assert!(
        card.missing_mmproj_files().is_empty(),
        "the projector of a card went with its weights, so the diagnosis does not flag it"
    );
}

#[test]
fn an_origin_of_no_revision_and_no_digest_is_a_recorded_origin() {
    let text = catalog(Some("gamma"), true)
        .replace("revision = \"aabbcc\"\n", "")
        .replace(
            "sha256 = [\"e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855\"]\n",
            "",
        );
    let config = parse_config(&text).expect("repo and files are the whole record");
    let source: &ModelSource = config
        .model("gamma")
        .and_then(|row| row.source.as_ref())
        .expect("the origin is read");
    assert_eq!(source.repo, "someone/something");
    assert_eq!(source.revision, None);
    assert!(source.sha256.is_empty());
    assert!(source.digests_match_files(), "no digest matches any file");
}
