//! `GET /gpu` is typed: the text `GpuDto` serializes to equals, byte for byte, what the `json!`
//! builders it replaced wrote. The oracle below is those builders, kept as they were.
use super::*;
use serde_json::{Value, json};

/// The board document as `json!` wrote it before `GpuDto`.
fn old_sample_json(
    sample: &GpuSample,
    model_pid: Option<Pid>,
    approval_pid: Option<Pid>,
    cached: bool,
    mapping: Option<ModelMappingMib>,
) -> String {
    let gpu = &sample.gpu;
    let apps = &sample.apps;

    let mut json = json!({
        "available": true,
        "cached": cached,
        "index": gpu.index,
        "name": gpu.name,
        "gpu_utilization_pct": gpu.gpu_utilization_pct,
        "memory_utilization_pct": gpu.memory_utilization_pct,
        "memory_total_mib": gpu.memory_total_mib,
        "memory_used_mib": gpu.memory_used_mib,
        "memory_free_mib": gpu.memory_free_mib,
        "temperature_c": gpu.temperature_c,
        "power_draw_w": gpu.power_draw_w,
        "power_limit_w": gpu.power_limit_w,
        "model_pid": model_pid,
        "model_memory_mib": memory_for_pid(apps, model_pid),
        // Task UI7: the shape grew this key beside the device memory. The oracle is the old
        // builder plus every key the document has gained since, so a new one is added here whole.
        "model_rss_mib": model_rss_mib(model_pid),
        // Task AA4: the two figures of the model's mapped files, read of the kernel's `smaps`.
        "model_mapped_mib": mapping.map(|read| read.mapped),
        "model_disk_only_mib": mapping.map(|read| read.disk_only),
        "approval_pid": approval_pid,
        "approval_memory_mib": memory_for_pid(apps, approval_pid),
    });
    let mut put = |key: &str, value: Option<Value>| {
        if let (Some(object), Some(value)) = (json.as_object_mut(), value) {
            object.insert(key.to_string(), value);
        }
    };
    put("graphics_clock_mhz", gpu.graphics_clock_mhz.map(Into::into));
    put("memory_clock_mhz", gpu.memory_clock_mhz.map(Into::into));
    put(
        "throttle",
        gpu.throttle_mask
            .map(|mask| nvml::throttle_reasons(mask).into()),
    );
    put("energy_mj", gpu.energy_mj.map(Into::into));
    put(
        "processes",
        (sample.source == SampleSource::Nvml).then(|| old_processes_json(apps, model_pid)),
    );
    json.to_string()
}

fn old_processes_json(rows: &[ProcessRow], model_pid: Option<Pid>) -> Value {
    let mut rows: Vec<&ProcessRow> = rows.iter().collect();
    rows.sort_by_key(|row| (std::cmp::Reverse(row.used_memory_mib), row.pid));
    rows.into_iter()
        .map(|row| {
            json!({
                "pid": row.pid,
                "name": process_name(row.pid),
                "used_mib": row.used_memory_mib,
                "is_model": model_pid.is_some_and(|group| in_model_family(row.pid, group)),
            })
        })
        .collect()
}

/// The document of a board that cannot be read, as `json!` wrote it.
fn old_unavailable_json(error: &str) -> String {
    json!({
        "available": false,
        "cached": false,
        "error": error,
    })
    .to_string()
}

fn board() -> GpuRow {
    GpuRow {
        index: 1,
        name: "Synthetic Board \"A\"".into(),
        gpu_utilization_pct: 97,
        memory_utilization_pct: 60,
        memory_total_mib: 32607,
        memory_used_mib: 29725,
        memory_free_mib: 2882,
        temperature_c: 61,
        power_draw_w: 478.2,
        power_limit_w: 480.0,
        graphics_clock_mhz: Some(2512),
        memory_clock_mhz: Some(16801),
        throttle_mask: Some(0x4),
        energy_mj: Some(123_456_789),
    }
}

fn rows() -> Vec<ProcessRow> {
    vec![
        ProcessRow {
            pid: Pid::from(std::process::id()),
            used_memory_mib: 27900,
        },
        ProcessRow {
            pid: Pid::from(u32::MAX),
            used_memory_mib: 526,
        },
        ProcessRow {
            pid: Pid::from(u32::MAX - 1),
            used_memory_mib: 526,
        },
    ]
}

fn sample(source: SampleSource, gpu: GpuRow, apps: Vec<ProcessRow>) -> GpuSample {
    GpuSample { gpu, apps, source }
}

