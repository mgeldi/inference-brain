//! The artifact arguments of each backend: which options of a launch name files or directories the
//! server needs, and the check that they are there.
//!
//! `ArtifactArguments` is declared once per kind (`LLAMA_CPP`, `VLLM`, `NINFER`, `FREETOKEN`,
//! `STRATA`, `POLYSTRATA`): the options or the position that name the model, and the `additional`
//! options as `ArtifactOption`s (projector, draft model, LoRA, TLS files, runtime directory, ...).
//! An option says whether it needs a file, a directory or may be a remote id, whether it may
//! repeat, which members a directory must hold and whether the file must be executable.
//!
//! `ArtifactArguments::validate` reads the final arguments of a launch (of a singular option the
//! last value counts) and returns an `ArtifactError` that names the model key and the missing part;
//! `launcher::validate_launch` is its caller. `artifact_files` expands a split GGUF
//! (`name-00001-of-00004.gguf`) to all its shards, and launch validation and `model_profile` share
//! it so they cannot disagree about which files make up a model.

use super::capabilities::ArtifactPolicy;
use std::path::{Path, PathBuf};

/// Why the artifact arguments of a launch are not usable. `key` is the model's catalog key.
#[derive(Debug, thiserror::Error)]
pub enum ArtifactError {
    /// An artifact option was given without a value.
    #[error("artifact option `{name}` requires a value")]
    OptionNeedsValue { name: String },
    #[error("model `{key}` launch has no model artifact")]
    NoModelArtifact { key: String },
    /// The model file or directory (`kind` says which) is missing.
    #[error("model `{key}` requires a model {kind}: {path}")]
    ModelMissing {
        key: String,
        kind: &'static str,
        path: String,
    },
    #[error("model `{key}` missing {label}: {path}")]
    Missing {
        key: String,
        label: &'static str,
        path: String,
    },
    #[error("model `{key}` {label} is not executable: {path}")]
    NotExecutable {
        key: String,
        label: &'static str,
        path: String,
    },
    /// A directory artifact lacks one of the files that make it usable.
    #[error("model `{key}` missing {label} member: {}{hint}", .member.display())]
    MissingMember {
        key: String,
        label: &'static str,
        member: PathBuf,
        /// What makes the folder, as a sentence that starts with `. `; empty where nothing does.
        hint: &'static str,
    },
    #[error("model `{key}` cannot read Strata HTTP server {}: {source}", .server.display())]
    ReadStrataServer {
        key: String,
        server: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("model `{key}` missing Strata runtime member: {}", .member.display())]
    MissingStrataMember { key: String, member: PathBuf },
}

impl ArtifactError {
    /// The reason as one stable word (PL1), for a front end that words the kind and not the
    /// sentence: `no_model_artifact`, `model_file_missing`, `model_directory_missing`,
    /// `artifact_missing`, `artifact_not_executable`, `member_missing`, and `other` for what is
    /// left. The code names what the sentence names **without** a word of its own: `Missing`,
    /// `NotExecutable` and `MissingMember` state a label the library took from the engine's
    /// declaration, so a window has no words for those and shows its lead with the sentence.
    pub(crate) fn code(&self) -> &'static str {
        match self {
            Self::NoModelArtifact { .. } => "no_model_artifact",
            Self::ModelMissing { kind, .. } => match *kind {
                "directory" => "model_directory_missing",
                _ => "model_file_missing",
            },
            Self::Missing { .. } => "artifact_missing",
            Self::NotExecutable { .. } => "artifact_not_executable",
            Self::MissingMember { .. } | Self::MissingStrataMember { .. } => "member_missing",
            Self::OptionNeedsValue { .. } | Self::ReadStrataServer { .. } => "other",
        }
    }

    /// The file the sentence names, when it names one.
    pub(crate) fn path(&self) -> Option<String> {
        match self {
            Self::ModelMissing { path, .. }
            | Self::Missing { path, .. }
            | Self::NotExecutable { path, .. } => Some(path.clone()),
            Self::MissingMember { member, .. } | Self::MissingStrataMember { member, .. } => {
                Some(member.display().to_string())
            }
            Self::ReadStrataServer { server, .. } => Some(server.display().to_string()),
            Self::OptionNeedsValue { .. } | Self::NoModelArtifact { .. } => None,
        }
    }
}

