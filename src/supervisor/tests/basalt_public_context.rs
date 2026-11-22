//! Basalt advertises one request's context under every name of its public model row.

use super::*;
use crate::protocol::routing::{PublicModelRow, RoutingView};
use crate::testkit::backend::config_with_fake_server_from;

const CATALOG: &str = concat!(
    include_str!("../../../examples/basalt.models.toml"),
    "\n[roles]\nreader = { model = \"qwen38-27b\" }\n"
);
const KEY: &str = "qwen38-27b";

fn supervisor(temp: &TempDir) -> Supervisor {
    let mut config = config_with_fake_server_from(temp, &ready_script(&temp.join("run")), CATALOG);
    config.settings.default_port = Port::from(unused_loopback_port());
    config.backends.get_mut("basalt").unwrap().program =
        temp.join("fake-llama/build/bin/llama-server");
    let model = config
        .models
        .iter_mut()
        .find(|model| model.key == KEY)
        .unwrap();
    model.context = 262_144;
    model.args = vec!["--parallel".into(), "2".into()];
    model.alias = "alias-27b".into();
    let supervisor = Supervisor::with_terminal_output(config, None, false);
    supervisor.fake().on_oom_score_adj(|_, _| Ok(()));
    supervisor
}

fn check_public(view: &RoutingView, expected: u32) {
    let meta = |row: PublicModelRow| (row.context_length, row.context_window, row.meta.n_ctx);
    for id in ["qwen38_27b", "reader"] {
        let listed = view
            .listed(None)
            .into_iter()
            .find(|entry| entry.id == id)
            .unwrap();
        assert_eq!(
            meta(PublicModelRow::listed_as(listed.model, id, view.created)),
            (expected, expected, expected)
        );
    }
    for id in [KEY, "alias-27b", "qwen38_27b", "reader"] {
        let doc = view.entry_named(id, None).unwrap().public(view.created);
        assert_eq!(meta(doc), (expected, expected, expected), "{id}");
    }
}

#[test]
fn basalt_public_context_is_per_request_for_lists_and_documents() {
    let temp = TempDir::new("basalt-public-context");
    let supervisor = supervisor(&temp);
    let control: serde_json::Value = serde_json::from_str(&supervisor.models_json()).unwrap();
    let row = control["models"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["key"] == KEY)
        .unwrap();
    assert_eq!(row["context"], 262_144);
    assert_eq!(row["slot_context"], 131_072);
    check_public(&supervisor.routing_view(), 131_072);
}

#[test]
fn basalt_public_context_follows_the_running_launch_across_a_catalog_edit() {
    let temp = TempDir::new("basalt-live-context");
    let mut supervisor = supervisor(&temp);
    supervisor
        .switch(
            LaunchRequest {
                model: KEY.into(),
                preset: "balanced".into(),
                port: Some(Port::from(unused_loopback_port())),
                extra_args: vec!["--slot-full-context".into()],
            },
            EventKind::Started,
        )
        .unwrap();
    let mut config = supervisor.config.clone();
    let pending = config
        .models
        .iter_mut()
        .find(|model| model.key == KEY)
        .unwrap();
    pending.context = 65_536;
    supervisor.replace_config(config).unwrap();
    let live = supervisor.routing_view();
    supervisor.shutdown();
    check_public(&live, 262_144);
    check_public(&supervisor.routing_view(), 32_768);
}
