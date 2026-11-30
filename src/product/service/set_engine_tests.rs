//! The guards of `ProductAction::SetModelEngine` (UI8): every refusal that must happen before the
//! owner's catalog is touched, and the one-row write that changes only `backend_kind` and
//! `backend_runtime`. Each refusal compares the file byte for byte afterwards. The catalogs are
//! synthetic (the `profile_edit_tests` one); programs are `write_fake_server` files, so the module
//! is Unix like the executable-file check it exercises.

use super::profile_edit_tests::{AcceptAll, Fixture, catalog};
use super::*;
use crate::product::ProductPaths;
use crate::product::types::{ModelFormat, RuntimeOwnership};
use crate::testkit::TempDir;
use crate::testkit::backend::write_fake_server;
use std::path::Path;

/// The action as the window sends it.
fn set_engine(key: &str, runtime: &str) -> ProductAction {
    ProductAction::SetModelEngine {
        key: key.into(),
        runtime: runtime.into(),
    }
}

/// The catalog with a configured `[backends.<block>]` runtime of `kind` whose program is `program`.
fn catalog_with_block(block: &str, kind: &str, program: &Path) -> String {
    catalog(18081).replace(
        "[presets.balanced]",
        &format!(
            "[backends.{block}]\nkind = \"{kind}\"\nprogram = \"{}\"\n\n[presets.balanced]",
            program.display()
        ),
    )
}

/// A service opened on `text` (written by the caller into `tmp`), validator accepting.
fn opened(tmp: &TempDir, text: &str) -> ProductService {
    let mut paths = ProductPaths::from_root(tmp.join("app"));
    paths.catalog = tmp.write("catalog.toml", text);
    ProductService::open_with_validator(paths, "unused-control-binary".into(), Arc::new(AcceptAll))
        .expect("a service")
}

/// A service opened on `text` whose validator refuses every candidate.
fn opened_rejecting(tmp: &TempDir, text: &str) -> ProductService {
    let mut paths = ProductPaths::from_root(tmp.join("app"));
    paths.catalog = tmp.write("catalog.toml", text);
    ProductService::open_with_validator(paths, "unused-control-binary".into(), Arc::new(Reject))
        .expect("a service")
}

/// A validator that refuses every catalog, as `ib doctor` would.
struct Reject;

impl CatalogValidator for Reject {
    fn validate(&self, _candidate: &Path) -> Result<(), Cause> {
        Err(Cause::message("error: the validator said no"))
    }
}

/// A user catalog row of the model `key`, which wins over the shared catalog's row as a whole.
fn user_row(key: &str) -> String {
    format!(
        "[[models]]\nkey = \"{key}\"\nfile = \"{key}.gguf\"\nalias = \"{key}\"\npurpose = \"mine\"\n\
         context = 2048\nquant = \"Q4\"\nkv = \"q8_0\"\nbackend = \"llama-cpp\"\n\
         backend_kind = \"llama-cpp\"\nhint = \"mine\"\nargs = [\"-t\", \"2\"]\n"
    )
}

/// Points the service at a user catalog holding `text`, as a daemon that names one would.
fn bind_user_catalog(fixture: &Fixture, text: &str) {
    let user = fixture.tmp.write("home/inference-brain/catalog.toml", text);
    let binding = CatalogBinding {
        catalog: fixture.paths.catalog.clone(),
        user_catalog: UserCatalog::Named(user),
        local_config: None,
    };
    assert!(fixture.service.bind(binding).is_some());
}

const SHADOWED_WORDS: &str = "model alpha is also defined in the user catalog, which wins over the catalog being edited; nothing was changed";

