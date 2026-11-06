//! The guards of `ProductAction::ApplyProfileEdits` (T-09N, fix round 1): everything that must
//! refuse before the owner's catalog is written, and the one case that must not write at all.
//! Each test compares the file byte for byte after the refusal; the cases that stand a job still
//! inside its validator use the gate of `binding_tests`. The catalog and the fixture are those of
//! `profile_edit_tests`.

use super::binding_tests::Gated;
use super::profile_edit_tests::{
    Fixture, apply, apply_to, catalog, knob_edits, preset_vision_thinking,
};
use super::*;
use crate::config::ConfigError;
use crate::config_edit::ConfigEditError;
use crate::desktop::preview::{MachineMemory, PreviewSource, profile_preview};
use crate::product::JobStatus;
use crate::profile_edit::{ProfileEditError, catalog_revision};
use crate::testkit::PATIENCE;
use std::sync::atomic::{AtomicUsize, Ordering};

/// A validator that accepts and counts how often it was asked.
#[derive(Default)]
struct Counting(AtomicUsize);

impl Counting {
    fn calls(&self) -> usize {
        self.0.load(Ordering::SeqCst)
    }
}

impl CatalogValidator for Counting {
    fn validate(&self, _candidate: &Path) -> Result<(), Cause> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}

/// A validator that refuses every catalog, as `ib doctor` would.
struct Reject;

impl CatalogValidator for Reject {
    fn validate(&self, _candidate: &Path) -> Result<(), Cause> {
        Err(Cause::message("error: the validator said no"))
    }
}

/// A user catalog row of the model `key`, which wins over the shared catalog's row of that key as a
/// whole.
fn user_row(key: &str) -> String {
    format!(
        "[[models]]\nkey = \"{key}\"\nfile = \"{key}.gguf\"\nalias = \"{key}\"\npurpose = \"mine\"\n\
         context = 2048\nquant = \"Q4\"\nkv = \"q8_0\"\nbackend = \"llama-cpp\"\n\
         backend_kind = \"llama-cpp\"\nhint = \"mine\"\nargs = [\"-t\", \"2\"]\n"
    )
}

/// Points the service at its own catalog and at the user catalog `text`, as a daemon that names
/// both would, and returns the user catalog's path.
fn bind_user_catalog(fixture: &Fixture, text: &str) -> PathBuf {
    let user = fixture.tmp.write("home/inference-brain/catalog.toml", text);
    let binding = CatalogBinding {
        catalog: fixture.paths.catalog.clone(),
        user_catalog: UserCatalog::Named(user.clone()),
        local_config: None,
    };
    assert!(fixture.service.bind(binding).is_some());
    user
}

/// The cause of a refusal that `ProductError::ProfileEdit` carries whole.
fn profile_cause(error: &ProductError) -> &(dyn std::error::Error + 'static) {
    match error {
        ProductError::ProfileEdit(cause) => cause.get(),
        other => panic!("not a profile edit refusal: {other}"),
    }
}

const SHADOWED_WORDS: &str = "model alpha is also defined in the user catalog, which wins over the catalog being edited; nothing was changed";

#[test]
fn a_row_the_user_catalog_redefines_is_refused_with_the_words_of_ib_profile_set_and_nothing_is_written()
 {
    let calls = Arc::new(Counting::default());
    let fixture = Fixture::with_validator(&catalog(18081), calls.clone());
    bind_user_catalog(&fixture, &user_row("alpha"));
    let before = fixture.bytes();

    let error = fixture
        .service
        .run_action(apply(preset_vision_thinking()), &fixture.job())
        .expect_err(
            "the user catalog's row wins, so the edit would change nothing the daemon runs",
        );

    assert!(
        matches!(
            profile_cause(&error).downcast_ref::<ConfigEditError>(),
            Some(ConfigEditError::RowShadowed { model }) if model == "alpha"
        ),
        "the refusal is the one `ib profile set` makes: {error}"
    );
    assert_eq!(error.to_string(), SHADOWED_WORDS);
    assert!(fixture.bytes() == before, "the file is byte-identical");
    assert_eq!(calls.calls(), 0, "refused before the validator is asked");
}

#[cfg(unix)]
#[test]
fn a_row_the_user_catalog_of_the_environment_redefines_is_refused_too() {
    let fixture = Fixture::on(&catalog(18081));
    fixture
        .tmp
        .write("home/inference-brain/catalog.toml", user_row("alpha"));
    let before = fixture.bytes();

    // a service with no daemon to ask finds the user catalog the way the daemon would
    let error = crate::host_config::with_user_config_home(&fixture.tmp.join("home"), || {
        fixture
            .service
            .run_action(apply(preset_vision_thinking()), &fixture.job())
    })
    .expect_err("the environment's user catalog wins as well");

    assert_eq!(error.to_string(), SHADOWED_WORDS);
    assert!(fixture.bytes() == before);
}

