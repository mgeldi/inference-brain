//! The picture reader of a model folder (Edge0's), as the listing and the plan treat it: a member of
//! the folder that is downloaded and verified with the rest, the one the engine's quant words choose
//! when a release lists several, the flag the window reads (`vision`) to tag the folder, and a folder
//! of an older revision, which holds no reader and is as whole as before: its files on the disk are
//! all there, and what is still to come is the reader alone. Listings and disks are synthetic; the
//! plan over a loopback hub is the Unix half at the end.

use super::folder_disk::look;
use super::folder_synthetic_tests::{MODEL, READER, REPO, Synthetic, published};
use super::model_folder::{FolderBlock, ModelFolder};
use super::{Endpoint, files::RepoFiles, files::RepoInfo};
use crate::product::ProductPaths;
use crate::testkit::TempDir;
use serde_json::{Value, json};

fn folder_of(info: &Value) -> ModelFolder {
    let info: RepoInfo = serde_json::from_value(info.clone()).expect("a listing the hub sends");
    RepoFiles::from_info(REPO, &info)
        .model_folder
        .expect("an Edge0 folder")
}

/// `info` with these readers listed, as large files, beside what the folder lists.
fn with_readers(folder: &Synthetic, readers: &[(&str, u64)]) -> Value {
    let mut info = folder.clone().without_reader().info();
    let siblings = info["siblings"].as_array_mut().expect("siblings");
    for (path, bytes) in readers {
        siblings.push(json!({
            "rfilename": path, "size": bytes, "blobId": "0".repeat(40),
            "lfs": { "sha256": published(path), "size": bytes, "pointerSize": 134 }
        }));
    }
    info
}

#[test]
fn the_reader_of_a_release_is_a_member_of_its_folder_with_the_digest_the_hub_publishes() {
    let folder = Synthetic::nvfp4(MODEL);
    let model = folder_of(&folder.info());

    let reader = model
        .members
        .iter()
        .find(|member| member.path == READER.0)
        .expect("the reader is a member");
    assert_eq!(reader.bytes, READER.1);
    assert_eq!(
        reader.proof,
        super::model_folder::Proof::Sha256(published(READER.0))
    );
    assert!(model.vision, "the folder holds a picture reader");
    assert!(!model.left_out.contains(&READER.0.to_owned()));
    assert_eq!(model.files as usize, folder.members().len());
    assert_eq!(model.bytes, folder.bytes());
    assert_eq!(model.block, None::<FolderBlock>);
}

#[test]
fn a_folder_of_an_older_revision_holds_no_reader_and_is_as_valid_as_before() {
    let old = Synthetic::nvfp4(MODEL).without_reader();
    let model = folder_of(&old.info());

    assert!(!model.vision);
    assert_eq!(model.block, None::<FolderBlock>, "no file is missing");
    assert!(model.members.iter().all(|member| member.path != READER.0));
    assert_eq!(model.files as usize, old.members().len());
    assert_eq!(model.bytes, old.bytes());
    assert_eq!(
        serde_json::to_value(&model).expect("the wire")["vision"],
        false
    );
}

#[test]
fn one_reader_is_a_member_the_one_the_quant_words_choose_and_the_others_are_left_out() {
    let folder = Synthetic::nvfp4(MODEL);
    let info = with_readers(
        &folder,
        &[
            ("mmproj-F16.gguf", 900),
            ("mmproj-Q8_0.gguf", 700),
            ("mmproj-BF16.gguf", 800),
        ],
    );

    let model = folder_of(&info);

    let readers: Vec<&str> = model
        .members
        .iter()
        .map(|member| member.path.as_str())
        .filter(|path| path.starts_with("mmproj"))
        .collect();
    assert_eq!(readers, ["mmproj-BF16.gguf"], "BF16 first, then F16");
    assert!(model.vision);
    assert!(model.left_out.contains(&"mmproj-F16.gguf".to_owned()));
    assert!(model.left_out.contains(&"mmproj-Q8_0.gguf".to_owned()));
    // only without BF16 does F16 come in
    let without = with_readers(
        &folder,
        &[("mmproj-F16.gguf", 900), ("mmproj-Q8_0.gguf", 700)],
    );
    let model = folder_of(&without);
    assert!(
        model
            .members
            .iter()
            .any(|member| member.path == "mmproj-F16.gguf")
    );
    assert!(model.left_out.contains(&"mmproj-Q8_0.gguf".to_owned()));
}

