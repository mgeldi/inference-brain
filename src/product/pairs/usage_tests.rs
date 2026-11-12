//! This PC's own use as measured evidence: the profiles of the speed history that speak (enough
//! generated tokens over enough sessions), the catalog row and the model file that tie a profile to
//! a candidate, the figure of the tokens it answered with, the rig of this PC the figure carries, the
//! day it was taken, and the end of the road: a pair whose speed reads `measured` because the person
//! ran it here.

use super::offer::Offer;
use super::synthetic::{Fixture, Spec, catalog_row, file_of, machine_mib, offers_of, tested};
use super::usage::{
    Cache, MIN_DECODE_TOKENS, MIN_SESSIONS, Source, Usage, day_of_ms, usage_evidence,
};
use super::{Library, recommend_with};
use crate::backend_kind::BackendKind;
use crate::electricity::ElectricityTotals;
use crate::model_history::{HistoryView, ModelProfileHistory};
use crate::product::engine_recommendation::{self, Evidence, Library as RecipeLibrary};
use crate::product::{
    CatalogState, ModelSummary, PairSpeed, ProductPaths, ProductSnapshot, RuntimeOwnership,
    RuntimeRegistration,
};
use crate::testkit::TempDir;
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

/// The size the invented candidate states, and the size of the model file a test writes.
const SIZE: u64 = 4_096;
/// `2026-11-01`, as the history carries a day: Unix milliseconds.
const DAY_MS: u64 = 1_793_491_200_000;
/// `2026-03-14`, an earlier day of the same shape.
const EARLIER_MS: u64 = 1_773_446_400_000;
/// The model of the invented candidate: the repository and the bare file a catalog row names too.
const REPO: &str = "example-org/Example-Own-GGUF";
const FILE: &str = "Example-Q4_K_M.gguf";
/// The catalog key of the invented model, the key its history profile is filed under, and the
/// candidate that model is offered as.
const KEY: &str = "example-own";
/// 2 TiB: room for every download, whatever the disk of the test is.
const FREE: u64 = 2 << 40;

/// The invented candidate: dense, one button, of `SIZE` bytes, for both purposes.
fn spec<'a>() -> Spec<'a> {
    Spec {
        size_bytes: SIZE,
        ..Spec::new(KEY, REPO)
    }
}

/// The invented candidate, validated.
fn candidates() -> Vec<Offer> {
    offers_of(&[spec()])
}

/// The candidates as `Usage` takes them.
fn referenced(offers: &[Offer]) -> Vec<&Offer> {
    offers.iter().collect()
}

/// The catalog row of the invented model: `key`, its file at `artifact`, run by `backend`.
fn row(artifact: &str, backend: &str) -> ModelSummary {
    ModelSummary {
        available: true,
        artifact: artifact.to_owned(),
        backend: backend.to_owned(),
        ..catalog_row(KEY, REPO, FILE, true)
    }
}

/// A 32 GiB-card PC with 94 208 MiB of system memory, llama.cpp registered at the build the product
/// installs and vllm at its own version, with one catalog row of the invented model at `artifact`.
fn fixture(artifact: &str, backend: &str) -> Fixture {
    Fixture {
        models: vec![row(artifact, backend)],
        registered: vec![
            (BackendKind::LlamaCpp, tested().to_owned()),
            (BackendKind::Vllm, "0.9.0".to_owned()),
        ],
        ..Fixture::on(machine_mib(32 * 1_024, 94_208))
    }
}

/// The model file of the invented candidate, `bytes` long, below the temporary root: a path with
/// directories above the name, as a catalog's `model_dir` gives one.
fn model_file(temp: &TempDir, bytes: u64) -> PathBuf {
    temp.write(
        format!("root/models/{REPO}/{FILE}"),
        vec![0_u8; usize::try_from(bytes).unwrap_or(0)],
    )
}

