//! `ProductAction::MoveModels` (EN5): every row that runs on one runtime moves onto another in one
//! atomic write of the catalog, with the refusals of `SetModelEngine` applied to each row on its
//! own. The catalogs are synthetic; programs are `write_fake_server` files, so the module is Unix
//! like the executable-file check it exercises. Each refusal compares the file byte for byte.

use super::actions::ActionResult;
use super::binding_tests::Gated;
use super::profile_edit_tests::AcceptAll;
use super::*;
use crate::product::{JobStatus, KeptModel, KeptReason};
use crate::testkit::backend::write_fake_server;
use crate::testkit::{PATIENCE, TempDir, wait_until};
use serde_json::json;
use std::sync::atomic::{AtomicUsize, Ordering};

/// A validator that accepts and counts how often it was asked.
#[derive(Default)]
struct Counting(AtomicUsize);

impl CatalogValidator for Counting {
    fn validate(&self, _candidate: &Path) -> Result<(), Cause> {
        self.0.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
}

/// A row of a catalog: `runtime` is the `backend_runtime` line, or none for a row that runs on its
/// adapter's default id.
fn row(key: &str, file: &str, kind: &str, runtime: Option<&str>) -> String {
    let runtime = runtime.map_or(String::new(), |id| format!("backend_runtime = \"{id}\"\n"));
    format!(
        "# the row of {key}\n[[models]]\nkey = \"{key}\"\nfile = \"{file}\"\nalias = \"{key}\"\n\
         purpose = \"test\"\ncontext = 4096\nquant = \"Q4\"\nkv = \"q8_0\"\nbackend = \"{kind}\"\n\
         backend_kind = \"{kind}\"\n{runtime}hint = \"{key}\"\nargs = [\"-t\", \"2\"] # {key}'s own\n\n"
    )
}

/// The catalog: the default id `llama-cpp` (the runtime the move starts from, a program that need
/// not exist), the target `llama-new`, a runtime of another family and a vLLM fork, and the rows of
/// `rows`. The fake programs are made under `tmp`.
fn catalog_of(tmp: &TempDir, rows: &[String]) -> String {
    let program = |name: &str| {
        let path = tmp.join(format!("{name}/bin/server"));
        write_fake_server(&path, "#!/bin/sh\nexit 0\n");
        path.display().to_string()
    };
    let block = |id: &str, kind: &str| {
        format!(
            "[backends.{id}]\nkind = \"{kind}\"\nprogram = \"{}\"\n\n",
            program(id)
        )
    };
    format!(
        "# the catalog\nschema = 2\n\n[settings]\ndefault_model = \"alpha\"\ndefault_preset = \"balanced\"\n\
         default_port = 18081\nmodel_dir = \"models\"\nprompt_cache = false\n\n\
         [backends.llama-cpp]\nkind = \"llama-cpp\"\nprogram = \"bin/server\"\n\n{}{}{}{}\
         [presets.balanced]\nargs = []\n\n{}",
        block("llama-new", "llama-cpp"),
        block("llama-other", "llama-cpp"),
        block("strata", "strata"),
        block("vllm-fork", "vllm"),
        rows.concat()
    )
}

/// The rows the common cases move: `alpha` runs on the default id, `beta` names it, `gamma` runs on
/// another llama.cpp runtime and `pack` on Strata.
fn rows() -> Vec<String> {
    vec![
        row("alpha", "alpha.gguf", "llama-cpp", None),
        row("beta", "beta.gguf", "llama-cpp", Some("llama-cpp")),
        row("gamma", "gamma.gguf", "llama-cpp", Some("llama-other")),
        row("pack", "pack.gguf", "strata", Some("strata")),
    ]
}

/// A service opened on `text`, which the test has written into `tmp` already.
struct Rig {
    tmp: TempDir,
    service: ProductService,
    catalog: std::path::PathBuf,
}

impl Rig {
    fn with(rows: &[String], validator: Arc<dyn CatalogValidator>) -> Self {
        let tmp = TempDir::new("move-models");
        let text = catalog_of(&tmp, rows);
        let mut paths = ProductPaths::from_root(tmp.join("app"));
        paths.catalog = tmp.write("catalog.toml", text);
        let catalog = paths.catalog.clone();
        let service =
            ProductService::open_with_validator(paths, "unused-control-binary".into(), validator)
                .expect("a service");
        Self {
            tmp,
            service,
            catalog,
        }
    }

