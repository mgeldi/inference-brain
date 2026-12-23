//! `ProductAction::SetVision` on the service's catalog doors, with no network: the row edit of each
//! engine written through the pinned catalog, the order the reader is looked for in on this PC, the
//! refusals that leave the file byte for byte as it was, and the default of a model that was just
//! added from a file. The catalogs are synthetic, the readers are a few bytes in a `TempDir`, and
//! the Strata program is a file of that name. The downloads are in `hf::vision_hub_tests`.

use super::profile_edit_tests::Fixture;
use super::*;
use crate::product::types::{GpuDevice, HardwareInventory, ModelDraft};
use crate::testkit::{Gguf, TempDir};
use serde_json::json;

fn set_vision(key: &str, on: bool, file: Option<&Path>) -> ProductAction {
    ProductAction::SetVision {
        key: key.into(),
        on,
        file: file.map(Path::to_path_buf),
    }
}

/// A catalog whose weights are under `models`, with the llama.cpp engine and a Strata runtime
/// whose folder is `strata`, and then `rows`.
fn catalog_over(models: &Path, strata: &Path, rows: &str) -> String {
    format!(
        r#"# the catalog
schema = 2

[settings]
default_model = "{first}"
default_preset = "balanced"
default_port = 18081
model_dir = '{models}'
prompt_cache = false

[backends.llama-cpp]
kind = "llama-cpp"
program = "bin/server"

[backends.strata]
kind = "strata"
program = "bin/python"
runtime_dir = '{strata}'

[presets.balanced]
args = []

{rows}"#,
        models = models.display(),
        strata = strata.display(),
        first = rows
            .split("key = \"")
            .nth(1)
            .and_then(|rest| rest.split('"').next())
            .unwrap_or("none"),
    )
}

fn llama_row(key: &str, file: &str, tail: &str) -> String {
    format!(
        "[[models]]\nkey = \"{key}\"\nfile = \"{file}\"\nalias = \"{key}\"\npurpose = \"test\"\ncontext = 8192\n\
         quant = \"Q4\"\nkv = \"q8_0\"\nhint = \"test\"\nbackend = \"llama-cpp\"\nbackend_kind = \"llama-cpp\"\n{tail}\n"
    )
}

fn strata_row(key: &str, tail: &str) -> String {
    format!(
        "[[models]]\nkey = \"{key}\"\nfile = \"{key}.gguf\"\nalias = \"{key}\"\npurpose = \"test\"\ncontext = 8192\n\
         quant = \"Q4\"\nkv = \"int8\"\nhint = \"test\"\nbackend = \"Strata\"\nbackend_kind = \"strata\"\nbackend_runtime = \"strata\"\n{tail}\n"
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

#[test]
fn off_moves_a_raw_projector_into_the_key_and_writes_the_typed_word_only() {
    let tmp = TempDir::new("set-vision-off");
    let models = tmp.join("models");
    let reader = tmp.write("models/mm.gguf", "reader");
    let rows = llama_row(
        "vis",
        "vis.gguf",
        &format!(
            "args = [\"-t\", \"6\", \"--mmproj\", '{}', \"-ngl\", \"99\"]",
            reader.display()
        ),
    ) + &llama_row("plain", "plain.gguf", "args = [\"-t\", \"2\"]");
    let fixture = Fixture::on(&catalog_over(&models, &tmp.join("strata"), &rows));
    let plain_before = row_of(&fixture.text(), "plain");

    let (result, words) = run(&fixture, set_vision("vis", false, None)).expect("off");

    assert_eq!(
        result,
        json!({"model": "vis", "vision": "off", "changed": true})
    );
    assert_eq!(words, "Images switched off for `vis`");
    let text = fixture.text();
    let row = row_of(&text, "vis");
    assert_eq!(row["mmproj"].as_str(), reader.to_str());
    assert_eq!(args_of(&row), ["-t", "6", "-ngl", "99"]);
    assert_eq!(row["profile"]["vision"]["projector"].as_str(), Some("off"));
    assert_eq!(row_of(&text, "plain"), plain_before, "no other row moves");

    let (result, words) = run(&fixture, set_vision("vis", false, None)).expect("off again");
    assert_eq!(result["changed"], false);
    assert_eq!(
        words,
        "Images were already as asked for `vis`; nothing was changed"
    );
    assert_eq!(fixture.text(), text, "a row already off writes nothing");
}

#[test]
#[cfg_attr(
    windows,
    ignore = "Windows: the expected path is a Unix one; on Windows the parts join with a backslash"
)]
fn on_takes_the_reader_beside_the_file_and_turns_the_typed_word_back() {
    let tmp = TempDir::new("set-vision-beside");
    tmp.write("models/w/model.gguf", "model");
    let reader = tmp.write("models/w/mmproj-F16.gguf", "reader");
    tmp.write("models/w/mmproj-BF16.gguf", "a bigger reader");
    let rows = llama_row("w", "w/model.gguf", "args = [\"-t\", \"6\"]");
    let fixture = Fixture::on(&catalog_over(
        &tmp.join("models"),
        &tmp.join("strata"),
        &rows,
    ));

    let (result, _) = run(&fixture, set_vision("w", true, None)).expect("on finds it beside");
    assert_eq!(
        result,
        json!({"model": "w", "vision": "on", "changed": true})
    );
    let row = row_of(&fixture.text(), "w");
    assert_eq!(row["mmproj"].as_str(), reader.to_str(), "F16 for llama.cpp");
    assert_eq!(args_of(&row), ["-t", "6"]);
    assert!(row.get("profile").is_none(), "no typed word is invented");

    run(&fixture, set_vision("w", false, None)).expect("off");
    assert_eq!(
        row_of(&fixture.text(), "w")["profile"]["vision"]["projector"].as_str(),
        Some("off")
    );
    run(&fixture, set_vision("w", true, None)).expect("on again");
    let row = row_of(&fixture.text(), "w");
    assert_eq!(row["profile"]["vision"]["projector"].as_str(), Some("auto"));
    assert_eq!(row["mmproj"].as_str(), reader.to_str(), "off kept the file");
}

