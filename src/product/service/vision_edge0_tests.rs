//! `ProductAction::SetVision` for an Edge0 row, on the service's catalog doors with no network: "on"
//! finds the reader inside the model's folder (or the one the person names) and writes the row's
//! `mmproj` and the wrapped flag, "off" takes the flag out and keeps the key, an install that has no
//! reader program (one that predates the reader) is refused before anything is looked for, with the
//! sentence that says to reinstall Edge0, and a folder with no reader in it is refused with the code
//! that offers the file picker. The catalogs are synthetic, the folders are a few bytes in a
//! `TempDir`, and the program is a file of the name the recipe unpacks it to. The downloads are in
//! `hf::vision_hub_tests`.

use super::profile_edit_tests::Fixture;
use super::*;
use crate::testkit::{Gguf, TempDir};
use serde_json::json;

fn set_vision(key: &str, on: bool, file: Option<&Path>) -> ProductAction {
    ProductAction::SetVision {
        key: key.into(),
        on,
        file: file.map(Path::to_path_buf),
    }
}

/// A catalog whose weights are under `models`, with an Edge0 runtime whose folder is `edge0`, and
/// then `rows`.
fn catalog_over(models: &Path, edge0: &Path, rows: &str) -> String {
    format!(
        r#"# the catalog
schema = 2

[settings]
default_model = "e"
default_preset = "balanced"
default_port = 18081
model_dir = '{models}'
prompt_cache = false

[backends.edge0]
kind = "edge0"
program = '{program}'
runtime_dir = '{edge0}'

[presets.balanced]
args = []

{rows}"#,
        models = models.display(),
        edge0 = edge0.display(),
        program = edge0.join("edge0-infer").display(),
    )
}

/// The row of a folder `file` (below the models folder), with `tail` after its arguments.
fn edge0_row(key: &str, file: &str, tail: &str) -> String {
    format!(
        "[[models]]\nkey = \"{key}\"\nfile = \"{file}\"\nalias = \"{key}\"\npurpose = \"test\"\n\
         context = 131072\nquant = \"Q3_K\"\nkv = \"backend-default\"\nhint = \"test\"\n\
         backend = \"edge0\"\nbackend_kind = \"edge0\"\nbackend_runtime = \"edge0\"\n{tail}\n"
    )
}

const ARGS: &str = "args = [\"--model-option\", \"du=q8\", \"--strata-arg\", \"--vram-reserve-mib\", \
                    \"--strata-arg\", \"4096\"]";

/// The reader program in the runtime folder, where the recipe unpacks it.
fn program() -> String {
    format!(
        "edge0/edge0-strata/build/strata-vision{}",
        std::env::consts::EXE_SUFFIX
    )
}

fn run(
    fixture: &Fixture,
    action: ProductAction,
) -> Result<(serde_json::Value, String), ProductError> {
    fixture.service.run_action(action, &fixture.job())
}

fn row_of(text: &str, key: &str) -> toml::Value {
    let root: toml::Table = text.parse().expect("the catalog parses");
    root["models"]
        .as_array()
        .expect("the models")
        .iter()
        .find(|row| row["key"].as_str() == Some(key))
        .expect("the row")
        .clone()
}

fn args_of(row: &toml::Value) -> Vec<String> {
    row["args"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|arg| arg.as_str().map(str::to_owned))
        .collect()
}

/// A folder with the files the setup leaves, and a reader of the name the hub's folders use.
fn folder(tmp: &TempDir, name: &str, reader: bool) {
    tmp.write(format!("models/{name}/experts.bin"), "experts");
    tmp.write(format!("models/{name}/model-skeleton.gguf"), "skeleton");
    if reader {
        tmp.write(format!("models/{name}/mmproj-BF16.gguf"), "reader");
    }
}

/// A service whose Edge0 runtime is one the product installed: its folder is below the product's
/// `runtimes`, where the launcher judges an install by.
fn fixture(tmp: &TempDir, rows: &str) -> Fixture {
    Fixture::built(|paths| catalog_over(&tmp.join("models"), &paths.runtimes.join("edge0"), rows))
}

/// The reader program in the runtime of `fixture`, a program that can run.
fn install_reader(fixture: &Fixture) {
    let reader = fixture.paths.runtimes.join(program());
    std::fs::create_dir_all(reader.parent().expect("a folder")).expect("the folder");
    std::fs::write(&reader, "program").expect("the program");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&reader, std::fs::Permissions::from_mode(0o755))
            .expect("the mode");
    }
}

