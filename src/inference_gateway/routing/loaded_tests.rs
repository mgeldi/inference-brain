//! `[settings].gateway_routing = "loaded"` in the routing table: the model this port answers for
//! serves any name. The same views and bodies are decided under `route` too, so a row that
//! differs between the two words is exactly what the word changes.

use super::decide::{Decision, decide};
use super::scan::Scan;
use crate::backend_kind::BackendKind;
use crate::config::GatewayRouting;
use crate::protocol::routing::{ModelRole, RoutingModel, RoutingView};

/// One routable row: a key, the id it is served under, an alias `alias-<key>`, a role
/// `role-<key>`, one slot.
fn row(key: &str, served: &str, loaded: bool) -> RoutingModel {
    RoutingModel {
        key: key.to_owned(),
        aliases: vec![format!("alias-{key}")],
        served_model_id: served.to_owned(),
        engine: BackendKind::LlamaCpp,
        roles: vec![ModelRole::named(&format!("role-{key}"))],
        modes: vec![],
        mode: None,
        context_window: 4096,
        parallel_slots: Some(1),
        slot_context: Some(4096),
        effective_slots: Some(1),
        slot_policy: None,
        pin: false,
        worker_pool_tag: false,
        loaded,
        vision: None,
        is_default: false,
    }
}

/// A view over `models` in which `serving` runs (nothing when it is `None`) and `alpha` is the
/// catalog's default.
fn view(serving: Option<&str>, models: Vec<RoutingModel>) -> RoutingView {
    RoutingView {
        version: 1,
        epoch: Some(1),
        serving: serving.map(str::to_owned),
        default: Some("alpha".to_owned()),
        created: 1_700_000_000,
        models,
    }
}

/// The catalog of two models, `alpha` and `beta`, with `serving` running.
fn two(serving: Option<&str>) -> RoutingView {
    view(
        serving,
        vec![
            row("alpha", "served-alpha", serving == Some("alpha")),
            row("beta", "served-beta", serving == Some("beta")),
        ],
    )
}

/// A request body that names `model` (nothing when it is `None`).
fn named(model: Option<&str>) -> Scan {
    Scan {
        model: model.map(str::to_owned),
        models: usize::from(model.is_some()),
        ..Scan::default()
    }
}

/// What a forward says: the key and the id the request goes to, the name it is counted under, and
/// whether the name is none of the model's. `None` for any other decision.
fn forwarded(decision: &Decision) -> Option<(&str, &str, &str, bool)> {
    match decision {
        Decision::Forward {
            key,
            id,
            name,
            other_name,
            ..
        } => Some((key, id, name, *other_name)),
        _ => None,
    }
}

fn loaded(view: &RoutingView, scan: &Scan, wake: Option<&str>) -> Decision {
    decide(view, scan, wake, GatewayRouting::Loaded)
}

#[test]
fn every_name_of_another_model_is_the_model_that_runs() {
    let view = two(Some("alpha"));
    for name in ["beta", "alias-beta", "served-beta", "role-beta"] {
        let routed = decide(&view, &named(Some(name)), None, GatewayRouting::Route);
        let decision = loaded(&view, &named(Some(name)), None);

        assert!(
            matches!(routed, Decision::Switch { .. }),
            "{name:?} is a switch under `route`: the word is what makes the difference"
        );
        assert_eq!(
            forwarded(&decision),
            Some(("alpha", "served-alpha", name, true)),
            "{name:?} is served by alpha, and is counted under what the client sent"
        );
    }
}

#[test]
fn a_name_the_catalog_does_not_have_is_the_model_that_runs_too() {
    let view = two(Some("alpha"));
    for name in ["no-such-model", "gpt-4", "", " alpha", "ALPHA"] {
        let routed = decide(&view, &named(Some(name)), None, GatewayRouting::Route);
        let decision = loaded(&view, &named(Some(name)), None);

        assert!(
            matches!(routed, Decision::NotFound { .. }),
            "{name:?} is a 404 under `route`"
        );
        assert_eq!(
            forwarded(&decision),
            Some(("alpha", "served-alpha", name, true)),
            "{name:?}"
        );
    }
}

#[test]
fn every_name_the_running_model_has_is_its_own_name_and_says_nothing() {
    let view = two(Some("alpha"));
    for name in ["alpha", "alias-alpha", "served-alpha", "role-alpha"] {
        let decision = loaded(&view, &named(Some(name)), None);

        assert_eq!(
            forwarded(&decision),
            Some(("alpha", "served-alpha", name, false)),
            "{name}"
        );
    }
}

#[test]
fn a_request_that_names_no_model_is_the_model_that_runs() {
    let decision = loaded(&two(Some("beta")), &named(None), None);

    assert_eq!(
        forwarded(&decision),
        Some(("beta", "served-beta", "beta", false)),
        "counted under the key of the model that runs, as under `route`"
    );
}

