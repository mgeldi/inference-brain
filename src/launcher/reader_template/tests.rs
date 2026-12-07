//! The picture reader of Edge0's launch template: what `check` refuses before a start, and what
//! `apply` writes right before the spawn. The templates are copies of upstream's own files
//! (`tests/fixtures/edge0/`, Edge0 v0.2.0). Synthetic: a folder of the test's own stands in for the
//! product's `runtimes` folder, the reader program is a placeholder file, and nothing is started.

use super::{
    Foreign, Host, VisionObject, apply_in, check_in, edit, engine_dir_of, left_alone_words,
    missing_program,
};
use crate::backends::builds::EngineBuilds;
use crate::config::{Config, parse_config};
use crate::launch::plan::{LaunchPlan, LaunchRole};
use crate::launch::vision::reads;
use crate::launch::vision_spellings_tests::SPELLINGS;
use crate::launch::{LaunchCommand, LaunchError, LaunchRequest};
use crate::launcher::build_command;
use crate::testkit::{TempDir, isolate_cache_dirs, toml_path};
use serde_json::{Map, Value, json};
use std::path::PathBuf;

const TEMPLATE_145B: &str = include_str!("../../../tests/fixtures/edge0/edge0-145b.json");
const TEMPLATE_120B: &str = include_str!("../../../tests/fixtures/edge0/edge0-120b.json");
const KEY: &str = "edge0-test";
const READER_FILE: &str = "Edge0-145B-q3k/mmproj-BF16.gguf";

/// A product data folder of the test's own: the runtime of an install with the two upstream
/// templates, and a models folder with the reader file.
struct World {
    root: TempDir,
}

impl World {
    fn new() -> Self {
        let world = Self {
            root: TempDir::new("reader-template"),
        };
        let runtime = world.runtime();
        world
            .root
            .write("data/runtimes/edge0/0.2.0/edge0-infer", b"serve");
        for (name, text) in [("edge0-145b", TEMPLATE_145B), ("edge0-120b", TEMPLATE_120B)] {
            let template = format!("edge0-strata/edge0/models/{name}.json");
            std::fs::create_dir_all(runtime.join(&template).parent().unwrap()).unwrap();
            std::fs::write(runtime.join(template), text).unwrap();
        }
        world.root.write(format!("models/{READER_FILE}"), b"reader");
        world
    }

    fn runtimes(&self) -> PathBuf {
        self.root.join("data/runtimes")
    }

    fn runtime(&self) -> PathBuf {
        self.root.join("data/runtimes/edge0/0.2.0")
    }

    fn template(&self, name: &str) -> PathBuf {
        let relative = format!("edge0-strata/edge0/models/{name}.json");
        self.runtime().join(relative)
    }

    fn text(&self, name: &str) -> String {
        std::fs::read_to_string(self.template(name)).unwrap()
    }

    /// The reader program of the install, where `suffix` says a program's file ends.
    fn put_program(&self, suffix: &str) -> PathBuf {
        let program = self
            .runtime()
            .join("edge0-strata")
            .join("build/strata-vision");
        let mut file = program.into_os_string();
        file.push(suffix);
        let program = PathBuf::from(file);
        std::fs::create_dir_all(program.parent().unwrap()).unwrap();
        std::fs::write(&program, b"reader program").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        program
    }

    fn host(&self) -> Host {
        Host {
            runtimes: Some(self.runtimes()),
            exe_suffix: std::env::consts::EXE_SUFFIX,
        }
    }

    /// The catalog: one Edge0 row of this world's install, with `args` as its arguments and the
    /// reader file named.
    fn config(&self, args: &[&str]) -> Config {
        let list: Vec<String> = args.iter().map(|arg| format!("{arg:?}")).collect();
        let catalog = format!(
            r#"
[settings]
default_model = "{KEY}"
model_dir = {models}
default_port = 18080
default_preset = "balanced"

[backends.edge0]
kind = "edge0"
program = {program}

[presets.balanced]
args = []

[[models]]
key = "{KEY}"
file = "Edge0-145B-q3k"
alias = "edge0_145b"
purpose = "test"
context = 65536
quant = "Q3_K"
kv = "int8"
backend = "edge0"
backend_kind = "edge0"
hint = "Synthetic fixture"
mmproj = "{READER_FILE}"
args = [{args}]
"#,
            models = toml_path(&self.root.join("models")),
            program = toml_path(&self.runtime().join("edge0-infer")),
            args = list.join(", "),
        );
        let mut config = parse_config(&catalog).unwrap();
        isolate_cache_dirs(&mut config, &self.root);
        config
    }

