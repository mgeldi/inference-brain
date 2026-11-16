//! The plan of a model folder download read from a loopback hub that lists a synthetic Edge0 folder
//! (`folder_synthetic_tests`): a file the hub keeps in git is asked at the listed commit and held
//! to its length and its git object id, no large file and nothing beside the folder is asked for,
//! every refusal comes before a large byte, and the plan writes nothing. The rules themselves, on
//! listings and bytes with no hub, are `folder_plan_tests`; the hub needs the Unix half of the
//! testkit.

use super::fake_hub_tests::{COMMIT, FakeHub, Fixture};
use super::folder_plan::{FolderPlan, plan};
use super::folder_synthetic_tests::{MODEL, REPO, Synthetic, published, sha256_hex};
use super::git_blob::object_id;
use super::{HfError, Hub};
use crate::product::ProductError;
use crate::product::pairs::FolderSetupRequest;
use serde_json::{Value, json};

/// Room for any synthetic folder.
const ROOM: u64 = 64 << 30;

fn request(revision: &str) -> FolderSetupRequest {
    FolderSetupRequest {
        repo: REPO.to_owned(),
        revision: revision.to_owned(),
    }
}

fn plan_at(fixture: &Fixture, revision: &str) -> Result<FolderPlan, ProductError> {
    let hub = Hub::open(
        &fixture.service.inner.keyring,
        &fixture.service.inner.hf_endpoint,
    )
    .expect("the hub opens")
    .for_job(&fixture.job);
    plan(
        &hub,
        &fixture.service.inner.paths,
        &request(revision),
        &fixture.job,
    )
}

/// The refusal of the plan, as the hub client's own error.
fn refusal(result: Result<FolderPlan, ProductError>) -> HfError {
    match result.expect_err("the plan is refused") {
        ProductError::HuggingFace(error) => error,
        other => panic!("not a refusal of the hub client: {other}"),
    }
}

/// The paths a hub was asked for the bytes of, in the order asked, each with the revision.
fn fetched(hub: &FakeHub) -> Vec<(String, String)> {
    hub.requests()
        .iter()
        .filter_map(|seen| {
            let (_, after) = seen.path.split_once("/resolve/")?;
            let (revision, path) = after.split_once('/')?;
            Some((revision.to_owned(), path.to_owned()))
        })
        .collect()
}

#[test]
fn every_member_gets_a_digest_and_only_the_git_kept_files_are_read_at_the_commit() {
    let folder = Synthetic::nvfp4(MODEL);
    let hub = folder.hub(folder.served());
    let fixture = Fixture::at(&hub).with_free_bytes(ROOM);
    let before = fixture.tree();

    let planned = plan_at(&fixture, COMMIT).expect("the folder is planned");

    assert_eq!(planned.repo, REPO);
    assert_eq!(planned.revision, COMMIT);
    assert_eq!(planned.model_name, MODEL);
    assert_eq!(planned.licence, "other: edge0-community-model-1.0");
    let paths: Vec<&str> = planned
        .files
        .iter()
        .map(|file| file.path.as_str())
        .collect();
    assert_eq!(paths, folder.members(), "every member, by path");
    assert_eq!(
        planned.files.iter().map(|file| file.bytes).sum::<u64>(),
        folder.bytes()
    );
    for file in &planned.files {
        let digest = match folder.git.iter().find(|(path, _)| *path == file.path) {
            // a small file: the SHA-256 of exactly the bytes whose object id was checked
            Some((_, body)) => sha256_hex(body),
            // a large file: the hub's own
            None => published(&file.path),
        };
        assert_eq!(file.sha256, digest, "{}", file.path);
    }
    assert_eq!(
        planned.left_out,
        folder.left_out(),
        "README, pictures, the licence texts, the start script, the picture reader and the notes"
    );

    // Only the small files were asked for, each at the commit of the listing: no large file, and
    // nothing that lies beside the folder.
    let mut asked = fetched(&hub);
    asked.sort();
    let mut small: Vec<(String, String)> = folder
        .git
        .iter()
        .map(|(path, _)| (COMMIT.to_owned(), path.clone()))
        .collect();
    small.sort();
    assert_eq!(asked, small);
    assert_eq!(fixture.tree(), before, "the plan wrote nothing");
}

