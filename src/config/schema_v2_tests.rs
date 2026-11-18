//! Schema v2 of the catalog: the `schema` key, the typed `[models.profile]` table and the context
//! derived from it. A file without `schema` must read exactly as it did before.
use super::schema_v2::{
    ExpertsInRam, GpuLayers, KvPair, KvPool, KvPrecision, Placement, PlacementMode, Profile,
    ReasoningBudget, ReasoningMode, Rope, RopeScaling, Sampling, SlotPolicy, SpeculativeMode,
    TokenLimit, Vision, VisionProjector,
};
use super::*;

/// A catalog of one llama.cpp row. `top` comes before the first table, `context` is the row's
/// context line (or nothing) and `profile` is whatever follows the row's own keys.
fn catalog(top: &str, context: &str, profile: &str) -> String {
    format!(
        r#"{top}
[settings]
default_model = "row"
default_preset = "balanced"
default_port = 8081
llama_cpp_dir = "/tmp/llama.cpp"
model_dir = "/tmp/models"

[[models]]
key = "row"
file = "row.gguf"
alias = "row"
purpose = "test"
{context}
quant = "Q4"
kv = "K=q8_0,V=q8_0"
backend = "raw llama.cpp"
hint = "test"
args = []
{profile}
"#
    )
}

/// A v2 catalog of one row on the backend `kind`, on a runtime of its own.
fn catalog_on(kind: &str, context: &str, profile: &str) -> String {
    format!(
        r#"schema = 2
[settings]
default_model = "row"
default_preset = "balanced"
default_port = 8081
model_dir = "/tmp/models"

[backends.engine]
kind = "{kind}"
program = "/usr/bin/true"

[[models]]
key = "row"
file = "row.gguf"
alias = "row"
purpose = "test"
{context}
quant = "Q4"
kv = "K=q8_0,V=q8_0"
backend = "synthetic"
backend_kind = "{kind}"
backend_runtime = "engine"
hint = "test"
args = []
{profile}
"#
    )
}

fn v2(context: &str, profile: &str) -> Result<Config, ConfigError> {
    parse_config(&catalog("schema = 2", context, profile))
}

fn profile_of(config: &Config) -> &Profile {
    config.models[0].profile.as_ref().unwrap()
}

const PUBLIC_V1_CATALOGS: [(&str, &str); 11] = [
    (
        "inference-brain.models.toml",
        include_str!("../../inference-brain.models.toml"),
    ),
    (
        "tests/fixtures/catalog.toml",
        include_str!("../../tests/fixtures/catalog.toml"),
    ),
    (
        "tests/fixtures/polystrata-catalog.toml",
        include_str!("../../tests/fixtures/polystrata-catalog.toml"),
    ),
    (
        "tests/fixtures/slots-catalog.toml",
        include_str!("../../tests/fixtures/slots-catalog.toml"),
    ),
    (
        "tests/fixtures/supervisor-catalog.toml",
        include_str!("../../tests/fixtures/supervisor-catalog.toml"),
    ),
    (
        "examples/freetoken.models.toml",
        include_str!("../../examples/freetoken.models.toml"),
    ),
    (
        "examples/ninfer.models.toml",
        include_str!("../../examples/ninfer.models.toml"),
    ),
    (
        "examples/strata.models.toml",
        include_str!("../../examples/strata.models.toml"),
    ),
    (
        "examples/vllm.models.toml",
        include_str!("../../examples/vllm.models.toml"),
    ),
    (
        "examples/edge0.models.toml",
        include_str!("../../examples/edge0.models.toml"),
    ),
    (
        "examples/basalt.models.toml",
        include_str!("../../examples/basalt.models.toml"),
    ),
];

#[test]
fn a_catalog_without_schema_parses_exactly_as_before() {
    for (name, text) in PUBLIC_V1_CATALOGS {
        let config = parse_config(text).unwrap_or_else(|error| panic!("{name}: {error}"));
        let written = toml::from_str::<toml::Value>(text).unwrap();
        let rows = written["models"].as_array().unwrap();
        assert_eq!(config.models.len(), rows.len(), "{name}");
        for (model, row) in config.models.iter().zip(rows) {
            let context = row["context"].as_integer().unwrap();
            assert_eq!(i64::from(model.context), context, "{name}: {}", model.key);
            assert_eq!(model.profile, None, "{name}: {}", model.key);
        }
    }
}

