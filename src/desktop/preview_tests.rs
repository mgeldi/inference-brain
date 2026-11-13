//! The profile preview, on synthetic catalogs: the numbers of the estimate rail, the state of every
//! knob (editable, locked with its reason, set by a raw argument), the effective command with the
//! flags an edit strikes, the precedence ladder, the file-rule warnings, the one-time argv diff of a
//! first lift, and the identity change. The preview reads the catalog and the weights' metadata and
//! writes nothing: the last test pins that.
//!
//! Each case builds a catalog in a `TempDir` (`@MODELS@` and `@PROGRAM@` stand for paths in it) and writes GGUF artifacts with
//! `testkit::gguf`, so the estimate has real bytes and R-02 has a real head size. The machine is a
//! fixture: no card is probed, so a case runs in milliseconds. The card the preview's caller samples
//! is a [`platform::host::GpuProbe`] of this file, so the sampling is judged on a synthetic card too.

use super::dashboard::DashboardView;
use super::preview::{
    KnobEdit, KnobGate, MachineMemory, MaxContext, PreviewError, PreviewSource, ProfilePreview,
    Source, Verdict, profile_preview,
};
use crate::protocol::gpu::BoardMemory;
use crate::testkit::gguf::Gguf;
use crate::testkit::{TempDir, toml_path};
use crate::units::Pid;
use std::fs;
use std::path::PathBuf;

/// The catalog: five llama.cpp rows, each built to show one shape of the preview. `@MODELS@` and
/// `@PROGRAM@` stand for the two paths as TOML values (`testkit::toml_path`), quotes included: a
/// Windows path has backslashes, which a hand-quoted basic string reads as escapes.
const CATALOG: &str = r#"# the catalog
schema = 2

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

# a row whose launch is only its own arguments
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
args = ["-t", "4", "-ngl", "99", "--jinja", "-ctk", "q8_0"]

# a row whose context is a raw argument, not the row's key
[[models]]
key = "raw-context"
file = "plain.gguf"
alias = "raw-context"
purpose = "test"
context = 4096
quant = "Q4"
kv = "q8_0"
backend = "llama-cpp"
backend_kind = "llama-cpp"
hint = "test"
args = ["-c", "8192", "-ngl", "99"]

# a row that states the temperature twice: in its profile and later as a raw argument
[[models]]
key = "raw-temp"
file = "plain.gguf"
alias = "raw-temp"
purpose = "test"
context = 8192
quant = "Q4"
kv = "q8_0"
backend = "llama-cpp"
backend_kind = "llama-cpp"
hint = "test"
args = ["--temp", "0.8", "-t", "4"]

[models.profile.sampling]
temperature = "0.2"

# a row whose placement rules are in an order the typed profile cannot write
[[models]]
key = "ordered"
file = "plain.gguf"
alias = "ordered"
purpose = "test"
context = 8192
quant = "Q4"
kv = "q8_0"
backend = "llama-cpp"
backend_kind = "llama-cpp"
hint = "test"
args = ["--n-cpu-moe", "34", "-ot", "layer.0.ffn.*=CPU"]

# a row whose weights fill a card of their own
[[models]]
key = "big"
file = "big.gguf"
alias = "big"
purpose = "test"
context = 4096
quant = "Q4"
kv = "q8_0"
backend = "llama-cpp"
backend_kind = "llama-cpp"
hint = "test"
args = ["-ngl", "99"]

# a vision row: the card holds its projector, at the size of that file
[[models]]
key = "vision"
file = "plain.gguf"
alias = "vision"
purpose = "test"
context = 8192
quant = "Q4"
kv = "q8_0"
backend = "llama-cpp"
backend_kind = "llama-cpp"
mmproj = "vision/mmproj.gguf"
hint = "test"
args = ["-ngl", "99", "-ctk", "q8_0"]

# the same projector, kept in system memory: nothing of it stands on the card
[[models]]
key = "vision-cpu"
file = "plain.gguf"
alias = "vision-cpu"
purpose = "test"
context = 8192
quant = "Q4"
kv = "q8_0"
backend = "llama-cpp"
backend_kind = "llama-cpp"
mmproj = "vision/mmproj.gguf"
hint = "test"
args = ["-ngl", "99", "-ctk", "q8_0", "--no-mmproj-offload"]

# the projector of a row whose file is not there: unknown, never zero
[[models]]
key = "vision-gone"
file = "plain.gguf"
alias = "vision-gone"
purpose = "test"
context = 8192
quant = "Q4"
kv = "q8_0"
backend = "llama-cpp"
backend_kind = "llama-cpp"
mmproj = "vision/absent.gguf"
hint = "test"
args = ["-ngl", "99", "-ctk", "q8_0"]