#[test]
fn the_row_s_own_reader_comes_before_the_one_beside_it_and_before_the_chosen_file() {
    let tmp = TempDir::new("set-vision-order");
    tmp.write("models/model.gguf", "model");
    let own = tmp.write("models/own.gguf", "own reader");
    tmp.write("models/mmproj-F16.gguf", "beside");
    let chosen = tmp.write("chosen.gguf", "chosen reader");
    let rows = llama_row(
        "w",
        "model.gguf",
        &format!(
            "mmproj = '{}'\nargs = []\n[models.profile.vision]\nprojector = \"off\"",
            own.display()
        ),
    );
    let fixture = Fixture::on(&catalog_over(
        &tmp.join("models"),
        &tmp.join("strata"),
        &rows,
    ));

    run(&fixture, set_vision("w", true, Some(&chosen))).expect("on");

    let row = row_of(&fixture.text(), "w");
    assert_eq!(
        row["mmproj"].as_str(),
        own.to_str(),
        "the row's own file is there"
    );
    assert_eq!(row["profile"]["vision"]["projector"].as_str(), Some("auto"));
}

#[test]
fn a_chosen_file_is_the_reader_when_nothing_else_is_there_and_a_missing_one_is_refused() {
    let tmp = TempDir::new("set-vision-chosen");
    tmp.write("models/model.gguf", "model");
    let chosen = tmp.write("elsewhere/mm.gguf", Gguf::new().bytes());
    let rows = llama_row("w", "model.gguf", "args = []");
    let fixture = Fixture::on(&catalog_over(
        &tmp.join("models"),
        &tmp.join("strata"),
        &rows,
    ));
    let before = fixture.bytes();

    let gone = tmp.join("elsewhere/gone.gguf");
    let refused = run(&fixture, set_vision("w", true, Some(&gone))).unwrap_err();
    assert!(
        matches!(refused, ProductError::ArtifactMissing { .. }),
        "{refused}"
    );
    assert_eq!(fixture.bytes(), before, "nothing was written");

    run(&fixture, set_vision("w", true, Some(&chosen))).expect("the chosen file");
    assert_eq!(
        row_of(&fixture.text(), "w")["mmproj"].as_str(),
        chosen.to_str()
    );
}