/// The texts a v1 file gave for a `context` that is absent or not a `u32`, captured before the key
/// became optional for v2: the parser's own message, position and snippet.
#[test]
fn a_v1_file_keeps_the_parsers_text_for_a_bad_context() {
    for (context, expected) in [
        (
            "",
            "TOML parse error at line 9, column 1\n  |\n9 | [[models]]\n  | ^^^^^^^^^^\nmissing field `context`\n",
        ),
        (
            "context = \"abc\"",
            "TOML parse error at line 14, column 11\n   |\n14 | context = \"abc\"\n   |           ^^^^^\ninvalid type: string \"abc\", expected u32\n",
        ),
        (
            "context = -5",
            "TOML parse error at line 14, column 11\n   |\n14 | context = -5\n   |           ^^\ninvalid value: integer `-5`, expected u32\n",
        ),
        (
            "context = 4096.5",
            "TOML parse error at line 14, column 11\n   |\n14 | context = 4096.5\n   |           ^^^^^^\ninvalid type: floating point `4096.5`, expected u32\n",
        ),
    ] {
        let error = parse_config(&catalog("", context, "")).unwrap_err();
        assert!(matches!(error, ConfigError::Toml(_)), "{error:?}");
        assert_eq!(error.to_string(), expected, "context line `{context}`");
    }
}

/// The one place a v1 file reports differently: `context` is optional for the parser now, so
/// a row without it is reported when the whole file has parsed, after any other refusal in the
/// file (a later row, or a later key of the same row). Each text is the parser's own. Changing
/// this order is a decision, not a side effect.
#[test]
fn a_v1_row_without_context_is_reported_after_any_other_refusal() {
    let broken_later_row = format!("{}\n[[models]]\nbogus = 1\n", catalog("", "", ""));
    let error = parse_config(&broken_later_row).unwrap_err();
    assert!(matches!(error, ConfigError::Toml(_)), "{error:?}");
    assert!(
        error.to_string().contains("unknown field `bogus`"),
        "{error}"
    );

    let missing_later_key = catalog("", "", "").replacen("quant = \"Q4\"\n", "", 1);
    let error = parse_config(&missing_later_key).unwrap_err();
    assert!(matches!(error, ConfigError::Toml(_)), "{error:?}");
    assert!(
        error.to_string().contains("missing field `quant`"),
        "{error}"
    );

    let alone = parse_config(&catalog("", "", "")).unwrap_err();
    assert!(
        alone.to_string().contains("missing field `context`"),
        "{alone}"
    );
}

#[test]
fn a_v2_file_without_profiles_reads_like_a_v1_file() {
    let first = parse_config(&catalog("", "context = 4096", "")).unwrap();
    let second = v2("context = 4096", "").unwrap();

    assert_eq!(first, second);
    assert_eq!(second.models[0].context, 4096);
    assert_eq!(second.models[0].profile, None);
}

