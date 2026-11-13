//! The model the next daemon start parks: the one that served last, whichever door started it
//! (WIN-229). A switch a client's request routed writes it as the control routes do.
use super::Supervisor;
use crate::config;
use crate::testkit::TempDir;

fn supervisor(last_model: std::path::PathBuf) -> Supervisor {
    let config =
        config::parse_config(include_str!("../../tests/fixtures/supervisor-catalog.toml")).unwrap();
    Supervisor::with_terminal_output_and_log_dir(config, Some(last_model), false, None)
}

#[test]
fn the_model_that_serves_is_the_one_the_next_start_parks() {
    let temp = TempDir::new("supervisor-remember");
    let last_model = temp.join("last-model");
    let owner = supervisor(last_model.clone());

    owner.remember_served_model("gpt-oss-120b");

    assert_eq!(
        std::fs::read_to_string(&last_model).unwrap(),
        "gpt-oss-120b\n"
    );
    owner.remember_served_model("qwen-plain");
    assert_eq!(
        std::fs::read_to_string(&last_model).unwrap(),
        "qwen-plain\n",
        "the last switch wins"
    );
}
