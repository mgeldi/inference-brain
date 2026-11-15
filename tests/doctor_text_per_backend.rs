#![allow(clippy::unwrap_used, clippy::expect_used)] // a failed unwrap is the test failing
#![cfg(unix)]
//! Pins the text of `ib doctor` for every backend, before the launch pipeline is reshaped.
//!
//! Each backend gets a synthetic one-model catalog and, where the backend needs one, a runtime
//! tree that satisfies its `ArtifactArguments` table. The binary runs with a cleared
//! environment, and the temporary root is replaced by `<root>` in what it prints, so the goldens
//! below are byte-for-byte what the unchanged code prints on any machine. Nothing launches a
//! server: `doctor` only reads the catalog and stats files.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

mod common;

use common::tempdir::TempDir;

/// The placeholder for the temporary root in a golden.
const ROOT: &str = "<root>";

/// The files Strata's and PolyStrata's `--runtime-dir` must hold (`STRATA_RUNTIME_FILES`).
const RUNTIME_FILES: [&str; 17] = [
    "serve/server.py",
    "serve/frontend.py",
    "serve/mcp.py",
    "serve/winjob.py",
    "serve/cache_drop.py",
    "serve/cpu_affinity.py",
    "serve/images.py",
    "serve/keepawake.py",
    "serve/logit_bias.py",
    "serve/prometheus.py",
    "serve/replicas.py",
    "serve/responses.py",
    "serve/runconfig.py",
    "serve/session_save_retry.py",
    "serve/structured.py",
    "serve/telemetry.py",
    "tools/strata_tokenizer.py",
];

/// The golden text of one backend: what the three `doctor` invocations print.
struct Golden {
    /// stdout of `ib doctor`.
    doctor: &'static str,
    /// stdout of `ib doctor --inventory`.
    inventory: &'static str,
    /// stderr of `ib doctor` once the artifact named by [`Backend::removable`] is gone.
    refusal: &'static str,
}

#[derive(Clone, Copy, Debug)]
enum Backend {
    LlamaCpp,
    Vllm,
    NInfer,
    FreeToken,
    Strata,
    PolyStrata,
}

impl Backend {
    const ALL: [Self; 6] = [
        Self::LlamaCpp,
        Self::Vllm,
        Self::NInfer,
        Self::FreeToken,
        Self::Strata,
        Self::PolyStrata,
    ];