/// The speed history of one profile of the model `key`: `tokens` generated in `seconds` over
/// `sessions` model processes, last answering at `last_used_ms`. `decode_tps` is the figure the
/// history's own module works out of those two counters, which is what the recommendation reads.
fn profile(
    key: &str,
    tokens: u64,
    seconds: f64,
    sessions: u64,
    last_used_ms: u64,
) -> ModelProfileHistory {
    ModelProfileHistory {
        model: key.to_owned(),
        profile_id: "0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f".to_owned(),
        label: "llama-cpp · ctx 32768 · K q8_0 · V q8_0".to_owned(),
        history: HistoryView {
            prompt_tps: Some(200.0),
            decode_tps: (seconds > 0.0).then(|| tokens as f64 / seconds),
            prompt_tokens: 2_000,
            decode_tokens: tokens,
            prompt_seconds: 10.0,
            decode_seconds: seconds,
            sessions,
            last_used_ms: Some(last_used_ms),
            electricity: ElectricityTotals::default(),
        },
        peak_vram_mib: Some(30_000),
    }
}

/// A profile of enough use, of the model of the invented candidate.
fn used(key: &str) -> ModelProfileHistory {
    profile(key, 4_000, 100.0, MIN_SESSIONS, DAY_MS)
}

/// The figures `history` gives over the machine and the catalog row at `artifact`, with `offers` as
/// the candidates: this PC's own use, and nothing else.
fn figures(artifact: &str, offers: &[&Offer], history: &[ModelProfileHistory]) -> Vec<Evidence> {
    figures_on(&fixture(artifact, "llama-cpp"), offers, history)
}

/// The same, over a fixture a test built itself.
fn figures_on(
    fixture: &Fixture,
    offers: &[&Offer],
    history: &[ModelProfileHistory],
) -> Vec<Evidence> {
    let world = fixture.world();
    usage_evidence(&Usage {
        history,
        models: &fixture.models,
        offers,
        machine: world.machine,
        engines: &world.engines,
    })
}

#[test]
fn a_profile_of_enough_use_makes_a_figure_of_this_pc() {
    let temp = TempDir::new("pairs-usage-figure");
    let file = model_file(&temp, SIZE);
    let offers = candidates();
    let found = figures(&file.to_string_lossy(), &referenced(&offers), &[used(KEY)]);
    assert_eq!(found.len(), 1, "the model the person ran here speaks once");
    let figure = &found[0];
    assert_eq!(
        figure.backend,
        BackendKind::LlamaCpp,
        "the engine the row runs"
    );
    assert_eq!(
        figure.build,
        tested(),
        "the figure speaks for the build registered here"
    );
    assert_eq!(
        figure.flavour, "",
        "this PC runs the engine's default build"
    );
    assert_eq!(
        figure.model,
        format!("{REPO}/{FILE}"),
        "the model as the pair names it"
    );
    assert!(
        (figure.tokens_per_second - 40.0).abs() < f64::EPSILON,
        "4000 tokens in 100 seconds is 40 a second"
    );
    assert_eq!(
        figure.measured_on, "2026-11-01",
        "the day the model last answered"
    );
    assert_eq!(figure.card_mib, Some(32 * 1_024), "the rig is this PC");
    assert_eq!(figure.gpu_count, Some(1));
    assert_eq!(figure.ram_mib, Some(94_208));
}

#[test]
fn a_figure_of_this_pc_joins_the_measurements_of_the_variant_it_runs() {
    let temp = TempDir::new("pairs-usage-flavour");
    let file = model_file(&temp, SIZE);
    let offers = candidates();
    let fixture = fixture(&file.to_string_lossy(), "llama-cpp");
    let mut world = fixture.world();
    for engine in &mut world.engines {
        if engine.kind == BackendKind::LlamaCpp {
            engine.flavour = "cuda-13.4".to_owned();
        }
    }
    let found = usage_evidence(&Usage {
        history: &[used(KEY)],
        models: &fixture.models,
        offers: &referenced(&offers),
        machine: world.machine,
        engines: &world.engines,
    });
    let here = found[0].clone();
    assert_eq!(
        here.flavour, "cuda-13.4",
        "the variant of the registered build"
    );
    // A shipped measurement of the same build and variant: the two make one median. Filed under no
    // variant, the figure of this PC would be a flavour of its own and outrank it (WIN-87).
    let shipped = Evidence {
        tokens_per_second: 20.0,
        measured_on: "2026-10-01".to_owned(),
        ..here.clone()
    };
    let speaks = |figures: &[Evidence]| {
        engine_recommendation::measured_for(
            world.machine,
            figures,
            BackendKind::LlamaCpp,
            &here.model,
            Some(tested()),
        )
        .expect("a figure speaks")
        .tokens_per_second
    };
    assert!((speaks(&[shipped.clone(), here.clone()]) - 30.0).abs() < 1e-9);
    let unfiled = Evidence {
        flavour: String::new(),
        ..here.clone()
    };
    assert!((speaks(&[shipped, unfiled]) - 40.0).abs() < 1e-9);
}

