//! A repository that is one released model folder (Edge0's) is listed as that folder: recognised by
//! its file list, sized by the files the one-button setup downloads, offered with no file to pick and
//! no quant, and never taken for it when it merely holds a `model.json` beside GGUF files.
//! Synthetic listings built from the shipped pair's own file list; nothing reaches the real hub.
//! The search of such a repository, on a loopback hub, is `model_folder_search_tests`.

use super::files::{FileRole, RepoFiles, RepoInfo};
use crate::product::pairs::shipped_candidates;
use serde_json::{Value, json};

/// A commit id, as the hub names the revision a listing describes.
const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";

/// The files of the shipped Q3_K folder with their sizes: what its one-button setup downloads, and
/// the picture reader the candidate pins, which the folder download takes as a member of the
/// folder.
fn shipped_folder() -> Vec<(String, u64)> {
    let offer = shipped_candidates()
        .iter()
        .find(|offer| offer.id == "edge0-145b-q3k")
        .expect("the shipped Edge0 candidate");
    let reader = offer.projector.as_ref().expect("the pinned picture reader");
    std::iter::once((offer.file.clone(), offer.size_bytes.expect("a size")))
        .chain(offer.extra.iter().map(|x| (x.file.clone(), x.size_bytes)))
        .chain(std::iter::once((reader.file.clone(), reader.size_bytes)))
        .collect()
}

fn sibling(path: &str, bytes: u64) -> Value {
    // The hub publishes a digest for the large files (LFS); the small ones are kept in git.
    if path.ends_with(".bin") || path.ends_with(".gguf") {
        let digest = format!("{bytes:064x}");
        return json!({ "rfilename": path, "size": bytes, "lfs": { "sha256": digest, "size": bytes } });
    }
    json!({ "rfilename": path, "size": bytes })
}

/// What a repository of that release holds besides the folder: notes, pictures, the licence texts
/// and the start script.
fn beside_the_folder() -> Vec<Value> {
    [
        (".gitattributes", 1_801),
        ("LICENSE", 13_059),
        ("NOTICE", 2_560),
        ("README.md", 40_727),
        ("start.sh", 1_058),
        ("model-bench.json", 1_248),
        ("release-scope.json", 2_534),
        ("assets/arch.svg", 25_980),
        ("assets/hero.png", 1_048_576),
        ("third-party/Qwen-LICENSE.txt", 3_235),
    ]
    .iter()
    .map(|(path, bytes)| sibling(path, *bytes))
    .collect()
}

/// The Q3_K release (every scale file) or the NVFP4 one (none), with what lies beside the folder.
pub(super) fn edge0_siblings(q3k: bool) -> (Vec<Value>, u64, usize) {
    let folder: Vec<(String, u64)> = shipped_folder()
        .into_iter()
        .filter(|(path, _)| q3k || !path.starts_with("scales/"))
        .collect();
    let bytes = folder.iter().map(|(_, bytes)| bytes).sum();
    let mut siblings: Vec<Value> = folder
        .iter()
        .map(|(path, bytes)| sibling(path, *bytes))
        .collect();
    siblings.extend(beside_the_folder());
    (siblings, bytes, folder.len())
}

fn files_of(siblings: &[Value]) -> RepoFiles {
    let info: RepoInfo = serde_json::from_value(json!({ "sha": COMMIT, "siblings": siblings }))
        .expect("a listing the hub could send");
    RepoFiles::from_info("Edge0/Example", &info)
}

#[test]
fn an_edge0_folder_is_recognised_and_sized_like_the_shipped_setup_downloads_it() {
    let (siblings, bytes, count) = edge0_siblings(true);
    let folder = files_of(&siblings).model_folder.expect("the Q3_K folder");
    // The 68 files and the byte count `pairs/candidates.toml` states for the pinned revision, and
    // the picture reader that revision holds (`[candidate.projector]`: 907,543,008 bytes).
    assert_eq!(
        (folder.engine, folder.files, folder.bytes),
        ("edge0", 69, bytes)
    );
    assert_eq!((count, bytes), (69, 105_367_159_157 + 907_543_008));
    assert!(folder.vision, "the reader is a member of the folder");
    assert_eq!(
        folder.setup, None,
        "the pairs library is the search's to ask, not the listing's"
    );

    let (siblings, bytes, count) = edge0_siblings(false);
    let folder = files_of(&siblings)
        .model_folder
        .expect("the NVFP4 folder, which has no scales");
    assert_eq!((folder.files, folder.bytes), (21, bytes));
    assert_eq!(count, 21);
    assert!(folder.vision);
}

#[test]
fn the_listing_still_holds_the_two_ggufs_that_the_pair_setup_downloads_by_name() {
    let (siblings, _, _) = edge0_siblings(true);
    let listing = files_of(&siblings);
    for name in ["model-skeleton.gguf", "ple-fp8.gguf"] {
        assert!(listing.file(name).is_some(), "{name}");
    }
    assert!(
        listing
            .files
            .iter()
            .any(|file| file.role == FileRole::Projector)
    );
}

#[test]
fn a_repository_of_quants_is_no_folder_even_with_a_model_json_beside_them() {
    let quant = |name: &str| sibling(name, 4_000_000_000);
    let ordinary = files_of(&[quant("Widget-Q4_K_M.gguf"), quant("Widget-Q8_0.gguf")]);
    assert_eq!((ordinary.model_folder, ordinary.files.len()), (None, 2));
    // A `model.json` is a file of many repositories; it names no Edge0 folder by itself.
    let with_json = files_of(&[
        sibling("model.json", 1_531),
        quant("Widget-Q4_K_M.gguf"),
        quant("Widget-Q8_0.gguf"),
    ]);
    assert_eq!((with_json.model_folder, with_json.files.len()), (None, 2));
    // Two of the three files that name a folder are not enough, whichever two.
    let three = [
        sibling("model.json", 1_531),
        sibling("experts.bin", 40_000_000_000),
        sibling("model-skeleton.gguf", 5_991_569_248),
    ];
    for left_out in 0..three.len() {
        let two: Vec<Value> = three
            .iter()
            .enumerate()
            .filter(|(index, _)| *index != left_out)
            .map(|(_, file)| file.clone())
            .collect();
        assert_eq!(files_of(&two).model_folder, None, "without file {left_out}");
    }
    // A signature file in a folder of the repository is not at its top.
    let nested = files_of(&[
        sibling("model.json", 1_531),
        sibling("experts.bin", 40_000_000_000),
        sibling("sub/model-skeleton.gguf", 5_991_569_248),
    ]);
    assert_eq!(nested.model_folder, None);
}
