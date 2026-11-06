//! The weights of a directory artifact (a vLLM model), as far as its files say.
//!
//! A serving directory is a Hugging Face snapshot: the weights in one format, and around them a
//! tokenizer, configs, and often **another copy** of the weights — a `.bin` beside the
//! safetensors, an `original/` tree of `.pth` files. The directory's size on disk
//! (`model_profile::artifact_bytes`) counts every copy and the engine loads one, so it is the row's
//! `artifact_bytes` and not its weights. The weights are the files of the **one** weight format
//! the directory holds, two levels down at most (the walk of `artifact_bytes`); a directory that
//! holds two formats, or none this table knows, has no figure and the rule that needs it says
//! nothing.
//!
//! A leaf of the file formats: it names no other module of the crate.

use super::gguf_weights::WeightBytes;
use std::path::Path;

/// The extensions of the weight formats the serving engines load, one slot each.
const FORMATS: [&str; 4] = ["safetensors", "bin", "pt", "pth"];

/// Bytes and files of each format, by the slot of [`FORMATS`].
type Found = [(u64, u64); FORMATS.len()];

/// The weight files the directory at `path` holds, as one split in the dense part, `None` when
/// it holds none, more than one format, or cannot be read through.
pub(crate) fn of(path: &Path) -> Option<WeightBytes> {
    let mut found: Found = [(0, 0); FORMATS.len()];
    walk(path, 0, &mut found)?;
    let mut present = found.iter().filter(|(bytes, _)| *bytes > 0);
    let (bytes, files) = *present.next()?;
    present.next().is_none().then_some(WeightBytes {
        dense_bytes: bytes,
        tensors: files,
        ..WeightBytes::default()
    })
}

/// Adds the weight files under `path` to `found`, through links (a snapshot is a directory of
/// links to blobs); `None` for a part that cannot be read.
fn walk(path: &Path, depth: u32, found: &mut Found) -> Option<()> {
    for entry in std::fs::read_dir(path).ok()? {
        let entry_path = entry.ok()?.path();
        let metadata = std::fs::metadata(&entry_path).ok()?;
        if metadata.is_dir() && depth < 2 {
            walk(&entry_path, depth + 1, found)?;
        } else if metadata.is_file() {
            let slot = entry_path
                .extension()
                .and_then(|extension| extension.to_str())
                .and_then(|extension| {
                    FORMATS
                        .iter()
                        .position(|format| extension.eq_ignore_ascii_case(format))
                });
            if let Some(slot) = slot {
                found[slot].0 = found[slot].0.saturating_add(metadata.len());
                found[slot].1 = found[slot].1.saturating_add(1);
            }
        }
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::TempDir;

    fn write(directory: &Path, name: &str, bytes: u64) {
        let path = directory.join(name);
        std::fs::create_dir_all(path.parent().expect("a parent")).expect("the folder");
        std::fs::write(&path, b"").expect("the file");
        std::fs::File::options()
            .write(true)
            .open(&path)
            .and_then(|file| file.set_len(bytes))
            .expect("size the file");
    }

    #[test]
    fn the_weights_are_the_files_of_the_one_format_the_directory_holds() {
        let temp = TempDir::new("directory-weights");
        let model = temp.join("model");
        write(&model, "model-00001-of-00002.safetensors", 700);
        write(&model, "model-00002-of-00002.safetensors", 300);
        write(&model, "config.json", 50);
        write(&model, "tokenizer.json", 9_000);
        let weights = of(&model).expect("one format");
        assert_eq!(weights.dense_bytes, 1_000, "the tokenizer is not weights");
        assert_eq!(weights.tensors, 2);
    }

    #[test]
    fn a_directory_with_two_formats_has_no_weights_figure() {
        // The size on disk counts both copies; the engine loads one of them.
        let temp = TempDir::new("directory-weights");
        let beside = temp.join("beside");
        write(&beside, "model.safetensors", 1_000);
        write(&beside, "pytorch_model.bin", 1_000);
        assert_eq!(of(&beside), None, "a `.bin` copy beside the safetensors");

        let original = temp.join("original");
        write(&original, "model.safetensors", 1_000);
        write(&original, "original/consolidated.00.pth", 1_000);
        assert_eq!(of(&original), None, "an `original/` tree of another format");
    }

    #[test]
    fn a_directory_with_no_known_format_or_that_is_not_there_has_none() {
        let temp = TempDir::new("directory-weights");
        let model = temp.join("model");
        write(&model, "weights.custom", 1_000);
        assert_eq!(of(&model), None);
        assert_eq!(of(&temp.join("missing")), None);
    }
}
