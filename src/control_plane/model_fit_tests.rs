//! The `fit` object the plane writes into every row of the model list it publishes (T-09G): the
//! served document, judged against the board of the same publish.
//!
//! The rows come from a real supervisor over the fixture catalog with weights of a stated size on
//! disk (sparse, so the size costs nothing), and the card from the observer's synthetic board
//! sample — the reading `/gpu` serves. `MemoryFacts` is built outside every lock, and the judging
//! is arithmetic, so a test asks for the served document and reads the verdict off it.

use super::*;
use crate::context_probe::ContextProbeManager;
use crate::http_lite::HttpError;
use crate::testkit::TempDir;
use crate::testkit::backend::isolate_cache_dirs;
use std::fs;

/// The system memory the planes of these tests state for the host: the offload's rule judges
/// weights against the card and this together, and a test must not depend on the machine that
/// runs it.
const HOST_RAM_BYTES: u64 = 64 * 1_024 * 1_048_576;

/// The fixture catalog's models, with weights of `weights_mib` MiB for every model that has an
/// artifact of its own: llama.cpp keeps part of its layers off the card (`-ngl 20`), NInfer keeps
/// them on it, vLLM fetches its weights and FreeToken streams its experts.
fn plane_over(temp: &TempDir, weights_mib: u64) -> (Arc<ControlPlane>, Arc<Mutex<Supervisor>>) {
    plane_stating(temp, weights_mib, &["-ngl", "20"])
}

/// [`plane_over`] with the llama.cpp row stating `layers` on top of the fixture's own arguments:
/// none leaves the layer count to the engine's fit, which is the first-run shape.
pub(super) fn plane_stating(
    temp: &TempDir,
    weights_mib: u64,
    layers: &[&str],
) -> (Arc<ControlPlane>, Arc<Mutex<Supervisor>>) {
    let mut config =
        crate::config::parse_config(include_str!("../../tests/fixtures/catalog.toml")).unwrap();
    isolate_cache_dirs(&mut config, temp);
    // The fixture's llama.cpp row states no layer count, which leaves the placement to the
    // engine's own fit (judged in `launcher::fit_auto_tests`). These tests judge the rule of a
    // row whose arguments keep layers in system memory, so the row states a count.
    for model in config
        .models
        .iter_mut()
        .filter(|model| model.key == "llama-test")
    {
        model.args.extend(layers.iter().map(ToString::to_string));
    }
    config.settings.model_dir = temp.join("models");
    fs::create_dir_all(&config.settings.model_dir).unwrap();
    for model in config
        .models
        .iter()
        .filter(|model| model.model_ref.is_none())
    {
        let weights = fs::File::create(config.settings.model_dir.join(&model.file)).unwrap();
        weights.set_len(weights_mib * 1_048_576).unwrap();
    }
    let supervisor = Arc::new(Mutex::new(Supervisor::new(config, None)));
    let (plane, _receiver) = ControlPlane::build(
        &supervisor,
        None,
        Arc::new(AtomicBool::new(false)),
        Some(HOST_RAM_BYTES),
        // The machine's memory in the `host` part is the system's own reading; these rows' verdicts
        // do not ask it, so the fixture plane says nothing of it.
        super::host_memory_tests::fixed(None, None),
    );
    plane.publish(&supervisor);
    (plane, supervisor)
}

/// 28500 MiB of weights: NInfer's estimate is 28500 + 2048 + 64, past the 30317 MiB the synthetic
/// board has free and within the 32607 MiB the card holds once the running model gives its own
/// back. The offloading row is judged against the card and the host memory together.
const WEIGHTS_MIB: u64 = 28_500;

/// The document of `GET /models`.
fn list(plane: &ControlPlane) -> Value {
    let (code, body) = plane.read("/models").expect("the route exists");
    assert_eq!(code, 200, "{body}");
    serde_json::from_str(&body).expect("the daemon answers JSON")
}

/// The rows of `GET /models`, in the order the daemon serves them.
pub(super) fn rows(plane: &ControlPlane) -> Vec<Value> {
    list(plane)["models"]
        .as_array()
        .expect("the model list is an array")
        .clone()
}

