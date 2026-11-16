//! What a model folder already has on this PC: the members whole in the models folder (by path and
//! size), the partials an interrupted setup left in staging (by the version the listing states), and
//! the room of the disk. Real files in a `TempDir`; the room is the disk's own and asserted only
//! where it is a fact of the test.

use super::download::staged_part;
use super::folder_disk::look;
use super::folder_synthetic_tests::{MODEL, REPO, Synthetic, published};
use super::model_folder::Proof;
use super::{
    Endpoint,
    files::{RepoFiles, RepoInfo},
};
use crate::product::ProductPaths;
use crate::testkit::TempDir;

fn paths_in(temp: &TempDir) -> ProductPaths {
    ProductPaths::from_root(temp.join("app"))
}

#[test]
fn a_member_is_whole_by_its_path_and_its_size_and_a_staged_partial_counts_as_arrived() {
    let temp = TempDir::new("folder-disk");
    let paths = paths_in(&temp);
    let folder = Synthetic::nvfp4(MODEL);
    let info: RepoInfo = serde_json::from_value(folder.info()).expect("a listing");
    let model = RepoFiles::from_info(REPO, &info)
        .model_folder
        .expect("an Edge0 folder");
    let root = paths.models.join("Edge0").join("Edge0-Test-NVFP4");
    let write = |path: &std::path::Path, bytes: usize| {
        std::fs::create_dir_all(path.parent().expect("a folder")).expect("make the folder");
        std::fs::write(path, vec![0_u8; bytes]).expect("a file");
    };

    // nothing is here yet
    let none = look(&Endpoint::hub(), &paths, REPO, &model.members);
    assert_eq!((none.whole_bytes, none.staged_bytes), (0, 0));

    // a small file of the right size, a large one of the right size, one of another size, and a
    // file in a folder of the repository
    let sized = |path: &str| {
        model
            .members
            .iter()
            .find(|m| m.path == path)
            .expect(path)
            .bytes
    };
    write(
        &root.join("index.txt"),
        usize::try_from(sized("index.txt")).expect("small"),
    );
    write(
        &root.join("labels.bin"),
        usize::try_from(sized("labels.bin")).expect("small"),
    );
    write(&root.join("dense.bin"), 7);
    write(
        &root.join("mtp").join("dense.bin"),
        usize::try_from(sized("mtp/dense.bin")).expect("small"),
    );
    // an earlier run staged part of a large file, under the version the listing states for it
    let Proof::Sha256(digest) = model
        .members
        .iter()
        .find(|member| member.path == "profile.bin")
        .expect("profile.bin")
        .proof
        .clone()
    else {
        panic!("a large file is listed with its digest");
    };
    assert_eq!(digest, published("profile.bin"));
    let part = staged_part(&paths.staging, REPO, "profile.bin", &digest).expect("a name");
    write(&part, 50);
    // a partial of another version counts for nothing
    let other = staged_part(&paths.staging, REPO, "ple-fp8.gguf", &"f".repeat(64)).expect("a name");
    write(&other, 99);

    let here = look(&Endpoint::hub(), &paths, REPO, &model.members);

    assert_eq!(
        here.whole_bytes,
        sized("index.txt") + sized("labels.bin") + sized("mtp/dense.bin")
    );
    assert_eq!(here.staged_bytes, 50);
    assert!(
        here.free_bytes.is_some(),
        "the disk of the temporary folder can be asked"
    );
    assert_eq!(
        here.still_to_come(model.bytes),
        model.bytes - here.whole_bytes - 50
    );
}