fn bare(mut gpu: GpuRow) -> GpuRow {
    gpu.graphics_clock_mhz = None;
    gpu.memory_clock_mhz = None;
    gpu.throttle_mask = None;
    gpu.energy_mj = None;
    gpu
}

fn me() -> Option<Pid> {
    Some(Pid::from(std::process::id()))
}

/// Both builders on one input, compared as text so that key order and number spelling count.
fn assert_same_text(
    sample: &GpuSample,
    model_pid: Option<Pid>,
    approval_pid: Option<Pid>,
    cached: bool,
    mapping: Option<ModelMappingMib>,
) {
    let old = old_sample_json(sample, model_pid, approval_pid, cached, mapping);
    let new = to_json(&sample_dto(
        sample,
        model_pid,
        approval_pid,
        cached,
        mapping,
    ));
    // `model_rss_mib` is read live from the test process for each builder; under a loaded run the
    // process can grow by a MiB between the two reads. The builders are what is compared, so the
    // live figure is made one before the text comparison (its key and its place still count).
    assert_eq!(same_rss(&new), same_rss(&old));
}

/// The text with every `"model_rss_mib":<n>` value replaced by one placeholder.
fn same_rss(text: &str) -> String {
    let key = "\"model_rss_mib\":";
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find(key) {
        let (head, tail) = rest.split_at(at + key.len());
        out.push_str(head);
        let digits = tail.bytes().take_while(u8::is_ascii_digit).count();
        out.push_str(if digits > 0 { "N" } else { "" });
        rest = &tail[digits..];
    }
    out.push_str(rest);
    out
}

#[test]
fn an_nvml_board_with_every_key_matches_the_old_text() {
    let nvml = sample(SampleSource::Nvml, board(), rows());
    assert_same_text(&nvml, me(), Some(Pid::from(u32::MAX)), false, None);
    assert_same_text(&nvml, me(), None, true, None);
    // The two figures of the mapped model files, when the kernel answered them.
    let read = Some(ModelMappingMib {
        mapped: 47_104,
        disk_only: 12_698,
    });
    assert_same_text(&nvml, me(), None, false, read);
}