/// The `fit_machine` of `GET /models`: the card the verdicts were judged against.
pub(super) fn machine(plane: &ControlPlane) -> Value {
    list(plane)["fit_machine"].clone()
}

/// What `GET /dashboard?models_rev=<held>` serves: the whole document.
fn dashboard_holding(plane: &ControlPlane, held: &Value) -> Value {
    let path = format!("/dashboard?models_rev={held}");
    let (code, body) = plane.read(&path).expect("the route exists");
    assert_eq!(code, 200, "{body}");
    serde_json::from_str(&body).expect("the dashboard answers JSON")
}

/// The served row of `key`.
pub(super) fn row(rows: &[Value], key: &str) -> Value {
    rows.iter()
        .find(|row| row["key"] == json!(key))
        .unwrap_or_else(|| panic!("the daemon lists {key}: {rows:?}"))
        .clone()
}

/// The observer's pass over the synthetic board: `holds` is the device memory of the model's
/// process, the figure the collector attributes to the running launch.
pub(super) fn observe(
    plane: &Arc<ControlPlane>,
    supervisor: &Arc<Mutex<Supervisor>>,
    holds: Option<u32>,
) {
    observe_board(plane, supervisor, gpu_samples::board(holds));
}

/// The observer's pass over `board`, whatever it lists.
fn observe_board(plane: &Arc<ControlPlane>, supervisor: &Arc<Mutex<Supervisor>>, board: GpuDto) {
    let dir = TempDir::new("model-fit-probe");
    let probe = ContextProbeManager::new(dir.join("probes"));
    plane.observe_with_gpu(
        supervisor,
        &probe,
        Sensors {
            sample_gpu: |_, _| board,
            read_energy_mj: || None,
            fetch_slots: |_, _| Err(HttpError::Connect("no backend behind the fixture".into())),
        },
    );
}

#[test]
fn every_served_row_carries_a_fit_judged_against_the_published_board() {
    let temp = TempDir::new("model-fit");
    let (plane, supervisor) = plane_over(&temp, WEIGHTS_MIB);
    observe(&plane, &supervisor, Some(12_000));
    let rows = rows(&plane);

    for row in rows.iter() {
        let fit = &row["fit"];
        assert!(fit.is_object(), "{row}");
        for machine_key in ["gpu_total_mib", "gpu_budget_mib", "gpu_held_by_model_mib"] {
            assert!(
                fit.get(machine_key).is_none(),
                "{machine_key} stands once in the list, not on every row: {row}"
            );
        }
    }
    let machine = machine(&plane);
    assert_eq!(machine["gpu_total_mib"], 32_607);
    assert_eq!(
        machine["gpu_budget_mib"], 32_607,
        "30317 free + 12000 held, capped at the card: the running model's own holding is free"
    );
    assert_eq!(machine["gpu_held_by_model_mib"], 12_000);
    // NInfer: 28500 + 2048 + 64 of cache, within the budget the holding opens.
    assert_eq!(row(&rows, "ninfer-test")["fit"]["verdict"], "gpu");
    assert_eq!(
        row(&rows, "ninfer-test")["fit"]["split"]["weights_gpu_mib"],
        28_500
    );
    assert_eq!(row(&rows, "ninfer-test")["fit"]["split"]["kv_mib"], 64);
    assert_eq!(
        row(&rows, "ninfer-test")["fit"]["split"]["overhead_mib"],
        2_048
    );
    assert_eq!(
        row(&rows, "ninfer-test")["fit"]["split"]["weights_ram_mib"],
        0
    );
    // llama.cpp offloads part of its layers to system memory: the file's size is what RAM holds,
    // and the card's share of the weights is no figure the daemon states.
    let offloading = row(&rows, "llama-test")["fit"].clone();
    assert_eq!(offloading["verdict"], "system_memory", "{offloading}");
    assert_eq!(
        offloading["split"]["weights_ram_mib"], WEIGHTS_MIB,
        "{offloading}"
    );
    assert!(
        offloading["split"]["weights_gpu_mib"].is_null(),
        "{offloading}"
    );
    assert_eq!(
        offloading["split"]["kv_mib"], 1_275,
        "the row's arguments cache both sides at q8_0: 0.53125 of the f16 cache of 153600 tokens"
    );
    assert_eq!(
        offloading["split"]["projector_mib"], 0,
        "and the row names no projector: a figure, not an unknown"
    );
    // vLLM fetches its weights and FreeToken streams them: neither is judged by a file size.
    for key in ["vllm-test", "freetoken-test"] {
        assert_eq!(row(&rows, key)["fit"]["verdict"], "unknown", "{key}");
        assert!(row(&rows, key)["fit"]["split"].is_null(), "{key}");
    }
}

