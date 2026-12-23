//! A model file of a person's own added to Strata (`service::strata_own`): the pack is prepared by
//! the runtime's tool through the preparation runner and the row names it, or the add is refused
//! with the reason Strata cannot run the file.

use super::tests::{registration, service_with, this_binary};
use crate::product::ProductError;
use crate::product::types::ModelDraft;
use crate::testkit::TempDir;
use crate::testkit::gguf::Gguf;
use serde_json::json;

/// A GGUF of architecture `architecture` at `file`, and the draft that adds it to `backend`.
fn own_file(
    temp: &TempDir,
    backend: &str,
    file: &str,
    architecture: &str,
    args: &serde_json::Value,
) -> ModelDraft {
    let bytes = Gguf::new()
        .string("general.architecture", architecture)
        .bytes();
    temp.write(file, &bytes);
    ModelDraft {
        key: "own".to_owned(),
        display_name: "Own".to_owned(),
        backend: backend.to_owned(),
        runtime_id: "rt".to_owned(),
        artifact: temp.join(file),
        model_ref: None,
        context: 32_768,
        fields: json!({ "args": args }),
    }
}

#[test]
fn a_row_with_its_pack_and_rows_of_other_engines_pass_as_they_came() {
    let temp = TempDir::new("strata-own-left");
    let never = temp.join("never-started");
    let service = service_with(&temp, registration(&temp, "strata", never));
    let job = service.inner.jobs.create("add", temp.join("job.log"));
    for draft in [
        own_file(&temp, "llama-cpp", "a.gguf", "qwen35", &json!([])),
        own_file(
            &temp,
            "strata",
            "b.gguf",
            "qwen4exp",
            &json!(["--pack", "/p"]),
        ),
    ] {
        let kept = service
            .with_strata_pack(&draft, &job)
            .expect("no tool runs");
        assert_eq!(kept.fields, draft.fields);
    }
}

#[test]
fn a_file_strata_cannot_run_is_refused_with_the_reason() {
    let temp = TempDir::new("strata-own-refused");
    let never = temp.join("never-started");
    let service = service_with(&temp, registration(&temp, "strata", never));
    let job = service.inner.jobs.create("add", temp.join("job.log"));
    for (architecture, reason) in [("qwen35moe", "own_path"), ("qwen35", "architecture")] {
        let draft = own_file(&temp, "strata", "m.gguf", architecture, &json!([]));
        let refused = service
            .with_strata_pack(&draft, &job)
            .expect_err("Strata cannot run it");
        assert!(matches!(refused, ProductError::StrataCannotRun { .. }));
        let body = refused.job_result().expect("a code");
        assert_eq!(body["error_code"], "strata_cannot_run");
        assert_eq!(body["reason"], reason);
        assert_eq!(body["architecture"], architecture);
        assert!(refused.to_string().contains("llama.cpp"), "{refused}");
    }
}

/// A Strata with a setup of its own is asked about a model this build has no launch for, and its
/// answer is the answer: no list of this build stands in between.
#[test]
fn an_unknown_model_goes_to_the_installed_stratas_own_setup() {
    let temp = TempDir::new("strata-own-setup");
    temp.write("runtime/setup.py", b"# setup\n");
    temp.write("runtime/strata_control/model_scan.py", b"# scan\n");
    // The test binary refuses the interpreter's flags: the setup was started, and failed.
    let service = service_with(&temp, registration(&temp, "strata", this_binary()));
    let job = service.inner.jobs.create("add", temp.join("job.log"));
    for name in ["new.gguf", "NewModel-Compact.strata"] {
        let draft = own_file(&temp, "strata", name, "released-tomorrow", &json!([]));
        let refused = service
            .with_strata_pack(&draft, &job)
            .expect_err("the setup failed");
        assert!(
            !matches!(
                refused,
                ProductError::StrataCannotRun { .. } | ProductError::EngineCannotReadModel { .. }
            ),
            "{refused}"
        );
    }
}

