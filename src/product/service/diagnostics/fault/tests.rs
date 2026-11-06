//! A fault is a kind and a place and nothing the parser said: the tests give it catalogs whose
//! parser errors quote a credential, and look for the credential in every part of the summary.
use super::{Fault, Location, reduce_daemon_error};
use serde_json::{Value, json};

/// A catalog whose argument list holds a key pasted without its quotes, on line 5.
const UNQUOTED: &str =
    "[settings]\ndefault_model = \"alpha\"\n[presets.balanced]\nargs = [\n  qzF01k,\n]\n";

#[test]
fn a_syntax_fault_has_a_line_and_a_column_and_no_words() {
    let fault = Fault::of_text(UNQUOTED);

    assert_eq!(fault, Fault::Syntax(Some(Location { line: 5, column: 3 })));
    let value = fault.to_value();
    assert_eq!(
        value,
        json!({"kind": "syntax", "file": "catalog", "line": 5, "column": 3})
    );
    assert!(!value.to_string().contains("qzF01k"));
}

#[test]
fn a_catalog_with_no_model_is_a_fault_of_its_own() {
    let text = "[settings]\ndefault_model = \"alpha\"\n";

    assert_eq!(Fault::of_text(text), Fault::NoModel);
    assert_eq!(Fault::of_text(text).to_value()["kind"], json!("no_model"));
}

#[test]
fn a_row_the_typed_loader_refuses_is_a_schema_fault_at_its_key() {
    let text = "[settings]\ndefault_model = \"alpha\"\ndefault_preset = \"balanced\"\ndefault_port = 8081\nmodel_dir = \"m\"\n\n[[models]]\nkey = \"alpha\"\npw = \"qzF02k\"\n";

    let fault = Fault::of_text(text);

    assert!(
        matches!(fault, Fault::Schema(Some(Location { line: 9, column: 1 }))),
        "{fault:?}"
    );
    assert!(!fault.to_value().to_string().contains("qzF02k"));
}

fn status_with(error: &Value) -> Value {
    json!({"state": "running", "configuration": {"generation": 3, "last_error": error, "pending": false}})
}

#[test]
fn the_daemons_configuration_error_is_reduced_to_its_position() {
    let mut status = status_with(&json!(
        "TOML parse error at line 7, column 3\n  |\n7 |   qzF03k,\n  |   ^\ninvalid array"
    ));

    reduce_daemon_error(&mut status);

    assert_eq!(
        status["configuration"]["last_error"],
        json!({"kind": "toml", "file": "catalog", "line": 7, "column": 3})
    );
    assert_eq!(status["configuration"]["generation"], json!(3));
    assert!(!status.to_string().contains("qzF03k"));
}

#[test]
fn a_daemon_error_without_a_position_is_only_refused() {
    let mut status = status_with(&json!(
        "settings.gateway_auth is `qzF04k`, not `token` or `off`"
    ));

    reduce_daemon_error(&mut status);

    assert_eq!(
        status["configuration"]["last_error"],
        json!({"kind": "refused", "file": "catalog"})
    );
}

#[test]
fn no_daemon_error_stays_no_daemon_error() {
    let mut none = status_with(&Value::Null);
    reduce_daemon_error(&mut none);
    assert_eq!(none["configuration"]["last_error"], Value::Null);

    let mut absent = json!({"state": "running"});
    reduce_daemon_error(&mut absent);
    assert_eq!(absent, json!({"state": "running"}));
}
