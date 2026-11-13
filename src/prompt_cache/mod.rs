//! Prompt-cache preservation across model switches.
//!
//! A llama.cpp slot holds the KV state of the prompt it last processed, and that state dies with
//! the process, so switching models and back used to cost a full re-prefill. Inference Brain owns
//! the process lifetime, so it is the only component that can save between "still alive" and "torn
//! down" and restore before it announces the replacement as ready. The saved state is keyed by
//! model key and validated by a fingerprint of the effective launch arguments: a state written
//! under a different context size or KV type describes a different cache geometry and is deleted
//! rather than restored. Every failure here is non-fatal; the caller continues with a cold prompt.
//!
//! Inference Brain manages only the files it wrote. Everything in the configured default directory
//! is Inference Brain's own, including a state whose sidecar an interrupted save never produced. In
//! an operator's `--slot-save-path` an entry is Inference Brain's only when its `.state.json`
//! sidecar carries the owner marker; any other state is never chmodded, counted against the budget,
//! overwritten or removed, and the directory keeps its mode.

use crate::backend_kind::capabilities::DISABLES_PROMPT_CACHE;
use crate::config::PromptCacheSettings;
#[cfg(all(test, unix))]
use crate::identity::fingerprint;
use crate::identity::{STATE_SUFFIX, sanitize_key, state_file_name};
use crate::launch::plan::LaunchPlan;
#[cfg(unix)]
use crate::platform::fs::{DirBuilderExt, PermissionsExt};
use crate::units::{Pid, Port};
use std::fs;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, UNIX_EPOCH};

#[cfg(all(test, unix))]
mod default_directory_tests;
mod directory;
use directory::private_directory;
mod error;
pub(crate) use error::{
    CacheError, CaptureError, ConversationArchiveError, DirectoryError, LegacyError, RequestError,
    SaveError, SlotCacheError, StagingError, TransactionError, WritebackError,
};
mod staging;
pub(crate) use staging::{
    Capture, PendingCacheWrite, StagedCacheSave, backend_group_gone, capture_launch,
    prepare_writeback,
};
#[cfg(all(test, unix))]
pub(crate) use staging::{delayed_test_write, test_staged_capture};
#[cfg(all(test, unix))]
mod qualification_seam;
#[cfg(all(test, unix))]
pub(crate) use qualification_seam::{trust_runtime, trust_stage_filesystems};

mod state;
pub(crate) use state::CacheState;
#[cfg(test)]
mod state_tests;

mod capture;
mod slot_action;
pub(crate) use slot_action::{SNAPSHOT_REFUSED, SlotTarget, SnapshotRefusal, post_slot_action};
#[cfg(all(test, unix))]
mod metadata_write_tests;
#[cfg(all(test, unix))]
mod multi_slot_tests;
#[cfg(all(test, unix))]
pub(crate) use capture::fail_next_publication;
pub(crate) use capture::{
    abandoned_capture, capture_named, capture_temporary_files, confirm_capture_idle, restore_named,
};

/// Slot 0 is the only slot Inference Brain profiles configure (`--parallel 1`).
const SLOT_ID: u32 = 0;
const META_SUFFIX: &str = ".state.json";
/// Written by the patched llama.cpp server next to the state file.
const CHECKPOINT_SUFFIX: &str = ".state.ckpt";
const MAX_RESPONSE_BYTES: usize = 64 * 1024;
/// Why a launch with several slots has no slot-save prompt cache, as the outcome says it.
pub(crate) const SEVERAL_SLOTS: &str = "several slots: no slot cache";
/// Marks metadata Inference Brain wrote; only such entries are Inference Brain's to manage.
const OWNER: &str = "inference-brain";

/// Compatibility is captured at launch, so replacing a binary or model while it
/// is running cannot label its old slot with the new file's identity.
#[derive(Clone, Debug)]
pub(crate) struct CacheLaunch {
    settings: PromptCacheSettings,
    model_key: String,
    port: Port,
    identity: String,
    directory_mode: DirectoryMode,
    /// The launch carries the `--slot-save-path` Inference Brain adds for its own
    /// directory, as opposed to one the operator wrote into the catalog.
    injected_slot_save_path: bool,
    preparation_error: Option<Arc<CacheError>>,
    staging: Option<std::sync::Arc<staging::StageDirectory>>,
    conversation_supported: bool,
    /// The launch runs several slots on an engine that has no slot-save prompt cache then
    /// (`ParallelSlotsCapability::disables`, R-11): it neither saves nor restores one.
    slot_cache_disabled: bool,
    capture_process_group: Option<Pid>,
    conversation_restore: Option<String>,
    /// The engine refused a snapshot of this launch: no save is asked of it again (WIN-261).
    snapshot_refusal: SnapshotRefusal,
}

/// How much of the cache directory Inference Brain may decide: its mode, and whether a
/// file without Inference Brain metadata is Inference Brain's own leftover or someone else's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DirectoryMode {
    /// Inference Brain's configured default directory: kept private (0700), and every
    /// cache file in it is Inference Brain's to manage.
    Private,
    /// An operator's own `--slot-save-path`: its mode is theirs to set, and
    /// only entries with Inference Brain metadata are Inference Brain's to touch.
    Preserve,
    /// Conversation retention is owned by the shared archive, including tagged
    /// legacy entries. Keep legacy staging's one-parent shape without pruning.
    ArchivePrivate,
    ArchivePreserve,
    /// Stands in for a filesystem that refuses `chmod` (exFAT, CIFS, a
    /// directory another user owns) on Inference Brain's own directory.
    #[cfg(all(test, unix))]
    Unsupported,
}

impl DirectoryMode {
    /// In Inference Brain's own directory an entry without a readable Inference Brain sidecar is
    /// what an interrupted save leaves behind, not a stranger's file.
    fn owns_unlabeled(self) -> bool {
        match self {
            Self::Private => true,
            #[cfg(all(test, unix))]
            Self::Unsupported => true,
            _ => false,
        }
    }
    fn is_archive(self) -> bool {
        matches!(self, Self::ArchivePrivate | Self::ArchivePreserve)
    }
}

impl CacheLaunch {
    pub(crate) fn set_conversation_restore(&mut self, filename: String) {
        self.conversation_restore = Some(filename);
    }
    pub(crate) fn conversation_restore(&self) -> Option<&str> {
        self.conversation_restore.as_deref()
    }
    pub(crate) fn set_capture_process_group(&mut self, group: Option<Pid>) {
        self.capture_process_group = group.filter(|group| group.get() > 1);
    }
    /// Bind transport to the private server without changing the logical launch identity.
    pub(crate) fn rebind_port(&mut self, port: Port) {
        self.port = port;
    }
    pub(crate) fn conversation_supported(&self) -> bool {
        self.conversation_supported
    }
    pub(crate) fn snapshot_refusal(&self) -> &SnapshotRefusal {
        &self.snapshot_refusal
    }
    pub(crate) fn cache_directory(&self) -> &Path {
        &self.settings.dir
    }
    pub(crate) fn model_key(&self) -> &str {
        &self.model_key
    }
    pub(crate) fn identity(&self) -> &str {
        &self.identity
    }
    pub(crate) fn stages_writeback(&self) -> bool {
        self.staging.is_some()
    }
    pub(crate) fn timeout(&self) -> Duration {
        self.settings.timeout
    }
    pub(crate) fn preparation_error(&self) -> Option<&CacheError> {
        self.preparation_error.as_deref()
    }

    /// The preparation error as an error a caller can return: the launch keeps it for others.
    pub(super) fn preparation_failure(&self) -> Option<CacheError> {
        self.preparation_error.clone().map(CacheError::Preparation)
    }
    /// Whether an unusable cache directory should take `--slot-save-path` out
    /// of the launch. Only the flag Inference Brain injected for its own directory is
    /// Inference Brain's to remove; an operator's path stays, and the backend reports an
    /// unusable directory itself instead of silently starting elsewhere.
    pub(crate) fn strips_slot_save_path(&self) -> bool {
        self.preparation_error.is_some() && self.injected_slot_save_path
    }
}

/// Prepares the prompt cache of the launch `plan` describes. The plan is the decorated one: the
/// identity and the slot-save directory are those of the command that will run.
pub(crate) fn prepare(settings: PromptCacheSettings, plan: &LaunchPlan) -> CacheLaunch {
    prepare_inner(settings, plan, true)
}

/// The conversation archive owns its combined retention policy; preparing a
/// launch must not apply the older one-parent budget to its shared directory.
pub(crate) fn prepare_conversations(
    mut settings: PromptCacheSettings,
    plan: &LaunchPlan,
) -> CacheLaunch {
    settings.enabled = true;
    prepare_inner(settings, plan, false)
}

fn prepare_inner(
    mut settings: PromptCacheSettings,
    plan: &LaunchPlan,
    legacy_maintenance: bool,
) -> CacheLaunch {
    let command = plan.command();
    let slot_save_path = plan.facts().slot_save_path.as_deref();
    // Decided from the raw argument, not the resolved directory: an injected
    // value the resolver rejects (an empty `prompt_cache_dir`) is still Inference Brain's.
    let injected_slot_save_path =
        slot_save_path.is_none_or(|value| Path::new(value) == settings.dir);
    let (directory_mode, preparation_error) = if settings.enabled {
        prepare_directory(&mut settings, slot_save_path, legacy_maintenance)
    } else {
        (DirectoryMode::Private, None)
    };
    CacheLaunch {
        settings,
        model_key: command.model_key.clone(),
        port: command.port,
        identity: plan.cache_identity(),
        directory_mode,
        injected_slot_save_path,
        preparation_error,
        staging: None,
        conversation_supported: conversation_supported(plan),
        slot_cache_disabled: slot_cache_disabled(plan),
        capture_process_group: None,
        conversation_restore: None,
        snapshot_refusal: SnapshotRefusal::default(),
    }
}

