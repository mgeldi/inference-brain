//! Removing an engine the catalog configures (owner feedback F13): a `[backends.<id>]` block of the
//! catalog the service edits, with no registration of the product state. One unused block goes; every
//! refusal leaves the catalog byte for byte as it was. The rows a refusal names come from the
//! **effective** catalog — the block, the machine overlay and the user catalog, loaded as the daemon
//! loads them — which is the one rule, shared with a managed or adopted registration. Names are
//! synthetic.

use super::profile_edit_tests::AcceptAll;
use super::*;
use crate::product::ProductPaths;
use crate::product::types::RuntimeOwnership;
use crate::testkit::TempDir;
use serde_json::{Value, json};
use std::path::PathBuf;

/// The catalog: a `[backends.<id>]` block per entry of `blocks` (id, kind), a model row per entry of
/// `rows` (key, kind, runtime). Every row names its runtime, so the reading never guesses.
fn catalog(blocks: &[(&str, &str)], rows: &[(&str, &str, &str)]) -> String {
    let mut text = String::from(
        "# the owner's catalog\n\
         schema = 2\n\
         \n\
         [settings]\n\
         default_model = \"alpha\"\n\
         default_preset = \"balanced\"\n\
         default_port = 18081\n\
         model_dir = \"models\"\n\
         prompt_cache = false\n\
         \n\
         [presets.balanced]\n\
         args = []\n\
         \n",
    );
    for (id, kind) in blocks {
        text.push_str(&format!(
            "[backends.{id}]\nkind = \"{kind}\"\nprogram = \"bin/{id}\"\n\n"
        ));
    }
    for (key, kind, runtime) in rows {
        text.push_str(&row(key, kind, Some(runtime)));
    }
    text
}

/// One model row of `key`, on `kind`, on runtime `runtime` (its default when `None`).
fn row(key: &str, kind: &str, runtime: Option<&str>) -> String {
    let named = runtime.map_or(String::new(), |runtime| {
        format!("backend_runtime = \"{runtime}\"\n")
    });
    format!(
        "[[models]]\nkey = \"{key}\"\nfile = \"{key}.gguf\"\nalias = \"{key}\"\npurpose = \"test\"\n\
         context = 4096\nquant = \"Q4\"\nkv = \"q8_0\"\nbackend = \"{kind}\"\nbackend_kind = \"{kind}\"\n\
         {named}hint = \"test\"\nargs = []\n\n"
    )
}

/// A catalog with one engine nobody runs a model on, and one row on llama.cpp.
fn two_engines() -> String {
    catalog(
        &[("llama-cpp", "llama-cpp"), ("ninfer", "ninfer")],
        &[("alpha", "llama-cpp", "llama-cpp")],
    )
}

/// A service opened on a synthetic catalog, with a validator that accepts.
struct Fixture {
    tmp: TempDir,
    paths: ProductPaths,
    service: ProductService,
}

impl Fixture {
    fn on(text: &str) -> Self {
        let tmp = TempDir::new("remove-configured");
        let mut paths = ProductPaths::from_root(tmp.join("app"));
        paths.catalog = tmp.write("app/catalog.toml", text);
        let service = ProductService::open_with_validator(
            paths.clone(),
            "unused-control-binary".into(),
            Arc::new(AcceptAll),
        )
        .expect("a service");
        Self {
            tmp,
            paths,
            service,
        }
    }

    /// The machine overlay beside the catalog, where the loader looks for it.
    fn overlay(&self, text: &str) {
        self.tmp.write("app/inference-brain.local.toml", text);
    }

    /// Points the service at a user catalog holding `text`, as a daemon that names one does.
    fn user_catalog(&self, text: &str) {
        let user = self.tmp.write("home/inference-brain/catalog.toml", text);
        assert!(
            self.service
                .bind(CatalogBinding {
                    catalog: self.paths.catalog.clone(),
                    user_catalog: UserCatalog::Named(user),
                    local_config: None,
                })
                .is_some(),
            "the service moves to the user catalog"
        );
    }

    fn text(&self) -> String {
        std::fs::read_to_string(&self.paths.catalog).expect("the catalog")
    }