#[test]
fn switching_a_row_to_a_registered_runtime_writes_the_keys_and_names_the_history_truth() {
    let tmp = TempDir::new("set-engine-switch");
    let program = tmp.join("b2003/bin/llama-server");
    write_fake_server(&program, "#!/bin/sh\nexit 0\n");
    let text = catalog_with_block("llama-cpp-b2003", "llama-cpp", &program);
    let service = opened(&tmp, &text);
    let snapshot = service.snapshot();
    let listed = snapshot
        .runtimes
        .iter()
        .find(|runtime| runtime.id == "llama-cpp-b2003")
        .expect("the configured runtime is listed");
    assert_eq!(listed.ownership, RuntimeOwnership::Configured);

    let job = service.inner.jobs.create("test", tmp.join("job.log"));
    let (value, words) = service
        .run_action(set_engine("alpha", "llama-cpp-b2003"), &job)
        .expect("the switch is accepted");
    assert_eq!(value["model"], "alpha");
    assert_eq!(value["runtime"], "llama-cpp-b2003");
    assert_eq!(
        words,
        "model alpha switched to runtime `llama-cpp-b2003`; the speed history and saved \
         conversations of the old engine stay under the old profile, the new engine starts fresh"
    );
    let after = std::fs::read_to_string(&service.snapshot().paths.catalog).expect("file");
    // The row lacked `backend_runtime`: it is inserted at the row's end; everything else is the
    // file's own, comment for comment.
    assert!(
        after.contains("backend_runtime = \"llama-cpp-b2003\""),
        "{after}"
    );
    assert!(after.contains("# the catalog"), "the header comment stays");
    assert!(after.contains("# the model row"), "the row comment stays");
    assert!(
        after.contains("args = [\"-t\", \"4\", \"-ctk\", \"q8_0\"] # keep this comment"),
        "the row's arguments and their comment stay"
    );
    let snapshot = service.snapshot();
    let row = snapshot
        .catalog
        .models
        .iter()
        .find(|row| row.key == "alpha")
        .expect("the row is listed");
    assert_eq!(row.runtime_id, "llama-cpp-b2003");
}

#[test]
fn a_row_that_states_both_keys_splices_the_values_where_the_file_wrote_them() {
    let tmp = TempDir::new("set-engine-splice");
    let program = tmp.join("b2003/bin/llama-server");
    write_fake_server(&program, "#!/bin/sh\nexit 0\n");
    let text = catalog_with_block("llama-cpp-b2003", "llama-cpp", &program).replace(
        "backend_kind = \"llama-cpp\"\n",
        "backend_kind = \"llama-cpp\"\nbackend_runtime = \"llama-cpp\"\n",
    );
    let service = opened(&tmp, &text);

    let job = service.inner.jobs.create("test", tmp.join("job.log"));
    service
        .run_action(set_engine("alpha", "llama-cpp-b2003"), &job)
        .expect("the switch is accepted");
    let after = std::fs::read_to_string(&service.snapshot().paths.catalog).expect("file");
    // The file is byte for byte what a targeted replacement of the two quoted values gives: no
    // render touched it.
    let expected = text.replace(
        "backend_runtime = \"llama-cpp\"\n",
        "backend_runtime = \"llama-cpp-b2003\"\n",
    );
    assert_eq!(after, expected);
}

#[test]
fn a_kind_change_writes_both_keys() {
    let tmp = TempDir::new("set-engine-kind");
    let program = tmp.join("vllm-fork/bin/vllm");
    write_fake_server(&program, "#!/bin/sh\nexit 0\n");
    // A row whose file is a directory: vLLM reads model folders (the support matrix says so).
    let text = catalog(18081)
        .replace("file = \"alpha.gguf\"", "file = \"alpha\"")
        .replace(
            "[presets.balanced]",
            &format!(
                "[backends.vllm-fork]\nkind = \"vllm\"\nprogram = \"{}\"\n\n[presets.balanced]",
                program.display()
            ),
        );
    let service = opened(&tmp, &text);

    let job = service.inner.jobs.create("test", tmp.join("job.log"));
    let (value, _) = service
        .run_action(set_engine("alpha", "vllm-fork"), &job)
        .expect("the kind that reads the folder is accepted");
    assert_eq!(value["backend"], "vllm");
    let after = std::fs::read_to_string(&service.snapshot().paths.catalog).expect("file");
    assert!(after.contains("backend_kind = \"vllm\""), "{after}");
    assert!(after.contains("backend_runtime = \"vllm-fork\""), "{after}");
    assert!(
        after.contains("args = [\"-t\", \"4\", \"-ctk\", \"q8_0\"] # keep this comment"),
        "the row's arguments stay"
    );
}

