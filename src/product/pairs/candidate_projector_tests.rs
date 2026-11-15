//! The rules of `[candidate.projector]` (`check`): the picture reader of a model that reads images
//! is a `.gguf` of a public repository whose name says `mmproj`, with the hub's size and digest,
//! and only an engine that loads such a file has a use for one.

use super::check;
use super::error::PairsError;
use super::offer::Offer;
use super::synthetic::{Spec, file_of};

const DIGEST: &str = "abababababababababababababababababababababababababababababababab";

/// The candidate file of one invented model whose `[candidate.projector]` is `projector`.
fn parsed(backend: &str, projector: &str) -> Result<Vec<Offer>, PairsError> {
    let curated = format!("\n[candidate.projector]\n{projector}\n");
    let spec = Spec {
        backend,
        curated: &curated,
        ..Spec::new("seeing", "example-org/Seeing-GGUF")
    };
    check::parse("p.toml", &file_of(&[spec]))
}

fn reader(file: &str, size: &str, digest: &str) -> String {
    format!("file = {file:?}\nsize_bytes = {size}\nsha256 = {digest:?}")
}

fn refusal(backend: &str, projector: &str) -> String {
    parsed(backend, projector)
        .expect_err("the file is refused")
        .to_string()
}

#[test]
fn a_reader_of_the_models_repository_and_one_of_another_are_read_as_stated() {
    let own = parsed("llama-cpp", &reader("mmproj-F16.gguf", "900", DIGEST)).expect("valid");
    let reader = own[0].reader().expect("a pin");
    assert_eq!(
        (reader.repo.as_str(), reader.file.as_str(), reader.bytes),
        ("example-org/Seeing-GGUF", "mmproj-F16.gguf", 900)
    );
    assert_eq!(reader.sha256, DIGEST);

    let other = format!(
        "repo = \"other-org/Other-GGUF\"\n{}",
        reader_text("folder/mmproj-BF16.gguf")
    );
    let offers = parsed("strata", &other).expect("valid");
    let reader = offers[0].reader().expect("a pin");
    assert_eq!(
        (reader.repo.as_str(), reader.file.as_str()),
        ("other-org/Other-GGUF", "folder/mmproj-BF16.gguf")
    );
}

fn reader_text(file: &str) -> String {
    reader(file, "900", DIGEST)
}

#[test]
fn a_candidate_that_states_none_reads_no_images_here() {
    let offers = check::parse(
        "p.toml",
        &file_of(&[Spec::new("plain", "example-org/Plain-GGUF")]),
    )
    .expect("valid");
    assert_eq!(offers[0].reader(), None);
}

#[test]
fn an_engine_that_loads_no_reader_file_is_refused_a_projector() {
    // NInfer's weights carry the reader and the others decide by the model
    let words = refusal("ninfer", &reader_text("mmproj-F16.gguf"));
    assert!(
        words.contains("projector is for a model that reads images"),
        "{words}"
    );
}

#[test]
fn the_file_is_a_readers_name_inside_the_repository_and_the_figures_are_the_hubs() {
    for (projector, field) in [
        (reader_text("model-F16.gguf"), "projector.file"),
        (reader_text("mmproj-F16.bin"), "projector.file"),
        (reader_text("mmproj-F16.GGUF"), "projector.file"),
        (reader_text("../mmproj-F16.gguf"), "projector.file"),
        (reader_text("mmproj F16.gguf"), "projector.file"),
        (
            reader("mmproj-F16.gguf", "0", DIGEST),
            "projector.size_bytes",
        ),
        (reader("mmproj-F16.gguf", "900", "abc"), "projector.sha256"),
        (
            reader("mmproj-F16.gguf", "900", &DIGEST.to_uppercase()),
            "projector.sha256",
        ),
        (
            format!("repo = \"no-slash\"\n{}", reader_text("mmproj-F16.gguf")),
            "projector.repo",
        ),
        (
            format!("repo = \"a/b/c\"\n{}", reader_text("mmproj-F16.gguf")),
            "projector.repo",
        ),
    ] {
        let words = refusal("llama-cpp", &projector);
        assert!(words.contains(field), "{projector}: {words}");
    }
}

#[test]
fn a_reader_names_nothing_private_and_no_key_the_format_does_not_know() {
    let path = refusal("llama-cpp", &reader_text("/home/someone/mmproj-F16.gguf"));
    assert!(path.contains("projector.file"), "{path}");
    let unknown = refusal(
        "llama-cpp",
        &format!("{}\nlicence = \"mit\"", reader_text("mmproj-F16.gguf")),
    );
    assert!(unknown.contains("licence"), "{unknown}");
    let missing = refusal("llama-cpp", "file = \"mmproj-F16.gguf\"");
    assert!(
        missing.contains("size_bytes") || missing.contains("sha256"),
        "{missing}"
    );
}
