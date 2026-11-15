//! The picture reader a window has staged, in the profile preview (`preview_reader`): the estimate
//! and the fit count the bytes the switch would load (on) or none (off) where the saved row's own
//! command would count the projector it names, and a preview with nothing staged is the preview
//! it always was. Synthetic catalog, files and machine; nothing is written.

use super::preview::{
    KnobEdit, MachineMemory, PreviewSource, ProfilePreview, Verdict, profile_preview_over,
    profile_preview_staged,
};
use super::preview_reader::StagedReader;
use crate::testkit::gguf::Gguf;
use crate::testkit::{TempDir, toml_path};

const MIB: usize = 1_048_576;

const CATALOG: &str = r#"schema = 2

[settings]
default_model = "plain"
default_preset = "balanced"
default_port = 18081
model_dir = @MODELS@
prompt_cache = false

[backends.llama-cpp]
kind = "llama-cpp"
program = @PROGRAM@

[presets.balanced]
args = []

[[models]]
key = "plain"
file = "plain.gguf"
alias = "plain"
purpose = "test"
context = 8192
quant = "Q4"
kv = "q8_0"
backend = "llama-cpp"
backend_kind = "llama-cpp"
hint = "test"
args = ["-t", "4", "-ngl", "99"]

[[models]]
key = "seer"
file = "plain.gguf"
alias = "seer"
purpose = "test"
context = 8192
quant = "Q4"
kv = "q8_0"
backend = "llama-cpp"
backend_kind = "llama-cpp"
mmproj = "reader.gguf"
hint = "test"
args = ["-t", "4", "-ngl", "99"]
"#;

/// A card of 8 GiB, all of it free, and plenty of RAM.
fn machine() -> MachineMemory {
    MachineMemory {
        gpu_total_mib: Some(8_192),
        gpu_free_mib: Some(8_192),
        gpu_held_by_model_mib: None,
        ram_total_mib: Some(60_000),
        ram_free_mib: Some(50_000),
    }
}

struct Case {
    _tmp: TempDir,
    source: PreviewSource,
}

impl Case {
    fn new() -> Self {
        let tmp = TempDir::new("preview-reader");
        let text = CATALOG
            .replace("@MODELS@", &toml_path(&tmp.join("models")))
            .replace("@PROGRAM@", &toml_path(&tmp.join("bin/llama-server")));
        let catalog = tmp.write("catalog.toml", text.as_bytes());
        // Two MiB of weights under a header that sizes a cache; a three MiB reader.
        let header = Gguf::new()
            .string("general.architecture", "widget")
            .number("widget.block_count", 8)
            .number("widget.embedding_length", 512)
            .number("widget.attention.head_count", 8)
            .number("widget.attention.head_count_kv", 4)
            .tail(vec![7u8; 2 * MIB])
            .bytes();
        tmp.write("models/plain.gguf", header.as_slice());
        tmp.write("models/reader.gguf", vec![1u8; 3 * MIB].as_slice());
        let source = PreviewSource::new(&catalog, machine());
        Self { _tmp: tmp, source }
    }

    fn staged(&self, key: &str, reader: Option<StagedReader>) -> ProfilePreview {
        profile_preview_staged(&self.source, key, &[], None, reader).expect("the row previews")
    }
}

fn on(bytes: Option<u64>) -> Option<StagedReader> {
    Some(StagedReader { on: true, bytes })
}

fn off() -> Option<StagedReader> {
    Some(StagedReader {
        on: false,
        bytes: None,
    })
}

#[test]
fn nothing_staged_is_the_preview_of_the_saved_row() {
    let case = Case::new();
    for key in ["plain", "seer"] {
        let saved = profile_preview_over(&case.source, key, &[], None).expect("the saved row");
        let same = case.staged(key, None);
        assert_eq!(
            serde_json::to_value(&same).expect("json"),
            serde_json::to_value(&saved).expect("json"),
            "{key}"
        );
    }
    let edits = [KnobEdit::new("context_per_slot", "16384")];
    let with_edit = profile_preview_over(&case.source, "plain", &edits, None).expect("an edit");
    let staged = profile_preview_staged(&case.source, "plain", &edits, None, None).expect("same");
    assert_eq!(staged.estimate, with_edit.estimate);
}