#[test]
fn the_variant_of_a_registered_build_is_what_its_folder_names_after_the_version() {
    let at = |folder: Option<&str>| {
        let registration = RuntimeRegistration {
            runtime_dir: folder.map(|name| PathBuf::from("/data/runtimes/llama-cpp").join(name)),
            ..runtime("b11960")
        };
        super::world::registered_flavour(&[registration], BackendKind::LlamaCpp)
    };
    assert_eq!(at(Some("b11960-cuda-13.4")), "cuda-13.4");
    // The processor build, an adopted folder and no folder name no variant.
    assert_eq!(at(Some("b11960")), "");
    assert_eq!(at(Some("llama.cpp")), "");
    assert_eq!(at(None), "");
}

#[test]
fn too_few_generated_tokens_is_no_figure() {
    let temp = TempDir::new("pairs-usage-tokens");
    let file = model_file(&temp, SIZE);
    let all = candidates();
    let offers = referenced(&all);
    let thin = profile(KEY, MIN_DECODE_TOKENS - 1, 100.0, MIN_SESSIONS, DAY_MS);
    let found = figures(
        &file.to_string_lossy(),
        &offers,
        std::slice::from_ref(&thin),
    );
    assert!(
        found.is_empty(),
        "{MIN_DECODE_TOKENS} generated tokens is the line, and one below it is not use"
    );
    let exact = profile(KEY, MIN_DECODE_TOKENS, 100.0, MIN_SESSIONS, DAY_MS);
    assert_eq!(
        figures(
            &file.to_string_lossy(),
            &offers,
            std::slice::from_ref(&exact)
        )
        .len(),
        1,
        "the line itself speaks"
    );
}

#[test]
fn too_few_sessions_is_no_figure() {
    let temp = TempDir::new("pairs-usage-sessions");
    let file = model_file(&temp, SIZE);
    let all = candidates();
    let offers = referenced(&all);
    let thin = profile(KEY, MIN_DECODE_TOKENS, 100.0, MIN_SESSIONS - 1, DAY_MS);
    let found = figures(
        &file.to_string_lossy(),
        &offers,
        std::slice::from_ref(&thin),
    );
    assert!(
        found.is_empty(),
        "{MIN_SESSIONS} model processes is the line, and one below it is not use"
    );
    let exact = profile(KEY, MIN_DECODE_TOKENS, 100.0, MIN_SESSIONS, DAY_MS);
    assert_eq!(
        figures(
            &file.to_string_lossy(),
            &offers,
            std::slice::from_ref(&exact)
        )
        .len(),
        1
    );
}

#[test]
fn the_figure_is_the_tokens_generated_over_the_seconds_they_took() {
    let temp = TempDir::new("pairs-usage-arithmetic");
    let file = model_file(&temp, SIZE);
    let all = candidates();
    let offers = referenced(&all);
    let artifact = file.to_string_lossy().into_owned();
    for (tokens, seconds, expected) in [(2_400_u64, 60.0_f64, 40.0), (9_000, 300.0, 30.0)] {
        let entry = profile(KEY, tokens, seconds, MIN_SESSIONS, DAY_MS);
        let found = figures(&artifact, &offers, std::slice::from_ref(&entry));
        let rate = found
            .first()
            .map(|figure| figure.tokens_per_second)
            .unwrap_or_else(|| panic!("{tokens} tokens of enough use must speak"));
        assert!(
            (rate - expected).abs() < f64::EPSILON,
            "{tokens} tokens in {seconds} seconds is {expected} a second, not {rate}"
        );
    }
}

#[test]
fn the_row_is_matched_by_its_file_name_and_its_size() {
    let temp = TempDir::new("pairs-usage-name");
    // The catalog's path is `model_dir` and the row's name, directories and all: the base name and
    // the size on disk are the match.
    let file = model_file(&temp, SIZE);
    let all = candidates();
    let offers = referenced(&all);
    let history = [used(KEY)];
    assert_eq!(
        figures(&file.to_string_lossy(), &offers, &history).len(),
        1,
        "the invented row matches"
    );
    let other = temp.write(
        format!("root/models/{REPO}/deep/below/{FILE}"),
        vec![0_u8; usize::try_from(SIZE).unwrap_or(0)],
    );
    assert_eq!(
        figures(&other.to_string_lossy(), &offers, &history).len(),
        1,
        "the same name below other directories is the same candidate"
    );
}