#[test]
fn a_user_catalog_that_leaves_the_row_alone_does_not_stand_in_the_way() {
    let fixture = Fixture::on(&catalog(18081));
    bind_user_catalog(&fixture, &user_row("beta"));

    fixture
        .service
        .run_action(apply(preset_vision_thinking()), &fixture.job())
        .expect("a row only the shared catalog has is the shared catalog's to edit");

    assert!(fixture.text().contains("projector = \"off\""));
}

#[test]
fn a_candidate_the_loader_refuses_is_not_written_even_when_the_validator_accepts() {
    // the row's raw `-fa off` and the typed `kv.v` break rule R-01 once the profile states it
    let text = catalog(18081).replace("\"-ctk\", \"q8_0\"", "\"-fa\", \"off\"");
    let calls = Arc::new(Counting::default());
    let fixture = Fixture::with_validator(&text, calls.clone());
    let before = fixture.bytes();

    let error = fixture
        .service
        .run_action(apply(knob_edits(&[("kv.v", "q8_0")])), &fixture.job())
        .expect_err("the daemon would refuse to load this catalog");

    assert!(
        matches!(
            profile_cause(&error).downcast_ref::<ProfileEditError>(),
            Some(ProfileEditError::Config(ConfigError::TypedProfile { .. }))
        ),
        "the loader's own refusal, typed: {error}"
    );
    assert!(error.to_string().contains("R-01"), "{error}");
    assert!(fixture.bytes() == before, "the file is byte-identical");
    assert_eq!(
        calls.calls(),
        0,
        "the loader's view is judged before the validator"
    );
}

#[test]
fn edits_that_change_nothing_write_nothing_and_say_so() {
    let calls = Arc::new(Counting::default());
    let fixture = Fixture::with_validator(&catalog(18081), calls.clone());
    fixture
        .service
        .run_action(apply(preset_vision_thinking()), &fixture.job())
        .expect("the first apply writes");
    let (written, asked) = (fixture.bytes(), calls.calls());
    #[cfg(unix)]
    let inode = std::os::unix::fs::MetadataExt::ino(
        &std::fs::metadata(&fixture.paths.catalog).expect("the catalog"),
    );

    let (value, message) = fixture
        .service
        .run_action(apply(preset_vision_thinking()), &fixture.job())
        .expect("the row states all of it already");

    assert_eq!(message, "Model profile unchanged");
    assert_eq!(value, serde_json::json!({"model": "alpha", "lifted": []}));
    assert!(fixture.bytes() == written);
    assert_eq!(calls.calls(), asked, "no candidate to validate, no write");
    #[cfg(unix)]
    assert_eq!(
        std::os::unix::fs::MetadataExt::ino(
            &std::fs::metadata(&fixture.paths.catalog).expect("the catalog")
        ),
        inode,
        "the file was not replaced"
    );
}

#[test]
fn an_empty_list_of_edits_leaves_a_file_the_engine_cannot_reproduce_alone() {
    // one CRLF among LF lines: an edit that must render the file would be refused for it
    let mixed = catalog(18081).replacen('\n', "\r\n", 1);
    let fixture = Fixture::on(&mixed);

    let (_, message) = fixture
        .service
        .run_action(apply(Vec::new()), &fixture.job())
        .expect("nothing to edit is not a refusal");
    assert_eq!(message, "Model profile unchanged");
    assert!(fixture.bytes() == mixed.as_bytes());

    let error = fixture
        .service
        .run_action(apply_to("beta", Vec::new(), None), &fixture.job())
        .expect_err("a key that names no row is refused with or without edits");
    assert!(error.to_string().contains("beta"), "{error}");
}

#[test]
fn an_alias_names_no_row_the_action_takes_the_key() {
    let aliased = catalog(18081).replace("alias = \"alpha\"", "alias = \"al\"");
    let fixture = Fixture::on(&aliased);
    let before = fixture.bytes();

    let error = fixture
        .service
        .run_action(
            apply_to("al", preset_vision_thinking(), None),
            &fixture.job(),
        )
        .expect_err("a write path takes the row's key and nothing that merely resolves to it");

    assert!(
        matches!(
            profile_cause(&error).downcast_ref::<ProfileEditError>(),
            Some(ProfileEditError::ModelNotRegistered { model }) if model == "al"
        ),
        "{error}"
    );
    assert!(fixture.bytes() == before);
}

#[test]
fn a_validator_that_refuses_leaves_the_file_byte_identical_and_no_staging_copy() {
    let fixture = Fixture::with_validator(&catalog(18081), Arc::new(Reject));
    let before = fixture.bytes();

    let error = fixture
        .service
        .run_action(apply(preset_vision_thinking()), &fixture.job())
        .expect_err("the validator says no");

    assert!(matches!(error, ProductError::Validator(_)), "{error}");
    assert_eq!(error.to_string(), "error: the validator said no");
    assert!(fixture.bytes() == before, "the file is byte-identical");
    let left: Vec<_> = std::fs::read_dir(&fixture.paths.staging)
        .map(|entries| {
            entries
                .filter_map(Result::ok)
                .map(|entry| entry.file_name().to_string_lossy().into_owned())
                .filter(|name| name.starts_with("catalog-check-"))
                .collect()
        })
        .unwrap_or_default();
    assert!(left.is_empty(), "the staged copy is gone: {left:?}");
}

