//! Which shard of a split Strata model holds the per-layer token-embedding table
//! (`per_layer_token_embd.weight`, the PLE table the engine reads by `--ple-gguf`).
//!
//! Without a `--ple-shard` the adapter hands the engine the model's first shard. That is right for
//! a single file and for a split whose first shard holds the table (Swift); a split that keeps it
//! in a later shard (Unsloth's UD-IQ4_XS, the table in shard 4 of 4) ends the engine with "is not
//! in ...-00001-of-00004.gguf". `ple_shard` reads the tensor names of each shard
//! (`model_file::gguf`, the tensor data stays closed) and names the later shard that holds it, so
//! no catalog row has to state a shard number per model.
//!
//! A shard that cannot be read leaves the choice as it was (the first shard): the launch's own
//! artifact check names a missing or broken file, and a fixture of a test is not a GGUF. Only a
//! split read whole that holds no table is refused, with the shards it read.
//!
//! **Where the table is read from.** Strata 0.1.57 has a residency policy: a row that names no
//! `--ple-io` gets `--ple-io ram` when the PC has RAM to spare, and the engine locks the whole table
//! (26.8 GiB for ISTA's Q2_0 file) in RAM at start: an own Q2_0 row took the engine to 61.9 GB
//! against the 34 GB its card promised, and free RAM fell to 15 GB (RTX 5090, 94 GiB, 2026-11-14).
//! Upstream's own setup keeps the table on the SSD on Windows (`setup.py`: `ple_ram_platform_ok`,
//! measured on Linux only), and the fit counts it there (`launcher::fit::flags`: `direct` when the
//! row states none). [`keep_table_reads`] sets the engine's own switch for that,
//! `STRATA_PLE_AUTO_RAM=0` ("keeps the direct reads"), on every launch whose catalog `env` does not
//! set it; the engine may still read through the file cache (`mmap`) where direct reads measure
//! slow, which locks nothing either. A row that states `--ple-io ram` keeps it, and the fit counts it.

use crate::backend_kind::artifacts::artifact_files;
use crate::launch::LaunchError;
use crate::model_file::gguf::{self, Want};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// The shard of the split model at `model` (its first shard) that holds the PLE table, when that
/// is a shard other than the first; `None` for a single file, for a table in the first shard and
/// for a split that could not be read whole.
pub(crate) fn ple_shard(key: &str, model: &Path) -> Result<Option<PathBuf>, LaunchError> {
    let shards = artifact_files(model);
    if shards.len() < 2 {
        return Ok(None);
    }
    for (index, shard) in shards.iter().enumerate() {
        match gguf::read(shard, Want::TensorNames).map(|facts| facts.ple_table) {
            Ok(Some(true)) => return Ok((index > 0).then(|| shard.clone())),
            Ok(_) => {}
            // The artifact check of the launch names the missing or broken shard.
            Err(_) => return Ok(None),
        }
    }
    Err(LaunchError::PleTableNotFound {
        model: key.to_owned(),
        shards: shards.len(),
        first: model.to_path_buf(),
    })
}

/// The engine's switch of its residency policy for the table.
pub(crate) const PLE_AUTO_RAM: &str = "STRATA_PLE_AUTO_RAM";

/// `env` of a launch with the table kept off the RAM unless the catalog says otherwise (see the
/// module header).
pub(crate) fn keep_table_reads(env: &mut BTreeMap<String, String>) {
    env.entry(PLE_AUTO_RAM.to_owned())
        .or_insert_with(|| "0".to_owned());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_launch_keeps_the_table_on_the_ssd_unless_its_catalog_says_otherwise() {
        let mut env = BTreeMap::new();
        keep_table_reads(&mut env);
        assert_eq!(env.get(PLE_AUTO_RAM).map(String::as_str), Some("0"));
        let mut stated = BTreeMap::from([(PLE_AUTO_RAM.to_owned(), "1".to_owned())]);
        keep_table_reads(&mut stated);
        assert_eq!(stated.get(PLE_AUTO_RAM).map(String::as_str), Some("1"));
    }
    use crate::testkit::TempDir;
    use crate::testkit::gguf::Gguf;

    /// GGML's F16 type id.
    const F16: u32 = 1;

    /// A split of `total` shards in `dir`, the PLE table in shard `table` (1-based; 0 for none).
    fn split(dir: &Path, total: u32, table: u32) -> PathBuf {
        for index in 1..=total {
            let mut shard =
                Gguf::new().tensor(&format!("blk.{index}.attn_q.weight"), &[8, 8], F16, 0);
            if index == table {
                shard = shard.tensor("per_layer_token_embd.weight", &[8, 8], F16, 0);
            }
            let name = format!("model-{index:05}-of-{total:05}.gguf");
            std::fs::write(dir.join(name), shard.bytes()).unwrap();
        }
        dir.join(format!("model-00001-of-{total:05}.gguf"))
    }

    #[test]
    fn a_table_in_the_first_shard_keeps_the_first_shard() {
        let temp = TempDir::new("ple-shard-first");
        let model = split(temp.path(), 2, 1);
        assert_eq!(ple_shard("m", &model).unwrap(), None);
    }

    #[test]
    fn a_table_in_a_later_shard_names_that_shard() {
        let temp = TempDir::new("ple-shard-later");
        let model = split(temp.path(), 4, 4);
        let found = ple_shard("m", &model).unwrap();
        assert_eq!(found, Some(temp.path().join("model-00004-of-00004.gguf")));
    }

    #[test]
    fn a_split_without_the_table_is_refused_with_its_shards() {
        let temp = TempDir::new("ple-shard-none");
        let model = split(temp.path(), 3, 0);
        let error = ple_shard("m", &model).unwrap_err();
        assert!(
            matches!(error, LaunchError::PleTableNotFound { shards: 3, .. }),
            "{error:?}"
        );
        assert!(
            error.to_string().contains("per_layer_token_embd.weight"),
            "{error}"
        );
    }

    #[test]
    fn a_single_file_and_an_unreadable_split_are_not_read_or_judged() {
        let temp = TempDir::new("ple-shard-single");
        let single = temp.path().join("model.gguf");
        std::fs::write(&single, Gguf::new().bytes()).unwrap();
        assert_eq!(ple_shard("m", &single).unwrap(), None);
        let first = temp.path().join("other-00001-of-00002.gguf");
        std::fs::write(&first, b"gguf fixture").unwrap();
        assert_eq!(ple_shard("m", &first).unwrap(), None);
    }
}
