//! What the launches of Strata's separate engines hand their adapters: the Muse engine its file,
//! its tokenizer and the drafter beside the weights, and both engines the picture reader a row
//! with images states.

use super::{model_mut, request, strata_config, strings};
use crate::backends::strata_setup::RESULT;
use crate::backends::{strata_glimmer as glimmer, strata_qwen4 as qwen};
use crate::config::Config;
use crate::launch::LaunchCommand;
use crate::launch::argv::{has_option, last_stated_value};
use crate::launcher::build_command;
use crate::testkit::TempDir;
use std::path::{Path, PathBuf};

const KEY: &str = "llama-test";

fn built(config: &Config, extra: &[&str]) -> LaunchCommand {
    build_command(config, &request(KEY, "balanced", Some(18082), extra)).unwrap()
}

fn path_of(command: &LaunchCommand, option: &str) -> Option<PathBuf> {
    last_stated_value(&command.args, option).map(PathBuf::from)
}

fn muse(root: &TempDir) -> Config {
    let mut config = strata_config(root);
    let row = model_mut(&mut config, KEY);
    row.file = "muse/Muse-Glimmer-1.5-30B-abliterated-Q4_K_M.gguf".into();
    row.mmproj = Some("muse/mmproj.gguf".into());
    row.context = 65_536;
    row.args = strings(&[glimmer::TOKENIZER, "/tok"]);
    config
}

#[test]
fn a_muse_row_starts_its_own_engine_with_the_drafter_beside_the_weights() {
    let root = TempDir::new("strata-muse");
    let config = muse(&root);
    let plain = built(&config, &[]);
    assert!(glimmer::launched(&plain.args));
    assert_eq!(
        path_of(&plain, "--engine-exe"),
        Some(glimmer::program(
            &root.join("runtime").join(glimmer::DIRECTORY)
        ))
    );
    assert_eq!(path_of(&plain, "--tokenizer"), Some("/tok".into()));
    for absent in ["--draft", "--mmproj", glimmer::TOKENIZER, "--pack"] {
        assert!(!has_option(&plain.args, absent), "{absent}");
    }
    root.write("models/muse/dflash-Muse-Glimmer-1.5-30B-Q4_K_M.gguf", b"x");
    assert_eq!(
        path_of(&built(&config, &[]), "--draft"),
        Some(root.join("models/muse/dflash-Muse-Glimmer-1.5-30B-Q4_K_M.gguf"))
    );
}

#[test]
fn a_muse_row_reads_images_through_its_projector_and_no_reader_program() {
    let root = TempDir::new("strata-muse-images");
    let mut config = muse(&root);
    (model_mut(&mut config, KEY).args).extend(strings(&["--vision", "--image-max-tokens", "1024"]));
    let command = built(&config, &[]);
    assert!(has_option(&command.args, "--vision"));
    assert_eq!(
        path_of(&command, "--mmproj"),
        Some(config.settings.model_dir.join("muse/mmproj.gguf"))
    );
    assert!(!has_option(&command.args, "--vision-exe"));
    model_mut(&mut config, KEY).mmproj = None;
    build_command(&config, &request(KEY, "balanced", Some(18082), &[])).unwrap_err();
}

/// A model Strata's own setup prepared starts from the setup's result, whatever the file is, and
/// takes the row's sampling; the placement is the setup's.
#[test]
fn a_model_of_stratas_own_setup_starts_from_its_result() {
    let root = TempDir::new("strata-own-setup");
    let mut config = strata_config(&root);
    let row = model_mut(&mut config, KEY);
    row.file = "new/Released-Tomorrow-Compact.strata".into();
    row.args = strings(&[RESULT, "/m/start.json", "--vision", "--temperature", "0.7"]);
    let command = built(&config, &[]);
    assert_eq!(
        path_of(&command, "--setup-result"),
        Some("/m/start.json".into())
    );
    assert!(
        path_of(&command, "--model")
            .is_some_and(|file| file.ends_with("Released-Tomorrow-Compact.strata"))
    );
    assert_eq!(
        path_of(&command, "--components"),
        Some(root.join("runtime/components"))
    );
    assert_eq!(
        last_stated_value(&command.args, "--temperature"),
        Some("0.7")
    );
    assert!(crate::launch::vision::setup_reads(&command.args));
    assert!(!has_option(&command.args, "--pack") && !has_option(&command.args, RESULT));
    let refused = request(KEY, "balanced", Some(18082), &["--expert-cache", "auto"]);
    build_command(&config, &refused).unwrap_err();
}

/// An option of the main engine is refused and never dropped.
#[test]
fn a_muse_row_refuses_an_option_its_engine_does_not_have() {
    let root = TempDir::new("strata-muse-refused");
    let config = muse(&root);
    let refused = build_command(
        &config,
        &request(KEY, "balanced", Some(18082), &["--expert-cache", "auto"]),
    );
    refused.unwrap_err();
}

/// An edited pack has the tier of the released one and must not overwrite its conversion.
#[test]
fn a_qwen4_pack_of_another_edition_reads_its_own_conversion_and_the_components_reader() {
    let root = TempDir::new("strata-qwen4-edition");
    let mut config = strata_config(&root);
    let name = "Qwen4-35B-A3B-Balanced-v3-abliterated";
    let row = model_mut(&mut config, KEY);
    row.file = format!("{name}.strata");
    row.mmproj = Some("mmproj.gguf".into());
    row.args = strings(&["--vision", "--image-max-tokens", "1024"]);
    let own = format!("models/{name}.converted");
    for member in [
        "Balanced.gguf",
        "profile.bin",
        "pack/native_experts.txt",
        "pack/tokenizer/vocab.json",
    ] {
        root.write(format!("{own}/main/balanced/{member}"), b"x");
    }
    let command = built(&config, &[]);
    assert_eq!(path_of(&command, "--models-folder"), Some(root.join(own)));
    assert_eq!(
        last_stated_value(&command.args, "--build"),
        Some("Balanced")
    );
    assert_eq!(
        path_of(&command, "--vision-exe"),
        Some(qwen::reader(&root.join("runtime").join(qwen::DIRECTORY)))
    );
    assert_eq!(
        path_of(&command, "--mmproj").as_deref(),
        Some(Path::new(&config.settings.model_dir.join("mmproj.gguf")))
    );
}
