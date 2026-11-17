//! The rules of the plan of a model folder download, on listings and bytes with no hub and no disk
//! of the test's own (so they run on every target): what a listing proves of each member, a git
//! object id that does not match, what a plan refuses before a byte, a path that no system could
//! write, and the codes of the refusals. The same plan read from a loopback hub is
//! `folder_plan_hub_tests`.

use super::download::Names;
use super::files::{RepoFiles, RepoInfo};
use super::folder_disk::Disk;
use super::folder_plan::{
    At, accept, admit, commit_of, complete, held_in_memory, held_to_object_id, held_to_sha256,
    lands_well, model_name_of, plain_names, recognised, room_for,
};
use super::folder_synthetic_tests::{COMMIT, MODEL, REPO, Synthetic, model_json, published};
use super::git_blob::{GIT_KEPT_MAX_BYTES, object_id};
use super::model_folder::{FolderBlock, Member, Proof};
use super::{HfError, MAX_MODEL_BYTES};
use crate::product::pairs::FolderSetupRequest;
use crate::product::{ProductError, ProductPaths};
use crate::testkit::TempDir;
use serde_json::{Value, json};

const AT: At<'static> = At {
    repo: REPO,
    commit: COMMIT,
};

fn request(revision: &str) -> FolderSetupRequest {
    FolderSetupRequest {
        repo: REPO.to_owned(),
        revision: revision.to_owned(),
    }
}

/// The listing a hub would answer for `info`.
fn listed(info: &Value) -> RepoFiles {
    let info: RepoInfo = serde_json::from_value(info.clone()).expect("a listing the hub sends");
    RepoFiles::from_info(REPO, &info)
}

/// The member of the folder `folder` lists at `path`.
fn member(folder: &Synthetic, path: &str) -> Member {
    listed(&folder.info())
        .model_folder
        .expect("an Edge0 folder")
        .members
        .into_iter()
        .find(|member| member.path == path)
        .unwrap_or_else(|| panic!("{path} is a member"))
}

fn small(path: &str, bytes: u64, proof: Proof) -> Member {
    Member {
        path: path.to_owned(),
        bytes,
        proof,
    }
}

#[test]
fn a_listing_gives_every_member_what_it_proves_and_names_what_it_leaves_out() {
    let folder = Synthetic::nvfp4(MODEL);
    let model = listed(&folder.info())
        .model_folder
        .expect("an Edge0 folder");

    let paths: Vec<&str> = model
        .members
        .iter()
        .map(|member| member.path.as_str())
        .collect();
    assert_eq!(paths, folder.members(), "every member, by path");
    assert_eq!((model.files as usize, model.bytes), (17, folder.bytes()));
    assert!(model.vision, "the folder holds its picture reader");
    for member in &model.members {
        let proof = match folder.git.iter().find(|(path, _)| *path == member.path) {
            // a small file: the git object id of its bytes
            Some((_, body)) => Proof::GitObject(object_id(body)),
            // a large file: the SHA-256 the hub publishes
            None => Proof::Sha256(published(&member.path)),
        };
        assert_eq!(member.proof, proof, "{}", member.path);
    }
    assert_eq!(
        model.left_out,
        folder.left_out(),
        "README, pictures, the licence texts, the start script and the notes"
    );
    assert_eq!(
        (model.revision.as_deref(), model.block),
        (Some(COMMIT), None)
    );
}