/// The tool is the runtime's own: one that fails stops the add with the step's words.
#[test]
fn a_flash_next_file_runs_the_runtimes_pack_tool() {
    let temp = TempDir::new("strata-own-fails");
    temp.write("runtime/tools/iq_pack.py", b"# a tool\n");
    // The test binary refuses the interpreter's flags: the step fails.
    let service = service_with(&temp, registration(&temp, "strata", this_binary()));
    let job = service.inner.jobs.create("add", temp.join("job.log"));
    let draft = own_file(
        &temp,
        "strata",
        "Qwen3.8-Flash-Next-GSQ-RCO-Q2_0-00001-of-00001.gguf",
        "qwen4exp",
        &json!([]),
    );
    let words = service
        .with_strata_pack(&draft, &job)
        .expect_err("the tool failed")
        .to_string();
    assert!(words.contains("tools/iq_pack.py"), "{words}");
}

#[cfg(unix)]
#[test]
fn the_row_of_a_flash_next_file_names_the_pack_the_tool_wrote() {
    let temp = TempDir::new("strata-own-row");
    let python = temp.join("python");
    // -B -E -s <tool> --gguf <model> --out <pack>: as the real tool, it writes the pack's index.
    crate::testkit::backend::write_fake_server(
        &python,
        "#!/bin/sh\nmkdir -p \"$8\" && touch \"$8/native_experts.txt\"\n",
    );
    temp.write("runtime/tools/iq_pack.py", b"# a tool\n");
    let service = service_with(&temp, registration(&temp, "strata", python));
    let job = service.inner.jobs.create("add", temp.join("job.log"));
    let draft = own_file(
        &temp,
        "strata",
        "Qwen3.8-Flash-Next-GSQ-RCO-Q2_0-00001-of-00001.gguf",
        "qwen4exp",
        &json!(["--kv", "q4_0", "--temperature", "0.6"]),
    );
    let pack = service.inner.paths.models.join("own.prepared").join("pack");

    let row = service
        .with_strata_pack(&draft, &job)
        .expect("the tool ran");

    let args = row.fields["args"].as_array().expect("arguments").clone();
    let pack_text = pack.to_string_lossy().into_owned();
    assert_eq!(args[..2], [json!("--pack"), json!(pack_text)]);
    for (name, value) in [("--kv", "int8"), ("--spec", "4"), ("--temperature", "0.6")] {
        assert!(
            args.windows(2).any(|p| p == [json!(name), json!(value)]),
            "{name} {value}: {args:?}"
        );
    }
    assert_eq!(args.iter().filter(|a| *a == "--kv").count(), 1);
    assert!(pack.join("native_experts.txt").is_file());
}

/// The real thing, on a PC with an installed Strata runtime and a model file: `IB_STRATA_PYTHON`
/// (its interpreter), `IB_STRATA_RUNTIME` (its folder) and `IB_OWN_GGUF` (the file's first shard).
/// Ignored: it runs the runtime's own pack tool on a real file.
#[test]
#[ignore = "needs an installed Strata runtime and a real model file"]
fn native_an_own_file_is_packed_by_the_installed_runtime() {
    let (Ok(python), Ok(runtime), Ok(gguf)) = (
        std::env::var("IB_STRATA_PYTHON"),
        std::env::var("IB_STRATA_RUNTIME"),
        std::env::var("IB_OWN_GGUF"),
    ) else {
        return;
    };
    let temp = TempDir::new("strata-own-native");
    let mut runtime_registration = registration(&temp, "strata", python.into());
    runtime_registration.runtime_dir = Some(runtime.into());
    let service = service_with(&temp, runtime_registration);
    let job = service.inner.jobs.create("add", temp.join("job.log"));
    let draft = ModelDraft {
        key: "own".to_owned(),
        display_name: "Own".to_owned(),
        backend: "strata".to_owned(),
        runtime_id: "rt".to_owned(),
        artifact: gguf.into(),
        model_ref: None,
        context: 262_144,
        fields: json!({}),
    };
    let started = std::time::Instant::now();
    let row = service.with_strata_pack(&draft, &job).expect("packed");
    println!(
        "packed in {:.1} s; context {}; args {}",
        started.elapsed().as_secs_f64(),
        row.context,
        row.fields["args"]
    );
    let pack = service.inner.paths.models.join("own.prepared").join("pack");
    assert!(pack.join("native_experts.txt").is_file());
    assert!(pack.join("tokenizer").join("vocab.json").is_file());
}