#[test]
fn schema_2_with_a_profile_table_parses() {
    let profile = r#"
[models.profile]
context_per_slot = 76800
slots = 8
slot_policy = "split_evenly"
kv_pool = "auto"
placement = { mode = "manual", gpu_layers = "all", moe_experts_in_ram = 34, offload_rules = ["blk.0.ffn=CPU", "exps=CPU"] }
kv = { k = "q8_0", v = "turbo4" }
speculative = { mode = "mtp", depth = 3 }
reasoning = { mode = "auto", budget = 4096 }
sampling = { preset = "synthetic-coding", temperature = "0.80", top_p = "0.95", top_k = 20, min_p = "0" }
vision = { projector = "off" }
max_output_tokens = 8192
prefill_chunk = 4096
rope = { scaling = "yarn", scale = 4, original_context = 262144 }
"#;

    let config = v2("", profile).unwrap();
    let parsed = profile_of(&config);

    assert_eq!(parsed.context_per_slot, Some(76800));
    assert_eq!(parsed.slots, Some(8));
    assert_eq!(parsed.slot_policy, Some(SlotPolicy::SplitEvenly));
    assert_eq!(parsed.kv_pool, Some(KvPool::Auto));
    assert_eq!(
        parsed.placement,
        Some(Placement {
            mode: Some(PlacementMode::Manual),
            gpu_layers: Some(GpuLayers::All),
            moe_experts_in_ram: Some(ExpertsInRam::Layers(34)),
            offload_rules: vec!["blk.0.ffn=CPU".into(), "exps=CPU".into()],
        })
    );
    assert_eq!(
        parsed.kv,
        Some(KvPrecision::Pair(KvPair {
            k: Some("q8_0".into()),
            v: Some("turbo4".into()),
        }))
    );
    let speculative = parsed.speculative.as_ref().unwrap();
    assert_eq!(speculative.mode, Some(SpeculativeMode::Mtp));
    assert_eq!(speculative.depth, Some(3));
    let reasoning = parsed.reasoning.as_ref().unwrap();
    assert_eq!(reasoning.mode, Some(ReasoningMode::Auto));
    assert_eq!(reasoning.budget, Some(ReasoningBudget::Tokens(4096)));
    assert_eq!(
        parsed.sampling,
        Some(Sampling {
            preset: Some("synthetic-coding".into()),
            temperature: Some("0.80".into()),
            top_p: Some("0.95".into()),
            top_k: Some("20".into()),
            min_p: Some("0".into()),
            ..Sampling::default()
        })
    );
    assert_eq!(
        parsed.vision,
        Some(Vision {
            projector: Some(VisionProjector::Off)
        })
    );
    assert_eq!(parsed.max_output_tokens, Some(TokenLimit::Tokens(8192)));
    assert_eq!(parsed.prefill_chunk, Some(4096));
    assert_eq!(
        parsed.rope,
        Some(Rope {
            scaling: Some(RopeScaling::Yarn),
            scale: Some("4".into()),
            original_context: Some(262144),
        })
    );
    // The row's v1 keys are untouched by the profile (M-11).
    assert_eq!(config.models[0].backend, "raw llama.cpp");
    assert_eq!(config.models[0].kv, "K=q8_0,V=q8_0");
}

#[test]
fn a_knob_can_be_off_and_a_free_text_backend_value_is_carried_as_written() {
    let profile = r#"
[models.profile]
context_per_slot = 4096
placement = { mode = "manual", gpu_layers = 99 }
kv = "int8"
speculative = { mode = "off" }
reasoning = { mode = "high", budget = 0 }
vision = { projector = "auto" }
max_output_tokens = -1
"#;
    let config = v2("", profile).unwrap();
    let parsed = profile_of(&config);

    assert_eq!(
        parsed.placement.as_ref().unwrap().gpu_layers,
        Some(GpuLayers::Count(99))
    );
    assert_eq!(parsed.kv, Some(KvPrecision::Both("int8".into())));
    let speculative = parsed.speculative.as_ref().unwrap();
    assert_eq!(speculative.mode, Some(SpeculativeMode::Off));
    let reasoning = parsed.reasoning.as_ref().unwrap();
    assert_eq!(reasoning.mode, Some(ReasoningMode::Other("high".into())));
    assert_eq!(reasoning.budget, Some(ReasoningBudget::Tokens(0)));
    assert_eq!(
        parsed.vision,
        Some(Vision {
            projector: Some(VisionProjector::Auto)
        })
    );
    assert_eq!(
        parsed.max_output_tokens,
        Some(TokenLimit::Other("-1".into()))
    );

    let words = r#"
[models.profile]
context_per_slot = 4096
placement = { gpu_layers = "auto", moe_experts_in_ram = "all" }
speculative = { mode = "draft-mtp,ngram-mod" }
reasoning = { budget = "unlimited" }
max_output_tokens = "unlimited"
"#;
    let config = v2("", words).unwrap();
    let parsed = profile_of(&config);
    let placement = parsed.placement.as_ref().unwrap();
    assert_eq!(placement.gpu_layers, Some(GpuLayers::Auto));
    assert_eq!(placement.moe_experts_in_ram, Some(ExpertsInRam::All));
    assert_eq!(
        parsed.speculative.as_ref().unwrap().mode,
        Some(SpeculativeMode::Other("draft-mtp,ngram-mod".into()))
    );
    assert_eq!(
        parsed.reasoning.as_ref().unwrap().budget,
        Some(ReasoningBudget::Unlimited)
    );
    assert_eq!(parsed.max_output_tokens, Some(TokenLimit::Unlimited));
}