#[test]
fn a_chosen_file_is_always_taken_as_given_whatever_its_header_says() {
    // The person knows which file goes with the model; a width is too weak a fact to refuse it on
    // (a legacy LLaVA converter wrote CLIP's own).
    let tmp = TempDir::new("set-vision-chosen-width");
    tmp.write(
        "models/model.gguf",
        Gguf::new()
            .string("general.architecture", "gemma3")
            .number("gemma3.embedding_length", 5376)
            .bytes(),
    );
    let reader = |width: u64| {
        Gguf::new()
            .string("general.architecture", "clip")
            .number("clip.vision.projection_dim", width)
            .bytes()
    };
    let other_width = tmp.write("elsewhere/mm-12b.gguf", reader(3840));
    let rows = llama_row("w", "model.gguf", "args = []");
    let fixture = Fixture::on(&catalog_over(
        &tmp.join("models"),
        &tmp.join("strata"),
        &rows,
    ));

    run(&fixture, set_vision("w", true, Some(&other_width))).expect("taken as given");

    assert_eq!(
        row_of(&fixture.text(), "w")["mmproj"].as_str(),
        other_width.to_str()
    );
}

#[test]
fn nothing_found_says_so_with_a_code_and_leaves_the_file_byte_for_byte() {
    let tmp = TempDir::new("set-vision-nothing");
    tmp.write("models/model.gguf", "model");
    let rows = llama_row("w", "model.gguf", "args = []");
    let fixture = Fixture::on(&catalog_over(
        &tmp.join("models"),
        &tmp.join("strata"),
        &rows,
    ));
    let before = fixture.bytes();

    let refused = run(&fixture, set_vision("w", true, None)).unwrap_err();

    assert!(matches!(refused, ProductError::NoProjectorFound { ref key } if key == "w"));
    assert_eq!(
        refused.job_result(),
        Some(json!({"error_code": "no_projector_found", "model": "w"}))
    );
    assert!(
        refused.to_string().contains("choose its projector file"),
        "{refused}"
    );
    assert_eq!(fixture.bytes(), before);
}

#[test]
fn the_refusal_reaches_the_job_with_its_code() {
    let tmp = TempDir::new("set-vision-job");
    tmp.write("models/model.gguf", "model");
    let rows = llama_row("w", "model.gguf", "args = []");
    let fixture = Fixture::on(&catalog_over(
        &tmp.join("models"),
        &tmp.join("strata"),
        &rows,
    ));

    let id = fixture
        .service
        .dispatch(set_vision("w", true, None))
        .expect("the action is accepted");

    let ended = fixture.ended(&id);
    assert_eq!(ended.status, crate::product::JobStatus::Failed);
    assert_eq!(
        ended.result,
        Some(json!({"error_code": "no_projector_found", "model": "w"}))
    );
}

#[test]
fn strata_on_is_refused_before_anything_is_fetched_when_the_install_has_no_reader_program() {
    let tmp = TempDir::new("set-vision-encoder");
    tmp.write("models/swift.gguf", "model");
    tmp.write("models/mmproj-BF16.gguf", "reader");
    let rows = strata_row("swift", "args = [\"--pack\", \"/p\"]");
    let fixture = Fixture::on(&catalog_over(
        &tmp.join("models"),
        &tmp.join("strata"),
        &rows,
    ));
    let before = fixture.bytes();

    let refused = run(&fixture, set_vision("swift", true, None)).unwrap_err();

    let ProductError::VisionEncoderMissing { engine, path } = &refused else {
        panic!("the install has no program: {refused}");
    };
    assert!(path.ends_with(format!(
        "engine/strata-vision{}",
        std::env::consts::EXE_SUFFIX
    )));
    assert_eq!(
        refused.job_result(),
        Some(json!({"error_code": "vision_encoder_missing"}))
    );
    assert_eq!(engine, "Strata");
    assert!(
        refused
            .to_string()
            .contains("reinstall Strata under Engines"),
        "{refused}"
    );
    assert_eq!(fixture.bytes(), before);
}

/// The Muse engine refuses every image with an F16 reader, so one beside the model is passed over.
#[test]
fn a_muse_model_does_not_take_an_f16_reader_beside_it() {
    let tmp = TempDir::new("set-vision-muse-f16");
    tmp.write("models/muse.gguf", "model");
    tmp.write("models/mmproj-F16.gguf", "a much bigger reader");
    let program = format!("strata-glimmer{}", std::env::consts::EXE_SUFFIX);
    tmp.write(format!("strata/glimmer-0.1.93/{program}"), "program");
    let rows = strata_row("muse", "args = [\"--glimmer-tokenizer\", \"/p\"]");
    let fixture = Fixture::on(&catalog_over(
        &tmp.join("models"),
        &tmp.join("strata"),
        &rows,
    ));

    run(&fixture, set_vision("muse", true, None)).expect_err("F16 alone is no reader");

    tmp.write("models/mmproj-BF16.gguf", "reader");
    run(&fixture, set_vision("muse", true, None)).expect("on");
    let row = row_of(&fixture.text(), "muse");
    let reader = row["mmproj"].as_str().expect("the reader");
    assert!(reader.ends_with("mmproj-BF16.gguf"), "{reader}");
}

