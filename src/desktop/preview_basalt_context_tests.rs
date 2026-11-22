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