#[test]
fn the_write_touches_only_the_named_row() {
    let tmp = TempDir::new("set-engine-one-row");
    let program = tmp.join("b2003/bin/llama-server");
    write_fake_server(&program, "#!/bin/sh\nexit 0\n");
    let text = format!(
        "{}# beta row stays as it is\n[[models]]\nkey = \"beta\"\nfile = \"beta.gguf\"\n\
         alias = \"beta\"\npurpose = \"test\"\ncontext = 4096\nquant = \"Q5\"\nkv = \"q8_0\"\n\
         backend = \"llama-cpp\"\nbackend_kind = \"llama-cpp\"\nbackend_runtime = \"llama-cpp\"\n\
         hint = \"beta\"\nargs = []\n",
        catalog_with_block("llama-cpp-b2003", "llama-cpp", &program)
    );
    let service = opened(&tmp, &text);

    let job = service.inner.jobs.create("test", tmp.join("job.log"));
    service
        .run_action(set_engine("alpha", "llama-cpp-b2003"), &job)
        .expect("the switch is accepted");
    let after = std::fs::read_to_string(&service.snapshot().paths.catalog).expect("file");
    let untouched_beta = "# beta row stays as it is\n[[models]]\nkey = \"beta\"\nfile = \"beta.gguf\"\nalias = \"beta\"\npurpose = \"test\"\ncontext = 4096\nquant = \"Q5\"\nkv = \"q8_0\"\nbackend = \"llama-cpp\"\nbackend_kind = \"llama-cpp\"\nbackend_runtime = \"llama-cpp\"\nhint = \"beta\"\nargs = []\n";
    assert!(
        after.contains(untouched_beta),
        "the other row is byte for byte:\n{after}"
    );
    assert!(
        after.contains("args = [\"-t\", \"4\", \"-ctk\", \"q8_0\"] # keep this comment"),
        "alpha's own bytes stay"
    );
}

#[test]
fn a_configured_runtime_whose_program_is_gone_is_refused_and_the_file_stays() {
    let tmp = TempDir::new("set-engine-gone");
    let text = catalog_with_block(
        "llama-cpp-gone",
        "llama-cpp",
        Path::new("/nonexistent/llama-cpp-gone/bin/llama-server"),
    );
    let service = opened(&tmp, &text);

    let job = service.inner.jobs.create("test", tmp.join("job.log"));
    let error = service
        .run_action(set_engine("alpha", "llama-cpp-gone"), &job)
        .expect_err("a runtime whose program is gone is refused");
    assert_eq!(
        error.to_string(),
        "runtime executable /nonexistent/llama-cpp-gone/bin/llama-server does not exist"
    );
    assert_eq!(
        std::fs::read_to_string(&service.snapshot().paths.catalog).expect("file"),
        text
    );
}

#[test]
fn an_adopted_runtime_whose_program_was_deleted_is_refused() {
    let fixture = Fixture::on(&catalog(18081));
    let program = fixture.tmp.join("adopted/b2003/bin/server");
    write_fake_server(&program, "#!/bin/sh\nexit 0\n");
    let registration = RuntimeRegistration {
        id: "llama-cpp-b2003".into(),
        backend: "llama-cpp".into(),
        label: "b2003 build".into(),
        version: "1.0".into(),
        program: program.clone(),
        runtime_dir: None,
        ownership: RuntimeOwnership::Adopted,
        source: None,
        integrity: None,
        previous: Vec::new(),
    };
    fixture
        .service
        .run_action(ProductAction::AdoptRuntime { registration }, &fixture.job())
        .expect("adopt the runtime");
    std::fs::remove_file(&program).expect("remove the program");
    let before = fixture.bytes();

    let error = fixture
        .service
        .run_action(set_engine("alpha", "llama-cpp-b2003"), &fixture.job())
        .expect_err("a runtime whose program is gone is refused");
    assert_eq!(
        error.to_string(),
        format!("runtime executable {} does not exist", program.display())
    );
    assert_eq!(fixture.bytes(), before, "the file stays as it was");
}