// Found natively: Unsloth's UD-IQ1_S came down whole and the add said only "step 1
// (`tools/iq_pack.py`) failed: python.exe stopped with exit code 1", with "Noch einmal hinzufügen"
// beside it; the tool had written why ("layer 18: gate and up differ in type"). The refusal now
// carries the tool's words and its own code.
#[cfg(unix)]
#[test]
fn a_file_the_pack_tool_refuses_is_refused_with_the_tools_words() {
    use super::tests::{MODULE, package};
    use crate::product::fetch::range_server_tests::{Behavior, RangeServer};
    use crate::product::gguf_py::UseSource;
    let temp = TempDir::new("strata-own-cannot-pack");
    // A UD file is converted, which asks for llama.cpp's gguf-py first: a package the test serves.
    let server = RangeServer::start(MODULE, vec![Behavior::Serve { cut: None }]);
    let _source = UseSource::new(format!("http://127.0.0.1:{}", server.port), package(false));
    let python = temp.join("python");
    crate::testkit::backend::write_fake_server(
        &python,
        "#!/bin/sh\necho 'layer 18: gate and up differ in type'\nexit 1\n",
    );
    temp.write("runtime/tools/iq_pack.py", b"# a tool\n");
    let service = service_with(&temp, registration(&temp, "strata", python));
    let job = service.inner.jobs.create("add", temp.join("job.log"));
    let draft = own_file(
        &temp,
        "strata",
        "UD-IQ1_S/Qwen3.8-Flash-Next-UD-IQ1_S-00001-of-00001.gguf",
        "qwen4exp",
        &json!([]),
    );
    let refused = service
        .with_strata_pack(&draft, &job)
        .expect_err("the tool refused the file");
    assert!(
        matches!(refused, ProductError::StrataCannotPack { .. }),
        "{refused}"
    );
    assert_eq!(
        refused.job_result().expect("a code")["error_code"],
        "strata_cannot_pack"
    );
    let words = refused.to_string();
    assert!(words.contains("gate and up differ in type"), "{words}");
    assert!(words.contains("llama.cpp"), "{words}");
}

/// The add job's log is opened once: the lines of the gguf-py fetch before the pack tool stay in it.
#[cfg(unix)]
#[test]
fn the_gguf_py_fetch_of_a_pack_stays_in_the_add_jobs_log() {
    use super::tests::{MODULE, package};
    use crate::product::fetch::range_server_tests::{Behavior, RangeServer};
    use crate::product::gguf_py::UseSource;
    let temp = TempDir::new("strata-own-fetch-log");
    let server = RangeServer::start(MODULE, vec![Behavior::Serve { cut: None }]);
    let _source = UseSource::new(format!("http://127.0.0.1:{}", server.port), package(false));
    let python = temp.join("python");
    crate::testkit::backend::write_fake_server(
        &python,
        "#!/bin/sh\nmkdir -p \"$8\" && touch \"$8/native_experts.txt\"\n",
    );
    temp.write("runtime/tools/iq_pack.py", b"# a tool\n");
    let service = service_with(&temp, registration(&temp, "strata", python));
    let job = service.inner.jobs.create("add", temp.join("job.log"));
    let draft = own_file(
        &temp,
        "strata",
        "UD-IQ1_S/Qwen3.8-Flash-Next-UD-IQ1_S-00001-of-00001.gguf",
        "qwen4exp",
        &json!([]),
    );

    service
        .with_strata_pack(&draft, &job)
        .expect("the tool ran");

    let log = std::fs::read_to_string(temp.join("job.log")).unwrap();
    assert!(log.contains("Fetching llama.cpp's gguf-py"), "{log}");
    assert!(log.contains("Installed llama.cpp's gguf-py"), "{log}");
}