#[test]
fn schema_3_is_refused_naming_the_found_value() {
    for found in [1, 3, 17] {
        let error =
            parse_config(&catalog(&format!("schema = {found}"), "context = 4096", "")).unwrap_err();

        assert!(
            matches!(error, ConfigError::UnsupportedSchema { found: seen } if seen == found),
            "{error:?}"
        );
        let text = error.to_string();
        assert!(text.contains(&format!("schema {found};")), "{text}");
        assert!(text.contains("omit it"), "{text}");
    }
    let text = parse_config(&catalog("schema = \"2\"", "context = 4096", "")).unwrap_err();
    assert!(matches!(text, ConfigError::Toml(_)), "{text:?}");
    assert!(text.to_string().contains("expected u32"), "{text}");
}

/// A newer file adds keys this build has never heard of; the version still decides first.
#[test]
fn a_newer_file_is_refused_by_its_version_whatever_else_it_holds() {
    let newer = r#"schema = 3
telemetry = { sink = "none" }

[settings]
default_model = "row"
default_preset = "balanced"
default_port = 8081
model_dir = "/tmp/models"
future_setting = 1

[[models]]
key = "row"
file = "row.gguf"
alias = "row"
purpose = "test"
quant = "Q4"
kv = "K=q8_0,V=q8_0"
backend = "raw llama.cpp"
hint = "test"
args = []
future_row_key = true

[models.profile]
future_knob = 3
"#;
    let error = parse_config(newer).unwrap_err();

    assert!(
        matches!(error, ConfigError::UnsupportedSchema { found: 3 }),
        "{error:?}"
    );
}

#[test]
fn a_profile_table_in_a_v1_file_is_refused() {
    let error = parse_config(&catalog(
        "",
        "context = 4096",
        "[models.profile]\nslots = 2",
    ))
    .unwrap_err();

    assert!(matches!(error, ConfigError::ProfileInV1File), "{error:?}");
}

#[test]
fn a_row_with_context_and_a_typed_context_is_a_config_error() {
    let error = v2(
        "context = 614400",
        "[models.profile]\ncontext_per_slot = 76800",
    )
    .unwrap_err();

    assert!(
        matches!(&error, ConfigError::ContextAndProfileContext { key } if key == "row"),
        "{error:?}"
    );
}

#[test]
fn a_v2_row_without_any_context_is_refused() {
    for profile in ["", "[models.profile]\nslots = 8"] {
        let error = v2("", profile).unwrap_err();

        assert!(
            matches!(&error, ConfigError::MissingContext { key } if key == "row"),
            "{profile:?}: {error:?}"
        );
    }
}

#[test]
fn a_row_keeps_its_v1_context_beside_a_profile_without_a_typed_one() {
    let config = v2("context = 614400", "[models.profile]\nslots = 8").unwrap();

    assert_eq!(config.models[0].context, 614400);
    assert_eq!(profile_of(&config).slots, Some(8));
}

#[test]
fn floats_keep_their_written_spelling() {
    let profile = r#"
[models.profile]
context_per_slot = 4096
sampling = { temperature = "0.80", top_p = "0.950", min_p = "0", repeat_penalty = "1.10", presence_penalty = "-0.5", frequency_penalty = "1e-3", top_k = "40" }
speculative = { p_min = "0.50" }
rope = { scale = "1.50" }
"#;
    let config = v2("", profile).unwrap();
    let parsed = profile_of(&config);
    let sampling = parsed.sampling.as_ref().unwrap();

    assert_eq!(sampling.temperature.as_deref(), Some("0.80"));
    assert_eq!(sampling.top_p.as_deref(), Some("0.950"));
    assert_eq!(sampling.min_p.as_deref(), Some("0"));
    assert_eq!(sampling.repeat_penalty.as_deref(), Some("1.10"));
    assert_eq!(sampling.presence_penalty.as_deref(), Some("-0.5"));
    assert_eq!(sampling.frequency_penalty.as_deref(), Some("1e-3"));
    assert_eq!(sampling.top_k.as_deref(), Some("40"));
    assert_eq!(
        parsed.speculative.as_ref().unwrap().p_min.as_deref(),
        Some("0.50")
    );
    assert_eq!(parsed.rope.as_ref().unwrap().scale.as_deref(), Some("1.50"));
}