    fn on(rows: &[String]) -> Self {
        Self::with(rows, Arc::new(AcceptAll))
    }

    fn text(&self) -> String {
        std::fs::read_to_string(&self.catalog).expect("the catalog")
    }

    fn job(&self) -> crate::product::jobs::JobHandle {
        self.service
            .inner
            .jobs
            .create("test", self.tmp.join("job.log"))
    }

    fn run(&self, from: &str, to: &str) -> ActionResult {
        self.service.run_action(move_models(from, to), &self.job())
    }

    /// The runtime the snapshot says the row `key` runs on.
    fn runtime_of(&self, key: &str) -> String {
        self.service
            .snapshot()
            .catalog
            .models
            .iter()
            .find(|row| row.key == key)
            .map(|row| row.runtime_id.clone())
            .expect("the row is listed")
    }

    fn ended(&self, id: &str) -> crate::product::JobSnapshot {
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

fn move_models(from: &str, to: &str) -> ProductAction {
    ProductAction::MoveModels {
        from: from.into(),
        to: to.into(),
    }
}

/// A user catalog row of `key`, which wins over the shared catalog's row as a whole; it names no
/// runtime, so it runs on the default id of llama.cpp.
fn user_row(key: &str) -> String {
    format!(
        "[[models]]\nkey = \"{key}\"\nfile = \"{key}.gguf\"\nalias = \"{key}\"\npurpose = \"mine\"\n\
         context = 2048\nquant = \"Q4\"\nkv = \"q8_0\"\nbackend = \"llama-cpp\"\n\
         backend_kind = \"llama-cpp\"\nhint = \"mine\"\nargs = [\"-t\", \"2\"]\n"
    )
}

/// Points the service at a user catalog holding `text`, as a daemon that names one would.
fn bind_user_catalog(rig: &Rig, text: &str) {
    let user = rig.tmp.write("home/inference-brain/catalog.toml", text);
    let binding = CatalogBinding {
        catalog: rig.catalog.clone(),
        user_catalog: UserCatalog::Named(user),
        local_config: None,
    };
    assert!(rig.service.bind(binding).is_some());
}

fn strings(value: &serde_json::Value) -> Vec<String> {
    value
        .as_array()
        .expect("a list")
        .iter()
        .map(|item| item.as_str().expect("a word").to_owned())
        .collect()
}

#[test]
fn the_rows_of_a_runtime_move_whether_they_name_it_or_run_on_its_default_id() {
    let rig = Rig::on(&rows());
    let before = rig.text();

    let (value, words) = rig.run("llama-cpp", "llama-new").expect("the move");

    assert_eq!(value["from"], "llama-cpp");
    assert_eq!(value["to"], "llama-new");
    assert_eq!(value["backend"], "llama-cpp");
    assert_eq!(strings(&value["moved"]), ["alpha", "beta"]);
    assert_eq!(value["kept"], json!([]));
    assert_eq!(value["running"], json!([]));
    assert!(
        words.starts_with("2 models moved from runtime `llama-cpp` to runtime `llama-new`; each keeps its settings"),
        "{words}"
    );
    assert!(words.contains("the new engine starts fresh"), "{words}");

    let after = rig.text();
    assert_ne!(after, before);
    for key in ["alpha", "beta"] {
        assert_eq!(rig.runtime_of(key), "llama-new", "{key}");
    }
    // Rows of other runtimes are byte for byte what they were, comment and arguments included.
    for untouched in [
        row("gamma", "gamma.gguf", "llama-cpp", Some("llama-other")),
        row("pack", "pack.gguf", "strata", Some("strata")),
    ] {
        assert!(after.contains(&untouched), "{untouched}\nin\n{after}");
    }
    assert_eq!(rig.runtime_of("gamma"), "llama-other");
    assert_eq!(rig.runtime_of("pack"), "strata");
    // The edited rows keep the file's comments and their own arguments.
    assert!(after.contains("# the catalog"), "the header comment stays");
    assert!(
        after.contains("# the row of alpha")
            && after.contains("args = [\"-t\", \"2\"] # alpha's own"),
        "the row of alpha keeps its comment and arguments:\n{after}"
    );
    // The row that named the old runtime has its value spliced where it stood.
    assert!(
        after.contains("backend_runtime = \"llama-new\"\nhint = \"beta\""),
        "{after}"
    );
}

#[test]
fn every_row_is_written_in_one_edit_the_validator_sees_once() {
    let counting = Arc::new(Counting::default());
    let rig = Rig::with(&rows(), counting.clone());

    rig.run("llama-cpp", "llama-new").expect("the move");

    assert_eq!(
        counting.0.load(Ordering::SeqCst),
        1,
        "one candidate for every row, one validation"
    );
}

#[test]
fn the_file_is_the_old_text_until_the_write_and_the_new_text_after_it() {
    let (gate, entered, release) = Gated::new();
    let rig = Rig::with(&rows(), Arc::new(gate));
    let before = rig.text();

    let id = rig
        .service
        .dispatch(move_models("llama-cpp", "llama-new"))
        .expect("queued");
    entered
        .recv_timeout(PATIENCE)
        .expect("the job is inside its validator, with every row edited in its candidate");
    assert_eq!(rig.text(), before, "no row is written before the whole is");
    release.send(()).expect("release");

    let job = rig.ended(&id);
    assert_eq!(job.status, JobStatus::Succeeded, "{:?}", job.error);
    let after = rig.text();
    assert_ne!(after, before);
    assert_eq!(rig.runtime_of("alpha"), "llama-new");
    assert_eq!(rig.runtime_of("beta"), "llama-new");
}

#[test]
fn a_row_the_target_cannot_read_stays_and_is_named_while_the_others_move() {
    // vLLM reads model folders, not GGUF files: `folder` goes, the two files stay.
    let rows = vec![
        row("alpha", "alpha.gguf", "llama-cpp", None),
        row("folder", "folder", "llama-cpp", Some("llama-cpp")),
        row("beta", "beta.gguf", "llama-cpp", Some("llama-cpp")),
    ];
    let rig = Rig::on(&rows);

    let (value, words) = rig.run("llama-cpp", "vllm-fork").expect("one row can go");

    assert_eq!(strings(&value["moved"]), ["folder"]);
    assert_eq!(value["backend"], "vllm");
    assert_eq!(
        value["kept"],
        json!([
            {"model": "alpha", "code": "cannot_read"},
            {"model": "beta", "code": "cannot_read"},
        ])
    );
    assert!(
        words.contains(
            "left where they were: alpha (the target cannot read its file), beta (the target cannot read its file)"
        ),
        "{words}"
    );
    assert_eq!(rig.runtime_of("folder"), "vllm-fork");
    assert_eq!(rig.runtime_of("alpha"), "llama-cpp");
    assert_eq!(rig.runtime_of("beta"), "llama-cpp");
    let after = rig.text();
    assert!(
        after.contains("backend_kind = \"vllm\""),
        "the kind moved with the row:\n{after}"
    );
    assert!(
        after.contains(&row("alpha", "alpha.gguf", "llama-cpp", None)),
        "the kept row is byte for byte what it was"
    );
}

#[test]
fn when_no_row_can_move_the_action_fails_with_the_list_and_changes_nothing() {
    let rig = Rig::on(&rows());
    let before = rig.text();

    let error = rig
        .run("llama-cpp", "vllm-fork")
        .expect_err("vLLM reads none of these GGUF files");

    assert_eq!(
        error.to_string(),
        "no model of runtime `llama-cpp` could move to `vllm-fork`: alpha (the target cannot read its file), \
         beta (the target cannot read its file); nothing was changed"
    );
    assert_eq!(
        error.job_result(),
        Some(json!({
            "error_code": "models_kept",
            "from": "llama-cpp",
            "to": "vllm-fork",
            "kept": [
                {"model": "alpha", "code": "cannot_read"},
                {"model": "beta", "code": "cannot_read"},
            ],
        }))
    );
    assert_eq!(rig.text(), before, "the file is byte for byte as it was");
}

#[test]
fn a_row_the_user_catalog_redefines_or_defines_alone_stays_as_shadowed() {
    let rig = Rig::on(&rows());
    // `alpha` is also the user's row; `solo` is the user's alone and runs on the default id.
    bind_user_catalog(
        &rig,
        &format!("{}\n{}", user_row("alpha"), user_row("solo")),
    );

    let (value, _) = rig
        .run("llama-cpp", "llama-new")
        .expect("beta can still go");

    assert_eq!(strings(&value["moved"]), ["beta"]);
    assert_eq!(
        value["kept"],
        json!([
            {"model": "alpha", "code": "shadowed"},
            {"model": "solo", "code": "shadowed"},
        ])
    );
    let after = rig.text();
    assert!(
        after.contains(&row("alpha", "alpha.gguf", "llama-cpp", None)),
        "the shadowed row of the shared catalog is not written"
    );
    assert!(
        after.contains("backend_runtime = \"llama-new\"\nhint = \"beta\""),
        "{after}"
    );
}

#[test]
fn rows_that_are_all_shadowed_fail_the_action_and_the_file_stays() {
    let rig = Rig::on(&[
        row("alpha", "alpha.gguf", "llama-cpp", None),
        row("beta", "beta.gguf", "llama-cpp", Some("llama-cpp")),
    ]);
    bind_user_catalog(
        &rig,
        &format!("{}\n{}", user_row("alpha"), user_row("beta")),
    );
    let before = rig.text();

    let error = rig
        .run("llama-cpp", "llama-new")
        .expect_err("the user catalog wins every row");

    assert!(
        matches!(error, ProductError::ModelsNotMoved { ref kept, .. } if kept.len() == 2),
        "{error}"
    );
    assert_eq!(
        error.to_string(),
        "no model of runtime `llama-cpp` could move to `llama-new`: alpha (your own catalog defines it), \
         beta (your own catalog defines it); nothing was changed"
    );
    assert_eq!(rig.text(), before);
}

#[test]
fn the_model_that_runs_moves_in_the_catalog_and_is_named_for_its_next_start() {
    let rig = Rig::on(&rows());
    rig.service.inner.snapshot.lock_recover().status = Some(json!({"current_model": "alpha"}));

    let (value, words) = rig.run("llama-cpp", "llama-new").expect("the move");

    assert_eq!(strings(&value["moved"]), ["alpha", "beta"]);
    assert_eq!(strings(&value["running"]), ["alpha"]);
    assert!(
        words.contains("the running model (alpha) changes at its next start"),
        "{words}"
    );
    assert_eq!(rig.runtime_of("alpha"), "llama-new");
    assert_eq!(
        rig.service.active_model().as_deref(),
        Some("alpha"),
        "nothing was stopped"
    );
}

#[test]
fn a_target_that_is_not_registered_or_has_lost_its_program_refuses_the_action_whole() {
    let rig = Rig::on(&rows());
    let before = rig.text();

    let unknown = rig.run("llama-cpp", "nope").expect_err("an unknown target");
    assert_eq!(unknown.to_string(), "runtime `nope` is not registered");

    std::fs::remove_file(rig.tmp.join("llama-new/bin/server")).expect("remove the program");
    let gone = rig
        .run("llama-cpp", "llama-new")
        .expect_err("a target whose program is gone");
    assert_eq!(
        gone.to_string(),
        format!(
            "runtime executable {} does not exist",
            rig.tmp.join("llama-new/bin/server").display()
        )
    );
    assert_eq!(rig.text(), before);
}

#[test]
fn a_runtime_nothing_runs_on_and_a_move_onto_itself_are_refused() {
    let rig = Rig::on(&rows());
    let before = rig.text();

    let none = rig
        .run("llama-old", "llama-new")
        .expect_err("no row runs on it");
    assert_eq!(
        none.to_string(),
        "no model runs on runtime `llama-old`; nothing was changed"
    );
    assert_eq!(none.job_result(), Some(json!({"error_code": "no_models"})));

    let same = rig
        .run("llama-new", "llama-new")
        .expect_err("a runtime onto itself");
    assert_eq!(
        same.to_string(),
        "runtime `llama-new` is where those models run already; nothing was changed"
    );
    assert_eq!(
        same.job_result(),
        Some(json!({"error_code": "same_runtime"}))
    );
    assert_eq!(rig.text(), before);
}

#[test]
fn a_candidate_the_validator_refuses_leaves_the_file_untouched() {
    struct Reject;
    impl CatalogValidator for Reject {
        fn validate(&self, _candidate: &Path) -> Result<(), Cause> {
            Err(Cause::message("error: the validator said no"))
        }
    }
    let rig = Rig::with(&rows(), Arc::new(Reject));
    let before = rig.text();

    let error = rig
        .run("llama-cpp", "llama-new")
        .expect_err("the validator refuses");

    assert_eq!(error.to_string(), "error: the validator said no");
    assert_eq!(rig.text(), before);
}

#[test]
fn a_move_made_for_a_catalog_the_service_has_left_writes_nothing() {
    let rig = Rig::on(&rows());
    let pin = rig.service.binding();
    let second = rig.tmp.write("second.toml", catalog_of(&rig.tmp, &rows()));
    let before = rig.text();
    assert!(rig.service.bind(CatalogBinding::of(&second)).is_some());

    let error = rig
        .service
        .run_pinned(move_models("llama-cpp", "llama-new"), &rig.job(), &pin)
        .expect_err("the pin is gone");

    assert!(
        matches!(error, ProductError::CatalogMoved { .. }),
        "{error}"
    );
    assert_eq!(rig.text(), before, "the old file keeps its bytes");
    assert_eq!(
        std::fs::read_to_string(&second).expect("the second file"),
        catalog_of(&rig.tmp, &rows()),
        "the new file receives nothing"
    );
}

#[test]
fn a_catalog_replaced_under_the_move_is_not_overwritten() {
    let (gate, entered, release) = Gated::new();
    let rig = Rig::with(&rows(), Arc::new(gate));
    let id = rig
        .service
        .dispatch(move_models("llama-cpp", "llama-new"))
        .expect("queued");
    entered
        .recv_timeout(PATIENCE)
        .expect("inside the validator");
    // somebody replaces the file the job read
    let theirs = format!("{}# theirs\n", rig.text());
    std::fs::write(&rig.catalog, &theirs).expect("replace");
    release.send(()).expect("release");

    let job = rig.ended(&id);

    assert_eq!(job.status, JobStatus::Failed);
    assert!(
        job.error.unwrap_or_default().contains("changed while"),
        "the refusal says the file changed"
    );
    assert_eq!(
        rig.text(),
        theirs,
        "what the other writer wrote is still there"
    );
}

#[test]
fn a_failed_move_hands_the_window_the_list_as_the_jobs_result() {
    let rig = Rig::on(&rows());

    let id = rig
        .service
        .dispatch(move_models("llama-cpp", "vllm-fork"))
        .expect("queued");
    let job = rig.ended(&id);

    assert_eq!(job.status, JobStatus::Failed);
    assert_eq!(
        job.result,
        Some(json!({
            "error_code": "models_kept",
            "from": "llama-cpp",
            "to": "vllm-fork",
            "kept": [
                {"model": "alpha", "code": "cannot_read"},
                {"model": "beta", "code": "cannot_read"},
            ],
        }))
    );
}

#[test]
fn the_sentence_names_five_rows_and_counts_the_rest() {
    let kept = (1..=7)
        .map(|index| KeptModel {
            model: format!("m{index}"),
            reason: KeptReason::Shadowed,
        })
        .collect::<Vec<KeptModel>>();
    let words = KeptModel::sentence(&kept);
    assert!(
        words.starts_with("m1 (your own catalog defines it), m2"),
        "{words}"
    );
    assert!(
        words.ends_with("m5 (your own catalog defines it) and 2 more"),
        "{words}"
    );
    assert_eq!(KeptModel::list(&kept).as_array().map(Vec::len), Some(7));
    assert_eq!(KeptReason::CannotRead.code(), "cannot_read");
    assert_eq!(KeptReason::Shadowed.code(), "shadowed");
}

#[test]
fn the_action_is_named_by_its_words_on_the_wire() {
    let action: ProductAction = serde_json::from_str(
        "{\"action\":\"move_models\",\"from\":\"strata\",\"to\":\"strata-0.1.57\"}",
    )
    .expect("the wire form the window sends");
    match action {
        ProductAction::MoveModels { from, to } => {
            assert_eq!(from, "strata");
            assert_eq!(to, "strata-0.1.57");
        }
        other => panic!("not the move action: {other:?}"),
    }
}
