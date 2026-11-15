//! The three archive actions on the service's catalog doors: every refusal happens with the file
//! byte-identical, the write is the byte-preserving one, the delete reaches only what the row owns
//! inside the model directory, and the result says what went, what stayed and why.
//!
//! The catalogs are synthetic, the model directory is a folder of the test's own `TempDir` (named by
//! an absolute `model_dir`, so no path rule of the loader is being tested here), and the validator is
//! the fixture's: `AcceptAll`, and a rejecting one where the refusal of a candidate is the point. No
//! daemon is contacted: the model that "runs" is the status the service holds, as every other action
//! test states it.

use super::archiving::ArchiveError;
use super::profile_edit_tests::AcceptAll;
use super::*;
use crate::product::types::ArchiveSource;
use crate::testkit::TempDir;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

/// The three shards of a split GGUF, named as the artifact rule expands them.
const SHARD_ONE: &str = "split-00001-of-00003.gguf";
const SHARD_TWO: &str = "split-00002-of-00003.gguf";
const SHARD_THREE: &str = "split-00003-of-00003.gguf";

/// A catalog of `alpha` (the default), `beta` (the fallback) and `gamma` (a card), with a comment at
/// the top of the file and one inside the first row. `model_dir` is the folder `dir`.
fn catalog(dir: &Path) -> String {
    format!(
        "# the card catalog\nschema = 2\n\n[settings]\ndefault_model = \"alpha\"\nfallback_model = \"beta\"\ndefault_preset = \"balanced\"\ndefault_port = 18081\nmodel_dir = \"{}\"\n\n[backends.llama-cpp]\nkind = \"llama-cpp\"\nprogram = \"bin/server\"\n\n[presets.balanced]\nargs = []\n\n# the model that runs\n[[models]]\nkey = \"alpha\"\nfile = \"alpha.gguf\"\nalias = \"alpha\"\npurpose = \"test\"\ncontext = 8192\nquant = \"Q4\"\nkv = \"q8_0\"\nbackend = \"llama-cpp\"\nbackend_kind = \"llama-cpp\"\nhint = \"the first\"\nargs = [] # keep this comment\n\n[[models]]\nkey = \"beta\"\nfile = \"beta.gguf\"\nalias = \"beta\"\npurpose = \"test\"\ncontext = 8192\nquant = \"Q4\"\nkv = \"q8_0\"\nbackend = \"llama-cpp\"\nbackend_kind = \"llama-cpp\"\nhint = \"the fallback\"\nargs = []\n\n[[models]]\nkey = \"gamma\"\nfile = \"gamma.gguf\"\nalias = \"gamma\"\npurpose = \"test\"\ncontext = 8192\nquant = \"Q4\"\nkv = \"q8_0\"\nbackend = \"llama-cpp\"\nbackend_kind = \"llama-cpp\"\nhint = \"a card\"\nargs = []\n",
        dir.display()
    )
}

/// `text` with one row per pair, each naming the file it is given.
fn with_rows(text: &str, rows: &[(&str, &str)]) -> String {
    let added = rows
        .iter()
        .map(|(key, file)| {
            format!(
                "\n[[models]]\nkey = \"{key}\"\nfile = \"{file}\"\nalias = \"{key}\"\npurpose = \"test\"\ncontext = 8192\nquant = \"Q4\"\nkv = \"q8_0\"\nbackend = \"llama-cpp\"\nbackend_kind = \"llama-cpp\"\nhint = \"a row\"\nargs = []\n"
            )
        })
        .collect::<String>();
    format!("{text}{added}")
}

/// The fixture: a service, the catalog it edits, and the model directory that catalog names.
struct Cards {
    tmp: TempDir,
    service: ProductService,
    catalog: PathBuf,
    models: PathBuf,
}

impl Cards {
    /// A service on a catalog of the three rows, with a validator that accepts.
    fn on() -> Self {
        Self::built(catalog, Arc::new(AcceptAll))
    }

