//! The pure pieces the function-limit refactor pulled out of the control plane: the field
//! selection of a read, the slots read of an observation, and staging a parsed configuration.
use super::observation::read_slots;
use super::snapshot::{DASHBOARD_FIELDS, held_models_revision, select_dashboard_fields};
use super::*;
use crate::protocol::models::{ModelRowDto, ModelsDto};
use crate::protocol::status::StatusDto;
use crate::testkit::TempDir;

/// A published snapshot of one process, with a model list of one row.
fn published() -> PublishedSnapshot {
    PublishedSnapshot {
        status: StatusDto {
            pid: Some(1),
            ..StatusDto::default()
        },
        models: ModelsDto {
            models: vec![ModelRowDto {
                key: "a".into(),
                ..ModelRowDto::default()
            }],
            ..ModelsDto::default()
        },
        models_revision: 3,
        generation: Some(1),
        revision: 2,
        sampled_at_ms: 9,
        ..PublishedSnapshot::empty()
    }
}

#[test]
fn held_models_revision_is_read_from_the_query() {
    assert_eq!(held_models_revision("models_rev=7"), Some(7));
    assert_eq!(held_models_revision("a=1&models_rev=7&b=2"), Some(7));
    assert_eq!(held_models_revision("models_rev=seven"), None);
    assert_eq!(held_models_revision("other=1"), None);
    assert_eq!(held_models_revision(""), None);
}

#[test]
fn serve_selects_dashboard_fields_and_skips_a_model_list_the_client_holds() {
    let published = published();
    let status = to_value(&published.status);

    let served = select_dashboard_fields(&published, "/status", "models_rev=3");
    assert_eq!(served, json!({"status": status}));

    let full = select_dashboard_fields(&published, "/dashboard", "");
    assert_eq!(full["models"], to_value(&published.models));
    assert!(
        full.get("stats").is_none(),
        "stats is not a dashboard field"
    );
    assert_eq!(full.as_object().unwrap().len(), DASHBOARD_FIELDS.len());

    let held = select_dashboard_fields(&published, "/dashboard", "models_rev=3");
    assert_eq!(held["models"], json!({"unchanged": true}));
    assert_eq!(held["status"], full["status"]);

    let stale = select_dashboard_fields(&published, "/dashboard", "models_rev=2");
    assert_eq!(stale["models"], full["models"]);
}

#[test]
fn only_the_dashboard_route_looks_at_the_models_revision() {
    // `/status` never carries the model list, whatever the query says.
    let status = select_dashboard_fields(&published(), "/status", "models_rev=3");
    assert!(status.get("models").is_none());
}

#[test]
fn published_fields_name_the_read_only_routes() {
    assert_eq!(published_field("/models"), Some("models"));
    assert_eq!(published_field("/context-probe"), Some("context_probe"));
    assert_eq!(published_field("/telemetry"), Some("telemetry"));
    assert_eq!(published_field("/dashboard"), None);
    assert_eq!(published_field("/unknown"), None);
}

#[test]
fn observation_reads_slots_only_from_a_running_backend_with_an_endpoint() {
    let body = |_: Port, _: &'static str| Ok(r#"[{"id":0}]"#.to_string());

    let (slots, error) = read_slots(Some(Port::from(8080)), Some("/slots"), body);
    assert_eq!((slots, error), (json!([{"id": 0}]), None));

    let (slots, error) = read_slots(None, Some("/slots"), body);
    assert_eq!(
        (slots, error.as_deref()),
        (json!([]), Some("model is not running"))
    );

    // A backend without a slots endpoint has nothing to read and nothing to report.
    let (slots, error) = read_slots(Some(Port::from(8080)), None, body);
    assert_eq!((slots, error), (json!([]), None));
    let (slots, error) = read_slots(None, None, body);
    assert_eq!((slots, error), (json!([]), None));

    let (slots, error) = read_slots(Some(Port::from(8080)), Some("/slots"), |_, _| {
        Err(HttpError::Connect("refused".into()))
    });
    assert_eq!(slots, json!([]));
    assert!(error.unwrap().contains("refused"));

    // A body that is not JSON is an empty list, not an error.
    let (slots, error) = read_slots(Some(Port::from(8080)), Some("/slots"), |_, _| {
        Ok("not json".to_string())
    });
    assert_eq!((slots, error), (json!([]), None));
}

#[test]
fn a_parsed_configuration_waits_and_a_failed_one_clears_what_waited() {
    let temp = TempDir::new("control-plane-stage");
    let config = crate::config::parse_config(include_str!("../../tests/fixtures/catalog.toml"))
        .expect("the fixture catalog parses");
    let failure = Config::load(&temp.join("absent.toml")).expect_err("no such file");

    let mut state = Configuration {
        error: Some("an earlier failure".into()),
        ..Configuration::default()
    };
    state.stage(Ok(config));
    assert!(state.pending.is_some());
    assert_eq!(state.error, None);

    state.stage(Err(failure));
    assert!(
        state.pending.is_none(),
        "a failed parse drops the waiting config"
    );
    assert!(state.error.is_some());
}