#[test]
fn a_decimal_that_cannot_keep_its_spelling_or_is_no_number_is_refused() {
    for value in ["0.80", "\"warm\"", "\"NaN\"", "\"inf\"", "\"\"", "true"] {
        let profile = format!(
            "[models.profile]\ncontext_per_slot = 4096\nsampling = {{ temperature = {value} }}"
        );
        let error = v2("", &profile).unwrap_err();

        assert!(matches!(error, ConfigError::Toml(_)), "{value}: {error:?}");
        assert!(
            error
                .to_string()
                .contains("expected a decimal number written as text"),
            "{value}: {error}"
        );
    }
}

#[test]
fn an_unknown_profile_key_is_refused() {
    for (profile, unknown) in [
        (
            "[models.profile]\ncontext_per_slot = 4096\nplacement = { mode = \"fit\", layers = 3 }",
            "layers",
        ),
        (
            "[models.profile]\ncontext_per_slot = 4096\nkv = { k = \"q8_0\", w = \"q8_0\" }",
            "w",
        ),
        (
            "[models.profile]\ncontext_per_slot = 4096\nrope = { scale = \"2\", factor = 2 }",
            "factor",
        ),
    ] {
        let error = v2("", profile).unwrap_err();

        assert!(
            matches!(error, ConfigError::Toml(_)),
            "{profile}: {error:?}"
        );
        let expected = format!("unknown field `{unknown}`");
        assert!(error.to_string().contains(&expected), "{error}");
    }
}

/// A key written below `[models.profile]` belongs to the profile; the refusal says where a row
/// key goes.
#[test]
fn a_row_key_below_the_profile_header_is_refused_with_where_it_goes() {
    for key in ["args = []", "contxt = 1"] {
        let profile = format!("[models.profile]\ncontext_per_slot = 4096\n{key}");
        let text = catalog("schema = 2", "", &profile).replacen("args = []\n", "", 1);
        let error = parse_config(&text).unwrap_err();

        assert!(
            matches!(error, ConfigError::KeyBelowProfile { .. }),
            "{error:?}"
        );
        let name = key.split(' ').next().unwrap();
        let shown = error.to_string();
        assert!(
            shown.contains(&format!("unknown field `{name}`")),
            "{shown}"
        );
        assert!(
            shown.ends_with(
                "hint: a key of the row itself (`args`, `context`, ...) goes above `[models.profile]`; every key written below that header belongs to the profile"
            ),
            "{shown}"
        );
    }
}

#[test]
fn the_version_below_a_table_is_refused_with_where_it_goes() {
    let text =
        catalog("", "context = 4096", "").replacen("[settings]\n", "[settings]\nschema = 2\n", 1);
    let error = parse_config(&text).unwrap_err();

    assert!(
        matches!(error, ConfigError::SchemaBelowTable { .. }),
        "{error:?}"
    );
    let shown = error.to_string();
    assert!(shown.contains("unknown field `schema`"), "{shown}");
    assert!(
        shown.ends_with(
            "hint: `schema` is a top-level key; write it above the first table, not under `[settings]` or a row"
        ),
        "{shown}"
    );
}

