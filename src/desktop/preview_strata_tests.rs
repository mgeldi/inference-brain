//! The preview of a Strata row: what the Simple view reads and may change on an engine whose
//! memory is the adapter's option, whose thinking is a level and whose picture reader is a flag of
//! the row's arguments. The window shows the state of each control from these knobs, so the test
//! pins them on a synthetic catalog: the memory is a field of the profile that takes an edit, the
//! thinking level is `reasoning.mode` (held by the row's argument when it states one), and the
//! picture reader is read from `--vision` and has no typed form. Nothing here is a model of the
//! owner's.

use super::preview::{
    KnobEdit, KnobGate, MachineMemory, PreviewSource, ProfilePreview, Source, profile_preview,
};
use crate::backends::strata::install_test_runtime;
use crate::config::parse_config;
use crate::testkit::{TempDir, toml_path};

const HEAD: &str = r#"schema = 2

[settings]
default_model = "set"
default_preset = "balanced"
default_port = 18081
model_dir = @MODELS@
prompt_cache = false

[backends.strata]
kind = "strata"
program = @PROGRAM@
runtime_dir = @RUNTIME@

[presets.balanced]
args = []

"#;

const ROWS: &str = r#"# a row that states its thinking level and its picture reader in its arguments
[[models]]
key = "set"
file = "strata-fixture/model-00001-of-00002.gguf"
alias = "set"
purpose = "test"
context = 262144
quant = "IQ3_S"
kv = "int8"
backend = "strata"
backend_kind = "strata"
backend_runtime = "strata"
served_model_id = "synthetic"
mmproj = "strata-fixture/mmproj.gguf"
hint = "test"
args = ["--pack", @PACK@, "--mtp", @MTP@, "--vision", "--image-max-tokens", "1024", "--vram-reserve-mib", "700", "--reasoning-effort", "xhigh"]

# a row that states neither
[[models]]
key = "bare"
file = "strata-fixture/model-00001-of-00002.gguf"
alias = "bare"
purpose = "test"
context = 131072
quant = "IQ3_S"
kv = "int8"
backend = "strata"
backend_kind = "strata"
backend_runtime = "strata"
served_model_id = "synthetic-bare"
hint = "test"
args = ["--pack", @PACK@, "--mtp", @MTP@]
"#;

pub(super) struct Case {
    _dir: TempDir,
    source: PreviewSource,
    /// The catalog file, for a test that applies an edit to its text.
    pub(super) catalog: std::path::PathBuf,
}

impl Case {
    fn new() -> Self {
        Self::with_rows(ROWS)
    }

    /// The catalog of a Strata runtime and `rows` after it; `@PACK@` and `@MTP@` stand for the
    /// runtime's directories as TOML values.
    pub(super) fn with_rows(rows: &str) -> Self {
        let dir = TempDir::new("desktop-preview-strata");
        let runtime = dir.join("runtime");
        // The runtime and the model's files, written by the adapter's own fixture.
        let mut config = parse_config(include_str!("../../tests/fixtures/catalog.toml"))
            .expect("the fixture catalog");
        config.settings.model_dir = dir.join("models");
        install_test_runtime(&mut config, "llama-test", &runtime);
        // The catalog's default model is the first row there is.
        let first = rows
            .split("key = \"")
            .nth(1)
            .and_then(|rest| rest.split('"').next())
            .unwrap_or("set");
        let text = format!("{HEAD}{rows}")
            .replace(
                "default_model = \"set\"",
                &format!("default_model = \"{first}\""),
            )
            .replace("@MODELS@", &toml_path(&dir.join("models")))
            .replace("@PROGRAM@", &toml_path(&dir.join("bin").join("python")))
            .replace("@RUNTIME@", &toml_path(&runtime))
            .replace("@PACK@", &toml_path(&runtime.join("pack")))
            .replace("@MTP@", &toml_path(&runtime.join("mtp")));
        let catalog = dir.write("catalog.toml", text.as_bytes());
        let machine = MachineMemory {
            gpu_total_mib: Some(32_000),
            gpu_free_mib: Some(30_000),
            gpu_held_by_model_mib: Some(0),
            ram_total_mib: Some(64_000),
            ram_free_mib: Some(50_000),
        };
        Self {
            source: PreviewSource::new(&catalog, machine),
            catalog,
            _dir: dir,
        }
    }