/// Describes the arguments that consume startup artifacts. Repeated adapter
/// options accumulate; singular options use the final value passed to the backend.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ArtifactOption {
    pub names: &'static [&'static str],
    pub label: &'static str,
    pub policy: ArtifactPolicy,
    pub repeated: bool,
    /// Files that make a required directory usable, rather than merely present.
    pub required_members: &'static [&'static str],
    /// What to say beside a missing member: how the folder is made (empty when not known).
    pub members_hint: &'static str,
    pub executable: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ArtifactArguments {
    pub model_options: &'static [&'static str],
    pub model_position: Option<usize>,
    pub additional: &'static [ArtifactOption],
}

const fn file(names: &'static [&'static str], label: &'static str) -> ArtifactOption {
    ArtifactOption {
        names,
        label,
        policy: ArtifactPolicy::RequiredFile,
        repeated: false,
        required_members: &[],
        members_hint: "",
        executable: false,
    }
}

pub(crate) const LLAMA_CPP: ArtifactArguments = ArtifactArguments {
    model_options: &["-m", "--model"],
    model_position: None,
    additional: &[
        file(&["-mm", "--mmproj"], "mmproj"),
        file(&["-md", "--model-draft"], "draft model"),
        file(&["--model-vocoder"], "vocoder model"),
        file(&["--chat-template-file"], "chat template"),
        file(&["--grammar-file"], "grammar"),
        file(&["--ssl-key-file"], "TLS key"),
        file(&["--ssl-cert-file"], "TLS certificate"),
        ArtifactOption {
            repeated: true,
            ..file(&["--lora", "--lora-scaled"], "LoRA adapter")
        },
        ArtifactOption {
            repeated: true,
            ..file(
                &["--control-vector", "--control-vector-scaled"],
                "control vector",
            )
        },
    ],
};
pub(crate) const VLLM: ArtifactArguments = ArtifactArguments {
    model_options: &["--model"],
    model_position: Some(1), // `vllm serve MODEL ...`
    additional: &[
        ArtifactOption {
            policy: ArtifactPolicy::RemoteOrFile,
            ..file(&["--tokenizer"], "tokenizer")
        },
        file(&["--ssl-keyfile"], "TLS key"),
        file(&["--ssl-certfile"], "TLS certificate"),
        file(&["--ssl-ca-certs"], "TLS CA certificates"),
    ],
};
pub(crate) const NINFER: ArtifactArguments = ArtifactArguments {
    model_options: &[],
    model_position: Some(0),
    additional: &[],
};
pub(crate) const FREETOKEN: ArtifactArguments = ArtifactArguments {
    model_options: &["--model", "--model-path"],
    model_position: None,
    additional: &[],
};

pub(crate) const STRATA_PACK_FILES: &[&str] = &["index.txt", "dense.bin", "native_experts.txt"];
pub(crate) const STRATA_PACKED_EXPERTS: &str = "experts.bin";
/// The tokenizer folder `tools/strata_tokenizer.py --gguf` writes out of a GGUF, for Strata and for
/// PolyStrata alike: the server loads `vocab.json`, `merges.txt` and `token_type.json`, and the
/// model's own `chat_template.jinja` (its fallback is a Qwen template, wrong for other families).
/// A tokenizer folder of a hub repository has no `token_type.json` and does not start the engine.
pub(crate) const STRATA_TOKENIZER_FILES: &[&str] = &[
    "vocab.json",
    "merges.txt",
    "token_type.json",
    "chat_template.jinja",
];
/// What a missing member of that folder is answered with: the tool that writes the whole folder.
const STRATA_TOKENIZER_HINT: &str = ". Write the folder out of the GGUF with the engine's `tools/strata_tokenizer.py --gguf <model> --out <folder>`, and name `<folder>/tokenizer`";
pub(crate) const STRATA_MTP_FILES: &[&str] =
    &["dense.txt", "dense.bin", "experts.bin", "draft_vocab.bin"];