/// Resolves and prepares the cache directory for a launch, replacing `settings.dir` with the
/// resolved one. Returns how the directory is used and why it could not be prepared, if so.
fn prepare_directory(
    settings: &mut PromptCacheSettings,
    slot_save_path: Option<&str>,
    legacy_maintenance: bool,
) -> (DirectoryMode, Option<Arc<CacheError>>) {
    let mut directory_mode = DirectoryMode::Private;
    let error = effective_cache_directory(&settings.dir, slot_save_path)
        .and_then(|(directory, mode)| {
            settings.dir = directory;
            directory_mode = if legacy_maintenance {
                mode
            } else {
                match mode {
                    DirectoryMode::Preserve => DirectoryMode::ArchivePreserve,
                    _ => DirectoryMode::ArchivePrivate,
                }
            };
            if legacy_maintenance {
                maintain(settings, mode)
            } else {
                conversation_directory(&settings.dir, mode)
            }
        })
        .err()
        .map(Arc::new);
    (directory_mode, error)
}

/// Whether the launch can export and restore one conversation: the backend declares it and
/// the launch runs a single slot.
fn conversation_supported(plan: &LaunchPlan) -> bool {
    plan.spec().caps.conversation_cache && plan.facts().single_slot
}

/// Whether the launch has no slot-save prompt cache: it states more than one slot, and its engine
/// declares that this turns the cache off. Read from the plan's facts (`PlanFacts::disabled`, the
/// one answer the admission facts and the conversation gate read as well), so a server that
/// answers a slot action with 501 is not asked at every switch-away, and a launch that states no
/// count, one, or an auto spelling keeps the cache it had.
fn slot_cache_disabled(plan: &LaunchPlan) -> bool {
    plan.facts()
        .disabled(plan.spec())
        .contains(&DISABLES_PROMPT_CACHE)
}

fn conversation_directory(dir: &Path, mode: DirectoryMode) -> Result<(), CacheError> {
    private_directory(dir, mode)?;
    #[cfg(unix)]
    if fs::symlink_metadata(dir)?.permissions().mode() & 0o077 != 0 {
        return Err(CacheError::Directory(
            DirectoryError::ArchiveDirectoryNotPrivate,
        ));
    }
    #[cfg(target_os = "linux")]
    {
        use crate::platform::fs::FilesystemKind;
        let kind = crate::platform::fs::filesystem_kind(dir)
            .map_err(DirectoryError::InspectArchiveFilesystem)?;
        if kind != FilesystemKind::Other {
            return Err(CacheError::Directory(DirectoryError::ArchiveOnRam));
        }
    }
    Ok(())
}
pub(crate) fn validate_archive_directory(dir: &Path) -> Result<(), CacheError> {
    conversation_directory(dir, DirectoryMode::Private)
}

/// The server honors the final override. Capture its absolute path while the
/// launch is prepared so saves and restores use the same directory even after
/// a catalog reload or a later working-directory change. Inference Brain adds the
/// configured default itself when a launch has no override, so any other value
/// is the operator's directory.
fn effective_cache_directory(
    default: &Path,
    slot_save_path: Option<&str>,
) -> Result<(PathBuf, DirectoryMode), CacheError> {
    let mut directory = default;
    if let Some(value) = slot_save_path {
        if value.is_empty() || value.starts_with("--") {
            return Err(CacheError::Directory(
                DirectoryError::SlotSavePathNeedsDirectory,
            ));
        }
        directory = Path::new(value);
    }
    let mode = if directory == default {
        DirectoryMode::Private
    } else {
        DirectoryMode::Preserve
    };
    if directory.is_absolute() {
        Ok((directory.to_path_buf(), mode))
    } else {
        std::env::current_dir()
            .map(|cwd| (cwd.join(directory), mode))
            .map_err(|error| CacheError::Directory(DirectoryError::ResolveDirectory(error)))
    }
}

pub(crate) fn save_launch(launch: &CacheLaunch) -> PromptCacheOutcome {
    if launch.slot_cache_disabled {
        return PromptCacheOutcome::skipped(SEVERAL_SLOTS);
    }
    if let Some(error) = &launch.preparation_error {
        return PromptCacheOutcome::failed(error);
    }
    if launch.snapshot_refusal.refused() {
        return PromptCacheOutcome::skipped(SNAPSHOT_REFUSED);
    }
    let refusal = Some(&launch.snapshot_refusal);
    let target = SlotTarget {
        port: launch.port,
        refusal,
    };
    save_identity(
        &launch.settings,
        &launch.model_key,
        &launch.identity,
        target,
        launch.directory_mode,
    )
}

pub(crate) fn restore_launch(launch: &CacheLaunch) -> PromptCacheOutcome {
    if launch.slot_cache_disabled {
        return PromptCacheOutcome::skipped(SEVERAL_SLOTS);
    }
    if let Some(error) = &launch.preparation_error {
        return PromptCacheOutcome::failed(error);
    }
    if let Some(filename) = launch.conversation_restore() {
        return capture::restore_for_readiness(launch, filename);
    }
    restore_identity(
        &launch.settings,
        &launch.model_key,
        &launch.identity,
        launch.port,
        launch.directory_mode,
    )
}

/// The server writes states here on Inference Brain's behalf; nothing else about the
/// directory has to hold for the cache to work. Create and remove a file
/// rather than consult permission bits: on NFS with root squash, ACLs or a
/// read-only remount the bits say nothing about what a write will do. The
/// probe is no state worth an atomic write (no fsync, no rename): it carries the
/// temporary-metadata name so a crash between the two calls leaves a file the
/// next maintenance removes; a concurrent maintenance may therefore sweep it
/// first, which is not a write failure.
fn probe_writable(dir: &Path) -> io::Result<()> {
    let probe = write_probe_path(dir);
    crate::platform::fs::private_file(&probe, crate::platform::fs::PrivateOpen::CreateNew)?;
    remove_file_if_present(&probe)
}

/// `.write-probe.state.json.tmp-{pid}-{seq}`: a name `prune_to_budget` sweeps.
fn write_probe_path(dir: &Path) -> PathBuf {
    crate::platform::fs::temp_sibling(&dir.join(format!("write-probe{META_SUFFIX}")))
}

fn maintain(settings: &PromptCacheSettings, mode: DirectoryMode) -> Result<(), CacheError> {
    private_directory(&settings.dir, mode)?;
    if mode.is_archive() {
        return Ok(());
    }
    prune_to_budget(
        &settings.dir,
        settings.max_entries,
        settings.max_bytes,
        mode,
    )
    .map_err(|source| {
        CacheError::Directory(DirectoryError::Maintain {
            path: settings.dir.clone(),
            source,
        })
    })
}

/// What happened, for the event log and `/status`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct PromptCacheOutcome {
    pub state: CacheState,
    pub bytes: u64,
    pub duration_ms: u128,
    pub detail: Option<String>,
}

impl PromptCacheOutcome {
    fn skipped(detail: impl Into<String>) -> Self {
        Self {
            state: CacheState::Skipped,
            bytes: 0,
            duration_ms: 0,
            detail: Some(detail.into()),
        }
    }

    fn failed(detail: impl std::fmt::Display) -> Self {
        Self {
            state: CacheState::Failed,
            bytes: 0,
            duration_ms: 0,
            detail: Some(detail.to_string()),
        }
    }

    pub(crate) fn is_failure(&self) -> bool {
        self.state == CacheState::Failed
    }

    /// The outcome as `/status` carries it.
    pub(crate) fn dto(&self) -> crate::protocol::status::PromptCacheDto {
        crate::protocol::status::PromptCacheDto {
            state: self.state.to_string(),
            bytes: self.bytes,
            duration_ms: crate::clock::saturating_ms(self.duration_ms),
            detail: self.detail.clone(),
        }
    }
}

fn meta_path(dir: &Path, model_key: &str) -> PathBuf {
    dir.join(format!("{}{META_SUFFIX}", sanitize_key(model_key)))
}

fn state_path(dir: &Path, model_key: &str) -> PathBuf {
    dir.join(state_file_name(model_key))
}

fn checkpoint_path(dir: &Path, model_key: &str) -> PathBuf {
    dir.join(format!("{}{CHECKPOINT_SUFFIX}", sanitize_key(model_key)))
}

fn remove_entry(dir: &Path, model_key: &str) -> io::Result<()> {
    let mut result = Ok(());
    for path in [
        state_path(dir, model_key),
        meta_path(dir, model_key),
        checkpoint_path(dir, model_key),
    ] {
        if let Err(error) = remove_file_if_present(&path) {
            result = Err(error);
        }
    }
    result
}

fn remove_file_if_present(path: &Path) -> io::Result<()> {
    match fs::remove_file(path) {
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        result => result,
    }
}

