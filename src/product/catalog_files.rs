//! The files on this PC an archive of a row deletes or keeps, as the catalog summary lists them for
//! the archive dialog: every shard of a split GGUF with its bytes, and the work folders the row's
//! arguments name in the model folder (Strata's `<key>.prepared`) with theirs. The archive itself
//! (`service::archiving`) decides by the same two rules (`artifact_files`, `work_dirs_named`), so
//! the dialog lists what the archive will touch instead of the row's first file alone.
//!
//! A folder artifact is not listed (its size is the row's `artifact_bytes`), nor is a shard that
//! is not there. A work folder is walked for its size; the ones the product makes hold a handful
//! of files.

use crate::product::types::SummaryFile;
use serde_json::Value;
use std::path::Path;

/// The files of the row whose model is `resolved`, in the model folder `model_dir`, with `fields`
/// its fields as JSON (its `args` among them).
pub(super) fn archive_files(resolved: &Path, model_dir: &Path, fields: &Value) -> Vec<SummaryFile> {
    let shards = if resolved.is_file() {
        crate::backend_kind::artifacts::artifact_files(resolved)
    } else {
        Vec::new()
    };
    let shards = (shards.into_iter())
        .filter_map(|shard| {
            std::fs::metadata(&shard)
                .ok()
                .map(|found| (shard, found.len()))
        })
        .map(|(shard, bytes)| SummaryFile {
            path: shard.to_string_lossy().into_owned(),
            bytes,
            prepared: false,
        });
    let args = (fields.get("args").and_then(Value::as_array))
        .map(|args| args.iter().filter_map(Value::as_str).collect::<Vec<_>>())
        .unwrap_or_default();
    let work = crate::product::service::work_dirs_named(model_dir, args.into_iter())
        .into_iter()
        .filter(|folder| folder.is_dir())
        .map(|folder| SummaryFile {
            bytes: crate::product::service::tree_bytes(&folder),
            path: folder.to_string_lossy().into_owned(),
            prepared: true,
        });
    shards.chain(work).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// The colleague's ISTA Q2_0 row: two shards outside the model folder, packed into
    /// `<models>/<key>.prepared`. The dialog listed shard 1 alone and no pack (F5).
    #[test]
    fn every_shard_and_the_pack_are_listed_with_their_bytes() {
        let temp = crate::testkit::TempDir::new("catalog-archive-files");
        let own = temp.join("own");
        let models = temp.join("models");
        std::fs::create_dir_all(&own).expect("own folder");
        std::fs::create_dir_all(models.join("ista-q2-0.prepared/pack")).expect("pack");
        std::fs::write(own.join("Q2_0-00001-of-00002.gguf"), [0; 10]).expect("shard 1");
        std::fs::write(own.join("Q2_0-00002-of-00002.gguf"), [0; 20]).expect("shard 2");
        std::fs::write(
            models.join("ista-q2-0.prepared/pack/native_experts.txt"),
            [0; 7],
        )
        .expect("index");
        let pack = models.join("ista-q2-0.prepared/pack");
        let fields = json!({ "args": ["--pack", pack.to_string_lossy(), "--kv", "int8"] });
        let files = archive_files(&own.join("Q2_0-00001-of-00002.gguf"), &models, &fields);
        let listed: Vec<(bool, u64)> = files
            .iter()
            .map(|file| (file.prepared, file.bytes))
            .collect();
        assert_eq!(listed, [(false, 10), (false, 20), (true, 7)]);
        assert!(
            files[2].path.ends_with("ista-q2-0.prepared"),
            "{}",
            files[2].path
        );
        // A folder artifact lists nothing of its own, and a row without a pack no work folder.
        assert!(archive_files(&own, &models, &json!({})).is_empty());
    }
}