#[test]
fn the_sleeping_model_the_gate_would_wake_answers_when_none_runs() {
    let view = two(None);
    for name in [Some("alpha"), Some("beta"), Some("unknown"), None] {
        let decision = loaded(&view, &named(name), Some("beta"));

        let (key, id, _, _) = forwarded(&decision).expect("a forward");
        assert_eq!((key, id), ("beta", "served-beta"), "{name:?}");
    }
    let own = loaded(&view, &named(Some("alias-beta")), Some("beta"));
    assert_eq!(forwarded(&own).map(|f| f.3), Some(false));
}

#[test]
fn nothing_running_and_nothing_to_wake_leaves_the_request_to_the_gate() {
    let view = two(None);
    for name in [Some("alpha"), Some("beta"), Some("unknown"), None] {
        let decision = loaded(&view, &named(name), None);

        assert!(
            matches!(decision, Decision::Unrouted),
            "{name:?}: no model to serve, the body goes to the gate as it came"
        );
    }
}

#[test]
fn a_role_that_asks_another_mode_is_served_and_asks_for_nothing() {
    let mut alpha = row("alpha", "served-alpha", true);
    alpha.roles = vec![
        ModelRole::asking("role-thinking", "thinking"),
        ModelRole::asking("role-absent", "no-such-mode"),
    ];
    alpha.modes = vec!["thinking".to_owned(), "fast".to_owned()];
    alpha.mode = Some("fast".to_owned());
    let view = view(Some("alpha"), vec![alpha]);

    for name in ["role-thinking", "role-absent"] {
        let routed = decide(&view, &named(Some(name)), None, GatewayRouting::Route);
        let decision = loaded(&view, &named(Some(name)), None);

        assert!(
            matches!(
                routed,
                Decision::Switch { .. } | Decision::ModeNotApplied { .. }
            ),
            "{name} changes the mode or is refused under `route`"
        );
        assert_eq!(
            forwarded(&decision),
            Some(("alpha", "served-alpha", name, false)),
            "{name} names alpha, and the mode of the launch that runs serves it"
        );
    }
}

#[test]
fn a_family_name_is_the_model_that_runs_whoever_runs() {
    // `beta` and `gamma` share the served id `fam`; `alpha` is a stranger to the family.
    let family = |serving: &str| {
        view(
            Some(serving),
            vec![
                row("alpha", "served-alpha", serving == "alpha"),
                row("beta", "fam", serving == "beta"),
                row("gamma", "fam", serving == "gamma"),
            ],
        )
    };
    let scan = named(Some("fam"));

    let member = loaded(&family("gamma"), &scan, None);
    assert_eq!(
        forwarded(&member),
        Some(("gamma", "fam", "fam", false)),
        "a member of the family runs: the name is its own"
    );
    let stranger = loaded(&family("alpha"), &scan, None);
    assert_eq!(
        forwarded(&stranger),
        Some(("alpha", "served-alpha", "fam", true)),
        "a stranger runs: the family name is not evicted for, and the stranger serves it"
    );
}

#[test]
fn the_rows_that_read_no_name_are_the_rows_of_every_word() {
    let view = two(Some("alpha"));
    let duplicated = Scan {
        models: 2,
        ..named(Some("beta"))
    };
    let broken = Scan {
        malformed: true,
        ..Scan::default()
    };
    for routing in [GatewayRouting::Route, GatewayRouting::Loaded] {
        assert!(
            matches!(
                decide(&view, &duplicated, None, routing),
                Decision::DuplicateName
            ),
            "{routing}"
        );
        assert!(
            matches!(decide(&view, &broken, None, routing), Decision::Malformed),
            "{routing}"
        );
        let nobody = self::view(None, vec![]);
        assert!(
            matches!(
                decide(&nobody, &named(Some("beta")), None, routing),
                Decision::Unrouted
            ),
            "a gateway nobody has published to routes nothing under {routing}"
        );
    }
}

#[test]
fn nothing_but_a_forward_or_the_gates_own_answer_comes_out_of_a_loaded_port() {
    let views = [
        two(Some("alpha")),
        two(Some("beta")),
        two(None),
        view(None, vec![]),
    ];
    for view in &views {
        for name in [
            None,
            Some("alpha"),
            Some("beta"),
            Some("zzz"),
            Some("role-beta"),
        ] {
            for wake in [None, Some("alpha"), Some("beta")] {
                let decision = loaded(view, &named(name), wake);

                assert!(
                    matches!(decision, Decision::Forward { .. } | Decision::Unrouted),
                    "{name:?} with wake {wake:?}: never a switch, a refusal or a 404"
                );
            }
        }
    }
}