    /// The backend id and kind in the catalog.
    fn id(self) -> &'static str {
        match self {
            Self::LlamaCpp => "llama-cpp",
            Self::Vllm => "vllm",
            Self::NInfer => "ninfer",
            Self::FreeToken => "freetoken",
            Self::Strata => "strata",
            Self::PolyStrata => "polystrata",
        }
    }

    fn key(self) -> String {
        format!("{}-pin", self.id())
    }

    fn golden(self) -> Golden {
        match self {
            Self::LlamaCpp => LLAMA_CPP,
            Self::Vllm => VLLM,
            Self::NInfer => NINFER,
            Self::FreeToken => FREETOKEN,
            Self::Strata => STRATA,
            Self::PolyStrata => POLYSTRATA,
        }
    }

    /// The file or directory, under the root, whose removal `doctor` must refuse.
    fn removable(self, root: &Path) -> PathBuf {
        match self {
            Self::LlamaCpp => root.join("models/llama-cpp.gguf"),
            Self::Vllm => root.join("tls/vllm.key"),
            Self::NInfer => root.join("models/ninfer.ninfer"),
            Self::FreeToken => root.join("models/freetoken.ftw"),
            Self::Strata => root.join("runtime/pack/dense.bin"),
            Self::PolyStrata => root.join("tokenizer/merges.txt"),
        }
    }

    /// What this backend's model row and `[backends.*]` table hold beyond the shared fields.
    fn model_fields(self, root: &Path) -> ModelFields {
        let path = |relative: &str| root.join(relative).display().to_string();
        let runtime = format!("runtime_dir = {:?}\n", path("runtime"));
        match self {
            Self::LlamaCpp => ModelFields::new("llama-cpp.gguf", 4096, "[]"),
            Self::Vllm => ModelFields {
                file: "unused.gguf".into(),
                context: 4096,
                args: format!(
                    "[\"--ssl-keyfile\", {:?}, \"--ssl-certfile\", {:?}]",
                    path("tls/vllm.key"),
                    path("tls/vllm.crt")
                ),
                runtime_lines: String::new(),
                extra: "model_ref = \"example/model\"\n".into(),
            },
            Self::NInfer => ModelFields::new("ninfer.ninfer", 4096, "[]"),
            Self::FreeToken => ModelFields::new("freetoken.ftw", 262_144, "[]"),
            Self::Strata => ModelFields {
                file: "strata/model-00001-of-00002.gguf".into(),
                context: 262_144,
                args: format!(
                    "[\"--pack\", {:?}, \"--mtp\", {:?}]",
                    path("runtime/pack"),
                    path("runtime/mtp")
                ),
                runtime_lines: runtime,
                extra: String::new(),
            },
            Self::PolyStrata => ModelFields {
                file: "polystrata/model-00001-of-00003.gguf".into(),
                context: 131_072,
                args: format!("[\"--tokenizer\", {:?}, \"--no-draft\"]", path("tokenizer")),
                runtime_lines: runtime,
                extra: String::new(),
            },
        }
    }

    /// Creates every file the backend's artifact table requires.
    fn install(self, root: &Path) {
        let models = root.join("models");
        match self {
            Self::LlamaCpp => touch(&models.join("llama-cpp.gguf")),
            Self::Vllm => {
                fs::create_dir_all(&models).unwrap();
                touch(&root.join("tls/vllm.key"));
                touch(&root.join("tls/vllm.crt"));
            }
            Self::NInfer => touch(&models.join("ninfer.ninfer")),
            Self::FreeToken => fs::create_dir_all(models.join("freetoken.ftw")).unwrap(),
            Self::Strata => install_strata(root),
            Self::PolyStrata => install_polystrata(root),
        }
    }
}

/// What differs between the backends in a model row.
struct ModelFields {
    file: String,
    context: u32,
    args: String,
    /// Lines of the `[backends.*]` table after `program`.
    runtime_lines: String,
    /// Lines of the model row after `hint`.
    extra: String,
}

impl ModelFields {
    fn new(file: &str, context: u32, args: &str) -> Self {
        Self {
            file: file.into(),
            context,
            args: args.into(),
            runtime_lines: String::new(),
            extra: String::new(),
        }
    }
}

fn touch(path: &Path) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, b"fixture").unwrap();
}