// Reviewed source-server dependencies shared by 0.1.45 and 0.2.0-beta.
// Include deferred startup/request imports (SAVE, telemetry and replicas), not
// just server.py's top-level imports. Python package availability is separately
// checked when importing the server under the configured interpreter.
pub(crate) const STRATA_RUNTIME_FILES: &[&str] = &[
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

const STRATA_BETA_RUNTIME_FILES: &[&str] = &[
    "serve/launch_identity.py",
    "serve/lifeline.py",
    "serve/loader_diag.py",
    "serve/owner_guard.py",
    "serve/ready.py",
    "strata_control/acquisition.py",
    "strata_control/engine_component.py",
    "strata_control/offline.py",
    "strata_control/paths.py",
    "strata_control/private_files.py",
    "strata_control/procs.py",
    "strata_control/targets.py",
    "strata_control/vision_reader.py",
    "strata_cli/client.py",
];

const fn directory(
    names: &'static [&'static str],
    label: &'static str,
    members: &'static [&'static str],
) -> ArtifactOption {
    ArtifactOption {
        names,
        label,
        policy: ArtifactPolicy::RequiredDirectory,
        repeated: false,
        required_members: members,
        members_hint: "",
        executable: false,
    }
}

pub(crate) const STRATA: ArtifactArguments = ArtifactArguments {
    model_options: &["--model"],
    model_position: None,
    additional: &[
        directory(&["--runtime-dir"], "Strata runtime", STRATA_RUNTIME_FILES),
        file(&["--server-script"], "Strata HTTP server"),
        ArtifactOption {
            executable: true,
            ..file(&["--engine-exe"], "Strata engine")
        },
        file(&["--expert-profile"], "Strata expert profile"),
        ArtifactOption {
            executable: true,
            ..file(&["--vision-exe"], "Strata vision encoder")
        },
        file(&["--mmproj"], "vision projector"),
        file(&["--ple-file", "--ple-gguf"], "Strata n-gram table"),
        file(&["--qwen4-mtp"], "Qwen4 draft layer"),
        file(&["--qwen4-trunk"], "Qwen4 prepared GGUF trunk"),
        file(&["--embd-file"], "Strata token embedding"),
        file(&["--ple-shard"], "Strata n-gram GGUF shard"),
        directory(&["--pack"], "Strata pack", STRATA_PACK_FILES),
        ArtifactOption {
            members_hint: STRATA_TOKENIZER_HINT,
            ..directory(&["--tokenizer"], "Strata tokenizer", STRATA_TOKENIZER_FILES)
        },
        directory(&["--mtp"], "Strata MTP", STRATA_MTP_FILES),
    ],
};

// PolyStrata ships the same server as Strata; its engine is `engine-poly/strata-poly` and its
// tokenizer is written out of the GGUF by the same `tools/strata_tokenizer.py`, so the folder has
// the same members.
pub(crate) const POLYSTRATA: ArtifactArguments = ArtifactArguments {
    model_options: &["--model"],
    model_position: None,
    additional: &[
        directory(
            &["--runtime-dir"],
            "PolyStrata runtime",
            STRATA_RUNTIME_FILES,
        ),
        file(&["--server-script"], "PolyStrata HTTP server"),
        ArtifactOption {
            executable: true,
            ..file(&["--engine-exe"], "PolyStrata engine")
        },
        file(&["--expert-profile-seed"], "PolyStrata expert profile seed"),
        file(&["--draft-model"], "PolyStrata draft block"),
        ArtifactOption {
            members_hint: STRATA_TOKENIZER_HINT,
            ..directory(
                &["--tokenizer"],
                "PolyStrata tokenizer",
                STRATA_TOKENIZER_FILES,
            )
        },
    ],
};

