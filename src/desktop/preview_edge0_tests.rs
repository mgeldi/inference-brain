//! The preview of an Edge0 row: the memory is the row's `context`, which the adapter writes as
//! `--context`, so the slider takes an edit and the memory panel follows it; the thinking is the
//! engine's `--reasoning-effort`, a word of its command line that `edge0-infer` carries behind
//! `--strata-arg`, so a row that states it there holds the control (as a raw `--reasoning-effort`
//! holds Strata's), and an edit lifts that statement out of `args` and states the level once. The
//! model's own length is the header of its skeleton. Synthetic folder; nothing is started.

use super::preview::{
    KnobEdit, KnobGate, MachineMemory, PreviewSource, ProfilePreview, Source, profile_preview,
};
use crate::testkit::gguf::Gguf;
use crate::testkit::{TempDir, toml_path};

const MIB: usize = 1_048_576;

/// A folder with the files the Edge0 rule weighs and a catalog of two rows, `bare` (the row of the
/// shipped candidate) and `raw` (the same, with a thinking level stated behind `--strata-arg`).
struct Case {
    _dir: TempDir,
    source: PreviewSource,
}

impl Case {
    fn new() -> Self {
        let dir = TempDir::new("desktop-preview-edge0");
        let skeleton = Gguf::new()
            .number("qwen35.context_length", 262_144)
            .tail(vec![7u8; 2 * MIB])
            .bytes();
        dir.write("models/Edge0-145B-q3k/model-skeleton.gguf", &skeleton);
        for (file, size) in [
            ("dense.bin", MIB),
            ("latent_dense_q8.bin", MIB),
            ("mtp/dense.bin", MIB / 4),
            ("mtp/experts.bin", MIB / 4),
            ("experts.bin", 8 * MIB),
            ("ple-fp8.gguf", 3 * MIB),
        ] {
            dir.write(format!("models/Edge0-145B-q3k/{file}"), vec![0u8; size]);
        }
        let row = |key: &str, extra: &str| {
            format!(
                "[[models]]\nkey = \"{key}\"\nfile = \"Edge0-145B-q3k\"\nalias = \"{key}\"\n\
                 purpose = \"test\"\ncontext = 131072\nquant = \"Q3_K\"\nkv = \"int8\"\n\
                 backend = \"edge0\"\nbackend_kind = \"edge0\"\nbackend_runtime = \"edge0\"\n\
                 hint = \"test\"\nargs = [\"--model-option\", \"du=q8\", \"--strata-arg\", \
                 \"--vram-reserve-mib\", \"--strata-arg\", \"4096\"{extra}]\n\n"
            )
        };
        let text = format!(
            "schema = 2\n\n[settings]\ndefault_model = \"bare\"\ndefault_preset = \"balanced\"\n\
             default_port = 18081\nmodel_dir = {}\nprompt_cache = false\n\n\
             [backends.edge0]\nkind = \"edge0\"\nprogram = {}\n\n[presets.balanced]\nargs = []\n\n{}{}",
            toml_path(&dir.join("models")),
            toml_path(&dir.join("bin").join("edge0-infer")),
            row("bare", ""),
            row(
                "raw",
                ", \"--strata-arg\", \"--reasoning-effort\", \"--strata-arg\", \"low\""
            ),
        );
        let catalog = dir.write("catalog.toml", text.as_bytes());
        let machine = MachineMemory {
            gpu_total_mib: Some(32_000),
            gpu_free_mib: Some(30_000),
            gpu_held_by_model_mib: Some(0),
            ram_total_mib: Some(96_000),
            ram_free_mib: Some(80_000),
        };
        Self {
            source: PreviewSource::new(&catalog, machine),
            _dir: dir,
        }
    }

    fn preview(&self, key: &str, edits: &[KnobEdit]) -> ProfilePreview {
        profile_preview(&self.source, key, edits).expect("the row previews")
    }
}

fn knob<'a>(preview: &'a ProfilePreview, name: &str) -> &'a super::preview::KnobState {
    preview
        .knobs
        .iter()
        .find(|knob| knob.name == name)
        .unwrap_or_else(|| panic!("no knob `{name}`"))
}

