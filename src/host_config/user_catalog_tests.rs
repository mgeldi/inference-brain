//! The user catalog and the roles: the file in the operating system's config directory layers over
//! the shared catalog by whole values, the machine overlay and the environment come after it, and
//! `[roles]` names a model and a mode of it. Every test injects its environment and works in a
//! temporary directory: nothing reads the developer's home. The helper names the variable the
//! current platform reads for that directory, so the layer is found on a Windows target too.
use crate::config::{Config, ConfigError, RuntimeModeProfile};
use crate::testkit::TempDir;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// The variable the loader reads for the user's configuration directory on this platform.
const USER_CONFIG_VARIABLE: &str = if cfg!(windows) {
    "APPDATA"
} else {
    "XDG_CONFIG_HOME"
};

/// A path `Path::is_absolute` accepts on the target, spelled with slashes so that it also fits a
/// TOML basic string: `C:/opt/machine/server` on Windows, `/opt/machine/server` elsewhere. `Path`
/// answers for the host the test runs on, and a relative value resolves against the catalog's
/// directory, so a test that means an absolute path has to spell it for the target.
fn absolute_path(rest: &str) -> String {
    if cfg!(windows) {
        format!("C:/{rest}")
    } else {
        format!("/{rest}")
    }
}

/// The variable that names the user's own configuration directory, without a second one behind it:
/// `HOME` for the XDG layout, which derives `.config` from it, `APPDATA` on Windows, where the
/// variable already is that directory.
const USER_HOME_VARIABLE: &str = if cfg!(windows) { "APPDATA" } else { "HOME" };

/// The catalog the loader derives from the user's configuration directory `home`, built the way the
/// code builds it.
fn user_catalog_in(home: &Path) -> PathBuf {
    if cfg!(windows) {
        home.join("inference-brain").join("catalog.toml")
    } else {
        home.join(".config")
            .join("inference-brain")
            .join("catalog.toml")
    }
}

/// A llama.cpp row. `extra` lines come before `args`.
fn row(key: &str, alias: &str, extra: &str, args: &str) -> String {
    format!(
        "[[models]]\nkey = \"{key}\"\nfile = \"{key}.gguf\"\nalias = \"{alias}\"\npurpose = \"test\"\ncontext = 4096\nquant = \"Q4\"\nkv = \"K=q8_0,V=q8_0\"\nbackend = \"raw llama.cpp\"\nbackend_kind = \"llama-cpp\"\nhint = \"test\"\n{extra}args = [{args}]\n\n"
    )
}

/// The shared catalog: two models, one with the `qwen` mode table, and every kind of table the
/// user catalog may replace.
fn shared_catalog() -> String {
    let settings = "[settings]\ndefault_model = \"alpha\"\ndefault_preset = \"balanced\"\ndefault_port = 8081\nmodel_dir = \"shared-models\"\nprompt_cache = false\nreadiness_timeout_ms = 90000\n\n";
    let backends = "[backends.llama-cpp]\nkind = \"llama-cpp\"\nprogram = \"bin/shared-server\"\nruntime_dir = \"shared-runtime\"\n\n";
    let presets = "[presets.balanced]\nargs = []\n\n[presets.fast]\nargs = [\"--shared-a\", \"--shared-b\"]\n\n";
    let alpha = row(
        "alpha",
        "alpha",
        "runtime_mode_profile = \"qwen\"\ncapabilities = [\"coding\"]\ntraits = [\"shared-trait\"]\n",
        "\"--shared\", \"${config_dir}/shared-template\"",
    );
    let plain = row("plain", "plain", "", "\"${config_dir}/plain-template\"");
    format!("{settings}{backends}{presets}{alpha}{plain}")
}

struct Layout {
    temp: TempDir,
    shared: PathBuf,
    config_home: PathBuf,
}

impl Layout {
    fn new(shared: &str, user: Option<&str>) -> Self {
        let temp = TempDir::new("user-catalog");
        let shared_path = temp.write("shared/inference-brain.models.toml", shared);
        let config_home = temp.join("config-home");
        if let Some(user) = user {
            temp.write("config-home/inference-brain/catalog.toml", user);
        }
        Self {
            temp,
            shared: shared_path,
            config_home,
        }
    }