    /// A service on the catalog `makes` writes, built once the fixture knows its model directory.
    fn made(makes: impl Fn(&Path) -> String) -> Self {
        Self::built(makes, Arc::new(AcceptAll))
    }

    /// [`Cards::text`] with the validator the case needs.
    fn validator(makes: impl Fn(&Path) -> String, validator: Arc<dyn CatalogValidator>) -> Self {
        Self::built(makes, validator)
    }

    fn built(makes: impl Fn(&Path) -> String, validator: Arc<dyn CatalogValidator>) -> Self {
        let tmp = TempDir::new("product-archive");
        let models = tmp.join("models");
        std::fs::create_dir_all(&models).expect("the model directory");
        let text = makes(&models);
        let catalog = tmp.write("catalog.toml", &text);
        let mut paths = ProductPaths::from_root(tmp.join("app"));
        paths.catalog = catalog.clone();
        let service =
            ProductService::open_with_validator(paths, "unused-control-binary".into(), validator)
                .expect("a service");
        Self {
            tmp,
            service,
            catalog,
            models,
        }
    }

    /// A weights file of `bytes` bytes in the model directory.
    fn weight(&self, name: &str, bytes: u64) -> PathBuf {
        let path = self.models.join(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("the folder of the file");
        }
        std::fs::File::create(&path)
            .and_then(|file| file.set_len(bytes))
            .expect("a weights file");
        path
    }

    /// A directory artifact: `name`, with two members of 10 and 6 bytes.
    fn directory(&self, name: &str) -> PathBuf {
        let path = self.models.join(name);
        std::fs::create_dir_all(path.join("layers")).expect("the directory artifact");
        std::fs::write(path.join("model.json"), "{}").expect("a member");
        std::fs::write(path.join("layers/0.bin"), "012345").expect("a member");
        path
    }

    /// The catalog file as bytes.
    fn bytes(&self) -> Vec<u8> {
        std::fs::read(&self.catalog).expect("the catalog file")
    }

    /// The catalog file as text.
    fn text(&self) -> String {
        String::from_utf8(self.bytes()).expect("a UTF-8 catalog")
    }

    /// Says that the daemon runs `key`, as the refresh of a status does.
    fn running(&self, key: &str) {
        self.service.inner.snapshot.lock_recover().status = Some(json!({"current_model": key}));
    }

    /// One action, run to its end on the service's own binding.
    fn run(&self, action: ProductAction) -> Result<(Value, String), ProductError> {
        let job = self
            .service
            .inner
            .jobs
            .create("test", self.tmp.join("job.log"));
        self.service.run_action(action, &job)
    }

    /// The refusal of one action.
    fn refused(&self, action: ProductAction) -> ProductError {
        self.run(action).expect_err("the action is refused")
    }

    /// The catalog as the daemon loads it: the rows, with the state the write made.
    fn loaded(&self) -> Config {
        crate::config::parse_config(&self.text()).expect("the catalog the action wrote loads")
    }
}

/// The archive of one card, with no origin.
fn archive(key: &str) -> ProductAction {
    ProductAction::ArchiveModel {
        key: key.into(),
        source: None,
    }
}

/// The archive of one card, with an origin the owner confirmed.
fn archive_with_origin(key: &str) -> ProductAction {
    ProductAction::ArchiveModel {
        key: key.into(),
        source: Some(ArchiveSource {
            repo: "someone/something".into(),
            revision: Some("aabbcc".into()),
            files: vec!["something.gguf".into()],
            sha256: vec!["e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855".into()],
        }),
    }
}

/// The bulk archive of `keys`.
fn archive_all(keys: &[&str]) -> ProductAction {
    ProductAction::ArchiveModels {
        keys: keys.iter().map(|key| (*key).to_owned()).collect(),
    }
}

/// The unarchive of one card.
fn unarchive(key: &str) -> ProductAction {
    ProductAction::UnarchiveModel { key: key.into() }
}