/// Open without following symlinks or blocking on an unexpected FIFO. Use the
/// opened descriptor for permissions and reads so a path replacement cannot
/// redirect either operation to an unrelated file.
pub(crate) fn private_file(path: &Path) -> io::Result<fs::File> {
    let file = crate::platform::fs::read_regular(path)?;
    if !file.metadata()?.is_file() {
        return Err(io::Error::other(format!(
            "{} is not a regular cache file",
            path.display()
        )));
    }
    #[cfg(unix)]
    file.set_permissions(fs::Permissions::from_mode(0o600))?;
    #[cfg(windows)]
    crate::platform::fs::protect_handle(&file)?;
    Ok(file)
}

/// Read a metadata sidecar without following symlinks or touching its mode:
/// whether Inference Brain may change anything is decided from its content.
pub(crate) fn read_metadata(path: &Path) -> Option<serde_json::Value> {
    let file = crate::platform::fs::read_regular(path).ok()?;
    if !file.metadata().ok()?.is_file() {
        return None;
    }
    let mut raw = String::new();
    let bytes = file
        .take(MAX_RESPONSE_BYTES as u64 + 1)
        .read_to_string(&mut raw)
        .ok()?;
    if bytes > MAX_RESPONSE_BYTES {
        return None;
    }
    serde_json::from_str(&raw).ok()
}

/// Inference Brain wrote this metadata: it carries the owner marker, or it has the
/// shape every earlier Inference Brain release wrote before the marker existed.
pub(crate) fn inference_metadata(meta: &serde_json::Value) -> bool {
    meta.get("owner").and_then(serde_json::Value::as_str) == Some(OWNER)
        || (meta
            .get("model_key")
            .is_some_and(serde_json::Value::is_string)
            && meta
                .get("fingerprint")
                .is_some_and(serde_json::Value::is_string))
}
pub(crate) fn owned_legacy_metadata(meta: &serde_json::Value) -> bool {
    match meta.get("owner") {
        Some(owner) => owner.as_str() == Some(OWNER),
        None => inference_metadata(meta),
    }
}

fn inference_owns(metadata_path: &Path, mode: DirectoryMode) -> bool {
    if mode.is_archive() {
        return read_metadata(metadata_path).is_some_and(|meta| owned_legacy_metadata(&meta));
    }
    mode.owns_unlabeled()
        || read_metadata(metadata_path).is_some_and(|meta| inference_metadata(&meta))
}

fn entry_present(dir: &Path, model_key: &str) -> bool {
    [
        state_path(dir, model_key),
        meta_path(dir, model_key),
        checkpoint_path(dir, model_key),
    ]
    .iter()
    .any(|path| fs::symlink_metadata(path).is_ok())
}

fn not_written_by_inference(model_key: &str) -> PromptCacheOutcome {
    PromptCacheOutcome::skipped(format!(
        "{} was not written by inference",
        state_file_name(model_key)
    ))
}

fn discard(
    settings: &PromptCacheSettings,
    model_key: &str,
    mode: DirectoryMode,
) -> Result<(), CacheError> {
    let removal = remove_entry(&settings.dir, model_key);
    let maintenance = maintain(settings, mode);
    removal.map_err(DirectoryError::RemoveEntry)?;
    maintenance
}

fn failed_save(
    settings: &PromptCacheSettings,
    model_key: &str,
    error: CacheError,
    mode: DirectoryMode,
) -> PromptCacheOutcome {
    match discard(settings, model_key, mode) {
        Ok(()) => PromptCacheOutcome::failed(error),
        Err(cleanup) => PromptCacheOutcome::failed(CacheError::CleanupFailed {
            error: Box::new(error),
            cleanup: Box::new(cleanup),
        }),
    }
}

/// Replaces the metadata at `path` whole, private to the user. The temporary neighbour is
/// `.{key}.state.json.tmp-{pid}-{seq}`, a name `prune_to_budget` sweeps if a crash leaves it.
pub(crate) fn write_metadata(path: &Path, metadata: &serde_json::Value) -> io::Result<()> {
    crate::platform::fs::write_atomic(
        path,
        metadata.to_string().as_bytes(),
        crate::platform::fs::Mode::Private,
    )
}

/// Save the live slot state. Called while the outgoing process is still
/// serving, so it blocks the switch by design.
#[cfg(all(test, unix))]
fn save(
    settings: &PromptCacheSettings,
    model_key: &str,
    args: &[String],
    port: Port,
) -> PromptCacheOutcome {
    save_identity(
        settings,
        model_key,
        &fingerprint(args),
        SlotTarget::bare(port),
        DirectoryMode::Private,
    )
}

/// Removes what the previous save left and claims the entry for the save about to start. The
/// failure is the outcome the save reports.
fn claim_entry(
    settings: &PromptCacheSettings,
    model_key: &str,
    metadata_path: &Path,
    mode: DirectoryMode,
) -> Result<(), PromptCacheOutcome> {
    // A server may overwrite the state and then fail. Remove the preceding
    // state and its identity before asking it to save, so partial output can
    // never be authorized by metadata from a previous successful save.
    if let Err(error) = remove_entry(&settings.dir, model_key) {
        return Err(PromptCacheOutcome::failed(CacheError::Save(
            SaveError::RemovePreviousEntry(error),
        )));
    }
    // Claim the entry before the server writes into it: a crash between the
    // server's write and the final metadata then leaves files Inference Brain can still
    // recognize as its own and remove, instead of a stranger's.
    let claim = serde_json::json!({
        "owner": OWNER,
        "model_key": model_key,
        "saved_at_ms": crate::clock::unix_ms(),
    });
    write_metadata(metadata_path, &claim).map_err(|error| {
        failed_save(
            settings,
            model_key,
            CacheError::Save(SaveError::ClaimEntry(error)),
            mode,
        )
    })
}

/// Makes the saved state (and its checkpoint, when the server wrote one) private, then
/// publishes the metadata that authorizes them.
fn publish_saved_entry(
    settings: &PromptCacheSettings,
    model_key: &str,
    metadata_path: &Path,
    meta: &serde_json::Value,
) -> io::Result<()> {
    private_file(&state_path(&settings.dir, model_key))?;
    match private_file(&checkpoint_path(&settings.dir, model_key)) {
        Ok(_) => (),
        Err(error) if error.kind() == io::ErrorKind::NotFound => (),
        Err(error) => return Err(error),
    }
    write_metadata(metadata_path, meta)
}

fn save_identity(
    settings: &PromptCacheSettings,
    model_key: &str,
    identity: &str,
    target: SlotTarget<'_>,
    mode: DirectoryMode,
) -> PromptCacheOutcome {
    if !settings.enabled {
        return PromptCacheOutcome::skipped("disabled");
    }
    if let Err(error) = maintain(settings, mode) {
        return PromptCacheOutcome::failed(error);
    }
    let metadata_path = meta_path(&settings.dir, model_key);
    // The server would overwrite whatever carries this name; refuse rather
    // than destroy a state someone else keeps here.
    if entry_present(&settings.dir, model_key) && !inference_owns(&metadata_path, mode) {
        return not_written_by_inference(model_key);
    }
    if let Err(outcome) = claim_entry(settings, model_key, &metadata_path, mode) {
        return outcome;
    }

    let started = Instant::now();
    let body = serde_json::json!({ "filename": state_file_name(model_key) }).to_string();
    let response = match post_slot_action(target.port, "save", &body, settings.timeout) {
        Ok(response) => response,
        Err(error) => {
            target.note(&error);
            return failed_save(settings, model_key, error.into(), mode);
        }
    };
    let bytes = response
        .get("n_written")
        .and_then(serde_json::Value::as_u64)
        .unwrap_or(0);

    let meta = serde_json::json!({
        "owner": OWNER,
        "model_key": model_key,
        "fingerprint": identity,
        "saved_at_ms": crate::clock::unix_ms(),
        "bytes": bytes,
    });
    let result = publish_saved_entry(settings, model_key, &metadata_path, &meta);
    if let Err(error) = result {
        // Without metadata a later restore cannot prove the state matches the
        // launch, so drop the state rather than keep an unverifiable one.
        return failed_save(
            settings,
            model_key,
            CacheError::Save(SaveError::WriteMetadata(error)),
            mode,
        );
    }

    if let Err(error) = maintain(settings, mode) {
        return failed_save(settings, model_key, error, mode);
    }
    if !state_path(&settings.dir, model_key).is_file() {
        return PromptCacheOutcome::skipped("saved state exceeds cache budget");
    }

    PromptCacheOutcome {
        state: CacheState::Saved,
        bytes,
        duration_ms: started.elapsed().as_millis(),
        detail: None,
    }
}

/// Restore a previously saved state. Called after the replacement process
/// answers, before Inference Brain reports it ready.
#[cfg(all(test, unix))]
fn restore(
    settings: &PromptCacheSettings,
    model_key: &str,
    args: &[String],
    port: Port,
) -> PromptCacheOutcome {
    restore_identity(
        settings,
        model_key,
        &fingerprint(args),
        port,
        DirectoryMode::Private,
    )
}