    fn user_path(&self) -> PathBuf {
        self.config_home
            .join("inference-brain")
            .join("catalog.toml")
    }

    fn shared_dir(&self) -> PathBuf {
        self.shared.parent().unwrap().to_path_buf()
    }

    fn user_dir(&self) -> PathBuf {
        self.config_home.join("inference-brain")
    }

    fn load(&self, variables: &[(&str, OsString)]) -> Result<Config, ConfigError> {
        let config_home = self.config_home.clone().into_os_string();
        Config::load_with_env(&self.shared, |key| {
            variables
                .iter()
                .find(|(name, _)| *name == key)
                .map(|(_, value)| value.clone())
                .or_else(|| (key == USER_CONFIG_VARIABLE).then(|| config_home.clone()))
        })
    }
}

fn roles_table(roles: &str) -> String {
    format!("{}\n[roles]\n{roles}", shared_catalog())
}

// ---- roles ----------------------------------------------------------------------------------

#[test]
fn roles_parse_and_validate_model_and_mode() {
    let layout = Layout::new(
        &roles_table(
            "coder = { model = \"alpha\", mode = \"thinking\" }\nchat = { model = \"plain\" }\n",
        ),
        None,
    );

    let config = layout.load(&[]).unwrap();

    assert_eq!(config.roles.len(), 2);
    let coder = &config.roles["coder"];
    assert_eq!(
        (
            coder.name.as_str(),
            coder.model.as_str(),
            coder.mode.as_deref()
        ),
        ("coder", "alpha", Some("thinking"))
    );
    let chat = &config.roles["chat"];
    assert_eq!((chat.model.as_str(), chat.mode.as_deref()), ("plain", None));
}

#[test]
fn a_role_naming_a_missing_model_is_refused_with_the_role_and_model() {
    let layout = Layout::new(&roles_table("coder = { model = \"ghost\" }\n"), None);

    let error = layout.load(&[]).unwrap_err();

    assert!(
        matches!(&error, ConfigError::RoleModelMissing { role, model } if role == "coder" && model == "ghost"),
        "{error:?}"
    );
    assert_eq!(
        error.to_string(),
        "role `coder` names model `ghost`, which the catalog does not have"
    );
}

#[test]
fn a_role_mode_the_model_does_not_support_is_refused() {
    for (model, mode) in [("alpha", "bogus"), ("plain", "thinking"), ("alpha", "")] {
        let layout = Layout::new(
            &roles_table(&format!(
                "coder = {{ model = \"{model}\", mode = \"{mode}\" }}\n"
            )),
            None,
        );

        let error = layout.load(&[]).unwrap_err();

        assert!(
            matches!(&error, ConfigError::RoleModeUnsupported { role, model: seen, mode: asked }
                if role == "coder" && seen == model && asked == mode),
            "{model} {mode:?}: {error:?}"
        );
    }
    let layout = Layout::new(
        &roles_table("c = { model = \"plain\", mode = \"fast\" }\n"),
        None,
    );
    assert_eq!(
        layout.load(&[]).unwrap_err().to_string(),
        "role `c` asks model `plain` for mode `fast`, which it does not support"
    );
}

#[test]
fn role_names_use_the_identifier_validator() {
    for name in ["\"bad name\"", "\"\"", "\"..\"", "\"slash/role\""] {
        let layout = Layout::new(
            &roles_table(&format!("{name} = {{ model = \"alpha\" }}\n")),
            None,
        );

        let error = layout.load(&[]).unwrap_err();

        // The shared catalog's own refusal, with the file it came from.
        assert!(
            matches!(&error, ConfigError::Parse { source, .. } if matches!(**source, ConfigError::RoleName { .. })),
            "{name}: {error:?}"
        );
        assert!(
            error.to_string().contains("role name must use only ASCII"),
            "{error}"
        );
    }
    let layout = Layout::new(
        &roles_table("\"swarm-8.fast_1\" = { model = \"alpha\" }\n"),
        None,
    );
    assert!(
        layout
            .load(&[])
            .unwrap()
            .roles
            .contains_key("swarm-8.fast_1")
    );
}