    fn command(&self, config: &Config) -> LaunchCommand {
        build_command(config, &request(&[])).unwrap()
    }
}

fn request(extra: &[&str]) -> LaunchRequest {
    LaunchRequest {
        model: KEY.to_owned(),
        preset: "balanced".to_owned(),
        port: None,
        extra_args: extra.iter().map(ToString::to_string).collect(),
    }
}

const IMAGES: [&str; 2] = ["--strata-arg", "--vision"];

fn object_of(text: &str) -> Map<String, Value> {
    serde_json::from_str(text).unwrap()
}

fn keys(map: &Map<String, Value>) -> Vec<&str> {
    map.keys().map(String::as_str).collect()
}

/// A path as the object holds it: absolute, in the separators of the system (`std::path::absolute`
/// turns the `/` of a joined name into `\` on Windows).
fn absolute(path: &std::path::Path) -> String {
    std::path::absolute(path)
        .unwrap()
        .to_string_lossy()
        .into_owned()
}

/// The `vision` object a launch of this world's row writes, as the path joins make it.
fn expected(world: &World, suffix: &str) -> Value {
    let program = world.put_program(suffix);
    let model = world.root.join("models").join("Edge0-145B-q3k");
    json!({
        "exe": absolute(&program),
        "mmproj": absolute(&world.root.join("models").join(READER_FILE)),
        "model": absolute(&model.join("model-skeleton.gguf")),
        "gpu": false,
        "max_tokens": 1024,
    })
}

#[test]
fn the_template_gains_the_exact_object_and_keeps_every_other_key_in_order() {
    let world = World::new();
    let wanted = expected(&world, std::env::consts::EXE_SUFFIX);
    let config = world.config(&IMAGES);
    apply_in(&config, &world.command(&config), &world.host()).unwrap();

    for (name, upstream) in [("edge0-145b", TEMPLATE_145B), ("edge0-120b", TEMPLATE_120B)] {
        let before = object_of(upstream);
        let after = object_of(&world.text(name));
        assert_eq!(after["vision"], wanted, "{name}");
        let mut order = keys(&before);
        order.push("vision");
        assert_eq!(
            keys(&after),
            order,
            "{name}: every key stays and the new one comes last"
        );
        for (key, value) in &before {
            assert_eq!(&after[key], value, "{name}: {key}");
        }
    }
}

#[test]
fn the_object_goes_again_and_the_file_is_upstreams_once_more() {
    let world = World::new();
    expected(&world, std::env::consts::EXE_SUFFIX);
    let on = world.config(&IMAGES);
    apply_in(&on, &world.command(&on), &world.host()).unwrap();
    assert!(world.text("edge0-145b").contains("\"vision\""));

    let off = world.config(&[]);
    apply_in(&off, &world.command(&off), &world.host()).unwrap();
    // Taking the key out gives upstream's bytes back: the writer's format is upstream's (two
    // spaces, the key order, a closing newline), so a template that was never switched on is
    // never rewritten and one that was is as it shipped.
    assert_eq!(world.text("edge0-145b"), TEMPLATE_145B);
    assert_eq!(world.text("edge0-120b"), TEMPLATE_120B);
}

