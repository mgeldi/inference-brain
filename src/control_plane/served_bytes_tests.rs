//! The exact text a client receives for the bodies this plane assembles from the snapshot's
//! parts: `/status`, `/dashboard` and the `/runtime` whose slots the observer patched in.
//!
//! The golden files compare parsed documents, so they cannot see the order the keys are served
//! in; with `preserve_order` that order is part of the bytes, and it is the order the old
//! snapshot of one `Value` wrote. These tests compare the served string with the string of one
//! fixture state: an idle daemon of the fixture catalog, with no model started, no refresher, no
//! worker and no host meter, so every byte belongs to the fixture.
//!
//! Four numbers are a clock of the run, and the [`pinned`] helper replaces them with `0` — the
//! idle span the hibernation state measured (`idle_ms`), the sample's moment (`sampled_at_ms`)
//! and the model list's revision (`models_revision`, a moment too). The id of a speed profile
//! hashes the size and the modification time of the backend program (`/bin/true` here), so it
//! belongs to the machine: [`pinned`] checks that it is 128 bits of hex and replaces it with
//! `<id>`, as the protocol goldens do. Every other value, `null` and the key order stand in the
//! text as the fixture writes them.

use super::snapshot::DASHBOARD_FIELDS;
use super::*;

/// An idle daemon's plane: the fixture catalog, no model started, no worker, no refresher and no
/// host meter, so every byte it serves belongs to the fixture.
fn idle_plane() -> Arc<ControlPlane> {
    let config = crate::config::parse_config(include_str!("../../tests/fixtures/catalog.toml"))
        .expect("the fixture catalog parses");
    let supervisor = Arc::new(Mutex::new(Supervisor::new(config, None)));
    // The machine's memory of the `host` part is the system's own reading, and this test pins the
    // served bytes: the fixture plane states no memory, which is the absent pair of keys its text
    // has always carried.
    let (plane, _receiver) = ControlPlane::build(
        &supervisor,
        None,
        Arc::new(AtomicBool::new(false)),
        None,
        super::host_memory_tests::fixed(None, None),
    );
    plane.publish(&supervisor);
    plane
}

/// The text `path` serves, as the client gets it.
fn served(plane: &ControlPlane, path: &str) -> String {
    let (code, body) = plane.read(path).expect("the route exists");
    assert_eq!(code, 200, "{path}");
    body
}

/// `text` with the clock of this run set to `0` wherever it stands, so the body can be compared
/// as text. The keys are named in the module header; one that is not a whole number fails here,
/// and a body that stops carrying one of them shows in the text it is compared with.
fn pinned(text: &str, clocks: &[&str]) -> String {
    let mut document: Value = serde_json::from_str(text).expect("a route serves JSON");
    zero_clocks(&mut document, clocks);
    blank_profile_ids(&mut document);
    document.to_string()
}

/// The `id` of every profile reference (the object with a `label` and a `source`) of `value`,
/// replaced by `<id>` once it is known to be 32 hex digits.
fn blank_profile_ids(value: &mut Value) {
    match value {
        Value::Object(fields) => {
            if fields.contains_key("label") && fields.contains_key("source") {
                let id = fields.get("id").and_then(Value::as_str).unwrap_or_default();
                assert!(
                    id.len() == 32 && id.bytes().all(|byte| byte.is_ascii_hexdigit()),
                    "a profile id is 32 hex digits: {id:?}"
                );
                fields.insert("id".to_owned(), json!("<id>"));
            }
            fields.values_mut().for_each(blank_profile_ids);
        }
        Value::Array(items) => items.iter_mut().for_each(blank_profile_ids),
        _ => {}
    }
}

/// The numbers named by `clocks`, in every object of `value`.
fn zero_clocks(value: &mut Value, clocks: &[&str]) {
    if let Value::Object(fields) = value {
        for (key, child) in fields.iter_mut() {
            if clocks.contains(&key.as_str()) {
                assert!(child.is_u64(), "`{key}` must be a whole number: {child}");
                *child = json!(0);
            }
            zero_clocks(child, clocks);
        }
    }
    if let Value::Array(items) = value {
        for item in items {
            zero_clocks(item, clocks);
        }
    }
}

/// The last three keys of the JSON object `body`, in order.
fn last_three_keys(body: &str) -> Vec<String> {
    serde_json::from_str::<Value>(body)
        .expect("the body is JSON")
        .as_object()
        .expect("the body is an object")
        .keys()
        .rev()
        .take(3)
        .rev()
        .map(String::to_owned)
        .collect()
}