fn restore_identity(
    settings: &PromptCacheSettings,
    model_key: &str,
    identity: &str,
    port: Port,
    mode: DirectoryMode,
) -> PromptCacheOutcome {
    if !settings.enabled {
        return PromptCacheOutcome::skipped("disabled");
    }
    if let Err(error) = maintain(settings, mode) {
        return PromptCacheOutcome::failed(error);
    }
    let state = state_path(&settings.dir, model_key);
    if !state.is_file() {
        return PromptCacheOutcome::skipped("no saved state");
    }

    let Some(meta) = read_metadata(&meta_path(&settings.dir, model_key)).filter(|meta| {
        if mode.is_archive() {
            owned_legacy_metadata(meta)
        } else {
            inference_metadata(meta)
        }
    }) else {
        // In an operator's directory a state without Inference Brain metadata is
        // someone else's; in Inference Brain's own it is an interrupted save to reclaim.
        if !mode.owns_unlabeled() {
            return not_written_by_inference(model_key);
        }
        if let Err(error) = discard(settings, model_key, mode) {
            return PromptCacheOutcome::failed(error);
        }
        return PromptCacheOutcome::skipped("missing metadata");
    };
    let recorded = meta.get("fingerprint").and_then(serde_json::Value::as_str);
    let rejection = if recorded.is_none() {
        Some("interrupted save")
    } else if recorded != Some(identity) {
        Some("launch arguments changed")
    } else if meta.get("model_key").and_then(serde_json::Value::as_str) != Some(model_key) {
        Some("model identity changed")
    } else {
        None
    };
    if let Some(reason) = rejection {
        if let Err(error) = discard(settings, model_key, mode) {
            return PromptCacheOutcome::failed(error);
        }
        return PromptCacheOutcome::skipped(reason);
    }

    let started = Instant::now();
    let body = serde_json::json!({ "filename": state_file_name(model_key) }).to_string();
    match post_slot_action(port, "restore", &body, settings.timeout) {
        Ok(response) => PromptCacheOutcome {
            state: CacheState::Restored,
            bytes: response
                .get("n_read")
                .and_then(serde_json::Value::as_u64)
                .unwrap_or(0),
            duration_ms: started.elapsed().as_millis(),
            detail: None,
        },
        Err(error) => {
            // A state the server refuses is worse than none: it would be retried
            // on every start.
            failed_save(settings, model_key, error.into(), mode)
        }
    }
}

/// Budget state, metadata and patched recurrent-checkpoint files together.
/// In an operator's directory only an entry whose metadata Inference Brain wrote is
/// Inference Brain's to chmod, count or remove; whatever else shares it belongs to
/// someone else. Inference Brain's own directory holds nothing but Inference Brain's files.
fn prune_to_budget(
    dir: &Path,
    max_entries: usize,
    max_bytes: u64,
    mode: DirectoryMode,
) -> io::Result<()> {
    let mut groups = Vec::new();
    for (key, paths) in scan_entries(dir)? {
        if inference_owns(&dir.join(format!("{key}{META_SUFFIX}")), mode) {
            groups.push(EntryGroup::measure(paths)?);
        }
    }
    groups.sort_by_key(|group| std::cmp::Reverse(group.modified));
    let mut count = 0;
    let mut bytes: u64 = 0;
    for group in groups {
        if group.has_state && count < max_entries && group.bytes <= max_bytes.saturating_sub(bytes)
        {
            count += 1;
            bytes = bytes.saturating_add(group.bytes);
        } else {
            for path in group.paths {
                remove_file_if_present(&path)?;
            }
        }
    }
    Ok(())
}

/// Whether `name` is a metadata write that a crash left behind: the old fixed temporary or
/// `.state.json.tmp-{pid}-{seq}`.
fn is_metadata_temporary(name: &str) -> bool {
    let unique = name
        .rsplit_once(".state.json.tmp-")
        .is_some_and(|(_, suffix)| {
            !suffix.is_empty()
                && suffix
                    .split('-')
                    .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
        });
    name.ends_with(".state.json.tmp") || unique
}

/// The cache files of `dir` by model key (state, checkpoint and metadata together). Leftover
/// metadata temporaries are removed on the way.
fn scan_entries(dir: &Path) -> io::Result<std::collections::BTreeMap<String, Vec<PathBuf>>> {
    let mut entries = std::collections::BTreeMap::<String, Vec<PathBuf>>::new();
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else {
            continue;
        };
        if is_metadata_temporary(name) {
            remove_file_if_present(&path)?;
            continue;
        }
        let Some(key) = [META_SUFFIX, CHECKPOINT_SUFFIX, STATE_SUFFIX]
            .iter()
            .find_map(|suffix| name.strip_suffix(suffix))
        else {
            continue;
        };
        entries.entry(key.to_string()).or_default().push(path);
    }
    Ok(entries)
}

/// The files of one model key, with what the budget needs to know about them.
struct EntryGroup {
    /// When the state was last written; the epoch for a group without one.
    modified: std::time::SystemTime,
    bytes: u64,
    paths: Vec<PathBuf>,
    has_state: bool,
}

impl EntryGroup {
    /// Totals the regular files of `paths` (making each private) and drops anything else.
    fn measure(paths: Vec<PathBuf>) -> io::Result<Self> {
        let mut group = Self {
            modified: UNIX_EPOCH,
            bytes: 0,
            paths: Vec::new(),
            has_state: false,
        };
        for path in paths {
            let metadata = match fs::symlink_metadata(&path) {
                Ok(metadata) => metadata,
                Err(error) if error.kind() == io::ErrorKind::NotFound => continue,
                Err(error) => return Err(error),
            };
            if !metadata.is_file() {
                remove_file_if_present(&path)?;
                continue;
            }
            private_file(&path)?;
            group.bytes = group.bytes.saturating_add(metadata.len());
            let is_state = path
                .file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.ends_with(STATE_SUFFIX));
            if is_state {
                group.modified = metadata.modified().unwrap_or(UNIX_EPOCH);
                group.has_state = true;
            }
            group.paths.push(path);
        }
        Ok(group)
    }
}

#[cfg(all(test, unix))]
fn prune(dir: &Path, max_entries: usize) {
    prune_to_budget(dir, max_entries, u64::MAX, DirectoryMode::Private).unwrap();
}