#[test]
fn the_running_models_holding_is_what_makes_the_row_fit() {
    let temp = TempDir::new("model-fit");
    let (plane, supervisor) = plane_over(&temp, WEIGHTS_MIB);
    observe(&plane, &supervisor, None);
    // The board lists no process memory: the row is judged against the 30317 MiB that are free,
    // and its 30612 MiB estimate is past that.
    assert_eq!(
        row(&rows(&plane), "ninfer-test")["fit"]["verdict"],
        "does_not_fit"
    );
    assert_eq!(machine(&plane)["gpu_budget_mib"], 30_317);
    assert!(
        machine(&plane)["gpu_held_by_model_mib"].is_null(),
        "no holding reported, and no zero"
    );

    observe(&plane, &supervisor, Some(12_000));
    assert_eq!(row(&rows(&plane), "ninfer-test")["fit"]["verdict"], "gpu");
}

#[test]
fn a_daemon_that_has_not_read_the_card_answers_unknown_and_not_a_guess() {
    let temp = TempDir::new("model-fit");
    let (plane, _supervisor) = plane_over(&temp, WEIGHTS_MIB);
    for row in rows(&plane) {
        assert_eq!(row["fit"]["verdict"], "unknown", "{row}");
    }
    let machine = machine(&plane);
    assert!(machine["gpu_total_mib"].is_null(), "{machine}");
    assert!(machine["gpu_budget_mib"].is_null(), "{machine}");
    assert!(machine["gpu_held_by_model_mib"].is_null(), "{machine}");
}

#[test]
fn the_dashboard_model_list_carries_the_same_verdicts() {
    let temp = TempDir::new("model-fit");
    let (plane, supervisor) = plane_over(&temp, WEIGHTS_MIB);
    observe(&plane, &supervisor, Some(12_000));
    let (code, body) = plane.read("/dashboard").expect("the route exists");
    assert_eq!(code, 200, "{body}");
    let document: Value = serde_json::from_str(&body).expect("the dashboard answers JSON");
    let rows = document["models"]["models"]
        .as_array()
        .expect("the dashboard lists the models")
        .clone();
    assert_eq!(row(&rows, "ninfer-test")["fit"]["verdict"], "gpu");
    assert_eq!(row(&rows, "llama-test")["fit"]["verdict"], "system_memory");
}

#[test]
fn the_cached_list_judges_nothing_and_the_plane_judges_every_row_of_the_same_board() {
    // The list's bytes are the supervisor's cache and read no card; the plane judges them.
    let temp = TempDir::new("model-fit");
    let (plane, supervisor) = plane_over(&temp, WEIGHTS_MIB);
    let before = plane.read("/models").unwrap().1;
    let cached = serde_json::from_str::<Value>(&supervisor.lock_recover().models_json())
        .expect("the cached list reads");
    observe(&plane, &supervisor, Some(4_096));
    let after = plane.read("/models").unwrap().1;
    assert_ne!(
        before, after,
        "the board changed, and the rows' fit with it"
    );
    assert_eq!(
        cached["models"][0]["fit"],
        Value::Null,
        "the supervisor's cached list reads no card and judges nothing"
    );
    assert_eq!(cached["fit_machine"], Value::Null);
    assert!(
        rows(&plane).iter().all(|row| row["fit"].is_object()),
        "every served row carries a verdict"
    );
}