# a row that stretches its model's context with YaRN
[[models]]
key = "rope"
file = "plain.gguf"
alias = "rope"
purpose = "test"
context = 8192
quant = "Q4"
kv = "q8_0"
backend = "llama-cpp"
backend_kind = "llama-cpp"
hint = "test"
args = ["-ngl", "99", "--rope-scaling", "yarn", "--rope-scale", "4"]
"#;

const MIB: usize = 1_048_576;

/// The catalog and its artifacts in a temporary directory, with `machine` as the host to judge
/// against. `models/plain.gguf` is two MiB with a head of 80 tokens wide, a trained context of
/// 32768, and no projector of its own; `models/big.gguf` is sixteen; `models/vision/mmproj.gguf`
/// is four.
struct Fixture {
    dir: TempDir,
    catalog: PathBuf,
    machine: MachineMemory,
}

impl Fixture {
    fn new() -> Self {
        let dir = TempDir::new("desktop-preview");
        let text = CATALOG
            .replace("@MODELS@", &toml_path(&dir.join("models")))
            .replace(
                "@PROGRAM@",
                &toml_path(&dir.join("bin").join("llama-server")),
            );
        let small = Gguf::new()
            .number("qwen35.context_length", 32_768)
            .number("qwen35.attention.key_length", 80)
            .number("qwen35.attention.value_length", 80)
            .tail(vec![7u8; 2 * MIB])
            .bytes();
        dir.write("models/plain.gguf", &small);
        dir.write(
            "models/big.gguf",
            Gguf::new().tail(vec![7u8; 16 * MIB]).bytes(),
        );
        dir.write(
            "models/vision/mmproj.gguf",
            Gguf::new().tail(vec![7u8; 4 * MIB]).bytes(),
        );
        let catalog = dir.write("catalog.toml", text.as_bytes());
        Self {
            dir,
            catalog,
            machine: MachineMemory {
                gpu_total_mib: Some(4_096),
                gpu_free_mib: Some(3_000),
                gpu_held_by_model_mib: Some(0),
                ram_total_mib: Some(60_000),
                ram_free_mib: Some(50_000),
            },
        }
    }

    /// The host as a card of `total` MiB with `free` of it free and `held` held by the model that
    /// is running, which a restart frees.
    fn card(&self, total: u64, free: u64, held: u64) -> PreviewSource {
        let mut machine = self.machine;
        machine.gpu_total_mib = Some(total);
        machine.gpu_free_mib = Some(free);
        machine.gpu_held_by_model_mib = Some(held);
        PreviewSource::new(&self.catalog, machine)
    }

    /// The catalog and the standard card.
    fn standard(&self) -> PreviewSource {
        PreviewSource::new(&self.catalog, self.machine)
    }

    /// `profile_preview` with the edits the case names.
    fn preview(
        &self,
        source: &PreviewSource,
        model: &str,
        edits: &[KnobEdit],
    ) -> Result<ProfilePreview, PreviewError> {
        profile_preview(source, model, edits)
    }

    /// The catalog's bytes, for the test that shows they do not move.
    fn text(&self) -> Vec<u8> {
        fs::read(&self.catalog).unwrap_or_default()
    }

    /// The names in the temporary directory's top level, sorted.
    fn entries(&self) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(self.dir.path())
            .map(|read| {
                read.filter_map(Result::ok)
                    .map(|entry| entry.file_name().to_string_lossy().into_owned())
                    .collect()
            })
            .unwrap_or_default();
        names.sort();
        names
    }
}

fn edit(field: &str, value: &str) -> Vec<KnobEdit> {
    vec![KnobEdit::new(field, value)]
}

/// A synthetic board of the daemon's dashboard: a card of `total` MiB with `free` of it free, the
/// model the daemon runs (`model`) and what the board lists for it (`held`, `None` for a process
/// it names with no memory). `MachineMemory::sample` is judged against this.
fn board(total: u64, free: u64, model: Option<Pid>, held: Option<u64>) -> BoardMemory {
    BoardMemory {
        memory_total_mib: Some(total),
        memory_free_mib: Some(free),
        model_pid: model,
        model_memory_mib: held,
        model_share_mib: None,
    }
}

/// The process group of a model that runs: the one a switch stops.
fn running() -> Option<Pid> {
    Some(Pid::from(4242))
}

/// The tokens of the spans the row itself wrote, in command order.
fn row_tokens(preview: &ProfilePreview) -> Vec<String> {
    preview
        .effective_args
        .iter()
        .filter(|span| !span.added)
        .flat_map(|span| span.text.split(' ').map(str::to_owned))
        .collect()
}

/// The state of one knob, by the name the catalog gives the field.
fn knob<'a>(preview: &'a ProfilePreview, name: &str) -> &'a super::preview::KnobState {
    preview
        .knobs
        .iter()
        .find(|knob| knob.name == name)
        .unwrap_or_else(|| {
            let named: Vec<String> = preview.knobs.iter().map(|knob| knob.name.clone()).collect();
            panic!("no knob `{name}` in {named:?}")
        })
}