#[test]
#[cfg_attr(
    windows,
    ignore = "Windows: the expected path is a Unix one; on Windows the parts join with a backslash"
)]
fn on_takes_the_reader_inside_the_folder_and_writes_the_key_and_the_wrapped_flag() {
    let tmp = TempDir::new("set-vision-edge0");
    folder(&tmp, "Own/Folder", true);
    let fixture = fixture(&tmp, &edge0_row("e", "Own/Folder", ARGS));
    install_reader(&fixture);

    let (result, words) = run(&fixture, set_vision("e", true, None)).expect("on");

    assert_eq!(
        result,
        json!({"model": "e", "vision": "on", "changed": true})
    );
    assert_eq!(words, "Images switched on for `e`");
    let row = row_of(&fixture.text(), "e");
    assert_eq!(
        row["mmproj"].as_str(),
        tmp.join("models/Own/Folder/mmproj-BF16.gguf").to_str()
    );
    assert_eq!(
        args_of(&row),
        [
            "--model-option",
            "du=q8",
            "--strata-arg",
            "--vram-reserve-mib",
            "--strata-arg",
            "4096",
            "--strata-arg",
            "--vision"
        ],
        "the pair is appended, no word of Strata's, nothing else moves"
    );
    let on = fixture.text();

    let (result, _) = run(&fixture, set_vision("e", true, None)).expect("on again");
    assert_eq!(result["changed"], false);
    assert_eq!(
        fixture.text(),
        on,
        "on twice writes nothing, the flag is never doubled"
    );

    let (result, words) = run(&fixture, set_vision("e", false, None)).expect("off");
    assert_eq!(
        result,
        json!({"model": "e", "vision": "off", "changed": true})
    );
    assert_eq!(words, "Images switched off for `e`");
    let row = row_of(&fixture.text(), "e");
    assert_eq!(args_of(&row).len(), 6, "the pair is out and the rest stays");
    assert!(
        row.get("mmproj").is_some(),
        "the key stays: on finds the file again"
    );
    let off = fixture.text();
    assert_eq!(
        run(&fixture, set_vision("e", false, None))
            .expect("off again")
            .0["changed"],
        false
    );
    assert_eq!(fixture.text(), off);

    run(&fixture, set_vision("e", true, None)).expect("on once more");
    assert_eq!(fixture.text(), on, "the same row as the first time");
}

#[test]
fn a_hand_written_row_with_the_flag_in_the_middle_is_switched_off_and_on_in_place() {
    let tmp = TempDir::new("set-vision-edge0-hand");
    folder(&tmp, "Own/Folder", true);
    let tail = "args = [\"--strata-arg\", \"--vision\", \"--model-option\", \"du=q4\", \
                \"--strata-arg\", \"--reasoning-effort\", \"--strata-arg\", \"low\"]\n\
                mmproj = \"Own/Folder/mmproj-BF16.gguf\"";
    let fixture = fixture(&tmp, &edge0_row("e", "Own/Folder", tail));
    install_reader(&fixture);

    assert_eq!(
        run(&fixture, set_vision("e", true, None)).expect("on").0["changed"],
        false,
        "the row reads images already"
    );
    run(&fixture, set_vision("e", false, None)).expect("off");
    assert_eq!(
        args_of(&row_of(&fixture.text(), "e")),
        [
            "--model-option",
            "du=q4",
            "--strata-arg",
            "--reasoning-effort",
            "--strata-arg",
            "low"
        ]
    );
    run(&fixture, set_vision("e", true, None)).expect("on");
    let row = row_of(&fixture.text(), "e");
    assert_eq!(args_of(&row).len(), 8);
    assert_eq!(&args_of(&row)[6..], ["--strata-arg", "--vision"]);
    assert_eq!(row["mmproj"].as_str(), Some("Own/Folder/mmproj-BF16.gguf"));
}

#[test]
fn an_install_without_the_reader_program_is_refused_before_anything_is_looked_for() {
    let tmp = TempDir::new("set-vision-edge0-old");
    // no reader in the folder either: the refusal is the install's, not the missing file's
    folder(&tmp, "Own/Folder", false);
    let fixture = fixture(&tmp, &edge0_row("e", "Own/Folder", ARGS));
    let before = fixture.bytes();

    let refused = run(&fixture, set_vision("e", true, None)).unwrap_err();

    let ProductError::VisionEncoderMissing { engine, path } = &refused else {
        panic!("the install has no program: {refused}");
    };
    assert_eq!(engine, "Edge0");
    assert!(
        path.ends_with(
            Path::new("edge0")
                .join("edge0-strata")
                .join("build")
                .join(format!("strata-vision{}", std::env::consts::EXE_SUFFIX))
        ),
        "{}",
        path.display()
    );
    assert_eq!(
        refused.job_result(),
        Some(json!({"error_code": "vision_encoder_missing"}))
    );
    let words = refused.to_string();
    assert!(
        words.contains("this Edge0 install has no picture reader program")
            && words.contains("reinstall Edge0 under Engines"),
        "{words}"
    );
    assert_eq!(fixture.bytes(), before, "nothing was written");

    // off needs no program: it only takes words out of the row
    assert!(run(&fixture, set_vision("e", false, None)).is_ok());
}

#[test]
fn a_folder_with_no_reader_in_it_is_refused_with_the_code_that_offers_the_file_picker() {
    let tmp = TempDir::new("set-vision-edge0-none");
    folder(&tmp, "Own/Folder", false);
    let fixture = fixture(&tmp, &edge0_row("e", "Own/Folder", ARGS));
    install_reader(&fixture);
    let before = fixture.bytes();

    let refused = run(&fixture, set_vision("e", true, None)).unwrap_err();

    assert!(
        matches!(refused, ProductError::NoProjectorFound { .. }),
        "{refused}"
    );
    assert_eq!(
        refused.job_result(),
        Some(json!({"error_code": "no_projector_found", "model": "e"}))
    );
    assert_eq!(fixture.bytes(), before);
}

