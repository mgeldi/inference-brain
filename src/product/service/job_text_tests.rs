//! The text of every refusal a product action can end with, as the desktop shows it in the job
//! row, the message of the job and the snapshot's `last_error`. These are the strings the service
//! produced before its errors were typed; the expected values below were captured from that code.
//! A job's error is what a person reads, so a reworded refusal fails here.
//!
//! The helpers are generic over the error type: they only look at its `Display`.
use super::*;
use crate::product::{
    ControlAction, JobStatus, ModelDraft, ProductPaths, ProductPlatform, RuntimeOwnership,
};
use crate::testkit::TempDir;
use serde_json::json;
use std::fmt::{Debug, Display};

struct AcceptAll;

impl CatalogValidator for AcceptAll {
    fn validate(&self, _candidate: &Path) -> Result<(), Cause> {
        Ok(())
    }
}

/// A validator that rejects every catalog with a fixed line, as `ib doctor` would print it.
struct Reject;

impl CatalogValidator for Reject {
    fn validate(&self, _candidate: &Path) -> Result<(), Cause> {
        Err(Cause::message("error: the validator said no"))
    }
}

struct Workspace {
    tmp: TempDir,
    service: ProductService,
}

impl Workspace {
    fn new() -> Self {
        Self::with_validator(Arc::new(AcceptAll))
    }

    fn with_validator(validator: Arc<dyn CatalogValidator>) -> Self {
        let tmp = TempDir::new("product-job-text");
        let paths = ProductPaths::from_root(tmp.join("app"));
        let service =
            ProductService::open_with_validator(paths, "unused-control-binary".into(), validator)
                .unwrap();
        Self { tmp, service }
    }

    fn path(&self, relative: &str) -> PathBuf {
        self.tmp.join(relative)
    }

    /// The text of the error `action` ends with.
    fn refusal(&self, action: ProductAction) -> String {
        let job = self.service.inner.jobs.create("test", self.path("job.log"));
        failure_text(self.service.run_action(action, &job))
    }

    /// The text of the message `action` succeeds with.
    fn message(&self, action: ProductAction) -> String {
        let job = self.service.inner.jobs.create("test", self.path("job.log"));
        let (_, message) = self.service.run_action(action, &job).unwrap();
        message
    }

    /// An existing, executable-looking file and the registration that adopts it as runtime `id`.
    fn adopt(&self, id: &str) {
        let program = self.tmp.write(format!("{id}-server"), "#!/bin/sh\n");
        self.message(ProductAction::AdoptRuntime {
            registration: registration(id, program),
        });
    }

    fn write_state(&self, document: &serde_json::Value) {
        std::fs::write(&self.service.inner.paths.state, document.to_string()).unwrap();
    }
}

fn failure_text<T: Debug, E: Display>(result: Result<T, E>) -> String {
    result
        .expect_err("the action should have been refused")
        .to_string()
}

fn registration(id: &str, program: PathBuf) -> RuntimeRegistration {
    RuntimeRegistration {
        id: id.into(),
        backend: "llama-cpp".into(),
        label: id.into(),
        version: "1.0".into(),
        program,
        runtime_dir: None,
        ownership: RuntimeOwnership::Adopted,
        source: None,
        integrity: None,
        previous: Vec::new(),
    }
}

fn draft(key: &str, runtime: &str, artifact: PathBuf) -> ModelDraft {
    ModelDraft {
        key: key.into(),
        display_name: key.into(),
        backend: "llama-cpp".into(),
        runtime_id: runtime.into(),
        artifact,
        model_ref: None,
        context: 4096,
        fields: json!({}),
    }
}

fn platform() -> String {
    format!("{:?}", ProductPlatform::current())
}