    fn bytes(&self) -> Vec<u8> {
        std::fs::read(&self.paths.catalog).expect("the catalog")
    }

    /// `RemoveRuntime` as the window sends it, run to its end.
    fn remove(&self, id: &str, delete_files: bool) -> Result<(Value, String), ProductError> {
        let job = self
            .service
            .inner
            .jobs
            .create("test", self.tmp.join("job.log"));
        self.service.run_action(
            ProductAction::RemoveRuntime {
                id: id.into(),
                delete_files,
            },
            &job,
        )
    }

    /// Whether the snapshot still shows `id` as a registered engine.
    fn lists(&self, id: &str) -> bool {
        self.service
            .snapshot()
            .runtimes
            .iter()
            .any(|runtime| runtime.id == id)
    }

    /// A service opened on the same files: what a reader sees once this change is written.
    fn opened_again(&self) -> ProductService {
        ProductService::open_with_validator(
            self.paths.clone(),
            "unused-control-binary".into(),
            Arc::new(AcceptAll),
        )
        .expect("a service")
    }

    /// A registration of the state file for `id`, as an adoption writes one.
    fn register(&self, id: &str, kind: &str) {
        self.service
            .upsert_registration(RuntimeRegistration {
                id: id.into(),
                backend: kind.into(),
                label: id.into(),
                version: "1.0".into(),
                program: self.tmp.join("bin/registered"),
                runtime_dir: None,
                ownership: RuntimeOwnership::Adopted,
                source: None,
                integrity: None,
                previous: Vec::new(),
            })
            .expect("a registration is kept");
    }
}

#[test]
fn an_unused_engine_of_the_configuration_loses_its_block_and_nothing_else() {
    let fixture = Fixture::on(&two_engines());
    let program = fixture.tmp.write("app/bin/ninfer", "synthetic program");
    assert!(fixture.lists("ninfer"), "the block is an engine");

    let (value, words) = fixture.remove("ninfer", false).expect("the entry goes");

    assert_eq!(value, json!({"runtime": "ninfer", "files_deleted": false}));
    assert_eq!(
        words,
        "Removed from the configuration: the entry of `ninfer` is gone; its files were left where they are"
    );
    assert!(!fixture.lists("ninfer"), "the snapshot no longer shows it");
    let after = fixture.text();
    assert!(!after.contains("[backends.ninfer]"), "{after}");
    assert!(
        after.contains("[backends.llama-cpp]"),
        "the other block stays"
    );
    assert!(after.contains("key = \"alpha\""), "the rows stay");
    // What the removal writes is the existing `remove_backend_table`: the table it parsed, rendered
    // again. Keys, values and order come back; a comment of the owner's file does not. That is the
    // tool the removal of a registration's block has always used, stated here so nobody has to
    // discover it in the file afterwards.
    assert!(
        !after.contains("# the owner's catalog"),
        "the render keeps no comment: {after}"
    );
    assert!(
        program.is_file(),
        "the engine's own file is untouched by a removal"
    );
}

#[test]
fn an_engine_a_model_runs_on_is_refused_and_its_row_is_named() {
    let text = catalog(
        &[("llama-cpp", "llama-cpp"), ("ninfer", "ninfer")],
        &[
            ("alpha", "llama-cpp", "llama-cpp"),
            ("gamma", "ninfer", "ninfer"),
        ],
    );
    let fixture = Fixture::on(&text);
    let before = fixture.bytes();

    let error = fixture
        .remove("ninfer", false)
        .expect_err("a model runs on it");

    assert!(
        matches!(error, ProductError::RuntimeInUse { .. }),
        "{error:?}"
    );
    assert_eq!(
        error.to_string(),
        "runtime `ninfer` is still used by the model gamma"
    );
    assert_eq!(
        error.job_result(),
        Some(json!({"error_code": "runtime_in_use", "models": ["gamma"], "total": 1}))
    );
    assert_eq!(
        fixture.bytes(),
        before,
        "the file is byte for byte as it was"
    );
    assert!(fixture.lists("ninfer"), "it is still an engine");
}