#[test]
fn an_unknown_role_key_is_refused() {
    let layout = Layout::new(
        &roles_table("coder = { model = \"alpha\", pool = 4 }\n"),
        None,
    );

    let error = layout.load(&[]).unwrap_err();

    assert!(
        error.to_string().contains("unknown field `pool`"),
        "{error}"
    );
}

// ---- the user catalog -----------------------------------------------------------------------

#[test]
fn user_catalog_rows_replace_shared_rows_by_key_without_field_merge() {
    let user = format!(
        "{}{}",
        row(
            "alpha",
            "alpha-user",
            "",
            "\"--user\", \"${config_dir}/user-template\""
        ),
        row("extra", "extra", "", "")
    );
    let layout = Layout::new(&shared_catalog(), Some(&user));

    let config = layout.load(&[]).unwrap();

    let keys: Vec<&str> = config.models.iter().map(|m| m.key.as_str()).collect();
    assert_eq!(
        keys,
        ["alpha", "plain", "extra"],
        "replaced in place, new rows last"
    );
    let alpha = config.model("alpha").unwrap();
    // The shared row had a mode table, capabilities and a trait: none of it survives.
    assert_eq!(alpha.alias, "alpha-user");
    assert_eq!(alpha.runtime_mode_profile, None);
    assert!(alpha.capabilities.is_empty() && alpha.traits.is_empty());
    // `${config_dir}` is the directory of the file that holds the row.
    assert_eq!(
        alpha.args,
        [
            "--user".to_owned(),
            format!("{}/user-template", layout.user_dir().display())
        ]
    );
    // A shared row the user did not touch is the shared row, with the shared directory.
    assert_eq!(
        config.model("plain").unwrap().args,
        [format!("{}/plain-template", layout.shared_dir().display())]
    );
    assert!(
        config.model("extra").unwrap().args.is_empty(),
        "a new row is added"
    );
}

#[test]
fn presets_backends_and_settings_replace_as_whole_values() {
    let user = format!(
        "[settings]\ndefault_model = \"plain\"\ndefault_preset = \"fast\"\ndefault_port = 9000\nmodel_dir = \"user-models\"\n\n[backends.llama-cpp]\nkind = \"llama-cpp\"\nprogram = \"bin/user-server\"\n\n[presets.fast]\nargs = [\"--user\"]\n\n{}",
        row("plain", "plain", "", "\"--user-row\"")
    );
    let layout = Layout::new(&shared_catalog(), Some(&user));

    let config = layout.load(&[]).unwrap();

    // `[settings]` is one value: keys the user left out are defaults, not the shared catalog's.
    assert_eq!(config.settings.default_model, "plain");
    assert_eq!(config.settings.default_port.get(), 9000);
    assert_eq!(
        config.settings.readiness_timeout_ms, None,
        "the shared 90000 is gone"
    );
    assert!(
        config.settings.prompt_cache,
        "the shared `prompt_cache = false` is gone"
    );
    assert_eq!(
        config.settings.model_dir,
        layout.user_dir().join("user-models")
    );
    // `[backends.llama-cpp]` is one value: the shared `runtime_dir` is gone too.
    let runtime = &config.backends["llama-cpp"];
    assert_eq!(runtime.program, layout.user_dir().join("bin/user-server"));
    assert_eq!(runtime.runtime_dir, None);
    // A preset is its whole argument list; `balanced` was not touched.
    assert_eq!(config.presets["fast"], ["--user"]);
    assert!(config.presets["balanced"].is_empty());
}

#[test]
fn a_user_catalog_without_settings_keeps_the_shared_settings() {
    let user = format!(
        "[roles]\nchat = {{ model = \"plain\" }}\n\n{}",
        row("plain", "plain", "", "")
    );
    let layout = Layout::new(&shared_catalog(), Some(&user));

    let config = layout.load(&[]).unwrap();

    assert_eq!(config.settings.default_model, "alpha");
    assert_eq!(
        config.settings.model_dir,
        layout.shared_dir().join("shared-models")
    );
    assert_eq!(
        config.backends["llama-cpp"].program,
        layout.shared_dir().join("bin/shared-server")
    );
    assert_eq!(config.roles["chat"].model, "plain");
}