#[test]
fn a_template_that_is_as_wanted_is_not_written() {
    let world = World::new();
    let wanted = expected(&world, std::env::consts::EXE_SUFFIX);
    let config = world.config(&IMAGES);
    let command = world.command(&config);

    // The same content in another layout: a rewrite would turn it back into the writer's form.
    let mut compact = object_of(TEMPLATE_145B);
    compact.insert("vision".to_owned(), wanted);
    let compact = serde_json::to_string(&compact).unwrap();
    std::fs::write(world.template("edge0-145b"), &compact).unwrap();
    apply_in(&config, &command, &world.host()).unwrap();
    assert_eq!(world.text("edge0-145b"), compact);

    // And a template with no key for a launch that wants none.
    let quiet = world.config(&[]);
    std::fs::write(
        world.template("edge0-120b"),
        "{\"model_name\":\"edge0-120b\"}",
    )
    .unwrap();
    apply_in(&quiet, &world.command(&quiet), &world.host()).unwrap();
    assert_eq!(world.text("edge0-120b"), "{\"model_name\":\"edge0-120b\"}");
}

#[test]
fn a_different_object_is_replaced_in_its_place() {
    let world = World::new();
    expected(&world, std::env::consts::EXE_SUFFIX);
    let mut stale = object_of(TEMPLATE_145B);
    stale.insert("vision".to_owned(), json!({"exe": "/old", "gpu": true}));
    stale.insert("trailing".to_owned(), json!(1));
    std::fs::write(
        world.template("edge0-145b"),
        serde_json::to_string_pretty(&stale).unwrap(),
    )
    .unwrap();
    let config = world.config(&IMAGES);
    apply_in(&config, &world.command(&config), &world.host()).unwrap();

    let after = object_of(&world.text("edge0-145b"));
    let order = keys(&after);
    assert_eq!(order.last(), Some(&"trailing"));
    assert_eq!(order.iter().filter(|key| **key == "vision").count(), 1);
    assert_eq!(after["vision"]["max_tokens"], 1024);
    assert_eq!(after["vision"]["gpu"], false);
}

#[test]
fn a_template_that_is_not_there_is_skipped_and_the_others_are_written() {
    let world = World::new();
    expected(&world, std::env::consts::EXE_SUFFIX);
    std::fs::remove_file(world.template("edge0-120b")).unwrap();
    let config = world.config(&IMAGES);
    apply_in(&config, &world.command(&config), &world.host()).unwrap();
    assert!(world.text("edge0-145b").contains("\"vision\""));
    assert!(!world.template("edge0-120b").exists());
}

#[test]
fn a_template_that_cannot_be_used_leaves_the_others_as_they_were() {
    let world = World::new();
    expected(&world, std::env::consts::EXE_SUFFIX);
    std::fs::write(world.template("edge0-120b"), "[1, 2]").unwrap();
    let config = world.config(&IMAGES);
    let error = apply_in(&config, &world.command(&config), &world.host()).unwrap_err();
    assert!(
        matches!(&error, LaunchError::ReaderTemplateParse { path, .. } if *path == world.template("edge0-120b")),
        "{error:?}"
    );
    assert!(
        error.to_string().contains("is not a JSON object"),
        "{error}"
    );
    assert_eq!(
        world.text("edge0-145b"),
        TEMPLATE_145B,
        "nothing was written"
    );
}

#[test]
fn the_write_leaves_no_temporary_file_beside_the_template() {
    let world = World::new();
    expected(&world, std::env::consts::EXE_SUFFIX);
    let config = world.config(&IMAGES);
    apply_in(&config, &world.command(&config), &world.host()).unwrap();
    let mut files: Vec<String> = std::fs::read_dir(world.template("edge0-145b").parent().unwrap())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    files.sort();
    assert_eq!(files, ["edge0-120b.json", "edge0-145b.json"]);
}

#[test]
fn a_runtime_outside_the_products_folder_is_not_written_or_checked() {
    let world = World::new();
    let config = world.config(&IMAGES);
    let command = world.command(&config);
    // The product's folder is somewhere else: this install is an adopted one.
    let elsewhere = Host {
        runtimes: Some(world.root.join("other/runtimes")),
        exe_suffix: std::env::consts::EXE_SUFFIX,
    };
    apply_in(&config, &command, &elsewhere).unwrap();
    check_in(&config, &command, &elsewhere).unwrap();
    assert_eq!(world.text("edge0-145b"), TEMPLATE_145B);

    // No data root named at all: nothing is the product's.
    let nowhere = Host {
        runtimes: None,
        exe_suffix: std::env::consts::EXE_SUFFIX,
    };
    apply_in(&config, &command, &nowhere).unwrap();
    assert_eq!(world.text("edge0-145b"), TEMPLATE_145B);
}

