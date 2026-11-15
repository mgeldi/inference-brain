//! The `vision` key of a model: the `/models` row states whether the default launch reads images
//! (`launch::vision`), and the routing view the public port reads carries the same word, so the
//! port's `GET /v1/models` says what the control API says.

use super::model_rows::{args, catalog_daemon, model_mut, row_of};
use super::*;
use serde_json::{Value, json};

/// A daemon over the fixture catalog where `llama-test` names a projector that is there and
/// `ninfer-test` states `--vision`.
fn reading_daemon(temp: &TempDir) -> Supervisor {
    catalog_daemon(temp, |config| {
        let projector = config.settings.model_dir.join("mmproj.gguf");
        fs::write(&projector, b"projector").expect("write the projector");
        model_mut(config, "llama-test").mmproj = Some("mmproj.gguf".to_owned());
        model_mut(config, "ninfer-test").args = args(&["--vision"]);
    })
}

#[test]
fn a_row_says_whether_its_default_launch_reads_images() {
    let temp = TempDir::new("supervisor-vision");
    let daemon = reading_daemon(&temp);

    assert_eq!(row_of(&daemon, "llama-test")["vision"], json!(true));
    assert_eq!(row_of(&daemon, "ninfer-test")["vision"], json!(true));
    assert_eq!(
        row_of(&daemon, "vllm-test")["vision"],
        Value::Null,
        "the engine decides by the model: the row says nothing"
    );
}

#[test]
fn a_launch_without_a_reader_says_false_and_the_key_is_always_there() {
    let temp = TempDir::new("supervisor-vision");
    let daemon = catalog_daemon(&temp, |_| {});

    let llama = row_of(&daemon, "llama-test");
    assert_eq!(llama.get("vision"), Some(&json!(false)));
    assert_eq!(
        row_of(&daemon, "ninfer-test").get("vision"),
        Some(&json!(false))
    );
}

#[test]
fn the_routing_view_carries_the_word_of_the_row() {
    let temp = TempDir::new("supervisor-vision");
    let daemon = reading_daemon(&temp);

    let view = daemon.routing_view();
    let word = |key: &str| view.row(key).expect("the view names the model").vision;
    assert_eq!(word("llama-test"), Some(true));
    assert_eq!(word("ninfer-test"), Some(true));
    assert_eq!(word("vllm-test"), None);
    let public = serde_json::to_value(view.row("llama-test").expect("a row").public(view.created))
        .expect("a public row serialises");
    assert_eq!(public["vision"], json!(true));
}