fn make_executable(path: &Path) {
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

fn install_strata(root: &Path) {
    let runtime = root.join("runtime");
    for file in RUNTIME_FILES {
        touch(&runtime.join(file));
    }
    for file in [
        "engine/strata",
        "data/expert-profile.bin",
        "pack/index.txt",
        "pack/dense.bin",
        "pack/native_experts.txt",
        "pack/tokenizer/vocab.json",
        "pack/tokenizer/merges.txt",
        "pack/tokenizer/token_type.json",
        "pack/tokenizer/chat_template.jinja",
        "mtp/dense.txt",
        "mtp/dense.bin",
        "mtp/experts.bin",
        "mtp/draft_vocab.bin",
    ] {
        touch(&runtime.join(file));
    }
    make_executable(&runtime.join("engine/strata"));
    for shard in ["model-00001-of-00002.gguf", "model-00002-of-00002.gguf"] {
        touch(&root.join("models/strata").join(shard));
    }
}

fn install_polystrata(root: &Path) {
    let runtime = root.join("runtime");
    for file in RUNTIME_FILES {
        touch(&runtime.join(file));
    }
    touch(&runtime.join("engine-poly/strata-poly"));
    make_executable(&runtime.join("engine-poly/strata-poly"));
    for file in [
        "vocab.json",
        "merges.txt",
        "token_type.json",
        "chat_template.jinja",
    ] {
        touch(&root.join("tokenizer").join(file));
    }
    for shard in 1..=3 {
        touch(&root.join(format!("models/polystrata/model-0000{shard}-of-00003.gguf")));
    }
}

/// The settings and the `[backends.*]` table shared by every catalog of this test.
fn catalog_head(backend: Backend, root: &Path, runtime_lines: &str, key: &str) -> String {
    format!(
        r#"
[settings]
default_model = "{key}"
fallback_model = "{key}"
default_preset = "balanced"
default_port = 18081
model_dir = {models:?}

[backends.{id}]
kind = "{id}"
program = "/bin/true"
{runtime_lines}
[presets.balanced]
args = []
"#,
        models = root.join("models").display().to_string(),
        id = backend.id(),
    )
}

fn model_row(backend: Backend, key: &str, fields: &ModelFields) -> String {
    format!(
        r#"
[[models]]
key = "{key}"
file = "{file}"
alias = "{key}"
purpose = "test"
context = {context}
quant = "backend-defined"
kv = "backend-defined"
backend = "{id}"
backend_kind = "{id}"
backend_runtime = "{id}"
hint = "synthetic"
{extra}args = {args}
"#,
        file = fields.file,
        context = fields.context,
        id = backend.id(),
        extra = fields.extra,
        args = fields.args,
    )
}

/// A synthetic installation of one backend: a catalog and everything it names.
struct Install {
    dir: TempDir,
    config_path: PathBuf,
    backend: Backend,
}

impl Install {
    fn new(backend: Backend) -> Self {
        let dir = TempDir::new("doctor-text");
        backend.install(dir.path());
        let fields = backend.model_fields(dir.path());
        let key = backend.key();
        let text = format!(
            "{}{}",
            catalog_head(backend, dir.path(), &fields.runtime_lines, &key),
            model_row(backend, &key, &fields)
        );
        let config_path = dir.join("catalog.toml");
        fs::write(&config_path, text).unwrap();
        Self {
            dir,
            config_path,
            backend,
        }
    }

    /// The llama.cpp installation plus two worker-pool entries: one that keeps the rules and
    /// one that breaks two of them. Neither pool entry is the default or the fallback.
    fn with_pool_entries() -> Self {
        let backend = Backend::LlamaCpp;
        let install = Self::new(backend);
        let valid = ModelFields {
            extra: "preferred_roles = [\"swarm\"]\nprompt_cache = false\n".into(),
            ..ModelFields::new("pool-valid.gguf", 65_536, "[\"--parallel\", \"4\"]")
        };
        let invalid = ModelFields {
            extra: "preferred_roles = [\"swarm\"]\n".into(),
            ..ModelFields::new("pool-invalid.gguf", 65_536, "[\"--parallel\", \"1\"]")
        };
        let mut text = fs::read_to_string(&install.config_path).unwrap();
        text.push_str(&model_row(backend, "pool-valid", &valid));
        text.push_str(&model_row(backend, "pool-invalid", &invalid));
        fs::write(&install.config_path, text).unwrap();
        touch(&install.dir.join("models/pool-valid.gguf"));
        touch(&install.dir.join("models/pool-invalid.gguf"));
        install
    }

    fn remove_required_artifact(&self) {
        let path = self.backend.removable(self.dir.path());
        if path.is_dir() {
            fs::remove_dir_all(&path).unwrap();
        } else {
            fs::remove_file(&path).unwrap();
        }
    }

    fn doctor(&self, args: &[&str]) -> Output {
        run_doctor(&self.config_path, self.dir.path(), args)
    }

    fn stdout(&self, output: &Output) -> String {
        normalised(&output.stdout, self.dir.path())
    }

    fn stderr(&self, output: &Output) -> String {
        normalised(&output.stderr, self.dir.path())
    }
}

fn run_doctor(config_path: &Path, root: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_ib"))
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("INFERENCE_BRAIN_SOCKET", root.join("control.sock"))
        .env("INFERENCE_BRAIN_LOG_DIR", root.join("logs"))
        .arg("--config")
        .arg(config_path)
        .arg("doctor")
        .args(args)
        .output()
        .unwrap()
}

/// What the stream holds, with the temporary root replaced by [`ROOT`].
fn normalised(bytes: &[u8], root: &Path) -> String {
    String::from_utf8(bytes.to_vec())
        .unwrap()
        .replace(&root.display().to_string(), ROOT)
}

/// Compares the normalised text with its golden. The message carries the actual text, so a
/// changed golden can be read off a failure.
fn assert_text(actual: &str, golden: &str, what: &str) {
    assert_eq!(actual, golden, "{what}; actual text:\n{actual}");
}

#[test]
fn doctor_text_is_unchanged_for_every_backend() {
    for backend in Backend::ALL {
        let install = Install::new(backend);
        let golden = backend.golden();
        for (args, expected) in [
            (&[][..], golden.doctor),
            (&["--inventory"], golden.inventory),
        ] {
            let output = install.doctor(args);
            assert!(
                output.status.success(),
                "{backend:?} {args:?}: {}",
                install.stderr(&output)
            );
            assert_eq!(install.stderr(&output), "", "{backend:?} {args:?}");
            assert_text(
                &install.stdout(&output),
                expected,
                &format!("{backend:?} {args:?}"),
            );
        }
    }
}

#[test]
fn doctor_missing_artifact_text_is_unchanged_for_every_backend() {
    for backend in Backend::ALL {
        let install = Install::new(backend);
        install.remove_required_artifact();
        let output = install.doctor(&[]);
        assert_eq!(output.status.code(), Some(1), "{backend:?}");
        assert_text(
            &install.stderr(&output),
            backend.golden().refusal,
            &format!("{backend:?}"),
        );
        // The lines gathered before the failure are printed first, so a refused run still shows
        // the same inventory an informational run shows, and no verdict.
        let inventory = install.doctor(&["--inventory"]);
        assert!(inventory.status.success(), "{backend:?}");
        assert_eq!(
            install.stdout(&output),
            install.stdout(&inventory),
            "{backend:?}"
        );
    }
}

#[test]
fn doctor_worker_pool_lines_are_unchanged() {
    let install = Install::with_pool_entries();
    let inventory = install.doctor(&["--inventory"]);
    assert!(inventory.status.success(), "{}", install.stderr(&inventory));
    assert_text(
        &install.stdout(&inventory),
        POOL_INVENTORY,
        "the inventory with two pool entries",
    );
    // Only the broken pool entry fails the verdict, and it fails every run, not just the strict
    // one; the inventory it printed first is the same.
    let verdict = install.doctor(&[]);
    assert_eq!(verdict.status.code(), Some(1));
    assert_text(&install.stderr(&verdict), POOL_REFUSAL, "the pool verdict");
    assert_eq!(install.stdout(&verdict), install.stdout(&inventory));
}

const LLAMA_CPP: Golden = Golden {
    doctor: "\
CONFIG=<root>/catalog.toml
DEFAULT_MODEL=llama-cpp-pin
DEFAULT_PRESET=balanced
DEFAULT_PORT=18081
APPROVAL_MODEL=
APPROVAL_PRESET=balanced
APPROVAL_PORT=8091
MODEL_DIR=<root>/models
LOCAL_CONFIG=<root>/inference-brain.local.toml
LOCAL_CONFIG_STATUS=missing
BACKEND_RUNTIME id=llama-cpp kind=llama-cpp program=/bin/true executable=true
SOCKET=<root>/control.sock
LOG_DIR=<root>/logs
FALLBACK_MODEL=llama-cpp-pin
checks:
  model_dir_exists=true
  missing_projectors=0
  model llama-cpp-pin backend=llama-cpp runtime=llama-cpp backend_program=/bin/true backend_executable=true source=llama-cpp.gguf artifact_required=true artifact_kind=file artifact_available=true local_file=true local_directory=false
  model llama-cpp-pin request_telemetry=engine request_telemetry_source=llama-cpp-metrics
  required_launches_valid=true
",
    inventory: "\
CONFIG=<root>/catalog.toml
DEFAULT_MODEL=llama-cpp-pin
DEFAULT_PRESET=balanced
DEFAULT_PORT=18081
APPROVAL_MODEL=
APPROVAL_PRESET=balanced
APPROVAL_PORT=8091
MODEL_DIR=<root>/models
LOCAL_CONFIG=<root>/inference-brain.local.toml
LOCAL_CONFIG_STATUS=missing
BACKEND_RUNTIME id=llama-cpp kind=llama-cpp program=/bin/true executable=true
SOCKET=<root>/control.sock
LOG_DIR=<root>/logs
FALLBACK_MODEL=llama-cpp-pin
checks:
  model_dir_exists=true
  missing_projectors=0
  model llama-cpp-pin backend=llama-cpp runtime=llama-cpp backend_program=/bin/true backend_executable=true source=llama-cpp.gguf artifact_required=true artifact_kind=file artifact_available=true local_file=true local_directory=false
  model llama-cpp-pin request_telemetry=engine request_telemetry_source=llama-cpp-metrics
",
    refusal: "error: doctor validation failed: llama-cpp-pin: model `llama-cpp-pin` requires a model file: <root>/models/llama-cpp.gguf\n",
};

const VLLM: Golden = Golden {
    doctor: "\
CONFIG=<root>/catalog.toml
DEFAULT_MODEL=vllm-pin
DEFAULT_PRESET=balanced
DEFAULT_PORT=18081
APPROVAL_MODEL=
APPROVAL_PRESET=balanced
APPROVAL_PORT=8091
MODEL_DIR=<root>/models
LOCAL_CONFIG=<root>/inference-brain.local.toml
LOCAL_CONFIG_STATUS=missing
BACKEND_RUNTIME id=vllm kind=vllm program=/bin/true executable=true
SOCKET=<root>/control.sock
LOG_DIR=<root>/logs
FALLBACK_MODEL=vllm-pin
checks:
  model_dir_exists=true
  missing_projectors=0
  model vllm-pin backend=vllm runtime=vllm backend_program=/bin/true backend_executable=true source=example/model artifact_required=false artifact_kind=file artifact_available=true local_file=false local_directory=false
  model vllm-pin request_telemetry=gateway_only request_telemetry_reason=not_read request_telemetry_detail=\"Inference Brain does not read this engine's request figures yet; only the public port's own request counts exist.\"
  required_launches_valid=true
",
    inventory: "\
CONFIG=<root>/catalog.toml
DEFAULT_MODEL=vllm-pin
DEFAULT_PRESET=balanced
DEFAULT_PORT=18081
APPROVAL_MODEL=
APPROVAL_PRESET=balanced
APPROVAL_PORT=8091
MODEL_DIR=<root>/models
LOCAL_CONFIG=<root>/inference-brain.local.toml
LOCAL_CONFIG_STATUS=missing
BACKEND_RUNTIME id=vllm kind=vllm program=/bin/true executable=true
SOCKET=<root>/control.sock
LOG_DIR=<root>/logs
FALLBACK_MODEL=vllm-pin
checks:
  model_dir_exists=true
  missing_projectors=0
  model vllm-pin backend=vllm runtime=vllm backend_program=/bin/true backend_executable=true source=example/model artifact_required=false artifact_kind=file artifact_available=true local_file=false local_directory=false
  model vllm-pin request_telemetry=gateway_only request_telemetry_reason=not_read request_telemetry_detail=\"Inference Brain does not read this engine's request figures yet; only the public port's own request counts exist.\"
",
    refusal: "error: doctor validation failed: vllm-pin: model `vllm-pin` missing TLS key: <root>/tls/vllm.key\n",
};

const NINFER: Golden = Golden {
    doctor: "\
CONFIG=<root>/catalog.toml
DEFAULT_MODEL=ninfer-pin
DEFAULT_PRESET=balanced
DEFAULT_PORT=18081
APPROVAL_MODEL=
APPROVAL_PRESET=balanced
APPROVAL_PORT=8091
MODEL_DIR=<root>/models
LOCAL_CONFIG=<root>/inference-brain.local.toml
LOCAL_CONFIG_STATUS=missing
BACKEND_RUNTIME id=ninfer kind=ninfer program=/bin/true executable=true
SOCKET=<root>/control.sock
LOG_DIR=<root>/logs
FALLBACK_MODEL=ninfer-pin
checks:
  model_dir_exists=true
  missing_projectors=0
  model ninfer-pin backend=ninfer runtime=ninfer backend_program=/bin/true backend_executable=true source=ninfer.ninfer artifact_required=true artifact_kind=file artifact_available=true local_file=true local_directory=false
  model ninfer-pin request_telemetry=engine request_telemetry_source=ninfer-request-log
  required_launches_valid=true
",
    inventory: "\
CONFIG=<root>/catalog.toml
DEFAULT_MODEL=ninfer-pin
DEFAULT_PRESET=balanced
DEFAULT_PORT=18081
APPROVAL_MODEL=
APPROVAL_PRESET=balanced
APPROVAL_PORT=8091
MODEL_DIR=<root>/models
LOCAL_CONFIG=<root>/inference-brain.local.toml
LOCAL_CONFIG_STATUS=missing
BACKEND_RUNTIME id=ninfer kind=ninfer program=/bin/true executable=true
SOCKET=<root>/control.sock
LOG_DIR=<root>/logs
FALLBACK_MODEL=ninfer-pin
checks:
  model_dir_exists=true
  missing_projectors=0
  model ninfer-pin backend=ninfer runtime=ninfer backend_program=/bin/true backend_executable=true source=ninfer.ninfer artifact_required=true artifact_kind=file artifact_available=true local_file=true local_directory=false
  model ninfer-pin request_telemetry=engine request_telemetry_source=ninfer-request-log
",
    refusal: "error: doctor validation failed: ninfer-pin: model `ninfer-pin` requires a model file: <root>/models/ninfer.ninfer\n",
};

const FREETOKEN: Golden = Golden {
    doctor: "\
CONFIG=<root>/catalog.toml
DEFAULT_MODEL=freetoken-pin
DEFAULT_PRESET=balanced
DEFAULT_PORT=18081
APPROVAL_MODEL=
APPROVAL_PRESET=balanced
APPROVAL_PORT=8091
MODEL_DIR=<root>/models
LOCAL_CONFIG=<root>/inference-brain.local.toml
LOCAL_CONFIG_STATUS=missing
BACKEND_RUNTIME id=freetoken kind=freetoken program=/bin/true executable=true
SOCKET=<root>/control.sock
LOG_DIR=<root>/logs
FALLBACK_MODEL=freetoken-pin
checks:
  model_dir_exists=true
  missing_projectors=0
  model freetoken-pin backend=freetoken runtime=freetoken backend_program=/bin/true backend_executable=true source=freetoken.ftw artifact_required=true artifact_kind=directory artifact_available=true local_file=false local_directory=true
  model freetoken-pin request_telemetry=engine request_telemetry_source=freetoken-stats
  required_launches_valid=true
",
    inventory: "\
CONFIG=<root>/catalog.toml
DEFAULT_MODEL=freetoken-pin
DEFAULT_PRESET=balanced
DEFAULT_PORT=18081
APPROVAL_MODEL=
APPROVAL_PRESET=balanced
APPROVAL_PORT=8091
MODEL_DIR=<root>/models
LOCAL_CONFIG=<root>/inference-brain.local.toml
LOCAL_CONFIG_STATUS=missing
BACKEND_RUNTIME id=freetoken kind=freetoken program=/bin/true executable=true
SOCKET=<root>/control.sock
LOG_DIR=<root>/logs
FALLBACK_MODEL=freetoken-pin
checks:
  model_dir_exists=true
  missing_projectors=0
  model freetoken-pin backend=freetoken runtime=freetoken backend_program=/bin/true backend_executable=true source=freetoken.ftw artifact_required=true artifact_kind=directory artifact_available=true local_file=false local_directory=true
  model freetoken-pin request_telemetry=engine request_telemetry_source=freetoken-stats
",
    refusal: "error: doctor validation failed: freetoken-pin: model `freetoken-pin` requires a model directory: <root>/models/freetoken.ftw\n",
};

const STRATA: Golden = Golden {
    doctor: "\
CONFIG=<root>/catalog.toml
DEFAULT_MODEL=strata-pin
DEFAULT_PRESET=balanced
DEFAULT_PORT=18081
APPROVAL_MODEL=
APPROVAL_PRESET=balanced
APPROVAL_PORT=8091
MODEL_DIR=<root>/models
LOCAL_CONFIG=<root>/inference-brain.local.toml
LOCAL_CONFIG_STATUS=missing
BACKEND_RUNTIME id=strata kind=strata program=/bin/true executable=true
SOCKET=<root>/control.sock
LOG_DIR=<root>/logs
FALLBACK_MODEL=strata-pin
checks:
  model_dir_exists=true
  missing_projectors=0
  model strata-pin backend=strata runtime=strata backend_program=/bin/true backend_executable=true source=strata/model-00001-of-00002.gguf artifact_required=true artifact_kind=file artifact_available=true local_file=true local_directory=false
  model strata-pin request_telemetry=engine request_telemetry_source=strata-metrics
  required_launches_valid=true
",
    inventory: "\
CONFIG=<root>/catalog.toml
DEFAULT_MODEL=strata-pin
DEFAULT_PRESET=balanced
DEFAULT_PORT=18081
APPROVAL_MODEL=
APPROVAL_PRESET=balanced
APPROVAL_PORT=8091
MODEL_DIR=<root>/models
LOCAL_CONFIG=<root>/inference-brain.local.toml
LOCAL_CONFIG_STATUS=missing
BACKEND_RUNTIME id=strata kind=strata program=/bin/true executable=true
SOCKET=<root>/control.sock
LOG_DIR=<root>/logs
FALLBACK_MODEL=strata-pin
checks:
  model_dir_exists=true
  missing_projectors=0
  model strata-pin backend=strata runtime=strata backend_program=/bin/true backend_executable=true source=strata/model-00001-of-00002.gguf artifact_required=true artifact_kind=file artifact_available=true local_file=true local_directory=false
  model strata-pin request_telemetry=engine request_telemetry_source=strata-metrics
",
    refusal: "error: doctor validation failed: strata-pin: model `strata-pin` missing Strata pack member: <root>/runtime/pack/dense.bin\n",
};

const POLYSTRATA: Golden = Golden {
    doctor: "\
CONFIG=<root>/catalog.toml
DEFAULT_MODEL=polystrata-pin
DEFAULT_PRESET=balanced
DEFAULT_PORT=18081
APPROVAL_MODEL=
APPROVAL_PRESET=balanced
APPROVAL_PORT=8091
MODEL_DIR=<root>/models
LOCAL_CONFIG=<root>/inference-brain.local.toml
LOCAL_CONFIG_STATUS=missing
BACKEND_RUNTIME id=polystrata kind=polystrata program=/bin/true executable=true
SOCKET=<root>/control.sock
LOG_DIR=<root>/logs
FALLBACK_MODEL=polystrata-pin
checks:
  model_dir_exists=true
  missing_projectors=0
  model polystrata-pin backend=polystrata runtime=polystrata backend_program=/bin/true backend_executable=true source=polystrata/model-00001-of-00003.gguf artifact_required=true artifact_kind=file artifact_available=true local_file=true local_directory=false
  model polystrata-pin request_telemetry=engine request_telemetry_source=strata-metrics
  required_launches_valid=true
",
    inventory: "\
CONFIG=<root>/catalog.toml
DEFAULT_MODEL=polystrata-pin
DEFAULT_PRESET=balanced
DEFAULT_PORT=18081
APPROVAL_MODEL=
APPROVAL_PRESET=balanced
APPROVAL_PORT=8091
MODEL_DIR=<root>/models
LOCAL_CONFIG=<root>/inference-brain.local.toml
LOCAL_CONFIG_STATUS=missing
BACKEND_RUNTIME id=polystrata kind=polystrata program=/bin/true executable=true
SOCKET=<root>/control.sock
LOG_DIR=<root>/logs
FALLBACK_MODEL=polystrata-pin
checks:
  model_dir_exists=true
  missing_projectors=0
  model polystrata-pin backend=polystrata runtime=polystrata backend_program=/bin/true backend_executable=true source=polystrata/model-00001-of-00003.gguf artifact_required=true artifact_kind=file artifact_available=true local_file=true local_directory=false
  model polystrata-pin request_telemetry=engine request_telemetry_source=strata-metrics
",
    refusal: "error: doctor validation failed: polystrata-pin: model `polystrata-pin` missing PolyStrata tokenizer member: <root>/tokenizer/merges.txt. Write the folder out of the GGUF with the engine's `tools/strata_tokenizer.py --gguf <model> --out <folder>`, and name `<folder>/tokenizer`\n",
};

const POOL_INVENTORY: &str = "\
CONFIG=<root>/catalog.toml
DEFAULT_MODEL=llama-cpp-pin
DEFAULT_PRESET=balanced
DEFAULT_PORT=18081
APPROVAL_MODEL=
APPROVAL_PRESET=balanced
APPROVAL_PORT=8091
MODEL_DIR=<root>/models
LOCAL_CONFIG=<root>/inference-brain.local.toml
LOCAL_CONFIG_STATUS=missing
BACKEND_RUNTIME id=llama-cpp kind=llama-cpp program=/bin/true executable=true
SOCKET=<root>/control.sock
LOG_DIR=<root>/logs
FALLBACK_MODEL=llama-cpp-pin
checks:
  model_dir_exists=true
  missing_projectors=0
  model llama-cpp-pin backend=llama-cpp runtime=llama-cpp backend_program=/bin/true backend_executable=true source=llama-cpp.gguf artifact_required=true artifact_kind=file artifact_available=true local_file=true local_directory=false
  model llama-cpp-pin request_telemetry=engine request_telemetry_source=llama-cpp-metrics
  model pool-valid backend=llama-cpp runtime=llama-cpp backend_program=/bin/true backend_executable=true source=pool-valid.gguf artifact_required=true artifact_kind=file artifact_available=true local_file=true local_directory=false
  model pool-valid request_telemetry=engine request_telemetry_source=llama-cpp-metrics
  model pool-valid worker_pool parallel_slots=4 slot_context=16384 context=65536 worker_pool_rules_valid=true
  model pool-invalid backend=llama-cpp runtime=llama-cpp backend_program=/bin/true backend_executable=true source=pool-invalid.gguf artifact_required=true artifact_kind=file artifact_available=true local_file=true local_directory=false
  model pool-invalid request_telemetry=engine request_telemetry_source=llama-cpp-metrics
  model pool-invalid worker_pool parallel_slots=1 slot_context=65536 context=65536 worker_pool_rules_valid=false worker_pool_problems=\"parallel_slots is 1; a worker pool entry needs at least 2, prompt_cache must be false\"
";

const POOL_REFUSAL: &str = "error: doctor validation failed: pool-invalid: worker pool entry: parallel_slots is 1; a worker pool entry needs at least 2, prompt_cache must be false\n";
