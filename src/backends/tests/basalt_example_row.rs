//! The 262K launch configurations qualified on Linux with Basalt 0.5.5, one RTX 5090 and
//! 92 GiB of system memory. Rendering the example's rows starts no process.

use super::request;
use crate::config::parse_config;
use crate::launch::argv::last_stated_value;
use crate::launcher::build_command;
use crate::testkit::{TempDir, isolate_cache_dirs};

const EXAMPLE: &str = include_str!("../../../examples/basalt.models.toml");
const FLASH: &str = "qwen38-fn";
const DENSE: &str = "qwen38-27b";

#[test]
fn the_example_renders_the_tested_single_slot_flash_default_and_dense_fallback() {
    let root = TempDir::new("basalt-example-row");
    let mut config = parse_config(EXAMPLE).expect("the example catalog parses");
    config.settings.model_dir = root.join("models");
    isolate_cache_dirs(&mut config, &root);
    assert_eq!(config.default_model().unwrap().key, FLASH);
    assert_eq!(config.fallback_model().unwrap().key, DENSE);

    for key in [FLASH, DENSE] {
        let command = build_command(&config, &request(key, "balanced", Some(18123), &[])).unwrap();
        for (option, value) in [
            ("--max-context", "262144"),
            ("--parallel", "1"),
            ("--vram-reserve-mib", "2048"),
            ("--kv", "int8"),
            ("--vision", "dynamic"),
        ] {
            assert_eq!(
                last_stated_value(&command.args, option),
                Some(value),
                "{key} {option}"
            );
            assert_eq!(
                command.args.iter().filter(|arg| *arg == option).count(),
                1,
                "{key} {option}"
            );
        }
        assert_eq!(
            last_stated_value(&command.args, "--kv-resident"),
            (key == DENSE).then_some("98304")
        );
        assert_eq!(
            last_stated_value(&command.args, "--expert-cache"),
            (key == FLASH).then_some("auto")
        );
    }
}