#[test]
fn an_on_with_its_bytes_counts_them_in_the_estimate_and_the_fit() {
    let case = Case::new();
    let before = case.staged("plain", None);
    assert_eq!(
        before.estimate.projector_mib,
        Some(0),
        "the saved row names none"
    );

    let staged = case.staged("plain", on(Some(900 * MIB as u64)));

    assert_eq!(staged.estimate.projector_mib, Some(900));
    assert_eq!(
        staged.estimate.total_mib,
        before.estimate.total_mib.map(|total| total + 900)
    );
    let split = staged
        .fit
        .expect("the launch is placed")
        .split
        .expect("the parts");
    assert_eq!(split.projector_mib, Some(900));
    assert_eq!(staged.estimate.weights_mib, before.estimate.weights_mib);
    assert_eq!(staged.estimate.kv_mib, before.estimate.kv_mib);
}

#[test]
fn a_reader_that_does_not_fit_turns_a_fitting_row_into_one_that_does_not() {
    let case = Case::new();
    assert!(matches!(
        case.staged("plain", None).verdict,
        Verdict::Fits { .. }
    ));

    let too_big = case.staged("plain", on(Some(9_000 * MIB as u64)));

    assert!(
        !matches!(too_big.verdict, Verdict::Fits { .. }),
        "the card is 8 GiB: {:?}",
        too_big.verdict
    );
}

#[test]
fn an_off_counts_no_reader_for_a_row_that_names_one() {
    let case = Case::new();
    let saved = case.staged("seer", None);
    assert_eq!(
        saved.estimate.projector_mib,
        Some(3),
        "the row's own reader is weighed"
    );

    let staged = case.staged("seer", off());

    assert_eq!(staged.estimate.projector_mib, Some(0));
    assert_eq!(
        staged.estimate.total_mib,
        saved.estimate.total_mib.map(|total| total - 3)
    );
}

#[test]
fn an_on_with_no_size_says_nothing_and_never_counts_a_reader_as_zero() {
    let case = Case::new();

    let staged = case.staged("plain", on(None));

    assert_eq!(staged.estimate.projector_mib, None);
    assert_eq!(staged.estimate.total_mib, None);
    assert!(
        matches!(staged.verdict, Verdict::Unknown),
        "{:?}",
        staged.verdict
    );
}

#[test]
fn the_staged_reader_reads_the_shape_the_window_sends() {
    let both: StagedReader =
        serde_json::from_str(r#"{"on": true, "bytes": 907543520}"#).expect("on with bytes");
    assert_eq!((both.on, both.bytes), (true, Some(907_543_520)));
    let bare: StagedReader = serde_json::from_str(r#"{"on": false}"#).expect("off");
    assert_eq!((bare.on, bare.bytes), (false, None));
}

#[test]
fn a_reader_the_engine_starts_on_demand_counts_nothing_unless_two_requests_run_at_once() {
    use super::preview_reader::counted;
    use crate::backends::builds::EngineBuilds;
    use crate::config::parse_config;
    use crate::launch::LaunchRequest;
    use crate::launch::plan::{LaunchPlan, LaunchRole};
    use crate::launch::projector::ProjectorBytes;

    // The Strata row of the fit fixture, as the window's preview resolves it (no reader written yet).
    let strata = |extra: &[&str]| {
        let mut config = parse_config(include_str!("../../tests/fixtures/fit-catalog.toml"))
            .expect("the fixture catalog parses");
        let model = (config.models.iter_mut())
            .find(|model| model.key == "strata-vision")
            .expect("the fixture has the model");
        // the row as it is saved before "on": no reader and no flag, which `set_vision` writes
        model.mmproj = None;
        model.args.retain(|arg| arg != "--vision");
        model.args.extend(extra.iter().map(ToString::to_string));
        let request = LaunchRequest {
            model: "strata-vision".to_owned(),
            preset: "balanced".to_owned(),
            port: None,
            extra_args: Vec::new(),
        };
        LaunchPlan::resolve(
            &config,
            &EngineBuilds::static_only(),
            &request,
            LaunchRole::Preview,
        )
        .expect("the fixture launch resolves")
    };
    let bytes = on(Some(900 * MIB as u64));

    assert_eq!(counted(bytes, &strata(&[])), ProjectorBytes::Absent);
    assert_eq!(
        counted(bytes, &strata(&["--batch", "2"])),
        ProjectorBytes::Known(900 * MIB as u64)
    );
}
