//! The two figures Strata bounds by the memory follow it (md1, fix round): the length of a reply
//! (`max_output_tokens`, `--default-max-tokens`, below the memory) and the resident window of the KV
//! cache (`kv_resident`, `--kv-resident`, within it). A typed figure is lowered to what the engine
//! takes for the memory the row has, so the row loads and launches at every size of memory with
//! the figure it states; the same option written in `args` is judged as written, as before. A
//! figure the row leaves out is never written.

use super::{model_mut, polystrata_config, request, strata_config, strings};
use crate::backend_kind::BackendKind;
use crate::config::schema_v2::TokenLimit;
use crate::config::{Config, ConfigError, ModelConfig, Profile};
use crate::launch::knobs::RowKeys;
use crate::launch::lift::{LiftError, edit_of, field_names, lift};
use crate::launcher::build_command;
use crate::testkit::TempDir;

const STRATA_KEY: &str = "llama-test";
const POLY_KEY: &str = "polystrata-test";

/// The sizes of memory the window offers, and the rows the owner's catalog has above them.
const MEMORIES: [u32; 10] = [
    4096, 8192, 16_384, 32_768, 65_536, 131_072, 204_800, 262_144, 524_288, 1_048_576,
];

/// The row without the option `name` and its value.
fn without_option(model: &mut ModelConfig, name: &str) {
    while let Some(at) = model.args.iter().position(|arg| arg == name) {
        model.args.drain(at..=(at + 1).min(model.args.len() - 1));
    }
}

/// A Strata row whose reply length and resident window are typed figures, with none in `args`.
fn typed_strata(root: &TempDir, reply: u32, resident: u32) -> Config {
    let mut config = strata_config(root);
    let model = model_mut(&mut config, STRATA_KEY);
    without_option(model, "--default-max-tokens");
    without_option(model, "--kv-resident");
    model.profile = Some(Profile {
        max_output_tokens: Some(TokenLimit::Tokens(reply)),
        kv_resident: Some(resident),
        ..Profile::default()
    });
    config
}

fn value_in(config: &Config, key: &str, name: &str) -> Option<String> {
    let command = build_command(config, &request(key, "balanced", None, &[])).ok()?;
    let at = command.args.iter().position(|arg| arg == name)?;
    command.args.get(at + 1).cloned()
}

#[test]
fn a_typed_reply_length_and_window_follow_the_memory_at_every_size() {
    let root = TempDir::new("md1-follow-sizes");
    for context in MEMORIES {
        let mut config = typed_strata(&root, 131_072, 32_768);
        model_mut(&mut config, STRATA_KEY).context = context;
        let at = format!("memory {context}");
        assert_eq!(
            value_in(&config, STRATA_KEY, "--max-context"),
            Some(context.to_string()),
            "{at}"
        );
        // Below the memory for the reply, within it for the window.
        assert_eq!(
            value_in(&config, STRATA_KEY, "--default-max-tokens"),
            Some(131_072.min(context - 1).to_string()),
            "{at}"
        );
        assert_eq!(
            value_in(&config, STRATA_KEY, "--kv-resident"),
            Some(32_768.min(context).to_string()),
            "{at}"
        );
    }
}

#[test]
fn polystrata_lowers_the_reply_length_and_has_no_window() {
    let root = TempDir::new("md1-follow-poly");
    for context in [4096, 16_384, 1_048_576] {
        let mut config = polystrata_config(&root);
        let model = model_mut(&mut config, POLY_KEY);
        without_option(model, "--default-max-tokens");
        model.context = context;
        model.profile = Some(Profile {
            max_output_tokens: Some(TokenLimit::Tokens(131_072)),
            ..Profile::default()
        });
        assert_eq!(
            value_in(&config, POLY_KEY, "--default-max-tokens"),
            Some(131_072.min(context - 1).to_string()),
            "memory {context}"
        );
    }
    assert!(
        !field_names(BackendKind::PolyStrata.spec()).contains(&"kv_resident"),
        "PolyStrata has no resident window"
    );
}

#[test]
fn a_figure_the_row_leaves_out_is_not_written() {
    let root = TempDir::new("md1-follow-unset");
    let mut config = typed_strata(&root, 131_072, 32_768);
    model_mut(&mut config, STRATA_KEY).profile = Some(Profile::default());
    for name in ["--default-max-tokens", "--kv-resident"] {
        assert_eq!(value_in(&config, STRATA_KEY, name), None, "{name}");
    }
}

#[test]
fn a_figure_at_or_below_the_bound_is_written_as_it_is() {
    let root = TempDir::new("md1-follow-fits");
    let mut config = typed_strata(&root, 1000, 2000);
    model_mut(&mut config, STRATA_KEY).context = 4096;
    assert_eq!(
        value_in(&config, STRATA_KEY, "--default-max-tokens").as_deref(),
        Some("1000")
    );
    assert_eq!(
        value_in(&config, STRATA_KEY, "--kv-resident").as_deref(),
        Some("2000")
    );
    // The bounds themselves: one below the memory for the reply, the memory for the window.
    let mut at_bound = typed_strata(&root, 4095, 4096);
    model_mut(&mut at_bound, STRATA_KEY).context = 4096;
    assert_eq!(
        value_in(&at_bound, STRATA_KEY, "--default-max-tokens").as_deref(),
        Some("4095")
    );
    assert_eq!(
        value_in(&at_bound, STRATA_KEY, "--kv-resident").as_deref(),
        Some("4096")
    );
}