#[test]
fn a_cache_choice_moves_the_estimate_by_the_ratio_of_its_types() {
    let case = Fixture::new();
    let source = case.standard();
    // The row's own arguments state q8_0 for its keys and leave the values at f16: 98 MiB of
    // cache for 8192 tokens, where an f16 cache of the same context is 128.
    let at_row = case
        .preview(&source, "plain", &[])
        .expect("a preview of the row as the file has it");
    let quality = case
        .preview(
            &source,
            "plain",
            &[KnobEdit::new("kv.k", "f16"), KnobEdit::new("kv.v", "f16")],
        )
        .expect("the Quality choice, which caches at f16");
    let balanced = case
        .preview(
            &source,
            "plain",
            &[KnobEdit::new("kv.k", "q8_0"), KnobEdit::new("kv.v", "q8_0")],
        )
        .expect("the Balanced choice, which quantises both sides");

    assert_eq!(
        at_row.estimate.kv_mib,
        Some(98),
        "one side at 34/32 and the other at f16"
    );
    assert_eq!(
        quality.estimate.kv_mib,
        Some(128),
        "the f16 cache the estimate is calibrated for"
    );
    assert_eq!(
        balanced.estimate.kv_mib,
        Some(68),
        "both sides at q8_0: 0.53125 of 128"
    );
    for (name, preview, kv) in [("quality", &quality, 128), ("balanced", &balanced, 68)] {
        assert_eq!(
            preview.estimate.weights_mib, at_row.estimate.weights_mib,
            "{name}: the cache precision says nothing about the weights"
        );
        assert_eq!(
            preview.estimate.engine_mib, at_row.estimate.engine_mib,
            "{name}: nor about the engine's allowance"
        );
        assert_eq!(
            preview.estimate.total_mib,
            Some(2 + 2_048 + kv),
            "{name}: the total is the same parts, with the cache moved"
        );
    }
    // A card between the two totals reads the choice: what fits quantised is tight at f16.
    let card = case.card(4_096, 2_150, 0);
    let quality = case
        .preview(
            &card,
            "plain",
            &[KnobEdit::new("kv.k", "f16"), KnobEdit::new("kv.v", "f16")],
        )
        .expect("Quality on a card with 2150 MiB free");
    let balanced = case
        .preview(
            &card,
            "plain",
            &[KnobEdit::new("kv.k", "q8_0"), KnobEdit::new("kv.v", "q8_0")],
        )
        .expect("Balanced on the same card");
    assert_eq!(
        quality.verdict,
        Verdict::Tight { free_mib: 2_150 },
        "2178 MiB of estimate over 2150 free"
    );
    assert_eq!(
        balanced.verdict,
        Verdict::Fits { free_mib: 2_150 },
        "the same row quantised is 2118 MiB, and stands"
    );
}

#[test]
fn a_projector_the_card_holds_is_part_of_the_estimate() {
    let case = Fixture::new();
    let plain = case
        .preview(&case.standard(), "plain", &[])
        .expect("a row with no projector");
    let vision = case
        .preview(&case.standard(), "vision", &[])
        .expect("the same model with its projector on the card");

    assert_eq!(
        plain.estimate.projector_mib,
        Some(0),
        "a row that names none holds none: the figure is zero, not an unknown"
    );
    assert_eq!(
        vision.estimate.projector_mib,
        Some(4),
        "the projector file is four MiB, and the card holds it"
    );
    assert_eq!(
        vision.estimate.kv_mib, plain.estimate.kv_mib,
        "the projector says nothing about the cache"
    );
    assert_eq!(
        vision.estimate.total_mib,
        plain.estimate.total_mib.map(|total| total + 4),
        "the whole estimate grows by the file's size"
    );
    assert_eq!(
        vision.estimate.other_mib, 0,
        "and the parts add up: nothing is left unnamed"
    );
}

#[test]
fn a_projector_kept_in_system_memory_is_not_on_the_card() {
    let case = Fixture::new();
    let on = case
        .preview(&case.standard(), "vision", &[])
        .expect("the row that offloads its projector");
    let off = case
        .preview(&case.standard(), "vision-cpu", &[])
        .expect("the row that keeps it in RAM");

    assert_eq!(
        off.estimate.projector_mib,
        Some(0),
        "`--no-mmproj-offload`: the file is opened, not carried"
    );
    assert_eq!(
        off.estimate.total_mib,
        on.estimate.total_mib.map(|total| total - 4),
        "and the card holds four MiB less"
    );
    // The typed knob is the same switch: `vision.projector = off` leaves the path out of the
    // command, and the estimate of the row then names no projector at all.
    let typed_off = case
        .preview(&case.standard(), "vision", &edit("vision.projector", "off"))
        .expect("the typed choice of no projector");
    assert_eq!(
        typed_off.estimate.projector_mib,
        Some(0),
        "the typed knob takes the projector off the card as the raw switch does"
    );
    assert_eq!(typed_off.estimate.total_mib, off.estimate.total_mib);
}