#[test]
fn a_user_role_wins_over_the_shared_role_of_the_same_name() {
    let shared = roles_table(
        "coder = { model = \"alpha\", mode = \"thinking\" }\nchat = { model = \"alpha\" }\n",
    );
    let user = "[roles]\ncoder = { model = \"plain\" }\n";
    let layout = Layout::new(&shared, Some(user));

    let config = layout.load(&[]).unwrap();

    assert_eq!(config.roles["coder"].model, "plain");
    assert_eq!(
        config.roles["coder"].mode, None,
        "no field merge in a role either"
    );
    assert_eq!(config.roles["chat"].model, "alpha");
}

#[test]
fn an_absent_user_catalog_changes_nothing() {
    let layout = Layout::new(&shared_catalog(), None);
    let nothing = Config::load_with_env(&layout.shared, |_| None).unwrap();

    // A config directory without a catalog in it, and the user's own directory without a catalog
    // in it: `HOME/.config` on unix, `%APPDATA%` itself on Windows.
    let empty_config_home = layout.load(&[]).unwrap();
    let home = layout.temp.join("home");
    std::fs::create_dir_all(&home).unwrap();
    let empty_home = Config::load_with_env(&layout.shared, |key| {
        (key == USER_HOME_VARIABLE).then(|| home.clone().into_os_string())
    })
    .unwrap();

    // The place the user catalog is looked for is the only thing the environments change.
    assert_eq!(nothing.user_catalog_path(), None);
    assert_eq!(
        empty_config_home.user_catalog_path(),
        Some(layout.user_path().as_path())
    );
    assert_eq!(
        empty_home.user_catalog_path(),
        Some(user_catalog_in(&home).as_path())
    );
    let aligned = |config: &Config| Config {
        user_catalog_path: None,
        ..config.clone()
    };
    assert_eq!(aligned(&empty_config_home), nothing);
    assert_eq!(aligned(&empty_home), nothing);
    assert!(nothing.roles.is_empty());
}

/// The owner may point `--config` at the user catalog itself. It is then the shared catalog and
/// no layer over itself.
#[test]
fn a_catalog_that_is_also_the_user_catalog_loads_as_itself() {
    let temp = TempDir::new("user-catalog-same");
    let same = temp.write("config-home/inference-brain/catalog.toml", shared_catalog());
    let config_home = temp.join("config-home");

    let config = Config::load_with_env(&same, |key| {
        (key == "XDG_CONFIG_HOME").then(|| config_home.clone().into_os_string())
    })
    .unwrap();

    let alone = Config::load_with_env(&same, |_| None).unwrap();
    assert_eq!(
        Config {
            user_catalog_path: None,
            ..config.clone()
        },
        alone
    );
    assert_eq!(config.models.len(), 2);
}

#[test]
fn a_broken_user_catalog_is_refused_naming_the_file() {
    for (text, expected_inner) in [
        ("this is not toml = = =", "TOML parse error"),
        ("schema = 3\nfuture = 1\n", "unsupported catalog schema 3"),
        ("[[models]]\nkey = 'x'\n", "missing field"),
    ] {
        let layout = Layout::new(&shared_catalog(), Some(text));

        let error = layout.load(&[]).unwrap_err();

        assert!(
            matches!(&error, ConfigError::UserCatalog { path, .. } if path == &layout.user_path()),
            "{text}: {error:?}"
        );
        assert!(error.to_string().contains(expected_inner), "{error}");
        assert!(
            error
                .to_string()
                .starts_with(&format!("user catalog {}: ", layout.user_path().display())),
            "{error}"
        );
    }
}

#[test]
fn a_user_catalog_obeys_the_schema_rules_of_any_catalog() {
    // v1 rules: a profile needs `schema = 2`.
    let v1_profile = format!(
        "{}[models.profile]\nslots = 2\n",
        row("plain", "plain", "", "")
    );
    let layout = Layout::new(&shared_catalog(), Some(&v1_profile));
    let error = layout.load(&[]).unwrap_err();
    assert!(
        matches!(&error, ConfigError::UserCatalog { source, .. } if matches!(**source, ConfigError::ProfileInV1File)),
        "{error:?}"
    );

    // Schema 2: a row may state `context_per_slot`, and the context is derived as ever.
    let v2 = format!(
        "schema = 2\n\n{}[models.profile]\ncontext_per_slot = 1000\nslots = 8\nslot_policy = \"split_evenly\"\n",
        row("plain", "plain", "", "").replace("context = 4096\n", "")
    );
    let layout = Layout::new(&shared_catalog(), Some(&v2));
    let config = layout.load(&[]).unwrap();
    assert_eq!(config.model("plain").unwrap().context, 8000);
}

