//! `[settings].gateway_routing = "fixed"` in the routing table: a name the model that runs does not
//! answer for is a refusal and not a switch, and every other row of the table is the table it
//! always was. `route` is the default and is the table as it stands: the same views and bodies
//! are decided under both words, so a row that differs between them is exactly the switch.

use super::decide::{Decision, decide};
use super::scan::Scan;
use crate::backend_kind::BackendKind;
use crate::config::GatewayRouting;
use crate::protocol::routing::{ModelRole, RoutingModel, RoutingView};

/// One routable row: a key, the id it is served under, an alias `alias-<key>`, one slot.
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

/// A view over `models` in which `serving` runs (nothing when it is `None`) and `default` is the
/// catalog's default.
fn view(serving: Option<&str>, default: &str, models: Vec<RoutingModel>) -> RoutingView {
    RoutingView {
        version: 1,
        epoch: Some(1),
        serving: serving.map(str::to_owned),
        default: Some(default.to_owned()),
        created: 1_700_000_000,
        models,
    }
}

/// The catalog of two models, `alpha` and `beta`, with `serving` running.
fn two(serving: Option<&str>) -> RoutingView {
    view(
        serving,
        "alpha",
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

/// The key a decision forwards to, `None` for any other decision.
fn forwarded_to(decision: &Decision) -> Option<&str> {
    match decision {
        Decision::Forward { key, .. } => Some(key),
        _ => None,
    }
}

/// The key a decision switches to, `None` for any other decision.
fn switched_to(decision: &Decision) -> Option<&str> {
    match decision {
        Decision::Switch { key, .. } => Some(key),
        _ => None,
    }
}

/// The refusal a decision is: the key the name resolved to and the key the port answers for.
fn refused(decision: &Decision) -> Option<(&str, Option<&str>)> {
    match decision {
        Decision::NotServed { name, served } => Some((name, served.as_deref())),
        _ => None,
    }
}

#[test]
fn route_is_the_default_word() {
    assert_eq!(GatewayRouting::default(), GatewayRouting::Route);
}

#[test]
fn a_name_the_running_model_does_not_answer_for_is_a_switch_under_route_and_a_refusal_under_fixed()
{
    let view = two(Some("alpha"));
    let scan = named(Some("beta"));

    let routed = decide(&view, &scan, None, GatewayRouting::Route);
    let pinned = decide(&view, &scan, None, GatewayRouting::Fixed);

    assert_eq!(switched_to(&routed), Some("beta"));
    assert_eq!(
        refused(&pinned),
        Some(("beta", Some("alpha"))),
        "the refusal names the catalog's key and the model the port answers for"
    );
}

#[test]
fn every_kind_of_name_of_another_model_is_refused_under_fixed() {
    let view = two(Some("alpha"));
    for name in ["beta", "alias-beta", "served-beta", "role-beta"] {
        let decision = decide(&view, &named(Some(name)), None, GatewayRouting::Fixed);

        assert_eq!(
            refused(&decision),
            Some(("beta", Some("alpha"))),
            "{name} names beta, which does not run"
        );
    }
}

#[test]
fn every_name_the_running_model_has_is_forwarded_under_fixed_as_under_route() {
    let view = two(Some("alpha"));
    for name in ["alpha", "alias-alpha", "served-alpha", "role-alpha"] {
        for routing in [GatewayRouting::Route, GatewayRouting::Fixed] {
            let decision = decide(&view, &named(Some(name)), None, routing);

            assert_eq!(
                forwarded_to(&decision),
                Some("alpha"),
                "{name} under {routing}"
            );
        }
    }
}

#[test]
fn a_request_that_names_no_model_is_forwarded_to_the_model_that_runs_under_both_words() {
    let view = two(Some("beta"));
    for routing in [GatewayRouting::Route, GatewayRouting::Fixed] {
        let decision = decide(&view, &named(None), None, routing);

        assert_eq!(forwarded_to(&decision), Some("beta"), "under {routing}");
    }
}

#[test]
fn a_family_name_is_served_by_a_member_that_runs_and_refused_while_a_stranger_runs() {
    // `beta` and `gamma` share the served id `fam`; `alpha` is a stranger to the family.
    let family = |serving: &str| {
        view(
            Some(serving),
            "beta",
            vec![
                row("alpha", "served-alpha", serving == "alpha"),
                row("beta", "fam", serving == "beta"),
                row("gamma", "fam", serving == "gamma"),
            ],
        )
    };
    let scan = named(Some("fam"));

    // A member runs: the family name is the model that runs, under both words.
    for routing in [GatewayRouting::Route, GatewayRouting::Fixed] {
        let decision = decide(&family("gamma"), &scan, None, routing);
        assert_eq!(forwarded_to(&decision), Some("gamma"), "under {routing}");
    }

    // A stranger runs: `route` switches to the default member, which is the eviction of IB-4;
    // `fixed` evicts nothing.
    let stranger = family("alpha");
    let routed = decide(&stranger, &scan, None, GatewayRouting::Route);
    let pinned = decide(&stranger, &scan, None, GatewayRouting::Fixed);
    assert_eq!(switched_to(&routed), Some("beta"));
    assert_eq!(refused(&pinned), Some(("beta", Some("alpha"))));
}

#[test]
fn a_port_with_nothing_loaded_and_nothing_to_wake_starts_nothing_under_fixed() {
    let view = two(None);
    let scan = named(Some("beta"));

    let routed = decide(&view, &scan, None, GatewayRouting::Route);
    let pinned = decide(&view, &scan, None, GatewayRouting::Fixed);

    assert_eq!(switched_to(&routed), Some("beta"));
    assert_eq!(
        refused(&pinned),
        Some(("beta", None)),
        "no model is loaded for the port to answer for"
    );
}

#[test]
fn the_model_the_port_would_wake_is_the_model_it_answers_for_under_fixed() {
    let view = two(None);

    let woken = decide(
        &view,
        &named(Some("beta")),
        Some("beta"),
        GatewayRouting::Fixed,
    );
    let other = decide(
        &view,
        &named(Some("alpha")),
        Some("beta"),
        GatewayRouting::Fixed,
    );

    assert_eq!(forwarded_to(&woken), Some("beta"));
    assert_eq!(refused(&other), Some(("alpha", Some("beta"))));
}

#[test]
fn a_role_that_asks_another_mode_of_the_running_model_is_a_switch_and_so_a_refusal_under_fixed() {
    let mut alpha = row("alpha", "served-alpha", true);
    alpha.roles = vec![ModelRole::asking("role-thinking", "thinking")];
    alpha.modes = vec!["thinking".to_owned(), "fast".to_owned()];
    alpha.mode = Some("fast".to_owned());
    let view = view(Some("alpha"), "alpha", vec![alpha]);
    let scan = named(Some("role-thinking"));

    let routed = decide(&view, &scan, None, GatewayRouting::Route);
    let pinned = decide(&view, &scan, None, GatewayRouting::Fixed);

    assert_eq!(
        switched_to(&routed),
        Some("alpha"),
        "the mode change is a switch"
    );
    assert_eq!(refused(&pinned), Some(("alpha", Some("alpha"))));
}

#[test]
fn the_rows_that_are_not_a_switch_are_the_same_under_both_words() {
    let view = two(Some("alpha"));
    for routing in [GatewayRouting::Route, GatewayRouting::Fixed] {
        let unknown = decide(&view, &named(Some("gamma")), None, routing);
        assert!(
            matches!(&unknown, Decision::NotFound { name } if name == "gamma"),
            "an unknown name is a 404 under {routing}"
        );

        let duplicated = Scan {
            models: 2,
            ..named(Some("beta"))
        };
        assert!(matches!(
            decide(&view, &duplicated, None, routing),
            Decision::DuplicateName
        ));

        let broken = Scan {
            malformed: true,
            ..Scan::default()
        };
        assert!(matches!(
            decide(&view, &broken, None, routing),
            Decision::Malformed
        ));

        let nobody = view_without_rows();
        assert!(
            matches!(
                decide(&nobody, &named(Some("beta")), None, routing),
                Decision::Unrouted
            ),
            "a gateway nobody has published to routes nothing under {routing}"
        );
    }
}

fn view_without_rows() -> RoutingView {
    view(None, "alpha", vec![])
}