#[test]
fn a_projector_whose_file_is_not_there_leaves_the_estimate_unknown() {
    let case = Fixture::new();
    let preview = case
        .preview(&case.standard(), "vision-gone", &[])
        .expect("a preview of a row whose projector file is missing");

    assert_eq!(
        preview.estimate.projector_mib, None,
        "a missing projector is unknown, never zero"
    );
    assert_eq!(
        preview.estimate.total_mib, None,
        "and the estimate says nothing at all"
    );
    assert_eq!(
        preview.estimate.weights_mib,
        Some(2),
        "the parts the preview did read stay shown"
    );
    assert_eq!(
        preview.verdict,
        Verdict::Unknown,
        "the rail has no figure to judge, and says so"
    );
}

#[test]
fn the_row_states_the_ceiling_of_its_own_model_file() {
    let case = Fixture::new();
    let preview = case
        .preview(&case.standard(), "plain", &[])
        .expect("a preview of a row with a trained context");

    assert_eq!(
        preview.max_context,
        Some(MaxContext {
            tokens: 32_768,
            widened_by_rope_scaling: false,
        }),
        "the file states 32768, and the row runs 8192 of it"
    );

    let rope = case
        .preview(&case.standard(), "rope", &[])
        .expect("a preview of the YaRN row");
    assert_eq!(
        rope.max_context,
        Some(MaxContext {
            tokens: 131_072,
            widened_by_rope_scaling: true,
        }),
        "4 times the trained length, and the answer says the scaling did it"
    );

    // A file that states no length leaves the ceiling unknown, which is no ladder top and never
    // a small number.
    let big = case
        .preview(&case.standard(), "big", &[])
        .expect("a preview of the row whose GGUF states no metadata");
    assert_eq!(
        big.max_context, None,
        "the 16 MiB fixture file states no context length"
    );
}

#[test]
fn an_unedited_row_previews_byte_identical_args() {
    let case = Fixture::new();
    let preview = case
        .preview(&case.standard(), "plain", &[])
        .expect("a preview of a plain row");

    assert_eq!(
        row_tokens(&preview),
        ["-t", "4", "-ngl", "99", "--jinja", "-ctk", "q8_0"],
        "the row's own arguments come back token for token"
    );
    assert!(
        preview
            .effective_args
            .iter()
            .filter(|span| !span.added)
            .all(|span| matches!(span.source, Source::Row | Source::Raw)),
        "what the row wrote is attributed to the row, not to an engine default"
    );
    assert_eq!(
        preview
            .effective_args
            .iter()
            .filter(|span| span.struck)
            .count(),
        0,
        "nothing is overridden in a row that states each option once"
    );
    assert!(
        preview.lift_required.is_none(),
        "an unedited row lifts nothing"
    );
    assert!(
        preview.identity_change.is_none(),
        "an unedited row changes no identity"
    );
}

#[test]
fn a_context_edit_changes_kv_and_total() {
    let case = Fixture::new();
    let before = case
        .preview(&case.standard(), "plain", &[])
        .expect("a plain preview");
    let after = case
        .preview(
            &case.standard(),
            "plain",
            &edit("context_per_slot", "16384"),
        )
        .expect("an edit of the context");

    assert_eq!(
        before.estimate.kv_mib,
        Some(98),
        "8192 tokens, and the row caches its keys at q8_0: 0.765625 of the 16 KiB a token"
    );
    assert_eq!(
        after.estimate.kv_mib,
        Some(196),
        "the doubled context doubles the cache"
    );
    assert_eq!(
        after.estimate.total_mib,
        before.estimate.total_mib.map(|total| total + 98),
        "and the total grows by exactly the cache"
    );
    assert_eq!(after.estimate.weights_mib, before.estimate.weights_mib);
    assert_eq!(after.estimate.engine_mib, before.estimate.engine_mib);
    assert_eq!(
        knob(&after, "context_per_slot").value.as_deref(),
        Some("16384"),
        "the knob carries the edited value"
    );
    assert!(
        !knob(&after, "context_per_slot").is_locked(),
        "the context of this row is editable"
    );
}

