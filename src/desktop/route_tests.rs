//! What may come back as the page a window opens on: a route, short, in the characters of a path
//! and a query, and nothing that reads as an address of its own.

use super::route::{RouteMemory, clean};

#[test]
fn the_routes_of_the_app_are_kept_as_they_are() {
    for route in [
        "/",
        "/models",
        "/models/aster-35b-a3b",
        "/models/a.b%20c:1",
        "/settings?section=gateway&x=1",
        "/wizard",
    ] {
        assert_eq!(clean(route).as_deref(), Some(route), "{route}");
    }
}

#[test]
fn anything_that_is_not_a_path_is_no_route() {
    for not_a_route in [
        "",
        "models",
        "#/models",
        "https://example.org/",
        "//example.org",
        "/models/<script>",
        "/models/a b",
        "/models/a\nb",
        "/models/\u{00e4}",
        "/a#b",
    ] {
        assert_eq!(clean(not_a_route), None, "{not_a_route:?}");
    }
}

#[test]
fn a_route_has_a_length_bound() {
    let at_bound = format!("/{}", "a".repeat(159));
    assert_eq!(clean(&at_bound).as_deref(), Some(at_bound.as_str()));
    let past = format!("/{}", "a".repeat(160));
    assert_eq!(clean(&past), None);
}

#[test]
fn the_memory_keeps_the_last_route_and_forgets_what_is_none() {
    let memory = RouteMemory::default();
    assert_eq!(memory.recall(), None);
    memory.remember(Some("/engines"));
    assert_eq!(memory.recall().as_deref(), Some("/engines"));
    memory.remember(Some("https://example.org/"));
    assert_eq!(memory.recall(), None, "a bad fragment drops the old route");
    memory.remember(Some("/activity"));
    memory.remember(None);
    assert_eq!(memory.recall(), None);
}
