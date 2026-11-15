//! Synthetic machines, worlds and candidate files for the tests of the pair recommendation: the same
//! facts in the unit tests of the judge, the ranking and the wire document the window reads. All
//! invented; no network, no card and no real directory.

use super::calibrate::Calibration;
use super::judge::Pools;
use super::offer::Offer;
use super::world::{World, engine_facts};
use super::{check, shipped};
use crate::backend_kind::BackendKind;
use crate::product::engine_recommendation::{Evidence, Machine, recommend};
use crate::product::recipes::support_matrix_for;
use crate::product::recipes::tested_version;
use crate::product::{GpuDevice, HardwareInventory, ModelSummary, ProductPlatform};

/// MiB in a GiB.
pub(super) const GIB: u64 = 1_024;

/// A PC with at most one NVIDIA card of `card_gib` GiB and `ram_gib` GiB of system memory.
pub(super) fn machine(card_gib: Option<u64>, ram_gib: u64) -> Machine {
    Machine::of(&HardwareInventory {
        memory_bytes: Some(ram_gib << 30),
        gpu: card_gib
            .map(|gib| GpuDevice {
                name: "Example Card".to_owned(),
                memory_mib: Some(gib * GIB),
                driver: None,
                compute_cap: None,
            })
            .into_iter()
            .collect(),
        ..HardwareInventory::default()
    })
}

/// A PC with one NVIDIA card of `card_mib` MiB (none when 0) and `ram_mib` MiB of system memory.
pub(super) fn machine_mib(card_mib: u64, ram_mib: u64) -> Machine {
    Machine::of(&HardwareInventory {
        memory_bytes: Some(ram_mib << 20),
        gpu: (card_mib > 0)
            .then(|| GpuDevice {
                name: "Example Card".to_owned(),
                memory_mib: Some(card_mib),
                driver: None,
                compute_cap: None,
            })
            .into_iter()
            .collect(),
        ..HardwareInventory::default()
    })
}

/// The 5090 rig the constants of `speed` were fitted on and the five shipped measurements were taken
/// on: one card of 32607 MiB named for the bandwidth table (an RTX 5090, 1792 GB/s) and 93184 MiB of
/// system memory.
pub(super) fn rig() -> Machine {
    Machine::of(&HardwareInventory {
        memory_bytes: Some(93_184 << 20),
        gpu: vec![GpuDevice {
            name: "NVIDIA GeForce RTX 5090".to_owned(),
            memory_mib: Some(32_607),
            driver: None,
            compute_cap: None,
        }],
        ..HardwareInventory::default()
    })
}

/// The shipped candidates, in file order.
pub(super) fn shipped_offers() -> Vec<&'static Offer> {
    shipped::candidates().iter().collect()
}

/// The eleven llama.cpp candidates of the shipped list: the list the ranking tests and the wire
/// document were written for, before the Strata candidate (their machines for it are in `rank_tests`).
pub(super) fn llama_cpp_offers() -> Vec<&'static Offer> {
    let mut offers = shipped_offers();
    offers.retain(|offer| offer.backend == BackendKind::LlamaCpp);
    offers
}

/// One shipped candidate by id.
pub(super) fn shipped_offer(id: &str) -> &'static Offer {
    shipped::candidates()
        .iter()
        .find(|offer| offer.id == id)
        .unwrap_or_else(|| panic!("the shipped list has no candidate {id}"))
}

/// A catalog row of the model `repo`/`file` for the tests of `already_here`.
pub(super) fn catalog_row(key: &str, repo: &str, file: &str, available: bool) -> ModelSummary {
    ModelSummary {
        key: key.to_owned(),
        display_name: key.to_owned(),
        backend: "llama-cpp".to_owned(),
        runtime_id: "example-runtime".to_owned(),
        artifact: format!("models/{repo}/{file}"),
        model_ref: Some(repo.to_owned()),
        context: 8_192,
        available,
        artifact_modified_ms: None,
        file_fault: None,
        fault_detail: None,
        vision: None,
        files: Vec::new(),
        fields: serde_json::Value::Null,
    }
}

