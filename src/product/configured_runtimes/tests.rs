//! The engines a catalog defines as registrations (`product::configured_runtimes`): which blocks
//! count, what a version no file states looks like, and how they sit next to the state file's
//! registrations. The service that shows them in its snapshot is `service::configured_tests`.

use super::{from_config, from_text, merge};
use crate::config::Config;
use crate::product::types::{RuntimeOwnership, RuntimeRegistration};
use crate::testkit::TempDir;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

fn registration(id: &str, program: &Path, ownership: RuntimeOwnership) -> RuntimeRegistration {
    RuntimeRegistration {
        id: id.to_owned(),
        backend: "llama-cpp".to_owned(),
        label: id.to_owned(),
        version: String::new(),
        program: program.to_path_buf(),
        runtime_dir: None,
        ownership,
        source: None,
        integrity: None,
        previous: Vec::new(),
    }
}

fn ids(runtimes: &[RuntimeRegistration]) -> Vec<&str> {
    runtimes.iter().map(|runtime| runtime.id.as_str()).collect()
}

#[test]
fn a_registration_of_the_state_file_hides_the_block_with_its_id_or_the_same_engine() {
    let temp = TempDir::new("configured-merge-unit");
    let shared = temp.write("engines/shared/llama-server", "");
    let own = temp.write("engines/own/llama-server", "");
    let persisted = vec![registration("adopted", &shared, RuntimeOwnership::Adopted)];
    let configured = vec![
        registration("adopted", &own, RuntimeOwnership::Configured),
        registration("same-program", &shared, RuntimeOwnership::Configured),
        registration("other", &own, RuntimeOwnership::Configured),
    ];

    let merged = merge(persisted, configured, &BTreeSet::new());

    assert_eq!(ids(&merged), ["adopted", "other"]);
    assert_eq!(merged[0].ownership, RuntimeOwnership::Adopted);
    assert_eq!(merged[1].ownership, RuntimeOwnership::Configured);
}

#[test]
fn the_same_engine_is_the_same_kind_program_and_runtime_directory_as_written() {
    // Absolute on every platform: a path with no drive is no absolute path on Windows.
    let temp = TempDir::new("configured-same-engine");
    let program = temp.join("engines/llama/bin/llama-server");
    let persisted = |directory: Option<&str>, backend: &str| {
        let mut entry = registration("adopted", &program, RuntimeOwnership::Adopted);
        entry.id = "adopted".to_owned();
        entry.runtime_dir = directory.map(|directory| temp.join(directory));
        entry.backend = backend.to_owned();
        entry
    };
    let block = |id: &str, directory: Option<&str>| {
        let mut entry = registration(id, &program, RuntimeOwnership::Configured);
        entry.runtime_dir = directory.map(|directory| temp.join(directory));
        entry
    };
    let none = BTreeSet::new();

    // The same kind, program and folder: one engine.
    let same = merge(
        vec![persisted(Some("engines/llama"), "llama-cpp")],
        vec![block("copy", Some("engines/llama"))],
        &none,
    );
    assert_eq!(ids(&same), ["adopted"]);
    // Another runtime directory, or another kind, is another engine.
    let other_folder = merge(
        vec![persisted(Some("engines/llama"), "llama-cpp")],
        vec![block("copy", Some("engines/other"))],
        &none,
    );
    assert_eq!(ids(&other_folder), ["adopted", "copy"]);
    let other_kind = merge(
        vec![persisted(None, "vllm")],
        vec![block("copy", None)],
        &none,
    );
    assert_eq!(ids(&other_kind), ["adopted", "copy"]);
    // A program that is no absolute path is a name looked up on `PATH`: not an identity.
    let bare = PathBuf::from("llama-server");
    let mut named = registration("adopted", &bare, RuntimeOwnership::Adopted);
    named.runtime_dir = None;
    let by_name = merge(
        vec![named],
        vec![registration("copy", &bare, RuntimeOwnership::Configured)],
        &none,
    );
    assert_eq!(ids(&by_name), ["adopted", "copy"]);
}

#[test]
fn a_block_a_model_runs_on_is_hidden_by_nothing_but_its_own_id() {
    let temp = TempDir::new("configured-referenced");
    let program = temp.join("engines/llama/bin/llama-server");
    let referenced: BTreeSet<String> = ["vision".to_owned()].into_iter().collect();

    let merged = merge(
        vec![registration("adopted", &program, RuntimeOwnership::Adopted)],
        vec![
            registration("vision", &program, RuntimeOwnership::Configured),
            registration("unused", &program, RuntimeOwnership::Configured),
        ],
        &referenced,
    );

    assert_eq!(ids(&merged), ["adopted", "vision"]);
}