#[test]
fn bytes_that_do_not_match_the_listed_object_id_are_refused_and_nothing_is_written() {
    let folder = Synthetic::nvfp4(MODEL);
    let original = folder.bytes_of("index.txt");
    // the same length, one byte different: only the object id tells
    let mut changed = original.to_vec();
    changed[0] ^= 0x01;
    assert_eq!(changed.len(), original.len());
    assert_ne!(object_id(&changed), object_id(original));
    let hub = folder.hub(folder.serving("index.txt", &changed));
    let fixture = Fixture::at(&hub).with_free_bytes(ROOM);
    let before = fixture.tree();

    let refused = plan_at(&fixture, COMMIT);

    let error = refusal(refused);
    let HfError::GitObjectMismatch {
        file,
        listed,
        found,
        ..
    } = &error
    else {
        panic!("not the mismatch: {error}");
    };
    assert_eq!(file, "index.txt");
    assert!(listed.contains(&object_id(original)), "{listed}");
    assert!(found.contains(&object_id(&changed)), "{found}");
    assert_eq!(fixture.tree(), before, "nothing was written");
    assert_eq!(
        error.folder_result(),
        Some(json!({"error_code": "git_object_mismatch", "file": "index.txt"}))
    );
}

#[test]
fn a_file_that_changed_size_is_refused_whether_it_grew_or_shrank() {
    let folder = Synthetic::nvfp4(MODEL);
    let original = folder.bytes_of("native_experts.txt").to_vec();
    let grown = [original.clone(), b"x".to_vec()].concat();
    let shrunk = original[..original.len() - 1].to_vec();
    for (served, found) in [(grown, "more than"), (shrunk, "bytes")] {
        let hub = folder.hub(folder.serving("native_experts.txt", &served));
        let fixture = Fixture::at(&hub).with_free_bytes(ROOM);
        let error = refusal(plan_at(&fixture, COMMIT));
        let HfError::GitObjectMismatch {
            file, found: said, ..
        } = &error
        else {
            panic!("not the mismatch: {error}");
        };
        assert_eq!(file, "native_experts.txt");
        assert!(said.contains(found), "{said}");
    }
}

#[test]
fn a_large_file_without_a_published_digest_stops_the_plan_before_any_byte_is_asked() {
    // a weights file the hub lists with no `lfs` entry: nothing but its object id, which is not a
    // digest of weights
    let mut listing = Synthetic::nvfp4(MODEL);
    let hub_listing = |listing: &Synthetic, edit: &dyn Fn(&mut Value)| {
        let mut info = listing.info();
        edit(&mut info);
        FakeHub::start(
            vec![(REPO, info)],
            json!([]),
            super::fake_hub_tests::Serving::ByPath(listing.served()),
        )
    };
    let hub = hub_listing(&listing, &|info| {
        for sibling in info["siblings"].as_array_mut().expect("siblings") {
            if sibling["rfilename"] == "ple-fp8.gguf" {
                sibling.as_object_mut().expect("an entry").remove("lfs");
            }
        }
    });
    let fixture = Fixture::at(&hub).with_free_bytes(ROOM);
    let error = refusal(plan_at(&fixture, COMMIT));
    assert!(
        matches!(&error, HfError::FileUnverifiable { file, .. } if file == "ple-fp8.gguf"),
        "{error}"
    );
    assert!(
        fetched(&hub).is_empty(),
        "no byte of the folder was asked for"
    );

    // a git-kept file above the 16 MiB cap is no better, whatever its extension
    listing.git.push(("big.txt".to_owned(), Vec::new()));
    let hub = hub_listing(&listing, &|info| {
        for sibling in info["siblings"].as_array_mut().expect("siblings") {
            if sibling["rfilename"] == "big.txt" {
                sibling["size"] = json!(17 * 1024 * 1024);
            }
        }
    });
    let fixture = Fixture::at(&hub).with_free_bytes(ROOM);
    let error = refusal(plan_at(&fixture, COMMIT));
    assert!(
        matches!(&error, HfError::FileUnverifiable { file, .. } if file == "big.txt"),
        "{error}"
    );
    assert!(
        fetched(&hub).is_empty(),
        "no byte of the folder was asked for"
    );
    assert_eq!(
        error.folder_result(),
        Some(json!({"error_code": "file_unverifiable", "file": "big.txt"}))
    );
}

