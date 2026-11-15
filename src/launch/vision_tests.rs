//! Whether a built launch reads images: the fixture rows of each engine that can be told to
//! (llama.cpp's projector key, Strata's projector and flag, NInfer's flag), the launch that turns
//! its projector off, the engines that decide by the model, and the one that reads no images.

use super::vision::reads;
use crate::backends::builds::EngineBuilds;
use crate::config::schema_v2::{Vision, VisionProjector};
use crate::config::{Config, ModelConfig, Profile, parse_config};
use crate::launch::LaunchRequest;
use crate::launch::plan::{LaunchPlan, LaunchRole};

const CATALOG: &str = include_str!("../../tests/fixtures/catalog.toml");
/// The rows of the fit fixture: Strata's row states `--vision` and names its projector, and
/// PolyStrata's row is the engine that reads no images.
const FIT_CATALOG: &str = include_str!("../../tests/fixtures/fit-catalog.toml");

/// The plan of the row `key` of `source` after `edit` changed the row.
fn plan_of(source: &str, key: &str, edit: impl FnOnce(&mut ModelConfig)) -> LaunchPlan {
    let mut config: Config = parse_config(source).expect("parse the fixture catalog");
    let model = config
        .models
        .iter_mut()
        .find(|model| model.key == key)
        .expect("the fixture has the model");
    edit(model);
    let request = LaunchRequest {
        model: key.to_owned(),
        preset: "balanced".to_owned(),
        port: None,
        extra_args: Vec::new(),
    };
    LaunchPlan::resolve(
        &config,
        &EngineBuilds::static_only(),
        &request,
        LaunchRole::Preview,
    )
    .unwrap_or_else(|error| panic!("the fixture launch of {key} resolves: {error}"))
}

/// The row's arguments replaced by `args`, and its projector set to `mmproj`.
fn with(args: &[&str], mmproj: Option<&str>) -> impl FnOnce(&mut ModelConfig) {
    let args: Vec<String> = args.iter().map(ToString::to_string).collect();
    let mmproj = mmproj.map(str::to_owned);
    move |model| {
        if !args.is_empty() {
            model.args = args;
        }
        model.mmproj = mmproj;
    }
}

/// Strata's `strata-vision` row without its `--vision` flag: everything else of the row stays.
const STRATA_WITHOUT_THE_FLAG: [&str; 12] = [
    "--pack",
    "${model_dir}/strata/pack",
    "--mtp",
    "${model_dir}/strata/mtp",
    "--expert-cache",
    "auto",
    "--kv",
    "int8",
    "--kv-resident",
    "4096",
    "--vram-reserve-mib",
    "512",
];

#[test]
fn a_strata_launch_reads_images_when_it_states_the_flag_and_names_the_projector() {
    let with_flag = plan_of(FIT_CATALOG, "strata-vision", |_| {});
    assert_eq!(reads(&with_flag), Some(true));

    // The row still names a projector, but the launch does not state the flag: its adapter passes
    // none to the vision reader, so the launch reads no images.
    let without_flag = plan_of(
        FIT_CATALOG,
        "strata-vision",
        with(&STRATA_WITHOUT_THE_FLAG, Some("strata/mmproj.gguf")),
    );
    assert_eq!(reads(&without_flag), Some(false));
}

#[test]
fn a_llama_cpp_launch_reads_images_when_its_command_names_a_projector() {
    let with_key = plan_of(
        CATALOG,
        "llama-test",
        with(&["-ngl", "99"], Some("vision/mmproj.gguf")),
    );
    assert_eq!(reads(&with_key), Some(true), "the row's key");

    let raw = plan_of(
        CATALOG,
        "llama-test",
        with(&["--mmproj", "/elsewhere/mmproj.gguf"], None),
    );
    assert_eq!(reads(&raw), Some(true), "the command is the reading");

    let none = plan_of(CATALOG, "llama-test", with(&["-ngl", "99"], None));
    assert_eq!(reads(&none), Some(false), "no projector, no images");
}

#[test]
fn a_projector_kept_in_system_memory_still_reads_images() {
    let off_card = plan_of(
        CATALOG,
        "llama-test",
        with(&["--no-mmproj-offload"], Some("m.gguf")),
    );
    assert_eq!(reads(&off_card), Some(true));
}

#[test]
fn a_projector_fetched_by_url_reads_images_and_no_mmproj_stops_nothing() {
    for url in [
        &["--mmproj-url", "https://example.invalid/mm.gguf"][..],
        &["-mmu", "https://example.invalid/mm.gguf"][..],
        &["--mmproj-url=https://example.invalid/mm.gguf"][..],
    ] {
        let plan = plan_of(CATALOG, "llama-test", with(url, None));
        assert_eq!(reads(&plan), Some(true), "{url:?}");
    }
    let named = plan_of(
        CATALOG,
        "llama-test",
        with(&["--no-mmproj"], Some("vision/mmproj.gguf")),
    );
    assert_eq!(
        reads(&named),
        Some(true),
        "the server loads the path it is given whatever `--no-mmproj` says"
    );
    let alone = plan_of(CATALOG, "llama-test", with(&["--no-mmproj"], None));
    assert_eq!(reads(&alone), Some(false));
}

#[test]
fn a_launch_whose_typed_projector_is_off_reads_no_images() {
    let off = plan_of(CATALOG, "llama-test", |model| {
        model.mmproj = Some("vision/mmproj.gguf".to_owned());
        model.profile = Some(Profile {
            vision: Some(Vision {
                projector: Some(VisionProjector::Off),
            }),
            ..Profile::default()
        });
    });
    assert_eq!(
        reads(&off),
        Some(false),
        "the row names one and the launch loads none"
    );
}

#[test]
fn an_ninfer_launch_reads_images_when_it_states_the_flag() {
    let with_flag = plan_of(CATALOG, "ninfer-test", with(&["--vision"], None));
    assert_eq!(reads(&with_flag), Some(true));

    let without = plan_of(CATALOG, "ninfer-test", with(&[], None));
    assert_eq!(reads(&without), Some(false));
}

#[test]
fn an_engine_that_decides_by_the_model_is_not_known() {
    for key in ["vllm-test", "freetoken-test"] {
        let plan = plan_of(CATALOG, key, with(&[], Some("mmproj.gguf")));
        assert_eq!(reads(&plan), None, "{key}");
    }
}

#[test]
fn an_engine_that_reads_no_images_says_so() {
    let plan = plan_of(
        FIT_CATALOG,
        "polystrata-test",
        with(&[], Some("mmproj.gguf")),
    );
    assert_eq!(reads(&plan), Some(false));
}