#[cfg(unix)]
#[test]
fn two_python_environments_on_one_system_interpreter_are_two_engines() {
    let temp = TempDir::new("configured-two-venvs");
    let system = temp.write("system/python3.14", "");
    let mut programs = Vec::new();
    for checkout in ["Strata", "PolyStrata", "Other"] {
        temp.write(format!("{checkout}/.venv/pyvenv.cfg"), "home = /usr/bin\n");
        std::fs::create_dir_all(temp.join(format!("{checkout}/.venv/bin"))).expect("bin");
        let program = temp.join(format!("{checkout}/.venv/bin/python"));
        std::os::unix::fs::symlink(&system, &program).expect("link the interpreter");
        programs.push(program);
    }
    let environment = |id: &str, program: &Path, ownership| {
        let mut entry = registration(id, program, ownership);
        entry.runtime_dir = program.ancestors().nth(3).map(Path::to_path_buf);
        entry
    };
    let persisted = vec![environment(
        "polystrata-adopted",
        &programs[1],
        RuntimeOwnership::Adopted,
    )];
    let configured = vec![
        environment("strata", &programs[0], RuntimeOwnership::Configured),
        environment("polystrata", &programs[1], RuntimeOwnership::Configured),
        environment("other", &programs[2], RuntimeOwnership::Configured),
    ];

    let merged = merge(persisted, configured, &BTreeSet::new());

    // The owner's `polystrata` is the very environment that was adopted (the same path as written),
    // and the other two are not, however alike their interpreters are underneath.
    assert_eq!(ids(&merged), ["other", "polystrata-adopted", "strata"]);
}

#[test]
fn the_blocks_of_a_catalog_that_does_not_load_are_read_from_its_own_text() {
    let temp = TempDir::new("configured-raw");
    let catalog = temp.join("inference-brain.models.toml");
    let text = format!(
        r#"
[backends.llama-cpp]
kind = "llama-cpp"
program = {absolute:?}

[backends.ninfer]
kind = "ninfer"
program = "engines/ninfer/bin/ninfer-serve"
runtime_dir = "engines/ninfer"

[backends.broken]
kind = "no-such-engine"
program = "/synthetic/x"

[backends.no-program]
kind = "vllm"
"#,
        absolute = temp
            .join("engines/llama/bin/llama-server")
            .display()
            .to_string(),
    );

    let found = from_text(&catalog, &text);

    assert_eq!(
        ids(&found),
        ["llama-cpp", "ninfer"],
        "a block with no kind or program is no engine"
    );
    assert_eq!(
        found[0].program,
        temp.join("engines/llama/bin/llama-server")
    );
    assert_eq!(
        found[1].program,
        temp.join("engines/ninfer/bin/ninfer-serve"),
        "beside the catalog"
    );
    assert_eq!(found[1].runtime_dir, Some(temp.join("engines/ninfer")));
    assert!(
        found
            .iter()
            .all(|entry| entry.ownership == RuntimeOwnership::Configured)
    );
    assert!(
        from_text(&catalog, "[backends\n").is_empty(),
        "text that is not TOML names none"
    );
}

#[cfg(unix)]
#[test]
fn a_program_reached_through_a_link_is_another_engine() {
    let temp = TempDir::new("configured-merge-link");
    let real = temp.write("engines/real/llama-server", "");
    let link = temp.join("engines/link-llama-server");
    std::os::unix::fs::symlink(&real, &link).expect("link the program");

    let merged = merge(
        vec![registration("adopted", &real, RuntimeOwnership::Adopted)],
        vec![registration(
            "via-link",
            &link,
            RuntimeOwnership::Configured,
        )],
        &BTreeSet::new(),
    );

    assert_eq!(ids(&merged), ["adopted", "via-link"]);
}

#[test]
fn the_merge_is_in_order_of_id_whoever_owns_the_entry() {
    let program = PathBuf::from("/synthetic/bin/server");
    let merged = merge(
        vec![registration(
            "zeta",
            &program.join("z"),
            RuntimeOwnership::Managed,
        )],
        vec![
            registration("beta", &program.join("b"), RuntimeOwnership::Configured),
            registration("alpha", &program.join("a"), RuntimeOwnership::Configured),
        ],
        &BTreeSet::new(),
    );

    assert_eq!(ids(&merged), ["alpha", "beta", "zeta"]);
}

