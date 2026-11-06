//! A typed knob whose value is a path has its `${model_dir}` and `${config_dir}` placeholders
//! expanded when the catalog loads, exactly as the same text is in `args`, and for every backend:
//! the expansion is the loader's, not an adapter's. `$HOME` and other `${...}` stay as written.
use super::expand_model_args;
use crate::config::schema_v2::{Speculative, SpeculativeMode};
use crate::config::{Config, ConfigError, Profile};
use crate::testkit::TempDir;
use std::fs;
use std::path::Path;

/// A schema 2 catalog of one llama.cpp row `m` whose profile has `speculative.model = model`
/// and whose `args` carry the same text after `--draft`.
fn catalog(model: &str) -> String {
    format!(
        r#"schema = 2
[settings]
default_model = "m"
default_preset = "balanced"
default_port = 8081
model_dir = "models"

[backends.engine]
kind = "llama-cpp"
program = "/bin/true"

[presets.balanced]
args = []

[[models]]
key = "m"
file = "m.gguf"
alias = "m"
purpose = "test"
context = 4096
quant = "Q4"
kv = "K=q8_0,V=q8_0"
backend = "synthetic"
backend_kind = "llama-cpp"
backend_runtime = "engine"
hint = "test"
args = ["--draft", "{model}"]

[models.profile]
speculative = {{ mode = "draft", model = "{model}" }}
"#
    )
}

fn load(directory: &TempDir, text: &str) -> Result<Config, ConfigError> {
    let path = directory.write("inference-brain.models.toml", text);
    Config::load_with_env(&path, |_| None)
}

fn draft(config: &Config) -> String {
    let model = config.model("m").unwrap();
    model
        .profile
        .as_ref()
        .and_then(|profile| profile.speculative.as_ref())
        .and_then(|speculative| speculative.model.clone())
        .unwrap()
}

#[test]
fn a_typed_path_expands_its_placeholders_as_the_same_text_in_args_does() {
    for placeholder in [
        "${model_dir}/draft.gguf",
        "${config_dir}/templates/draft.gguf",
    ] {
        let temp = TempDir::new("typed-path");
        let config = load(&temp, &catalog(placeholder)).unwrap();
        let args = &config.model("m").unwrap().args;
        assert!(!args[1].contains("${"), "{}", args[1]);
        // The typed path is the very string the raw argument became.
        assert_eq!(draft(&config), args[1], "{placeholder}");
        assert!(
            Path::new(&draft(&config)).starts_with(temp.join("")),
            "{placeholder}"
        );
    }
    let temp = TempDir::new("typed-path-untouched");
    let config = load(&temp, &catalog("$HOME/${OTHER}/draft.gguf")).unwrap();
    assert_eq!(draft(&config), "$HOME/${OTHER}/draft.gguf");
}

#[cfg(unix)]
#[test]
fn a_typed_path_that_cannot_expand_is_the_error_a_raw_argument_gets() {
    use std::os::unix::ffi::OsStringExt;
    // `${model_dir}` needs a model directory that is text.
    let temp = TempDir::new("typed-path-bytes");
    let mut config = load(&temp, &catalog("${model_dir}/draft.gguf")).unwrap();
    config.settings.model_dir = std::ffi::OsString::from_vec(vec![b'/', 0xff, b'm']).into();
    let model = config.models.iter_mut().next().unwrap();
    model.args = vec!["${model_dir}/draft.gguf".to_owned()];
    let raw = expand_model_args(&mut config, &temp.join(""), None).unwrap_err();
    // The same text in the profile is the same refusal.
    let model = config.models.iter_mut().next().unwrap();
    model.args.clear();
    model.profile = Some(Profile {
        speculative: Some(Speculative {
            model: Some("${model_dir}/draft.gguf".to_owned()),
            ..Speculative::default()
        }),
        ..Profile::default()
    });
    let typed = expand_model_args(&mut config, &temp.join(""), None).unwrap_err();
    assert_eq!(typed.to_string(), raw.to_string());
    assert_eq!(
        typed.to_string(),
        "model `m` argument cannot expand model_dir because the path is not valid UTF-8"
    );
}

#[test]
fn the_expansion_is_the_loaders_and_does_not_depend_on_the_backend() {
    // A row of another engine (PolyStrata takes a typed draft model once it renders the profile)
    // goes through the same function: it is given no backend.
    let temp = TempDir::new("typed-path-backend");
    let mut config = load(&temp, &catalog("${model_dir}/draft.gguf")).unwrap();
    fs::create_dir_all(temp.join("models")).unwrap();
    let model_dir = config.settings.model_dir.clone();
    let model = config.models.iter_mut().next().unwrap();
    model.backend_kind = crate::backend_kind::BackendKind::PolyStrata;
    model.args.clear();
    model.profile = Some(Profile {
        speculative: Some(Speculative {
            mode: Some(SpeculativeMode::Draft),
            model: Some("${config_dir}/${model_dir}".to_owned()),
            ..Speculative::default()
        }),
        ..Profile::default()
    });
    let shared = temp.join("shared");
    expand_model_args(&mut config, &shared, None).unwrap();
    assert_eq!(
        draft(&config),
        format!("{}/{}", shared.display(), model_dir.display())
    );
}
