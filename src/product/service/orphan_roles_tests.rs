//! Removing a model takes every name of it along, with the loader itself as the judge
//! (`Loader`): the user's roles, the settings, the hooks. No weights exist in these
//! catalogs, so each case is also the one of a file the person deleted by hand.

use super::binding::config_home_environment;
use super::*;
use crate::config::Config;
use crate::testkit::TempDir;
use serde_json::Value;

/// The daemon's own load of a candidate, with the user catalog of the test beside it.
struct Loader(PathBuf);

impl CatalogValidator for Loader {
    fn validate(&self, candidate: &Path) -> Result<(), Cause> {
        Config::load_with_env(candidate, config_home_environment(self.0.clone()))
            .map(drop)
            .map_err(Cause::new)
    }
}

fn row(key: &str, extra: &str) -> String {
    format!(
        "[[models]]\nkey = \"{key}\"\nfile = \"{key}.gguf\"\nalias = \"{key}-alias\"\npurpose = \"test\"\ncontext = 4096\nquant = \"Q4\"\nkv = \"K=q8_0,V=q8_0\"\nbackend = \"raw llama.cpp\"\nbackend_kind = \"llama-cpp\"\nhint = \"test\"\nargs = []\n{extra}\n"
    )
}

const ARCHIVED: &str =
    "[models.archive]\narchived_at = \"2026-11-04T09:12:31Z\"\nfreed_bytes = 0\n";

fn catalog(settings: &str, rest: &str) -> String {
    format!(
        "[settings]\ndefault_preset = \"balanced\"\ndefault_port = 18081\nmodel_dir = \"models\"\n{settings}\n[backends.llama-cpp]\nkind = \"llama-cpp\"\nprogram = \"bin/server\"\n\n{rest}"
    )
}

struct Bench {
    tmp: TempDir,
    service: ProductService,
}

impl Bench {
    fn new(shared: &str, user: &str) -> Self {
        let tmp = TempDir::new("orphan-roles");
        tmp.write("app/inference-brain.models.toml", shared);
        tmp.write("home/inference-brain/catalog.toml", user);
        let service = ProductService::open_with_validator(
            ProductPaths::from_root(tmp.join("app")),
            "unused-control-binary".into(),
            Arc::new(Loader(tmp.join("home"))),
        )
        .unwrap();
        service.bind(CatalogBinding {
            catalog: service.catalog_path(),
            user_catalog: UserCatalog::Named(tmp.join("home/inference-brain/catalog.toml")),
            local_config: None,
        });
        Self { tmp, service }
    }

    fn remove(&self, key: &str, delete_artifact: bool) -> Result<Value, ProductError> {
        let job = self
            .service
            .inner
            .jobs
            .create("test", self.tmp.join("job.log"));
        let action = ProductAction::RemoveModel {
            key: key.into(),
            delete_artifact,
        };
        self.service
            .run_action(action, &job)
            .map(|(value, _)| value)
    }

    fn user(&self) -> String {
        std::fs::read_to_string(self.tmp.join("home/inference-brain/catalog.toml")).unwrap()
    }

    fn shared(&self) -> toml::Table {
        std::fs::read_to_string(self.service.catalog_path())
            .unwrap()
            .parse()
            .unwrap()
    }
}

fn two_models() -> String {
    catalog(
        "default_model = \"alpha\"",
        &format!("{}{}", row("alpha", ""), row("beta", "")),
    )
}

#[test]
fn a_model_with_a_role_is_removed_and_its_role_goes_with_it() {
    let bench = Bench::new(
        &two_models(),
        "# mine\n[roles]\nFast = { model = \"beta\" }\ncoder = { model = \"alpha\" } # stays\n",
    );
    let value = bench.remove("beta", true).expect("the removal");
    assert_eq!(value["removed_roles"], serde_json::json!(["Fast"]));
    assert_eq!(
        bench.user(),
        "# mine\n[roles]\ncoder = { model = \"alpha\" } # stays\n"
    );
    assert_eq!(bench.shared()["models"].as_array().unwrap().len(), 1);
}

#[test]
fn the_last_model_takes_its_role_too() {
    let one = catalog("default_model = \"alpha\"", &row("alpha", ""));
    let bench = Bench::new(&one, "[roles]\nFast = { model = \"alpha\" }\n");
    bench.remove("alpha", false).expect("the removal");
    assert_eq!(bench.user(), "[roles]\n");
}

#[test]
fn a_removal_that_is_refused_puts_the_roles_back() {
    let user = "[roles]\nFast = { model = \"beta\" }\n\n[presets.bad]\nargs = []\n";
    // A setting nobody but its author can mend: the removal is refused for it.
    let broken = two_models().replace(
        "default_preset = \"balanced\"",
        "default_preset = \"missing\"",
    );
    let bench = Bench::new(&broken, user);
    bench.remove("beta", false).expect_err("the refusal");
    assert_eq!(bench.user(), user);
    assert_eq!(bench.shared()["models"].as_array().unwrap().len(), 2);
}

#[test]
fn every_setting_that_names_the_model_lets_go_of_it() {
    let settings = "default_model = \"beta-alias\"\nfallback_model = \"beta\"\napproval_model = \"beta-alias\"\n\n[[settings.pre_start_hooks]]\nname = \"hook\"\nurl = \"http://127.0.0.1:1/\"\nskip_models = [\"beta\", \"alpha\"]\n";
    let rest = format!(
        "[roles]\nshared = {{ model = \"beta\" }}\n\n{}{}{}",
        row("old", ARCHIVED),
        row("beta", ""),
        row("alpha", "")
    );
    let bench = Bench::new(&catalog(settings, &rest), "");
    bench.remove("beta", false).expect("the removal");
    let shared = bench.shared();
    let settings = shared["settings"].as_table().unwrap();
    assert_eq!(
        settings["default_model"].as_str(),
        Some("alpha"),
        "not the card"
    );
    assert!(!settings.contains_key("fallback_model"));
    assert!(!settings.contains_key("approval_model"));
    let skipped = &settings["pre_start_hooks"][0]["skip_models"];
    assert_eq!(skipped.as_array().unwrap().len(), 1);
    assert!(shared["roles"].as_table().unwrap().is_empty());
}

#[test]
fn the_last_model_beside_archived_cards_can_go() {
    let rest = format!("{}{}", row("old", ARCHIVED), row("alpha", ""));
    let bench = Bench::new(&catalog("default_model = \"alpha\"", &rest), "");
    bench.remove("alpha", false).expect("the removal");
    assert!(!bench.service.snapshot().catalog.configured);
    assert_eq!(bench.shared()["models"].as_array().unwrap().len(), 1);
}

#[test]
fn one_role_leaves_an_inline_table_and_the_others_stay() {
    let bench = Bench::new(
        &two_models(),
        "roles = { Fast = { model = \"beta\" }, coder = { model = \"alpha\" } } # one line\n",
    );
    bench.remove("beta", false).expect("the removal");
    let user = bench.user();
    assert!(user.contains("coder") && !user.contains("Fast"), "{user}");
    assert!(user.ends_with("} # one line\n"), "{user}");
}

#[test]
fn an_orphan_left_by_an_older_version_does_not_block_the_next_change() {
    let bench = Bench::new(&two_models(), "[roles]\nold = { model = \"long-gone\" }\n");
    bench.remove("beta", false).expect("the removal");
    assert_eq!(bench.user(), "[roles]\n");
}
