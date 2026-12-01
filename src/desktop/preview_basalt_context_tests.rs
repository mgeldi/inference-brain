//! The Basalt memory slider, a per-request edit, through preview, catalog save and reopen.

use super::preview::{KnobEdit, MachineMemory, PreviewSource, profile_preview};
use crate::profile_edit;
use crate::testkit::TempDir;

/// A legacy aggregate-context row. The product example has a single slot, while this
/// regression needs two, whether they split the aggregate or each use the full context.
fn two_slot_catalog(total: u32, full: bool) -> String {
    let flag = if full {
        r#", "--slot-full-context""#
    } else {
        ""
    };
    format!(
        r#"schema = 2
[settings]
default_model = "qwen38-27b"
default_preset = "balanced"
default_port = 18081
model_dir = "models"

[backends.basalt]
kind = "basalt"
program = "runtime/bin/basalt"

[presets.balanced]
args = []

[[models]]
key = "qwen38-27b"
file = "Qwen3.8-27B-QUASAR-NVFP4.basalt"
alias = "qwen38-27b"
purpose = "test"
context = {total}
quant = "NVFP4"
kv = "int8"
hint = "two-slot fixture"
backend = "basalt"
backend_kind = "basalt"
backend_runtime = "basalt"
args = ["--parallel", "2"{flag}]
"#
    )
}

#[test]
fn basalt_context_roundtrips_over_two_split_or_full_context_slots() {
    let dir = TempDir::new("preview-basalt-context");
    dir.write("models/Qwen3.8-27B-QUASAR-NVFP4.basalt", b"synthetic");
    for full in [false, true] {
        let mut text = two_slot_catalog(262_144, full);
        let path = dir.write("catalog.toml", text.as_bytes());
        let source = PreviewSource::new(&path, MachineMemory::default());
        let first = if full { 262_144 } else { 131_072 };
        for (per_slot, edited) in [
            (first, false),
            (65_536, true),
            (65_536, false),
            (131_072, true),
            (131_072, false),
            (131_072, true),
            (131_072, false),
        ] {
            let edit = [KnobEdit::new("context_per_slot", per_slot.to_string())];
            let preview =
                profile_preview(&source, "qwen38-27b", if edited { &edit } else { &[] }).unwrap();
            let value = preview
                .knobs
                .iter()
                .find(|knob| knob.name == "context_per_slot")
                .unwrap();
            assert_eq!(
                value.value.as_deref(),
                Some(per_slot.to_string().as_str()),
                "full={full} edited={edited}"
            );
            let total = if full { per_slot } else { per_slot * 2 };
            assert_eq!(preview.catalog_context, Some(total));
            assert!(
                preview
                    .effective_args
                    .iter()
                    .any(|arg| arg.text == format!("--max-context {total}")),
                "{:?}",
                preview.effective_args
            );
            assert!(
                preview
                    .effective_args
                    .iter()
                    .any(|arg| arg.text == "--parallel 2")
            );
            if edited {
                text = profile_edit::apply(&text, "qwen38-27b", &edit)
                    .unwrap()
                    .text;
                dir.write("catalog.toml", text.as_bytes());
            }
        }
    }
}

#[test]
fn basalt_preview_shows_the_engine_window_at_the_split_bounds() {
    let dir = TempDir::new("preview-basalt-bounds");
    dir.write("models/Qwen3.8-27B-QUASAR-NVFP4.basalt", b"synthetic");
    let text = two_slot_catalog(2, false);
    let path = dir.write("catalog.toml", text.as_bytes());
    let source = PreviewSource::new(&path, MachineMemory::default());
    let edit = [KnobEdit::new("context_per_slot", "1048576")];
    for (edits, total, shown) in [(&[][..], 2, "256"), (&edit[..], 2_097_152, "1048576")] {
        let preview = profile_preview(&source, "qwen38-27b", edits).unwrap();
        let memory = preview
            .knobs
            .iter()
            .find(|knob| knob.name == "context_per_slot")
            .unwrap();
        assert_eq!(memory.value.as_deref(), Some(shown));
        assert_eq!(preview.catalog_context, Some(total));
    }
}

/// Only the v2 directory and its metadata. The unrelated section is skipped by position.
fn native_pack(metadata: &[u8]) -> Vec<u8> {
    let mut bytes = vec![0; 2 * 1024 * 1024];
    let offset = u64::try_from(bytes.len()).unwrap();
    let size = u64::try_from(metadata.len()).unwrap();
    bytes[..8].copy_from_slice(b"BASALTMF");
    bytes[8..12].copy_from_slice(&2u32.to_le_bytes());
    bytes[12..16].copy_from_slice(&2u32.to_le_bytes());
    bytes[16..24].copy_from_slice(&(offset + size).to_le_bytes());
    bytes[64..71].copy_from_slice(b"experts");
    bytes[192..196].copy_from_slice(b"meta");
    bytes[256..264].copy_from_slice(&offset.to_le_bytes());
    bytes[264..272].copy_from_slice(&size.to_le_bytes());
    bytes.extend_from_slice(metadata);
    bytes
}

