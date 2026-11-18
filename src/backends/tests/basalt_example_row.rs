//! The 27B row of `examples/basalt.models.toml` is the shape that started on the card it was
//! measured on, and the command the adapter builds from it says so. Measured 2026-11-18 on one RTX
//! 5090 (32 GB, 1.5 GiB of it used by the desktop), Basalt 0.4.1, the 27B pack, `--kv int8` and
//! `--vision dynamic`: `--max-context 262144` was refused by the engine with 4 slots and with 2
//! (also at `--vram-reserve-mib 2048` and with `--vision off`), and `--max-context 196608` with
//! `--parallel 2` and `--vram-reserve-mib 2048` was ready in 5.3 s. Synthetic: nothing is started.

use super::request;
use crate::config::parse_config;
use crate::launcher::build_command;
use crate::testkit::TempDir;
use crate::testkit::isolate_cache_dirs;

const EXAMPLE: &str = include_str!("../../../examples/basalt.models.toml");
const KEY: &str = "qwen38-27b";

fn value_after(args: &[String], option: &str) -> Option<String> {
    args.iter()
        .position(|arg| arg == option)
        .and_then(|at| args.get(at + 1))
        .cloned()
}

#[test]
fn the_27b_example_row_is_the_shape_that_started_and_not_the_one_the_engine_refused() {
    let root = TempDir::new("basalt-example-row");
    let mut config = parse_config(EXAMPLE).expect("the example catalog parses");
    config.settings.model_dir = root.join("models");
    isolate_cache_dirs(&mut config, &root);
    let command = build_command(&config, &request(KEY, "balanced", Some(18123), &[])).unwrap();
    let args = &command.args;
    assert_eq!(
        value_after(args, "--max-context").as_deref(),
        Some("196608")
    );
    assert_eq!(value_after(args, "--parallel").as_deref(), Some("2"));
    assert_eq!(
        value_after(args, "--vram-reserve-mib").as_deref(),
        Some("2048")
    );
    assert_eq!(value_after(args, "--kv").as_deref(), Some("int8"));
    assert_eq!(value_after(args, "--vision").as_deref(), Some("dynamic"));
    assert_eq!(
        args.iter()
            .filter(|arg| *arg == "--vram-reserve-mib")
            .count(),
        1,
        "the row's reserve is the only one: {args:?}"
    );
}

/// The row's hint says what was measured, so a person who raises the context reads the refusal
/// before meeting it.
#[test]
fn the_row_says_what_was_measured_and_what_the_engine_refused() {
    let config = parse_config(EXAMPLE).expect("the example catalog parses");
    let row = config
        .models
        .iter()
        .find(|model| model.key == KEY)
        .expect("the 27B row");
    let hint = &row.hint;
    for word in [
        "196608", "262144", "5.3 s", "25.0 GiB", "refused", "RTX 5090",
    ] {
        assert!(hint.contains(word), "{word}: {hint}");
    }
}
