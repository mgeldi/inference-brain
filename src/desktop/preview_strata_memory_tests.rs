//! The Memory slider over a Strata row whose figures the memory bounds (fix round). The row
//! at a million tokens states a reply length of 131072 and a resident window of 32768 as typed
//! figures: at every size of memory the window offers, from 4K to the row's own, the preview
//! answers, the edit applies to the catalog text and the catalog loads, and the command carries
//! the figures lowered to what the engine takes for that memory (`launch::follow`). The preview
//! says which figures follow the memory. The same two options written in `args` keep the engine's
//! refusal, with its words, because an argument is judged as written.

use super::preview::{KnobEdit, KnobGate, PreviewError, ProfilePreview};
use super::preview_strata_tests::Case;
use crate::config::Config;
use crate::profile_edit;

const ROWS: &str = r#"
# a row at a million tokens, its figures typed and its rope scaling in the arguments
[[models]]
key = "typed"
file = "strata-fixture/model-00001-of-00002.gguf"
alias = "typed"
purpose = "test"
context = 1048576
quant = "IQ3_S"
kv = "int8"
backend = "strata"
backend_kind = "strata"
backend_runtime = "strata"
served_model_id = "synthetic-typed"
hint = "test"
args = ["--pack", @PACK@, "--mtp", @MTP@, "--rope-scaling", "yarn", "--rope-scale", "4", "--yarn-orig-ctx", "262144"]

[models.profile]
max_output_tokens = 131072
kv_resident = 32768

# the same row with its two figures in the arguments, as a catalog written by hand has them
[[models]]
key = "raw"
file = "strata-fixture/model-00001-of-00002.gguf"
alias = "raw"
purpose = "test"
context = 262144
quant = "IQ3_S"
kv = "int8"
backend = "strata"
backend_kind = "strata"
backend_runtime = "strata"
served_model_id = "synthetic-raw"
hint = "test"
args = ["--pack", @PACK@, "--mtp", @MTP@, "--default-max-tokens", "131072", "--kv-resident", "32768"]

# a row as a catalog written by hand has it: every option of the launch in its arguments
[[models]]
key = "shaped"
file = "strata-fixture/model-00001-of-00002.gguf"
alias = "shaped"
purpose = "test"
context = 524288
quant = "IQ3_S"
kv = "int8"
backend = "strata"
backend_kind = "strata"
backend_runtime = "strata"
served_model_id = "synthetic-shaped"
mmproj = "strata-fixture/mmproj.gguf"
hint = "test"
args = ["--pack", @PACK@, "--mtp", @MTP@, "--expert-cache", "auto", "--prefill", "auto", "--spec", "4", "--spec-min-p", "0.5", "--kv", "int8", "--kv-resident", "32768", "--rope-scaling", "yarn", "--rope-scale", "2", "--yarn-orig-ctx", "262144", "--vision", "--image-max-tokens", "1024", "--vram-reserve-mib", "700", "--reasoning-effort", "xhigh", "--default-max-tokens", "131072"]

# a row with only the window in its arguments
[[models]]
key = "raw-window"
file = "strata-fixture/model-00001-of-00002.gguf"
alias = "raw-window"
purpose = "test"
context = 262144
quant = "IQ3_S"
kv = "int8"
backend = "strata"
backend_kind = "strata"
backend_runtime = "strata"
served_model_id = "synthetic-raw-window"
hint = "test"
args = ["--pack", @PACK@, "--mtp", @MTP@, "--kv-resident", "32768"]
"#;

/// Every size of memory the slider offers (its ladder, `desktop/ui/.../context.ts`) and the sizes
/// the row itself has beyond it.
const STOPS: [u32; 10] = [
    4096, 8192, 16_384, 32_768, 65_536, 131_072, 204_800, 262_144, 524_288, 1_048_576,
];

fn memory(tokens: u32) -> KnobEdit {
    KnobEdit {
        field: "context_per_slot".to_owned(),
        value: tokens.to_string(),
    }
}

fn knob<'a>(preview: &'a ProfilePreview, name: &str) -> &'a super::preview::KnobState {
    preview
        .knobs
        .iter()
        .find(|knob| knob.name == name)
        .unwrap_or_else(|| panic!("no knob {name}"))
}