#[test]
fn a_file_of_another_size_matches_nothing() {
    let temp = TempDir::new("pairs-usage-size");
    // The file on disk is a byte off the size the candidate states: another quant of the name.
    let file = model_file(&temp, SIZE - 1);
    let all = candidates();
    let offers = referenced(&all);
    let found = figures(&file.to_string_lossy(), &offers, &[used(KEY)]);
    assert!(
        found.is_empty(),
        "the file here is not the file the candidate offers"
    );
}

#[test]
fn a_file_that_is_not_there_matches_nothing() {
    let temp = TempDir::new("pairs-usage-missing");
    // A row that names a file the catalog's directory does not hold.
    let artifact = temp.join("root/models/someone-else/Example-Other-Q6_K.gguf");
    let all = candidates();
    let offers = referenced(&all);
    let found = figures(&artifact.to_string_lossy(), &offers, &[used(KEY)]);
    assert!(
        found.is_empty(),
        "a model that is not here measured nothing here"
    );
}

#[test]
fn the_profile_that_generated_more_is_the_one_that_speaks() {
    let temp = TempDir::new("pairs-usage-two-profiles");
    let file = model_file(&temp, SIZE);
    let all = candidates();
    let offers = referenced(&all);
    let artifact = file.to_string_lossy().into_owned();
    // Two launch profiles of the same model: the one that generated more tokens speaks, however fast
    // the other one was.
    let chatty = profile(KEY, 9_000, 300.0, MIN_SESSIONS + 1, EARLIER_MS);
    let quick = profile(KEY, 4_000, 40.0, MIN_SESSIONS, DAY_MS);
    let found = figures(&artifact, &offers, &[quick, chatty]);
    assert_eq!(found.len(), 1, "one candidate speaks with one figure");
    assert!(
        (found[0].tokens_per_second - 30.0).abs() < f64::EPSILON,
        "9000 tokens in 300 seconds is the figure, not 4000 in 40"
    );
    assert_eq!(
        found[0].measured_on, "2026-03-14",
        "and the day of the profile that spoke"
    );
}

#[test]
fn a_model_the_catalog_does_not_name_is_no_figure() {
    let temp = TempDir::new("pairs-usage-unknown-model");
    let file = model_file(&temp, SIZE);
    let all = candidates();
    let offers = referenced(&all);
    let found = figures(
        &file.to_string_lossy(),
        &offers,
        &[used("someone-elses-model")],
    );
    assert!(
        found.is_empty(),
        "a profile with no catalog row names no file"
    );
}

#[test]
fn an_engine_with_no_registered_build_is_no_figure() {
    let temp = TempDir::new("pairs-usage-no-build");
    let file = model_file(&temp, SIZE);
    let all = candidates();
    let offers = referenced(&all);
    // The engine of the row is not registered in the product's runtimes: no build for the figure.
    let unregistered = Fixture {
        registered: Vec::new(),
        ..fixture(&file.to_string_lossy(), "llama-cpp")
    };
    let found = figures_on(&unregistered, &offers, &[used(KEY)]);
    assert!(
        found.is_empty(),
        "a figure with no build cannot be placed against the build the person gets"
    );
}

#[test]
fn the_engine_of_the_figure_is_the_engine_the_row_runs() {
    let temp = TempDir::new("pairs-usage-row-engine");
    let file = model_file(&temp, SIZE);
    let all = candidates();
    let offers = referenced(&all);
    // The same model file, in a row the daemon runs on another engine: the figure names that engine
    // and its registered build, and the pair on llama.cpp is not measured by it.
    let found = figures(&file.to_string_lossy(), &offers, &[used(KEY)]);
    let on_vllm = {
        let fixture = fixture(&file.to_string_lossy(), "vllm");
        figures_on(&fixture, &offers, &[used(KEY)])
    };
    assert_eq!(found[0].backend, BackendKind::LlamaCpp);
    assert_eq!(on_vllm.len(), 1, "a row on vllm speaks with vllm's figure");
    assert_eq!(on_vllm[0].backend, BackendKind::Vllm);
    assert_eq!(
        on_vllm[0].build, "0.9.0",
        "the build of that engine registered here"
    );
}

