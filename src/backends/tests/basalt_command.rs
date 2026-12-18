//! The Basalt adapter's command: `basalt serve` with the pack file positional, the served name as
//! `--alias` (the server answers 404 `model_not_found` for any other name), the loopback host, the
//! port Inference Brain assigns, the row's context as `--max-context`, the install's Python as
//! `--python`, the host's card as `--gpu <n>` and a VRAM reserve unless a source states one, then
//! the row's own engine words in their order. Synthetic: the program is a placeholder path and
//! nothing is started.

use super::request;
use crate::backends::basalt::interpreter;
use crate::backends::builds::EngineBuilds;
use crate::config::{Config, parse_config};
use crate::launch::LaunchError;
use crate::launch::argv::last_stated_value;
use crate::launch::plan::{LaunchPlan, LaunchRole};
use crate::launch::vision::reads;
use crate::launcher::build_command;
use crate::launcher::fit::screen_reserve;
use crate::testkit::TempDir;
use crate::testkit::isolate_cache_dirs;

const KEY: &str = "basalt-test";
const PROGRAM: &str = "/synthetic/runtimes/basalt-v0.4.1-linux-x64/bin/basalt";

const CATALOG: &str = r#"
[settings]
default_model = "basalt-test"
model_dir = "/synthetic/models"
default_port = 18080
default_preset = "balanced"

[backends.basalt]
kind = "basalt"
program = "/synthetic/runtimes/basalt-v0.4.1-linux-x64/bin/basalt"

[presets.balanced]
args = []

[[models]]
key = "basalt-test"
file = "Qwen3.8-27B-QUASAR-NVFP4.basalt"
alias = "qwen38_27b"
purpose = "test"
context = 262144
quant = "NVFP4"
kv = "int8"
backend = "basalt"
backend_kind = "basalt"
hint = "Synthetic fixture"
args = ["--kv", "int8", "--parallel", "4", "--gpu", "0", "--vision", "dynamic"]
"#;

/// A catalog with one Basalt row: the 27B pack at its full context, the int8 cache, four slots,
/// card 0 and pictures on. A synthetic row for the command's order, not the example's own (which
/// the card it was measured on starts at a smaller shape: `basalt_example_row`).
pub(super) fn catalog(root: &TempDir) -> Config {
    let mut config = parse_config(CATALOG).unwrap();
    config.settings.model_dir = root.join("models");
    isolate_cache_dirs(&mut config, root);
    config
}

fn strings(words: &[&str]) -> Vec<String> {
    words.iter().map(ToString::to_string).collect()
}

/// The command of the fixture row: the pack positional, the name, the loopback port, the memory,
/// the interpreter of the install, the reserve floor and then the row's words, in that order.
#[test]
fn serve_gets_the_pack_name_loopback_context_python_and_reserve_then_the_row() {
    let root = TempDir::new("basalt-command");
    let config = catalog(&root);
    let command = build_command(&config, &request(KEY, "balanced", Some(18123), &[])).unwrap();
    let pack = root.join("models").join("Qwen3.8-27B-QUASAR-NVFP4.basalt");
    let python = std::path::Path::new(PROGRAM)
        .parent()
        .and_then(|bin| bin.parent())
        .map(|root| root.join(interpreter()))
        .unwrap();
    let mut expected = strings(&["serve"]);
    expected.push(pack.display().to_string());
    expected.extend(strings(&[
        "--alias",
        "qwen38_27b",
        "--host",
        "127.0.0.1",
        "--port",
        "18123",
        "--max-context",
        "262144",
        "--python",
    ]));
    expected.push(python.display().to_string());
    expected.extend(strings(&[
        "--vram-reserve-mib",
        &screen_reserve::LAUNCH_RESERVE_MIN_MIB.to_string(),
        "--kv",
        "int8",
        "--parallel",
        "4",
        "--gpu",
        "0",
        "--vision",
        "dynamic",
    ]));
    assert_eq!(command.args, expected);
    assert_eq!(command.port.get(), 18123);
    assert_eq!(command.backend_label, "basalt");
}

