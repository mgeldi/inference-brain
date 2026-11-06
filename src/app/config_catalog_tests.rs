//! Where the catalog of a front end that makes its own is looked for and made when `app.toml` names
//! none: beside `app.toml`, never in the working directory.

use super::config::{AppConfig, CATALOG_FILE, Named, named_in};
use crate::testkit::TempDir;
use std::path::{Path, PathBuf};

/// A run with an `app.toml` (given text, or none) and a working directory of its own.
struct Run {
    temp: TempDir,
    app_toml: PathBuf,
    working_dir: PathBuf,
}

impl Run {
    fn new(label: &str, app_toml: Option<&str>) -> Self {
        let temp = TempDir::new(label);
        let app_toml_path = temp.join("config/inference-brain/app.toml");
        if let Some(text) = app_toml {
            temp.write("config/inference-brain/app.toml", text.as_bytes());
        }
        let working_dir = temp.join("elsewhere");
        std::fs::create_dir_all(&working_dir).expect("the working directory");
        Self {
            temp,
            app_toml: app_toml_path,
            working_dir,
        }
    }

    fn product_dir(&self) -> PathBuf {
        self.temp.join("config/inference-brain")
    }

    /// The config a window reads for this run: what `load` gives. The working directory of the
    /// process is not this run's (`choose` names this run's), so only the choice looks at it.
    fn config(&self) -> AppConfig {
        AppConfig::load(&self.app_toml).expect("app.toml loads")
    }

    fn choose(&self) -> AppConfig {
        self.config()
            .with_product_catalog(&self.app_toml, &self.working_dir)
    }
}

#[test]
fn with_no_app_toml_and_no_catalog_the_catalog_is_beside_app_toml_and_the_daemon_runs_there() {
    let run = Run::new("product-catalog-none", None);

    let chosen = run.choose();

    assert_eq!(chosen.config, run.product_dir().join(CATALOG_FILE));
    assert_eq!(chosen.workdir, run.product_dir());
    assert_eq!(chosen.catalog_path(), run.product_dir().join(CATALOG_FILE));
    assert!(
        chosen.pins_a_catalog_beside(&run.app_toml),
        "app.toml does not name it yet"
    );
}

#[test]
fn a_catalog_app_toml_names_wins_and_nothing_is_to_pin() {
    let named = format!("config = \"{}\"\n", "/opt/example/catalog.toml");
    let run = Run::new("product-catalog-named", Some(&named));

    let chosen = run.choose();

    assert_eq!(chosen, run.config());
    assert!(!chosen.pins_a_catalog_beside(&run.app_toml));
}

#[test]
fn a_catalog_in_the_working_directory_stays_the_one_when_none_is_named() {
    let run = Run::new("product-catalog-cwd", None);
    run.temp.write("elsewhere/inference-brain.models.toml", b"");

    let chosen = run.choose();

    assert_eq!(chosen, run.config());
    assert!(
        !chosen.pins_a_catalog_beside(&run.app_toml),
        "an earlier run's catalog is not moved, nor pinned"
    );
}

#[test]
fn the_catalog_beside_app_toml_wins_over_one_in_the_working_directory() {
    let run = Run::new("product-catalog-both", None);
    run.temp.write("elsewhere/inference-brain.models.toml", b"");
    run.temp
        .write("config/inference-brain/inference-brain.models.toml", b"");

    let chosen = run.choose();

    assert_eq!(chosen.config, run.product_dir().join(CATALOG_FILE));
    assert!(
        chosen.pins_a_catalog_beside(&run.app_toml),
        "app.toml still has to say so"
    );
}

#[test]
fn a_workdir_app_toml_names_is_kept() {
    let named = "workdir = \"/opt/example/work\"\n";
    let run = Run::new("product-catalog-workdir", Some(named));

    let chosen = run.choose();

    assert_eq!(chosen.workdir, Path::new("/opt/example/work"));
    assert_eq!(chosen.config, run.product_dir().join(CATALOG_FILE));
}

#[test]
fn named_in_reads_the_two_keys_and_nothing_of_a_file_that_is_not_there() {
    let run = Run::new(
        "product-catalog-named-in",
        Some("config = \"/x\"\nautostart = false\n"),
    );

    let named = named_in(&run.app_toml);
    assert!(named.config && !named.workdir);
    assert_eq!(named_in(&run.temp.join("absent.toml")), Named::default());
}

#[test]
fn a_catalog_named_beside_app_toml_is_not_one_to_pin() {
    let run = Run::new("product-catalog-named-beside", None);
    let beside = run.product_dir().join(CATALOG_FILE);
    run.temp.write(
        "config/inference-brain/app.toml",
        format!("config = {:?}\n", beside.display().to_string()).as_bytes(),
    );

    let chosen = run.choose();

    assert_eq!(chosen.config, beside);
    assert!(
        !chosen.pins_a_catalog_beside(&run.app_toml),
        "app.toml names it already: there is nothing to write down"
    );
}
