//! Optimistic configuration edits: prepare and validate a candidate, compare the original
//! version immediately before atomic publication. The edit of the catalog text itself is
//! `document`: it replaces one value, or the two engine keys of one row, and leaves every other
//! byte of the file as it was.

use crate::config::{Config, ConfigError};
use crate::host_config::ParsedCatalog;
use crate::platform::fs::{Mode, was_published, write_atomic_guarded, write_new_guarded};
use std::fs::{self, Metadata};
use std::io::Write;
#[cfg(unix)]
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

mod archive;
#[cfg(test)]
mod archive_tests;
mod document;
pub(crate) use archive::{ArchiveWrite, SourceWrite, clear_archive, set_archive};
use document::replace_context;
pub(crate) use document::replace_engine;

pub(crate) struct PreparedConfigEdit {
    /// The catalog as the daemon addresses it. `Config::load` resolves relative
    /// paths and the automatic overlay against this path's directory.
    path: PathBuf,
    /// The regular file behind any symlink chain: what is read, compared and
    /// atomically replaced.
    target: PathBuf,
    output: String,
    original: String,
    version: FileVersion,
    #[cfg(unix)]
    permissions: fs::Permissions,
}

#[derive(PartialEq, Eq)]
struct FileVersion {
    device: u64,
    inode: u64,
    size: u64,
    modified: (i64, i64),
    changed: (i64, i64),
}

impl FileVersion {
    #[cfg(unix)]
    fn of(_path: &Path, metadata: &Metadata) -> std::io::Result<Self> {
        Ok(Self {
            device: metadata.dev(),
            inode: metadata.ino(),
            size: metadata.len(),
            modified: (metadata.mtime(), metadata.mtime_nsec()),
            changed: (metadata.ctime(), metadata.ctime_nsec()),
        })
    }
}