#[test]
fn an_unknown_runtime_is_refused_with_the_registered_words() {
    let fixture = Fixture::on(&catalog(18081));
    let before = fixture.bytes();

    let error = fixture
        .service
        .run_action(set_engine("alpha", "nope"), &fixture.job())
        .expect_err("an unknown runtime is refused");
    assert_eq!(error.to_string(), "runtime `nope` is not registered");
    assert_eq!(fixture.bytes(), before);
}

#[test]
fn an_unknown_row_is_refused_with_the_registered_words() {
    let tmp = TempDir::new("set-engine-ghost");
    let program = tmp.join("b2003/bin/llama-server");
    write_fake_server(&program, "#!/bin/sh\nexit 0\n");
    let service = opened(
        &tmp,
        &catalog_with_block("llama-cpp-b2003", "llama-cpp", &program),
    );
    let catalog_before = std::fs::read_to_string(&service.snapshot().paths.catalog).expect("file");

    let job = service.inner.jobs.create("test", tmp.join("job.log"));
    let error = service
        .run_action(set_engine("ghost", "llama-cpp-b2003"), &job)
        .expect_err("an unknown row is refused");
    assert_eq!(error.to_string(), "model `ghost` is not registered");
    assert_eq!(
        std::fs::read_to_string(&service.snapshot().paths.catalog).expect("file"),
        catalog_before
    );
}

#[test]
fn a_catalog_that_waits_for_its_first_model_refuses_a_row_as_unknown() {
    let tmp = TempDir::new("set-engine-setup");
    let program = tmp.join("b2003/bin/llama-server");
    write_fake_server(&program, "#!/bin/sh\nexit 0\n");
    let full = catalog_with_block("llama-cpp-b2003", "llama-cpp", &program);
    let rows_start = full.find("# the model row").expect("the row comment");
    let setup = full[..rows_start].replace(
        "default_model = \"alpha\"",
        "default_model = \"__setup_required__\"",
    );
    let service = opened(&tmp, &setup);

    let job = service.inner.jobs.create("test", tmp.join("job.log"));
    let error = service
        .run_action(set_engine("ghost", "llama-cpp-b2003"), &job)
        .expect_err("an unknown row is refused");
    assert_eq!(error.to_string(), "model `ghost` is not registered");
    assert_eq!(
        std::fs::read_to_string(&service.snapshot().paths.catalog).expect("file"),
        setup
    );
}

#[test]
fn a_kind_that_cannot_read_the_model_file_is_refused_and_the_file_stays() {
    let tmp = TempDir::new("set-engine-vllm");
    let program = tmp.join("vllm-fork/bin/vllm");
    write_fake_server(&program, "#!/bin/sh\nexit 0\n");
    let text = catalog_with_block("vllm-fork", "vllm", &program);
    let service = opened(&tmp, &text);

    let job = service.inner.jobs.create("test", tmp.join("job.log"));
    let error = service
        .run_action(set_engine("alpha", "vllm-fork"), &job)
        .expect_err("vLLM cannot read a GGUF file");
    assert_eq!(
        error.to_string(),
        "runtime `vllm-fork` runs vllm, which cannot read this model's gguf file"
    );
    assert_eq!(
        std::fs::read_to_string(&service.snapshot().paths.catalog).expect("file"),
        text
    );
}