#[test]
fn a_key_the_catalog_has_no_row_for_is_refused_with_the_file_unchanged() {
    let cards = Cards::on();
    cards.weight("alpha.gguf", 10);
    let before = cards.bytes();
    let error = cards.refused(archive("nothing"));
    assert!(
        refusal(&error).contains("model `nothing` is not in the catalog"),
        "{error}"
    );
    assert_eq!(cards.bytes(), before, "a refusal writes nothing");
    assert!(
        cards.models.join("alpha.gguf").exists(),
        "and deletes nothing"
    );
}

#[test]
fn the_default_and_the_fallback_are_refused_and_the_file_stays_byte_identical() {
    let cards = Cards::on();
    cards.weight("alpha.gguf", 10);
    cards.weight("beta.gguf", 10);
    for (key, expected) in [("alpha", "default model"), ("beta", "fallback model")] {
        let before = cards.bytes();
        let error = refusal(&cards.refused(archive(key)));
        assert!(error.contains(key) && error.contains(expected), "{error}");
        assert_eq!(cards.bytes(), before, "{key}: a refusal writes nothing");
    }
    assert!(
        cards.models.join("alpha.gguf").exists() && cards.models.join("beta.gguf").exists(),
        "the weights of the two settings are untouched"
    );
}

#[test]
fn the_model_the_daemon_runs_is_refused() {
    let cards = Cards::on();
    let weight = cards.weight("gamma.gguf", 4096);
    cards.running("gamma");
    let before = cards.bytes();
    let error = refusal(&cards.refused(archive("gamma")));
    assert!(error.contains("is the model the daemon runs"), "{error}");
    assert_eq!(cards.bytes(), before);
    assert!(weight.exists(), "the running model's weights are untouched");
}

#[test]
fn a_card_archived_twice_is_refused() {
    let cards = Cards::on();
    cards.weight("gamma.gguf", 100);
    cards
        .run(archive("gamma"))
        .expect("the first archive goes through");
    let before = cards.bytes();
    let error = refusal(&cards.refused(archive("gamma")));
    assert!(error.contains("archived already"), "{error}");
    assert_eq!(cards.bytes(), before);
}

#[test]
fn an_unarchive_of_a_row_that_was_never_archived_is_refused() {
    let cards = Cards::on();
    cards.weight("gamma.gguf", 10);
    let before = cards.bytes();
    let error = refusal(&cards.refused(unarchive("gamma")));
    assert!(error.contains("is not archived"), "{error}");
    assert_eq!(cards.bytes(), before);
}

#[test]
fn archiving_deletes_the_file_writes_the_state_and_reports_the_bytes() {
    let cards = Cards::on();
    let weight = cards.weight("gamma.gguf", 4096);
    let (result, words) = cards
        .run(archive("gamma"))
        .expect("the archive goes through");
    assert_eq!(result["archived"], json!("gamma"), "{result}");
    assert_eq!(result["freed_bytes"], json!(4096u64), "{result}");
    assert!(
        result["archived_at"]
            .as_str()
            .is_some_and(|at| at.ends_with('Z') && at.contains('T')),
        "{result}"
    );
    assert_eq!(
        result["deleted"].as_array().map(Vec::len),
        Some(1),
        "{result}"
    );
    assert_eq!(result["kept"].as_array().map(Vec::len), Some(0), "{result}");
    assert!(words.contains("4.0 KiB freed"), "{words}");
    assert!(!weight.exists(), "the card's weights file is deleted");
    let text = cards.text();
    assert!(
        text.contains("[models.archive]\narchived_at = ") && text.contains("freed_bytes = 4096"),
        "the state is in the row: {text}"
    );
    assert!(
        text.contains("args = [] # keep this comment"),
        "the row's comment stays: {text}"
    );
    assert!(
        text.contains("# the card catalog\nschema = 2"),
        "the file's first comment stays: {text}"
    );
    assert!(
        text.contains("key = \"alpha\"") && text.contains("key = \"beta\""),
        "the other rows are the rows they were: {text}"
    );
    let row = cards
        .loaded()
        .model("gamma")
        .expect("the row is listed")
        .clone();
    assert!(
        row.is_archived(),
        "the catalog the write made reads the state"
    );
    assert_eq!(row.archive.expect("the state").freed_bytes, 4096);
}