/// The card the host names becomes `--gpu <n>`, the number `nvidia-smi` uses; a row that names its
/// cards keeps them, and the launch carries one `--gpu` either way.
#[test]
fn the_hosts_card_becomes_a_gpu_number_unless_a_source_names_one() {
    let root = TempDir::new("basalt-gpu");
    let mut config = catalog(&root);
    config.host.gpu = Some(1);
    let named = build_command(
        &config,
        &request(KEY, "balanced", None, &["--parallel", "2"]),
    )
    .unwrap();
    assert_eq!(
        gpu_values(&named),
        ["0".to_owned()],
        "the row's own card wins: {:?}",
        named.args
    );

    let mut plain = catalog(&root);
    plain.host.gpu = Some(1);
    plain
        .models
        .iter_mut()
        .find(|model| model.key == KEY)
        .expect("fixture row")
        .args = vec!["--kv".to_owned(), "int8".to_owned()];
    let launched = build_command(&plain, &request(KEY, "balanced", None, &[])).unwrap();
    assert_eq!(gpu_values(&launched), ["1".to_owned()]);

    let stated =
        build_command(&plain, &request(KEY, "balanced", None, &["--gpu", "auto"])).unwrap();
    assert_eq!(gpu_values(&stated), ["auto".to_owned()]);
}

/// What a launch states about pictures: the flag with a word of the engine's own that is not its
/// `off` reads images, `off` and a row that says nothing do not.
#[test]
fn a_vision_word_that_is_not_off_reads_pictures() {
    for (words, reads_images) in [
        (&["--vision", "dynamic"][..], true),
        (&["--vision", "cpu"][..], true),
        (&["--vision", "off"][..], false),
        (&[][..], false),
    ] {
        let root = TempDir::new("basalt-vision");
        let config = row_with(&root, words);
        assert_eq!(
            reads(&plan_of(&config, &[])),
            Some(reads_images),
            "{words:?}"
        );
    }
}

/// The fixture row with `args` as its own arguments.
fn row_with(root: &TempDir, args: &[&str]) -> Config {
    let mut config = catalog(root);
    let model = config
        .models
        .iter_mut()
        .find(|model| model.key == KEY)
        .expect("fixture row");
    model.args = strings(args);
    config
}

fn plan_of(config: &Config, extra: &[&str]) -> LaunchPlan {
    LaunchPlan::resolve(
        config,
        &EngineBuilds::static_only(),
        &request(KEY, "balanced", None, extra),
        LaunchRole::Preview,
    )
    .unwrap()
}

#[test]
fn basalt_per_request_context_follows_effective_parallel_and_full_context() {
    use crate::launch::slots::SlotPolicy;
    let dir = TempDir::new("basalt-slot-sources");
    let mut config = row_with(&dir, &["--parallel", "2"]);
    let model = config.models.iter_mut().find(|row| row.key == KEY).unwrap();
    model.profile = Some(crate::config::Profile {
        slots: Some(1),
        context_per_slot: Some(131_072),
        ..Default::default()
    });
    config
        .presets
        .insert("balanced".into(), strings(&["--parallel=3"]));
    for (extra, slots, total, policy) in [
        (&[][..], 3, "393216", SlotPolicy::SplitEvenly),
        (&["--parallel=2"][..], 2, "262144", SlotPolicy::SplitEvenly),
        (
            &["--parallel=2", "--slot-full-context"][..],
            2,
            "131072",
            SlotPolicy::Replicated,
        ),
    ] {
        let plan = plan_of(&config, extra);
        assert_eq!(
            last_stated_value(&plan.built().args, "--max-context"),
            Some(total)
        );
        let facts = plan.facts();
        assert_eq!(facts.shape.effective_slots, Some(slots));
        assert_eq!(facts.shape.policy, Some(policy));
        assert_eq!(facts.slots.slot_context, Some(131_072));
        assert_eq!(facts.window.request_ceiling, Some(131_072));
    }
}

#[test]
fn basalt_split_context_reports_the_servers_minimum_and_scales_one_million_per_slot() {
    let dir = TempDir::new("basalt-slot-bounds");
    let mut config = row_with(&dir, &["--parallel", "2"]);
    let model = config.models.iter_mut().find(|row| row.key == KEY).unwrap();
    model.context = 2;
    assert_eq!(
        plan_of(&config, &[]).facts().window.request_ceiling,
        Some(256)
    );

    let model = config.models.iter_mut().find(|row| row.key == KEY).unwrap();
    model.profile = Some(crate::config::Profile {
        context_per_slot: Some(1_048_576),
        ..Default::default()
    });
    let plan = plan_of(&config, &[]);
    assert_eq!(
        last_stated_value(&plan.built().args, "--max-context"),
        Some("2097152")
    );
    assert_eq!(plan.facts().window.request_ceiling, Some(1_048_576));
}