#[test]
fn the_same_options_in_args_are_judged_as_written() {
    let root = TempDir::new("md1-follow-raw");
    let mut config = strata_config(&root);
    let model = model_mut(&mut config, STRATA_KEY);
    without_option(model, "--default-max-tokens");
    without_option(model, "--kv-resident");
    model.context = 16_384;
    let mut raw = config.clone();
    model_mut(&mut raw, STRATA_KEY)
        .args
        .extend(strings(&["--default-max-tokens", "131072"]));
    let refused = build_command(&raw, &request(STRATA_KEY, "balanced", None, &[]))
        .unwrap_err()
        .to_string();
    assert_eq!(
        refused,
        "invalid Strata option `--default-max-tokens` value `131072`"
    );
    let mut raw = config;
    model_mut(&mut raw, STRATA_KEY)
        .args
        .extend(strings(&["--kv-resident", "32768"]));
    let refused = build_command(&raw, &request(STRATA_KEY, "balanced", None, &[]))
        .unwrap_err()
        .to_string();
    assert_eq!(
        refused,
        "invalid Strata option `--kv-resident` value `32768`"
    );
}

/// A schema 2 catalog of one row `m` of `kind` with the memory 8192, `profile` after it.
pub(super) fn catalog_of(kind: &str, profile: &str) -> String {
    format!(
        r#"schema = 2
[settings]
default_model = "m"
default_preset = "balanced"
default_port = 8081
model_dir = "/srv/models"

[backends.engine]
kind = "{kind}"
program = "/bin/true"

[presets.balanced]
args = []

[[models]]
key = "m"
file = "m.gguf"
alias = "m"
purpose = "test"
context = 8192
quant = "Q4"
kv = "int8"
backend = "synthetic"
backend_kind = "{kind}"
backend_runtime = "engine"
hint = "test"
args = []
{profile}
"#
    )
}

pub(super) fn load(text: &str) -> Result<Config, ConfigError> {
    let temp = TempDir::new("md1-follow-load");
    let path = temp.write("inference-brain.models.toml", text);
    Config::load_with_env(&path, |_| None)
}

#[test]
fn a_catalog_with_figures_above_its_memory_loads_on_the_engines_that_follow_it() {
    let above = "[models.profile]\nmax_output_tokens = 131072\nkv_resident = 32768";
    let loaded = load(&catalog_of("strata", above));
    assert!(loaded.is_ok(), "{:?}", loaded.err());
    let reply = "[models.profile]\nmax_output_tokens = 131072";
    let loaded = load(&catalog_of("polystrata", reply));
    assert!(loaded.is_ok(), "{:?}", loaded.err());
    // PolyStrata has no resident window, and a figure the engine does not bound by the memory is
    // still refused above it.
    let refused = load(&catalog_of("polystrata", above))
        .unwrap_err()
        .to_string();
    assert_eq!(
        refused,
        "model `m`: PolyStrata has no option for the typed knob `kv_resident`"
    );
    let refused = load(&catalog_of(
        "llama-cpp",
        "[models.profile]\nkv_resident = 4096",
    ))
    .unwrap_err()
    .to_string();
    assert_eq!(
        refused,
        "model `m`: llama.cpp has no option for the typed knob `kv_resident`"
    );
    // A figure of nothing is still no figure.
    let refused = load(&catalog_of("strata", "[models.profile]\nkv_resident = 0"));
    assert!(refused.is_err());
}

#[test]
fn a_figure_is_an_edit_whatever_the_memory_and_a_raw_one_lifts_into_it() {
    let root = TempDir::new("md1-follow-edit");
    let spec = BackendKind::Strata.spec();
    for field in ["max_output_tokens", "kv_resident"] {
        assert!(field_names(spec).contains(&field), "{field}");
    }
    let mut config = strata_config(&root);
    let model = model_mut(&mut config, STRATA_KEY);
    model.context = 262_144;
    let row = config.resolve_model(STRATA_KEY).unwrap();
    for (field, value, flag) in [
        ("max_output_tokens", "131072", "--default-max-tokens"),
        ("kv_resident", "32768", "--kv-resident"),
    ] {
        // Above the memory of a smaller row the edit is still taken: the figure follows.
        let edit = edit_of(spec, field, "400000").unwrap();
        let small = RowKeys {
            context: Some(8192),
            ..RowKeys::default()
        };
        let taken = lift(spec, &row.args, &mut Profile::default(), &edit, &small);
        assert!(taken.is_ok(), "{field}: {taken:?}");
        // The row's own argument moves into the profile where it states the same figure.
        let edit = edit_of(spec, field, value).unwrap();
        let mut profile = Profile::default();
        let keys = RowKeys {
            context: Some(row.context),
            ..RowKeys::default()
        };
        let lifted = lift(spec, &row.args, &mut profile, &edit, &keys).unwrap();
        assert!(!lifted.args.iter().any(|arg| arg == flag), "{field}");
        let zero = edit_of(spec, field, "0").unwrap();
        let refused = lift(spec, &row.args, &mut Profile::default(), &zero, &keys);
        assert!(
            matches!(refused, Err(LiftError::ValueRefused { .. })),
            "{field}"
        );
    }
}