#[test]
fn a_file_another_live_card_uses_stays_and_is_named_as_shared() {
    // D1: two cards, one file. Archiving one archives the card, not the weights.
    let cards = Cards::made(|dir| with_rows(&catalog(dir), &[("delta", "gamma.gguf")]));
    let weight = cards.weight("gamma.gguf", 4096);
    let (result, words) = cards
        .run(archive("gamma"))
        .expect("the archive goes through");
    assert!(weight.exists(), "the file the other card uses stays");
    assert_eq!(result["freed_bytes"], json!(0u64), "{result}");
    assert_eq!(
        result["deleted"].as_array().map(Vec::len),
        Some(0),
        "{result}"
    );
    let kept = result["kept"].as_array().expect("the kept list");
    assert_eq!(kept.len(), 1, "{result}");
    assert_eq!(kept[0]["kept"], json!("shared"), "{result}");
    assert_eq!(kept[0]["cards"], json!(["delta"]), "{result}");
    assert!(words.contains("kept 1 file that delta uses"), "{words}");
    let loaded = cards.loaded();
    assert!(loaded.model("gamma").is_some_and(|row| row.is_archived()));
    assert!(loaded.model("delta").is_some_and(|row| !row.is_archived()));
    // The last live user of a file goes: the file goes with it.
    cards
        .run(archive("delta"))
        .expect("the last live card of the file archives");
    assert!(
        !weight.exists(),
        "the last user of a file archived takes the file with it"
    );
}

#[test]
fn every_shard_of_a_split_gguf_is_the_artifact_of_its_row() {
    // A split GGUF is one artifact: the row that names one shard owns all three, and the archive
    // that deletes it deletes every shard and counts the bytes of all three.
    let cards = Cards::made(|dir| with_rows(&catalog(dir), &[("split", SHARD_ONE)]));
    cards.weight(SHARD_ONE, 10);
    cards.weight(SHARD_TWO, 20);
    cards.weight(SHARD_THREE, 30);
    let (result, words) = cards
        .run(archive("split"))
        .expect("the row of a split GGUF archives");
    assert_eq!(result["freed_bytes"], json!(60u64), "{result}");
    assert_eq!(
        result["deleted"].as_array().map(Vec::len),
        Some(3),
        "{result}"
    );
    assert_eq!(result["kept"].as_array().map(Vec::len), Some(0), "{result}");
    for shard in [SHARD_ONE, SHARD_TWO, SHARD_THREE] {
        assert!(
            !cards.models.join(shard).exists(),
            "{shard} went with its row"
        );
    }
    assert!(words.contains("freed"), "{words}");
}

#[test]
fn a_split_gguf_two_cards_use_stays_whole_until_the_last_of_them_goes() {
    // D1 on a split artifact: two rows of the same split GGUF use the same three files, so the
    // first archive keeps all three and names the other card, and the last one takes them.
    let cards =
        Cards::made(|dir| with_rows(&catalog(dir), &[("split", SHARD_ONE), ("other", SHARD_TWO)]));
    cards.weight(SHARD_ONE, 10);
    cards.weight(SHARD_TWO, 20);
    cards.weight(SHARD_THREE, 30);
    let (result, words) = cards
        .run(archive("split"))
        .expect("the first card of the split GGUF");
    assert_eq!(
        result["freed_bytes"],
        json!(0u64),
        "{result}: nothing of a shared artifact goes"
    );
    assert_eq!(
        result["deleted"].as_array().map(Vec::len),
        Some(0),
        "{result}"
    );
    let kept = result["kept"].as_array().expect("the kept list");
    assert_eq!(
        kept.len(),
        3,
        "{result}: every shard is listed with its reason"
    );
    for part in kept {
        assert_eq!(part["kept"], json!("shared"), "{result}");
        assert_eq!(part["cards"], json!(["other"]), "{result}");
    }
    assert!(words.contains("kept 3 files that other uses"), "{words}");
    for shard in [SHARD_ONE, SHARD_TWO, SHARD_THREE] {
        assert!(
            cards.models.join(shard).exists(),
            "{shard} stays for the other card"
        );
    }
    cards
        .run(archive("other"))
        .expect("the last card of the split GGUF archives");
    for shard in [SHARD_ONE, SHARD_TWO, SHARD_THREE] {
        assert!(
            !cards.models.join(shard).exists(),
            "{shard} went with the last user"
        );
    }
}