impl ArtifactArguments {
    pub fn validate(
        self,
        args: &[String],
        policy: ArtifactPolicy,
        key: &str,
    ) -> Result<(), ArtifactError> {
        self.validate_model(args, policy, key)?;
        for option in self.additional {
            option.validate(args, key)?;
        }
        Ok(())
    }

    /// The artifact `args` name as the model: the last value of a model option, else the argument
    /// at the model position (`NInfer` takes its model as the first argument, `vllm serve MODEL`
    /// as the second). `None` when they name none; an option without a value is an error, as it is
    /// to [`Self::validate`].
    pub(crate) fn model_artifact(self, args: &[String]) -> Result<Option<&str>, ArtifactError> {
        let model_values = values(args, self.model_options)?;
        Ok(model_values.last().copied().or_else(|| {
            self.model_position
                .and_then(|index| args.get(index).map(String::as_str))
        }))
    }

    fn validate_model(
        self,
        args: &[String],
        policy: ArtifactPolicy,
        key: &str,
    ) -> Result<(), ArtifactError> {
        let model = self
            .model_artifact(args)?
            .ok_or_else(|| ArtifactError::NoModelArtifact {
                key: key.to_owned(),
            })?;
        match missing_artifact(model, policy) {
            Some(path) => Err(ArtifactError::ModelMissing {
                key: key.to_owned(),
                kind: policy.kind_for(Path::new(model)),
                path,
            }),
            None => Ok(()),
        }
    }
}

impl ArtifactOption {
    /// Checks every value the launch passes for this option; a singular option checks only
    /// the last one.
    fn validate(&self, args: &[String], key: &str) -> Result<(), ArtifactError> {
        let mut paths = values(args, self.names)?;
        if !self.repeated && paths.len() > 1 {
            paths.drain(..paths.len() - 1);
        }
        for path in paths {
            self.validate_path(path, key)?;
        }
        Ok(())
    }

    fn validate_path(&self, path: &str, key: &str) -> Result<(), ArtifactError> {
        if let Some(missing) = missing_artifact(path, self.policy) {
            return Err(ArtifactError::Missing {
                key: key.to_owned(),
                label: self.label,
                path: missing,
            });
        }
        if self.executable && !crate::platform::exec::is_executable_file(Path::new(path)) {
            return Err(ArtifactError::NotExecutable {
                key: key.to_owned(),
                label: self.label,
                path: path.to_owned(),
            });
        }
        self.validate_members(path, key)?;
        if self.names.contains(&"--runtime-dir") {
            validate_strata_runtime_variant(Path::new(path), key)?;
        }
        Ok(())
    }

    pub(crate) fn validate_members(&self, path: &str, key: &str) -> Result<(), ArtifactError> {
        let root = Path::new(path);
        for member in self.required_members {
            let packed_experts =
                *member == "native_experts.txt" && root.join(STRATA_PACKED_EXPERTS).is_file();
            let member = root.join(member);
            if !packed_experts && !member.is_file() {
                return Err(ArtifactError::MissingMember {
                    key: key.to_owned(),
                    label: self.label,
                    member,
                    hint: self.members_hint,
                });
            }
        }
        Ok(())
    }
}

fn validate_strata_runtime_variant(root: &Path, key: &str) -> Result<(), ArtifactError> {
    let server = root.join("serve/server.py");
    let source =
        std::fs::read_to_string(&server).map_err(|source| ArtifactError::ReadStrataServer {
            key: key.to_owned(),
            server,
            source,
        })?;
    // Inspect the server, not leftover beta files or the native engine's version:
    // beta's bundled engine has a distinct 0.1.45.3 version. A source rollback
    // must not require modules that its old server never imports.
    if source.contains("from strata_control import engine_component") {
        for member in STRATA_BETA_RUNTIME_FILES {
            let path = root.join(member);
            if !path.is_file() {
                return Err(ArtifactError::MissingStrataMember {
                    key: key.to_owned(),
                    member: path,
                });
            }
        }
    }
    Ok(())
}