/// Everything a world is made of, owned by the test.
pub(super) struct Fixture {
    pub(super) machine: Machine,
    pub(super) models: Vec<ModelSummary>,
    pub(super) evidence: Vec<Evidence>,
    pub(super) registered: Vec<(BackendKind, String)>,
    pub(super) free_disk_bytes: Option<u64>,
    /// The models folder the world reads files of; `None`: no disk.
    pub(super) models_dir: Option<std::path::PathBuf>,
    /// The staging folder the world reads partials of; `None`: no disk.
    pub(super) staging_dir: Option<std::path::PathBuf>,
}

impl Fixture {
    /// A Linux PC with the given card and system memory, no engine registered, 2 TiB of free disk.
    pub(super) fn new(card_gib: Option<u64>, ram_gib: u64) -> Self {
        Self::on(machine(card_gib, ram_gib))
    }

    /// The same, on a machine built by hand.
    pub(super) fn on(machine: Machine) -> Self {
        Self {
            machine,
            models: Vec::new(),
            evidence: Vec::new(),
            registered: Vec::new(),
            free_disk_bytes: Some(2_048 * GIB * 1_048_576),
            models_dir: None,
            staging_dir: None,
        }
    }

    /// The world of this fixture, with the engine ranking the library computes for its machine and
    /// the calibration of the shipped candidates over its evidence: what a test ranks is calibrated
    /// by what the fixture measured, exactly as the product's own `recommend_with` builds it.
    pub(super) fn world(&self) -> World<'_> {
        let support = support_matrix_for(&ProductPlatform::Linux);
        let ranking = recommend(&self.machine, &support, &self.registered, &self.evidence);
        let mut world = World {
            machine: &self.machine,
            pools: Pools::of(&self.machine),
            engines: engine_facts(&ranking, &self.registered, &support, true),
            models: &self.models,
            free_disk_bytes: self.free_disk_bytes,
            models_dir: self.models_dir.as_deref(),
            staging_dir: self.staging_dir.as_deref(),
            evidence: &self.evidence,
            calibration: Calibration::default(),
        };
        world.calibrate(&shipped_offers());
        world
    }
}

/// The build the product installs on a Linux PC: the figure of that build is the figure of the build
/// the person gets.
pub(super) fn tested() -> &'static str {
    tested_version(BackendKind::LlamaCpp, &ProductPlatform::Linux).expect("a tested llama.cpp")
}

/// A figure that llama.cpp `build` answered the model of `id` at, on one card of `card_gib`.
pub(super) fn figure(id: &str, build: &str, tokens_per_second: f64, card_gib: u64) -> Evidence {
    Evidence {
        backend: BackendKind::LlamaCpp,
        build: build.to_owned(),
        flavour: String::new(),
        model: shipped_offer(id).model_key(),
        tokens_per_second,
        measured_on: "2026-10-12".to_owned(),
        card_mib: Some(card_gib * GIB),
        gpu_count: Some(1),
        ram_mib: Some(64 * GIB),
    }
}

/// One invented candidate, as a `[[candidate]]` block: dense, with a header whose cache size follows
/// `kv_heads`.
pub(super) struct Spec<'a> {
    pub(super) id: &'a str,
    pub(super) repo: &'a str,
    pub(super) backend: &'a str,
    pub(super) quality: &'a str,
    pub(super) purposes: &'a str,
    pub(super) size_bytes: u64,
    pub(super) kv_heads: u64,
    /// Keys of the candidate table (`standing = "legacy"`), one per line, or nothing.
    pub(super) keys: &'a str,
    /// `[[candidate.curated]]` tables, or nothing.
    pub(super) curated: &'a str,
}

