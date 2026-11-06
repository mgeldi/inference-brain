//! An edit of the catalog that the user catalog shadows would change nothing the daemon uses, so
//! it is refused before anything is written.
use super::*;
use crate::testkit::TempDir;

const CATALOG: &str = "[settings]\ndefault_model = \"target\"\ndefault_preset = \"balanced\"\ndefault_port = 8081\nmodel_dir = \"models\"\n\n[backends.llama-cpp]\nkind = \"llama-cpp\"\nprogram = \"bin/llama-server\"\n\n[[models]]\nkey = \"target\"\nfile = \"target.gguf\"\nalias = \"target\"\npurpose = \"test\"\ncontext = 1000\nquant = \"Q4\"\nkv = \"K=q8_0,V=q8_0\"\nbackend = \"raw llama.cpp\"\nbackend_kind = \"llama-cpp\"\nhint = \"test\"\nargs = []\n";

/// The variable the loader reads for the user's configuration directory on this platform.
const USER_CONFIG_VARIABLE: &str = if cfg!(windows) {
    "APPDATA"
} else {
    "XDG_CONFIG_HOME"
};

/// The catalog as it loads when `config_home` holds the user catalog.
fn load(path: &Path, config_home: &Path) -> Config {
    let home = config_home.as_os_str().to_owned();
    Config::load_with_env(path, |key| {
        (key == USER_CONFIG_VARIABLE).then(|| home.clone())
    })
    .unwrap()
}

#[test]
fn an_edit_the_user_catalog_shadows_is_refused_by_name() {
    let temp = TempDir::new("shadowed-edit");
    let path = temp.write("models.toml", CATALOG);
    temp.write(
        "config-home/inference-brain/catalog.toml",
        CATALOG
            .split_once("[[models]]")
            .map(|(_, row)| {
                format!(
                    "[[models]]{}",
                    row.replace("context = 1000", "context = 5000")
                )
            })
            .unwrap(),
    );
    let edit = PreparedConfigEdit::context(&path, "target", 8192).unwrap();
    let as_loaded = load(&path, &temp.join("config-home"));
    assert_eq!(
        as_loaded.model("target").unwrap().context,
        5000,
        "the user row wins"
    );

    let error = edit.check_takes_effect(&as_loaded, "target").unwrap_err();

    assert!(
        matches!(&error, ConfigEditError::RowShadowed { model } if model == "target"),
        "{error:?}"
    );
}

#[test]
fn an_edit_nothing_shadows_takes_effect_with_or_without_a_user_catalog() {
    let temp = TempDir::new("unshadowed-edit");
    let path = temp.write("models.toml", CATALOG);
    let edit = PreparedConfigEdit::context(&path, "target", 8192).unwrap();
    edit.commit().unwrap();
    let again = PreparedConfigEdit::context(&path, "target", 8192).unwrap();

    // No user catalog at all, then one that only holds another row.
    for (name, user) in [("none", None), ("other row", Some("[roles]\n"))] {
        if let Some(text) = user {
            temp.write("config-home/inference-brain/catalog.toml", text);
        }
        let loaded = load(&path, &temp.join("config-home"));
        assert_eq!(loaded.model("target").unwrap().context, 8192, "{name}");
        again.check_takes_effect(&loaded, "target").unwrap();
    }
}