fn values<'a>(args: &'a [String], options: &[&str]) -> Result<Vec<&'a str>, ArtifactError> {
    let mut values = Vec::new();
    let mut index = 0;
    while index < args.len() {
        let argument = &args[index];
        let (name, inline) = argument
            .split_once('=')
            .map_or((argument.as_str(), None), |(name, value)| {
                (name, Some(value))
            });
        if options.contains(&name) {
            let value = match inline {
                Some(value) => value,
                None => {
                    index += 1;
                    args.get(index).map(String::as_str).unwrap_or("")
                }
            };
            if value.is_empty() || value.starts_with('-') {
                return Err(ArtifactError::OptionNeedsValue {
                    name: name.to_owned(),
                });
            }
            values.push(value);
        }
        index += 1;
    }
    Ok(values)
}

/// The path to report when the artifact `value` is not available under `policy`.
fn missing_artifact(value: &str, policy: ArtifactPolicy) -> Option<String> {
    let path = Path::new(value);
    if policy == ArtifactPolicy::RemoteOrFile && !is_local_reference(value) {
        return None;
    }
    if policy == ArtifactPolicy::RequiredFile
        || (policy == ArtifactPolicy::DirectoryOrGguf
            && !path.is_dir()
            && path.extension().is_some_and(|ext| ext == "gguf"))
    {
        // A split GGUF is usable only when every sibling shard is installed.
        artifact_files(path)
            .into_iter()
            .find(|artifact| !artifact.is_file())
            .map(|artifact| artifact.display().to_string())
    } else if policy.artifact_available(Some(value), path) {
        None
    } else {
        Some(value.to_owned())
    }
}

pub(super) fn is_local_reference(value: &str) -> bool {
    Path::new(value).is_absolute()
        || value.starts_with('.')
        || value.starts_with('~')
        || Path::new(value).exists()
}