#[test]
#[cfg_attr(
    windows,
    ignore = "Windows: the expected path is a Unix one; on Windows the parts join with a backslash"
)]
fn inkling_model_formats_register_without_a_qwen_pack_or_native_launch() {
    let temp = TempDir::new("strata-inkling-prepared");
    let service = service_with(&temp, registration(&temp, "strata", temp.join("python")));
    let job = service.inner.jobs.create("add", temp.join("job.log"));
    temp.write(
        "runtime/strata_control/inkling_family.py",
        "SQ20_FILE = 'Inkling-2-Mini-SQv2-20.strata'",
    );
    temp.write("runtime/setup.py", b"fixture");
    temp.write("runtime/tools/inkling_tokenizer.py", b"fixture");
    temp.write("runtime/serve/inkling_kind.py", b"fixture");
    let directory = temp
        .join("runtime")
        .join(crate::backends::strata_inkling::DIRECTORY);
    temp.write(
        crate::backends::strata_inkling::program(&directory),
        b"fixture",
    );
    for name in [
        "vocab.json",
        "tokenizer.json",
        "token_type.json",
        "merges.txt",
        "chat_template.jinja",
    ] {
        temp.write(directory.join("tokenizer").join(name), b"fixture");
    }
    // A completed tokenizer step for this GGUF, as a repeated add would find it.
    let prepared = service.inner.paths.models.join("own.prepared/tokenizer");
    temp.write(prepared.join("vocab.json"), b"fixture");
    temp.write(prepared.join("vocab.json.done"), b"fixture");
    let gguf = own_file(
        &temp,
        "strata",
        "Inkling-2-Mini-GSQ-RCO-IQ3_S.gguf",
        "inkling2_loop",
        &json!([]),
    );
    let mut pack = gguf.clone();
    pack.artifact = temp.write("Inkling-2-Mini-SQv2-20.strata", b"STRATA\0\x01synthetic");
    for draft in [gguf, pack] {
        let ready = service.prepare_inkling_row(&draft, &job).unwrap();
        if crate::model_file::gguf::named_gguf(&draft.artifact) {
            assert_eq!(
                ready.fields["args"],
                json!(["--inkling", "--inkling-tokenizer", prepared])
            );
        } else {
            assert_eq!(ready.fields["args"], json!(["--inkling"]));
        }
        assert!(
            crate::product::setup_fault::setup_fault(
                "strata",
                &ready.fields,
                &ready.artifact,
                "model"
            )
            .is_none()
        );
    }
    assert!(!temp.join("python").exists());
}

#[test]
fn other_inkling_models_and_unverified_release_files_are_refused_before_setup() {
    let temp = TempDir::new("strata-inkling-small");
    let service = service_with(&temp, registration(&temp, "strata", temp.join("python")));
    let job = service.inner.jobs.create("add", temp.join("job.log"));
    for (name, arch) in [
        ("Inkling-2-Small-Q4.gguf", "inkling2"),
        ("custom.gguf", "inkling2_loop"),
        // A released name on other bytes is another file.
        ("Inkling-2-Mini-GSQ-RCO-IQ3_S.gguf", "inkling2_loop"),
    ] {
        let draft = own_file(&temp, "strata", name, arch, &json!([]));
        assert!(matches!(
            service.with_strata_pack(&draft, &job),
            Err(ProductError::StrataCannotRun { .. })
        ));
    }
}

