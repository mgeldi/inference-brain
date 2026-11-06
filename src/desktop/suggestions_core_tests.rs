//! The core's two doors over the recipes: the list and the fit read the `recipes` directory below
//! the data root of the run, and the machine is the inventory the product service took at its open.
//! The reads themselves are `suggestions_tests`; this file pins the wiring on a core that attached
//! to a fake daemon, and that nothing in the data root is written by either read.

use super::core_tests::attach;
use super::daemon_fixture_tests::{Answers, Harness};
use super::error::DesktopError;

const RECIPE: &str = r#"id = "wired"
summary = "An example of the format."
summary_de = "Ein Beispiel für das Format."

[model]
repo = "example-org/Example-8B-GGUF"
file = "Example-8B-Q4_K_M.gguf"
size_bytes = 1048576

[engine]
backend = "llama-cpp"
build = "b11574"

[knobs]
context = 4096

[provenance]
measured_on = "2026-10-12"
hardware = "one 32 GB GPU"
backend_revision = "llama.cpp b11574"
method = "example: the numbers are invented"
"#;

fn entries(dir: &std::path::Path) -> Vec<String> {
    let mut names = std::fs::read_dir(dir)
        .map(|read| {
            read.filter_map(Result::ok)
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    names.sort();
    names
}

#[test]
fn the_core_lists_the_recipes_of_its_data_root_and_writes_nothing() {
    let harness = Harness::new("suggestions-core");
    let (core, _fake, _sink) = attach(&harness, Answers::up());
    assert!(
        core.recipes_list()
            .expect("no directory, no recipes")
            .is_empty(),
        "a data root with no recipes directory has none"
    );

    std::fs::create_dir_all(harness.data_root.join("recipes")).expect("the directory");
    std::fs::write(harness.data_root.join("recipes/wired.toml"), RECIPE).expect("the recipe");
    let before = entries(&harness.data_root.join("recipes"));

    let listed = core.recipes_list().expect("the recipe reads");
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].id, "wired");
    assert_eq!(listed[0].size_bytes, Some(1_048_576));
    assert_eq!(listed[0].summary_de, "Ein Beispiel für das Format.");

    let answer = core
        .recipes_fit("wired")
        .expect("the fit of a recipe it has");
    assert_eq!(answer.knobs.context, Some(4_096), "{answer:?}");
    assert_eq!(
        entries(&harness.data_root.join("recipes")),
        before,
        "both reads leave the directory as it was"
    );
}

#[test]
fn the_core_refuses_the_fit_of_a_recipe_it_does_not_have() {
    let harness = Harness::new("suggestions-core-unknown");
    let (core, _fake, _sink) = attach(&harness, Answers::up());
    let error = core.recipes_fit("nobody").expect_err("nobody has that id");
    assert!(
        matches!(error, DesktopError::UnknownRecipe { .. }),
        "{error}"
    );
}