#[test]
fn catalog_and_model_actions_are_refused_with_these_texts() {
    let workspace = Workspace::new();
    let missing = workspace.path("absent.gguf");
    let refuse = |action| workspace.refusal(action);

    assert_eq!(
        refuse(ProductAction::Preflight {
            model: None,
            strict: false
        }),
        "No model is configured yet."
    );
    assert_eq!(
        refuse(ProductAction::SaveSettings {
            settings: json!([1])
        }),
        "settings must be a JSON object"
    );
    assert_eq!(
        refuse(ProductAction::SavePreset {
            name: "bad name".into(),
            args: Vec::new()
        }),
        "preset name must use only ASCII letters, digits, '.', '_' or '-'"
    );
    assert!(
        refuse(ProductAction::SaveCatalog {
            toml: "[settings\n".into()
        })
        .starts_with("catalog TOML: TOML parse error at line 1"),
    );
    for action in [
        ProductAction::EditModel {
            key: "ghost".into(),
            fields: json!({}),
        },
        ProductAction::SetDefaultModel {
            key: "ghost".into(),
        },
        ProductAction::RemoveModel {
            key: "ghost".into(),
            delete_artifact: false,
        },
    ] {
        assert_eq!(refuse(action), "model `ghost` is not registered");
    }
    assert_eq!(
        refuse(ProductAction::RegisterModel {
            draft: draft("alpha", "absent", missing.clone())
        }),
        "runtime `absent` is not installed or adopted"
    );

    workspace.adopt("llama-cpp");
    // The runtime is checked before the row; the program check is platform-specific (a plain
    // file is a program on Windows), so this text pins the first, portable refusal. The program
    // and row refusals are pinned in `set_engine_tests`.
    assert_eq!(
        refuse(ProductAction::SetModelEngine {
            key: "ghost".into(),
            runtime: "absent".into(),
        }),
        "runtime `absent` is not registered"
    );
    assert_eq!(
        refuse(ProductAction::RegisterModel {
            draft: draft("alpha", "llama-cpp", missing.clone())
        }),
        format!("model artifact {} does not exist", missing.display())
    );
    let weights = workspace
        .tmp
        .write("alpha.gguf", crate::testkit::WHOLE_GGUF);
    let mut no_context = draft("alpha", "llama-cpp", weights.clone());
    no_context.context = 0;
    assert_eq!(
        refuse(ProductAction::RegisterModel { draft: no_context }),
        "context length must be greater than zero"
    );
    assert_eq!(
        refuse(ProductAction::RegisterModel {
            draft: draft("bad key", "llama-cpp", weights)
        }),
        "model key must use only ASCII letters, digits, '.', '_' or '-'"
    );
}

#[test]
fn profile_edit_actions_are_refused_with_these_texts() {
    use super::profile_edit_tests as profile;
    let workspace = Workspace::new();
    let file = workspace.service.catalog_path();
    let refuse = |action| workspace.refusal(action);
    let edit = |key: &str, revision: Option<String>| {
        profile::apply_to(key, profile::preset_vision_thinking(), revision)
    };

    std::fs::write(&file, profile::catalog_v1()).unwrap();
    assert_eq!(
        refuse(edit("alpha", None)),
        format!(
            "the catalog {} is schema v1; run `ib migrate`; nothing was changed",
            file.display()
        )
    );

    std::fs::write(&file, profile::catalog(18081)).unwrap();
    assert_eq!(
        refuse(edit("ghost", None)),
        "model ghost is not in the catalog"
    );
    assert_eq!(
        refuse(edit("alpha", Some("0".repeat(64)))),
        format!(
            "{} changed since the preview was made; nothing was written, preview the change again",
            file.display()
        )
    );
}