#[test]
fn a_launch_that_states_its_own_engine_directory_is_left_alone() {
    let world = World::new();
    let config = world.config(&[
        IMAGES[0],
        IMAGES[1],
        "--strata-dir",
        "/elsewhere/edge0-strata",
    ]);
    let command = world.command(&config);
    apply_in(&config, &command, &world.host()).unwrap();
    check_in(&config, &command, &world.host()).unwrap();
    assert_eq!(world.text("edge0-145b"), TEMPLATE_145B);
}

#[test]
fn a_preview_writes_nothing() {
    let world = World::new();
    expected(&world, std::env::consts::EXE_SUFFIX);
    let config = world.config(&IMAGES);
    // `ib dry-run` and the plan of a profile: the plan, the checks, never `apply`.
    let plan = LaunchPlan::resolve(
        &config,
        &crate::backends::builds::EngineBuilds::static_only(),
        &request(&[]),
        LaunchRole::Preview,
    )
    .unwrap();
    check_in(&config, plan.built(), &world.host()).unwrap();
    assert_eq!(world.text("edge0-145b"), TEMPLATE_145B);
    assert_eq!(world.text("edge0-120b"), TEMPLATE_120B);
}

#[test]
#[cfg_attr(
    windows,
    ignore = "Windows: the path joins with a backslash, so the reader program is named with mixed separators"
)]
fn a_start_that_states_images_names_the_missing_program() {
    let world = World::new();
    let config = world.config(&IMAGES);
    let command = world.command(&config);
    let error = check_in(&config, &command, &world.host()).unwrap_err();
    let program = world.runtime().join("edge0-strata").join(format!(
        "build/strata-vision{}",
        std::env::consts::EXE_SUFFIX
    ));
    match &error {
        LaunchError::ReaderProgramMissing {
            model,
            engine,
            program: named,
        } => {
            assert_eq!((model.as_str(), *engine), (KEY, "Edge0"));
            assert_eq!(named, &program);
        }
        other => panic!("{other:?}"),
    }
    let words = error.to_string();
    assert!(words.contains(&program.display().to_string()), "{words}");
    assert!(words.contains("reinstall Edge0 under Engines"), "{words}");
    assert!(words.contains("Reinstall the tested version"), "{words}");
    assert!(words.contains("switch images off"), "{words}");
    assert_eq!(
        error.path().as_deref(),
        Some(program.display().to_string().as_str())
    );
}

#[test]
fn a_start_that_states_images_names_the_missing_reader_file() {
    let world = World::new();
    world.put_program(std::env::consts::EXE_SUFFIX);
    let config = world.config(&IMAGES);
    let command = world.command(&config);
    check_in(&config, &command, &world.host()).unwrap();

    let file = world.root.join("models").join(READER_FILE);
    std::fs::remove_file(&file).unwrap();
    let error = check_in(&config, &command, &world.host()).unwrap_err();
    assert!(
        matches!(&error, LaunchError::ReaderFileMissing { file: named, .. } if *named == file),
        "{error:?}"
    );
    let words = error.to_string();
    assert!(words.contains("mmproj-BF16.gguf"), "{words}");
    assert!(words.contains("switch images on again"), "{words}");
    assert!(words.contains("or switch images off"), "{words}");
}

#[test]
fn a_start_that_states_no_images_needs_neither() {
    let world = World::new();
    let config = world.config(&[]);
    check_in(&config, &world.command(&config), &world.host()).unwrap();
}

