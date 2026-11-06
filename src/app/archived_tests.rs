//! The tray app's model list and an archived card. The list is built from the daemon's `/models`
//! document and offers the rows that can start; a card is listed by the daemon (`available=false`,
//! `availability="archived"`) and is not one of them, so the menu never offers to load what the
//! daemon refuses to start. The documents are the partial ones a test writes, as `from_documents`
//! reads them; no daemon, socket or window is involved.

use super::model::from_documents;
use serde_json::json;

/// The `/models` document of a daemon of two live rows and one card.
fn models() -> serde_json::Value {
    json!({"models": [
        {"key": "alpha", "available": true, "availability": "available"},
        {"key": "beta", "available": true, "availability": "available"},
        {"key": "card-test", "available": false, "availability": "archived",
         "archived_at": "2026-11-04T09:12:31Z", "freed_bytes": 4096}
    ]})
}

/// The status document of a daemon that runs `beta`.
fn running() -> serde_json::Value {
    json!({"state":"running","model":"beta","startup":{"state":"ready"},
           "lease":{"holders":[],"resume":null},"recovery":null})
}

#[test]
fn the_menu_offers_no_card_although_the_daemon_lists_it() {
    let tray = from_documents(Some(&running()), None, Some(&models()));
    let keys = tray
        .model_entries
        .iter()
        .map(|(key, _)| key.as_str())
        .collect::<Vec<_>>();
    assert_eq!(
        keys,
        ["alpha", "beta"],
        "the card is not among the models to load"
    );
    assert!(
        tray.can_switch,
        "the menu works: the refusal belongs to the card alone"
    );
}

#[test]
fn a_card_the_status_still_names_is_the_one_row_the_menu_keeps() {
    // The list keeps the model the daemon runs even when its file went away, so that the owner sees
    // what is loaded. A card cannot be that model — the daemon refuses to start it and the product
    // refuses to archive the running row — and if a stale status named one, the menu showing it is
    // the fact of the status, not an offer to load it again: the switch the click makes is refused
    // by the catalog (`supervisor::tests::archived`), and the row is listed for reading.
    let status = json!({"state":"running","model":"card-test","startup":{"state":"ready"},
                        "lease":{"holders":[],"resume":null},"recovery":null});
    let tray = from_documents(Some(&status), None, Some(&models()));
    let keys = tray
        .model_entries
        .iter()
        .map(|(key, _)| key.as_str())
        .collect::<Vec<_>>();
    assert_eq!(
        keys,
        ["alpha", "beta", "card-test"],
        "the live rows and the model the status names"
    );
    assert_eq!(
        tray.model_entries
            .iter()
            .find(|(key, _)| key == "card-test")
            .map(|entry| entry.1),
        Some(true),
        "and it is the checked entry, not a model to switch to"
    );
}

#[test]
fn a_daemon_that_lists_nothing_offers_nothing() {
    let tray = from_documents(Some(&running()), None, Some(&json!({"models": []})));
    assert!(tray.model_entries.is_empty());
}