#[test]
fn runtime_actions_are_refused_with_these_texts() {
    let workspace = Workspace::new();
    let refuse = |action| workspace.refusal(action);
    let absent = workspace.path("absent-server");

    assert_eq!(
        refuse(ProductAction::AdoptRuntime {
            registration: registration("demo", absent.clone())
        }),
        format!("runtime executable {} does not exist", absent.display())
    );
    let program = workspace.tmp.write("demo-server", "#!/bin/sh\n");
    let mut elsewhere = registration("demo", program);
    elsewhere.runtime_dir = Some(workspace.path("no-such-directory"));
    assert_eq!(
        refuse(ProductAction::AdoptRuntime {
            registration: elsewhere
        }),
        format!(
            "runtime directory {} does not exist",
            workspace.path("no-such-directory").display()
        )
    );
    for action in [
        ProductAction::RollbackRuntime { id: "ghost".into() },
        ProductAction::RemoveRuntime {
            id: "ghost".into(),
            delete_files: false,
        },
    ] {
        assert_eq!(refuse(action), "runtime `ghost` is not registered");
    }

    workspace.adopt("adopted");
    assert_eq!(
        refuse(ProductAction::RollbackRuntime {
            id: "adopted".into()
        }),
        "only an Inference Brain managed runtime can be updated, repaired or rolled back"
    );
    assert_eq!(
        refuse(ProductAction::RemoveRuntime {
            id: "adopted".into(),
            delete_files: true
        }),
        "adopted runtime files are externally managed and cannot be deleted here"
    );

    let weights = workspace.tmp.write("m.gguf", crate::testkit::WHOLE_GGUF);
    workspace.message(ProductAction::RegisterModel {
        draft: draft("m", "adopted", weights),
    });
    assert_eq!(
        refuse(ProductAction::RemoveRuntime {
            id: "adopted".into(),
            delete_files: false
        }),
        "runtime `adopted` is still used by the model m"
    );

    let managed = |previous: serde_json::Value| {
        json!({"runtimes": [{
            "id": "managed", "backend": "llama-cpp", "label": "managed", "version": "2.0",
            "program": "/nowhere/server", "runtime_dir": null, "ownership": "managed",
            "source": null, "integrity": null, "previous": previous,
        }], "autostart_enabled": false})
    };
    workspace.write_state(&managed(json!([])));
    assert_eq!(
        refuse(ProductAction::RollbackRuntime {
            id: "managed".into()
        }),
        "runtime `managed` has no previous revision"
    );
    workspace.write_state(&managed(json!([{
        "version": "1.0", "program": "/nowhere/older-server", "runtime_dir": null,
        "source": null, "integrity": null,
    }])));
    assert_eq!(
        refuse(ProductAction::RollbackRuntime {
            id: "managed".into()
        }),
        "previous executable /nowhere/older-server is missing"
    );
}

#[test]
fn recipe_lookups_are_refused_with_these_texts() {
    let workspace = Workspace::new();
    let find = |backend: &str, variant: Option<&str>| {
        workspace.refusal(ProductAction::FindInstallPlan {
            backend: backend.into(),
            variant: variant.map(str::to_owned),
        })
    };
    let platform = platform();
    // The service reads the inventory of the machine the test runs on when it opens; Strata's
    // recipe is chosen from the NVIDIA card, so the PC is one without any.
    workspace
        .service
        .inner
        .snapshot
        .lock_recover()
        .hardware
        .gpu
        .clear();

    assert_eq!(find("nope", None), "unknown backend `nope`");
    assert_eq!(
        find("ninfer", None),
        if cfg!(windows) {
            "the pinned NInfer build needs the following hardware and driver: Windows 11 x64 and an NVIDIA GeForce RTX 5090 with driver 591.44 or newer.".to_owned()
        } else if cfg!(target_os = "linux") {
            "the pinned NInfer build needs the following hardware and driver: Linux on a 64-bit PC and an NVIDIA GeForce RTX 5090 with driver 580.65 or newer.".to_owned()
        } else {
            format!(
                "ninfer has no verified automatic installer for {platform} yet; existing installations can still be adopted"
            )
        }
    );
    assert_eq!(
        find("strata", None),
        if cfg!(any(target_os = "linux", windows)) {
            "Strata's engine runs on NVIDIA graphics cards, and none was found on this PC. You can adopt an existing Strata installation.".to_owned()
        } else {
            format!(
                "strata has no verified automatic installer for {platform} yet; existing installations can still be adopted"
            )
        }
    );
    assert_eq!(
        find("polystrata", None),
        if cfg!(windows) {
            "the pinned PolyStrata build needs the following hardware and driver: Windows x64 and an NVIDIA RTX 20, 30, 40 or 50 series card with driver 580.88 or newer.".into()
        } else if cfg!(target_os = "linux") {
            "the pinned PolyStrata build needs the following hardware and driver: Linux x86-64 with glibc 2.34 or newer, an NVIDIA RTX 20, 30, 40 or 50 series card with driver 580.65 or newer, and the CUDA 13 runtime libraries (libcudart.so.13 and libcublas.so.13).".into()
        } else {
            format!(
                "polystrata has no verified automatic installer for {platform} yet; existing installations can still be adopted"
            )
        }
    );
    assert_eq!(
        find("llama-cpp", Some("rocm")),
        format!("unsupported llama.cpp variant `rocm` for {platform}")
    );
    if cfg!(target_os = "linux") {
        assert_eq!(
            find("vllm", Some("/no/such/python")),
            "Python interpreter /no/such/python does not exist"
        );
        assert_eq!(
            find("freetoken", Some("/no/such/python")),
            "Python interpreter /no/such/python does not exist"
        );
    }
}