#[test]
fn a_word_outside_a_closed_set_is_refused() {
    for (line, offender) in [
        ("slot_policy = \"pooled\"", "pooled"),
        ("vision = { projector = \"mm.gguf\" }", "mm.gguf"),
        ("placement = { mode = \"auto\" }", "auto"),
        ("rope = { scaling = \"none\" }", "unknown variant `none`"),
        ("slots = -1", "-1"),
        ("prefill_chunk = \"big\"", "big"),
        ("kv_pool = 1.5", "1.5"),
    ] {
        let profile = format!("[models.profile]\ncontext_per_slot = 4096\n{line}");
        let error = v2("", &profile).unwrap_err();

        assert!(matches!(error, ConfigError::Toml(_)), "{line}: {error:?}");
        assert!(error.to_string().contains(offender), "{line}: {error}");
    }
}

/// `kv_pool` and `moe_experts_in_ram` take a count or their word and nothing else: a typo or a
/// number out of range is an error naming the key, never a value carried to the renderer.
#[test]
fn a_count_knob_with_no_free_text_refuses_what_is_not_a_count_or_its_word() {
    for (line, shown) in [
        (
            "kv_pool = \"atuo\"",
            "kv_pool: \"atuo\" is not a whole number of tokens, or \"auto\"",
        ),
        (
            "kv_pool = -5",
            "kv_pool: -5 is out of range; expected a whole number of tokens, or \"auto\"",
        ),
        (
            "placement = { moe_experts_in_ram = 4294967296 }",
            "placement.moe_experts_in_ram: 4294967296 is out of range; expected a whole number of layers, or \"all\"",
        ),
        (
            "placement = { moe_experts_in_ram = \"most\" }",
            "placement.moe_experts_in_ram: \"most\" is not a whole number of layers, or \"all\"",
        ),
    ] {
        let profile = format!("[models.profile]\ncontext_per_slot = 4096\n{line}");
        let error = v2("", &profile).unwrap_err();

        assert!(matches!(error, ConfigError::Toml(_)), "{line}: {error:?}");
        assert!(error.to_string().contains(shown), "{line}: {error}");
    }
}

/// A number has one spelling: the number. Text that holds one is refused, with the fix.
#[test]
fn a_number_written_as_text_is_refused_with_the_fix() {
    for (line, shown) in [
        (
            "placement = { gpu_layers = \"99\" }",
            "placement.gpu_layers: \"99\" is a number written as text; write it without quotes (placement.gpu_layers = 99)",
        ),
        (
            "reasoning = { budget = \"-1\" }",
            "reasoning.budget: \"-1\" is a number written as text; write it without quotes (reasoning.budget = -1)",
        ),
        (
            "max_output_tokens = \"8192\"",
            "max_output_tokens: \"8192\" is a number written as text; write it without quotes",
        ),
        (
            "kv_pool = \"262144\"",
            "kv_pool: \"262144\" is a number written as text; write it without quotes",
        ),
    ] {
        let profile = format!("[models.profile]\ncontext_per_slot = 4096\n{line}");
        let error = v2("", &profile).unwrap_err();

        assert!(matches!(error, ConfigError::Toml(_)), "{line}: {error:?}");
        assert!(error.to_string().contains(shown), "{line}: {error}");
    }
}

#[test]
fn the_off_value_of_the_context_extension_is_off() {
    let config = v2(
        "",
        "[models.profile]\ncontext_per_slot = 4096\nrope = { scaling = \"off\" }",
    )
    .unwrap();

    assert_eq!(
        profile_of(&config).rope.as_ref().unwrap().scaling,
        Some(RopeScaling::Off)
    );
}

#[test]
fn context_is_derived_for_each_slot_policy() {
    // A split divides the budget; a shared pool and a replica do not. Each policy on a backend
    // that offers it.
    for (kind, policy, expected) in [
        ("llama-cpp", "split_evenly", 614_400),
        ("llama-cpp", "shared_pool", 76_800),
        ("ninfer", "shared_pool", 76_800),
        ("vllm", "shared_pool", 76_800),
        ("strata", "replicated", 76_800),
        ("polystrata", "replicated", 76_800),
    ] {
        let profile = format!(
            "[models.profile]\ncontext_per_slot = 76800\nslots = 8\nslot_policy = \"{policy}\""
        );
        let config = parse_config(&catalog_on(kind, "", &profile)).unwrap();

        assert_eq!(config.models[0].context, expected, "{kind} {policy}");
        assert_eq!(
            profile_of(&config).context_per_slot,
            Some(76_800),
            "{kind} {policy}"
        );
    }
}