/// The text of `/status` of the fixture daemon: the published status, and the three parts a read
/// adds, in the order the status type writes them.
const STATUS_TEXT: &str = r#"{"state":"stopped","model":null,"preset":null,"port":null,"backend_port":null,"hibernation":{"policy":{"enabled":false,"idle_minutes":10,"max_contexts":4,"max_cache_bytes":68719476736,"unsupported_backend":"unload"},"state":"stopped","remembered_model":null,"public_port":null,"restore_mode":"none","queued_requests":0,"running_requests":0,"admitted_requests":0,"idle_ms":0,"cache_usage":{"contexts":0,"bytes":0},"blocked_reason":null},"backend":null,"pid":null,"pid_start_time":null,"process_generation":null,"approval":{"state":"disabled","model":null,"port":null,"backend":null,"pid":null,"startup":null},"fallback_model":"llama-test","recovery":null,"lease":{"holders":[],"resume":null},"last_event":"initialized","log_dir":null,"last_crash_log_dir":null,"startup":null,"request_telemetry":{"model":null,"source":null,"gap":null,"gateway":{"started":0,"finished":0,"failed":0,"in_flight":0,"usage_answers":0,"prompt_tokens":0,"completion_tokens":0,"started_1m":0,"started_10m":0,"started_1h":0}},"configuration":{"generation":1,"last_error":null,"pending":false,"catalog_path":null,"local_config_path":null,"user_catalog_path":null},"transition":{"generation":0,"phase":"stopping","requested_model":null,"active_model":null,"error":null,"state":"running","action":null},"degraded":null}"#;