#[test]
fn credential_names_are_refused_with_these_texts() {
    let workspace = Workspace::new();
    let store = workspace.refusal(ProductAction::StoreCredential {
        name: "bad name".into(),
        value: "secret".into(),
    });
    let remove = workspace.refusal(ProductAction::RemoveCredential {
        name: "bad name".into(),
    });
    assert_eq!(
        store,
        "credential name must use only ASCII letters, digits, '.', '_' or '-'"
    );
    assert_eq!(remove, store);
}

// The connect failure is quoted as the operating system words it.
#[cfg(unix)]
#[test]
fn control_actions_are_refused_with_these_texts() {
    let workspace = Workspace::new();
    let socket = workspace.path("app/control.sock");
    let refuse = |command| workspace.refusal(ProductAction::Control { command });
    let no_supervisor = format!(
        "connect {}: No such file or directory (os error 2)",
        socket.display()
    );

    assert_eq!(
        refuse(ControlAction::AttachSupervisor {
            allow_lifecycle: true
        }),
        "no supervisor is answering on the configured local socket"
    );
    assert_eq!(
        refuse(ControlAction::StartSupervisor),
        "control binary unused-control-binary is missing"
    );
    for command in [
        ControlAction::Unload,
        ControlAction::SetModelLoading { paused: true },
        ControlAction::Restart,
        ControlAction::Fallback,
        ControlAction::Shutdown,
        ControlAction::StartModel {
            model: "m".into(),
            preset: "balanced".into(),
            port: None,
            override_preflight: false,
        },
        ControlAction::StartModel {
            model: "m".into(),
            preset: "balanced".into(),
            port: None,
            override_preflight: true,
        },
        ControlAction::Mode {
            mode: "fast".into(),
            preserve_thinking: false,
        },
        ControlAction::ManualMode {
            params: json!({"temperature": 0.5}),
        },
    ] {
        assert_eq!(refuse(command), no_supervisor);
    }
    for (method, path) in [
        ("PUT", "/status"),
        ("GET", "status"),
        ("GET", "/sta tus"),
        ("GET", "/a\nb"),
    ] {
        assert_eq!(
            workspace.refusal(ProductAction::Control {
                command: ControlAction::Request {
                    method: method.into(),
                    path: path.into(),
                    body: serde_json::Value::Null,
                }
            }),
            "control request needs GET or POST and a safe absolute route",
            "{method} {path:?}"
        );
    }
    assert_eq!(
        workspace.refusal(ProductAction::SampleInference {
            model: "m".into(),
            prompt: "hi".into()
        }),
        no_supervisor
    );
}

#[test]
fn a_supervisor_that_somebody_else_owns_refuses_lifecycle_controls() {
    let workspace = Workspace::new();
    workspace.service.inner.snapshot.lock_recover().status = Some(json!({"state": "idle"}));

    let refused = workspace.refusal(ProductAction::Control {
        command: ControlAction::Unload,
    });

    assert_eq!(
        refused,
        "this supervisor is externally owned. Explicitly enable lifecycle control in the connection step first"
    );
}

#[test]
fn export_destinations_are_refused_with_these_texts() {
    let workspace = Workspace::new();
    let existing = workspace.tmp.write("mine.toml", "precious");
    let orphan = workspace.path("no-such-folder/out.toml");

    assert_eq!(
        workspace.refusal(ProductAction::ExportCatalog {
            destination: existing.clone()
        }),
        format!("export destination {} already exists", existing.display())
    );
    assert_eq!(
        workspace.refusal(ProductAction::ExportCatalog {
            destination: orphan.clone()
        }),
        format!(
            "export folder {} does not exist",
            orphan.parent().unwrap().display()
        )
    );
}