/// Why an edit could not be prepared, validated or published.
#[derive(Debug, thiserror::Error)]
pub(crate) enum ConfigEditError {
    #[error("inspect {}: {source}", .path.display())]
    Inspect {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("configuration editing requires a regular file")]
    NotRegularFile,
    /// The version of the catalog file could not be read; the text is the operating system's.
    #[error(transparent)]
    Version(std::io::Error),
    #[error("read {}: {source}", .path.display())]
    Read {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("recommended context must be positive")]
    ZeroContext,
    /// A typed write into a file without `schema`. Today only a profile in such a file reaches
    /// it, which the catalog reader refuses as well; `ib profile set` makes it a common answer.
    #[error("the catalog {} is schema v1; run `ib migrate`", .path.display())]
    NeedsMigration { path: PathBuf },
    #[error("model {model} has neither a `context` key nor `profile.context_per_slot` to edit")]
    NoContextToEdit { model: String },
    #[error("model {model}: `{key}` is not a whole number")]
    NotAWholeNumber { model: String, key: &'static str },
    #[error("model {model}: `slots` must be at least 1")]
    ZeroSlots { model: String },
    #[error("recommended context {context} is below the {slots} slots of model {model}")]
    ContextBelowSlots {
        model: String,
        context: u64,
        slots: u64,
    },
    #[error("recommended context does not fit a context length")]
    ContextTooLarge,
    #[error("{} already exists; it is never overwritten", .path.display())]
    AlreadyExists { path: PathBuf },
    #[error(
        "model {model} is also defined in the user catalog, which wins over the catalog being edited; nothing was changed"
    )]
    RowShadowed { model: String },
    #[error("parse context edit: {0}")]
    ParseContext(#[source] Box<toml_edit::TomlError>),
    #[error("parse engine edit: {0}")]
    ParseEngine(#[source] Box<toml_edit::TomlError>),
    #[error("parse archive edit: {0}")]
    ArchiveEdit(#[source] Box<toml_edit::TomlError>),
    /// The engine of a row must be inserted (the row does not state the key), and inserting a key
    /// renders the document: a file the render does not reproduce (mixed line endings) is refused
    /// and nothing is written.
    #[error(
        "the catalog file is not one this edit can rewrite (its layout is not reproducible); nothing was changed"
    )]
    RenderNotReproducible,
    #[error("model {model} must occur exactly once in the catalog")]
    ModelNotUnique { model: String },
    #[error("configuration path has no filename")]
    NoFileName,
    #[error("stage validation copy {}: {source}", .path.display())]
    StageValidation {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("stage validation copy: {0}")]
    WriteValidation(#[source] std::io::Error),
    /// The candidate does not load as a catalog.
    #[error(transparent)]
    Config(#[from] ConfigError),
    #[error("configuration changed before publication: {0}")]
    ChangedBeforePublication(#[source] std::io::Error),
    #[error("configuration changed during edit; retry against the latest catalog")]
    ChangedDuringEdit,
    #[cfg(unix)]
    #[error("stage permissions: {0}")]
    StagePermissions(#[source] std::io::Error),
    /// The rename happened; only the directory synchronization after it failed.
    #[error("configuration was applied but directory synchronization failed: {0}")]
    SyncAfterPublish(#[source] std::io::Error),
    #[error("publish config: {0}")]
    Publish(#[source] std::io::Error),
}

impl ConfigEditError {
    /// Whether the catalog on disk is already the edited one.
    pub(crate) fn published(&self) -> bool {
        matches!(self, Self::SyncAfterPublish(_))
    }
}

impl PreparedConfigEdit {
    /// An edit of the catalog at `path` that changes nothing yet: what the edit starts from. A
    /// symlinked catalog (`--config` pointing into a checkout, say) is edited through its target:
    /// the link chain is resolved once here, and the regular-file check, baseline, conflict
    /// detection and atomic rename all run against the target in the target's directory, so the
    /// link survives.
    pub(crate) fn read(path: &Path) -> Result<Self, ConfigEditError> {
        let target = fs::canonicalize(path).map_err(|source| ConfigEditError::Inspect {
            path: path.to_path_buf(),
            source,
        })?;
        let metadata =
            fs::symlink_metadata(&target).map_err(|source| ConfigEditError::Inspect {
                path: target.clone(),
                source,
            })?;
        if !metadata.is_file() {
            return Err(ConfigEditError::NotRegularFile);
        }
        let version = FileVersion::of(&target, &metadata).map_err(ConfigEditError::Version)?;
        let original = fs::read_to_string(&target).map_err(|source| ConfigEditError::Read {
            path: target.clone(),
            source,
        })?;
        Ok(Self {
            path: path.to_path_buf(),
            target,
            output: original.clone(),
            original,
            version,
            #[cfg(unix)]
            permissions: metadata.permissions(),
        })
    }

    /// The catalog text this edit started from.
    pub(crate) fn original(&self) -> &str {
        &self.original
    }

    /// The same edit, publishing `output` instead.
    pub(crate) fn with_output(self, output: String) -> Self {
        Self { output, ..self }
    }

    /// The edit that sets the context of `model` (`document::replace_context`).
    pub(crate) fn context(path: &Path, model: &str, context: u64) -> Result<Self, ConfigEditError> {
        let edit = Self::read(path)?;
        let output = replace_context(&edit.original, path, model, context)?;
        Ok(edit.with_output(output))
    }

    /// Validates the candidate exactly as the daemon will load it: a copy that is
    /// a sibling of the catalog path it was given, so relative paths and the
    /// automatic overlay resolve against that directory. Behind a symlink the
    /// target lives in another directory, so the copy is staged next to the
    /// link for the duration of the load.
    pub(crate) fn validated_config(&self) -> Result<Config, ConfigEditError> {
        let validation = sibling_edit_path(&self.path)?;
        let mut file = crate::platform::fs::private_file(
            &validation,
            crate::platform::fs::PrivateOpen::CreateNew,
        )
        .map_err(|source| ConfigEditError::StageValidation {
            path: validation.clone(),
            source,
        })?;
        let written = file
            .write_all(self.output.as_bytes())
            .map_err(ConfigEditError::WriteValidation);
        drop(file);
        let result = written.and_then(|()| Config::load(&validation).map_err(Into::into));
        // best effort: a leftover validation copy is a scratch file
        let _ = fs::remove_file(&validation);
        result
    }

    /// The catalog as the daemon will load it with the edit applied, loaded from the text: the
    /// same loader as `validated_config`, with the catalog path naming the directory its relative
    /// paths and the overlay resolve in, and nothing staged on disk. For a preview, which writes
    /// nothing.
    pub(crate) fn loaded_candidate(&self) -> Result<Config, ConfigEditError> {
        Config::load_text(&self.path, &self.output).map_err(Into::into)
    }

    /// [`Self::loaded_candidate`] for a text that was already parsed (`profile_edit::Candidate`,
    /// whose parse read the edit back): the same load without reading the text a second time.
    pub(crate) fn loaded_parsed(&self, parsed: ParsedCatalog) -> Result<Config, ConfigEditError> {
        Config::load_parsed(&self.path, parsed).map_err(Into::into)
    }

    /// Refuses the edit when `config`, the catalog as it loads with the edit applied, does not give
    /// `model` the context the edited text alone gives it: another layer (the user catalog)
    /// defines the row and wins, so the edit would change nothing the daemon uses.
    pub(crate) fn check_takes_effect(
        &self,
        config: &Config,
        model: &str,
    ) -> Result<(), ConfigEditError> {
        let context_of = |config: &Config| config.model(model).map(|row| row.context);
        let alone = crate::config::parse_config(&self.output)
            .ok()
            .as_ref()
            .and_then(context_of);
        if alone == context_of(config) {
            return Ok(());
        }
        Err(ConfigEditError::RowShadowed {
            model: model.to_owned(),
        })
    }

    /// Publishes the edit unless the catalog changed since it was read. The comparison is the
    /// last step before the rename, so what it saw is what gets replaced. The staged copy is
    /// born private and takes the catalog's permissions only then, so a catalog kept at 0600 is
    /// never readable through it.
    pub(crate) fn commit(self) -> Result<(), ConfigEditError> {
        let mut refusal = None;
        let result = write_atomic_guarded(
            &self.target,
            self.output.as_bytes(),
            Mode::Private,
            |staged| {
                self.unchanged_since_read()
                    .and_then(|()| self.keep_permissions(staged))
                    .map_err(|error| {
                        refusal = Some(error);
                        std::io::Error::other("the edit was refused")
                    })
            },
        );
        match (result, refusal) {
            (Ok(()), _) => Ok(()),
            (Err(_), Some(refused)) => Err(refused),
            (Err(error), None) if was_published(&error) => {
                Err(ConfigEditError::SyncAfterPublish(error))
            }
            (Err(error), None) => Err(ConfigEditError::Publish(error)),
        }
    }

    fn unchanged_since_read(&self) -> Result<(), ConfigEditError> {
        let metadata = fs::symlink_metadata(&self.target)
            .map_err(ConfigEditError::ChangedBeforePublication)?;
        let current =
            fs::read_to_string(&self.target).map_err(ConfigEditError::ChangedBeforePublication)?;
        if !metadata.is_file()
            || FileVersion::of(&self.target, &metadata).map_err(ConfigEditError::Version)?
                != self.version
            || current != self.original
        {
            return Err(ConfigEditError::ChangedDuringEdit);
        }
        Ok(())
    }

    /// The published file keeps the permissions of the one it replaces.
    #[cfg(unix)]
    fn keep_permissions(&self, staged: &Path) -> Result<(), ConfigEditError> {
        fs::set_permissions(staged, self.permissions.clone())
            .map_err(ConfigEditError::StagePermissions)
    }

    #[cfg(not(unix))]
    fn keep_permissions(&self, _staged: &Path) -> Result<(), ConfigEditError> {
        Ok(())
    }
}

/// Writes `bytes` as a new file at `path` in one step, with the permissions of the file `like`.
/// A file that is already there is never replaced; the other half of `PreparedConfigEdit::commit`,
/// for a file that must not exist yet (the migrated catalog, its backup, a copied overlay).
/// Missing directories on the way are made private.
pub(crate) fn create_file(path: &Path, bytes: &[u8], like: &Path) -> Result<(), ConfigEditError> {
    let permissions = fs::metadata(like)
        .map_err(|source| ConfigEditError::Inspect {
            path: like.to_path_buf(),
            source,
        })?
        .permissions();
    let mut refusal = None;
    let result = write_new_guarded(path, bytes, Mode::Private, |staged| {
        require_absent(path)
            .and_then(|()| copy_permissions(staged, &permissions))
            .map_err(|error| {
                refusal = Some(error);
                std::io::Error::other("the new file was refused")
            })
    });
    match (result, refusal) {
        (Ok(()), _) => Ok(()),
        (Err(_), Some(refused)) => Err(refused),
        (Err(error), None) if was_published(&error) => {
            Err(ConfigEditError::SyncAfterPublish(error))
        }
        (Err(error), None) if error.kind() == std::io::ErrorKind::AlreadyExists => {
            Err(ConfigEditError::AlreadyExists {
                path: path.to_path_buf(),
            })
        }
        (Err(error), None) => Err(ConfigEditError::Publish(error)),
    }
}

/// `Ok` when nothing, not even a dangling link, is at `path`: the check `create_file` makes just
/// before it publishes, for a caller that wants to know first.
pub(crate) fn require_absent(path: &Path) -> Result<(), ConfigEditError> {
    match fs::symlink_metadata(path) {
        Ok(_) => Err(ConfigEditError::AlreadyExists {
            path: path.to_path_buf(),
        }),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(source) => Err(ConfigEditError::Inspect {
            path: path.to_path_buf(),
            source,
        }),
    }
}

#[cfg(unix)]
fn copy_permissions(staged: &Path, permissions: &fs::Permissions) -> Result<(), ConfigEditError> {
    fs::set_permissions(staged, permissions.clone()).map_err(ConfigEditError::StagePermissions)
}

#[cfg(not(unix))]
fn copy_permissions(_staged: &Path, _permissions: &fs::Permissions) -> Result<(), ConfigEditError> {
    Ok(())
}

fn directory_of(path: &Path) -> &Path {
    path.parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
}

/// A private, uniquely named sibling of `path` in the same directory.
fn sibling_edit_path(path: &Path) -> Result<PathBuf, ConfigEditError> {
    let name = path
        .file_name()
        .ok_or(ConfigEditError::NoFileName)?
        .to_string_lossy();
    Ok(directory_of(path).join(format!(
        ".{name}.inference-edit-{}-{}.toml",
        std::process::id(),
        crate::platform::fs::next_sequence()
    )))
}

#[cfg(all(test, unix))]
mod commit_tests;

#[cfg(test)]
mod shadow_tests;

#[cfg(test)]
mod toml_edit_tests;

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::testkit::TempDir;

    #[test]
    fn context_edit_preserves_comments_order_and_other_models() {
        let original = "# leading\n[[models]]\ncontext = 2_222 # chosen size\nkey = 'target'\n\n[[models]]\nkey = 'other'\ncontext = 10\n";
        let edited = replace_context(original, Path::new("c.toml"), "target", 73_728).unwrap();
        assert_eq!(edited, original.replace("2_222", "73728"));
    }

    #[test]
    fn symlinked_catalog_edits_its_target_and_keeps_the_link() {
        use std::os::unix::fs::symlink;
        let temp = TempDir::new("config-edit-chain");
        let base = temp.path();
        let real = base.join("real");
        fs::create_dir_all(&real).unwrap();
        let target = real.join("catalog.toml");
        fs::write(&target, "[[models]]\nkey = 'target'\ncontext = 1\n").unwrap();
        // A two-link chain, the second one relative, as deployments do it.
        let inner = base.join("inner.toml");
        symlink(&target, &inner).unwrap();
        let link = base.join("inference-brain.models.toml");
        symlink("inner.toml", &link).unwrap();

        let edit =
            PreparedConfigEdit::context(&link, "target", 42).unwrap_or_else(|e| panic!("{e}"));
        edit.commit().map_err(|error| error.to_string()).unwrap();

        assert_eq!(
            fs::read_to_string(&target).unwrap(),
            "[[models]]\nkey = 'target'\ncontext = 42\n"
        );
        assert!(fs::symlink_metadata(&target).unwrap().is_file());
        assert_eq!(fs::read_link(&link).unwrap(), Path::new("inner.toml"));
        assert_eq!(fs::read_link(&inner).unwrap(), target);
        for dir in [base, real.as_path()] {
            let leftovers = fs::read_dir(dir)
                .unwrap()
                .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
                .filter(|name| name.starts_with('.'))
                .collect::<Vec<_>>();
            assert!(
                leftovers.is_empty(),
                "staged files left in {}: {leftovers:?}",
                dir.display()
            );
        }
    }

    /// The daemon loads the catalog through the link path, so relative paths
    /// and the automatic overlay come from the link's directory. The validated
    /// candidate must resolve the same way, even though the rename happens in
    /// the target's directory.
    #[test]
    fn symlinked_catalog_validates_against_the_link_directory() {
        use std::os::unix::fs::symlink;
        let temp = TempDir::new("config-edit-validate");
        let base = temp.path();
        let real = base.join("real");
        let link_dir = base.join("deploy");
        fs::create_dir_all(&real).unwrap();
        fs::create_dir_all(&link_dir).unwrap();
        let target = real.join("catalog.toml");
        fs::write(
            &target,
            r#"[settings]
default_model = "target"
default_preset = "balanced"
default_port = 8081
model_dir = "models"

[backends.llama-cpp]
kind = "llama-cpp"
program = "bin/llama-server"

[[models]]
key = "target"
file = "target.gguf"
alias = "target"
purpose = "test"
context = 1
quant = "Q4"
kv = "K=q8_0,V=q8_0"
backend = "raw llama.cpp"
hint = "test"
args = []
"#,
        )
        .unwrap();
        // Only the link directory's overlay may apply; the target directory's
        // must be ignored, exactly as when the daemon loads the link path.
        fs::write(
            link_dir.join("inference-brain.local.toml"),
            "[backends.llama-cpp]\nprogram = \"local/bin/llama-server\"\n",
        )
        .unwrap();
        fs::write(
            real.join("inference-brain.local.toml"),
            "[backends.llama-cpp]\nprogram = \"/wrong/llama-server\"\n",
        )
        .unwrap();
        let link = link_dir.join("inference-brain.models.toml");
        symlink(&target, &link).unwrap();

        let edit =
            PreparedConfigEdit::context(&link, "target", 42).unwrap_or_else(|e| panic!("{e}"));
        let config = edit.validated_config().unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(config.model("target").unwrap().context, 42);
        assert_eq!(config.settings.model_dir, link_dir.join("models"));
        assert_eq!(
            config.backends["llama-cpp"].program,
            link_dir.join("local/bin/llama-server")
        );
        assert_eq!(
            config.local_config_path(),
            link_dir.join("inference-brain.local.toml")
        );

        edit.commit().map_err(|error| error.to_string()).unwrap();
        assert!(
            fs::read_to_string(&target)
                .unwrap()
                .contains("context = 42")
        );
        assert_eq!(fs::read_link(&link).unwrap(), target);
        for dir in [&link_dir, &real] {
            let leftovers = fs::read_dir(dir)
                .unwrap()
                .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
                .filter(|name| name.starts_with('.'))
                .collect::<Vec<_>>();
            assert!(
                leftovers.is_empty(),
                "staged files left in {}: {leftovers:?}",
                dir.display()
            );
        }
    }

    #[test]
    fn ambiguous_or_zero_context_edits_are_rejected() {
        let duplicate =
            "[[models]]\nkey='target'\ncontext=1\n[[models]]\nkey='target'\ncontext=2\n";
        assert!(replace_context(duplicate, Path::new("c.toml"), "target", 10).is_err());
        assert!(replace_context(duplicate, Path::new("c.toml"), "missing", 10).is_err());
        assert!(
            replace_context(
                "[[models]]\nkey='target'\ncontext=1\n",
                Path::new("c.toml"),
                "target",
                0
            )
            .is_err()
        );
    }

    #[test]
    fn error_text_is_unchanged() {
        let path = || PathBuf::from("/c/models.toml");
        let io = || std::io::Error::other("denied");
        let toml_error = "a = ".parse::<toml_edit::DocumentMut>().unwrap_err();
        let toml_text = toml_error.to_string();
        let cases = [
            (
                ConfigEditError::Inspect {
                    path: path(),
                    source: io(),
                },
                "inspect /c/models.toml: denied".to_owned(),
            ),
            (
                ConfigEditError::NotRegularFile,
                "configuration editing requires a regular file".to_owned(),
            ),
            (ConfigEditError::Version(io()), "denied".to_owned()),
            (
                ConfigEditError::Read {
                    path: path(),
                    source: io(),
                },
                "read /c/models.toml: denied".to_owned(),
            ),
            (
                ConfigEditError::ZeroContext,
                "recommended context must be positive".to_owned(),
            ),
            (
                ConfigEditError::ParseContext(Box::new(toml_error)),
                format!("parse context edit: {toml_text}"),
            ),
            (
                ConfigEditError::ParseEngine(Box::new(
                    "b = ".parse::<toml_edit::DocumentMut>().unwrap_err(),
                )),
                format!(
                    "parse engine edit: {}",
                    "b = ".parse::<toml_edit::DocumentMut>().unwrap_err()
                ),
            ),
            (
                ConfigEditError::RenderNotReproducible,
                "the catalog file is not one this edit can rewrite (its layout is not reproducible); nothing was changed".to_owned(),
            ),
            (
                ConfigEditError::NeedsMigration { path: path() },
                "the catalog /c/models.toml is schema v1; run `ib migrate`".to_owned(),
            ),
            (
                ConfigEditError::NoContextToEdit {
                    model: "m".to_owned(),
                },
                "model m has neither a `context` key nor `profile.context_per_slot` to edit"
                    .to_owned(),
            ),
            (
                ConfigEditError::NotAWholeNumber {
                    model: "m".to_owned(),
                    key: "context",
                },
                "model m: `context` is not a whole number".to_owned(),
            ),
            (
                ConfigEditError::ZeroSlots {
                    model: "m".to_owned(),
                },
                "model m: `slots` must be at least 1".to_owned(),
            ),
            (
                ConfigEditError::ContextBelowSlots {
                    model: "m".to_owned(),
                    context: 7,
                    slots: 8,
                },
                "recommended context 7 is below the 8 slots of model m".to_owned(),
            ),
            (
                ConfigEditError::AlreadyExists { path: path() },
                "/c/models.toml already exists; it is never overwritten".to_owned(),
            ),
            (
                ConfigEditError::ContextTooLarge,
                "recommended context does not fit a context length".to_owned(),
            ),
            (
                ConfigEditError::RowShadowed {
                    model: "m".to_owned(),
                },
                "model m is also defined in the user catalog, which wins over the catalog being edited; nothing was changed"
                    .to_owned(),
            ),
            (
                ConfigEditError::ModelNotUnique {
                    model: "m".to_owned(),
                },
                "model m must occur exactly once in the catalog".to_owned(),
            ),
            (
                ConfigEditError::NoFileName,
                "configuration path has no filename".to_owned(),
            ),
            (
                ConfigEditError::StageValidation {
                    path: path(),
                    source: io(),
                },
                "stage validation copy /c/models.toml: denied".to_owned(),
            ),
            (
                ConfigEditError::WriteValidation(io()),
                "stage validation copy: denied".to_owned(),
            ),
            (
                ConfigEditError::Config(ConfigError::EmptyModelKey),
                "model key must not be empty".to_owned(),
            ),
            (
                ConfigEditError::ChangedBeforePublication(io()),
                "configuration changed before publication: denied".to_owned(),
            ),
            (
                ConfigEditError::ChangedDuringEdit,
                "configuration changed during edit; retry against the latest catalog".to_owned(),
            ),
            (
                ConfigEditError::StagePermissions(io()),
                "stage permissions: denied".to_owned(),
            ),
            (
                ConfigEditError::SyncAfterPublish(io()),
                "configuration was applied but directory synchronization failed: denied".to_owned(),
            ),
            (
                ConfigEditError::Publish(io()),
                "publish config: denied".to_owned(),
            ),
        ];
        for (error, expected) in cases {
            assert_eq!(error.to_string(), expected);
        }
    }

    #[test]
    fn only_a_failed_directory_sync_counts_as_published() {
        assert!(ConfigEditError::SyncAfterPublish(std::io::Error::other("x")).published());
        assert!(!ConfigEditError::Publish(std::io::Error::other("x")).published());
        assert!(!ConfigEditError::ChangedDuringEdit.published());
    }
}

#[cfg(windows)]
impl FileVersion {
    fn of(path: &Path, metadata: &Metadata) -> std::io::Result<Self> {
        use std::os::windows::fs::MetadataExt;
        let (device, inode) = crate::platform::fs::identity(path)?;
        Ok(Self {
            device,
            inode,
            size: metadata.len(),
            modified: (
                crate::units::to_i64_saturating(metadata.last_write_time()),
                0,
            ),
            changed: (crate::units::to_i64_saturating(metadata.creation_time()), 0),
        })
    }
}