#[test]
fn a_file_in_lfs_is_never_taken_on_an_object_id_and_a_bad_id_proves_nothing() {
    let folder = Synthetic::nvfp4(MODEL);
    let mut info = folder.info();
    for sibling in info["siblings"].as_array_mut().expect("siblings") {
        match sibling["rfilename"].as_str().unwrap_or_default() {
            // `lfs` with a digest that is no SHA-256: the pointer's id is no proof of the bytes
            "dense.bin" => sibling["lfs"]["sha256"] = json!("not-a-digest"),
            // no `lfs` and no usable object id
            "index.txt" => sibling["blobId"] = json!("abc"),
            "native_experts.txt" => {
                sibling.as_object_mut().expect("an entry").remove("blobId");
            }
            _ => {}
        }
    }
    let model = listed(&info).model_folder.expect("an Edge0 folder");
    let proof_of = |path: &str| {
        model
            .members
            .iter()
            .find(|member| member.path == path)
            .map(|member| member.proof.clone())
    };
    for path in ["dense.bin", "index.txt", "native_experts.txt"] {
        assert_eq!(proof_of(path), Some(Proof::Nothing), "{path}");
    }
    assert!(matches!(proof_of("experts.bin"), Some(Proof::Sha256(_))));
}

#[test]
fn bytes_held_to_their_listed_object_id_become_a_file_with_their_own_sha256() {
    let folder = Synthetic::nvfp4(MODEL);
    let model = member(&folder, "index.txt");
    let Proof::GitObject(id) = &model.proof else {
        panic!("a small file is listed with its object id");
    };
    let body = folder.bytes_of("index.txt");

    let file = held_to_object_id(&AT, &model, id, body).expect("the bytes are the listed file");

    assert_eq!(
        (file.path.as_str(), file.bytes),
        ("index.txt", body.len() as u64)
    );
    assert_eq!(file.sha256, super::folder_synthetic_tests::sha256_hex(body));
}

#[test]
fn bytes_that_are_not_the_listed_file_are_refused_whatever_is_wrong_with_them() {
    let folder = Synthetic::nvfp4(MODEL);
    let model = member(&folder, "index.txt");
    let Proof::GitObject(id) = &model.proof else {
        panic!("a small file is listed with its object id");
    };
    let body = folder.bytes_of("index.txt");
    let mut changed = body.to_vec();
    changed[0] ^= 0x01;
    let grown = [body, b"x".as_slice()].concat();
    let shrunk = body[..body.len() - 1].to_vec();
    for (served, said) in [
        // the same length, one byte different: only the object id tells
        (
            changed.clone(),
            format!("git object {}", object_id(&changed)),
        ),
        (grown, format!("{} bytes", body.len() + 1)),
        (shrunk, format!("{} bytes", body.len() - 1)),
        (Vec::new(), "0 bytes".to_owned()),
    ] {
        let error = held_to_object_id(&AT, &model, id, &served).expect_err("not the listed file");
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
        assert!(listed.contains(id), "{listed}");
        assert!(found.contains(&said), "{said}: {found}");
        assert_eq!(
            error.folder_result(),
            Some(json!({"error_code": "git_object_mismatch", "file": "index.txt"}))
        );
    }
}

#[test]
fn bytes_held_to_a_published_sha256_that_they_do_not_have_are_refused() {
    let folder = Synthetic::nvfp4(MODEL);
    let model = member(&folder, "dense.bin");
    let Proof::Sha256(digest) = &model.proof else {
        panic!("a large file is listed with its digest");
    };
    let error = held_to_sha256(&model, digest, b"other bytes").expect_err("not the file");
    assert!(
        matches!(&error, HfError::ChecksumMismatch { file, expected, .. }
            if file == "dense.bin" && expected == digest),
        "{error}"
    );
    let bytes = b"the bytes";
    let right = super::folder_synthetic_tests::sha256_hex(bytes);
    assert_eq!(
        held_to_sha256(&model, &right, bytes)
            .expect("the digest holds")
            .sha256,
        right
    );
}