#[test]
fn a_first_edit_of_a_migrated_row_reports_the_one_time_argv_diff() {
    let case = Fixture::new();
    let preview = case
        .preview(
            &case.standard(),
            "plain",
            &edit("sampling.temperature", "1.0"),
        )
        .expect("an edit that starts a profile");

    let diff = preview
        .lift_required
        .unwrap_or_else(|| panic!("a first typed edit shows what the row's arguments become"));
    assert_eq!(
        diff.from,
        ["-t", "4", "-ngl", "99", "--jinja", "-ctk", "q8_0"],
        "the file's own arguments, as the row states them"
    );
    assert_eq!(
        diff.to,
        ["-t", "4", "-ngl", "99", "--jinja", "-ctk", "q8_0"],
        "nothing of this row moves: it stated no temperature raw"
    );
    assert!(diff.lifted.is_empty(), "and no raw token is taken over");

    let moved = case
        .preview(
            &case.standard(),
            "raw-context",
            &edit("context_per_slot", "16384"),
        )
        .expect("an edit of a row that states its context in `args`");
    let diff = moved
        .lift_required
        .clone()
        .unwrap_or_else(|| panic!("a row that states the context raw must say what leaves `args`"));
    assert_eq!(diff.from, ["-c", "8192", "-ngl", "99"]);
    assert_eq!(
        diff.to,
        ["-ngl", "99"],
        "the raw context leaves `args`, once"
    );
    assert_eq!(
        diff.lifted,
        ["-c 8192", "context = 4096"],
        "the diff names the flag it took and the row key that moved with it"
    );
    assert_eq!(
        knob(&moved, "context_per_slot").source,
        Some(Source::Raw),
        "the row states the figure itself — the ladder's `raw` is the row's key and arguments both,
         below the profile, the preset and the request; it is no longer the preset's"
    );
    assert_eq!(
        knob(&moved, "context_per_slot").gate,
        KnobGate::SetByRaw {
            arg: "-c".to_owned()
        },
        "the file's row still states the context raw, and saving the edit lifts it"
    );
}

#[test]
fn fits_names_the_free_space_and_a_held_model_counts_as_coming_free() {
    let case = Fixture::new();
    let preview = case
        .preview(&case.standard(), "plain", &[])
        .expect("a plain preview");

    assert_eq!(
        preview.estimate.total_mib,
        Some(2_148),
        "2 MiB of weights, the 2048 MiB allowance, 98 MiB of cache at the row's q8_0 keys"
    );
    assert_eq!(
        preview.verdict,
        Verdict::Fits { free_mib: 3_000 },
        "2148 MiB of estimate against 3000 MiB free"
    );
    assert_eq!(preview.gpu.total_mib, Some(4_096));
    assert_eq!(preview.ram.total_mib, Some(60_000));
    assert_eq!(preview.ram.free_mib, Some(50_000));

    let tight = case
        .preview(&case.card(4_096, 2_000, 0), "plain", &[])
        .expect("the same row on a fuller card");
    assert_eq!(
        tight.verdict,
        Verdict::Tight { free_mib: 2_000 },
        "the estimate exceeds what is free, and an empty card would hold it"
    );

    let freed = case
        .preview(&case.card(4_096, 2_000, 1_000), "plain", &[])
        .expect("a preview where the running model lets go");
    assert_eq!(
        freed.verdict,
        Verdict::Fits { free_mib: 3_000 },
        "what the running model holds is free for a restart"
    );
    assert_eq!(
        freed.gpu.free_mib,
        Some(2_000),
        "the rail still shows the raw free"
    );
    assert_eq!(freed.gpu.held_by_model_mib, Some(1_000));
}

#[test]
fn the_sampled_machine_counts_the_running_models_holding_as_coming_free() {
    let case = Fixture::new();
    // A card of 4 GiB with 2 GiB free, of which the running model holds 1 GiB: a restart of its
    // launch gives that back, which is what the OOM preflight counts and what the preview must
    // count too, since saving the edit restarts the row.
    let machine = MachineMemory::sample(&board(4_096, 2_000, running(), Some(1_000)));
    assert_eq!(
        machine.gpu_total_mib,
        Some(4_096),
        "the card as the host reads it"
    );
    assert_eq!(
        machine.gpu_free_mib,
        Some(2_000),
        "the raw free, which is what the rail shows"
    );
    assert_eq!(
        machine.gpu_held_by_model_mib,
        Some(1_000),
        "what the running model holds is known, not left out"
    );
    assert_eq!(
        machine.available_mib(),
        Some(3_000),
        "free, plus what is coming free"
    );

    let preview = case
        .preview(&PreviewSource::new(&case.catalog, machine), "plain", &[])
        .expect("a preview of the row that runs");
    assert_eq!(
        preview.verdict,
        Verdict::Fits { free_mib: 3_000 },
        "2148 MiB of estimate fits the card only once the running model lets go"
    );
    assert_eq!(
        preview.gpu.held_by_model_mib,
        Some(1_000),
        "the rail shows the holding as `held`"
    );
}