/// Paths required for an artifact, whether it is present or missing. Shared by
/// launch validation and compatibility fingerprints so split GGUF handling
/// cannot disagree between preflight, history and prompt-cache restoration.
pub(crate) fn artifact_files(path: &Path) -> Vec<PathBuf> {
    let Some((prefix, total)) = path
        .file_name()
        .and_then(|name| name.to_str())
        .and_then(|name| {
            let stem = name.strip_suffix(".gguf")?;
            let (first, total) = stem.rsplit_once("-of-")?;
            let (prefix, index) = first.rsplit_once('-')?;
            if index.len() != 5
                || total.len() != 5
                || !index.bytes().all(|byte| byte.is_ascii_digit())
                || !total.bytes().all(|byte| byte.is_ascii_digit())
            {
                return None;
            }
            let index = index.parse::<u32>().ok()?;
            let total = total.parse::<u32>().ok()?;
            (total > 0 && index > 0 && index <= total).then_some((prefix, total))
        })
    else {
        return vec![path.to_path_buf()];
    };
    (1..=total)
        .map(|index| path.with_file_name(format!("{prefix}-{index:05}-of-{total:05}.gguf")))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::TempDir;

    fn key() -> String {
        "m".to_owned()
    }

    #[test]
    fn strata_accepts_an_expert_pack_and_checks_an_explicit_ple_shard() {
        let tmp = TempDir::new("strata-artifacts");
        tmp.write("index.txt", "fixture");
        tmp.write("dense.bin", "fixture");
        let pack = directory(&["--pack"], "Strata pack", STRATA_PACK_FILES);
        let root = tmp.join(".");
        let root = root.to_str().unwrap();
        assert!(matches!(
            pack.validate_path(root, "m"),
            Err(ArtifactError::MissingMember { .. })
        ));
        tmp.write(STRATA_PACKED_EXPERTS, "fixture");
        pack.validate_path(root, "m").unwrap();

        let shard = tmp.join("ple.gguf");
        let args = ["--ple-shard".to_owned(), shard.display().to_string()];
        let option = STRATA
            .additional
            .iter()
            .find(|option| option.names == ["--ple-shard"])
            .unwrap();
        assert!(matches!(
            option.validate(&args, "m"),
            Err(ArtifactError::Missing { .. })
        ));
        tmp.write("ple.gguf", "fixture");
        option.validate(&args, "m").unwrap();
    }

    #[test]
    fn a_polystrata_tokenizer_needs_the_token_types_the_engine_loads() {
        let tmp = TempDir::new("polystrata-tokenizer");
        // A hub repository's tokenizer with the chat template beside it: the engine stops at once
        // on the missing `token_type.json`, so the launch is refused before it.
        for name in ["vocab.json", "merges.txt", "chat_template.jinja"] {
            tmp.write(name, "fixture");
        }
        let tokenizer = POLYSTRATA
            .additional
            .iter()
            .find(|option| option.names == ["--tokenizer"])
            .unwrap();
        let root = tmp.join(".");
        let root = root.to_str().unwrap();
        assert!(matches!(
            tokenizer.validate_path(root, "m"),
            Err(ArtifactError::MissingMember { member, .. }) if member.ends_with("token_type.json")
        ));
        let refused = tokenizer.validate_path(root, "m").unwrap_err().to_string();
        assert!(
            refused.contains("tools/strata_tokenizer.py --gguf"),
            "{refused}"
        );
        // What `tools/strata_tokenizer.py --gguf` writes.
        tmp.write("token_type.json", "fixture");
        tokenizer.validate_path(root, "m").unwrap();
    }

    #[test]
    fn error_text_is_unchanged() {
        let io = || std::io::Error::other("denied");
        let cases = [
            (
                ArtifactError::OptionNeedsValue {
                    name: "--model".to_owned(),
                },
                "artifact option `--model` requires a value",
            ),
            (
                ArtifactError::NoModelArtifact { key: key() },
                "model `m` launch has no model artifact",
            ),
            (
                ArtifactError::ModelMissing {
                    key: key(),
                    kind: "file",
                    path: "/x.gguf".to_owned(),
                },
                "model `m` requires a model file: /x.gguf",
            ),
            (
                ArtifactError::Missing {
                    key: key(),
                    label: "mmproj",
                    path: "/p.gguf".to_owned(),
                },
                "model `m` missing mmproj: /p.gguf",
            ),
            (
                ArtifactError::NotExecutable {
                    key: key(),
                    label: "engine",
                    path: "/e".to_owned(),
                },
                "model `m` engine is not executable: /e",
            ),
            (
                ArtifactError::MissingMember {
                    key: key(),
                    label: "pack",
                    member: PathBuf::from("/pack/tokenizer"),
                    hint: "",
                },
                "model `m` missing pack member: /pack/tokenizer",
            ),
            (
                ArtifactError::ReadStrataServer {
                    key: key(),
                    server: PathBuf::from("/r/serve/server.py"),
                    source: io(),
                },
                "model `m` cannot read Strata HTTP server /r/serve/server.py: denied",
            ),
            (
                ArtifactError::MissingStrataMember {
                    key: key(),
                    member: PathBuf::from("/r/engine"),
                },
                "model `m` missing Strata runtime member: /r/engine",
            ),
        ];
        for (error, text) in cases {
            assert_eq!(error.to_string(), text);
        }
    }

    #[test]
    fn an_io_failure_keeps_its_cause() {
        let error = ArtifactError::ReadStrataServer {
            key: key(),
            server: PathBuf::from("/r"),
            source: std::io::Error::other("denied"),
        };

        assert!(std::error::Error::source(&error).is_some());
    }
}