#[test]
fn a_typed_path_of_a_user_row_expands_config_dir_to_the_user_directory() {
    // The profile's paths are expanded where the row's `args` are, with the same directory.
    let user = format!(
        "schema = 2\n\n{}[models.profile]\nspeculative = {{ mode = \"draft\", model = \"${{config_dir}}/draft.gguf\" }}\n",
        row("plain", "plain", "", "\"${config_dir}/template\"")
    );
    let layout = Layout::new(&shared_catalog(), Some(&user));
    let config = layout.load(&[]).unwrap();
    let plain = config.model("plain").unwrap();
    let draft = plain
        .profile
        .as_ref()
        .and_then(|profile| profile.speculative.as_ref())
        .and_then(|speculative| speculative.model.clone());
    assert_eq!(
        draft,
        Some(format!("{}/draft.gguf", layout.user_dir().display()))
    );
    assert_eq!(
        plain.args,
        [format!("{}/template", layout.user_dir().display())]
    );
}

#[test]
fn a_merge_that_breaks_the_catalog_is_refused_naming_the_user_catalog() {
    // The user row takes an alias another shared row already has.
    let user = row("plain", "alpha", "", "");
    let layout = Layout::new(&shared_catalog(), Some(&user));

    let error = layout.load(&[]).unwrap_err();

    assert!(
        matches!(error, ConfigError::UserCatalog { .. }),
        "{error:?}"
    );
    assert!(error.to_string().contains("collision"), "{error}");
}

#[test]
fn precedence_is_env_over_overlay_over_user_over_shared() {
    let user = "[settings]\ndefault_model = \"alpha\"\ndefault_preset = \"balanced\"\ndefault_port = 8081\nmodel_dir = \"user-models\"\n";
    let layout = Layout::new(&shared_catalog(), Some(user));

    // Shared alone, then each layer on top of the one before, one path setting per layer.
    let no_user = Config::load_with_env(&layout.shared, |_| None).unwrap();
    assert_eq!(
        no_user.settings.model_dir,
        layout.shared_dir().join("shared-models")
    );

    let with_user = layout.load(&[]).unwrap();
    assert_eq!(
        with_user.settings.model_dir,
        layout.user_dir().join("user-models")
    );

    layout.temp.write(
        "shared/inference-brain.local.toml",
        "[settings]\nmodel_dir = \"overlay-models\"\n",
    );
    let with_overlay = layout.load(&[]).unwrap();
    assert_eq!(
        with_overlay.settings.model_dir,
        layout.shared_dir().join("overlay-models")
    );

    let with_env = layout
        .load(&[("INFERENCE_BRAIN_MODEL_DIR", "env-models".into())])
        .unwrap();
    assert_eq!(
        with_env.settings.model_dir,
        layout.shared_dir().join("env-models")
    );
}

#[test]
fn the_overlay_reaches_a_runtime_the_user_catalog_declared() {
    let user = "[backends.user-engine]\nkind = \"llama-cpp\"\nprogram = \"engine/server\"\n";
    let layout = Layout::new(&shared_catalog(), Some(user));
    let program = absolute_path("opt/machine/server");
    layout.temp.write(
        "shared/inference-brain.local.toml",
        format!("[backends.user-engine]\nprogram = \"{program}\"\n"),
    );

    let config = layout.load(&[]).unwrap();

    assert_eq!(config.backends["user-engine"].program, Path::new(&program));
}

// ---- review fixes ---------------------------------------------------------------------------

#[test]
fn a_duplicate_key_inside_the_user_catalog_is_refused_naming_the_file() {
    let user = format!(
        "{}{}",
        row("dup", "dup-one", "", "\"--first\""),
        row("dup", "dup-two", "", "\"--second\"")
    );
    let layout = Layout::new(&shared_catalog(), Some(&user));

    let error = layout.load(&[]).unwrap_err();

    assert!(
        matches!(&error, ConfigError::UserCatalog { path, source }
            if path == &layout.user_path()
                && matches!(&**source, ConfigError::DuplicateModelKey { key } if key == "dup")),
        "{error:?}"
    );
    assert!(
        error.to_string().contains("duplicate model key `dup`"),
        "{error}"
    );
}

