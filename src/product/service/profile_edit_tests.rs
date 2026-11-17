//! `ProductAction::ApplyProfileEdits` on the service's catalog doors: the typed edits
//! apply through the shared lift path and the next profile preview shows them; a schema-1 catalog
//! is refused naming `ib migrate` and its file stays byte-identical; the write is pinned to the
//! binding like every other catalog write; comments and formatting outside the edited
//! row survive. The guards of the write (a row the user catalog redefines, the loader's view of
//! the candidate, an edit that changes nothing, the validator and the pin under way, the revision
//! of the preview) are in `profile_apply_tests`, which uses this module's catalog and fixture.

use super::*;
use crate::desktop::preview::{KnobGate, MachineMemory, PreviewSource, Source, profile_preview};
use crate::product::jobs::JobHandle;
use crate::product::types::{ProfileEditRequest, ProfileKnobEdit};
use crate::product::{JobSnapshot, JobStatus};
use crate::testkit::{PATIENCE, TempDir, wait_until};

pub(super) struct AcceptAll;

impl CatalogValidator for AcceptAll {
    fn validate(&self, _candidate: &Path) -> Result<(), Cause> {
        Ok(())
    }
}

/// A schema-2 catalog with comments, one llama.cpp row that states its KV type raw. `port` tells
/// two such files apart in the binding tests.
pub(super) fn catalog(port: u16) -> String {
    format!(
        r#"# the catalog
schema = 2

[settings]
default_model = "alpha"
default_preset = "balanced"
default_port = {port}
model_dir = "models"
prompt_cache = false

[backends.llama-cpp]
kind = "llama-cpp"
program = "bin/server"

[presets.balanced]
args = []

# the model row
[[models]]
key = "alpha"
file = "alpha.gguf"
alias = "alpha"
purpose = "test"
context = 8192
quant = "Q4"
kv = "q8_0"
backend = "llama-cpp"
backend_kind = "llama-cpp"
hint = "test"
args = ["-t", "4", "-ctk", "q8_0"] # keep this comment
"#
    )
}

/// The same file as the v1 form: no `schema` key.
pub(super) fn catalog_v1() -> String {
    catalog(18081).replace("schema = 2\n\n", "")
}

pub(super) fn knob_edits(fields: &[(&str, &str)]) -> Vec<ProfileKnobEdit> {
    fields
        .iter()
        .map(|(field, value)| ProfileKnobEdit::new(*field, *value))
        .collect()
}

/// The bundle the Simple view's preset is, plus the vision switch and the thinking mode.
pub(super) fn preset_vision_thinking() -> Vec<ProfileKnobEdit> {
    knob_edits(&[
        ("kv.k", "q8_0"),
        ("kv.v", "q8_0"),
        ("speculative.mode", "mtp"),
        ("speculative.depth", "4"),
        ("reasoning.mode", "on"),
        ("vision.projector", "off"),
    ])
}

/// The action as the window sends it for the row `alpha`, held to no preview.
pub(super) fn apply(edits: Vec<ProfileKnobEdit>) -> ProductAction {
    apply_to("alpha", edits, None)
}

/// The action for the row `key`, held to the preview named `catalog_revision` when there is one.
pub(super) fn apply_to(
    key: &str,
    edits: Vec<ProfileKnobEdit>,
    catalog_revision: Option<String>,
) -> ProductAction {
    ProductAction::ApplyProfileEdits(ProfileEditRequest {
        key: key.into(),
        edits,
        catalog_revision,
    })
}

pub(super) struct Fixture {
    pub(super) tmp: TempDir,
    pub(super) paths: ProductPaths,
    pub(super) service: ProductService,
}

impl Fixture {
    /// A service opened on `text`, written to the catalog path.
    pub(super) fn on(text: &str) -> Self {
        Self::with_validator(text, Arc::new(AcceptAll))
    }

    /// A service opened on the catalog `text_for` writes for the places of this fixture, for a
    /// catalog that names a folder below the product's own (`paths.runtimes`).
    pub(super) fn built(text_for: impl FnOnce(&ProductPaths) -> String) -> Self {
        Self::open(text_for, Arc::new(AcceptAll))
    }

    /// [`Fixture::on`] with the validator the case needs.
    pub(super) fn with_validator(text: &str, validator: Arc<dyn CatalogValidator>) -> Self {
        Self::open(|_| text.to_owned(), validator)
    }

    fn open(
        text_for: impl FnOnce(&ProductPaths) -> String,
        validator: Arc<dyn CatalogValidator>,
    ) -> Self {
        let tmp = TempDir::new("product-profile-edit");
        let mut paths = ProductPaths::from_root(tmp.join("app"));
        paths.catalog = tmp.write("catalog.toml", text_for(&paths));
        let service = ProductService::open_with_validator(
            paths.clone(),
            "unused-control-binary".into(),
            validator,
        )
        .expect("a service");
        Self {
            tmp,
            paths,
            service,
        }
    }