#[cfg(test)]
mod error_split_tests;
#[cfg(all(test, unix))]
mod limits_tests;
#[cfg(all(test, target_os = "linux"))]
mod location_tests;

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::testkit::{TempDir, plan_of};
    use std::time::SystemTime;

    #[test]
    fn cache_identity_ignores_only_staging_transport() {
        let arguments = vec![
            "--kv".into(),
            "int8".into(),
            "--max-context".into(),
            "1048576".into(),
        ];
        assert_eq!(
            fingerprint(&arguments),
            "277cdaa872b86b15",
            "legacy cache identities must remain unchanged"
        );
        let mut staged = arguments.clone();
        staged.extend(["--slot-save-stage-path".into(), "/tmp/unique-stage".into()]);
        assert_eq!(fingerprint(&arguments), fingerprint(&staged));
        staged.extend(["--spec".into(), "3".into()]);
        assert_ne!(fingerprint(&arguments), fingerprint(&staged));
    }

    fn command(model: &Path) -> crate::launch::LaunchCommand {
        crate::launch::LaunchCommand {
            program: PathBuf::from("/nonexistent/llama-server"),
            args: vec!["-m".into(), model.display().to_string()],
            env: vec![],
            model_key: "model".into(),
            port: Port::from(8081),
            backend: crate::backend_kind::BackendKind::LlamaCpp,
            backend_label: "test".into(),
        }
    }

    fn saved_state(dir: &Path, key: &str, identity: &str) {
        fs::write(state_path(dir, key), [0; 16]).unwrap();
        fs::write(checkpoint_path(dir, key), [0; 16]).unwrap();
        fs::write(meta_path(dir, key), owned_metadata(key, identity)).unwrap();
    }

    fn owned_metadata(key: &str, identity: &str) -> String {
        serde_json::json!({
            "owner": OWNER, "model_key": key, "fingerprint": identity,
        })
        .to_string()
    }

    /// Inference Brain's own leftovers: sidecars whose state is gone.
    fn owned_orphan(dir: &Path, key: &str, checkpoint_bytes: usize) {
        fs::write(meta_path(dir, key), owned_metadata(key, "identity")).unwrap();
        fs::write(checkpoint_path(dir, key), vec![0; checkpoint_bytes]).unwrap();
    }

    fn slot_server(
        on_request: impl FnOnce(String) -> String + Send + 'static,
    ) -> (u16, std::thread::JoinHandle<()>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let thread = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            socket
                .set_read_timeout(Some(Duration::from_secs(2)))
                .unwrap();
            let body = on_request(crate::testkit::read_stream_request_text(&mut socket));
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            socket.write_all(response.as_bytes()).unwrap();
        });
        (port, thread)
    }

    #[test]
    fn prepare_enforces_existing_budget_and_removes_interrupted_metadata() {
        let scratch = TempDir::new("prepare-budget");
        let dir = scratch.path().to_path_buf();
        saved_state(&dir, "old", "old");
        owned_orphan(&dir, "orphan", 64);
        fs::write(dir.join("crashed.state.json.tmp"), [0; 64]).unwrap();
        fs::write(dir.join("crashed.state.json.tmp-123-4"), [0; 64]).unwrap();
        let mut config = settings(&dir);
        config.max_bytes = 1;
        let launch = prepare(config, &plan_of(&command(Path::new("/missing/model.gguf"))));
        assert!(launch.preparation_error().is_none());
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
    }

    fn relative_to_working_directory(path: &Path) -> PathBuf {
        let cwd = std::env::current_dir().unwrap();
        let mut relative = PathBuf::new();
        for _ in cwd
            .components()
            .filter(|part| matches!(part, std::path::Component::Normal(_)))
        {
            relative.push("..");
        }
        relative.join(path.strip_prefix("/").unwrap())
    }

    /// How a test spells `--slot-save-path`: `--slot-save-path=value` or the value as the next
    /// argument, and an absolute path or one relative to the working directory.
    #[derive(Clone, Copy)]
    struct Spelling {
        inline: bool,
        relative: bool,
    }

    #[test]
    fn prepare_uses_the_last_slot_save_path_for_budget_without_changing_its_mode() {
        for inline in [false, true] {
            for relative in [false, true] {
                assert_last_slot_save_path_wins(Spelling { inline, relative });
            }
        }
    }

    fn assert_last_slot_save_path_wins(spelling: Spelling) {
        let Spelling { inline, relative } = spelling;
        let scratch = TempDir::new(&format!("override-maintenance-{inline}-{relative}"));
        let dir = scratch.path().to_path_buf();
        let actual = dir.join("actual");
        fs::create_dir(&actual).unwrap();
        fs::set_permissions(&actual, fs::Permissions::from_mode(0o755)).unwrap();
        saved_state(&actual, "retained", "identity");
        saved_state(&actual, "oversized", "identity");
        fs::write(state_path(&actual, "oversized"), [0; 1024]).unwrap();
        owned_orphan(&actual, "orphan", 1024);
        let argument = if relative {
            relative_to_working_directory(&actual)
        } else {
            actual.clone()
        };
        let mut command = command(Path::new("/missing/model.gguf"));
        command.args.extend([
            "--slot-save-path".into(),
            dir.join("superseded").display().to_string(),
        ]);
        command.args.extend(if inline {
            vec![format!("--slot-save-path={}", argument.display())]
        } else {
            vec!["--slot-save-path".into(), argument.display().to_string()]
        });
        let mut config = settings(&dir.join("configured-default"));
        config.max_bytes = 256;
        let launch = prepare(config, &plan_of(&command));
        assert!(launch.preparation_error().is_none());
        assert!(launch.settings.dir.is_absolute());
        assert_eq!(
            launch.settings.dir.canonicalize().unwrap(),
            actual.canonicalize().unwrap()
        );
        assert!(!dir.join("configured-default").exists());
        assert!(!dir.join("superseded").exists());
        assert!(!state_path(&actual, "oversized").exists());
        assert!(!checkpoint_path(&actual, "orphan").exists());
        assert_eq!(mode_of(&actual), 0o755, "the operator's mode stands");
        for entry in fs::read_dir(&actual).unwrap() {
            assert_eq!(
                entry.unwrap().metadata().unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        command.args.extend([
            "--slot-save-path".into(),
            dir.join("later").display().to_string(),
        ]);
        assert_eq!(
            launch.settings.dir.canonicalize().unwrap(),
            actual.canonicalize().unwrap(),
            "launch captures its directory"
        );
    }

    #[test]
    fn effective_slot_save_path_is_used_by_real_save_and_restore_requests() {
        for inline in [false, true] {
            let scratch = TempDir::new(&format!("override-roundtrip-{inline}"));
            let dir = scratch.path().to_path_buf();
            let actual = dir.join("actual");
            let argument = relative_to_working_directory(&actual);
            let mut command = command(Path::new("/missing/model.gguf"));
            command.args.extend(if inline {
                vec![format!("--slot-save-path={}", argument.display())]
            } else {
                vec!["--slot-save-path".into(), argument.display().to_string()]
            });
            let mut launch = prepare(
                settings(&dir.join("configured-default")),
                &plan_of(&command),
            );
            let server_dir = actual.clone();
            let (port, server) = slot_server(move |request| {
                assert!(request.starts_with("POST /slots/0?action=save "));
                fs::create_dir_all(&server_dir).unwrap();
                fs::write(state_path(&server_dir, "model"), [0; 16]).unwrap();
                fs::write(checkpoint_path(&server_dir, "model"), [0; 16]).unwrap();
                "{\"n_written\":16}".into()
            });
            launch.port = Port::from(port);
            let saved = save_launch(&launch);
            server.join().unwrap();
            assert_eq!(saved.state, CacheState::Saved, "{saved:?}");
            assert!(meta_path(&actual, "model").is_file());
            for entry in fs::read_dir(&actual).unwrap() {
                assert_eq!(
                    entry.unwrap().metadata().unwrap().permissions().mode() & 0o777,
                    0o600
                );
            }
            let (port, server) = slot_server(move |request| {
                assert!(request.starts_with("POST /slots/0?action=restore "));
                assert!(request.contains("\"filename\":\"model.state\""));
                "{\"n_read\":16}".into()
            });
            launch.port = Port::from(port);
            let restored = restore_launch(&launch);
            server.join().unwrap();
            assert_eq!(restored.state, CacheState::Restored, "{restored:?}");
            assert_eq!(restored.bytes, 16);
            assert!(!dir.join("configured-default").exists());
        }
    }

    #[test]
    fn restore_enforces_lowered_budget_even_after_launch_preparation() {
        let scratch = TempDir::new("restore-budget");
        let dir = scratch.path().to_path_buf();
        let mut config = settings(&dir);
        config.max_bytes = 1;
        let launch = prepare(config, &plan_of(&command(Path::new("/missing/model.gguf"))));
        saved_state(&dir, "model", &launch.identity);
        owned_orphan(&dir, "orphan", 64);
        let outcome = restore_launch(&launch);
        assert_eq!(outcome.state, CacheState::Skipped, "{outcome:?}");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
    }

    #[test]
    fn prepare_and_restore_make_every_existing_sidecar_private() {
        let scratch = TempDir::new("existing-permissions");
        let dir = scratch.path().to_path_buf();
        let config = settings(&dir);
        saved_state(&dir, "retained", "identity");
        let launch = prepare(config, &plan_of(&command(Path::new("/missing/model.gguf"))));
        for path in [
            state_path(&dir, "retained"),
            meta_path(&dir, "retained"),
            checkpoint_path(&dir, "retained"),
        ] {
            assert_eq!(
                fs::metadata(&path).unwrap().permissions().mode() & 0o777,
                0o600
            );
            fs::set_permissions(&path, fs::Permissions::from_mode(0o666)).unwrap();
        }
        assert_eq!(restore_launch(&launch).state, CacheState::Skipped);
        for path in [
            state_path(&dir, "retained"),
            meta_path(&dir, "retained"),
            checkpoint_path(&dir, "retained"),
        ] {
            assert_eq!(
                fs::metadata(path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
    }

    #[test]
    fn launch_identity_captures_all_split_gguf_shards() {
        let scratch = TempDir::new("split-identity");
        let dir = scratch.path().to_path_buf();
        let first = dir.join("weights-00001-of-00003.gguf");
        let second = dir.join("weights-00002-of-00003.gguf");
        let third = dir.join("weights-00003-of-00003.gguf");
        fs::write(&first, b"one").unwrap();
        fs::write(&second, b"two").unwrap();
        let command = command(&first);
        let original = prepare(settings(&dir), &plan_of(&command));
        fs::write(&second, b"replacement").unwrap();
        let replaced = prepare(settings(&dir), &plan_of(&command));
        assert_ne!(original.identity, replaced.identity);
        fs::write(&third, b"three").unwrap();
        let completed = prepare(settings(&dir), &plan_of(&command));
        assert_ne!(replaced.identity, completed.identity);
        fs::remove_file(&second).unwrap();
        assert_ne!(
            completed.identity,
            prepare(settings(&dir), &plan_of(&command)).identity
        );
        assert_eq!(original.identity, original.clone().identity);
    }

    #[test]
    fn launch_identity_detects_replaced_adapter_and_auxiliary_weights() {
        for option in [
            "--lora",
            "--lora-scaled",
            "--control-vector",
            "--control-vector-scaled",
            "--model-vocoder",
            "--model-draft",
        ] {
            for inline in [false, true] {
                assert_replaced_weights_change_identity(option, inline);
            }
        }
    }

    fn assert_replaced_weights_change_identity(option: &str, inline: bool) {
        let scratch = TempDir::new(&format!(
            "auxiliary-{}-{inline}",
            option.trim_start_matches('-')
        ));
        let dir = scratch.path().to_path_buf();
        let weights = dir.join("auxiliary.gguf");
        fs::write(&weights, b"initial weights").unwrap();
        let mut command = command(Path::new("/missing/model.gguf"));
        command.args.extend(if inline {
            vec![format!("{option}={}", weights.display())]
        } else {
            vec![option.into(), weights.display().to_string()]
        });
        if option.ends_with("-scaled") {
            command.args.push("0.5".into());
        }
        let original = prepare(settings(&dir), &plan_of(&command));
        fs::write(&weights, b"replacement weights").unwrap();
        assert_ne!(
            original.identity,
            prepare(settings(&dir), &plan_of(&command)).identity,
            "{option} inline={inline}"
        );
    }

    #[test]
    fn successful_save_recovers_crashed_temporary_metadata_and_privates_sidecars() {
        let scratch = TempDir::new("save-crashed-metadata");
        let dir = scratch.path().to_path_buf();
        fs::write(dir.join("model.state.json.tmp"), b"interrupted metadata").unwrap();
        let server_dir = dir.clone();
        let (port, server) = slot_server(move |request| {
            assert!(request.starts_with("POST /slots/0?action=save "));
            fs::write(state_path(&server_dir, "model"), [0; 16]).unwrap();
            fs::write(checkpoint_path(&server_dir, "model"), [0; 16]).unwrap();
            "{\"n_written\":16}".into()
        });
        let outcome = save(&settings(&dir), "model", &[], Port::from(port));
        server.join().unwrap();
        assert_eq!(outcome.state, CacheState::Saved, "{outcome:?}");
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 3);
        for entry in fs::read_dir(&dir).unwrap() {
            assert_eq!(
                entry.unwrap().metadata().unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
    }

    #[test]
    fn failed_save_drops_partial_state_and_old_metadata_and_enforces_budget() {
        let scratch = TempDir::new("save-partial");
        let dir = scratch.path().to_path_buf();
        saved_state(&dir, "model", &fingerprint(&[]));
        let mut config = settings(&dir);
        config.max_bytes = 128;
        let server_dir = dir.clone();
        let (port, server) = slot_server(move |_| {
            let claim = read_metadata(&meta_path(&server_dir, "model")).unwrap();
            assert_eq!(
                claim.get("fingerprint"),
                None,
                "previous metadata must be invalid before overwrite"
            );
            assert!(
                inference_metadata(&claim),
                "the entry is claimed before the write"
            );
            fs::write(state_path(&server_dir, "model"), [0; 1024]).unwrap();
            owned_orphan(&server_dir, "orphan", 1024);
            "not valid JSON".into()
        });
        let outcome = save(&config, "model", &[], Port::from(port));
        server.join().unwrap();
        assert_eq!(outcome.state, CacheState::Failed);
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
    }

    #[test]
    fn prepare_never_follows_cache_sidecar_symlinks() {
        let scratch = TempDir::new("symlink-cache");
        let dir = scratch.path().to_path_buf();
        let target = dir.join("outside");
        fs::write(&target, b"not cache data").unwrap();
        fs::set_permissions(&target, fs::Permissions::from_mode(0o644)).unwrap();
        std::os::unix::fs::symlink(&target, state_path(&dir, "model")).unwrap();
        fs::write(
            meta_path(&dir, "model"),
            owned_metadata("model", "identity"),
        )
        .unwrap();
        let launch = prepare(
            settings(&dir),
            &plan_of(&command(Path::new("/missing/model.gguf"))),
        );
        assert!(launch.preparation_error().is_none());
        assert!(!state_path(&dir, "model").exists());
        assert!(!meta_path(&dir, "model").exists());
        assert_eq!(fs::read(&target).unwrap(), b"not cache data");
        assert_eq!(
            fs::metadata(target).unwrap().permissions().mode() & 0o777,
            0o644
        );
    }

    /// A restore answer with contradicting lengths is not trusted: the outcome is a failure
    /// and, like every refused restore, it drops the state it could not use.
    #[test]
    fn slot_cache_restore_rejects_conflicting_content_length() {
        let scratch = TempDir::new("restore-conflicting-length");
        let dir = scratch.path().to_path_buf();
        let mut launch = prepare(
            settings(&dir),
            &plan_of(&command(Path::new("/missing/model.gguf"))),
        );
        let server_dir = dir.clone();
        let (port, server) = slot_server(move |_| {
            fs::write(state_path(&server_dir, "model"), [0; 16]).unwrap();
            fs::write(checkpoint_path(&server_dir, "model"), [0; 16]).unwrap();
            "{\"n_written\":16}".into()
        });
        launch.port = Port::from(port);
        assert_eq!(save_launch(&launch).state, CacheState::Saved);
        server.join().unwrap();
        let conflicting = crate::testkit::serve_once(vec![
            b"HTTP/1.1 200 OK\r\nContent-Length: 13\r\ncontent-length: 14\r\nConnection: close\r\n\r\n{\"n_read\":16}"
                .to_vec(),
        ]);
        launch.port = Port::from(conflicting.port);

        let outcome = restore_launch(&launch);

        assert_eq!(outcome.state, CacheState::Failed, "{outcome:?}");
        assert_eq!(
            outcome.detail.as_deref(),
            Some("conflicting Content-Length headers: 13 and 14")
        );
        assert!(!state_path(&dir, "model").exists());
    }

    #[test]
    fn matching_saved_launch_restores_after_port_change() {
        let scratch = TempDir::new("restore-success");
        let dir = scratch.path().to_path_buf();
        let mut launch = prepare(
            settings(&dir),
            &plan_of(&command(Path::new("/missing/model.gguf"))),
        );
        let server_dir = dir;
        let (port, server) = slot_server(move |_| {
            fs::write(state_path(&server_dir, "model"), [0; 16]).unwrap();
            fs::write(checkpoint_path(&server_dir, "model"), [0; 16]).unwrap();
            "{\"n_written\":16}".into()
        });
        launch.port = Port::from(port);
        assert_eq!(save_launch(&launch).state, CacheState::Saved);
        server.join().unwrap();
        let (port, server) = slot_server(move |request| {
            assert!(request.starts_with("POST /slots/0?action=restore "));
            assert!(request.contains("\"filename\":\"model.state\""));
            "{\"n_read\":16}".into()
        });
        launch.port = Port::from(port);
        let outcome = restore_launch(&launch);
        server.join().unwrap();
        assert_eq!(outcome.state, CacheState::Restored, "{outcome:?}");
        assert_eq!(outcome.bytes, 16);
    }

    #[test]
    fn restore_rejects_metadata_from_a_colliding_sanitized_model_key() {
        let scratch = TempDir::new("colliding-key");
        let dir = scratch.path().to_path_buf();
        assert_eq!(state_file_name("model/a"), state_file_name("model_a"));
        saved_state(&dir, "model/a", &fingerprint(&[]));
        let outcome = restore(&settings(&dir), "model_a", &[], Port::from(1));
        assert_eq!(outcome.state, CacheState::Skipped, "{outcome:?}");
        assert_eq!(outcome.detail.as_deref(), Some("model identity changed"));
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
    }

    #[test]
    fn metadata_write_failure_removes_only_its_own_temporary_file() {
        let scratch = TempDir::new("metadata-write-failure");
        let dir = scratch.path().to_path_buf();
        let destination = meta_path(&dir, "model");
        fs::create_dir(&destination).unwrap();
        assert!(write_metadata(&destination, &serde_json::json!({})).is_err());
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        assert!(destination.is_dir());
    }

    #[test]
    fn prepare_reports_maintenance_failure_without_removing_unrelated_directory() {
        let scratch = TempDir::new("maintenance-error");
        let dir = scratch.path().to_path_buf();
        let unexpected = state_path(&dir, "model");
        fs::create_dir(&unexpected).unwrap();
        fs::write(unexpected.join("keep"), b"not a cache file").unwrap();
        let launch = prepare(
            settings(&dir),
            &plan_of(&command(Path::new("/missing/model.gguf"))),
        );
        assert!(matches!(
            launch.preparation_error(),
            Some(CacheError::Directory(DirectoryError::Maintain { .. }))
        ));
        assert!(save_launch(&launch).is_failure());
        assert!(restore_launch(&launch).is_failure());
        assert_eq!(
            fs::read(unexpected.join("keep")).unwrap(),
            b"not a cache file"
        );
    }

    #[test]
    fn prepare_and_save_leave_an_unrelated_directory_alone_in_an_operator_directory() {
        let scratch = TempDir::new("unrelated-directory-operator");
        let dir = scratch.path().to_path_buf();
        let shared = dir.join("shared");
        fs::create_dir(&shared).unwrap();
        let unexpected = state_path(&shared, "model");
        fs::create_dir(&unexpected).unwrap();
        fs::write(unexpected.join("keep"), b"not a cache file").unwrap();
        let mut command = command(Path::new("/missing/model.gguf"));
        command
            .args
            .extend(["--slot-save-path".into(), shared.display().to_string()]);
        let launch = prepare(settings(&dir.join("default")), &plan_of(&command));
        assert!(launch.preparation_error().is_none());
        let saved = save_launch(&launch);
        assert_eq!(saved.state, CacheState::Skipped, "{saved:?}");
        assert!(
            saved
                .detail
                .as_deref()
                .unwrap()
                .contains("not written by inference")
        );
        assert_eq!(restore_launch(&launch).state, CacheState::Skipped);
        assert_eq!(
            fs::read(unexpected.join("keep")).unwrap(),
            b"not a cache file"
        );
    }

    /// The leftover of a save main interrupted mid-write: a state with no
    /// sidecar. Inference Brain's own directory reclaims it; an operator's keeps it.
    #[test]
    fn metadata_less_state_is_reclaimed_only_in_inference_own_directory() {
        let scratch = TempDir::new("metadata-less-state");
        let dir = scratch.path().to_path_buf();
        let default = dir.join("default");
        let shared = dir.join("shared");
        for directory in [&default, &shared] {
            fs::create_dir(directory).unwrap();
            fs::write(state_path(directory, "model"), [0; 1024]).unwrap();
            fs::write(checkpoint_path(directory, "model"), [0; 1024]).unwrap();
        }
        let mut config = settings(&default);
        config.max_bytes = 512;

        let own = prepare(
            config.clone(),
            &plan_of(&command(Path::new("/missing/model.gguf"))),
        );
        assert!(own.preparation_error().is_none());
        assert_eq!(
            fs::read_dir(&default).unwrap().count(),
            0,
            "inference' own directory counts the leftover against the budget"
        );

        let mut shared_launch = command(Path::new("/missing/model.gguf"));
        shared_launch
            .args
            .extend(["--slot-save-path".into(), shared.display().to_string()]);
        let operator = prepare(config, &plan_of(&shared_launch));
        assert!(operator.preparation_error().is_none());
        assert!(state_path(&shared, "model").is_file());
        assert!(checkpoint_path(&shared, "model").is_file());
        let outcome = restore_launch(&operator);
        assert_eq!(
            outcome.detail.as_deref(),
            Some("model.state was not written by inference")
        );
        assert!(state_path(&shared, "model").is_file());

        // Within budget, inference' own leftover survives the prune but not the
        // restore that finds it unverifiable.
        fs::write(state_path(&default, "model"), [0; 16]).unwrap();
        let own = prepare(
            settings(&default),
            &plan_of(&command(Path::new("/missing/model.gguf"))),
        );
        assert!(state_path(&default, "model").is_file());
        let outcome = restore_launch(&own);
        assert_eq!(outcome.detail.as_deref(), Some("missing metadata"));
        assert_eq!(fs::read_dir(&default).unwrap().count(), 0);
    }

    #[test]
    fn temporary_metadata_cleanup_preserves_model_keys_containing_its_marker() {
        let scratch = TempDir::new("temporary-marker-key");
        let dir = scratch.path().to_path_buf();
        let key = "model.state.json.tmp-123-4";
        saved_state(&dir, key, "identity");
        let launch = prepare(
            settings(&dir),
            &plan_of(&command(Path::new("/missing/model.gguf"))),
        );
        assert!(launch.preparation_error().is_none());
        assert!(state_path(&dir, key).exists());
        assert!(meta_path(&dir, key).exists());
        assert!(checkpoint_path(&dir, key).exists());
    }

    #[test]
    fn successful_http_save_still_discards_the_complete_entry_above_budget() {
        let scratch = TempDir::new("save-too-large");
        let dir = scratch.path().to_path_buf();
        let mut config = settings(&dir);
        config.max_bytes = 100;
        let server_dir = dir.clone();
        let (port, server) = slot_server(move |_| {
            fs::write(state_path(&server_dir, "model"), [0; 64]).unwrap();
            fs::write(checkpoint_path(&server_dir, "model"), [0; 64]).unwrap();
            "{\"n_written\":64}".into()
        });
        let outcome = save(&config, "model", &[], Port::from(port));
        server.join().unwrap();
        assert_eq!(outcome.state, CacheState::Skipped);
        assert_eq!(
            outcome.detail.as_deref(),
            Some("saved state exceeds cache budget")
        );
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
    }

    /// A state a manually run llama-server (or another tool) wrote: no
    /// Inference Brain metadata, world-readable, larger than any budget in the test.
    fn foreign_state(dir: &Path, key: &str, with_checkpoint: bool) -> Vec<PathBuf> {
        let mut files = vec![state_path(dir, key)];
        if with_checkpoint {
            files.push(checkpoint_path(dir, key));
        }
        for path in &files {
            fs::write(path, [7; 4096]).unwrap();
            fs::set_permissions(path, fs::Permissions::from_mode(0o644)).unwrap();
        }
        files
    }

    #[test]
    fn prepare_leaves_files_it_did_not_write_alone_in_a_shared_slot_directory() {
        let scratch = TempDir::new("shared-directory");
        let dir = scratch.path().to_path_buf();
        let shared = dir.join("shared");
        fs::create_dir(&shared).unwrap();
        fs::set_permissions(&shared, fs::Permissions::from_mode(0o755)).unwrap();
        let mut foreign = foreign_state(&shared, "manual", true);
        foreign.extend(foreign_state(&shared, "lonely-checkpoint", true).split_off(1));
        fs::remove_file(state_path(&shared, "lonely-checkpoint")).unwrap();
        foreign.extend(foreign_state(&shared, "other-tool", false));
        let other_metadata = meta_path(&shared, "other-tool");
        fs::write(&other_metadata, r#"{"saved_by":"another tool"}"#).unwrap();
        fs::set_permissions(&other_metadata, fs::Permissions::from_mode(0o644)).unwrap();
        foreign.push(other_metadata);
        for (index, key) in ["older", "newer"].iter().enumerate() {
            saved_state(&shared, key, "identity");
            let file = fs::File::options()
                .write(true)
                .open(state_path(&shared, key))
                .unwrap();
            file.set_modified(SystemTime::now() + Duration::from_secs(index as u64 + 1))
                .unwrap();
        }
        let mut command = command(Path::new("/missing/model.gguf"));
        command
            .args
            .extend(["--slot-save-path".into(), shared.display().to_string()]);
        let mut config = settings(&dir.join("default"));
        config.max_entries = 1;

        let launch = prepare(config, &plan_of(&command));

        assert!(launch.preparation_error().is_none());
        assert_eq!(
            mode_of(&shared),
            0o755,
            "an operator directory keeps its mode"
        );
        for path in &foreign {
            assert!(path.is_file(), "{} must survive", path.display());
            assert_eq!(mode_of(path), 0o644, "{} keeps its mode", path.display());
        }
        assert_eq!(fs::read(state_path(&shared, "manual")).unwrap(), [7; 4096]);
        assert!(
            !state_path(&shared, "older").exists(),
            "inference' own budget still applies"
        );
        assert!(state_path(&shared, "newer").is_file());
        assert_eq!(mode_of(&state_path(&shared, "newer")), 0o600);
    }

    #[test]
    fn save_refuses_to_overwrite_a_state_inference_did_not_write() {
        let scratch = TempDir::new("save-foreign");
        let dir = scratch.path().to_path_buf();
        foreign_state(&dir, "model", false);
        // port 1 never answers: a refusal must come before any request.
        let outcome = save_identity(
            &settings(&dir),
            "model",
            &fingerprint(&[]),
            SlotTarget::bare(Port::from(1)),
            DirectoryMode::Preserve,
        );
        assert_eq!(outcome.state, CacheState::Skipped, "{outcome:?}");
        assert!(
            outcome
                .detail
                .as_deref()
                .unwrap()
                .contains("not written by inference"),
            "{outcome:?}"
        );
        assert_eq!(fs::read(state_path(&dir, "model")).unwrap(), [7; 4096]);
        assert_eq!(mode_of(&state_path(&dir, "model")), 0o644);
    }

    fn mode_of(path: &Path) -> u32 {
        fs::metadata(path).unwrap().permissions().mode() & 0o777
    }

    #[test]
    fn maintain_keeps_the_cache_when_the_directory_refuses_chmod() {
        let scratch = TempDir::new("chmod-unsupported");
        let dir = scratch.path().to_path_buf();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
        saved_state(&dir, "model", "identity");
        maintain(&settings(&dir), DirectoryMode::Unsupported).unwrap();
        assert_eq!(
            mode_of(&dir),
            0o755,
            "a refused chmod leaves the mode alone"
        );
        assert!(
            state_path(&dir, "model").is_file(),
            "the entry stays usable"
        );
    }

    #[test]
    fn prepare_reports_a_directory_that_cannot_be_created() {
        let scratch = TempDir::new("uncreatable");
        let dir = scratch.path().to_path_buf();
        let blocker = dir.join("file");
        fs::write(&blocker, b"not a directory").unwrap();
        let launch = prepare(
            settings(&blocker.join("cache")),
            &plan_of(&command(Path::new("/missing/model.gguf"))),
        );
        assert!(matches!(
            launch.preparation_error(),
            Some(CacheError::Directory(
                DirectoryError::CreateDirectory { .. }
            ))
        ));
        assert!(
            launch.strips_slot_save_path(),
            "Inference Brain's own flag goes"
        );
        assert!(save_launch(&launch).is_failure());
        assert!(restore_launch(&launch).is_failure());
    }

    /// An empty `prompt_cache_dir` makes Inference Brain inject `--slot-save-path ""`;
    /// that flag is still Inference Brain's own and goes, so the server starts cold.
    #[test]
    fn prepare_strips_an_injected_empty_slot_save_path() {
        let mut command = command(Path::new("/missing/model.gguf"));
        command
            .args
            .extend(["--slot-save-path".into(), String::new()]);
        let launch = prepare(settings(Path::new("")), &plan_of(&command));
        let error = launch.preparation_error().unwrap();
        assert!(
            matches!(
                error,
                CacheError::Directory(DirectoryError::SlotSavePathNeedsDirectory)
            ),
            "{error}"
        );
        assert!(
            launch.strips_slot_save_path(),
            "Inference Brain injected it"
        );
    }

    #[test]
    fn maintain_reports_a_directory_that_is_not_writable() {
        if crate::platform::fs::is_root() {
            return; // root writes anywhere; the check cannot trip
        }
        let scratch = TempDir::new("unwritable");
        let dir = scratch.path().to_path_buf();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o500)).unwrap();
        // Inference Brain's own directory is made private first, which also makes it
        // writable; only a mode it cannot set leaves the check to trip.
        let error = maintain(&settings(&dir), DirectoryMode::Unsupported).unwrap_err();
        assert!(
            matches!(
                error,
                CacheError::Directory(DirectoryError::NotWritable { .. })
            ),
            "{error}"
        );
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o700)).unwrap();
        assert_eq!(
            fs::read_dir(&dir).unwrap().count(),
            0,
            "the probe leaves nothing"
        );
    }

    #[test]
    fn writability_probe_leaves_no_file_and_its_leftover_is_swept() {
        let scratch = TempDir::new("write-probe");
        let dir = scratch.path().to_path_buf();
        assert!(probe_writable(&dir).is_ok());
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
        fs::write(dir.join(".write-probe.state.json.tmp-1-2-3"), b"").unwrap();
        maintain(&settings(&dir), DirectoryMode::Preserve).unwrap();
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
    }

    fn settings(dir: &Path) -> PromptCacheSettings {
        PromptCacheSettings {
            enabled: true,
            dir: dir.to_path_buf(),
            timeout: Duration::from_millis(200),
            max_entries: 2,
            max_bytes: 16 * 1024 * 1024 * 1024,
        }
    }

    #[test]
    fn launch_identity_is_captured_and_detects_replaced_artifacts() {
        let scratch = TempDir::new("identity");
        let dir = scratch.path().to_path_buf();
        let runtime = dir.join("server");
        let model = dir.join("model.gguf");
        fs::write(&runtime, b"runtime").unwrap();
        fs::write(&model, b"model").unwrap();
        let mut command = crate::launch::LaunchCommand {
            program: runtime.clone(),
            args: vec![
                "-m".into(),
                model.display().to_string(),
                "-c".into(),
                "4096".into(),
            ],
            env: vec![],
            model_key: "model".into(),
            port: Port::from(8081),
            backend: crate::backend_kind::BackendKind::LlamaCpp,
            backend_label: "test".into(),
        };
        let original = prepare(settings(&dir), &plan_of(&command));
        command
            .args
            .extend(["--port=8082".into(), "--temp=0.3".into()]);
        assert_eq!(
            original.identity,
            prepare(settings(&dir), &plan_of(&command)).identity
        );
        fs::write(&model, b"different weights").unwrap();
        let replaced_model = prepare(settings(&dir), &plan_of(&command));
        assert_ne!(original.identity, replaced_model.identity);
        fs::write(&runtime, b"different runtime").unwrap();
        assert_ne!(
            replaced_model.identity,
            prepare(settings(&dir), &plan_of(&command)).identity
        );
        assert_eq!(original.identity, original.clone().identity);
        assert_eq!(
            fs::metadata(&dir).unwrap().permissions().mode() & 0o777,
            0o700
        );
    }

    #[test]
    fn byte_budget_includes_checkpoints_metadata_and_orphans() {
        let scratch = TempDir::new("bytes");
        let dir = scratch.path().to_path_buf();
        let metadata = owned_metadata("model", "identity");
        let total = (10 + 20 + metadata.len()) as u64;
        fs::write(state_path(&dir, "model"), [0; 10]).unwrap();
        fs::write(meta_path(&dir, "model"), &metadata).unwrap();
        fs::write(checkpoint_path(&dir, "model"), [0; 20]).unwrap();
        owned_orphan(&dir, "orphan", 1);
        prune_to_budget(&dir, 10, total - 1, DirectoryMode::Private).unwrap();
        assert!(fs::read_dir(&dir).unwrap().next().is_none());
        fs::write(state_path(&dir, "model"), [0; 10]).unwrap();
        fs::write(meta_path(&dir, "model"), &metadata).unwrap();
        fs::write(checkpoint_path(&dir, "model"), [0; 20]).unwrap();
        prune_to_budget(&dir, 10, total, DirectoryMode::Private).unwrap();
        assert!(state_path(&dir, "model").exists());
        assert!(checkpoint_path(&dir, "model").exists());
    }

    #[test]
    fn disabled_cache_skips_without_touching_disk() {
        let scratch = TempDir::new("disabled");
        let dir = scratch.path().to_path_buf();
        let mut config = settings(&dir);
        config.enabled = false;
        config.dir = dir.join("missing");
        let outcome = save(&config, "model", &[], Port::from(1));
        assert_eq!(outcome.state, CacheState::Skipped);
        assert!(!config.dir.exists());
    }

    #[test]
    fn restore_skips_when_no_state_was_saved() {
        let scratch = TempDir::new("empty");
        let dir = scratch.path().to_path_buf();
        let outcome = restore(&settings(&dir), "model", &[], Port::from(1));
        assert_eq!(outcome.state, CacheState::Skipped);
        assert_eq!(outcome.detail.as_deref(), Some("no saved state"));
    }

    #[test]
    fn restore_drops_state_whose_launch_arguments_changed() {
        let scratch = TempDir::new("stale");
        let dir = scratch.path().to_path_buf();
        let config = settings(&dir);
        fs::write(state_path(&dir, "model"), b"state").unwrap();
        fs::write(
            meta_path(&dir, "model"),
            owned_metadata("model", &fingerprint(&["-c".to_string()])),
        )
        .unwrap();

        let outcome = restore(&config, "model", &["-c2".to_string()], Port::from(1));

        assert_eq!(outcome.state, CacheState::Skipped);
        assert_eq!(outcome.detail.as_deref(), Some("launch arguments changed"));
        assert!(!state_path(&dir, "model").exists());
    }

    #[test]
    fn restore_drops_state_without_metadata() {
        let scratch = TempDir::new("nometa");
        let dir = scratch.path().to_path_buf();
        fs::write(state_path(&dir, "model"), b"state").unwrap();

        let outcome = restore(&settings(&dir), "model", &[], Port::from(1));

        assert_eq!(outcome.detail.as_deref(), Some("missing metadata"));
        assert!(!state_path(&dir, "model").exists());
    }

    #[test]
    fn restore_leaves_a_state_without_inference_metadata_alone_in_an_operator_directory() {
        let scratch = TempDir::new("nometa-operator");
        let dir = scratch.path().to_path_buf();
        fs::write(state_path(&dir, "model"), b"state").unwrap();

        let outcome = restore_identity(
            &settings(&dir),
            "model",
            &fingerprint(&[]),
            Port::from(1),
            DirectoryMode::Preserve,
        );

        assert_eq!(outcome.state, CacheState::Skipped);
        assert_eq!(
            outcome.detail.as_deref(),
            Some("model.state was not written by inference")
        );
        assert_eq!(fs::read(state_path(&dir, "model")).unwrap(), b"state");
    }

    #[test]
    fn restore_discards_an_interrupted_save_of_its_own() {
        let scratch = TempDir::new("interrupted-save");
        let dir = scratch.path().to_path_buf();
        fs::write(state_path(&dir, "model"), b"partial").unwrap();
        fs::write(
            meta_path(&dir, "model"),
            serde_json::json!({ "owner": OWNER, "model_key": "model" }).to_string(),
        )
        .unwrap();

        let outcome = restore(&settings(&dir), "model", &[], Port::from(1));

        assert_eq!(outcome.detail.as_deref(), Some("interrupted save"));
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
    }

    #[test]
    fn metadata_from_a_release_before_the_owner_marker_is_still_inference_owned() {
        let scratch = TempDir::new("legacy-metadata");
        let dir = scratch.path().to_path_buf();
        fs::write(state_path(&dir, "model"), b"state").unwrap();
        fs::write(
            meta_path(&dir, "model"),
            serde_json::json!({
                "model_key": "model", "fingerprint": "stale", "saved_at_ms": 0, "bytes": 5,
            })
            .to_string(),
        )
        .unwrap();

        let outcome = restore(&settings(&dir), "model", &[], Port::from(1));

        assert_eq!(outcome.detail.as_deref(), Some("launch arguments changed"));
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 0);
    }

    #[test]
    fn prepare_reports_an_operator_directory_that_is_not_writable() {
        if crate::platform::fs::is_root() {
            return; // root writes anywhere; the check cannot trip
        }
        let scratch = TempDir::new("unwritable-operator");
        let dir = scratch.path().to_path_buf();
        let cache = dir.join("cache");
        fs::create_dir(&cache).unwrap();
        fs::set_permissions(&cache, fs::Permissions::from_mode(0o500)).unwrap();
        let mut command = command(Path::new("/missing/model.gguf"));
        command
            .args
            .extend(["--slot-save-path".into(), cache.display().to_string()]);
        let launch = prepare(settings(&dir.join("default")), &plan_of(&command));
        let error = launch.preparation_error().unwrap();
        assert!(
            matches!(
                error,
                CacheError::Directory(DirectoryError::NotWritable { .. })
            ),
            "{error}"
        );
        assert!(!launch.strips_slot_save_path(), "the operator's flag stays");
        assert_eq!(mode_of(&cache), 0o500, "the operator's mode stands");
        assert!(save_launch(&launch).is_failure());
        assert!(restore_launch(&launch).is_failure());
        fs::set_permissions(&cache, fs::Permissions::from_mode(0o700)).unwrap();
    }

    #[test]
    fn prune_keeps_the_newest_states_with_their_sidecars() {
        let scratch = TempDir::new("prune");
        let dir = scratch.path().to_path_buf();
        for (index, key) in ["oldest", "middle", "newest"].iter().enumerate() {
            fs::write(state_path(&dir, key), b"state").unwrap();
            fs::write(meta_path(&dir, key), owned_metadata(key, "identity")).unwrap();
            fs::write(checkpoint_path(&dir, key), b"ckpt").unwrap();
            // distinct mtimes without sleeping the test suite
            let when = SystemTime::now() + Duration::from_secs(index as u64 + 1);
            let file = fs::File::options()
                .write(true)
                .open(state_path(&dir, key))
                .unwrap();
            file.set_modified(when).unwrap();
        }

        prune(&dir, 2);

        assert!(!state_path(&dir, "oldest").exists());
        assert!(!meta_path(&dir, "oldest").exists());
        assert!(!checkpoint_path(&dir, "oldest").exists());
        assert!(state_path(&dir, "middle").exists());
        assert!(state_path(&dir, "newest").exists());
    }

    #[test]
    fn save_reports_failure_when_no_server_answers() {
        let scratch = TempDir::new("noserver");
        let dir = scratch.path().to_path_buf();
        // port 1 is privileged and never bound by a model server
        let outcome = save(&settings(&dir), "model", &[], Port::from(1));
        assert!(outcome.is_failure());
    }
}
