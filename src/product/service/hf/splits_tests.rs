//! A quant split over several files is one model of all its parts, a set with a part
//! missing stays shards, and the fit chooses the whole model by the sum of its parts.

use super::files::{FileRole, FitBudget, RepoFiles, RepoInfo};
use serde_json::json;

const GIB: u64 = 1024 * 1024 * 1024;

fn sibling(name: &str, size: u64) -> serde_json::Value {
    json!({ "rfilename": name, "size": size, "lfs": { "sha256": format!("{size:064x}"), "size": size } })
}

fn listing(siblings: &[serde_json::Value]) -> RepoFiles {
    let info: RepoInfo = serde_json::from_value(json!({ "siblings": siblings }))
        .expect("a listing the hub could send");
    RepoFiles::from_info("someone/Big-GGUF", &info)
}

#[test]
fn a_split_quant_is_one_model_of_all_its_parts_and_a_part_missing_leaves_shards() {
    let files = listing(&[
        sibling("UD-Q4_K_XL/Big-UD-Q4_K_XL-00002-of-00002.gguf", 20 * GIB),
        sibling("UD-Q4_K_XL/Big-UD-Q4_K_XL-00001-of-00002.gguf", 30 * GIB),
        sibling("Q8_0/Big-Q8_0-00001-of-00003.gguf", 40 * GIB),
        sibling("Q8_0/Big-Q8_0-00003-of-00003.gguf", 40 * GIB),
        sibling("Big-F16.gguf", 90 * GIB),
    ]);
    let split = files
        .files
        .iter()
        .find(|file| file.path == "UD-Q4_K_XL/Big-UD-Q4_K_XL-00001-of-00002.gguf")
        .expect("the split quant is one entry");
    assert_eq!(split.role, FileRole::Model);
    assert_eq!(split.bytes, 50 * GIB);
    assert_eq!(split.parts.len(), 2);
    assert_eq!(
        split.parts[1].path,
        "UD-Q4_K_XL/Big-UD-Q4_K_XL-00002-of-00002.gguf"
    );
    assert!(split.sha256.is_some());
    // A download asks for one part by name and gets that part, with its own size and digest.
    let part = files
        .file("UD-Q4_K_XL/Big-UD-Q4_K_XL-00001-of-00002.gguf")
        .expect("the first part");
    assert_eq!((part.bytes, part.parts.len()), (30 * GIB, 0));
    // A set with a part missing is shards, and no fit chooses it.
    assert_eq!(
        files
            .file("Q8_0/Big-Q8_0-00001-of-00003.gguf")
            .map(|file| file.role),
        Some(FileRole::Shard)
    );
    // The sum of the parts is what the fit compares: the split quant is the choice.
    let fit = files.fit(&FitBudget {
        gpu: Some("Widget GPU".to_owned()),
        bytes: 32 * GIB + 30 * GIB,
    });
    assert_eq!(
        fit.chosen.map(|file| file.path).as_deref(),
        Some("UD-Q4_K_XL/Big-UD-Q4_K_XL-00001-of-00002.gguf"),
        "{}",
        fit.reason
    );
    assert!(
        fit.reason.contains("compared by file size"),
        "{}",
        fit.reason
    );
}

#[test]
fn a_split_with_a_part_that_publishes_no_digest_is_not_verified_as_a_whole() {
    let mut second = sibling("Big-Q4_K_M-00002-of-00002.gguf", 2 * GIB);
    second["lfs"]["sha256"] = serde_json::Value::Null;
    let files = listing(&[sibling("Big-Q4_K_M-00001-of-00002.gguf", GIB), second]);
    let split = files
        .files
        .iter()
        .find(|file| file.role == FileRole::Model)
        .expect("the parts are one model");
    assert_eq!(split.sha256, None);
}

/// The EAGLE rule and the split rule meet here: a draft head split over parts is a helper, part by
/// part, and never becomes the model a fit chooses.
#[test]
fn a_split_draft_head_stays_a_helper() {
    let files = listing(&[
        sibling("eagle3-Big-Q8_0-00001-of-00002.gguf", 2 * GIB),
        sibling("eagle3-Big-Q8_0-00002-of-00002.gguf", 2 * GIB),
        sibling("Big-Q4_K_M.gguf", 40 * GIB),
    ]);
    for part in [
        "eagle3-Big-Q8_0-00001-of-00002.gguf",
        "eagle3-Big-Q8_0-00002-of-00002.gguf",
    ] {
        let file = files.file(part).expect("each part is listed");
        assert_eq!(file.role, FileRole::Helper, "{part}");
        assert!(file.parts.is_empty(), "{part} is not grouped into a model");
    }
    assert!(
        files
            .files
            .iter()
            .filter(|file| file.role == FileRole::Model)
            .all(|file| file.path == "Big-Q4_K_M.gguf")
    );
}

// Found natively: in Unsloth's Qwen3.8 Flash Next repository every model is split and an MTP head
// lies beside them; the listing promoted the heads to models and chose "BF16 7,2 GB
// MTP/mtp-Qwen3.8-Flash-Next-BF16.gguf" by size for a Strata download.
#[test]
fn a_draft_head_beside_split_models_stays_a_helper_and_is_never_chosen() {
    let files = listing(&[
        sibling(
            "UD-IQ1_S/Qwen3.8-Flash-Next-UD-IQ1_S-00001-of-00002.gguf",
            30 * GIB,
        ),
        sibling(
            "UD-IQ1_S/Qwen3.8-Flash-Next-UD-IQ1_S-00002-of-00002.gguf",
            30 * GIB,
        ),
        sibling("MTP/mtp-Qwen3.8-Flash-Next-BF16.gguf", 7 * GIB),
        sibling("mtp-Qwen3.8-Flash-Next-Q8_0.gguf", 4 * GIB),
    ]);
    let models: Vec<&str> = files
        .files
        .iter()
        .filter(|file| file.role == FileRole::Model)
        .map(|file| file.path.as_str())
        .collect();
    assert_eq!(
        models,
        ["UD-IQ1_S/Qwen3.8-Flash-Next-UD-IQ1_S-00001-of-00002.gguf"]
    );
    for head in [
        "MTP/mtp-Qwen3.8-Flash-Next-BF16.gguf",
        "mtp-Qwen3.8-Flash-Next-Q8_0.gguf",
    ] {
        let file = files
            .files
            .iter()
            .find(|file| file.path == head)
            .expect("listed");
        assert_eq!(file.role, FileRole::Helper, "{head}");
    }
    let fit = files.fit(&FitBudget {
        gpu: None,
        bytes: 200 * GIB,
    });
    assert_eq!(
        fit.chosen.map(|file| file.path),
        Some("UD-IQ1_S/Qwen3.8-Flash-Next-UD-IQ1_S-00001-of-00002.gguf".to_owned())
    );
}