#[test]
fn a_directory_artifact_goes_whole_and_a_directory_another_card_uses_stays() {
    // The engines that read a folder name the folder: the artifact is the whole tree, shared by
    // every row that names it, and it goes only with the last of them.
    let cards = Cards::made(|dir| with_rows(&catalog(dir), &[("delta", "pack"), ("twin", "pack")]));
    let pack = cards.directory("pack");
    let (result, _) = cards
        .run(archive("delta"))
        .expect("the first card of the directory");
    assert!(pack.exists(), "the directory another card uses stays");
    assert_eq!(result["freed_bytes"], json!(0u64), "{result}");
    assert_eq!(result["kept"][0]["kept"], json!("shared"), "{result}");
    assert_eq!(result["kept"][0]["cards"], json!(["twin"]), "{result}");
    // The last user goes: the whole tree goes with it, and the bytes counted are its members.
    let (result, words) = cards
        .run(archive("twin"))
        .expect("the last card of the directory");
    assert_eq!(
        result["freed_bytes"],
        json!(8u64),
        "{result}: 2 + 6 bytes of its members"
    );
    assert!(!pack.exists(), "the directory artifact is deleted whole");
    assert!(words.contains("freed"), "{words}");
}

#[test]
fn nothing_outside_the_model_directory_is_deleted_even_through_a_symlink() {
    let cards = Cards::on();
    let stranger = cards.tmp.join("elsewhere.gguf");
    std::fs::write(&stranger, "not the model directory").expect("a file outside");
    std::os::unix::fs::symlink(&stranger, cards.models.join("gamma.gguf")).expect("a symlink");
    let (result, _) = cards
        .run(archive("gamma"))
        .expect("the card of a symlinked file archives");
    assert!(
        stranger.exists(),
        "what the link points at is never the target of this delete"
    );
    assert!(
        !cards.models.join("gamma.gguf").exists(),
        "the link itself is in the model directory, and goes"
    );
    assert_eq!(result["kept"].as_array().map(Vec::len), Some(0), "{result}");
}

#[test]
fn a_file_the_row_names_above_the_model_directory_is_kept_and_named() {
    let cards = Cards::made(|dir| {
        catalog(dir).replace(
            "key = \"gamma\"\nfile = \"gamma.gguf\"",
            "key = \"gamma\"\nfile = \"../outside.gguf\"",
        )
    });
    let escape = cards.tmp.join("outside.gguf");
    std::fs::write(&escape, "outside the model directory").expect("a file above the model dir");
    let (result, _) = cards
        .run(archive("gamma"))
        .expect("the card of a path outside archives");
    assert!(
        escape.exists(),
        "a path outside the model directory is never deleted"
    );
    assert_eq!(
        result["kept"][0]["kept"],
        json!("outside_model_dir"),
        "{result}"
    );
    assert_eq!(result["freed_bytes"], json!(0u64), "{result}");
    assert!(
        cards.text().contains("[models.archive]"),
        "the card is archived all the same"
    );
}