#[test]
fn a_sampled_machine_of_a_cold_start_names_no_holding() {
    let machine = MachineMemory::sample(&board(4_096, 3_000, None, None));
    assert_eq!(
        machine.gpu_held_by_model_mib, None,
        "nothing runs, so nothing is coming free"
    );
    assert_eq!(
        machine.gpu_free_mib,
        Some(3_000),
        "the card's free figure stands alone"
    );
    assert_eq!(machine.available_mib(), Some(3_000));
}

#[test]
fn a_running_model_whose_holding_cannot_be_read_holds_at_most_the_card_in_use() {
    // A board that names the model's process and no memory for it (`nvidia-smi` under WDDM): the
    // model holds at most what the card has in use, less the screen reserve the other programs are
    // counted with (1024 MiB on a 4 GiB card), and a switch unloads it: the model list's rule
    // (`launcher::fit::board_holding`).
    let machine = MachineMemory::sample(&board(4_096, 2_000, running(), None));
    assert_eq!(
        machine.gpu_held_by_model_mib,
        Some(1_072),
        "the bound is the card's use less the screen reserve"
    );
    assert_eq!(machine.gpu_free_mib, Some(2_000), "the card was read");
    assert_eq!(machine.gpu_total_mib, Some(4_096));
    assert_eq!(machine.available_mib(), Some(3_072));
    // With no model running nothing is held: the use is the other programs'.
    let idle = MachineMemory::sample(&board(4_096, 2_000, None, None));
    assert_eq!(idle.gpu_held_by_model_mib, None);
    assert_eq!(idle.available_mib(), Some(2_000));
}

#[test]
fn a_sampled_card_that_cannot_be_read_is_unknown_and_never_nofit() {
    let case = Fixture::new();
    let machine = MachineMemory::sample(&BoardMemory::default());
    assert_eq!(machine.gpu_total_mib, None, "no card, no total");
    assert_eq!(machine.gpu_free_mib, None, "no card, no free");
    assert_eq!(
        machine.gpu_held_by_model_mib, None,
        "with no card read there is no holding figure either"
    );

    let preview = case
        .preview(&PreviewSource::new(&case.catalog, machine), "big", &[])
        .expect("a preview of a row whose weights fill a card");
    assert!(
        !matches!(preview.verdict, Verdict::NoFit { .. }),
        "an unreadable card never refuses a row: {:?}",
        preview.verdict
    );
    assert_eq!(preview.verdict, Verdict::Unknown);
    assert_eq!(
        preview.gpu.free_mib, None,
        "the rail shows nothing it did not read"
    );
}

#[test]
fn nofit_reports_the_shortfall() {
    let case = Fixture::new();
    let preview = case
        .preview(&case.card(2_048, 2_000, 0), "big", &[])
        .expect("a preview of a row whose weights fill the card");

    assert_eq!(preview.estimate.weights_mib, Some(16), "16 MiB on disk");
    assert_eq!(
        preview.verdict,
        Verdict::NoFit { shortfall_mib: 80 },
        "16 + 2048 + 64 against a card of 2048"
    );
}

#[test]
fn an_unknown_model_is_a_typed_error() {
    let case = Fixture::new();
    let error = case
        .preview(&case.standard(), "no-such-model", &[])
        .expect_err("a row the catalog has not");

    assert!(
        matches!(error, PreviewError::UnknownModel { .. }),
        "the answer is the typed one, not a load failure: {error}"
    );
    assert!(
        error.to_string().contains("no-such-model"),
        "its words name the model: {error}"
    );
}

#[test]
fn an_edit_of_a_locked_field_is_refused_with_the_lifts_words() {
    let case = Fixture::new();
    let error = case
        .preview(
            &case.standard(),
            "ordered",
            &edit("placement.offload_rules", "layer.1.ffn.*=CPU"),
        )
        .expect_err("the ordered row cannot take a typed placement edit");

    assert!(
        matches!(error, PreviewError::Lift { .. }),
        "the refusal is the lift's, typed: {error}"
    );
    assert!(
        error.to_string().contains("order") && error.to_string().contains("args"),
        "and its words say where to edit instead: {error}"
    );
}

#[test]
fn warnings_carry_the_rule_id_and_its_words() {
    let case = Fixture::new();
    let preview = case
        .preview(&case.standard(), "plain", &[])
        .expect("a plain preview");
    let head = preview
        .warnings
        .iter()
        .find(|warning| warning.rule == "R-02")
        .unwrap_or_else(|| panic!("a q8_0 cache over a head of 80: {:?}", preview.warnings));

    assert_eq!(
        head.detail, "head size 80 is not a multiple of q8_0's block of 32",
        "the finding is the line `ib dry-run` prints"
    );
    assert!(
        head.why.contains("block"),
        "and it carries why the rule holds"
    );
}