#[test]
fn basalt_native_context_survives_preview_edit_and_reopen() {
    let dir = TempDir::new("native-pack-context");
    let file = "renamed.basalt";
    let pack_path = format!("models/{file}");
    let metadata = br#"{"format":"basalt","gguf_kv":{"general.architecture":"inkling2",
        "general.name":"Inkling 2 Mini Uncensored (DFlash 2)","inkling2.context_length":1048576}}"#;
    dir.write(&pack_path, native_pack(metadata));
    let text = two_slot_catalog(8192, false)
        .replace("Qwen3.8-27B-QUASAR-NVFP4.basalt", file)
        .replace("qwen38-27b", "inkling")
        .replace(r#""--parallel", "2""#, r#""--parallel", "1""#);
    let path = dir.write("catalog.toml", &text);
    let source = PreviewSource::new(&path, MachineMemory::default());
    let preview = profile_preview(&source, "inkling", &[]).unwrap();
    assert_eq!(preview.max_context.as_ref().unwrap().tokens, 1_048_576);
    let reach = preview.context_reach.unwrap();
    assert_eq!(reach.trained_tokens, 1_048_576);
    assert_eq!(reach.family.unwrap().id, "inkling-2-mini-basalt");
    assert!(reach.extension.is_none());
    let costs = super::preview_costs::profile_costs(&source, "inkling", &[]).unwrap();
    assert_eq!(costs.max_context, preview.max_context);

    let edit = [KnobEdit::new("context_per_slot", "1048576")];
    let edited = profile_edit::apply(&text, "inkling", &edit).unwrap().text;
    dir.write("catalog.toml", edited);
    let reopened = profile_preview(&source, "inkling", &[]).unwrap();
    assert_eq!(reopened.catalog_context, Some(1_048_576));
    assert!(
        reopened
            .effective_args
            .iter()
            .any(|arg| arg.text == "--max-context 1048576")
    );

    dir.write(
        &pack_path,
        native_pack(
            br#"{"gguf_kv":{"general.architecture":"inkling2","other.context_length":1048576}}"#,
        ),
    );
    assert!(
        profile_preview(&source, "inkling", &[])
            .unwrap()
            .max_context
            .is_none()
    );
}

#[test]
fn basalt_bad_section_bounds_and_unknown_versions_leave_the_ceiling_unknown() {
    let dir = TempDir::new("bad-pack-context");
    let good =
        native_pack(br#"{"gguf_kv":{"general.architecture":"test","test.context_length":32768}}"#);
    let file = dir.write("test.basalt", &good);
    assert_eq!(
        crate::model_file::basalt::facts_of(&file)
            .unwrap()
            .context_length,
        Some(32768)
    );
    for (offset, word) in [(0, 0), (8, 3), (12, 512), (256, u64::MAX), (264, 1 << 32)] {
        let mut bad = good.clone();
        bad[offset..offset + 8].copy_from_slice(&word.to_le_bytes());
        dir.write("test.basalt", bad);
        assert!(crate::model_file::basalt::facts_of(&file).is_none());
    }
}

#[test]
fn basalt_qwen_explicit_yarn_widens_its_pack_length_and_hy4_reads_its_checkpoint_prefix() {
    let dir = TempDir::new("basalt-existing-context");
    let file = "models/Qwen3.8-27B-QUASAR-NVFP4.basalt";
    let text = two_slot_catalog(1_048_576, true).replace(
        "args = []",
        r#"args = ["--rope-scaling", "yarn", "--rope-scale=4"]"#,
    );
    let path = dir.write("catalog.toml", text);
    let source = PreviewSource::new(&path, MachineMemory::default());
    for (arch, field, trained, widened) in [
        ("qwen4exp", "qwen4exp", 262_144, true),
        ("qwen35", "qwen35", 262_144, true),
        ("hy4flash", "hy_v4_flash", 1_048_576, false),
    ] {
        let metadata = serde_json::json!({"gguf_kv": {
            "general.architecture": arch, format!("{field}.context_length"): trained
        }});
        dir.write(file, native_pack(metadata.to_string().as_bytes()));
        let preview = profile_preview(&source, "qwen38-27b", &[]).unwrap();
        let ceiling = preview.max_context.unwrap();
        assert_eq!(ceiling.tokens, 1_048_576);
        assert_eq!(ceiling.widened_by_rope_scaling, widened);
    }
}