#[test]
fn the_two_mapping_keys_stand_beside_the_resident_memory_and_before_the_sidecar() {
    let smi = sample(SampleSource::NvidiaSmi, bare(board()), rows());
    let text = to_json(&sample_dto(
        &smi,
        me(),
        None,
        false,
        Some(ModelMappingMib {
            mapped: 47_104,
            disk_only: 12_698,
        }),
    ));
    assert!(text.contains(r#""model_mapped_mib":47104"#), "{text}");
    assert!(text.contains(r#""model_disk_only_mib":12698"#), "{text}");
    let resident = text
        .find(r#""model_rss_mib":"#)
        .expect("the resident memory key is in the document");
    let mapped = text
        .find(r#""model_mapped_mib":"#)
        .expect("the mapped key is in the document");
    let disk = text
        .find(r#""model_disk_only_mib":"#)
        .expect("the disk key is in the document");
    let sidecar = text
        .find(r#""approval_pid":"#)
        .expect("the sidecar's key is in the document");
    assert!(
        resident < mapped && mapped < disk && disk < sidecar,
        "the key order of the document: {text}"
    );
}

#[test]
fn a_board_that_cannot_read_the_mappings_answers_both_keys_null() {
    let smi = sample(SampleSource::NvidiaSmi, bare(board()), rows());
    let text = to_json(&sample_dto(&smi, me(), None, false, None));
    assert!(text.contains(r#""model_mapped_mib":null"#), "{text}");
    assert!(text.contains(r#""model_disk_only_mib":null"#), "{text}");
}

#[test]
fn the_keys_an_nvidia_smi_board_lacks_are_absent_as_before() {
    let smi = sample(SampleSource::NvidiaSmi, bare(board()), rows());
    assert_same_text(&smi, me(), None, false, None);
    let text = to_json(&sample_dto(&smi, me(), None, false, None));
    for key in ["graphics_clock_mhz", "throttle", "energy_mj", "processes"] {
        assert!(!text.contains(key), "{key} in {text}");
    }
}

#[test]
fn each_optional_reading_is_absent_on_its_own_as_before() {
    let mut without_clocks = board();
    without_clocks.graphics_clock_mhz = None;
    without_clocks.memory_clock_mhz = None;
    let mut without_throttle = board();
    without_throttle.throttle_mask = None;
    let mut idle = board();
    idle.throttle_mask = Some(0);
    let mut without_energy = board();
    without_energy.energy_mj = None;
    for gpu in [without_clocks, without_throttle, idle, without_energy] {
        assert_same_text(
            &sample(SampleSource::Nvml, gpu, rows()),
            me(),
            None,
            false,
            None,
        );
    }
}

#[test]
fn an_nvml_board_without_processes_keeps_an_empty_list() {
    let nvml = sample(SampleSource::Nvml, board(), Vec::new());
    assert_same_text(&nvml, None, None, false, None);
    assert!(to_json(&sample_dto(&nvml, None, None, false, None)).ends_with(r#""processes":[]}"#));
}

#[test]
fn attribution_that_finds_no_rows_is_null_as_before() {
    let smi = sample(SampleSource::NvidiaSmi, bare(board()), Vec::new());
    assert_same_text(
        &smi,
        Some(Pid::from(u32::MAX)),
        Some(Pid::from(u32::MAX)),
        false,
        None,
    );
    let text = to_json(&sample_dto(
        &smi,
        Some(Pid::from(u32::MAX)),
        None,
        false,
        None,
    ));
    assert!(text.contains(r#""model_memory_mib":null"#), "{text}");
}

#[test]
fn a_reading_that_is_not_a_finite_number_is_null_as_before() {
    let mut gpu = board();
    gpu.power_draw_w = f64::NAN;
    gpu.power_limit_w = f64::INFINITY;
    assert_same_text(
        &sample(SampleSource::Nvml, gpu, rows()),
        me(),
        None,
        false,
        None,
    );
}

#[test]
fn an_unreadable_board_matches_the_old_text() {
    for error in [
        "nvidia-smi is not installed",
        "",
        "said \"no\"\nand left",
        "caf\u{e9} \u{1f}",
    ] {
        assert_eq!(
            to_json(&unavailable_dto(error)),
            old_unavailable_json(error),
            "{error:?}"
        );
    }
}

#[test]
fn the_snapshot_of_outputs_matches_the_old_text_in_both_outcomes() {
    let csv = "0, Synthetic Board, 25, 3, 32607, 2290, 30317, 40, 26.1, 480.00\n";
    let board = snapshot_json_from_outputs(None, None, Ok(csv.into()), Ok(String::new()));
    let parsed = sample_from_outputs(Ok(csv.into()), Ok(String::new())).unwrap();
    assert_eq!(board, old_sample_json(&parsed, None, None, false, None));
    let failed = snapshot_json_from_outputs(None, None, Err(GpuError::NoRows), Ok(String::new()));
    assert_eq!(failed, old_unavailable_json(&GpuError::NoRows.to_string()));
}

#[test]
fn a_mapping_reading_is_served_again_only_for_the_same_model_and_only_while_it_is_fresh() {
    let files = ModelFiles::of_artifact(std::path::Path::new("/models/aster/aster.gguf"))
        .expect("an artifact has a scope");
    let key = MappingKey {
        pid: Pid::from(4_242),
        files: files.clone(),
    };
    let figures = ModelMappingMib {
        mapped: 47_104,
        disk_only: 12_698,
    };
    let taken_at = Instant::now();
    let cached = Some(CachedMapping {
        taken_at,
        key: key.clone(),
        figures,
    });
    // The same model, asked at the moment of the reading and at the end of the budget.
    assert_eq!(fresh_mapping(&cached, &key, taken_at), Some(figures));
    let at_the_end = taken_at
        .checked_add(MAPPING_TTL)
        .expect("a moment after a reading");
    assert_eq!(fresh_mapping(&cached, &key, at_the_end), Some(figures));
    // Past it: the model's mapping is re-read, which is the point of the budget.
    let past = at_the_end
        .checked_add(Duration::from_secs(1))
        .expect("a moment after a reading");
    assert_eq!(fresh_mapping(&cached, &key, past), None);
    // Another model on the board, or the same one with other files: the reading is not its answer.
    let other_pid = MappingKey {
        pid: Pid::from(4_243),
        files,
    };
    assert_eq!(fresh_mapping(&cached, &other_pid, taken_at), None);
    let other_files = MappingKey {
        pid: key.pid,
        files: ModelFiles::of_artifact(std::path::Path::new("/models/borealis/borealis.gguf"))
            .expect("an artifact has a scope"),
    };
    assert_eq!(fresh_mapping(&cached, &other_files, taken_at), None);
    // Nothing cached yet, and a reading the kernel refused.
    assert_eq!(fresh_mapping(&None, &key, taken_at), None);
}