#[test]
fn a_bulk_archive_of_missing_rows_is_one_write_that_deletes_nothing() {
    let cards = Cards::made(|dir| {
        with_rows(
            &catalog(dir),
            &[("delta", "delta.gguf"), ("epsilon", "epsilon.gguf")],
        )
    });
    cards.weight("delta.gguf", 20);
    // `epsilon.gguf` never was; `delta.gguf` is there, so the bulk form refuses the whole request.
    let before = cards.bytes();
    let error = refusal(&cards.refused(archive_all(&["epsilon", "delta"])));
    assert!(
        error.contains("archive it on its own"),
        "the bulk form is for a card whose file is gone: {error}"
    );
    assert_eq!(cards.bytes(), before, "a refusal writes nothing");
    assert!(
        cards.models.join("delta.gguf").exists(),
        "and deletes nothing"
    );
    std::fs::remove_file(cards.models.join("delta.gguf")).expect("the file goes by hand");
    let (result, words) = cards
        .run(archive_all(&["gamma", "epsilon", "delta"]))
        .expect("the bulk archive goes through");
    assert_eq!(
        result["archived"].as_array().map(Vec::len),
        Some(3),
        "{result}"
    );
    assert_eq!(result["freed_bytes"], json!(0u64), "{result}");
    assert!(words.contains("nothing was deleted"), "{words}");
    let text = cards.text();
    assert_eq!(text.matches("[models.archive]").count(), 3, "{text}");
    let loaded = cards.loaded();
    for key in ["gamma", "epsilon", "delta"] {
        assert!(
            loaded.model(key).is_some_and(|row| row.is_archived()),
            "{key} is archived in the catalog that write made"
        );
    }
    assert!(
        !loaded.model("alpha").is_some_and(|row| row.is_archived()),
        "and the default row stayed a model"
    );
}

#[test]
fn a_bulk_archive_refuses_the_default_the_fallback_and_a_key_it_has_no_row_for() {
    let cards = Cards::made(|dir| with_rows(&catalog(dir), &[("epsilon", "epsilon.gguf")]));
    for (keys, expected) in [
        (vec!["alpha"], "default model"),
        (vec!["beta"], "fallback model"),
        (vec!["nothing"], "is not in the catalog"),
        (vec!["epsilon", "alpha"], "default model"),
    ] {
        let before = cards.bytes();
        let error = refusal(&cards.refused(archive_all(&keys)));
        assert!(error.contains(&expected.to_owned()), "{keys:?}: {error}");
        assert_eq!(cards.bytes(), before, "{keys:?}: a refusal writes nothing");
    }
}

#[test]
fn unarchive_needs_the_file_again_and_keeps_the_recorded_origin() {
    let cards = Cards::on();
    let weight = cards.weight("gamma.gguf", 512);
    cards
        .run(archive_with_origin("gamma"))
        .expect("the card archives with its origin");
    assert!(!weight.exists(), "the archive deleted the file");
    let before = cards.bytes();
    let error = refusal(&cards.refused(unarchive("gamma")));
    assert!(error.contains("cannot be unarchived"), "{error}");
    assert_eq!(cards.bytes(), before, "a refusal writes nothing");
    assert!(
        cards.text().contains("[models.archive]"),
        "the card stayed archived"
    );
    // The download finishes: the same path, and the card becomes a model again.
    std::fs::File::create(&weight)
        .and_then(|file| file.set_len(512))
        .expect("the file is there again");
    let (result, words) = cards
        .run(unarchive("gamma"))
        .expect("the unarchive goes through");
    assert_eq!(result["unarchived"], json!("gamma"), "{result}");
    assert_eq!(
        result["source"]["repo"],
        json!("someone/something"),
        "{result}"
    );
    assert!(words.contains("live model again"), "{words}");
    let text = cards.text();
    assert!(
        !text.contains("[models.archive]"),
        "the state is gone: {text}"
    );
    assert!(
        text.contains("[models.source]\nrepo = \"someone/something\""),
        "the origin stays on the card: {text}"
    );
    let row = cards
        .loaded()
        .model("gamma")
        .expect("the row is listed")
        .clone();
    assert!(!row.is_archived(), "the row is a model again");
    assert_eq!(row.source.expect("the origin").files, ["something.gguf"]);
    assert!(
        row.archive.is_none(),
        "the archive table is gone, not emptied"
    );
    // A split GGUF with a shard missing is not a model: the refusal says which part.
    let split =
        Cards::made(|dir| with_rows(&catalog(dir), &[("split", SHARD_ONE), ("other", SHARD_TWO)]));
    split.run(archive("split")).expect("the split row archives");
    split.weight(SHARD_ONE, 10);
    let error = refusal(&split.refused(unarchive("split")));
    assert!(error.contains("cannot be unarchived"), "{error}");
    assert!(
        error.contains(SHARD_TWO),
        "the refusal names the shard that is missing: {error}"
    );
    split.weight(SHARD_TWO, 20);
    split.weight(SHARD_THREE, 30);
    split
        .run(unarchive("split"))
        .expect("with every shard there the card is a model again");
}