#[test]
fn a_catalog_the_validator_refuses_is_reported_as_the_validator_said_it() {
    let workspace = Workspace::with_validator(Arc::new(Reject));
    let weights = workspace
        .tmp
        .write("alpha.gguf", crate::testkit::WHOLE_GGUF);
    let program = workspace.tmp.write("server", "#!/bin/sh\n");
    // The adopted runtime is saved without validation (no model yet); the model is then refused.
    workspace.message(ProductAction::AdoptRuntime {
        registration: registration("llama-cpp", program),
    });

    let refused = workspace.refusal(ProductAction::RegisterModel {
        draft: draft("alpha", "llama-cpp", weights),
    });

    assert_eq!(refused, "error: the validator said no");
}

#[test]
fn a_preflight_the_validator_refuses_fails_the_job_with_its_report() {
    let workspace = Workspace::with_validator(Arc::new(Reject));
    let weights = workspace
        .tmp
        .write("alpha.gguf", crate::testkit::WHOLE_GGUF);
    std::fs::write(
        &workspace.service.inner.paths.catalog,
        format!(
            r#"
[settings]
default_model = "alpha"

[[models]]
key = "alpha"
file = {weights:?}
"#,
            weights = weights.display().to_string()
        ),
    )
    .unwrap();

    let refused = workspace.refusal(ProductAction::Preflight {
        model: None,
        strict: false,
    });

    assert_eq!(refused, "error: the validator said no");
    let report = workspace.service.snapshot().doctor.unwrap();
    assert!(!report.valid);
    assert_eq!(report.output, "error: the validator said no");
    assert_eq!(report.checks[0].detail, "error: the validator said no");
}

#[test]
fn a_dispatched_action_that_fails_shows_one_text_everywhere() {
    let workspace = Workspace::new();

    let id = workspace
        .service
        .dispatch(ProductAction::RemoveRuntime {
            id: "ghost".into(),
            delete_files: false,
        })
        .unwrap();

    let job = crate::testkit::wait_for("the job to finish", crate::testkit::PATIENCE, || {
        workspace
            .service
            .snapshot()
            .jobs
            .into_iter()
            .find(|job| job.id == id && job.status == JobStatus::Failed)
    });
    let text = "runtime `ghost` is not registered";
    assert_eq!(job.error.as_deref(), Some(text));
    assert_eq!(job.message, text);
    crate::testkit::wait_until(
        "the snapshot's last error",
        crate::testkit::PATIENCE,
        || workspace.service.snapshot().last_error.as_deref() == Some(text),
    );
}

#[test]
fn cancelling_a_job_that_is_gone_or_done_is_refused_with_these_texts() {
    let workspace = Workspace::new();
    let job = workspace
        .service
        .inner
        .jobs
        .create("test", workspace.path("job.log"));
    job.succeed(json!({}), "done");

    assert_eq!(
        failure_text(workspace.service.cancel_job("no-such-job")),
        "job `no-such-job` was not found"
    );
    assert_eq!(
        failure_text(workspace.service.cancel_job(job.id())),
        format!("job `{}` is already finished", job.id())
    );
}

#[cfg(unix)]
mod owned_supervisor {
    //! The warning a shutdown carries when the supervisor it owns had to be killed.
    use super::*;
    use crate::http_lite::fake_daemon_tests::serve_reply;
    use crate::product::service::tests::adopt_stubborn_supervisor;

    #[test]
    fn a_supervisor_killed_at_the_deadline_is_reported_as_a_warning_on_the_shutdown() {
        let tmp = TempDir::new("product-job-text-shutdown");
        let reply =
            b"HTTP/1.1 200 OK\r\nContent-Length: 11\r\nConnection: close\r\n\r\n{\"ok\":true}";
        let (socket, server) = serve_reply(&tmp, reply);
        let mut paths = ProductPaths::from_root(tmp.join("app"));
        paths.socket = socket;
        let service = ProductService::open_with_validator(
            paths,
            "unused-control-binary".into(),
            Arc::new(AcceptAll),
        )
        .unwrap()
        .with_stop_deadline(Duration::from_millis(300));
        adopt_stubborn_supervisor(&service, &tmp.join("sleeper.pid"));
        let job = service.inner.jobs.create("test", tmp.join("job.log"));

        let (_, message) = service
            .run_action(
                ProductAction::Control {
                    command: ControlAction::Shutdown,
                },
                &job,
            )
            .unwrap();

        server.join().unwrap();
        assert_eq!(
            message,
            "Supervisor shutdown requested. Warning: stopping the owned supervisor failed: the supervisor did not stop within 0 seconds and was killed with its process group"
        );
    }
}