/// The reader a Qwen4 or a Muse model needs is the one of its own engine, not the main one's.
#[test]
fn images_of_the_other_strata_engines_ask_for_their_own_reader_program() {
    let tmp = TempDir::new("set-vision-shapes");
    tmp.write("models/swift.gguf", "model");
    tmp.write("models/mmproj-BF16.gguf", "reader");
    let suffix = std::env::consts::EXE_SUFFIX;
    tmp.write(format!("strata/engine/strata-vision{suffix}"), "main");
    for (args, folder, program) in [
        ("--qwen4-gguf", "q4-lite-0.1.93", "strata-vision"),
        ("--glimmer-tokenizer", "glimmer-0.1.93", "strata-glimmer"),
    ] {
        let rows = strata_row("swift", &format!("args = [\"{args}\", \"/p\"]"));
        let fixture = Fixture::on(&catalog_over(
            &tmp.join("models"),
            &tmp.join("strata"),
            &rows,
        ));
        let refused = run(&fixture, set_vision("swift", true, None)).unwrap_err();
        let ProductError::VisionEncoderMissing { path, .. } = &refused else {
            panic!("{args}: {refused}");
        };
        assert!(
            path.ends_with(format!("{folder}/{program}{suffix}")),
            "{path:?}"
        );
        tmp.write(format!("strata/{folder}/{program}{suffix}"), "program");
        run(&fixture, set_vision("swift", true, None)).expect("on");
        let row = row_of(&fixture.text(), "swift");
        assert!(row["mmproj"].as_str().is_some(), "{args}");
        assert!(args_of(&row).iter().any(|arg| arg == "--vision"), "{args}");
    }
}

#[test]
#[cfg_attr(
    windows,
    ignore = "Windows: the expected path is a Unix one; on Windows the parts join with a backslash"
)]
fn strata_on_with_the_program_there_writes_the_flag_its_companions_and_the_reader() {
    let tmp = TempDir::new("set-vision-strata");
    tmp.write("models/swift.gguf", "model");
    let reader = tmp.write("models/mmproj-BF16.gguf", "reader");
    tmp.write("models/mmproj-F16.gguf", "a smaller one");
    tmp.write(
        format!(
            "strata/engine/strata-vision{}",
            std::env::consts::EXE_SUFFIX
        ),
        "program",
    );
    let rows = strata_row("swift", "args = [\"--pack\", \"/p\", \"--kv\", \"int8\"]");
    let fixture = Fixture::on(&catalog_over(
        &tmp.join("models"),
        &tmp.join("strata"),
        &rows,
    ));

    run(&fixture, set_vision("swift", true, None)).expect("on");

    let row = row_of(&fixture.text(), "swift");
    assert_eq!(
        row["mmproj"].as_str(),
        reader.to_str(),
        "BF16 first for Strata"
    );
    assert_eq!(
        args_of(&row),
        [
            "--pack",
            "/p",
            "--kv",
            "int8",
            "--vision",
            "--image-max-tokens",
            "1024",
            "--vram-reserve-mib",
            "2717"
        ]
    );

    run(&fixture, set_vision("swift", false, None)).expect("off");
    let row = row_of(&fixture.text(), "swift");
    assert_eq!(
        args_of(&row),
        [
            "--pack",
            "/p",
            "--kv",
            "int8",
            "--image-max-tokens",
            "1024",
            "--vram-reserve-mib",
            "2717"
        ]
    );
    assert_eq!(row["mmproj"].as_str(), reader.to_str());
    assert!(run(&fixture, set_vision("swift", false, None)).is_ok());
}