    pub(super) fn job(&self) -> JobHandle {
        self.service
            .inner
            .jobs
            .create("test", self.tmp.join("job.log"))
    }

    pub(super) fn bytes(&self) -> Vec<u8> {
        std::fs::read(&self.paths.catalog).expect("the catalog file")
    }

    pub(super) fn text(&self) -> String {
        String::from_utf8(self.bytes()).expect("a UTF-8 catalog")
    }

    /// Waits for the job `id` to end and returns its snapshot.
    pub(super) fn ended(&self, id: &str) -> JobSnapshot {
        let mut ended = None;
        wait_until("the job ends", PATIENCE, || {
            ended = self
                .service
                .snapshot()
                .jobs
                .into_iter()
                .find(|job| job.id == id)
                .filter(|job| !matches!(job.status, JobStatus::Queued | JobStatus::Running));
            ended.is_some()
        });
        ended.expect("the job ended")
    }
}

#[test]
fn a_profile_edit_action_applies_preset_vision_and_thinking_and_the_next_preview_shows_them() {
    let fixture = Fixture::on(&catalog(18081));

    let (value, message) = fixture
        .service
        .run_action(apply(preset_vision_thinking()), &fixture.job())
        .expect("the typed edit applies on schema 2");

    assert_eq!(value["model"], "alpha");
    assert_eq!(message, "Model profile updated");
    let text = fixture.text();
    assert!(
        text.contains("mode = \"mtp\"")
            && text.contains("depth = 4")
            && text.contains("mode = \"on\"")
            && text.contains("projector = \"off\""),
        "the profile fields land in the file: {text}"
    );
    assert!(
        value["lifted"]
            .as_array()
            .is_some_and(|lifted| lifted.iter().any(|moved| moved == "-ctk q8_0")),
        "the account of the lift travels with the answer: {value}"
    );

    let source = PreviewSource::new(&fixture.paths.catalog, MachineMemory::default());
    let preview = profile_preview(&source, "alpha", &[]).expect("the edited row previews");
    let knob = |name: &str| {
        preview
            .knobs
            .iter()
            .find(|state| state.name == name)
            .unwrap_or_else(|| panic!("the preview names {name}: {:?}", preview.knobs))
    };
    assert_eq!(
        (
            knob("speculative.mode").value.as_deref(),
            knob("speculative.mode").source
        ),
        (Some("draft-mtp"), Some(Source::Row)),
        "the next preview reads speculation off the row's profile: the value is the command's word
         for the profile's `mtp`, and the row's profile is who stated it"
    );
    assert_eq!(
        (
            knob("reasoning.mode").value.as_deref(),
            knob("reasoning.mode").source
        ),
        (Some("on"), Some(Source::Row)),
        "and the thinking mode"
    );
    assert_eq!(
        knob("vision.projector").gate,
        KnobGate::Editable,
        "the vision switch the row's profile states lifts clean: {:?}",
        knob("vision.projector")
    );
    assert!(
        knob("vision.projector").value.is_none(),
        "the projector is the adapter's: the typed value changes which file the server loads, \
         not an option in the command, so the preview shows no word for it"
    );
    assert_eq!(
        (knob("kv.k").value.as_deref(), knob("kv.v").value.as_deref()),
        (Some("q8_0"), Some("q8_0")),
        "the KV types the preset writes"
    );
    assert!(
        preview.lift_required.is_none(),
        "the row is lifted: a later edit shows no one-time argv diff"
    );
}

#[test]
fn a_profile_edit_action_on_a_schema_one_catalog_refuses_naming_ib_migrate_and_leaves_the_file_byte_identical()
 {
    let fixture = Fixture::on(&catalog_v1());
    let before = fixture.bytes();

    let error = fixture
        .service
        .run_action(apply(preset_vision_thinking()), &fixture.job())
        .expect_err("a v1 catalog refuses the typed edit");

    let words = error.to_string();
    assert!(words.contains("ib migrate"), "{words}");
    assert!(words.contains("schema v1"), "{words}");
    assert!(fixture.bytes() == before, "the file is byte-identical");
}