/// The policies an engine offers come from the same declaration as its default policy
/// (`capabilities().slot_context`), not from a list of backends.
#[test]
fn a_slot_policy_the_backend_cannot_do_is_refused() {
    for (kind, policy) in [
        ("ninfer", "split_evenly"),
        ("ninfer", "replicated"),
        ("llama-cpp", "replicated"),
        ("vllm", "split_evenly"),
        ("freetoken", "split_evenly"),
        // Strata and PolyStrata give every slot the whole context: they replicate, they neither
        // split it nor pool it.
        ("strata", "split_evenly"),
        ("strata", "shared_pool"),
        ("polystrata", "split_evenly"),
        ("polystrata", "shared_pool"),
    ] {
        let profile = format!(
            "[models.profile]\ncontext_per_slot = 76800\nslots = 8\nslot_policy = \"{policy}\""
        );
        let error = parse_config(&catalog_on(kind, "", &profile)).unwrap_err();

        assert!(
            matches!(&error, ConfigError::SlotPolicyUnsupported { key, .. } if key == "row"),
            "{kind} {policy}: {error:?}"
        );
        assert_eq!(
            error.to_string(),
            format!("model `row`: backend `{kind}` cannot do slot_policy `{policy}`")
        );
    }
}

/// A row that names no policy gets the one its backend's way of sharing the context implies, from
/// the same declaration; a backend that does not divide it has none.
#[test]
fn the_default_slot_policy_of_each_backend_comes_from_its_declaration() {
    use crate::backend_kind::BackendKind;
    for (kind, expected) in [
        (BackendKind::LlamaCpp, Some(SlotPolicy::SplitEvenly)),
        (BackendKind::NInfer, Some(SlotPolicy::SharedPool)),
        (BackendKind::Strata, Some(SlotPolicy::Replicated)),
        (BackendKind::PolyStrata, Some(SlotPolicy::Replicated)),
        (BackendKind::Vllm, None),
        (BackendKind::FreeToken, None),
    ] {
        let found = SlotPolicy::default_for(kind.capabilities().slot_context);
        assert_eq!(found, expected, "{}", kind.as_str());
    }
}

#[test]
fn zero_slots_are_refused_naming_the_row() {
    for (context, profile) in [
        ("", "[models.profile]\ncontext_per_slot = 4096\nslots = 0"),
        ("context = 4096", "[models.profile]\nslots = 0"),
    ] {
        let error = v2(context, profile).unwrap_err();

        assert!(
            matches!(&error, ConfigError::ProfileSlotsZero { key } if key == "row"),
            "{profile}: {error:?}"
        );
    }
}

#[test]
fn context_follows_the_backends_own_policy_when_the_row_names_none() {
    let profile = "[models.profile]\ncontext_per_slot = 76800\nslots = 8";
    for (kind, expected) in [
        ("llama-cpp", 614_400),
        ("vllm", 76_800),
        ("ninfer", 76_800),
        ("freetoken", 76_800),
        ("strata", 76_800),
        ("polystrata", 76_800),
    ] {
        let config = parse_config(&catalog_on(kind, "", profile)).unwrap();

        assert_eq!(config.models[0].context, expected, "{kind}");
    }
    // Slots left out count as one.
    let single = parse_config(&catalog_on(
        "llama-cpp",
        "",
        "[models.profile]\ncontext_per_slot = 76800",
    ))
    .unwrap();
    assert_eq!(single.models[0].context, 76_800);
}

#[test]
fn a_context_that_overflows_is_refused_naming_the_row() {
    let profile = "[models.profile]\ncontext_per_slot = 4294967295\nslots = 2\nslot_policy = \"split_evenly\"";
    let error = v2("", profile).unwrap_err();

    assert!(
        matches!(&error, ConfigError::ProfileContextOverflow { key } if key == "row"),
        "{error:?}"
    );
}