#[test]
fn the_day_a_millisecond_count_names_is_its_utc_day() {
    // The day a figure carries: the whole UTC day of the millisecond count the history keeps, the
    // first day, the same day at noon, a leap day, the last year four digits name, and a count past
    // what the day arithmetic holds.
    for (ms, day) in [
        (0_u64, "1970-01-01"),
        (DAY_MS, "2026-11-01"),
        (1_793_534_400_000, "2026-11-01"),
        (951_782_400_000, "2000-02-29"),
        (4_133_894_400_000, "2100-12-31"),
        (u64::MAX, "9999-12-31"),
    ] {
        assert_eq!(day_of_ms(ms), day, "the day of {ms}");
    }
}

#[test]
fn a_model_the_person_ran_here_is_measured_by_its_own_use() {
    let temp = TempDir::new("pairs-usage-end-to-end");
    // The candidate, the model file its catalog row names, and the history of this PC's use.
    let strong = Spec {
        quality: "very_strong",
        purposes: r#"["general"]"#,
        ..spec()
    };
    temp.write("root/pairs/own.toml", file_of(&[strong]));
    let file = model_file(&temp, SIZE);
    temp.write(
        "root/logs/telemetry/model-speeds.json",
        serde_json::json!({
            "schema_version": 1,
            "saved_at_ms": DAY_MS,
            "profiles": [{
                "model": KEY,
                "profile_id": "0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f0f",
                "label": "llama-cpp · ctx 32768 · K q8_0 · V q8_0",
                "prompt_tokens": 2_000,
                "decode_tokens": 4_000,
                "prompt_seconds": 10.0,
                "decode_seconds": 100.0,
                "sessions": 3,
                "last_used_ms": DAY_MS,
                "peak_vram_mib": 30_000,
            }],
        })
        .to_string(),
    );
    let snapshot = snapshot(&temp, &file);
    let recommendation = recommend_with(
        &snapshot,
        &Library::default(),
        &RecipeLibrary::default(),
        Some(FREE),
        None,
    );
    // The shipped Swift candidate is curated for a PC of this class and leads the everyday list;
    // the invented candidate is what llama.cpp, the engine of the history, picks.
    let pair = recommendation.lists[0]
        .by_engine
        .iter()
        .find(|group| group.backend == BackendKind::LlamaCpp)
        .map(|group| &group.top)
        .expect("llama.cpp picks the invented candidate");
    assert_eq!(pair.id, KEY);
    assert!(
        matches!(
            &pair.speed,
            Some(PairSpeed::Measured {
                tokens_per_second,
                build,
                build_differs: false,
                measured_on,
                vram_mib: Some(32_768),
                gpu_count: Some(1),
                ram_mib: Some(94_208),
                ..
            })
            if (tokens_per_second - 40.0).abs() < f64::EPSILON
                && build == tested()
                && measured_on == "2026-11-01"
        ),
        "the person's own use measures the pair: {:?}",
        pair.speed
    );
}

/// The product snapshot of the `empty` scenario (a Linux PC with one 32 GiB card and 94 208 MiB of
/// system memory), its data root at `root`, with a catalog that is there, the row of the invented
/// model at `file` in it, and llama.cpp registered at the build the product installs.
fn snapshot(temp: &TempDir, file: &Path) -> ProductSnapshot {
    let empty = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/desktop/ui/src/api/scenarios/empty.json"
    );
    let text = std::fs::read_to_string(empty).expect("the scenario is shipped");
    let scenario: Value = serde_json::from_str(&text).expect("the scenario is JSON");
    let mut snapshot: ProductSnapshot =
        serde_json::from_value(scenario["product"].clone()).expect("the product snapshot");
    let root = temp.join("root");
    snapshot.paths = ProductPaths::from_root(root.clone());
    snapshot.catalog_state = CatalogState::Present;
    snapshot.catalog.models = vec![row(&file.to_string_lossy(), "llama-cpp")];
    snapshot.catalog.settings = serde_json::json!({ "model_dir": root.join("models") });
    snapshot.runtimes = vec![runtime(tested())];
    snapshot.engine_ranking = engine_recommendation::rank_snapshot(
        &snapshot,
        &RecipeLibrary::default(),
        &root.join("recipes"),
    );
    snapshot
}