#[test]
fn a_reader_in_a_folder_the_download_leaves_out_or_under_a_name_no_system_writes_is_no_member() {
    let folder = Synthetic::nvfp4(MODEL);
    let info = with_readers(
        &folder,
        &[
            ("assets/mmproj-F16.gguf", 900),
            ("mmproj with space.gguf", 900),
            ("third-party/mmproj-BF16.gguf", 900),
        ],
    );

    let model = folder_of(&info);

    assert!(!model.vision, "none of them is one the download takes");
    for path in [
        "assets/mmproj-F16.gguf",
        "mmproj with space.gguf",
        "third-party/mmproj-BF16.gguf",
    ] {
        assert!(model.left_out.contains(&path.to_owned()), "{path}");
        assert!(
            model.members.iter().all(|member| member.path != path),
            "{path}"
        );
    }
}

#[test]
fn a_gguf_that_is_not_a_reader_stays_a_member_whatever_it_is_called() {
    let folder = Synthetic::nvfp4(MODEL);
    let model = folder_of(&folder.without_reader().info());
    assert!(
        model
            .members
            .iter()
            .any(|member| member.path == "model-skeleton.gguf"),
        "the two GGUF files of the folder are members"
    );
    assert!(
        model
            .members
            .iter()
            .any(|member| member.path == "ple-fp8.gguf")
    );
}

#[test]
fn a_folder_of_the_old_revision_on_the_disk_needs_the_reader_alone_and_is_not_called_incomplete() {
    let temp = TempDir::new("folder-reader-disk");
    let paths = ProductPaths::from_root(temp.join("app"));
    let model = folder_of(&Synthetic::nvfp4(MODEL).info());
    let root = paths.models.join("Edge0").join("Edge0-Test-NVFP4");
    // every member of the old revision is whole in the models folder, the reader is not there
    for member in model
        .members
        .iter()
        .filter(|member| member.path != READER.0)
    {
        let file = member
            .path
            .split('/')
            .fold(root.clone(), |path, part| path.join(part));
        std::fs::create_dir_all(file.parent().expect("a folder")).expect("make the folder");
        let bytes = usize::try_from(member.bytes).expect("small");
        std::fs::write(file, vec![0_u8; bytes]).expect("a file");
    }

    let disk = look(&Endpoint::hub(), &paths, REPO, &model.members);

    assert_eq!(disk.whole_bytes, model.bytes - READER.1);
    assert_eq!(disk.still_to_come(model.bytes), READER.1);
    assert_eq!(model.block, None::<FolderBlock>);
}

#[cfg(unix)]
mod over_a_hub {
    //! The plan of a folder with a reader, and of one without, from a loopback hub.

    use super::super::fake_hub_tests::{COMMIT, Fixture};
    use super::super::folder_plan::plan;
    use super::super::{Hub, folder_plan::FolderPlan};
    use super::{MODEL, READER, REPO, Synthetic, published};
    use crate::product::ProductError;
    use crate::product::pairs::{FolderSetupRequest, resolved_for};

    fn planned(folder: &Synthetic) -> Result<FolderPlan, ProductError> {
        let hub = folder.hub(folder.served());
        let fixture = Fixture::at(&hub).with_free_bytes(64 << 30);
        let hub = Hub::open(
            &fixture.service.inner.keyring,
            &fixture.service.inner.hf_endpoint,
        )
        .expect("the hub opens")
        .for_job(&fixture.job);
        plan(
            &hub,
            &fixture.service.inner.paths,
            &FolderSetupRequest {
                repo: REPO.to_owned(),
                revision: COMMIT.to_owned(),
            },
            &fixture.job,
        )
    }

    #[test]
    fn the_plan_lists_the_reader_with_its_digest_the_hub_published() {
        let folder = Synthetic::nvfp4(MODEL);

        let plan = planned(&folder).expect("the folder is planned");

        let reader = plan
            .files
            .iter()
            .find(|file| file.path == READER.0)
            .expect("the reader is a file of the plan");
        assert_eq!(
            (reader.bytes, reader.sha256.as_str()),
            (READER.1, published(READER.0).as_str())
        );
        assert_eq!(plan.files.len(), folder.members().len());
        // the offer the chain takes it for pins that file (`pairs::folder_reader_tests`)
        assert!(resolved_for(&plan.repo, &plan.licence, &plan.files, None).is_some());
    }

    #[test]
    fn a_plan_of_an_older_revision_lists_no_reader_and_is_planned_all_the_same() {
        let old = Synthetic::nvfp4(MODEL).without_reader();

        let plan = planned(&old).expect("the old folder is planned all the same");

        assert!(plan.files.iter().all(|file| file.path != READER.0));
        assert!(resolved_for(&plan.repo, &plan.licence, &plan.files, None).is_some());
    }
}