#[test]
fn a_weights_file_or_a_large_file_with_no_published_digest_is_never_admitted() {
    let git = |path: &str, bytes: u64| small(path, bytes, Proof::GitObject(object_id(b"x")));
    // a small file in git is admitted on its object id, up to the cap, and a GGUF never is
    assert!(admit(&AT, &git("index.txt", 100)).is_ok());
    assert!(admit(&AT, &git("index.txt", GIT_KEPT_MAX_BYTES)).is_ok());
    for refused in [
        git("index.txt", GIT_KEPT_MAX_BYTES + 1),
        git("ple-fp8.gguf", 100),
        small("dense.bin", 100, Proof::Nothing),
        small(
            "experts.bin",
            40_000_000_000,
            Proof::GitObject(object_id(b"x")),
        ),
    ] {
        let error = admit(&AT, &refused).expect_err(&refused.path);
        assert!(
            matches!(&error, HfError::FileUnverifiable { file, .. } if *file == refused.path),
            "{}: {error}",
            refused.path
        );
    }
    // a file the hub published a digest for is admitted at any size this client writes
    let large = small(
        "experts.bin",
        40_000_000_000,
        Proof::Sha256(published("experts.bin")),
    );
    assert!(admit(&AT, &large).is_ok());
    let huge = small(
        "experts.bin",
        MAX_MODEL_BYTES + 1,
        Proof::Sha256(published("x")),
    );
    assert!(matches!(admit(&AT, &huge), Err(HfError::TooLarge { .. })));
    assert_eq!(
        admit(&AT, &git("big.txt", GIT_KEPT_MAX_BYTES + 1))
            .expect_err("above the cap")
            .folder_result(),
        Some(json!({"error_code": "file_unverifiable", "file": "big.txt"}))
    );
}

#[test]
fn a_commit_is_needed_and_it_must_be_the_one_the_page_showed() {
    let folder = Synthetic::nvfp4(MODEL);
    let model = listed(&folder.info()).model_folder.expect("a folder");
    assert_eq!(
        commit_of(&model, &request(COMMIT)).expect("the same"),
        COMMIT
    );
    assert!(commit_of(&model, &request(&COMMIT.to_ascii_uppercase())).is_ok());
    let error = commit_of(&model, &request("fedcba9876543210fedcba9876543210fedcba98"))
        .expect_err("another commit");
    assert!(
        matches!(error, HfError::FolderRevisionMoved { .. }),
        "{error}"
    );
    assert_eq!(
        error.folder_result(),
        Some(json!({"error_code": "folder_revision_moved"}))
    );

    // no `sha`, and one that is no commit (a branch name is no commit)
    for sha in [None, Some("main".to_owned()), Some(COMMIT[..12].to_owned())] {
        let mut without = Synthetic::nvfp4(MODEL);
        without.sha = sha.clone();
        let model = listed(&without.info()).model_folder.expect("a folder");
        assert_eq!(model.revision, None, "{sha:?}");
        assert_eq!(model.block, Some(FolderBlock::NoCommit), "{sha:?}");
        let error = commit_of(&model, &request(COMMIT)).expect_err("no commit");
        assert!(matches!(error, HfError::FolderNoCommit { .. }), "{error}");
        assert!(matches!(
            complete(&model, REPO),
            Err(HfError::FolderNoCommit { .. })
        ));
        assert_eq!(
            error.folder_result(),
            Some(json!({"error_code": "no_commit"}))
        );
    }
}

#[test]
fn a_folder_that_lacks_a_file_edge0_needs_names_the_first_missing_one() {
    for missing in [
        "profile.bin",
        "latent_dense_q8.bin",
        "tokenizer/vocab.json",
        "mtp/dense.txt",
    ] {
        let mut folder = Synthetic::nvfp4(MODEL);
        folder.lfs.retain(|(path, _)| path != missing);
        folder.git.retain(|(path, _)| path != missing);
        let model = listed(&folder.info()).model_folder.expect("a folder");
        assert_eq!(
            model.block,
            Some(FolderBlock::Incomplete {
                file: missing.to_owned()
            }),
            "{missing}"
        );
        let error = complete(&model, REPO).expect_err(missing);
        assert!(
            matches!(&error, HfError::FolderIncomplete { file, .. } if file == missing),
            "{missing}: {error}"
        );
    }
    // the folder the page lists is complete
    let model = listed(&Synthetic::nvfp4(MODEL).info())
        .model_folder
        .expect("a folder");
    assert!(complete(&model, REPO).is_ok());
}