#[test]
fn a_row_that_runs_on_the_default_engine_of_its_kind_counts_as_in_use() {
    // The row names no `backend_runtime`: the loader gives it its kind's default, the block of the
    // adapter's own name. That row runs on the engine as much as one that names it.
    let mut text = catalog(
        &[("llama-cpp", "llama-cpp"), ("ninfer", "ninfer")],
        &[("alpha", "llama-cpp", "llama-cpp")],
    );
    text.push_str(&row("gamma", "ninfer", None));
    let fixture = Fixture::on(&text);
    let before = fixture.bytes();

    let error = fixture
        .remove("ninfer", false)
        .expect_err("a model runs on the kind's default engine");

    assert_eq!(
        error.to_string(),
        "runtime `ninfer` is still used by the model gamma"
    );
    assert_eq!(fixture.bytes(), before);
}

#[test]
fn the_refusal_names_five_rows_and_counts_the_rest() {
    let rows: Vec<(&str, &str, &str)> =
        ["gamma", "delta", "epsilon", "zeta", "eta", "theta", "iota"]
            .into_iter()
            .map(|key| (key, "ninfer", "ninfer"))
            .collect();
    let text = catalog(&[("llama-cpp", "llama-cpp"), ("ninfer", "ninfer")], &rows);
    let fixture = Fixture::on(&text);

    let error = fixture
        .remove("ninfer", false)
        .expect_err("seven models run on it");

    assert_eq!(
        error.to_string(),
        "runtime `ninfer` is still used by the models gamma, delta, epsilon, zeta, eta and 2 more"
    );
    assert_eq!(
        error.job_result(),
        Some(json!({
            "error_code": "runtime_in_use",
            "models": ["gamma", "delta", "epsilon", "zeta", "eta"],
            "total": 7
        }))
    );
}

#[test]
fn a_row_of_the_user_catalog_that_runs_on_the_engine_is_named_too() {
    let fixture = Fixture::on(&two_engines());
    let before = fixture.bytes();
    fixture.user_catalog(&row("mine", "ninfer", Some("ninfer")));

    let error = fixture
        .remove("ninfer", false)
        .expect_err("a row of the user catalog runs on it");

    assert_eq!(
        error.job_result(),
        Some(json!({"error_code": "runtime_in_use", "models": ["mine"], "total": 1}))
    );
    assert_eq!(
        fixture.bytes(),
        before,
        "the catalog is byte for byte as it was"
    );
}

#[test]
fn the_same_rule_names_a_user_catalog_row_of_a_registered_engine() {
    let fixture = Fixture::on(&two_engines());
    let before = fixture.bytes();
    fixture.register("ninfer", "ninfer");
    fixture.user_catalog(&row("mine", "ninfer", Some("ninfer")));

    let error = fixture
        .remove("ninfer", false)
        .expect_err("a row of the user catalog runs on it");

    assert_eq!(
        error.job_result(),
        Some(json!({"error_code": "runtime_in_use", "models": ["mine"], "total": 1}))
    );
    assert_eq!(
        fixture.bytes(),
        before,
        "the catalog is byte for byte as it was"
    );
    assert!(fixture.lists("ninfer"), "it is still registered");
}

#[test]
fn the_files_flag_is_refused_for_an_engine_of_the_configuration() {
    let fixture = Fixture::on(&two_engines());
    let before = fixture.bytes();

    let error = fixture
        .remove("ninfer", true)
        .expect_err("its files are not the product's");

    assert!(
        error.to_string().contains("files") && error.to_string().contains("ninfer"),
        "{error}"
    );
    assert_eq!(
        error.job_result(),
        Some(json!({"error_code": "configured_files"}))
    );
    assert_eq!(
        fixture.bytes(),
        before,
        "the file is byte for byte as it was"
    );
}

#[test]
fn a_block_the_machine_overlay_pins_is_refused_with_the_step_to_do_first() {
    let fixture = Fixture::on(&two_engines());
    let before = fixture.bytes();
    fixture.overlay("[backends.ninfer]\nprogram = \"/usr/bin/true\"\n");

    let error = fixture
        .remove("ninfer", false)
        .expect_err("the overlay still names it, and the loader refuses that");

    assert_eq!(
        error.job_result(),
        Some(json!({"error_code": "configured_in_overlay"}))
    );
    assert!(error.to_string().contains("ninfer"), "{error}");
    assert_eq!(
        fixture.bytes(),
        before,
        "the catalog is byte for byte as it was"
    );
    assert!(fixture.lists("ninfer"), "it is still an engine");
}