#[test]
fn inkling_preflight_reads_the_registered_qwen_release_and_control_before_downloading() {
    use crate::product::types::RuntimeOwnership;
    let temp = TempDir::new("strata-inkling-preflight");
    let mut runtime = registration(&temp, "strata", temp.join("python"));
    let service = service_with(&temp, runtime.clone());
    let root = service.inner.paths.runtimes.join("strata/0.1.69-cuda13");
    runtime.runtime_dir = Some(root.clone());
    runtime.ownership = RuntimeOwnership::Managed;
    runtime.source = Some("https://github.com/Niko1221/Strata/releases/download/v0.2.29/strata-control-0.1.78-linux-x86_64.tar.gz, https://github.com/Niko1221/Strata/releases/download/v0.2.25/strata-engine-0.1.73-linux-x86_64-cuda-cuda13.tar.gz".into());
    temp.write(root.join("setup.py"), "fixture");
    temp.write(root.join("tools/inkling_tokenizer.py"), "fixture");
    temp.write(root.join("serve/inkling_kind.py"), "fixture");
    assert!(
        service.inkling_runtime(&runtime).is_err(),
        "an older Control"
    );
    temp.write(
        root.join("strata_control/inkling_family.py"),
        "Inkling-2-Mini-SQv2-20.strata",
    );
    assert_eq!(service.inkling_runtime(&runtime).unwrap().1, Some("cuda13"));
    runtime.ownership = RuntimeOwnership::Adopted;
    assert!(
        service.inkling_runtime(&runtime).is_err(),
        "no write to an adopted runtime"
    );
    assert!(
        !root
            .join(crate::backends::strata_inkling::DIRECTORY)
            .exists()
    );
}

#[test]
fn qwen4_custom_gguf_reuses_its_own_digest_and_ignores_the_model_filename() {
    let t = TempDir::new("strata-qwen4-custom-draft");
    let service = service_with(&t, registration(&t, "strata", t.join("never-started")));
    let component = t
        .join("runtime")
        .join(crate::backends::strata_qwen4::DIRECTORY);
    t.write(
        crate::backends::strata_qwen4::program(&component),
        b"fixture",
    );
    t.write("runtime/strata_control/qwen4_family.py", b"fixture");
    let job = service.inner.jobs.create("add", t.join("job.log"));
    let digest = "a".repeat(64);
    let work = service
        .inner
        .paths
        .models
        .join("own.prepared")
        .join(format!("qwen4-0.1.75-{digest}"));
    for member in [
        "trunk.gguf",
        "expert-profile.bin",
        "pack/dense.bin",
        "pack/index.txt",
        "pack/native_experts.txt",
        "pack/tokenizer/tokenizer.json",
        "pack/tokenizer/vocab.json",
        "pack/tokenizer/merges.txt",
        "pack/tokenizer/chat_template.jinja",
        "pack/tokenizer/token_type.json",
    ] {
        t.write(work.join(member), b"fixture");
    }
    let draft = own_file(
        &t,
        "strata",
        "edited-00001-of-00002.gguf",
        "qwen4exp",
        &json!(["--temperature", "0.7"]),
    );
    let first = Gguf::new()
        .string("general.architecture", "qwen4exp")
        .string("tokenizer.ggml.pre", "qwen4")
        .number("qwen4exp.embedding_length", 2048)
        .number("qwen4exp.block_count", 41)
        .number("qwen4exp.expert_count", 256)
        .number("qwen4exp.nextn_predict_layers", 1);
    t.write(&draft.artifact, first.bytes());
    assert!(matches!(
        service.with_strata_verified(&draft, &job, Some(&digest)),
        Err(ProductError::ArtifactMissing { .. })
    ));
    t.write(
        "edited-00002-of-00002.gguf",
        Gguf::new()
            .tensor("per_layer_token_embd.weight", &[4, 4], 0, 0)
            .tail(vec![0; 128])
            .bytes(),
    );
    let registered = service
        .with_strata_verified(&draft, &job, Some(&digest))
        .unwrap();
    assert_eq!(
        registered.fields["args"],
        json!(["--temperature", "0.7", "--qwen4-gguf", work])
    );
    assert!(
        crate::product::setup_fault::setup_fault(
            "strata",
            &registered.fields,
            &registered.artifact,
            &registered.key
        )
        .is_none()
    );
}