#[test]
fn the_file_the_person_names_is_the_reader_whatever_lies_in_the_folder() {
    let tmp = TempDir::new("set-vision-edge0-chosen");
    folder(&tmp, "Own/Folder", true);
    let chosen = tmp.write("elsewhere/mmproj-mine.gguf", Gguf::new().bytes());
    let fixture = fixture(&tmp, &edge0_row("e", "Own/Folder", ARGS));
    install_reader(&fixture);

    run(&fixture, set_vision("e", true, Some(&chosen))).expect("on");

    let row = row_of(&fixture.text(), "e");
    assert_eq!(row["mmproj"].as_str(), chosen.to_str());
    assert_eq!(&args_of(&row)[6..], ["--strata-arg", "--vision"]);
}

#[test]
fn the_row_the_setup_writes_for_the_shipped_pair_finds_its_pin_in_its_own_folder() {
    // The folder of the first revision holds no reader. The row (the folder, the repository) is
    // the shipped pair's, so "on" would fetch the pinned file into the folder; here the file is
    // there already (whole, by its size), so nothing is fetched and the row names it.
    let tmp = TempDir::new("set-vision-edge0-pin");
    let reader = crate::product::pairs::shipped_candidates()
        .iter()
        .find(|offer| offer.id == "edge0-145b-q3k")
        .and_then(crate::product::pairs::Offer::reader)
        .expect("the pinned reader");
    let tail = format!("model_ref = \"Edge0/Edge0-145B-q3k\"\n{ARGS}");
    let fixture = fixture(&tmp, &edge0_row("e", "Edge0/Edge0-145B-q3k", &tail));
    install_reader(&fixture);
    // the pin's file lies where the service puts a download of that repository
    let file = fixture
        .service
        .inner
        .paths
        .models
        .join("Edge0")
        .join("Edge0-145B-q3k")
        .join(&reader.file);
    std::fs::create_dir_all(file.parent().expect("the folder")).expect("the folder");
    std::fs::File::create(&file)
        .expect("the file")
        .set_len(reader.bytes)
        .expect("a length");

    run(&fixture, set_vision("e", true, None)).expect("on");

    let row = row_of(&fixture.text(), "e");
    assert_eq!(row["mmproj"].as_str(), file.to_str());
    assert_eq!(&args_of(&row)[6..], ["--strata-arg", "--vision"]);
}

#[cfg(unix)]
#[test]
fn a_reader_program_that_cannot_run_is_refused_as_the_start_would_refuse_it() {
    use std::os::unix::fs::PermissionsExt;
    let tmp = TempDir::new("set-vision-edge0-mode");
    folder(&tmp, "Own/Folder", true);
    let fixture = fixture(&tmp, &edge0_row("e", "Own/Folder", ARGS));
    install_reader(&fixture);
    let reader = fixture.paths.runtimes.join(program());
    std::fs::set_permissions(&reader, std::fs::Permissions::from_mode(0o644)).expect("the mode");
    let before = fixture.bytes();

    let refused = run(&fixture, set_vision("e", true, None)).unwrap_err();

    assert!(
        matches!(&refused, ProductError::VisionEncoderMissing { path, .. } if *path == reader),
        "{refused}"
    );
    assert_eq!(fixture.bytes(), before, "nothing was written");
}

#[test]
fn a_row_that_states_its_own_engine_directory_is_not_refused_for_the_program_of_the_install() {
    let tmp = TempDir::new("set-vision-edge0-own-dir");
    folder(&tmp, "Own/Folder", true);
    // the install has no reader program, and the row names an engine directory of its own
    let tail = "args = [\"--strata-dir\", \"/elsewhere/edge0-strata\"]";
    let fixture = fixture(&tmp, &edge0_row("e", "Own/Folder", tail));

    let (result, _) = run(&fixture, set_vision("e", true, None)).expect("on");

    assert_eq!(result["changed"], true);
    let row = row_of(&fixture.text(), "e");
    assert_eq!(&args_of(&row)[2..], ["--strata-arg", "--vision"]);
}

#[test]
fn an_install_the_product_did_not_make_is_not_refused_and_nobody_is_told_to_reinstall_it() {
    let tmp = TempDir::new("set-vision-edge0-adopted");
    folder(&tmp, "Own/Folder", true);
    // an adopted runtime: its folder is not below the product's `runtimes`, and it has no program
    let fixture = Fixture::built(|_| {
        catalog_over(
            &tmp.join("models"),
            &tmp.join("adopted"),
            &edge0_row("e", "Own/Folder", ARGS),
        )
    });

    let (result, _) = run(&fixture, set_vision("e", true, None)).expect("on");

    assert_eq!(result["changed"], true);
    assert!(fixture.text().contains("--vision"), "the row states images");
}
