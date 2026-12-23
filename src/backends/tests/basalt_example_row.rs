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
    // The example's program is relative: a Basalt unpacked in the checkout would answer for it.
    for runtime in config.backends.values_mut() {
        runtime.program = root.join(&runtime.program);
    }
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

#[test]
fn basalt_09_packs_render_their_native_cache_and_image_settings() {
    let root = TempDir::new("basalt-native-pack-rows");
    let mut config = parse_config(EXAMPLE).unwrap();
    config.settings.model_dir = root.join("models");
    isolate_cache_dirs(&mut config, &root);
    for key in ["qwen4-35b-a3b", "mistral-5-nano"] {
        let command = build_command(&config, &request(key, "balanced", None, &[])).unwrap();
        assert_eq!(command.backend, crate::backend_kind::BackendKind::Basalt);
        assert_eq!(
            last_stated_value(&command.args, "--max-context"),
            Some("32768")
        );
        assert_eq!(last_stated_value(&command.args, "--kv"), Some("int8"));
        assert_eq!(
            last_stated_value(&command.args, "--vision"),
            Some("dynamic")
        );
    }
}

#[test]
fn basalt_06_packs_render_their_native_cache_and_image_settings() {
    let root = TempDir::new("basalt-release-rows");
    let mut config = parse_config(EXAMPLE).unwrap();
    config.settings.model_dir = root.join("models");
    isolate_cache_dirs(&mut config, &root);
    for (key, kv, image) in [
        ("gemma4-12b", "fp8", false),
        ("gemma4-26b-a4b", "fp8", true),
        ("gemma4-31b", "fp8", true),
        ("ernie55-flash", "fp8", false),
        ("inkling2-mini-mx8", "fp8", true),
        ("inkling2-mini-uncensored", "int8", true),
        ("inkling2-mini-nvfp4", "fp8", true),
    ] {
        let command = build_command(&config, &request(key, "balanced", None, &[])).unwrap();
        assert_eq!(command.backend, crate::backend_kind::BackendKind::Basalt);
        assert_eq!(last_stated_value(&command.args, "--kv"), Some(kv));
        assert_eq!(
            last_stated_value(&command.args, "--vision"),
            image.then_some("dynamic")
        );
    }
}