#[test]
fn the_confirmed_origin_is_written_with_the_archive() {
    let cards = Cards::on();
    cards.weight("gamma.gguf", 1);
    let (result, _) = cards
        .run(archive_with_origin("gamma"))
        .expect("the archive with an origin goes through");
    assert_eq!(result["source"]["repo"], json!("someone/something"));
    let text = cards.text();
    assert!(
        text.contains("[models.source]\nrepo = \"someone/something\"\nrevision = \"aabbcc\"\nfiles = [\"something.gguf\"]\nsha256 = [\"e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855\"]"),
        "{text}"
    );
    let row = cards
        .loaded()
        .model("gamma")
        .expect("the card is listed")
        .clone();
    assert!(row.is_archived(), "and archived");
    assert_eq!(
        row.source.expect("the origin").sha256,
        ["e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"]
    );
    // A card archived with no origin states no source table at all.
    let plain = Cards::on();
    plain.weight("gamma.gguf", 1);
    plain.run(archive("gamma")).expect("the plain archive");
    assert!(
        !plain.text().contains("[models.source]"),
        "no origin, no table: {}",
        plain.text()
    );
}

#[test]
fn a_candidate_the_validator_refuses_leaves_the_catalog_and_the_weights_untouched() {
    struct Reject;
    impl CatalogValidator for Reject {
        fn validate(&self, _candidate: &Path) -> Result<(), Cause> {
            Err(Cause::message("the validator said no"))
        }
    }
    let cards = Cards::validator(catalog, Arc::new(Reject));
    let weight = cards.weight("gamma.gguf", 4096);
    let before = cards.bytes();
    let error = refusal(&cards.refused(archive("gamma")));
    assert!(error.contains("the validator said no"), "{error}");
    assert_eq!(
        cards.bytes(),
        before,
        "a refused candidate is written nowhere"
    );
    assert!(
        weight.exists(),
        "and the weights are never reached, because the write comes first"
    );
}

#[test]
fn the_refusals_are_the_typed_archive_error_behind_one_product_variant() {
    let cards = Cards::on();
    let error = cards.refused(archive("nothing"));
    let ProductError::CardArchive(cause) = &error else {
        panic!("the refusal is the archive's own: {error}");
    };
    assert!(
        matches!(cause.get().downcast_ref::<ArchiveError>(), Some(ArchiveError::Unknown { model }) if model == "nothing"),
        "{error}"
    );
}

/// The words of a refusal, as the job's line and the window's sentence read them.
fn refusal(error: &ProductError) -> String {
    error.to_string()
}

#[test]
fn a_file_another_card_reaches_through_a_symlinked_folder_stays() {
    // Two cards, one file, two spellings: `gamma` names it directly, `delta` through a folder of the
    // model directory that is a symlink to the folder holding it. The text differs, the file does
    // not: archiving `gamma` must keep it.
    let cards = Cards::made(|dir| with_rows(&catalog(dir), &[("delta", "alias/shared.gguf")]));
    let weight = cards.weight("real/shared.gguf", 2048);
    std::os::unix::fs::symlink(cards.models.join("real"), cards.models.join("alias"))
        .expect("a folder alias");
    let text = cards
        .text()
        .replace("file = \"gamma.gguf\"", "file = \"real/shared.gguf\"");
    std::fs::write(&cards.catalog, text).expect("gamma names the real path");
    let (result, _) = cards
        .run(archive("gamma"))
        .expect("the archive goes through");
    assert!(
        weight.exists(),
        "the file delta reaches through the alias stays"
    );
    assert_eq!(result["kept"][0]["kept"], json!("shared"), "{result}");
    assert_eq!(result["kept"][0]["cards"], json!(["delta"]), "{result}");
}