fn edit(field: &str, value: &str) -> Vec<KnobEdit> {
    vec![KnobEdit::new(field, value)]
}

#[test]
fn the_memory_is_the_rows_own_and_takes_an_edit_up_to_the_length_of_the_skeletons_header() {
    let case = Case::new();
    let saved = case.preview("bare", &[]);
    let memory = knob(&saved, "context_per_slot");
    assert_eq!(memory.gate, KnobGate::Editable);
    assert_eq!(memory.value.as_deref(), Some("131072"));
    assert_eq!(
        saved.max_context.map(|ceiling| ceiling.tokens),
        Some(262_144)
    );

    let moved = case.preview("bare", &edit("context_per_slot", "65536"));
    assert_eq!(
        knob(&moved, "context_per_slot").value.as_deref(),
        Some("65536")
    );
    // The command carries the new memory once, as `--context`.
    let line: Vec<&str> = moved
        .effective_args
        .iter()
        .filter(|span| !span.struck)
        .map(|span| span.text.as_str())
        .collect();
    assert!(line.contains(&"--context 65536"), "{line:?}");
    assert_eq!(
        line.iter()
            .filter(|text| text.starts_with("--context"))
            .count(),
        1
    );
}

#[test]
fn the_memory_panel_follows_the_slider() {
    let case = Case::new();
    let large = case.preview("bare", &edit("context_per_slot", "262144"));
    let small = case.preview("bare", &edit("context_per_slot", "65536"));
    assert!(
        large.estimate.kv_mib > small.estimate.kv_mib,
        "{:?} against {:?}",
        large.estimate,
        small.estimate
    );
    // The folder rule weighs the cache of the context on the card: 12 full-attention layers of
    // 1,056 bytes a token, the figure of the launch template's `--kv int8`.
    let need = |preview: &ProfilePreview| {
        preview.fit.as_ref().map(|fit| {
            serde_json::to_value(fit)
                .expect("a fit serialises")
                .to_string()
        })
    };
    assert_ne!(
        need(&large),
        need(&small),
        "the fit does not follow the context"
    );
}

#[test]
fn a_level_stated_behind_strata_arg_holds_the_thinking_and_an_edit_states_it_once() {
    let case = Case::new();
    let bare = case.preview("bare", &[]);
    let thinking = knob(&bare, "reasoning.mode");
    assert_eq!(thinking.gate, KnobGate::Editable);
    assert_eq!((thinking.value.as_deref(), thinking.source), (None, None));

    let raw = case.preview("raw", &[]);
    let thinking = knob(&raw, "reasoning.mode");
    assert_eq!(
        thinking.gate,
        KnobGate::SetByRaw {
            arg: "--reasoning-effort".to_owned()
        }
    );
    assert_eq!(thinking.value.as_deref(), Some("low"));
    assert_eq!(thinking.source, Some(Source::Raw));
    // The statement is one span of the command, as the row wrote it, and nothing counts twice.
    let spans: Vec<&str> = raw
        .effective_args
        .iter()
        .map(|span| span.text.as_str())
        .filter(|text| text.contains("--reasoning-effort"))
        .collect();
    assert_eq!(spans, ["--strata-arg --reasoning-effort --strata-arg low"]);

    // An edit moves the statement out of `args` into the profile: the level is stated once.
    let off = case.preview("raw", &edit("reasoning.mode", "off"));
    assert_eq!(
        off.lift_required.as_ref().map(|lift| lift.lifted.clone()),
        Some(vec![
            "--strata-arg --reasoning-effort --strata-arg low".to_owned()
        ])
    );
    let states: Vec<&str> = off
        .effective_args
        .iter()
        .filter(|span| !span.struck)
        .map(|span| span.text.as_str())
        .filter(|text| text.contains("--reasoning-effort"))
        .collect();
    assert_eq!(
        states,
        ["--strata-arg --reasoning-effort --strata-arg none"]
    );
    // The words the engine has no spelling for are refused, not carried to a start that fails.
    assert!(profile_preview(&case.source, "bare", &edit("reasoning.mode", "on")).is_err());
}