/// The text of `/dashboard` of the fixture daemon: the fields of `DASHBOARD_FIELDS`, then the
/// configuration and the transition; its `status` carries the same three as `/status` does.
const DASHBOARD_TEXT: &str = r#"{"status":{"state":"stopped","model":null,"preset":null,"port":null,"backend_port":null,"hibernation":{"policy":{"enabled":false,"idle_minutes":10,"max_contexts":4,"max_cache_bytes":68719476736,"unsupported_backend":"unload"},"state":"stopped","remembered_model":null,"public_port":null,"restore_mode":"none","queued_requests":0,"running_requests":0,"admitted_requests":0,"idle_ms":0,"cache_usage":{"contexts":0,"bytes":0},"blocked_reason":null},"backend":null,"pid":null,"pid_start_time":null,"process_generation":null,"approval":{"state":"disabled","model":null,"port":null,"backend":null,"pid":null,"startup":null},"fallback_model":"llama-test","recovery":null,"lease":{"holders":[],"resume":null},"last_event":"initialized","log_dir":null,"last_crash_log_dir":null,"startup":null,"request_telemetry":{"model":null,"source":null,"gap":null,"gateway":{"started":0,"finished":0,"failed":0,"in_flight":0,"usage_answers":0,"prompt_tokens":0,"completion_tokens":0,"started_1m":0,"started_10m":0,"started_1h":0}},"configuration":{"generation":1,"last_error":null,"pending":false,"catalog_path":null,"local_config_path":null,"user_catalog_path":null},"transition":{"generation":0,"phase":"stopping","requested_model":null,"active_model":null,"error":null,"state":"running","action":null},"degraded":null},"models":{"default_model":"llama-test","history_persistence":{"status":"memory-only","path":null,"last_saved_ms":null,"dirty":false,"error":null},"models":[{"key":"llama-test","display_name":"llama-test","file":"test.gguf","model_ref":null,"alias":"llama-test","purpose":"test","context":153600,"parallel_slots":null,"slot_context":null,"effective_slots":4,"slot_policy":"shared_pool","quant":"Q4","kv":"K=q8_0,V=q8_0","backend":"llama-cpp","backend_kind":"llama-cpp","engine_family":"llama-cpp","backend_runtime":"llama-cpp","backend_program":"/bin/true","prompt_cache_enabled":true,"hint":"Synthetic fixture","traits":[],"capabilities":[],"vision":false,"routing_status":"manual","preferred_roles":[],"task_horizons":[],"architecture":"","active_parameters_b":null,"speed_tier":"unknown","availability":"missing","available":false,"artifact_available":false,"backend_executable":true,"local_path":"/tmp/inference-test-models/test.gguf","artifact_bytes":null,"offloads_weights":false,"vram_estimate_mib":null,"fit":{"verdict":"unknown","split":null},"runtime_mode_profile":"qwen38","performance_history":{"model":"llama-test","status":"unmeasured","profile":{"id":"<id>","label":"llama-cpp · ctx 153600 · K q8_0 · V q8_0","source":"configured-default"},"history":null,"peak_vram_mib":null,"electricity":null,"other_profiles":0,"error":null}},{"key":"ninfer-test","display_name":"ninfer-test","file":"test.ninfer","model_ref":null,"alias":"ninfer-test","purpose":"test","context":4096,"parallel_slots":null,"slot_context":null,"effective_slots":1,"slot_policy":"shared_pool","quant":"NVFP4","kv":"FP8","backend":"ninfer","backend_kind":"ninfer","engine_family":"ninfer","backend_runtime":"ninfer","backend_program":"/bin/true","prompt_cache_enabled":false,"hint":"Synthetic fixture","traits":[],"capabilities":[],"vision":false,"routing_status":"manual","preferred_roles":[],"task_horizons":[],"architecture":"","active_parameters_b":null,"speed_tier":"unknown","availability":"missing","available":false,"artifact_available":false,"backend_executable":true,"local_path":"/tmp/inference-test-models/test.ninfer","artifact_bytes":null,"offloads_weights":false,"vram_estimate_mib":null,"fit":{"verdict":"unknown","split":null},"runtime_mode_profile":null,"performance_history":{"model":"ninfer-test","status":"unmeasured","profile":{"id":"<id>","label":"ninfer · ctx 4096","source":"configured-default"},"history":null,"peak_vram_mib":null,"electricity":null,"other_profiles":0,"error":null}},{"key":"vllm-test","display_name":"vllm-test","file":"unused.gguf","model_ref":"example/model","alias":"vllm-test","purpose":"test","context":4096,"parallel_slots":null,"slot_context":null,"effective_slots":null,"slot_policy":null,"quant":"Q4","kv":"auto","backend":"vllm","backend_kind":"vllm","engine_family":"vllm","backend_runtime":"vllm","backend_program":"/bin/true","prompt_cache_enabled":false,"hint":"Synthetic fixture","traits":[],"capabilities":[],"vision":null,"routing_status":"manual","preferred_roles":[],"task_horizons":[],"architecture":"","active_parameters_b":null,"speed_tier":"unknown","availability":"remote","available":true,"artifact_available":true,"backend_executable":true,"local_path":null,"artifact_bytes":null,"offloads_weights":false,"vram_estimate_mib":null,"fit":{"verdict":"unknown","split":null},"runtime_mode_profile":null,"performance_history":{"model":"vllm-test","status":"unavailable","profile":{"id":"<id>","label":"vllm · ctx 4096","source":"configured-default"},"history":null,"peak_vram_mib":null,"electricity":null,"other_profiles":0,"error":{"code":"telemetry_unsupported_backend","message":"This backend does not expose supported speed measurements."}}},{"key":"freetoken-test","display_name":"freetoken-test","file":"test.ftw","model_ref":null,"alias":"freetoken-test","purpose":"test","context":4096,"parallel_slots":null,"slot_context":null,"effective_slots":4,"slot_policy":null,"quant":"NVFP4","kv":"native","backend":"freetoken","backend_kind":"freetoken","engine_family":"freetoken","backend_runtime":"freetoken","backend_program":"/bin/true","prompt_cache_enabled":false,"hint":"Synthetic fixture","traits":[],"capabilities":[],"vision":null,"routing_status":"manual","preferred_roles":[],"task_horizons":[],"architecture":"","active_parameters_b":null,"speed_tier":"unknown","availability":"missing","available":false,"artifact_available":false,"backend_executable":true,"local_path":"/tmp/inference-test-models/test.ftw","artifact_bytes":null,"offloads_weights":false,"vram_estimate_mib":null,"fit":{"verdict":"unknown","split":null},"runtime_mode_profile":null,"performance_history":{"model":"freetoken-test","status":"unmeasured","profile":{"id":"<id>","label":"freetoken · ctx 4096","source":"configured-default"},"history":null,"peak_vram_mib":null,"electricity":null,"other_profiles":0,"error":null}}],"roles":{},"fit_machine":{"gpu_budget_mib":null,"gpu_total_mib":null,"gpu_held_by_model_mib":null}},"models_revision":0,"runtime":{"primary":{"state":"stopped","model":null,"preset":null,"mode":null,"backend":null,"pid":null,"port":null,"program":null,"args":[],"launch_params":{}},"approval":{"state":"stopped","model":null,"preset":"balanced","mode":null,"backend":null,"pid":null,"port":8091,"program":null,"args":[],"launch_params":{}},"slots":[],"slots_error":null},"events":{"events":[]},"telemetry":{"available":false,"stale":false,"source":"stopped","model":null,"pid":null,"lifecycle_generation":null,"uptime_ms":null,"current":{"phase":null,"processing_requests":null,"queued_requests":null,"prompt_tps":null,"decode_tps":null},"totals":{"evaluated_prompt_tokens":null,"cached_prompt_tokens":null,"generated_tokens":null,"decode_work_tokens":null,"prompt_seconds":null,"decode_seconds":null,"context_peak_tokens":null,"drafted_tokens":null,"accepted_draft_tokens":null,"draft_backend":null},"averages":{"prompt_tps":null,"decode_tps":null,"cache_reuse_ratio":null,"mtp_acceptance_ratio":null},"error":{"code":"model_not_running","message":"model is not running"}},"gpu":{"available":false,"error":"GPU observation pending"},"fit_machine":{"gpu_budget_mib":null,"gpu_total_mib":null,"gpu_held_by_model_mib":null},"host":{},"energy":{"tariff":null,"sources":{"cpu":null,"gpu":null},"persistence":{"status":"memory_only","error":null},"recorded_since_ms":null},"context_probe":{"active":null,"last_estimate":null,"last_result":null,"output_root":""},"generation":null,"revision":0,"sampled_at_ms":0,"configuration":{"generation":1,"last_error":null,"pending":false,"catalog_path":null,"local_config_path":null,"user_catalog_path":null},"transition":{"generation":0,"phase":"stopping","requested_model":null,"active_model":null,"error":null,"state":"running","action":null}}"#;