fn command(preview: &ProfilePreview) -> Vec<&str> {
    preview
        .effective_args
        .iter()
        .map(|span| span.text.as_str())
        .collect()
}

#[test]
fn every_size_of_memory_previews_applies_and_carries_the_lowered_figures() {
    let case = Case::with_rows(ROWS);
    let text = std::fs::read_to_string(&case.catalog).expect("the catalog");
    for tokens in STOPS {
        let at = format!("memory {tokens}");
        let preview = case
            .try_preview("typed", &[memory(tokens)])
            .unwrap_or_else(|error| panic!("{at}: {error}"));
        let reply = 131_072.min(tokens - 1);
        let window = 32_768.min(tokens);
        assert_eq!(
            knob(&preview, "context_per_slot").value.as_deref(),
            Some(tokens.to_string().as_str()),
            "{at}"
        );
        // The launch carries the figures lowered to this memory, and the preview says so.
        let carried = command(&preview);
        for want in [
            format!("--max-context {tokens}"),
            format!("--default-max-tokens {reply}"),
            format!("--kv-resident {window}"),
        ] {
            assert!(
                carried.contains(&want.as_str()),
                "{at}: {want} in {carried:?}"
            );
        }
        let reply_knob = knob(&preview, "max_output_tokens");
        assert_eq!(
            reply_knob.value.as_deref(),
            Some(reply.to_string().as_str()),
            "{at}"
        );
        assert_eq!(reply_knob.follows_memory, reply < 131_072, "{at}");
        assert_eq!(reply_knob.gate, KnobGate::Editable, "{at}");
        let window_knob = knob(&preview, "kv_resident");
        assert_eq!(
            window_knob.value.as_deref(),
            Some(window.to_string().as_str()),
            "{at}"
        );
        assert_eq!(window_knob.follows_memory, window < 32_768, "{at}");

        // It applies: the text an apply writes loads, as the daemon loads a catalog.
        let applied = profile_edit::apply(&text, "typed", &[memory(tokens)])
            .unwrap_or_else(|error| panic!("{at}: {error}"));
        let dir = crate::testkit::TempDir::new("md1-follow-apply");
        let path = dir.write("catalog.toml", applied.text.as_bytes());
        let loaded =
            Config::load_with_env(&path, |_| None).unwrap_or_else(|error| panic!("{at}: {error}"));
        assert_eq!(
            loaded.resolve_model("typed").unwrap().context,
            tokens,
            "{at}"
        );
    }
}

#[test]
fn a_row_without_the_figures_states_none_at_any_memory() {
    let case = Case::with_rows(
        ROWS.replace("max_output_tokens = 131072\nkv_resident = 32768\n", "")
            .as_str(),
    );
    for tokens in [4096, 1_048_576] {
        let preview = case.try_preview("typed", &[memory(tokens)]).unwrap();
        let carried = command(&preview);
        assert!(
            carried
                .iter()
                .all(|text| !text.starts_with("--default-max-tokens")
                    && !text.starts_with("--kv-resident")),
            "{carried:?}"
        );
        assert!(!knob(&preview, "kv_resident").follows_memory);
        assert_eq!(knob(&preview, "kv_resident").value, None);
    }
}

#[test]
fn the_figures_in_args_keep_the_engines_refusal_with_its_words() {
    let case = Case::with_rows(ROWS);
    // At its own memory the row previews, and the options are the row's raw ones, not typed.
    let own = case
        .try_preview("raw", &[])
        .expect("the row previews as it is");
    assert!(!knob(&own, "max_output_tokens").follows_memory);
    assert!(command(&own).contains(&"--default-max-tokens 131072"));
    for (row, tokens, option) in [
        ("raw", 65_536, "--default-max-tokens"),
        ("raw-window", 16_384, "--kv-resident"),
    ] {
        let error = case
            .try_preview(row, &[memory(tokens)])
            .expect_err("an argument is judged as written");
        assert!(
            matches!(
                error,
                PreviewError::Candidate { .. } | PreviewError::Launch { .. }
            ),
            "{error}"
        );
        assert!(
            format!("{error:#}").contains(option) || error.to_string().contains(option),
            "{tokens}: {error}"
        );
    }
}