/// The runtime registration of llama.cpp at `version`.
fn runtime(version: &str) -> RuntimeRegistration {
    RuntimeRegistration {
        id: "llama-cpp".to_owned(),
        backend: "llama-cpp".to_owned(),
        label: "Example llama.cpp".to_owned(),
        version: version.to_owned(),
        program: PathBuf::from("/usr/bin/unused-program"),
        runtime_dir: None,
        ownership: RuntimeOwnership::Managed,
        source: None,
        integrity: None,
        previous: Vec::new(),
    }
}

/// A reader of the history that counts the looks it is asked for. Its answer is the invented
/// profile of this PC's use, with the tokens it generated taken from the **bytes of the file**: at a
/// hundredth of a token a second, a file of 4000 bytes answers at 40 tokens per second.
struct CountingReader {
    reads: AtomicUsize,
}

impl CountingReader {
    fn new() -> Self {
        Self {
            reads: AtomicUsize::new(0),
        }
    }

    fn read(&self, path: &Path) -> Vec<ModelProfileHistory> {
        let tokens = std::fs::metadata(path).map(|meta| meta.len()).unwrap_or(0);
        self.reads.fetch_add(1, Ordering::SeqCst);
        vec![profile(KEY, tokens, 100.0, MIN_SESSIONS, DAY_MS)]
    }

    fn looks(&self) -> usize {
        self.reads.load(Ordering::SeqCst)
    }
}

/// One look at the kept figures: the cache, the counting reader, and everything the figures are
/// keyed by — the machine and its catalog row, the candidates, the history file and the catalog
/// file.
struct Look<'a> {
    cache: &'a Cache,
    reader: &'a CountingReader,
    machine: &'a Fixture,
    offers: &'a [&'a Offer],
    history: &'a Path,
    catalog: &'a Path,
}

fn kept(look: &Look<'_>) -> Vec<Evidence> {
    let world = look.machine.world();
    look.cache.figures(
        &Source {
            history_path: look.history,
            catalog_path: look.catalog,
            models: &look.machine.models,
            offers: look.offers,
            engines: &world.engines,
            machine: world.machine,
        },
        &|path| look.reader.read(path),
    )
}

/// The files of a cached look: the invented model file, the history of this PC (4000 bytes, so the
/// invented profile answers at 40 tokens a second) and the catalog they are read from.
struct Files {
    model: PathBuf,
    history: PathBuf,
    catalog: PathBuf,
}

fn files(temp: &TempDir) -> Files {
    Files {
        model: model_file(temp, SIZE),
        history: temp.write("root/logs/telemetry/model-speeds.json", vec![0_u8; 4_000]),
        catalog: temp.write(
            "root/inference-brain.models.toml",
            "[settings]\nmodel_dir = \"models\"\n",
        ),
    }
}

#[test]
fn two_snapshots_with_unchanged_inputs_read_the_history_once() {
    let temp = TempDir::new("pairs-usage-cache-once");
    let files = files(&temp);
    let all = candidates();
    let offers = referenced(&all);
    let machine = fixture(&files.model.to_string_lossy(), "llama-cpp");
    let cache = Cache::default();
    let reader = CountingReader::new();
    let look = Look {
        cache: &cache,
        reader: &reader,
        machine: &machine,
        offers: &offers,
        history: &files.history,
        catalog: &files.catalog,
    };
    let first = kept(&look);
    let second = kept(&look);
    let third = kept(&look);
    assert_eq!(
        reader.looks(),
        1,
        "the history is read once, not once per snapshot"
    );
    assert_eq!(first, second);
    assert_eq!(second, third, "an unchanged look returns the same figures");
    let rate = first
        .first()
        .map(|figure| figure.tokens_per_second)
        .expect("the invented model speaks");
    assert!(
        (rate - 40.0).abs() < f64::EPSILON,
        "4000 bytes of history is 40 tokens a second, not {rate}"
    );
}