#[test]
fn a_verdict_that_changes_moves_the_revision_a_held_list_is_compared_with() {
    // The desktop poller always names the revision of the list it holds, and puts that list back
    // when the dashboard answers `unchanged`. The cached list holds no verdict, so its own
    // revision never moves with one: the revision the plane serves has to.
    let temp = TempDir::new("model-fit");
    let (plane, supervisor) = plane_over(&temp, WEIGHTS_MIB);
    observe(&plane, &supervisor, Some(12_000));
    let held = dashboard_holding(&plane, &json!(0))["models_revision"].clone();
    let before = dashboard_holding(&plane, &held);
    assert_eq!(
        before["models"],
        json!({"unchanged": true}),
        "the list held is the list served"
    );
    assert_eq!(
        row(&rows(&plane), "ninfer-test")["fit"]["verdict"],
        "gpu",
        "with the holding counted free the row fits"
    );

    // The same verdicts on another card reading: the machine's figures move, the list is held.
    observe(&plane, &supervisor, Some(11_000));
    let same = dashboard_holding(&plane, &held);
    assert_eq!(same["models"], json!({"unchanged": true}));
    assert_eq!(same["models_revision"], held);

    // A board that flips one verdict: no holding listed, so the 30612 MiB the row needs are past
    // the 30317 that are free. The held revision must no longer say `unchanged`.
    observe(&plane, &supervisor, None);
    let flipped = dashboard_holding(&plane, &held);
    assert_ne!(flipped["models_revision"], held);
    let served = flipped["models"]["models"]
        .as_array()
        .unwrap_or_else(|| panic!("the list is served whole: {}", flipped["models"]))
        .clone();
    assert_eq!(
        row(&served, "ninfer-test")["fit"]["verdict"],
        "does_not_fit"
    );

    // A client that names the new revision holds the new list.
    let now = flipped["models_revision"].clone();
    assert_eq!(
        dashboard_holding(&plane, &now)["models"],
        json!({"unchanged": true})
    );
}

#[test]
fn the_revision_does_not_move_while_no_verdict_does() {
    let temp = TempDir::new("model-fit");
    let (plane, supervisor) = plane_over(&temp, WEIGHTS_MIB);
    observe(&plane, &supervisor, Some(12_000));
    let held = dashboard_holding(&plane, &json!(0))["models_revision"].clone();
    for _ in 0..3 {
        observe(&plane, &supervisor, Some(12_000));
        plane.publish(&supervisor);
        observe(&plane, &supervisor, Some(12_000));
        assert_eq!(
            dashboard_holding(&plane, &held)["models"],
            json!({"unchanged": true}),
            "the same verdicts, the same revision"
        );
    }
}

#[test]
fn a_running_model_whose_holding_the_host_did_not_report_holds_at_most_the_cards_use() {
    // The board names the model's process and lists no memory for it, as every Windows board
    // does (`nvidia-smi` under WDDM): the model holds at most what the card has in use less the
    // screen reserve the other programs are counted with, so a restart has the card less that
    // reserve (32607 - 2037), and every row is judged against that.
    let temp = TempDir::new("model-fit");
    let (plane, supervisor) = plane_over(&temp, WEIGHTS_MIB);
    observe_board(
        &plane,
        &supervisor,
        gpu_samples::board_with_unlisted_holding(),
    );
    let served = rows(&plane);
    assert_eq!(
        row(&served, "ninfer-test")["fit"]["verdict"],
        "does_not_fit",
        "30612 MiB are past the 30570 the card has once the running model gives its part back"
    );
    let machine = machine(&plane);
    assert_eq!(machine["gpu_total_mib"], 32_607);
    assert_eq!(machine["gpu_budget_mib"], 30_570, "{machine}");
    assert!(
        machine["gpu_held_by_model_mib"].is_null(),
        "the bound is not the model's own figure: {machine}"
    );
    assert_eq!(
        row(&served, "llama-test")["fit"]["verdict"],
        "system_memory"
    );
}