#[test]
fn a_block_the_user_catalog_redefines_is_refused() {
    let fixture = Fixture::on(&two_engines());
    let before = fixture.bytes();
    fixture.user_catalog("[backends.ninfer]\nkind = \"ninfer\"\nprogram = \"/usr/bin/true\"\n");

    let error = fixture
        .remove("ninfer", false)
        .expect_err("the user catalog defines it, and that file is not edited here");

    assert_eq!(
        error.job_result(),
        Some(json!({"error_code": "configured_shadowed"}))
    );
    assert!(error.to_string().contains("ninfer"), "{error}");
    assert_eq!(
        fixture.bytes(),
        before,
        "the catalog is byte for byte as it was"
    );
}

#[test]
fn the_new_refusals_name_the_engine_and_the_step_to_take() {
    let overlay = ProductError::ConfiguredRuntimeInOverlay {
        id: "ninfer".into(),
        path: PathBuf::from("/machine/inference-brain.local.toml"),
    };
    assert_eq!(
        overlay.to_string(),
        "the machine file /machine/inference-brain.local.toml sets the program of `ninfer`, so its entry cannot be taken out of the catalog alone: remove the `[backends.ninfer]` entry in that file first"
    );
    assert_eq!(
        ProductError::ConfiguredFilesProtected {
            id: "ninfer".into()
        }
        .to_string(),
        "`ninfer` is an engine of your configuration: its files are yours, so they are not deleted here; remove the entry and leave the files"
    );
    assert_eq!(
        ProductError::ConfiguredRuntimeShadowed {
            id: "ninfer".into()
        }
        .to_string(),
        "`ninfer` is also defined in your own catalog, which wins over the catalog being edited and which this app never writes; remove its `[backends.ninfer]` entry there"
    );
    assert_eq!(
        ProductError::ConfiguredRuntimeUnreadable {
            id: "ninfer".into(),
            reason: "the loader said no".into(),
        }
        .to_string(),
        "removing the entry of `ninfer` would leave a configuration the daemon cannot read: the loader said no; nothing was changed"
    );
    assert_eq!(
        ProductError::ConfiguredRuntimeUnreadable {
            id: "ninfer".into(),
            reason: "the loader said no".into(),
        }
        .job_result(),
        Some(json!({"error_code": "configured_unreadable"}))
    );
}

#[test]
fn an_id_that_nothing_defines_is_still_not_registered() {
    let fixture = Fixture::on(&two_engines());

    let error = fixture
        .remove("nothing", false)
        .expect_err("no block and no registration of that id");

    assert!(
        matches!(error, ProductError::RuntimeNotRegistered { .. }),
        "{error:?}"
    );
    assert_eq!(error.job_result(), None);
}

#[test]
fn a_removal_leaves_a_catalog_the_daemon_loads_and_its_models_where_they_are() {
    let text = catalog(
        &[("llama-cpp", "llama-cpp"), ("ninfer", "ninfer")],
        &[("alpha", "llama-cpp", "llama-cpp")],
    );
    let fixture = Fixture::on(&text);

    fixture.remove("ninfer", false).expect("the entry goes");

    let after = fixture.text();
    let loaded = crate::config::parse_config(&after).expect("the file still loads");
    assert_eq!(loaded.models.len(), 1);
    assert_eq!(loaded.backends.len(), 1);
    assert!(loaded.backends.contains_key("llama-cpp"));
    // A service opened on the file again reads the engines the file has: one, and its row.
    let second = fixture.opened_again();
    let snapshot = second.snapshot();
    assert_eq!(snapshot.catalog.models.len(), 1);
    assert_eq!(
        snapshot
            .runtimes
            .iter()
            .map(|runtime| runtime.id.as_str())
            .collect::<Vec<&str>>(),
        vec!["llama-cpp"]
    );
}