#[test]
fn a_changed_history_file_is_read_again() {
    let temp = TempDir::new("pairs-usage-cache-history");
    let files = files(&temp);
    let all = candidates();
    let offers = referenced(&all);
    let machine = fixture(&files.model.to_string_lossy(), "llama-cpp");
    let cache = Cache::default();
    let reader = CountingReader::new();
    let look = Look {
        cache: &cache,
        reader: &reader,
        machine: &machine,
        offers: &offers,
        history: &files.history,
        catalog: &files.catalog,
    };
    let first = kept(&look);
    // The person ran the model more: the file is rewritten, longer.
    temp.write("root/logs/telemetry/model-speeds.json", vec![0_u8; 9_000]);
    let second = kept(&look);
    assert_eq!(reader.looks(), 2, "a history that moved is read again");
    assert!(
        (second[0].tokens_per_second - 90.0).abs() < f64::EPSILON,
        "9000 bytes of history is 90 a second, after {first:?}"
    );
}

/// The machine of the invented row with llama.cpp registered at `build` and nothing else.
fn fixture_at(artifact: &str, build: &str) -> Fixture {
    Fixture {
        models: vec![row(artifact, "llama-cpp")],
        registered: vec![(BackendKind::LlamaCpp, build.to_owned())],
        ..Fixture::on(machine_mib(32 * 1_024, 94_208))
    }
}

/// The machine of the invented row, on a card of `card_mib` and `ram_mib` of memory.
fn fixture_rig(artifact: &str, card_mib: u64, ram_mib: u64) -> Fixture {
    Fixture {
        models: vec![row(artifact, "llama-cpp")],
        registered: vec![(BackendKind::LlamaCpp, tested().to_owned())],
        ..Fixture::on(machine_mib(card_mib, ram_mib))
    }
}

/// One look, then the same look over inputs that moved: the cache's reader must be asked twice.
fn twice_over_moved_inputs(
    first: &Fixture,
    second: &Fixture,
    offers: &[&Offer],
    history: &Path,
    catalog: &Path,
) -> usize {
    let cache = Cache::default();
    let reader = CountingReader::new();
    kept(&Look {
        cache: &cache,
        reader: &reader,
        machine: first,
        offers,
        history,
        catalog,
    });
    kept(&Look {
        cache: &cache,
        reader: &reader,
        machine: second,
        offers,
        history,
        catalog,
    });
    reader.looks()
}

#[test]
fn every_moved_input_is_read_again() {
    let temp = TempDir::new("pairs-usage-cache-stamps");
    let files = files(&temp);
    let artifact = files.model.to_string_lossy().into_owned();
    let all = candidates();
    let offers = referenced(&all);
    let machine = fixture(&artifact, "llama-cpp");

    // The catalog file: a line added, the rows it holds are read from it.
    assert_eq!(
        {
            let cache = Cache::default();
            let reader = CountingReader::new();
            let look = Look {
                cache: &cache,
                reader: &reader,
                machine: &machine,
                offers: &offers,
                history: &files.history,
                catalog: &files.catalog,
            };
            kept(&look);
            temp.write(
                "root/inference-brain.models.toml",
                "[settings]\nmodel_dir = \"models\"\n# one row more\n",
            );
            kept(&look);
            reader.looks()
        },
        2,
        "a catalog that moved reads the history again"
    );

    // The version registered on the engine the row runs: the figure speaks for another build.
    assert_eq!(
        twice_over_moved_inputs(
            &machine,
            &fixture_at(&artifact, "b19999"),
            &offers,
            &files.history,
            &files.catalog
        ),
        2,
        "a registered build that moved reads the history again"
    );

    // The candidates: the same name stating another size is a file that is not the one here.
    let bigger = offers_of(&[Spec {
        size_bytes: SIZE + 1,
        ..spec()
    }]);
    let bigger_offers = referenced(&bigger);
    assert_eq!(
        {
            let cache = Cache::default();
            let reader = CountingReader::new();
            kept(&Look {
                cache: &cache,
                reader: &reader,
                machine: &machine,
                offers: &offers,
                history: &files.history,
                catalog: &files.catalog,
            });
            let figures = kept(&Look {
                cache: &cache,
                reader: &reader,
                machine: &machine,
                offers: &bigger_offers,
                history: &files.history,
                catalog: &files.catalog,
            });
            assert!(
                figures.is_empty(),
                "the candidate of the new size is not this file"
            );
            reader.looks()
        },
        2,
        "a candidate list that moved reads the history again"
    );

    // This PC's rig: the card every figure carries.
    assert_eq!(
        twice_over_moved_inputs(
            &machine,
            &fixture_rig(&artifact, 24 * 1_024, 94_208),
            &offers,
            &files.history,
            &files.catalog
        ),
        2,
        "a rig that moved reads the history again"
    );
}