/// The options the adapter writes itself are refused in the row, the preset and the request, and so
/// is a llama.cpp spelling this command line states otherwise.
#[test]
fn the_options_the_adapter_owns_are_refused_in_every_source() {
    let root = TempDir::new("basalt-reserved");
    let config = catalog(&root);
    for option in [
        "--port",
        "--host",
        "--alias",
        "--model",
        "--max-context",
        "--api-key",
        "--api-key-file",
    ] {
        let error =
            build_command(&config, &request(KEY, "balanced", None, &[option, "x"])).unwrap_err();
        assert!(
            matches!(error, LaunchError::ReservedOption { .. }),
            "{option}: {error:?}"
        );
    }
    let error =
        build_command(&config, &request(KEY, "balanced", None, &["-c", "4096"])).unwrap_err();
    assert!(
        matches!(error, LaunchError::LlamaOnlyOption { .. }),
        "{error:?}"
    );
}

/// A row that names the Python the server runs under wins over the install's own: the last
/// `--python` on the line is what an argument parser keeps.
#[test]
fn a_row_that_names_its_python_wins() {
    let root = TempDir::new("basalt-python");
    let mut config = catalog(&root);
    config
        .models
        .iter_mut()
        .find(|model| model.key == KEY)
        .expect("fixture row")
        .args = vec![
        "--python".to_owned(),
        "/synthetic/.venv/bin/python3".to_owned(),
    ];
    let command = build_command(&config, &request(KEY, "balanced", None, &[])).unwrap();
    let stated = last_stated_value(&command.args, "--python").unwrap_or_default();
    assert_eq!(stated, "/synthetic/.venv/bin/python3");
    assert_eq!(
        command
            .args
            .iter()
            .filter(|arg| arg.as_str() == "--python")
            .count(),
        2,
        "the install's pair stays before the row's: {:?}",
        command.args
    );
}

/// The card lists a launch states, in order.
fn gpu_values(command: &crate::launch::LaunchCommand) -> Vec<String> {
    command
        .args
        .windows(2)
        .filter(|pair| pair[0] == "--gpu")
        .map(|pair| pair[1].clone())
        .collect()
}

#[test]
fn basalt_06_uses_the_per_request_ceiling_and_accepts_old_full_context_profiles() {
    let root = TempDir::new("basalt-current-slots");
    let mut config = row_with(&root, &["--parallel", "2"]);
    config.backends.get_mut("basalt").unwrap().program = root.join("bin/basalt");
    root.write(
        "serve/config.py",
        b"ap.add_argument(\"--kv-pool\", action=argparse.BooleanOptionalAction)",
    );
    for (extra, flag) in [
        (&[][..], "--kv-pool"),
        (&["--slot-full-context"][..], "--no-kv-pool"),
    ] {
        let plan = plan_of(&config, extra);
        assert_eq!(plan.facts().window.request_ceiling, Some(262_144));
        assert_eq!(
            last_stated_value(&plan.built().args, "--parallel"),
            Some("2")
        );
        assert!(plan.built().args.iter().any(|a| a == flag));
        assert!(!plan.built().args.iter().any(|a| a == "--slot-full-context"));
    }
    let bad = request(KEY, "balanced", None, &["--gpu", "0,1"]);
    assert!(matches!(
        build_command(&config, &bad),
        Err(LaunchError::BasaltGpuLayout { .. })
    ));
    let good = request(
        KEY,
        "balanced",
        None,
        &["--gpu", "0,1", "--gpu-mode", "peer"],
    );
    assert!(build_command(&config, &good).is_ok());
    config
        .models
        .iter_mut()
        .find(|row| row.key == KEY)
        .unwrap()
        .profile = Some(crate::config::Profile {
        context_per_slot: Some(8_192),
        slot_policy: Some(crate::config::schema_v2::SlotPolicy::SplitEvenly),
        ..Default::default()
    });
    let plan = plan_of(&config, &[]);
    assert_eq!(
        last_stated_value(&plan.built().args, "--max-context"),
        Some("8192")
    );
    assert_eq!(plan.facts().slots.slot_context, Some(8_192));
    assert!(plan.built().args.iter().any(|a| a == "--no-kv-pool"));
}

#[test]
fn basalt_07_renders_both_count_spellings_as_max_running() {
    let root = TempDir::new("basalt-max-running");
    let mut config = row_with(&root, &["--max-running", "1"]);
    config.backends.get_mut("basalt").unwrap().program = root.join("bin/basalt");
    root.write(
        "serve/config.py",
        b"ap.add_argument(\"--kv-pool\")\nap.add_argument(\"--max-running\")",
    );
    let plan = plan_of(&config, &["--parallel=2"]);
    assert_eq!(
        last_stated_value(&plan.built().args, "--max-running"),
        Some("2")
    );
    assert!(!plan.has_option("--parallel"));
    assert_eq!(plan.facts().shape.effective_slots, Some(2));
    assert_eq!(plan.facts().window.request_ceiling, Some(262_144));
    assert!(plan.has_option("--kv-pool"));

    let single = plan_of(&config, &["--no-kv-pool"]);
    assert!(single.has_option("--kv-pool"));
    assert!(!single.has_option("--no-kv-pool"));
}