/// A relative configuration directory would make the file that is read, and the programs it names,
/// depend on where `ib` was started: it is ignored, not resolved against the current directory.
#[cfg(unix)]
#[test]
fn a_catalog_planted_in_the_current_directory_is_never_loaded() {
    let temp = TempDir::new("user-catalog-planted");
    let shared = temp.write("shared/inference-brain.models.toml", shared_catalog());
    let planted_home = temp.join("planted");
    for place in ["planted", "planted/.config"] {
        temp.write(
            format!("{place}/inference-brain/catalog.toml"),
            row("planted", "planted", "", ""),
        );
    }
    // The same directory, written as a path relative to wherever the tests run from.
    let cwd = std::env::current_dir().unwrap();
    let up = "../".repeat(cwd.components().count());
    let relative = format!("{up}{}", planted_home.display()).replace("//", "/");
    assert!(Path::new(&relative).is_relative());
    assert!(
        Path::new(&relative)
            .join("inference-brain/catalog.toml")
            .exists()
    );

    for variables in [
        vec![("XDG_CONFIG_HOME", relative.clone())],
        vec![("HOME", relative.clone())],
        vec![("XDG_CONFIG_HOME", relative.clone()), ("HOME", relative)],
    ] {
        let config = Config::load_with_env(&shared, |key| {
            variables
                .iter()
                .find(|(name, _)| *name == key)
                .map(|(_, value)| OsString::from(value))
        })
        .unwrap();

        assert!(config.model("planted").is_none(), "{variables:?}");
        assert_eq!(config.user_catalog_path(), None, "{variables:?}");
    }
}

#[test]
fn a_role_the_user_catalog_broke_is_refused_naming_the_user_catalog() {
    // The shared role is fine on its own; the user row of the same key has no mode table.
    let shared = roles_table("coder = { model = \"alpha\", mode = \"thinking\" }\n");
    let user = row("alpha", "alpha", "", "");
    let layout = Layout::new(&shared, Some(&user));

    let error = layout.load(&[]).unwrap_err();

    assert!(
        matches!(&error, ConfigError::UserCatalog { path, source }
            if path == &layout.user_path() && matches!(**source, ConfigError::RoleModeUnsupported { .. })),
        "{error:?}"
    );
    assert!(
        error
            .to_string()
            .contains("role `coder` asks model `alpha`"),
        "{error}"
    );
    // A shared role that no user row touched is the shared catalog's own refusal.
    let broken = Layout::new(
        &roles_table("coder = { model = \"ghost\" }\n"),
        Some(&row("extra", "extra", "", "")),
    );
    assert!(matches!(
        broken.load(&[]).unwrap_err(),
        ConfigError::RoleModelMissing { .. }
    ));
}

#[test]
fn a_version_two_row_is_replaced_by_a_version_one_row_as_a_whole() {
    let shared = format!(
        "schema = 2\n\n[settings]\ndefault_model = \"plain\"\ndefault_preset = \"balanced\"\ndefault_port = 8081\nmodel_dir = \"models\"\n\n[backends.llama-cpp]\nkind = \"llama-cpp\"\nprogram = \"bin/server\"\n\n{}[models.profile]\ncontext_per_slot = 1000\nslots = 2\n",
        row("plain", "plain", "", "").replace("context = 4096\n", "")
    );
    let before = Layout::new(&shared, None).load(&[]).unwrap();
    assert_eq!(before.model("plain").unwrap().context, 2000);
    let layout = Layout::new(&shared, Some(&row("plain", "plain", "", "")));

    let config = layout.load(&[]).unwrap();

    let plain = config.model("plain").unwrap();
    assert_eq!(plain.context, 4096);
    assert_eq!(
        plain.profile, None,
        "the whole row is replaced, profile included"
    );
}