#[test]
fn an_engine_with_no_switch_and_an_unknown_row_are_refused_and_nothing_is_written() {
    let tmp = TempDir::new("set-vision-none");
    let row = |key: &str, kind: &str| {
        format!(
            "[[models]]\nkey = \"{key}\"\nfile = \"{key}\"\nalias = \"{key}\"\ncontext = 4096\n\
             quant = \"x\"\nbackend = \"{kind}\"\nbackend_kind = \"{kind}\"\nargs = []\n\n"
        )
    };
    let rows = format!("{}{}", row("v", "vllm"), row("p", "polystrata"));
    let fixture = Fixture::on(&catalog_over(
        &tmp.join("models"),
        &tmp.join("strata"),
        &rows,
    ));
    let before = fixture.bytes();

    for key in ["v", "p"] {
        let refused = run(&fixture, set_vision(key, true, None)).unwrap_err();
        assert!(
            matches!(refused, ProductError::VisionNoSwitch { .. }),
            "{key}: {refused}"
        );
        assert_eq!(
            refused.job_result(),
            Some(json!({"error_code": "vision_no_switch"})),
            "{key}"
        );
    }

    let unknown = run(&fixture, set_vision("nope", false, None)).unwrap_err();
    assert!(
        unknown
            .to_string()
            .contains("model `nope` is not registered"),
        "{unknown}"
    );
    assert_eq!(fixture.bytes(), before);
}

#[test]
#[cfg_attr(
    windows,
    ignore = "Windows: the expected path is a Unix one; on Windows the parts join with a backslash"
)]
fn off_on_a_catalog_without_schema_2_gives_up_the_reader_key_and_on_finds_the_file_again() {
    // The typed off is a profile, which only a schema 2 catalog holds: an older one has the key
    // taken out, the file stays, and "on" finds it beside the model.
    let tmp = TempDir::new("set-vision-v1");
    tmp.write("models/w/model.gguf", "model");
    let reader = tmp.write("models/w/mmproj-F16.gguf", "reader");
    let rows = llama_row(
        "w",
        "w/model.gguf",
        &format!(
            "mmproj = '{}' # the reader\nargs = [\"-t\", \"2\"]",
            reader.display()
        ),
    );
    let v1 = catalog_over(&tmp.join("models"), &tmp.join("strata"), &rows).replacen(
        "schema = 2\n\n",
        "",
        1,
    );
    assert!(!v1.contains("schema"), "the fixture is the v1 form");
    let fixture = Fixture::on(&v1);

    let (result, _) = run(&fixture, set_vision("w", false, None)).expect("off on schema 1");

    assert_eq!(
        result,
        json!({"model": "w", "vision": "off", "changed": true})
    );
    let text = fixture.text();
    assert!(
        row_of(&text, "w").get("mmproj").is_none(),
        "the key is gone: {text}"
    );
    assert!(
        !text.contains("profile"),
        "no typed word is written: {text}"
    );
    assert!(reader.exists(), "the file stays");
    assert_eq!(
        text,
        v1.replace(
            &format!("mmproj = '{}' # the reader\n", reader.display()),
            ""
        ),
        "only the key's line went"
    );

    let (result, _) = run(&fixture, set_vision("w", true, None)).expect("on finds it beside");
    assert_eq!(
        result,
        json!({"model": "w", "vision": "on", "changed": true})
    );
    assert_eq!(
        row_of(&fixture.text(), "w")["mmproj"].as_str(),
        reader.to_str()
    );
}

#[test]
fn off_takes_a_reader_named_by_url_out_of_the_arguments() {
    let tmp = TempDir::new("set-vision-url");
    tmp.write("models/model.gguf", "model");
    let rows = llama_row(
        "w",
        "model.gguf",
        "args = [\"-t\", \"6\", \"--mmproj-url\", \"https://example.invalid/mm.gguf\", \"-ngl\", \"99\"]",
    ) + &llama_row(
        "short",
        "model.gguf",
        "args = [\"-mmu=https://example.invalid/mm.gguf\", \"-t\", \"2\"]",
    );
    let fixture = Fixture::on(&catalog_over(
        &tmp.join("models"),
        &tmp.join("strata"),
        &rows,
    ));

    for key in ["w", "short"] {
        let (result, _) = run(&fixture, set_vision(key, false, None)).expect("off");
        assert_eq!(
            result["changed"], true,
            "{key}: the model no longer reads images"
        );
    }

    let text = fixture.text();
    assert_eq!(args_of(&row_of(&text, "w")), ["-t", "6", "-ngl", "99"]);
    assert_eq!(args_of(&row_of(&text, "short")), ["-t", "2"]);
    assert!(
        row_of(&text, "w").get("profile").is_none(),
        "there was no key to type off"
    );
    let (again, _) = run(&fixture, set_vision("w", false, None)).expect("off again");
    assert_eq!(again["changed"], false);
}