#[test]
fn a_model_that_runs_leaves_the_other_rows_judged_against_its_holding() {
    // The rail's rule for every row of the list, not only the running one (T-09E): one board
    // sample, one budget, and the model that runs gives its memory back to a restart of any row.
    // The list states that budget once.
    let temp = TempDir::new("model-fit");
    let (plane, supervisor) = plane_over(&temp, WEIGHTS_MIB);
    observe(&plane, &supervisor, Some(1_000));
    let served = rows(&plane);
    let budget = machine(&plane)["gpu_budget_mib"]
        .as_u64()
        .expect("the budget is a figure");
    assert_eq!(
        budget,
        30_317 + 1_000,
        "free plus the holding, under the card"
    );
    assert_eq!(
        row(&served, "ninfer-test")["fit"]["verdict"],
        "gpu",
        "the one budget judged every row"
    );

    // A holding that, added to the free figure, is more than the card: the budget is the card.
    observe(&plane, &supervisor, Some(12_000));
    assert_eq!(
        machine(&plane)["gpu_budget_mib"].as_u64(),
        Some(32_607),
        "free plus the holding, capped at the whole card"
    );
}

#[test]
fn the_dashboard_serves_the_card_beside_the_gpu_part_and_not_only_inside_the_list() {
    // T-09G2: a poller that holds the list reads the card of the poll, not the card of the poll
    // that last changed the list. The same object stands in `GET /models`.
    let temp = TempDir::new("model-fit");
    let (plane, supervisor) = plane_over(&temp, WEIGHTS_MIB);
    observe(&plane, &supervisor, Some(12_000));
    let whole = dashboard_holding(&plane, &json!(0));
    assert_eq!(whole["fit_machine"], machine(&plane));
    assert_eq!(whole["fit_machine"]["gpu_total_mib"], 32_607);
    assert_eq!(whole["fit_machine"]["gpu_budget_mib"], 32_607);
    assert_eq!(whole["fit_machine"]["gpu_held_by_model_mib"], 12_000);
    let keys: Vec<&String> = whole.as_object().expect("a document").keys().collect();
    let gpu = keys.iter().position(|key| *key == "gpu").expect("gpu");
    assert_eq!(
        keys[gpu + 1],
        "fit_machine",
        "the card stands right beside the board it was read from"
    );
}

#[test]
fn the_card_moves_with_every_poll_while_the_list_answers_unchanged() {
    // The list is held (its revision is the one served), and the card is another one: the answer
    // says `unchanged` for the list and the new figures for the card.
    let temp = TempDir::new("model-fit");
    let (plane, supervisor) = plane_over(&temp, WEIGHTS_MIB);
    observe(&plane, &supervisor, Some(1_000));
    let held = dashboard_holding(&plane, &json!(0))["models_revision"].clone();
    let first = dashboard_holding(&plane, &held);
    assert_eq!(first["models"], json!({"unchanged": true}));
    assert_eq!(first["fit_machine"]["gpu_budget_mib"], 30_317 + 1_000);

    // Another holding, the same verdicts: the budget moves, the list is still the one held.
    observe(&plane, &supervisor, Some(2_000));
    let second = dashboard_holding(&plane, &held);
    assert_eq!(second["models"], json!({"unchanged": true}));
    assert_eq!(second["models_revision"], held);
    assert_eq!(second["fit_machine"]["gpu_budget_mib"], 30_317 + 2_000);
    assert_eq!(second["fit_machine"]["gpu_held_by_model_mib"], 2_000);
    assert_eq!(
        second["gpu"]["memory_total_mib"], second["fit_machine"]["gpu_total_mib"],
        "the card and the board are one reading"
    );
}

#[test]
fn a_daemon_that_has_not_read_the_card_serves_the_dashboard_card_with_no_figure() {
    let temp = TempDir::new("model-fit");
    let (plane, _supervisor) = plane_over(&temp, WEIGHTS_MIB);
    let whole = dashboard_holding(&plane, &json!(0));
    assert_eq!(
        whole["fit_machine"],
        json!({"gpu_budget_mib": null, "gpu_total_mib": null, "gpu_held_by_model_mib": null}),
        "an object with no figure, never a zero"
    );
}