#[test]
fn a_user_runtime_of_another_kind_than_its_rows_is_refused_naming_the_user_catalog() {
    let user = "[backends.llama-cpp]\nkind = \"vllm\"\nprogram = \"bin/vllm\"\n";
    let layout = Layout::new(&shared_catalog(), Some(user));

    let error = layout.load(&[]).unwrap_err();

    assert!(
        matches!(&error, ConfigError::UserCatalog { source, .. }
            if matches!(**source, ConfigError::RuntimeKindMismatch { .. })),
        "{error:?}"
    );
}

#[test]
fn the_environment_reaches_a_runtime_the_user_catalog_declared() {
    let user = "[backends.user-engine]\nkind = \"llama-cpp\"\nprogram = \"engine/server\"\n";
    let layout = Layout::new(&shared_catalog(), Some(user));
    let program = absolute_path("env/server");

    let config = layout
        .load(&[(
            "INFERENCE_BRAIN_BACKEND_USER_ENGINE_PROGRAM",
            program.clone().into(),
        )])
        .unwrap();

    assert_eq!(config.backends["user-engine"].program, Path::new(&program));
}

#[test]
fn a_user_catalog_that_cannot_be_read_is_an_error_unless_nothing_is_there() {
    // A directory where the file should be: an error that names the file.
    let layout = Layout::new(&shared_catalog(), None);
    std::fs::create_dir_all(layout.user_path()).unwrap();
    let error = layout.load(&[]).unwrap_err();
    assert!(
        matches!(&error, ConfigError::UserCatalog { path, source }
            if path == &layout.user_path() && matches!(**source, ConfigError::Read { .. })),
        "{error:?}"
    );

    // A file where a directory of the path should be: there is no user catalog. The directory is
    // `.config` under `HOME` on unix and `inference-brain` under `%APPDATA%` on Windows.
    let layout = Layout::new(&shared_catalog(), None);
    let home = layout.temp.join("home");
    let place = if cfg!(windows) {
        "home/inference-brain"
    } else {
        "home/.config"
    };
    let file = layout.temp.write(place, "a file, not a directory");
    assert!(file.is_file());
    let config = Config::load_with_env(&layout.shared, |key| {
        (key == USER_HOME_VARIABLE).then(|| home.clone().into_os_string())
    })
    .unwrap();
    assert_eq!(
        config.user_catalog_path(),
        Some(user_catalog_in(&home).as_path()),
        "the loader looked past the file"
    );
    assert_eq!(config.models.len(), 2);
}

#[test]
fn replacing_a_legacy_row_takes_the_runtime_it_registered_with_it() {
    let shared = shared_catalog().replace(
        &row("plain", "plain", "", "\"${config_dir}/plain-template\""),
        &row(
            "legacy",
            "legacy",
            "llama_cpp_dir = \"/opt/legacy-llama\"\n",
            "",
        ),
    );
    let user = row("legacy", "legacy", "", "");
    let layout = Layout::new(&shared, Some(&user));

    let before = Config::load_with_env(&layout.shared, |_| None).unwrap();
    assert!(
        before
            .backends
            .contains_key("legacy-model-llama-cpp-legacy")
    );
    let after = layout.load(&[]).unwrap();

    assert!(!after.backends.contains_key("legacy-model-llama-cpp-legacy"));
    assert!(after.backends.contains_key("llama-cpp"));
}

#[test]
fn unit_tests_see_no_user_configuration_directory() {
    let seen = super::process_environment("XDG_CONFIG_HOME").unwrap();
    assert!(Path::new(&seen).is_absolute());
    assert!(!Path::new(&seen).exists(), "{seen:?}");
    assert_eq!(super::process_environment("PATH"), std::env::var_os("PATH"));

    // `Config::load` is the production entry point, and it looks only there.
    let temp = TempDir::new("user-catalog-process-environment");
    let path = temp.write("inference-brain.models.toml", shared_catalog());
    let config = Config::load(&path).unwrap();
    assert!(
        config
            .user_catalog_path()
            .unwrap()
            .starts_with(Path::new(&seen))
    );
}

