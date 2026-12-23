//! The llama.cpp build a model's picture reader needs.
//!
//! llama.cpp loads the weights of a model family some builds before it knows the family's picture
//! reader, and a server told to load a reader it does not know ends instead of starting. So images
//! are not switched on for such a model until the installed build reads them. The build is read
//! from the folder the product installs into (`runtimes/llama-cpp/b13465-cuda-13.5`); a program
//! elsewhere is the person's own and is not judged. Start at [`too_old`].

use std::path::Path;

/// The first build that reads the images of Muse 1.5 Glimmer (`muse-glimmer-1.5`).
const GLIMMER_1_5: u64 = 13_489;

/// The installed build and the one `model` needs for images, when the installed one is older.
pub(super) fn too_old(program: &Path, model: &Path) -> Option<(u64, u64)> {
    let name = model.file_name()?.to_string_lossy().to_ascii_lowercase();
    let plain: String = name.chars().filter(char::is_ascii_alphanumeric).collect();
    let needed = plain.contains("glimmer15").then_some(GLIMMER_1_5)?;
    let installed = installed_build(program)?;
    (installed < needed).then_some((installed, needed))
}

/// `13465` of the install folder `llama-cpp/b13465-cuda-13.5` the program lies in.
fn installed_build(program: &Path) -> Option<u64> {
    let folder = program.ancestors().find(|folder| {
        let engine = folder.parent().and_then(Path::file_name);
        engine.is_some_and(|name| name == "llama-cpp")
    })?;
    let name = folder.file_name()?.to_str()?;
    name.strip_prefix('b')?.split('-').next()?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const MUSE: &str = "/m/Muse-Glimmer-1.5-30B-Uncensored-IQ4_XS.gguf";

    fn judged(folder: &str, model: &str) -> Option<(u64, u64)> {
        let program = format!("/data/runtimes/{folder}/bin/llama-server");
        too_old(Path::new(&program), Path::new(model))
    }

    #[test]
    fn a_build_before_the_reader_is_too_old_and_the_first_with_it_is_not() {
        assert_eq!(
            judged("llama-cpp/b13465-cuda-13.5", MUSE),
            Some((13_465, 13_489))
        );
        assert_eq!(
            judged("llama-cpp/b13465", MUSE),
            Some((13_465, 13_489)),
            "the processor build has no variant in its folder"
        );
        assert_eq!(judged("llama-cpp/b13489-vulkan", MUSE), None);
    }

    #[test]
    fn another_model_and_a_build_of_the_persons_own_are_not_judged() {
        assert_eq!(
            judged("llama-cpp/b13465", "/m/Qwen4-35B-A3B-Q4_K_M.gguf"),
            None
        );
        assert_eq!(judged("own/build", MUSE), None);
        assert_eq!(judged("llama-cpp/custom", MUSE), None);
    }
}