#[test]
fn a_row_that_names_a_reader_both_ways_gives_up_the_url_and_types_the_key_off() {
    let tmp = TempDir::new("set-vision-url-key");
    tmp.write("models/model.gguf", "model");
    let rows = llama_row(
        "w",
        "model.gguf",
        "mmproj = \"mm.gguf\"\nargs = [\"--mmproj-url\", \"u\", \"-t\", \"2\"]",
    );
    let fixture = Fixture::on(&catalog_over(
        &tmp.join("models"),
        &tmp.join("strata"),
        &rows,
    ));

    run(&fixture, set_vision("w", false, None)).expect("off");

    let row = row_of(&fixture.text(), "w");
    assert_eq!(args_of(&row), ["-t", "2"]);
    assert_eq!(row["mmproj"].as_str(), Some("mm.gguf"));
    assert_eq!(row["profile"]["vision"]["projector"].as_str(), Some("off"));
}

#[test]
fn a_validator_that_refuses_leaves_the_catalog_as_it_was() {
    struct Reject;
    impl CatalogValidator for Reject {
        fn validate(&self, _candidate: &Path) -> Result<(), Cause> {
            Err(Cause::message("error: the validator said no"))
        }
    }
    let tmp = TempDir::new("set-vision-validator");
    let rows = llama_row("w", "w.gguf", "mmproj = \"mm.gguf\"\nargs = []");
    let text = catalog_over(&tmp.join("models"), &tmp.join("strata"), &rows);
    let fixture = Fixture::with_validator(&text, Arc::new(Reject));
    let before = fixture.bytes();

    let refused = run(&fixture, set_vision("w", false, None)).unwrap_err();

    assert!(
        refused.to_string().contains("the validator said no"),
        "{refused}"
    );
    assert_eq!(fixture.bytes(), before);
}

// --- the default of a model added from a file ----------------------------------------------------------

/// A service on an empty root whose llama.cpp engine is adopted, with a 24 GiB card.
fn adopted_service(tmp: &TempDir, card_mib: u64) -> ProductService {
    let service = ProductService::open_with_validator(
        ProductPaths::from_root(tmp.join("app")),
        "unused-control-binary".into(),
        Arc::new(super::profile_edit_tests::AcceptAll),
    )
    .expect("a service");
    let job = service.inner.jobs.create("adopt", tmp.join("job.log"));
    let program = tmp.write("llama/llama-server", "not a program");
    service
        .run_action(
            ProductAction::AdoptRuntime {
                registration: crate::product::types::RuntimeRegistration {
                    id: "llama-cpp".into(),
                    backend: "llama-cpp".into(),
                    label: "llama.cpp".into(),
                    version: "1".into(),
                    program,
                    runtime_dir: None,
                    ownership: crate::product::types::RuntimeOwnership::Adopted,
                    source: None,
                    integrity: None,
                    previous: Vec::new(),
                },
            },
            &job,
        )
        .expect("the engine is adopted");
    service.inner.snapshot.lock_recover().hardware = HardwareInventory {
        gpu: vec![GpuDevice {
            name: "Test card".into(),
            memory_mib: Some(card_mib),
            driver: None,
            compute_cap: None,
        }],
        memory_bytes: Some(64 * 1024 * 1024 * 1024),
        ..HardwareInventory::default()
    };
    service
}

/// A GGUF whose template names an image part and whose header sizes a cache.
fn seeing_model() -> Vec<u8> {
    Gguf::new()
        .string("general.architecture", "widget")
        .string("tokenizer.chat_template", "{{ '<start_of_image>' }}")
        .number("widget.context_length", 8192)
        .number("widget.block_count", 32)
        .number("widget.embedding_length", 4096)
        .number("widget.attention.head_count", 32)
        .number("widget.attention.head_count_kv", 8)
        .bytes()
}