#[test]
fn a_model_json_listed_far_above_the_cap_is_refused_before_a_byte_of_it_is_asked() {
    // the hub keeps `model.json` in LFS and lists 50 GB for it, with the SHA-256 it publishes: the
    // plan would have to read it whole into memory to name the model
    let mut folder = Synthetic::nvfp4(MODEL);
    folder.git.retain(|(path, _)| path != "model.json");
    folder.lfs.push(("model.json".to_owned(), 50 << 30));
    let hub = folder.hub(folder.served());
    let fixture = Fixture::at(&hub).with_free_bytes(ROOM << 10);
    let before = fixture.tree();

    let error = refusal(plan_at(&fixture, COMMIT));

    assert!(
        matches!(&error, HfError::TooLarge { file, limit, .. }
            if file == "model.json" && *limit == 16 << 20),
        "{error}"
    );
    assert!(
        fetched(&hub).is_empty(),
        "not a byte of any file was asked for"
    );
    assert_eq!(fixture.tree(), before, "the plan wrote nothing");
}

#[test]
fn a_listing_with_no_commit_or_another_one_is_refused() {
    let mut folder = Synthetic::nvfp4(MODEL);
    folder.sha = None;
    let hub = folder.hub(folder.served());
    let fixture = Fixture::at(&hub).with_free_bytes(ROOM);
    let error = refusal(plan_at(&fixture, COMMIT));
    assert!(matches!(error, HfError::FolderNoCommit { .. }), "{error}");
    assert_eq!(
        error.folder_result(),
        Some(json!({"error_code": "no_commit"}))
    );

    // the page showed an older commit than the hub lists now
    let folder = Synthetic::nvfp4(MODEL);
    let hub = folder.hub(folder.served());
    let fixture = Fixture::at(&hub).with_free_bytes(ROOM);
    let older = "fedcba9876543210fedcba9876543210fedcba98";
    let error = refusal(plan_at(&fixture, older));
    assert!(
        matches!(error, HfError::FolderRevisionMoved { .. }),
        "{error}"
    );
    assert!(
        fetched(&hub).is_empty(),
        "nothing was read at the new commit"
    );
    assert_eq!(
        error.folder_result(),
        Some(json!({"error_code": "folder_revision_moved"}))
    );
}

#[test]
fn a_folder_that_lacks_a_file_edge0_needs_names_the_first_missing_one() {
    for missing in ["profile.bin", "latent_dense_q8.bin", "tokenizer/vocab.json"] {
        let mut folder = Synthetic::nvfp4(MODEL);
        folder.lfs.retain(|(path, _)| path != missing);
        folder.git.retain(|(path, _)| path != missing);
        let hub = folder.hub(folder.served());
        let fixture = Fixture::at(&hub).with_free_bytes(ROOM);
        let error = refusal(plan_at(&fixture, COMMIT));
        assert!(
            matches!(&error, HfError::FolderIncomplete { file, .. } if file == missing),
            "{missing}: {error}"
        );
        assert!(fetched(&hub).is_empty(), "{missing}: no byte was asked for");
    }
    // a repository that is no folder at all is incomplete at its signature
    let mut folder = Synthetic::nvfp4(MODEL);
    folder.lfs.retain(|(path, _)| path != "experts.bin");
    let hub = folder.hub(folder.served());
    let fixture = Fixture::at(&hub).with_free_bytes(ROOM);
    let error = refusal(plan_at(&fixture, COMMIT));
    assert!(
        matches!(&error, HfError::FolderIncomplete { file, .. } if file == "experts.bin"),
        "{error}"
    );
    assert_eq!(
        error.folder_result(),
        Some(json!({"error_code": "incomplete", "file": "experts.bin"}))
    );
}

#[test]
fn a_model_the_installed_edge0_does_not_run_is_refused_after_its_model_json_alone() {
    for name in ["edge0-999b-q3k", "something-else", ""] {
        let folder = Synthetic::nvfp4(name);
        let hub = folder.hub(folder.served());
        let fixture = Fixture::at(&hub).with_free_bytes(ROOM);
        let before = fixture.tree();

        let error = refusal(plan_at(&fixture, COMMIT));

        assert!(
            matches!(&error, HfError::FolderModelUnknown { name: said, .. }
                if said == if name.is_empty() { "unknown" } else { name }),
            "{name}: {error}"
        );
        // not a byte of the large files, and not one of the other small ones
        assert_eq!(
            fetched(&hub),
            vec![(COMMIT.to_owned(), "model.json".to_owned())],
            "{name}"
        );
        assert_eq!(fixture.tree(), before, "{name}: nothing was written");
    }
    let error = HfError::FolderModelUnknown {
        repo: REPO.to_owned(),
        name: "edge0-999b-q3k".to_owned(),
    };
    assert_eq!(
        error.folder_result(),
        Some(json!({"error_code": "folder_model_unknown", "name": "edge0-999b-q3k"}))
    );
}