#[test]
fn a_profile_edit_under_way_is_refused_when_the_service_moves_to_another_catalog() {
    let (gate, entered, release) = Gated::new();
    let fixture = Fixture::with_validator(&catalog(18081), Arc::new(gate));
    let second = fixture.tmp.write("second.toml", catalog(9090));
    let id = fixture
        .service
        .dispatch(apply(preset_vision_thinking()))
        .expect("queued");
    entered
        .recv_timeout(PATIENCE)
        .expect("the job is inside its validator, past the read of the first catalog");
    // the daemon is reloaded onto another catalog while the job stands there
    assert!(fixture.service.bind(CatalogBinding::of(&second)).is_some());
    release.send(()).expect("release");

    let job = fixture.ended(&id);

    assert_eq!(job.status, JobStatus::Failed);
    let words = job.error.unwrap_or_default();
    assert!(
        words.contains("moved") && words.contains("nothing was written"),
        "{words}"
    );
    assert!(
        fixture.text() == catalog(18081),
        "the old file keeps its bytes"
    );
    assert!(
        std::fs::read_to_string(&second).expect("the second file") == catalog(9090),
        "the new file receives nothing"
    );
}

#[test]
fn a_catalog_replaced_under_a_profile_edit_is_not_overwritten() {
    let (gate, entered, release) = Gated::new();
    let fixture = Fixture::with_validator(&catalog(18081), Arc::new(gate));
    let id = fixture
        .service
        .dispatch(apply(preset_vision_thinking()))
        .expect("queued");
    entered
        .recv_timeout(PATIENCE)
        .expect("inside the validator");
    // somebody replaces the file the job read
    std::fs::write(&fixture.paths.catalog, catalog(5555)).expect("replace");
    release.send(()).expect("release");

    let job = fixture.ended(&id);

    assert_eq!(job.status, JobStatus::Failed);
    assert!(
        job.error.unwrap_or_default().contains("changed while"),
        "the refusal says the file changed"
    );
    assert!(
        fixture.text() == catalog(5555),
        "what the other writer wrote is still there"
    );
}

/// The preview of `alpha` in the catalog at `path`.
fn preview_revision(path: &Path) -> String {
    let source = PreviewSource::new(path, MachineMemory::default());
    profile_preview(&source, "alpha", &knob_edits(&[("kv.k", "q8_0")]))
        .expect("the row previews")
        .catalog_revision
}

/// The action for the preview whose revision is `revision`.
fn apply_seen(revision: &str) -> ProductAction {
    apply_to("alpha", preset_vision_thinking(), Some(revision.to_owned()))
}

#[test]
fn an_apply_made_from_another_text_than_the_preview_is_refused_and_nothing_is_written() {
    let calls = Arc::new(Counting::default());
    let fixture = Fixture::with_validator(&catalog(18081), calls.clone());
    let revision = preview_revision(&fixture.paths.catalog);
    // `ib profile set --write`, `ib migrate` or an editor changes the row before the click
    let edited = fixture.text().replace("\"-t\", \"4\"", "\"-t\", \"8\"");
    std::fs::write(&fixture.paths.catalog, &edited).expect("the other writer");

    let error = fixture
        .service
        .run_action(apply_seen(&revision), &fixture.job())
        .expect_err("the person confirmed another text than this one");

    assert!(
        matches!(
            &error,
            ProductError::CatalogChangedSincePreview { path } if *path == fixture.paths.catalog
        ),
        "{error}"
    );
    assert!(
        error.to_string().contains("changed since the preview"),
        "{error}"
    );
    assert!(
        fixture.text() == edited,
        "what the other writer wrote stays"
    );
    assert_eq!(calls.calls(), 0);
}

#[test]
fn an_apply_that_names_the_revision_of_its_preview_goes_through_whatever_the_line_endings() {
    for text in [
        catalog(18081),
        catalog(18081).replace('\n', "\r\n"),
        format!("\u{feff}{}", catalog(18081)),
    ] {
        let fixture = Fixture::on(&text);
        let revision = preview_revision(&fixture.paths.catalog);
        assert_eq!(
            revision,
            catalog_revision(&text),
            "the preview names the file's text"
        );

        fixture
            .service
            .run_action(apply_seen(&revision), &fixture.job())
            .unwrap_or_else(|error| panic!("{error}: {text:?}"));

        assert!(fixture.text().contains("projector = \"off\""), "{text:?}");
    }
}