    pub(super) fn try_preview(
        &self,
        key: &str,
        edits: &[KnobEdit],
    ) -> Result<ProfilePreview, super::preview::PreviewError> {
        profile_preview(&self.source, key, edits)
    }

    /// The preview with fields that leave the row beside the fields to set.
    pub(super) fn try_preview_edited(
        &self,
        key: &str,
        edits: &super::preview_edits::StagedEdits,
    ) -> Result<ProfilePreview, super::preview::PreviewError> {
        super::preview::profile_preview_edited(&self.source, key, edits, None, None)
    }

    /// The directory the case lives in: the catalog's, with the models folder below it.
    pub(super) fn dir(&self) -> &std::path::Path {
        self.catalog
            .parent()
            .expect("the catalog is in the case's directory")
    }

    fn preview(&self, key: &str, edits: &[KnobEdit]) -> ProfilePreview {
        self.try_preview(key, edits).expect("the row previews")
    }
}

fn knob<'a>(preview: &'a ProfilePreview, name: &str) -> &'a super::preview::KnobState {
    preview
        .knobs
        .iter()
        .find(|knob| knob.name == name)
        .unwrap_or_else(|| panic!("no knob {name} in {:?}", names(preview)))
}

fn names(preview: &ProfilePreview) -> Vec<&str> {
    preview
        .knobs
        .iter()
        .map(|knob| knob.name.as_str())
        .collect()
}

fn edit(field: &str, value: &str) -> KnobEdit {
    KnobEdit {
        field: field.to_owned(),
        value: value.to_owned(),
    }
}

#[test]
fn the_memory_of_a_strata_row_is_a_knob_with_the_rows_own_figure() {
    let case = Case::new();
    for (key, context) in [("set", "262144"), ("bare", "131072")] {
        let preview = case.preview(key, &[]);
        let memory = knob(&preview, "context_per_slot");
        assert_eq!(memory.value.as_deref(), Some(context), "{key}");
        assert_eq!(memory.gate, KnobGate::Editable, "{key}");
        assert_eq!(memory.knob, "slots", "{key}");
    }
}

#[test]
fn an_edit_of_the_memory_is_previewed_as_the_option_the_adapter_writes() {
    let case = Case::new();
    let preview = case.preview("set", &[edit("context_per_slot", "131072")]);
    assert_eq!(
        knob(&preview, "context_per_slot").value.as_deref(),
        Some("131072")
    );
    let command: Vec<&str> = preview
        .effective_args
        .iter()
        .map(|span| span.text.as_str())
        .collect();
    assert!(
        command
            .iter()
            .any(|text| text.contains("--max-context 131072")),
        "{command:?}"
    );
}

#[test]
fn the_thinking_level_is_reasoning_mode_held_by_the_argument_that_states_it() {
    let case = Case::new();
    let set = case.preview("set", &[]);
    let mode = knob(&set, "reasoning.mode");
    assert_eq!(mode.value.as_deref(), Some("xhigh"));
    assert_eq!(mode.source, Some(Source::Raw));
    assert_eq!(
        mode.gate,
        KnobGate::SetByRaw {
            arg: "--reasoning-effort".to_owned()
        }
    );
    // The budget is llama.cpp's: this engine has no such knob, and the window must not invent one.
    assert!(!names(&set).contains(&"reasoning.budget"));

    let bare = case.preview("bare", &[]);
    let mode = knob(&bare, "reasoning.mode");
    assert_eq!((mode.value.as_deref(), mode.source), (None, None));
    assert_eq!(mode.gate, KnobGate::Editable);
    // A typed level is the engine's `--reasoning-effort`.
    let low = case.preview("bare", &[edit("reasoning.mode", "low")]);
    assert_eq!(knob(&low, "reasoning.mode").value.as_deref(), Some("low"));
}