fn typed(field: &str, value: &str) -> KnobEdit {
    KnobEdit {
        field: field.to_owned(),
        value: value.to_owned(),
    }
}

#[test]
fn a_row_shaped_like_a_hand_written_catalog_holds_at_few_memories_until_its_figures_are_typed() {
    let case = Case::with_rows(ROWS);
    // As it is, and down to the memory its two figures need, it previews.
    assert!(case.try_preview("shaped", &[]).is_ok());
    assert!(case.try_preview("shaped", &[memory(262_144)]).is_ok());
    // Below 131072 the reply length in `args` is refused, and below 32768 the window (the engine
    // judges the options in the order the row writes them).
    for (tokens, option) in [(65_536, "--default-max-tokens"), (16_384, "--kv-resident")] {
        let error = case.try_preview("shaped", &[memory(tokens)]).unwrap_err();
        assert!(error.to_string().contains(option), "{tokens}: {error}");
    }
    // Typing the two figures (the edit of the profile that moves them out of the arguments) is
    // what makes every size of memory hold: the lift names the two options it takes.
    let figures = [
        typed("max_output_tokens", "131072"),
        typed("kv_resident", "32768"),
    ];
    for tokens in STOPS {
        let mut edits = figures.to_vec();
        edits.push(memory(tokens));
        let preview = case
            .try_preview("shaped", &edits)
            .unwrap_or_else(|error| panic!("memory {tokens}: {error}"));
        let lifted = preview
            .lift_required
            .as_ref()
            .map(|diff| diff.lifted.join(" "))
            .unwrap_or_default();
        assert!(
            lifted.contains("--default-max-tokens 131072"),
            "{tokens}: {lifted}"
        );
        assert!(lifted.contains("--kv-resident 32768"), "{tokens}: {lifted}");
        let carried = command(&preview);
        assert!(
            carried.contains(&format!("--default-max-tokens {}", 131_072.min(tokens - 1)).as_str()),
            "{tokens}: {carried:?}"
        );
        assert!(
            carried.contains(&format!("--kv-resident {}", 32_768.min(tokens)).as_str()),
            "{tokens}: {carried:?}"
        );
        // The rest of the row stays as it was: its rope scaling and its reader are still in `args`.
        assert!(carried.contains(&"--rope-scaling yarn"), "{carried:?}");
        assert!(carried.contains(&"--vision"), "{carried:?}");
    }
}

#[test]
fn qwen4_native_pack_slider_uses_the_engine_ceiling_and_refuses_extended_sizes() {
    let rows = r#"
[[models]]
key = "compact"
file = "Qwen4-35B-A3B-Compact.strata"
alias = "compact"
purpose = "test"
context = 131072
quant = "Compact"
kv = "int8"
backend = "strata"
backend_kind = "strata"
backend_runtime = "strata"
hint = "test"
args = ["--ple-file", "Qwen4-35B-A3B-PLE-Q4.gguf"]
"#;
    let case = Case::with_rows(rows);
    // The engine reads the tier's conversion, which the setup makes beside the pack.
    let main = case.dir().join("models/main/compact");
    std::fs::create_dir_all(main.join("pack/tokenizer")).unwrap();
    for member in [
        "Compact.gguf",
        "profile.bin",
        "pack/native_experts.txt",
        "pack/tokenizer/vocab.json",
    ] {
        std::fs::write(main.join(member), b"fixture").unwrap();
    }
    let p = case.try_preview("compact", &[memory(524_288)]).unwrap();
    assert_eq!(p.max_context.as_ref().unwrap().tokens, 524_288);
    let reach = p.context_reach.unwrap();
    assert_eq!(reach.family.unwrap().id, "qwen4-35b-a3b-strata");
    assert!(reach.extension.is_none());
    assert!(case.try_preview("compact", &[memory(1_048_576)]).is_err());
    let source =
        super::preview::PreviewSource::new(&case.catalog, super::preview::MachineMemory::default());
    assert_eq!(
        super::preview_costs::profile_costs(&source, "compact", &[])
            .unwrap()
            .max_context,
        p.max_context
    );
}