/// Basalt 0.8 builds its parser from the `[server]` table of `data/flags.toml`, so no
/// `add_argument` literal names the slot flags. Only the server table counts: the engine table
/// also has a `max-running` entry and is not the server's option set.
#[test]
fn basalt_08_reads_slot_flags_from_the_server_section_of_the_flag_table() {
    let root = TempDir::new("basalt-flag-table");
    let mut config = row_with(&root, &["--max-running", "1"]);
    config.backends.get_mut("basalt").unwrap().program = root.join("bin/basalt");
    root.write(
        "serve/config.py",
        b"SERVER_FLAGS = flag_table.load()[\"server\"]\nfor key, entry in SERVER_FLAGS.items():\n    ap.add_argument(f\"--{key}\")",
    );
    root.write(
        "data/flags.toml",
        b"[engine]\nmax-running.flag = { value = \"N\" }\n",
    );
    let legacy = plan_of(&config, &["--parallel=2"]);
    assert_eq!(
        last_stated_value(&legacy.built().args, "--parallel"),
        Some("2")
    );
    assert!(!legacy.has_option("--kv-pool"));

    root.write(
        "data/flags.toml",
        b"[engine]\nmax-running.flag = { value = \"N\" }\n\n[server]\nkv-pool.flag = { value = \"on|full|N\" }\nmax-running.flag = { value = \"N\" }\n",
    );
    let plan = plan_of(&config, &["--parallel=2"]);
    assert_eq!(
        last_stated_value(&plan.built().args, "--max-running"),
        Some("2")
    );
    assert!(!plan.has_option("--parallel"));
    assert_eq!(plan.facts().shape.effective_slots, Some(2));
    assert_eq!(plan.facts().window.request_ceiling, Some(262_144));
    assert_eq!(
        last_stated_value(&plan.built().args, "--kv-pool"),
        Some("on")
    );
    assert_eq!(
        plan.facts().shape.policy,
        None,
        "a shared pool is model-dependent"
    );

    let fixed = plan_of(&config, &["--parallel=2", "--no-kv-pool"]);
    assert_eq!(
        last_stated_value(&fixed.built().args, "--kv-pool"),
        Some("full")
    );
    assert!(!fixed.has_option("--no-kv-pool"));
    assert_eq!(
        fixed.facts().shape.policy,
        Some(crate::launch::slots::SlotPolicy::Replicated)
    );
    assert_eq!(fixed.facts().slots.slot_context, Some(262_144));

    let token_pool = plan_of(&config, &["--parallel=2", "--kv-pool", "300k"]);
    assert_eq!(
        last_stated_value(&token_pool.built().args, "--kv-pool"),
        Some("300k"),
        "an explicit floor is kept"
    );
    assert_eq!(
        token_pool
            .built()
            .args
            .iter()
            .filter(|arg| arg.as_str() == "--kv-pool")
            .count(),
        1,
        "{:?}",
        token_pool.built().args
    );
}

/// A legacy row spelling `--kv-pool=full` on a new release is read as the fixed mode once.
#[test]
fn basalt_08_reads_inline_pool_values_once() {
    let root = TempDir::new("basalt-inline-pool");
    let mut config = row_with(&root, &["--parallel", "2"]);
    config.backends.get_mut("basalt").unwrap().program = root.join("bin/basalt");
    root.write(
        "serve/config.py",
        b"SERVER_FLAGS = flag_table.load()[\"server\"]\n",
    );
    root.write(
        "data/flags.toml",
        b"[server]\nkv-pool.flag = { value = \"on|full|N\" }\nmax-running.flag = { value = \"N\" }\n",
    );
    let plan = plan_of(&config, &["--kv-pool=full"]);
    assert_eq!(
        last_stated_value(&plan.built().args, "--kv-pool"),
        Some("full")
    );
    assert_eq!(
        plan.built()
            .args
            .iter()
            .filter(|arg| arg.as_str() == "--kv-pool")
            .count(),
        1,
        "{:?}",
        plan.built().args
    );
    assert_eq!(
        plan.facts().shape.policy,
        Some(crate::launch::slots::SlotPolicy::Replicated)
    );
}
