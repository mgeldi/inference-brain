//! WIN-262: the partial an interrupted download left in staging is deleted on "Discard", with the
//! empty folders of its staging path, and a partial that is not there is nothing to do.

use super::fake_hub_tests::{FakeHub, Fixture, REPO, Serving, repo_info, staged_parts, weights};
use crate::product::ProductAction;

const FILE: &str = "Widget-7B-Q4_K_M.gguf";

fn discard(fixture: &Fixture, digest: &str) -> serde_json::Value {
    fixture
        .run(ProductAction::DiscardDownload {
            repo: REPO.to_owned(),
            file: FILE.to_owned(),
            expected_sha256: digest.to_owned(),
        })
        .expect("a discard is answered")
        .0
}

#[test]
fn a_left_partial_is_deleted_and_its_staging_folders_with_it() {
    let (body, digest) = weights(1024);
    let hub = FakeHub::start(
        vec![(
            REPO,
            repo_info(&digest, body.len() as u64, Some("mit"), false),
        )],
        serde_json::json!([]),
        Serving::Whole(body),
    );
    let fixture = Fixture::at(&hub);
    let paths = &fixture.service.inner.paths;
    let names = super::download::Names::read(REPO, FILE).unwrap();
    let part = names.part(paths, &digest);
    std::fs::create_dir_all(part.parent().unwrap()).unwrap();
    std::fs::write(&part, vec![7; 512]).unwrap();
    assert_eq!(staged_parts(paths).len(), 1);

    assert_eq!(discard(&fixture, &digest)["discarded"], true);

    assert!(staged_parts(paths).is_empty());
    assert!(
        !part.parent().unwrap().exists(),
        "the empty staging folders go"
    );
    assert!(paths.staging.is_dir(), "the staging root stays");
    assert_eq!(discard(&fixture, &digest)["discarded"], false);
}

#[test]
fn a_digest_that_is_no_sha256_names_no_path_and_deletes_nothing() {
    let (body, digest) = weights(1024);
    let hub = FakeHub::start(
        vec![(
            REPO,
            repo_info(&digest, body.len() as u64, Some("mit"), false),
        )],
        serde_json::json!([]),
        Serving::Whole(body),
    );
    let fixture = Fixture::at(&hub);
    let paths = &fixture.service.inner.paths;
    let bait = paths.staging.join("x.part");
    std::fs::create_dir_all(&paths.staging).unwrap();
    std::fs::write(&bait, b"not a partial of this download").unwrap();

    let refused = fixture.run(ProductAction::DiscardDownload {
        repo: REPO.to_owned(),
        file: FILE.to_owned(),
        expected_sha256: "/../../../../x".to_owned(),
    });

    assert!(refused.is_err(), "a traversal digest is refused");
    assert!(bait.is_file(), "nothing outside the partial is deleted");
}