#[test]
fn a_q3k_release_needs_its_scales_and_the_other_releases_do_not() {
    let without = Synthetic::q3k(0);
    let hub = without.hub(without.served());
    let fixture = Fixture::at(&hub).with_free_bytes(ROOM);
    let error = refusal(plan_at(&fixture, COMMIT));
    assert!(
        matches!(&error, HfError::FolderIncomplete { file, .. } if file == "scales/*.f32"),
        "{error}"
    );

    let with = Synthetic::q3k(3);
    let hub = with.hub(with.served());
    let fixture = Fixture::at(&hub).with_free_bytes(ROOM);
    let planned = plan_at(&fixture, COMMIT).expect("a Q3_K folder with its scales");
    assert_eq!(planned.model_name, "edge0-145b-q3k");
    assert!(
        planned
            .files
            .iter()
            .any(|file| file.path == "scales/l2.f32")
    );
}

#[test]
fn a_disk_without_room_for_what_is_left_refuses_and_a_folder_already_here_needs_none() {
    let folder = Synthetic::nvfp4(MODEL);
    let hub = folder.hub(folder.served());
    let tight = Fixture::at(&hub).with_free_bytes(folder.bytes());
    let error = refusal(plan_at(&tight, COMMIT));
    let HfError::FolderNoRoom { need, free, .. } = error else {
        panic!("not the room refusal: {error}");
    };
    assert_eq!((need, free), (folder.bytes(), folder.bytes()));
    assert!(fetched(&hub).is_empty(), "no byte was asked for");

    // The same disk, with the folder whole in the models folder: nothing is left to download.
    let fixture = Fixture::at(&hub).with_free_bytes(1);
    let models = fixture.service.inner.paths.models.join(REPO);
    for path in folder.members() {
        let size = folder
            .lfs
            .iter()
            .find(|(name, _)| *name == path)
            .map_or_else(
                || folder.bytes_of(&path).len(),
                |(_, size)| usize::try_from(*size).expect("a small size"),
            );
        let target = models.join(&path);
        std::fs::create_dir_all(target.parent().expect("a folder")).expect("make the folder");
        std::fs::write(&target, vec![0_u8; size]).expect("a file of the listed size");
    }
    plan_at(&fixture, COMMIT).expect("the folder is whole on this disk: nothing is to come");
}

#[test]
fn a_card_with_no_licence_and_a_gated_repository_are_refused_as_a_download_is() {
    let mut folder = Synthetic::nvfp4(MODEL);
    folder.licence = None;
    let hub = folder.hub(folder.served());
    let fixture = Fixture::at(&hub).with_free_bytes(ROOM);
    assert!(matches!(
        refusal(plan_at(&fixture, COMMIT)),
        HfError::NoLicence { .. }
    ));

    let folder = Synthetic::nvfp4(MODEL);
    let mut info = folder.info();
    info["gated"] = json!("manual");
    let hub = FakeHub::start(
        vec![(REPO, info)],
        json!([]),
        super::fake_hub_tests::Serving::ByPath(folder.served()),
    );
    let fixture = Fixture::at(&hub).with_free_bytes(ROOM);
    assert!(matches!(
        refusal(plan_at(&fixture, COMMIT)),
        HfError::Gated { .. }
    ));
    assert!(fetched(&hub).is_empty());
}

#[test]
fn a_plan_of_a_cancelled_job_ends_cancelled_and_asks_for_no_file() {
    let folder = Synthetic::nvfp4(MODEL);
    let hub = folder.hub(folder.served());
    let fixture = Fixture::at(&hub).with_free_bytes(ROOM);
    fixture
        .service
        .cancel_job(fixture.job.id())
        .expect("the job is cancelled");

    let error = plan_at(&fixture, COMMIT).expect_err("a cancelled plan");

    assert!(error.is_cancelled(), "{error}");
    assert!(fetched(&hub).is_empty());
}