impl Spec<'_> {
    /// An 8B-like model on llama.cpp for both purposes, good answers.
    pub(super) fn new<'a>(id: &'a str, repo: &'a str) -> Spec<'a> {
        Spec {
            id,
            repo,
            backend: "llama-cpp",
            quality: "good",
            purposes: r#"["general", "coding"]"#,
            size_bytes: 5_027_783_488,
            kv_heads: 8,
            keys: "",
            curated: "",
        }
    }

    fn block(&self) -> String {
        format!(
            r#"
[[candidate]]
id = "{id}"
label = "Example {id}"
summary = "An invented model for the tests."
summary_de = "Ein erfundenes Modell für die Tests."
backend = "{backend}"
quality = "{quality}"
purposes = {purposes}
context = 32768
min_context = 8192
{keys}
[candidate.model]
repo = "{repo}"
file = "Example-Q4_K_M.gguf"
quant = "Q4_K_M"
licence = "apache-2.0"
size_bytes = {size}
sha256 = "d98cdcbd03e17ce47681435b5150e34c1417f50b5c0019dd560e4882c5745785"

[candidate.header]
context_length = 40960
block_count = 36
head_count = 32
head_count_kv = {kv}
key_length = 128
value_length = 128
dense_bytes = {size}
{curated}"#,
            id = self.id,
            backend = self.backend,
            quality = self.quality,
            purposes = self.purposes,
            repo = self.repo,
            size = self.size_bytes,
            kv = self.kv_heads,
            keys = self.keys,
            curated = self.curated,
        )
    }
}

/// A candidates file holding `specs`.
pub(super) fn file_of(specs: &[Spec<'_>]) -> String {
    let blocks = specs.iter().map(Spec::block).collect::<String>();
    format!("schema = 1\n{blocks}")
}

/// The offers `specs` make, validated.
pub(super) fn offers_of(specs: &[Spec<'_>]) -> Vec<Offer> {
    check::parse("synthetic.toml", &file_of(specs)).expect("the synthetic candidates are valid")
}

/// The preparation of the prepared candidate: one extra file, one step, and a floor.
pub(crate) const PREPARED_TAIL: &str = r#"
[[candidate.extra]]
file = "draft.gguf"
size_bytes = 1000
sha256 = "d98cdcbd03e17ce47681435b5150e34c1417f50b5c0019dd560e4882c5745785"

[[candidate.prepare]]
tool = "tools/pack.py"
args = ["{model}", "{extra0}", "{work}"]
makes = "{work}/pack"

[candidate.floor]
ram_mib = 48000
memory_mib = 62000
"#;

/// A candidate of a prepared engine (Strata) with a mixture-of-experts header, its download facts
/// and `tail` (`PREPARED_TAIL`, or a variation of it); `row_args` stands in the candidate table.
pub(crate) fn prepared_file(tail: &str) -> String {
    let spec = Spec {
        backend: "strata",
        ..Spec::new("example-prepared", "example-org/Example-Prepared-GGUF")
    };
    let head = file_of(&[spec])
        .replacen(
            "min_context = 8192
",
            "min_context = 8192
row_args = [\"--model\", \"{model}\"]
",
            1,
        )
        .replacen(
            "dense_bytes = 5027783488",
            "dense_bytes = 1073741824
expert_count = 64
expert_used_count = 4",
            1,
        );
    format!("{head}{tail}")
}

/// The prepared candidate with its model in two files: the second is 40 GiB (the first 5027783488
/// bytes), and 30 GiB of the whole is a table that is neither dense nor an expert.
pub(crate) fn sharded_file() -> String {
    let table = "dense_bytes = 1073741824
table_bytes = 32212254720";
    prepared_file(PREPARED_TAIL)
        .replacen("size_bytes = 1000", "size_bytes = 42949672960", 1)
        .replacen("dense_bytes = 1073741824", table, 1)
}

/// An invented model for Strata, which reads a model prepared for it: no size, digest or header.
pub(super) const STRATA: &str = r#"schema = 1

[[candidate]]
id = "example-moe"
label = "Example MoE"
summary = "An invented mixture-of-experts model that Strata runs."
backend = "strata"
quality = "very_strong"
purposes = ["general"]
context = 32768
min_context = 8192

[candidate.model]
repo = "example-org/Example-MoE-GGUF"
file = "Example-MoE.gguf"
licence = "apache-2.0"
"#;
