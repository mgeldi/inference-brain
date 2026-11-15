//! A row whose model and engine are on the PC and whose launch still cannot start as it is set up
//! (N4 of build A's acceptance: an unpacked Strata row, an Edge0 folder without a member): the
//! control API lists it with its availability, the public port lists no such row. Synthetic: the
//! catalog of `tests/fixtures/catalog.toml` and the sparse weights `daemon_over` makes.

use super::model_rows::{catalog_daemon, model_mut, row_of};
use super::*;

#[test]
fn the_public_port_lists_no_row_that_cannot_start_as_it_is_set_up() {
    let other = TempDir::new("supervisor-start-refused-whole");
    let whole = catalog_daemon(&other, |_| {});
    assert!(
        whole.routing_view().row("llama-test").is_some(),
        "a row that can start is a name of the port"
    );

    let temp = TempDir::new("supervisor-start-refused");
    let missing = temp.join("models").join("missing-mmproj.gguf");
    let daemon = catalog_daemon(&temp, |config| {
        // A file the launch names is not there: the start's artifact check refuses it.
        model_mut(config, "llama-test")
            .args
            .extend(["--mmproj".to_owned(), missing.display().to_string()]);
    });
    assert!(
        daemon.routing_view().row("llama-test").is_none(),
        "a row that cannot start is no name of the public port"
    );
    assert_eq!(
        row_of(&daemon, "llama-test")
            .get("availability")
            .and_then(serde_json::Value::as_str),
        Some("available"),
        "the control API still lists it, as the window reads it"
    );
}