fn register(service: &ProductService, tmp: &TempDir, key: &str, file: &Path) -> serde_json::Value {
    let job = service.inner.jobs.create("register", tmp.join("job.log"));
    let draft = ModelDraft {
        key: key.into(),
        display_name: key.into(),
        backend: "llama-cpp".into(),
        runtime_id: "llama-cpp".into(),
        artifact: file.to_path_buf(),
        model_ref: None,
        context: 8192,
        fields: json!({}),
    };
    service
        .run_action(ProductAction::RegisterModel { draft }, &job)
        .expect("the file is registered")
        .0
}

#[test]
#[cfg_attr(
    windows,
    ignore = "Windows: the expected path is a Unix one; on Windows the parts join with a backslash"
)]
fn a_file_added_with_its_reader_beside_it_gets_images_when_the_reader_fits_easily() {
    let tmp = TempDir::new("register-vision-on");
    let service = adopted_service(&tmp, 24 * 1024);
    let model = tmp.write("models/seer/model.gguf", seeing_model());
    let reader = tmp.write("models/seer/mmproj-F16.gguf", "a small reader");

    let result = register(&service, &tmp, "seer", &model);

    assert_eq!(result["vision"], "on", "{result}");
    let text = std::fs::read_to_string(service.catalog_path()).expect("the catalog");
    assert_eq!(row_of(&text, "seer")["mmproj"].as_str(), reader.to_str());
}

#[test]
fn a_reader_that_does_not_fit_easily_is_left_off_and_the_row_is_written_as_it_was() {
    let tmp = TempDir::new("register-vision-off");
    // A card of 3 GiB: the 2 GiB allowance and the cache alone leave a reader no room.
    let service = adopted_service(&tmp, 3 * 1024);
    let model = tmp.write("models/seer/model.gguf", seeing_model());
    tmp.write("models/seer/mmproj-F16.gguf", "a small reader");

    let result = register(&service, &tmp, "seer", &model);

    assert_eq!(result["vision"], "off", "{result}");
    let text = std::fs::read_to_string(service.catalog_path()).expect("the catalog");
    assert!(
        row_of(&text, "seer").get("mmproj").is_none(),
        "nothing was attached"
    );
}

#[test]
fn a_reader_that_is_another_models_is_not_attached_whatever_the_template_says() {
    let tmp = TempDir::new("register-vision-other");
    let service = adopted_service(&tmp, 24 * 1024);
    let model = tmp.write("models/all/gemma-3-27b-it-Q4_K_M.gguf", seeing_model());
    // Readers of other models in the same folder are not this model's.
    tmp.write("models/all/mmproj-gemma-3-12b-it-F16.gguf", "12b reader");
    tmp.write("models/all/mmproj-Qwen3-VL-8B-F16.gguf", "qwen reader");

    let result = register(&service, &tmp, "gemma", &model);

    assert_eq!(result, json!({"model": "gemma"}));
    let text = std::fs::read_to_string(service.catalog_path()).expect("the catalog");
    assert!(row_of(&text, "gemma").get("mmproj").is_none());
}

#[test]
#[cfg_attr(
    windows,
    ignore = "Windows: the expected path is a Unix one; on Windows the parts join with a backslash"
)]
fn a_reader_named_for_the_model_is_attached_whatever_width_its_header_states() {
    let tmp = TempDir::new("register-vision-width");
    let service = adopted_service(&tmp, 24 * 1024);
    let model = tmp.write("models/seer/model.gguf", seeing_model());
    // The model's embeddings are 4096 wide (`seeing_model`); this reader states 768, as a legacy
    // converter writes CLIP's own width, and it is the only one beside the model.
    let reader = tmp.write(
        "models/seer/mmproj-F16.gguf",
        Gguf::new()
            .string("general.architecture", "clip")
            .number("clip.vision.projection_dim", 768)
            .bytes(),
    );

    let result = register(&service, &tmp, "seer", &model);

    assert_eq!(result["vision"], "on", "{result}");
    let text = std::fs::read_to_string(service.catalog_path()).expect("the catalog");
    assert_eq!(row_of(&text, "seer")["mmproj"].as_str(), reader.to_str());
}

#[test]
fn a_file_with_no_reader_beside_it_gets_no_word_and_nothing_is_fetched() {
    let tmp = TempDir::new("register-vision-none");
    let service = adopted_service(&tmp, 24 * 1024);
    let model = tmp.write("models/seer/model.gguf", seeing_model());

    let result = register(&service, &tmp, "seer", &model);

    assert_eq!(
        result,
        json!({"model": "seer"}),
        "the switch is live and \"on\" will look for it"
    );
}