#[test]
fn only_blocks_somebody_wrote_count_and_a_legacy_command_is_none() {
    let temp = TempDir::new("configured-legacy");
    let catalog = temp.join("inference-brain.models.toml");
    // The old layout names a llama.cpp folder in `[settings]`; the loader then also invents bare
    // `vllm` and `ninfer-serve` commands for the engines it supposes on `PATH`.
    let text = format!(
        r#"
[settings]
default_model = "alpha"
fallback_model = "alpha"
default_preset = "balanced"
default_port = 18081
model_dir = {models:?}
llama_cpp_dir = {legacy:?}

[[models]]
key = "alpha"
file = "alpha.gguf"
alias = "alpha"
purpose = "test"
context = 4096
quant = "Q4"
kv = "q8_0"
backend = "llama-cpp"
hint = "test"
args = []
"#,
        models = temp.join("models").display().to_string(),
        legacy = temp.join("legacy").display().to_string(),
    );
    let config = Config::load_text(&catalog, &text).expect("the legacy catalog loads");
    assert!(
        config.backends.len() > 1,
        "premise: the loader adds commands of its own: {:?}",
        config.backends.keys().collect::<Vec<_>>()
    );

    let found = from_config(&config);

    assert_eq!(ids(&found), ["llama-cpp"]);
    assert_eq!(found[0].ownership, RuntimeOwnership::Configured);
}

#[test]
fn a_version_no_file_states_is_the_empty_word_and_the_label_is_the_id() {
    let temp = TempDir::new("configured-unknown");
    let catalog = temp.join("inference-brain.models.toml");
    let text = format!(
        r#"
[settings]
default_model = "alpha"
fallback_model = "alpha"
default_preset = "balanced"
default_port = 18081
model_dir = {models:?}

[backends.ninfer-gsq]
kind = "ninfer"
program = {program:?}

[[models]]
key = "alpha"
file = "alpha.gguf"
alias = "alpha"
purpose = "test"
context = 4096
quant = "Q4"
kv = "q8_0"
backend = "ninfer"
backend_kind = "ninfer"
backend_runtime = "ninfer-gsq"
hint = "test"
args = []
"#,
        models = temp.join("models").display().to_string(),
        program = temp.join("nowhere/ninfer-serve").display().to_string(),
    );
    let config = Config::load_text(&catalog, &text).expect("the catalog loads");

    let found = from_config(&config);

    assert_eq!(found.len(), 1);
    assert_eq!(found[0].id, "ninfer-gsq");
    assert_eq!(found[0].label, "ninfer-gsq");
    assert_eq!(found[0].backend, "ninfer");
    assert_eq!(found[0].version, "");
    assert_eq!(found[0].program, temp.join("nowhere/ninfer-serve"));
}

#[test]
fn a_model_row_without_a_runtime_runs_on_the_one_that_carries_its_kind_s_name() {
    let document = crate::product::catalog::document(
        r#"
[[models]]
key = "plain"
file = "plain.gguf"
backend_kind = "ninfer"

[[models]]
key = "named"
file = "named.gguf"
backend_kind = "ninfer"
backend_runtime = "ninfer-gsq"

[[models]]
key = "legacy-name"
file = "legacy.gguf"
backend = "llama-cpp"

[[models]]
key = "stranger"
file = "stranger.gguf"
backend_kind = "no-such-engine"
"#,
    )
    .expect("a document");

    let runtime_of = |key: &str| {
        document
            .models
            .iter()
            .find(|model| model.key == key)
            .map(|model| model.runtime_id.as_str())
    };

    assert_eq!(runtime_of("plain"), Some("ninfer"));
    assert_eq!(runtime_of("named"), Some("ninfer-gsq"));
    assert_eq!(runtime_of("legacy-name"), Some("llama-cpp"));
    assert_eq!(runtime_of("stranger"), Some(""));
}

#[cfg(unix)]
#[test]
fn a_path_through_a_linked_folder_is_the_same_engine_as_the_resolved_one() {
    let temp = TempDir::new("configured-linked-folder");
    let real = temp.write("engines/real/bin/llama-server", "");
    std::os::unix::fs::symlink(temp.join("engines/real"), temp.join("engines/alias"))
        .expect("link the folder");
    // An adoption writes the folders resolved, the owner's block says what the owner wrote.
    let adopted = registration(
        "adopted",
        &real.canonicalize().expect("the program"),
        RuntimeOwnership::Adopted,
    );
    let owners = registration(
        "owners",
        &temp.join("engines/alias/bin/llama-server"),
        RuntimeOwnership::Configured,
    );

    let merged = merge(vec![adopted], vec![owners], &BTreeSet::new());

    assert_eq!(ids(&merged), ["adopted"], "one engine is shown once");
}