#[cfg(unix)]
#[test]
fn a_reader_program_that_cannot_run_counts_as_missing() {
    use std::os::unix::fs::PermissionsExt;
    let world = World::new();
    let program = world.put_program("");
    std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o644)).unwrap();
    let config = world.config(&IMAGES);
    let error = check_in(&config, &world.command(&config), &world.host()).unwrap_err();
    assert!(
        matches!(error, LaunchError::ReaderProgramMissing { .. }),
        "{error:?}"
    );
}

#[test]
fn a_windows_install_names_the_exe_and_the_object_keeps_its_backslashes() {
    // The program of a Windows install carries `.exe`, in the check and in the object.
    let world = World::new();
    let program = world.put_program(".exe");
    let config = world.config(&IMAGES);
    let command = world.command(&config);
    let windows = Host {
        runtimes: Some(world.runtimes()),
        exe_suffix: ".exe",
    };
    check_in(&config, &command, &windows).unwrap();
    apply_in(&config, &command, &windows).unwrap();
    let written = object_of(&world.text("edge0-145b"));
    assert_eq!(written["vision"]["exe"], absolute(&program).as_str());
    assert!(program.to_string_lossy().ends_with("strata-vision.exe"));
    let without = Host {
        runtimes: Some(world.runtimes()),
        exe_suffix: "",
    };
    assert!(matches!(
        check_in(&config, &command, &without),
        Err(LaunchError::ReaderProgramMissing { .. })
    ));

    // A Windows path in the object is a JSON string with escaped backslashes, a space in the
    // folder stays one, and it reads back as the same text.
    let object = VisionObject {
        exe: r"C:\Users\me\AppData\Local\InferenceBrain\runtimes\edge0\0.2.0\edge0-strata\build\strata-vision.exe"
            .to_owned(),
        mmproj: r"D:\My Models\Edge0-145B-q3k\mmproj-BF16.gguf".to_owned(),
        model: r"D:\My Models\Edge0-145B-q3k\model-skeleton.gguf".to_owned(),
        gpu: false,
        max_tokens: 1024,
    };
    let text = edit(TEMPLATE_145B, Some(&object)).unwrap().unwrap();
    assert!(
        text.contains(
            r#""exe": "C:\\Users\\me\\AppData\\Local\\InferenceBrain\\runtimes\\edge0\\0.2.0\\edge0-strata\\build\\strata-vision.exe""#
        ),
        "{text}"
    );
    assert!(text.contains(r#""mmproj": "D:\\My Models\\Edge0-145B-q3k\\mmproj-BF16.gguf""#));
    let back = object_of(&text);
    assert_eq!(back["vision"]["exe"], object.exe.as_str());
    assert_eq!(back["vision"]["model"], object.model.as_str());
    assert_eq!(
        edit(&text, Some(&object)).unwrap(),
        None,
        "and it is stable"
    );
}

#[test]
fn the_object_is_the_one_upstreams_server_reads() {
    let object = VisionObject {
        exe: "/r/strata-vision".to_owned(),
        mmproj: "/m/mmproj-BF16.gguf".to_owned(),
        model: "/m/model-skeleton.gguf".to_owned(),
        gpu: false,
        max_tokens: 1024,
    };
    let text = edit(TEMPLATE_120B, Some(&object)).unwrap().unwrap();
    assert!(
        text.ends_with(
            "  ],\n  \"vision\": {\n    \"exe\": \"/r/strata-vision\",\n    \"mmproj\": \"/m/mmproj-BF16.gguf\",\n    \"model\": \"/m/model-skeleton.gguf\",\n    \"gpu\": false,\n    \"max_tokens\": 1024\n  }\n}\n"
        ),
        "{text}"
    );
}

// --- a template that cannot be used refuses the start in the check -----------------------------------

#[test]
fn a_template_that_cannot_be_used_refuses_the_start_before_anything_stops() {
    for images in [&IMAGES[..], &[][..]] {
        let world = World::new();
        world.put_program(std::env::consts::EXE_SUFFIX);
        let config = world.config(images);
        let command = world.command(&config);
        check_in(&config, &command, &world.host()).unwrap();

        // not a JSON object: the parse fault, with the words `apply` would have
        std::fs::write(world.template("edge0-120b"), "[1, 2]").unwrap();
        let refused = check_in(&config, &command, &world.host()).unwrap_err();
        let applied = apply_in(&config, &command, &world.host());
        assert!(
            matches!(&refused, LaunchError::ReaderTemplateParse { path, .. } if *path == world.template("edge0-120b")),
            "{refused:?}"
        );
        assert_eq!(refused.to_string(), applied.unwrap_err().to_string());

        // a template that cannot be read (a folder stands in its place): the read fault
        std::fs::remove_file(world.template("edge0-120b")).unwrap();
        std::fs::create_dir(world.template("edge0-120b")).unwrap();
        let refused = check_in(&config, &command, &world.host()).unwrap_err();
        assert!(
            matches!(&refused, LaunchError::ReaderTemplateRead { path, .. } if *path == world.template("edge0-120b")),
            "{refused:?}"
        );
        assert_eq!(
            world.text("edge0-145b"),
            TEMPLATE_145B,
            "the check writes nothing"
        );
    }
}

#[test]
fn a_template_that_is_not_there_does_not_refuse_the_start() {
    let world = World::new();
    std::fs::remove_file(world.template("edge0-120b")).unwrap();
    std::fs::remove_file(world.template("edge0-145b")).unwrap();
    let config = world.config(&[]);
    check_in(&config, &world.command(&config), &world.host()).unwrap();
}

#[test]
fn an_install_that_is_not_the_products_is_not_checked_for_its_templates() {
    let world = World::new();
    std::fs::write(world.template("edge0-145b"), "not json").unwrap();
    let config = world.config(&[]);
    let command = world.command(&config);
    assert!(check_in(&config, &command, &world.host()).is_err());
    let elsewhere = Host {
        runtimes: Some(world.root.join("other/runtimes")),
        exe_suffix: std::env::consts::EXE_SUFFIX,
    };
    check_in(&config, &command, &elsewhere).unwrap();
}

// --- one reading of "the row states images" ----------------------------------------------------------

#[test]
fn the_adapter_the_gateway_and_the_launcher_read_every_spelling_as_the_table_says() {
    for spelling in SPELLINGS {
        let world = World::new();
        let config = world.config(spelling.args);
        let plan = LaunchPlan::resolve(
            &config,
            &EngineBuilds::static_only(),
            &request(&[]),
            LaunchRole::Preview,
        )
        .unwrap_or_else(|error| panic!("{}: {error}", spelling.name));
        // what `/models` and the gateway say
        assert_eq!(reads(&plan), Some(spelling.stated), "{}", spelling.name);
        // the adapter adds the engine's body size only for a launch that states images
        let args = &plan.built().args;
        assert_eq!(
            args.iter().any(|arg| arg == "--max-body-bytes"),
            spelling.stated,
            "{}",
            spelling.name
        );
        // the check refuses an install with no reader program exactly when images are stated
        let checked = check_in(&config, plan.built(), &world.host());
        assert_eq!(
            matches!(checked, Err(LaunchError::ReaderProgramMissing { .. })),
            spelling.stated,
            "{}: {checked:?}",
            spelling.name
        );
        // and the start writes the reader object exactly then
        world.put_program(std::env::consts::EXE_SUFFIX);
        apply_in(&config, plan.built(), &world.host()).unwrap();
        let written = object_of(&world.text("edge0-145b")).contains_key("vision");
        assert_eq!(written, spelling.stated, "{}", spelling.name);
    }
}

// --- the images switch asks the same question --------------------------------------------------------

#[test]
fn the_switch_and_the_start_call_the_same_reader_program_missing() {
    let world = World::new();
    let program = world.runtime().join("edge0-infer");
    let reader = &crate::backend_kind::edge0::EDGE0_READER;
    let asked = |args: &[String], runtimes: &std::path::Path| {
        missing_program(reader, &program, args, runtimes)
    };
    let none: Vec<String> = Vec::new();

    let named = asked(&none, &world.runtimes()).expect("no reader program yet");
    assert!(
        named.ends_with(format!(
            "build/strata-vision{}",
            std::env::consts::EXE_SUFFIX
        )),
        "{}",
        named.display()
    );
    let config = world.config(&IMAGES);
    let refused = check_in(&config, &world.command(&config), &world.host()).unwrap_err();
    assert!(
        matches!(&refused, LaunchError::ReaderProgramMissing { program, .. } if *program == named)
    );

    world.put_program(std::env::consts::EXE_SUFFIX);
    assert_eq!(asked(&none, &world.runtimes()), None);
}

#[cfg(unix)]
#[test]
fn the_switch_calls_a_reader_without_the_execute_bit_missing_as_the_start_does() {
    use std::os::unix::fs::PermissionsExt;
    let world = World::new();
    let reader = world.put_program("");
    std::fs::set_permissions(&reader, std::fs::Permissions::from_mode(0o644)).unwrap();
    let program = world.runtime().join("edge0-infer");
    let missing = missing_program(
        &crate::backend_kind::edge0::EDGE0_READER,
        &program,
        &[],
        &world.runtimes(),
    );
    assert_eq!(missing, Some(reader));
}

#[test]
fn the_switch_does_not_judge_an_install_that_is_not_the_products() {
    let world = World::new();
    let reader = &crate::backend_kind::edge0::EDGE0_READER;
    let program = world.runtime().join("edge0-infer");
    // no reader program anywhere: the product's own install would be refused
    assert!(missing_program(reader, &program, &[], &world.runtimes()).is_some());
    // the row states an engine directory of its own
    let own = vec![
        "--strata-dir".to_owned(),
        "/elsewhere/edge0-strata".to_owned(),
    ];
    assert_eq!(
        missing_program(reader, &program, &own, &world.runtimes()),
        None
    );
    let inline = vec!["--strata-dir=/elsewhere/edge0-strata".to_owned()];
    assert_eq!(
        missing_program(reader, &program, &inline, &world.runtimes()),
        None
    );
    // an adopted install: its program is not below the product's runtimes folder
    let adopted = world.root.join("adopted/build/edge0-infer");
    assert_eq!(
        missing_program(reader, &adopted, &[], &world.runtimes()),
        None
    );
}

// --- the line that says a start left the template alone ---------------------------------------------

#[test]
fn the_reasons_an_install_is_left_alone_are_told_in_one_line_for_a_launch_that_states_images() {
    let world = World::new();
    let reader = &crate::backend_kind::edge0::EDGE0_READER;
    let program = world.runtime().join("edge0-infer");
    let runtimes = world.runtimes();
    let host = |runtimes: Option<std::path::PathBuf>| Host {
        runtimes,
        exe_suffix: std::env::consts::EXE_SUFFIX,
    };

    let own = vec!["--strata-dir".to_owned(), "/x".to_owned()];
    assert_eq!(
        engine_dir_of(reader, &program, &own, &host(Some(runtimes.clone()))),
        Err(Foreign::OwnEngineDir)
    );
    assert_eq!(
        engine_dir_of(reader, &program, &[], &host(None)),
        Err(Foreign::NoDataRoot)
    );
    let other = world.root.join("other/runtimes");
    let outside = engine_dir_of(reader, &program, &[], &host(Some(other.clone()))).unwrap_err();
    assert_eq!(
        outside,
        Foreign::Outside {
            program: program.clone(),
            runtimes: other.clone()
        }
    );
    assert_eq!(
        engine_dir_of(reader, &program, &[], &host(Some(runtimes))).unwrap(),
        world.runtime().join("edge0-strata")
    );

    let stating = world.config(&IMAGES);
    let command = world.command(&stating);
    let words = left_alone_words(&command, &outside).expect("a launch that states images says so");
    assert!(
        words.contains(KEY)
            && words.contains(&other.display().to_string())
            && words.contains("not the product's to change")
            && words.contains("left as it is")
            && !words.contains('\n'),
        "{words}"
    );
    let quiet = world.config(&[]);
    assert_eq!(left_alone_words(&world.command(&quiet), &outside), None);
}