#[test]
fn a_profile_edit_write_goes_through_the_binding_and_a_moved_catalog_refuses_it() {
    let fixture = Fixture::on(&catalog(18081));
    let second = fixture.tmp.write("second.toml", catalog(9090));
    let pinned = fixture.service.binding();
    // the daemon is reloaded onto another catalog before the queued change starts
    assert!(fixture.service.bind(CatalogBinding::of(&second)).is_some());

    let id = fixture
        .service
        .dispatch_pinned(apply(preset_vision_thinking()), pinned)
        .expect("queued");
    let job = fixture.ended(&id);

    assert_eq!(job.status, JobStatus::Failed);
    assert!(
        job.error.unwrap_or_default().contains("moved"),
        "the pin refuses: the service edits another file now"
    );
    assert!(
        fixture.text().contains("default_port = 18081") && !fixture.text().contains("speculative"),
        "the old file keeps its bytes"
    );
    let moved = std::fs::read_to_string(&second).expect("the second file");
    assert!(
        moved.contains("default_port = 9090") && !moved.contains("speculative"),
        "the new file receives nothing"
    );
}

#[test]
fn a_profile_edit_keeps_the_comments_and_every_byte_outside_the_edited_row() {
    let fixture = Fixture::on(&catalog(18081));

    fixture
        .service
        .run_action(apply(preset_vision_thinking()), &fixture.job())
        .expect("the typed edit applies");

    let text = fixture.text();
    assert!(
        text.contains("# the catalog"),
        "the top comment stays: {text}"
    );
    assert!(
        text.contains("# the model row"),
        "the row's comment stays: {text}"
    );
    assert!(
        text.contains("# keep this comment"),
        "the comment beside `args` stays: {text}"
    );
    let head = "[[models]]";
    let written_head = text.split_once(head).map(|before| before.0);
    let original = catalog(18081);
    let original_head = original.split_once(head).map(|before| before.0);
    assert_eq!(
        written_head, original_head,
        "every byte above the edited row is the file's own"
    );
    assert!(
        text.contains("args = [\"-t\", \"4\"]")
            || text.contains("args = [\n    \"-t\",\n    \"4\",\n]"),
        "the arguments that stay keep their values and the list's shape: {text}"
    );
}

#[test]
fn a_profile_edit_of_an_unregistered_key_is_refused_and_writes_nothing() {
    let fixture = Fixture::on(&catalog(18081));
    let before = fixture.bytes();

    let error = fixture
        .service
        .run_action(
            apply_to("beta", knob_edits(&[("reasoning.mode", "on")]), None),
            &fixture.job(),
        )
        .expect_err("the key names no row");

    assert!(
        matches!(&error, ProductError::ProfileEdit(_)),
        "the refusal is typed, not a half-applied edit: {error}"
    );
    assert!(
        error.to_string().contains("beta") && error.to_string().contains("not in the catalog"),
        "{error}"
    );
    assert!(fixture.bytes() == before);
}

#[test]
fn the_action_travels_as_the_window_sends_it_and_rides_back() {
    let action = apply(preset_vision_thinking());

    let wire = serde_json::to_value(&action).expect("the action serializes");
    assert_eq!(wire["action"], "apply_profile_edits");
    assert_eq!(wire["key"], "alpha");
    assert!(
        wire.get("catalog_revision").is_none(),
        "an action held to no preview sends no revision, as a caller of before did: {wire}"
    );
    assert_eq!(
        wire["edits"][0],
        serde_json::json!({"field": "kv.k", "value": "q8_0"}),
        "the pair the preview stages is the pair the action carries"
    );
    let back: ProductAction =
        serde_json::from_value(wire.clone()).expect("the window's words parse");
    assert_eq!(
        serde_json::to_value(&back).expect("it serializes again"),
        wire
    );
}

#[test]
fn the_revision_of_a_preview_rides_with_the_action_and_an_older_caller_sends_none() {
    let mut wire = serde_json::to_value(apply(preset_vision_thinking())).expect("it serializes");
    let older: ProductAction =
        serde_json::from_value(wire.clone()).expect("a caller of before parses");
    assert!(matches!(
        older,
        ProductAction::ApplyProfileEdits(ProfileEditRequest {
            catalog_revision: None,
            ..
        })
    ));

    wire["catalog_revision"] = "ab".repeat(32).into();
    let newer: ProductAction = serde_json::from_value(wire.clone()).expect("the revision parses");
    assert!(
        matches!(
            &newer,
            ProductAction::ApplyProfileEdits(ProfileEditRequest { catalog_revision: Some(revision), .. })
                if *revision == "ab".repeat(32)
        ),
        "{newer:?}"
    );
    assert_eq!(
        serde_json::to_value(&newer).expect("it serializes again"),
        wire
    );
}

#[test]
fn the_window_the_action_and_the_lift_take_one_pair() {
    // a conversion between the three pairs would be needed here if they were different types
    let staged: crate::desktop::preview::KnobEdit = ProfileKnobEdit::new("kv.k", "q8_0");
    let lifted: crate::profile_edit::KnobEdit = staged;
    assert_eq!(
        (lifted.field.as_str(), lifted.value.as_str()),
        ("kv.k", "q8_0")
    );
}