#[test]
fn kv_pool_defaults_to_the_ceiling() {
    let unset = v2(
        "",
        "[models.profile]\ncontext_per_slot = 262144\nslots = 4\nslot_policy = \"shared_pool\"",
    )
    .unwrap();
    let profile = profile_of(&unset);

    assert_eq!(profile.kv_pool, None);
    assert_eq!(
        profile.effective_kv_pool(),
        Some(KvPool::Tokens(262_144)),
        "the pool is the ceiling, never per-slot times slots (M-13)"
    );
    assert_eq!(unset.models[0].context, 262_144);

    let auto = v2(
        "",
        "[models.profile]\ncontext_per_slot = 262144\nkv_pool = \"auto\"",
    )
    .unwrap();
    assert_eq!(profile_of(&auto).effective_kv_pool(), Some(KvPool::Auto));

    let stated = v2(
        "",
        "[models.profile]\ncontext_per_slot = 65536\nslots = 4\nkv_pool = 262144",
    )
    .unwrap();
    assert_eq!(
        profile_of(&stated).effective_kv_pool(),
        Some(KvPool::Tokens(262_144))
    );
    assert_eq!(Profile::default().effective_kv_pool(), None);
}

#[test]
fn the_new_errors_read_as_documented() {
    let texts = [
        (
            ConfigError::UnsupportedSchema { found: 3 },
            "unsupported catalog schema 3; this build reads `schema = 2`, and a v1 catalog has no `schema` key, so omit it",
        ),
        (
            ConfigError::ProfileInV1File,
            "a `[models.profile]` table needs `schema = 2` at the top of the catalog; a file without `schema` is the v1 form",
        ),
        (
            ConfigError::ContextAndProfileContext { key: "row".into() },
            "model `row` sets both `context` and `profile.context_per_slot`; use one of them",
        ),
        (
            ConfigError::MissingContext { key: "row".into() },
            "model `row` has no `context` (a schema 2 row may state `context_per_slot` in `[models.profile]` instead)",
        ),
        (
            ConfigError::ProfileSlotsZero { key: "row".into() },
            "model `row`: `profile.slots` must be at least 1",
        ),
        (
            ConfigError::ProfileContextOverflow { key: "row".into() },
            "model `row`: `profile.context_per_slot` times `profile.slots` does not fit a context length",
        ),
    ];
    for (error, text) in texts {
        assert_eq!(error.to_string(), text);
    }
}

#[test]
fn the_schema_2_example_parses_with_its_derived_context() {
    let config = parse_config(include_str!("../../examples/schema-v2.models.toml")).unwrap();

    assert_eq!(config.models.len(), 2);
    let swarm = &config.models[0];
    assert_eq!(swarm.key, "example-swarm");
    assert_eq!(swarm.backend_kind(), BackendKind::LlamaCpp);
    assert_eq!(swarm.context, 8 * 76_800);
    assert_eq!(swarm.profile.as_ref().unwrap().slots, Some(8));
    assert!(
        swarm
            .args
            .iter()
            .all(|arg| arg != "--parallel" && arg != "-np")
    );
    let single = &config.models[1];
    assert_eq!(single.context, 32_768);
    assert_eq!(single.profile, None);
}

/// The three places that spell a policy (`ALL` and `as_str` here, the serde names) agree, and a
/// new policy cannot be added without being listed: the `match` below stops compiling.
#[test]
fn every_slot_policy_is_listed_and_spelled_alike_everywhere() {
    fn listed(policy: SlotPolicy) -> bool {
        match policy {
            SlotPolicy::SplitEvenly | SlotPolicy::SharedPool | SlotPolicy::Replicated => {
                SlotPolicy::ALL.contains(&policy)
            }
        }
    }
    for policy in SlotPolicy::ALL {
        assert!(listed(policy), "{policy:?}");
        assert_eq!(SlotPolicy::from_word(policy.as_str()), Some(policy));
        let profile = format!(
            "[models.profile]\ncontext_per_slot = 4096\nslot_policy = \"{}\"",
            policy.as_str()
        );
        let on = if policy == SlotPolicy::Replicated {
            "strata"
        } else {
            "llama-cpp"
        };
        let config = parse_config(&catalog_on(on, "", &profile)).unwrap();
        assert_eq!(profile_of(&config).slot_policy, Some(policy));
    }
    assert_eq!(SlotPolicy::from_word("pooled"), None);
}