#[test]
fn status_is_served_as_the_pinned_text_of_the_fixture_state() {
    let plane = idle_plane();
    let body = served(&plane, "/status");
    assert_eq!(
        pinned(&body, &["idle_ms"]),
        STATUS_TEXT,
        "every key, its order, `null` against absent and the spelling of every number"
    );
    // The three parts a read adds stand last, where the status type's fields stand: `/status` has
    // always served `configuration`, `transition` and `degraded`, after `startup`.
    let keys = last_three_keys(&body);
    assert_eq!(keys, ["configuration", "transition", "degraded"]);
}

#[test]
fn dashboard_is_served_as_the_pinned_text_of_the_fixture_state() {
    let plane = idle_plane();
    let body = served(&plane, "/dashboard");
    assert_eq!(
        pinned(&body, &["idle_ms", "sampled_at_ms", "models_revision"]),
        DASHBOARD_TEXT,
        "every key, its order, `null` against absent and the spelling of every number"
    );

    let document: Value = serde_json::from_str(&body).expect("the body is JSON");
    let fields = document.as_object().expect("the body is an object");
    // (a) the `status` part carries the three a read adds, last, as `/status` does.
    let status = fields["status"]
        .as_object()
        .expect("the dashboard carries the status");
    let status_keys: Vec<&str> = status
        .keys()
        .rev()
        .take(3)
        .rev()
        .map(String::as_str)
        .collect();
    assert_eq!(
        status_keys,
        ["configuration", "transition", "degraded"],
        "the dashboard's status is the whole `/status` body, keys included"
    );
    // (b) the top level is `DASHBOARD_FIELDS`, then the configuration and the transition.
    let keys: Vec<&str> = fields.keys().map(String::as_str).collect();
    let mut expected: Vec<&str> = DASHBOARD_FIELDS.to_vec();
    expected.extend(["configuration", "transition"]);
    assert_eq!(
        keys, expected,
        "the fields a dashboard client reads, in order"
    );
    // The `status` part has exactly the keys `/status` serves, in the same order.
    let status_body = served(&plane, "/status");
    let served_status: Value = serde_json::from_str(&status_body).expect("the body is JSON");
    let served_keys: Vec<&str> = served_status
        .as_object()
        .expect("the body is an object")
        .keys()
        .map(String::as_str)
        .collect();
    let dashboard_status: Vec<&str> = status.keys().map(String::as_str).collect();
    assert_eq!(
        dashboard_status[..served_keys.len() - 3],
        served_keys[..served_keys.len() - 3],
        "the published parts, in the order the status type declares them"
    );
}

#[test]
fn runtime_is_served_with_the_slots_the_observer_read_last_in_the_order_of_its_type() {
    let plane = idle_plane();
    {
        let mut published = plane.published.write_recover();
        published.runtime.slots = json!([{"id": 0, "is_processing": false, "n_decoded": 7}]);
        published.runtime.slots_error = Some("slots proxy: timed out".to_owned());
    }
    assert_eq!(
        served(&plane, "/runtime"),
        r#"{"primary":{"state":"stopped","model":null,"preset":null,"mode":null,"backend":null,"pid":null,"port":null,"program":null,"args":[],"launch_params":{}},"approval":{"state":"stopped","model":null,"preset":"balanced","mode":null,"backend":null,"pid":null,"port":8091,"program":null,"args":[],"launch_params":{}},"slots":[{"id":0,"is_processing":false,"n_decoded":7}],"slots_error":"slots proxy: timed out"}"#,
        "`primary`, `approval`, `slots`, `slots_error`: the order `RuntimeDto` declares"
    );
}