#[test]
fn a_prepared_strata_row_leaves_its_kind_for_nobody() {
    let tmp = TempDir::new("set-engine-strata");
    let poly = tmp.join("poly/bin/strata-poly");
    let strata = tmp.join("strata/bin/strata-server");
    write_fake_server(&poly, "#!/bin/sh\nexit 0\n");
    write_fake_server(&strata, "#!/bin/sh\nexit 0\n");
    let text = format!(
        "{}# the pack row\n[[models]]\nkey = \"pack\"\nfile = \"pack.gguf\"\nalias = \"pack\"\n\
         purpose = \"test\"\ncontext = 4096\nquant = \"NVFP4\"\nkv = \"q8_0\"\nbackend = \"strata\"\n\
         backend_kind = \"strata\"\nbackend_runtime = \"strata\"\nhint = \"pack\"\nargs = []\n",
        catalog_with_block("polystrata-fork", "polystrata", &poly).replace(
            "[presets.balanced]",
            &format!(
                "[backends.strata]\nkind = \"strata\"\nprogram = \"{}\"\n\n[presets.balanced]",
                strata.display()
            ),
        )
    );
    let service = opened(&tmp, &text);

    let job = service.inner.jobs.create("test", tmp.join("job.log"));
    let error = service
        .run_action(set_engine("pack", "polystrata-fork"), &job)
        .expect_err("PolyStrata reads its own single-file models, not Strata's pack");
    assert_eq!(
        error.to_string(),
        "runtime `polystrata-fork` runs polystrata, which cannot read this model's gguf_pack file"
    );
    assert_eq!(
        std::fs::read_to_string(&service.snapshot().paths.catalog).expect("file"),
        text
    );
}

#[test]
fn a_row_the_user_catalog_redefines_is_refused_with_the_words_of_ib_profile_set() {
    let fixture = Fixture::on(&catalog(18081));
    let program = fixture.tmp.join("adopted/b2003/bin/server");
    write_fake_server(&program, "#!/bin/sh\nexit 0\n");
    let registration = RuntimeRegistration {
        id: "llama-cpp-b2003".into(),
        backend: "llama-cpp".into(),
        label: "b2003 build".into(),
        version: "1.0".into(),
        program,
        runtime_dir: None,
        ownership: RuntimeOwnership::Adopted,
        source: None,
        integrity: None,
        previous: Vec::new(),
    };
    fixture
        .service
        .run_action(ProductAction::AdoptRuntime { registration }, &fixture.job())
        .expect("adopt the runtime");
    bind_user_catalog(&fixture, &user_row("alpha"));
    let before = fixture.bytes();

    let error = fixture
        .service
        .run_action(set_engine("alpha", "llama-cpp-b2003"), &fixture.job())
        .expect_err("a row the user catalog wins is refused");
    assert_eq!(error.to_string(), SHADOWED_WORDS);
    assert_eq!(
        fixture.bytes(),
        before,
        "the shared catalog stays as it was"
    );
}

#[test]
fn a_candidate_the_validator_refuses_leaves_the_file_untouched() {
    let tmp = TempDir::new("set-engine-validator");
    let program = tmp.join("b2003/bin/llama-server");
    write_fake_server(&program, "#!/bin/sh\nexit 0\n");
    let text = catalog_with_block("llama-cpp-b2003", "llama-cpp", &program);
    let service = opened_rejecting(&tmp, &text);

    let job = service.inner.jobs.create("test", tmp.join("job.log"));
    let error = service
        .run_action(set_engine("alpha", "llama-cpp-b2003"), &job)
        .expect_err("the validator refuses the candidate");
    assert_eq!(error.to_string(), "error: the validator said no");
    assert_eq!(
        std::fs::read_to_string(&service.snapshot().paths.catalog).expect("file"),
        text,
        "the file stays as it was"
    );
}

#[test]
fn a_schema_1_row_gets_the_runtime_key_as_well() {
    let tmp = TempDir::new("set-engine-v1");
    let program = tmp.join("b2003/bin/llama-server");
    write_fake_server(&program, "#!/bin/sh\nexit 0\n");
    let text =
        catalog_with_block("llama-cpp-b2003", "llama-cpp", &program).replace("schema = 2\n\n", "");
    let service = opened(&tmp, &text);

    let job = service.inner.jobs.create("test", tmp.join("job.log"));
    service
        .run_action(set_engine("alpha", "llama-cpp-b2003"), &job)
        .expect("a v1 row can name a runtime too");
    let after = std::fs::read_to_string(&service.snapshot().paths.catalog).expect("file");
    assert!(
        after.contains("backend_runtime = \"llama-cpp-b2003\""),
        "{after}"
    );
}