#[test]
fn the_picture_reader_is_read_from_the_flag_and_has_no_typed_form() {
    let case = Case::new();
    let set = case.preview("set", &[]);
    assert!(!names(&set).contains(&"vision.projector"));
    let reader = knob(&set, "enabled");
    assert_eq!(reader.knob, "vision");
    assert_eq!(reader.value.as_deref(), Some("on"));
    assert!(reader.is_locked(), "{:?}", reader.gate);

    let bare = case.preview("bare", &[]);
    assert_eq!(knob(&bare, "enabled").value, None);
}

/// The preview of the row that states no thinking level and no picture reader, for the wire that
/// shows the page of one row of every engine.
pub(super) fn strata_row_preview() -> ProfilePreview {
    Case::new().preview("bare", &[])
}

/// The preview of a PolyStrata row on the runtime the adapter's own tests use: the checkout's
/// files, the tokenizer folder and the three shards of the model.
pub(super) fn polystrata_row_preview() -> ProfilePreview {
    polystrata_preview(131_072, None)
}

/// [`polystrata_row_preview`] for a row whose `context` is `context`, whose first shard holds
/// `first_shard` when a test gives its bytes (a GGUF header the preview reads), else the fixture's.
pub(super) fn polystrata_preview(context: u32, first_shard: Option<Vec<u8>>) -> ProfilePreview {
    use crate::backend_kind::artifacts::{STRATA_RUNTIME_FILES, STRATA_TOKENIZER_FILES};
    use crate::backend_kind::strata_knobs::POLY_ENGINE_PATH;
    let dir = TempDir::new("desktop-preview-polystrata");
    let runtime = dir.join("runtime");
    let tokenizer = dir.join("models/polystrata-test/tokenizer");
    let mut files: Vec<std::path::PathBuf> = STRATA_RUNTIME_FILES
        .iter()
        .map(|file| runtime.join(file))
        .collect();
    files.push(runtime.join(POLY_ENGINE_PATH));
    files.push(runtime.join("data/expert-profile-test.txt"));
    files.extend(
        STRATA_TOKENIZER_FILES
            .iter()
            .map(|file| tokenizer.join(file)),
    );
    for shard in 1..=3 {
        files.push(dir.join(format!(
            "models/polystrata-test/weights/model-0000{shard}-of-00003.gguf"
        )));
    }
    for file in &files {
        let relative = file.strip_prefix(dir.path()).expect("under the fixture");
        dir.write(relative, b"fixture");
        #[cfg(unix)]
        if file.ends_with(POLY_ENGINE_PATH) {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o755))
                .expect("the engine is executable");
        }
    }
    if let Some(bytes) = first_shard {
        dir.write(
            "models/polystrata-test/weights/model-00001-of-00003.gguf",
            bytes,
        );
    }
    let text = format!(
        "schema = 2\n\n[settings]\ndefault_model = \"row\"\ndefault_preset = \"balanced\"\n\
         default_port = 18081\nmodel_dir = {}\nprompt_cache = false\n\n\
         [backends.polystrata]\nkind = \"polystrata\"\nprogram = {}\nruntime_dir = {}\n\n\
         [presets.balanced]\nargs = []\n\n[[models]]\nkey = \"row\"\n\
         file = \"polystrata-test/weights/model-00001-of-00003.gguf\"\nalias = \"row\"\n\
         purpose = \"test\"\ncontext = {context}\nquant = \"backend-defined\"\n\
         kv = \"backend-defined\"\nbackend = \"polystrata\"\nbackend_kind = \"polystrata\"\n\
         backend_runtime = \"polystrata\"\nhint = \"test\"\nargs = [\"--tokenizer\", {}, \
         \"--expert-profile-seed\", \"data/expert-profile-test.txt\"]\n",
        toml_path(&dir.join("models")),
        toml_path(&dir.join("bin").join("python")),
        toml_path(&runtime),
        toml_path(&tokenizer),
    );
    let catalog = dir.write("catalog.toml", text.as_bytes());
    let machine = MachineMemory {
        gpu_total_mib: Some(32_000),
        gpu_free_mib: Some(30_000),
        gpu_held_by_model_mib: Some(0),
        ram_total_mib: Some(64_000),
        ram_free_mib: Some(50_000),
    };
    profile_preview(&PreviewSource::new(&catalog, machine), "row", &[])
        .expect("the PolyStrata row previews")
}