#[test]
fn a_directory_artifact_that_holds_another_cards_file_stays() {
    // `gamma` reads a folder; `delta` runs on one file inside that folder. Deleting the folder would
    // take delta's weights: the folder stays, named as shared.
    let cards = Cards::made(|dir| with_rows(&catalog(dir), &[("delta", "pack/layers/0.bin")]));
    let folder = cards.directory("pack");
    let text = cards
        .text()
        .replace("file = \"gamma.gguf\"", "file = \"pack\"");
    std::fs::write(&cards.catalog, text).expect("gamma names the folder");
    let (result, _) = cards
        .run(archive("gamma"))
        .expect("the archive goes through");
    assert!(folder.join("layers/0.bin").exists(), "delta's file stays");
    assert_eq!(result["freed_bytes"], json!(0u64), "{result}");
    assert_eq!(result["kept"][0]["cards"], json!(["delta"]), "{result}");
}

#[test]
fn a_folder_of_the_model_directory_that_links_elsewhere_is_never_deleted_through() {
    // `models/far` is a symlink to a folder outside the model directory: the text says inside, the
    // disk says outside. The file there stays, reported as kept outside.
    let cards = Cards::on();
    let outside = cards.tmp.join("other-disk");
    std::fs::create_dir_all(&outside).expect("a folder outside");
    let stranger = outside.join("gamma.gguf");
    std::fs::write(&stranger, "weights on another disk").expect("a file outside");
    std::os::unix::fs::symlink(&outside, cards.models.join("far")).expect("a folder link");
    let text = cards
        .text()
        .replace("file = \"gamma.gguf\"", "file = \"far/gamma.gguf\"");
    std::fs::write(&cards.catalog, text).expect("gamma names the linked path");
    let (result, _) = cards.run(archive("gamma")).expect("the card archives");
    assert!(
        stranger.exists(),
        "nothing is deleted through a folder link that leaves"
    );
    assert_eq!(
        result["kept"][0]["kept"],
        json!("outside_model_dir"),
        "{result}"
    );
    assert!(
        cards
            .loaded()
            .model("gamma")
            .is_some_and(|row| row.is_archived())
    );
}

/// A Strata row's pack lives beside the model (`<key>.prepared`, `<file>.prepared`) and was left
/// behind by an archive (1.5 GB each, 2026-11-14): it goes with the model, and the card comes back
/// without it (its start then offers to finish the setup).
#[test]
fn the_work_folder_a_row_names_goes_with_its_model_and_is_not_asked_for_on_the_way_back() {
    let cards = Cards::made(|dir| {
        let pack = dir.join("gamma.prepared").join("pack");
        catalog(dir).replace(
            "hint = \"a card\"\nargs = []",
            &format!(
                "hint = \"a card\"\nargs = [\"--pack\", \"{}\"]",
                pack.display().to_string().replace('\\', "/")
            ),
        )
    });
    let weight = cards.weight("gamma.gguf", 4096);
    let pack = cards.weight("gamma.prepared/pack/native_experts.txt", 1000);
    let (result, _) = cards
        .run(archive("gamma"))
        .expect("the archive goes through");
    assert_eq!(result["freed_bytes"], json!(5096u64), "{result}");
    assert!(!weight.exists() && !pack.exists(), "{result}");
    assert!(
        !cards.models.join("gamma.prepared").exists(),
        "the work folder goes whole"
    );
    cards.weight("gamma.gguf", 4096);
    cards
        .run(unarchive("gamma"))
        .expect("the model is back without its pack");
}