#[test]
fn the_action_is_named_by_its_words_on_the_wire() {
    let action: ProductAction = serde_json::from_str(
        "{\"action\":\"set_model_engine\",\"key\":\"alpha\",\"runtime\":\"llama-cpp-b2003\"}",
    )
    .expect("the wire form the window sends");
    match action {
        ProductAction::SetModelEngine { key, runtime } => {
            assert_eq!(key, "alpha");
            assert_eq!(runtime, "llama-cpp-b2003");
        }
        other => panic!("not the engine action: {other:?}"),
    }
}

#[test]
fn the_format_words_are_the_serde_names_the_window_reads() {
    for format in [
        ModelFormat::Gguf,
        ModelFormat::HfDirectory,
        ModelFormat::NinferArtifact,
        ModelFormat::FtwDirectory,
        ModelFormat::GgufPack,
        ModelFormat::GgufSingle,
    ] {
        let word = serde_json::to_value(format).expect("a format serialises");
        assert_eq!(word, format.code(), "{format:?}");
    }
}

#[test]
fn switching_to_freetoken_checks_the_local_gguf_architecture_before_writing() {
    let tmp = TempDir::new("switch-freetoken-architecture");
    let program = tmp.join("freetoken/bin/python");
    write_fake_server(&program, "#!/bin/sh\nexit 1\n");
    let file = tmp.write(
        "unsupported.gguf",
        crate::testkit::gguf::Gguf::new()
            .string("general.architecture", "unsupported")
            .bytes(),
    );
    let text = catalog_with_block("ft", "freetoken", &program)
        .replace("alpha.gguf", file.to_str().unwrap());
    let service = opened(&tmp, &text);
    let job = service.inner.jobs.create("test", tmp.join("job.log"));
    let error = service
        .run_action(set_engine("alpha", "ft"), &job)
        .unwrap_err();
    assert!(matches!(
        error,
        ProductError::FreeTokenGgufArchitecture { .. }
    ));
    assert_eq!(
        std::fs::read_to_string(&service.snapshot().paths.catalog).unwrap(),
        text
    );
}

#[test]
fn a_vllm_model_reference_registers_without_weights_and_launches_by_repo_id() {
    let tmp = TempDir::new("vllm-model-ref");
    let program = tmp.join("vllm/bin/vllm");
    write_fake_server(&program, "#!/bin/sh\nexit 1\n");
    let text = catalog_with_block("vllm-release", "vllm", &program);
    let service = opened(&tmp, &text);
    let repo = "example-org/Example-Chat";
    let action = ProductAction::RegisterModel {
        draft: crate::product::types::ModelDraft {
            key: "example-chat".into(),
            display_name: "Example chat".into(),
            backend: "vllm".into(),
            runtime_id: "vllm-release".into(),
            artifact: PathBuf::new(),
            model_ref: Some(repo.into()),
            context: 32768,
            fields: serde_json::json!({}),
        },
    };
    let job = service.inner.jobs.create("test", tmp.join("add.log"));
    service.run_action(action, &job).expect("a remote row");
    let saved = std::fs::read_to_string(&service.snapshot().paths.catalog).unwrap();
    let config = crate::config::parse_config(&saved).unwrap();
    let launch = crate::launcher::build_command(
        &config,
        &crate::launch::LaunchRequest {
            model: "example-chat".into(),
            preset: "balanced".into(),
            port: None,
            extra_args: vec![],
        },
    )
    .unwrap();
    assert_eq!(launch.args[..2], ["serve", repo]);
    assert_eq!(launch.program, program);
    assert!(super::actions::registered_artifact(&saved, "example-chat").is_none());
    let removed = ProductAction::RemoveModel {
        key: "example-chat".into(),
        delete_artifact: true,
    };
    assert!(matches!(
        service.run_action(removed, &job),
        Err(ProductError::ArtifactPathUnknown)
    ));
    assert_eq!(
        std::fs::read_to_string(&service.snapshot().paths.catalog).unwrap(),
        saved
    );
}