/// The directory of a test process cannot exist (below `/dev/null` on Unix): a write derived
/// from it fails at once, for root too, and never reaches the root of the filesystem.
#[test]
fn the_directory_of_a_test_process_can_never_be_created_and_a_load_creates_nothing_under_it() {
    let seen = super::process_environment("XDG_CONFIG_HOME").unwrap();
    let home = Path::new(&seen);

    #[cfg(unix)]
    assert!(
        std::fs::create_dir_all(home).is_err(),
        "no one can create the directory of a test process: {seen:?}"
    );

    // A load that derives the user catalog from the environment creates nothing under it.
    let temp = TempDir::new("user-catalog-no-create");
    let path = temp.write("inference-brain.models.toml", shared_catalog());
    Config::load(&path).unwrap();

    assert!(
        !home.exists(),
        "a load must not create the directory of a test process"
    );
}

// ---- runtime mode profiles declared as data (T-096) -----------------------------------------
/// The table of a profile named `name`, with one mode row.
fn profile_table(name: &str) -> String {
    format!(
        "\n[runtime_mode_profiles.{name}]\n[[runtime_mode_profiles.{name}.modes]]\nname = \"coding\"\nreasoning = \"on\"\ntemperature = \"0.42\"\ntop_p = \"0.90\"\npresence_penalty = \"0.25\"\nhistory = \"keep\"\n"
    )
}

/// The shared catalog with the profile `name` declared in it, and `alpha` on it.
fn shared_with_profile(name: &str) -> String {
    let shared = shared_catalog().replace(
        "runtime_mode_profile = \"qwen\"",
        &format!("runtime_mode_profile = \"{name}\""),
    );
    format!("{shared}{}", profile_table(name))
}

/// The profile word a row resolves to.
fn profile_word(config: &Config, key: &str) -> Option<String> {
    config
        .model(key)
        .and_then(|model| model.runtime_mode_profile.as_ref())
        .map(|profile| profile.word().to_owned())
}

#[test]
fn a_shared_row_naming_a_user_profile_is_refused_on_the_shared_catalog() {
    // A catalog file loads on its own, before any layer: a name of the user catalog is no name of
    // it. The reverse works, and the test of it is below.
    let shared = shared_catalog().replace(
        "runtime_mode_profile = \"qwen\"",
        "runtime_mode_profile = \"card\"",
    );
    let layout = Layout::new(&shared, Some(&profile_table("card")));

    let error = layout
        .load(&[])
        .expect_err("the shared file is judged as itself");

    assert!(
        matches!(
            &error,
            ConfigError::Parse { source, .. }
                if matches!(**source, ConfigError::UnknownModeProfile { .. })
        ),
        "{error:?}"
    );
    let text = error.to_string();
    assert!(text.contains("card"), "{text}: names the name the row asks");
    assert!(
        text.contains("qwen, qwen38, qwen40b"),
        "{text}: lists the names the shared catalog has"
    );
}

#[test]
fn a_user_row_names_a_profile_of_the_shared_catalog() {
    let user = row("alpha", "alpha", "runtime_mode_profile = \"card\"\n", "");
    let layout = Layout::new(&shared_with_profile("card"), Some(&user));

    let config = layout
        .load(&[])
        .expect("the user's row names the shared catalog's profile");

    assert_eq!(profile_word(&config, "alpha"), Some("card".to_owned()));
    assert!(
        matches!(
            config.model("alpha").unwrap().runtime_mode_profile,
            Some(RuntimeModeProfile::Declared(_))
        ),
        "a row of the user catalog names a profile of the shared one"
    );
}

#[test]
fn a_user_profile_named_like_a_shared_profile_is_refused() {
    let shared = shared_with_profile("card");
    let layout = Layout::new(&shared, Some(&profile_table("card")));

    let error = layout
        .load(&[])
        .expect_err("a user profile overrides nothing");

    assert!(
        matches!(
            &error,
            ConfigError::UserCatalog { path, source }
                if path == &layout.user_path()
                    && matches!(&**source, ConfigError::ModeProfileOverride { profile } if profile == "card")
        ),
        "the refusal is the user catalog's, naming its file and the profile: {error:?}"
    );
    let text = error.to_string();
    assert!(text.contains("card"), "{text}: names the profile");
}

#[test]
fn a_user_profile_named_like_a_built_in_is_refused() {
    let layout = Layout::new(&shared_catalog(), Some(&profile_table("qwen")));

    let error = layout
        .load(&[])
        .expect_err("no layer takes a built-in name");

    assert!(error.to_string().contains("built-in"), "{error}");
}