#[test]
fn the_ladder_lists_what_the_command_reads_and_who_stated_it() {
    let case = Fixture::new();
    let preview = case
        .preview(
            &case.standard(),
            "plain",
            &edit("sampling.temperature", "1.0"),
        )
        .expect("a preview with an edit");

    let rows: Vec<&super::preview::PrecedenceRow> = preview
        .precedence
        .iter()
        .filter(|row| row.field == "temperature")
        .collect();
    assert_eq!(rows.len(), 1, "one counting reading per field");
    assert_eq!(rows[0].source, Source::Row, "the row's profile stated it");
    assert_eq!(
        rows[0].knob, "sampling",
        "under the knob the engine declares"
    );
    assert_eq!(
        rows[0].value, "1.0",
        "as the command writes it, in the profile's words"
    );
    assert!(rows[0].counts, "and the command carries it");
}

#[test]
fn preview_does_not_write_the_catalog() {
    let case = Fixture::new();
    let before = case.text();
    let entries = case.entries();

    case.preview(
        &case.standard(),
        "plain",
        &edit("context_per_slot", "16384"),
    )
    .expect("a preview with an edit");

    assert_eq!(case.text(), before, "the catalog's bytes did not move");
    assert_eq!(
        case.entries(),
        entries,
        "and the preview created nothing beside it"
    );
}

#[test]
fn a_preview_names_the_text_it_was_made_from_whatever_the_edit_is() {
    let case = Fixture::new();
    let text = fs::read_to_string(&case.catalog).expect("the catalog");
    let source = case.standard();

    let plain = case.preview(&source, "plain", &[]).expect("a preview");
    let edited = case
        .preview(&source, "plain", &edit("context_per_slot", "16384"))
        .expect("a preview with an edit");

    assert_eq!(
        plain.catalog_revision,
        crate::profile_edit::catalog_revision(&text)
    );
    assert_eq!(
        edited.catalog_revision, plain.catalog_revision,
        "the staged edit is not part of the name, the file is"
    );
    fs::write(
        &case.catalog,
        text.replace("# the catalog", "# the same catalog, reworded"),
    )
    .expect("another writer");
    let moved = case
        .preview(&source, "plain", &[])
        .expect("a preview of the new text");
    assert_ne!(
        moved.catalog_revision, plain.catalog_revision,
        "a file that moved on has another name"
    );
}

#[test]
fn a_locked_knob_carries_its_reason() {
    let case = Fixture::new();
    let preview = case
        .preview(&case.standard(), "ordered", &[])
        .expect("a preview of the ordered row");

    let state = knob(&preview, "placement.offload_rules");
    assert!(
        state.is_locked(),
        "a rule list in an order the profile cannot write is locked: {state:?}"
    );
    let KnobGate::Locked {
        reason,
        code,
        field,
        option,
        link,
    } = &state.gate
    else {
        panic!("the row's rule list is locked: {state:?}");
    };
    assert!(
        reason.contains("order") && reason.contains("args"),
        "the reason says what cannot be written and where to write it: {reason}"
    );
    assert_eq!(
        *code, "order_not_representable",
        "the gate names its kind, so a German page words it in German"
    );
    assert_eq!(
        field.as_deref(),
        Some("tensor_overrides"),
        "the code's words fill in the field the refusal names"
    );
    assert_eq!(option.as_deref(), None, "this refusal names no raw option");
    assert_eq!(*link, "raw-args");
}

#[test]
fn a_raw_argument_marks_the_typed_knob_set_by_raw_and_strikes_the_overridden_flag() {
    let case = Fixture::new();
    let preview = case
        .preview(&case.standard(), "raw-temp", &[])
        .expect("a preview of the row that states a temperature twice");

    let state = knob(&preview, "sampling.temperature");
    assert_eq!(
        state.gate,
        KnobGate::SetByRaw {
            arg: "--temp".to_owned()
        },
        "the raw argument holds the knob: {state:?}"
    );
    assert_eq!(
        state.value.as_deref(),
        Some("0.8"),
        "the raw value is the one that runs"
    );

    let temp: Vec<&super::preview::ArgSpan> = preview
        .effective_args
        .iter()
        .filter(|span| span.text.contains("--temp"))
        .collect();
    assert_eq!(
        temp.len(),
        2,
        "the typed 0.2 and the raw 0.8 are both in the command"
    );
    assert!(
        temp[0].struck,
        "the typed flag the raw one outranks is struck"
    );
    assert!(!temp[1].struck, "the raw flag that counts is not struck");
    assert!(
        preview.precedence.iter().any(|row| row
            .note
            .as_deref()
            .is_some_and(|note| note.contains("raw arguments"))),
        "the ladder says out loud that the raw argument outranks the typed value"
    );
}