#[test]
fn a_repository_that_is_no_folder_is_incomplete_at_the_file_of_its_signature() {
    let mut folder = Synthetic::nvfp4(MODEL);
    folder.lfs.retain(|(path, _)| path != "experts.bin");
    let error = recognised(&listed(&folder.info())).expect_err("no experts, no folder");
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
fn only_a_model_the_installed_edge0_runs_is_taken_and_a_q3k_one_needs_its_scales() {
    let with_scales = Synthetic::q3k(2);
    let scales = listed(&with_scales.info()).model_folder.expect("a folder");
    for name in ["edge0-145b-q3k", "edge0-120b-q3k"] {
        assert_eq!(
            model_name_of(&AT, &scales.members, &model_json(name))
                .as_deref()
                .ok(),
            Some(name),
            "{name}"
        );
    }
    let bare = listed(&Synthetic::nvfp4(MODEL).info())
        .model_folder
        .expect("a folder");
    for name in ["edge0-145b-fp4", "edge0-120b-fp4"] {
        assert_eq!(
            model_name_of(&AT, &bare.members, &model_json(name))
                .as_deref()
                .ok(),
            Some(name),
            "{name}: no scales are needed"
        );
    }
    // a Q3_K release without a single scales file is incomplete, and says which
    let error = model_name_of(&AT, &bare.members, &model_json("edge0-145b-q3k"))
        .expect_err("the scales are missing");
    assert!(
        matches!(&error, HfError::FolderIncomplete { file, .. } if file == "scales/*.f32"),
        "{error}"
    );
    // the others are models the engine does not register, named as the folder names them
    for (bytes, said) in [
        (model_json("edge0-999b-q3k"), "edge0-999b-q3k"),
        (model_json(""), "unknown"),
        (b"{}".to_vec(), "unknown"),
        (b"not json at all".to_vec(), "unknown"),
        (br#"{"model_name": 7}"#.to_vec(), "unknown"),
    ] {
        let error = model_name_of(&AT, &scales.members, &bytes).expect_err(said);
        assert!(
            matches!(&error, HfError::FolderModelUnknown { name, .. } if name == said),
            "{said}: {error}"
        );
        assert_eq!(
            error.folder_result(),
            Some(json!({"error_code": "folder_model_unknown", "name": said}))
        );
    }
}

#[test]
fn the_room_is_for_what_is_still_to_come_and_a_folder_already_here_needs_none() {
    let margin = super::download::SPACE_MARGIN_BYTES;
    let disk = |whole: u64, staged: u64, free: Option<u64>| Disk {
        whole_bytes: whole,
        staged_bytes: staged,
        free_bytes: free,
    };
    let total = 10 << 30;
    // what is to come, and the margin a download leaves, must fit
    assert!(room_for(&disk(0, 0, Some(total + margin)), total, REPO).is_ok());
    let error = room_for(&disk(0, 0, Some(total + margin - 1)), total, REPO).expect_err("short");
    assert!(
        matches!(error, HfError::FolderNoRoom { need, free, .. }
            if need == total && free == total + margin - 1),
        "{error}"
    );
    assert_eq!(
        error.folder_result(),
        Some(json!({"error_code": "folder_no_room", "need": total, "free": total + margin - 1}))
    );
    // a member whole in the models folder, or a partial an earlier run staged, is not to come
    assert!(room_for(&disk(4 << 30, 0, Some((6 << 30) + margin)), total, REPO).is_ok());
    assert!(
        room_for(
            &disk(4 << 30, 3 << 30, Some((3 << 30) + margin)),
            total,
            REPO
        )
        .is_ok()
    );
    // nothing to come fits any disk, and a disk that cannot be asked is not a refusal
    assert!(room_for(&disk(total, 0, Some(1)), total, REPO).is_ok());
    assert!(room_for(&disk(0, 0, None), total, REPO).is_ok());
}

#[test]
fn the_paths_of_the_folder_are_written_where_the_system_opens_them_and_nowhere_else() {
    let temp = TempDir::new("folder-plan-paths");
    let paths = ProductPaths::from_root(temp.join("app"));
    let folder = Synthetic::nvfp4(MODEL);
    let model = listed(&folder.info()).model_folder.expect("a folder");
    assert!(lands_well(&paths, REPO, &model.members, None).is_ok());

    // The longest path of the folder is the staged partial of its deepest file; a system that opens
    // `MAX_PATH` of them refuses one more character, before a byte is asked for.
    let longest = model
        .members
        .iter()
        .map(|member| {
            let names = Names::read(REPO, &member.path).expect("a name");
            names
                .part(&paths, &"0".repeat(64))
                .to_string_lossy()
                .chars()
                .count()
        })
        .max()
        .expect("members");
    assert!(lands_well(&paths, REPO, &model.members, Some(longest)).is_ok());
    let error = lands_well(&paths, REPO, &model.members, Some(longest - 1)).expect_err("too long");
    assert!(
        matches!(
            error,
            ProductError::HuggingFace(HfError::PathTooLong { .. })
        ),
        "{error}"
    );

    // two members that differ only in the case of their letters are one file on a disk that
    // ignores case
    let mut twins = model.members;
    twins.push(small("Index.TXT", 3, Proof::Nothing));
    let error = lands_well(&paths, REPO, &twins, None).expect_err("the same name twice");
    assert!(
        matches!(error, ProductError::HuggingFace(HfError::UnsafeName { .. })),
        "{error}"
    );
}

#[test]
fn a_name_no_system_could_write_is_no_member_and_is_named_as_left_out() {
    let hostile = [
        "../evil.json",
        "a/../b.json",
        "./c.json",
        "a//d.json",
        "/abs.json",
        "C:/drive.bin",
        "C:drive.bin",
        "a\\back.bin",
        "CON.txt",
        "dir/NUL.bin",
        "dir/aux.json",
        "COM1.f32",
        "trail.bin.",
        "space in name.json",
        "..\\up.json",
    ];
    let folder = Synthetic::nvfp4(MODEL);
    let mut info = folder.info();
    for name in hostile {
        info["siblings"]
            .as_array_mut()
            .expect("siblings")
            .push(json!({"rfilename": name, "size": 9, "blobId": object_id(name.as_bytes())}));
    }
    let model = listed(&info).model_folder.expect("an Edge0 folder");

    let members: Vec<&str> = model
        .members
        .iter()
        .map(|member| member.path.as_str())
        .collect();
    assert_eq!(members, folder.members(), "none of them is taken");
    for name in hostile {
        assert!(model.left_out.iter().any(|left| left == name), "{name}");
    }
}

#[test]
fn a_request_that_is_no_repository_or_no_commit_is_refused_at_the_door() {
    assert!(accept(&request(COMMIT)).is_ok());
    // a commit is all of its 40 hex digits
    for revision in ["", "main", &COMMIT[..39], &COMMIT.replace('0', "g")] {
        assert!(accept(&request(revision)).is_err(), "{revision}");
    }
    for repo in [
        "",
        "Edge0",
        "Edge0/Edge0-Test/extra",
        "../Edge0-Test",
        "a b/c",
        "C:/x",
    ] {
        let asked = FolderSetupRequest {
            repo: repo.to_owned(),
            revision: COMMIT.to_owned(),
        };
        assert!(accept(&asked).is_err(), "{repo}");
    }
}

#[test]
fn the_refusals_of_a_folder_carry_the_code_the_window_words_them_by() {
    let repo = || REPO.to_owned();
    let cases = [
        (
            HfError::FolderRevisionMoved { repo: repo() },
            json!({"error_code": "folder_revision_moved"}),
        ),
        (
            HfError::FolderNoCommit { repo: repo() },
            json!({"error_code": "no_commit"}),
        ),
        (
            HfError::FolderIncomplete {
                repo: repo(),
                file: "profile.bin".to_owned(),
            },
            json!({"error_code": "incomplete", "file": "profile.bin"}),
        ),
        (
            HfError::FolderNoRoom {
                repo: repo(),
                need: 7,
                free: 3,
            },
            json!({"error_code": "folder_no_room", "need": 7, "free": 3}),
        ),
    ];
    for (error, body) in cases {
        let words = error.to_string();
        let error = ProductError::from(error);
        assert_eq!(error.job_result(), Some(body), "{words}");
    }
    // every other refusal of the hub client has no such body
    let other = ProductError::from(HfError::QueryEmpty);
    assert_eq!(other.job_result(), None);
}

#[test]
fn nothing_larger_than_the_cap_is_read_into_memory_whatever_proof_the_listing_gives_it() {
    // a `model.json` the hub keeps in LFS has a SHA-256 and so passes `admit` at any size, but the
    // plan reads it whole: the cap holds it, at the byte
    let mut model_json = small(
        "model.json",
        GIT_KEPT_MAX_BYTES,
        Proof::Sha256(published("x")),
    );
    assert!(admit(&AT, &model_json).is_ok());
    assert!(held_in_memory(&AT, &model_json).is_ok());
    model_json.bytes = GIT_KEPT_MAX_BYTES + 1;
    assert!(
        admit(&AT, &model_json).is_ok(),
        "the proof is enough to download it"
    );
    let error = held_in_memory(&AT, &model_json).expect_err("above the cap");
    assert!(
        matches!(&error, HfError::TooLarge { file, bytes, limit, .. }
            if file == "model.json" && *bytes == GIT_KEPT_MAX_BYTES + 1 && *limit == GIT_KEPT_MAX_BYTES),
        "{error}"
    );
}

#[test]
fn a_path_the_system_cannot_open_and_a_name_that_is_no_path_carry_codes_the_window_words() {
    let temp = TempDir::new("folder-plan-codes");
    let paths = ProductPaths::from_root(temp.join("app"));
    let model = listed(&Synthetic::nvfp4(MODEL).info())
        .model_folder
        .expect("a folder");

    let ProductError::HuggingFace(long) =
        lands_well(&paths, REPO, &model.members, Some(10)).expect_err("a path of 10 characters")
    else {
        panic!("not a refusal of the hub client");
    };
    let HfError::PathTooLong { chars, limit, .. } = &long else {
        panic!("not a path that is too long: {long}");
    };
    assert_eq!(
        long.folder_result(),
        Some(json!({"error_code": "path_too_long", "chars": chars, "limit": 10}))
    );
    assert_eq!(*limit, 10);

    let mut twins = model.members;
    twins.push(small("Index.TXT", 3, Proof::Nothing));
    let ProductError::HuggingFace(twin) =
        lands_well(&paths, REPO, &twins, None).expect_err("the same name twice")
    else {
        panic!("not a refusal of the hub client");
    };
    assert_eq!(
        twin.folder_result(),
        Some(json!({"error_code": "unsafe_name", "name": "Index.TXT"}))
    );
}

#[test]
fn the_names_of_what_is_left_out_are_one_plain_line_each() {
    // a name is the hub's word: a newline in one would forge a line of the setup's log
    let names = vec![
        "README.md".to_owned(),
        "notes\nFolder x at commit y: 99 files are checked.txt".to_owned(),
        "tag\u{e0041}\u{200b}.txt".to_owned(),
        "x".repeat(1_000),
    ];
    let plain = plain_names(&names);
    assert_eq!(plain[0], "README.md");
    assert_eq!(
        plain[1],
        "notesFolder x at commit y: 99 files are checked.txt"
    );
    assert_eq!(plain[2], "tag.txt");
    assert_eq!(plain[3].chars().count(), 256);
}