#[test]
fn the_answer_serializes_with_the_words_the_front_end_reads() {
    let case = Fixture::new();
    let json = serde_json::to_value(
        case.preview(&case.card(2_048, 2_000, 0), "big", &[])
            .expect("a preview of the big row"),
    )
    .expect("the answer is a document");

    assert_eq!(json["engine"], "llama-cpp", "the engine the row runs on");
    assert_eq!(json["verdict"]["state"], "nofit", "the mockup's word");
    assert_eq!(json["verdict"]["shortfall_mib"], 80);
    assert!(
        json["verdict"].get("free_mib").is_none(),
        "a verdict carries its own figures"
    );

    let raw = serde_json::to_value(
        case.preview(&case.standard(), "raw-temp", &[])
            .expect("a preview of the raw row"),
    )
    .expect("the answer is a document");
    let gates = raw["knobs"]
        .as_array()
        .map(|knobs| {
            knobs
                .iter()
                .map(|knob| {
                    (
                        knob["name"].as_str().unwrap_or("").to_owned(),
                        knob["gate"]["state"].as_str().unwrap_or("").to_owned(),
                    )
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    assert!(
        gates
            .iter()
            .any(|(name, state)| name == "sampling.temperature" && state == "set_by_raw"),
        "the badge word is the one the schema lists: {gates:?}"
    );
    assert_eq!(
        raw["gpu"]["total_mib"], 4_096,
        "the card, named as the rail reads it"
    );
    assert_eq!(
        raw["estimate"]["kv_mib"], 128,
        "the cache of the row's context"
    );
}

/// The scenario files' `preview` documents are the front end's fixture answers. This is the Rust
/// half of that contract: every scenario's preview reads into `ProfilePreview` and writes back to
/// the same document, so a key the answer renamed, dropped or gained fails here as well as in the
/// front end's vitest parse.
#[test]
fn the_scenario_previews_read_as_the_answer() {
    let directory =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("desktop/ui/src/api/scenarios");
    let mut files: Vec<std::path::PathBuf> = std::fs::read_dir(&directory)
        .unwrap_or_else(|error| panic!("read {}: {error}", directory.display()))
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|tail| tail == "json"))
        .collect();
    files.sort();
    assert_eq!(files.len(), 16, "the front end lists sixteen scenarios");

    let mut with_preview = 0;
    for path in files {
        let name = path
            .file_stem()
            .and_then(|stem| stem.to_str())
            .unwrap_or("")
            .to_owned();
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        let document: serde_json::Value = serde_json::from_str(&text).expect("a scenario is JSON");
        let Some(preview) = document.get("preview") else {
            panic!("{name}: a scenario names no preview");
        };
        if preview.is_null() {
            assert_eq!(
                name, "empty",
                "only a catalog of no rows previews nothing: {name}"
            );
            continue;
        }
        let read: super::preview::ProfilePreview = serde_json::from_value(preview.clone())
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        let written = serde_json::to_value(&read).expect("the answer is a document");
        assert_eq!(
            &written, preview,
            "{name}: the preview document is not the answer's shape"
        );
        with_preview += 1;
    }
    assert_eq!(with_preview, 15, "fifteen scenarios preview a row");
}

#[test]
fn the_window_samples_the_board_the_daemon_attributed() {
    // The window cannot tell the model's processes from other programs (on Windows they are the
    // daemon's Job object): it reads the daemon's dashboard, which names the model and, under
    // WDDM, no memory for it.
    let view = DashboardView::from_json(&serde_json::json!({
        "gpu": {"available": true, "memory_total_mib": 32_607, "memory_used_mib": 30_619,
                "memory_free_mib": 1_569, "model_pid": 4_242, "model_memory_mib": null}
    }))
    .expect("a dashboard document");
    let machine = MachineMemory::sample(&view.gpu_memory());
    assert_eq!(
        machine.gpu_held_by_model_mib,
        Some(29_001),
        "the card's use less the screen reserve, not the zero a window that cannot see the job reads"
    );
    assert_eq!(machine.available_mib(), Some(30_570));

    let pending = DashboardView::from_json(&serde_json::json!({
        "gpu": {"available": false, "error": "GPU observation pending"}
    }))
    .expect("a dashboard document");
    assert_eq!(pending.gpu_memory(), BoardMemory::default());
}

#[test]
fn the_share_the_daemon_attributed_is_what_the_model_holds() {
    // Under WDDM the daemon attributes the model's share from the rise of its load
    // (`gpu::model_share`): the preview counts that as the model's, so "other programs" is the use
    // less it, as the sidebar draws it.
    let view = DashboardView::from_json(&serde_json::json!({
        "gpu": {"available": true, "memory_total_mib": 32_607, "memory_used_mib": 30_619,
                "memory_free_mib": 1_569, "model_pid": 4_242, "model_memory_mib": null,
                "model_share_mib": 27_000, "model_share_source": "load_rise"}
    }))
    .expect("a dashboard document");
    let machine = MachineMemory::sample(&view.gpu_memory());
    assert_eq!(machine.gpu_held_by_model_mib, Some(27_000));
    assert_eq!(machine.available_mib(), Some(28_569));
}
