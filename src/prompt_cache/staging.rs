//! One parent checkpoint: native capture finishes in tmpfs before teardown;
//! only the durable copy overlaps the replacement's GPU startup.

use super::{
    CacheError, CacheLaunch, CacheState, Duration, Instant, MAX_RESPONSE_BYTES, OWNER, Path,
    PathBuf, PromptCacheOutcome, Read, SaveError, SlotCacheError, StagingError, WritebackError,
    checkpoint_path, entry_present, fs, inference_metadata, inference_owns, io, maintain,
    meta_path, post_slot_action, private_file, read_metadata, remove_file_if_present, save_launch,
    state_path, write_metadata,
};
#[cfg(unix)]
use super::{DirBuilderExt, PermissionsExt};
#[cfg(unix)]
use crate::backend_kind::BackendKind;
#[cfg(unix)]
use crate::backend_kind::features::{Anchor, Feature, FeatureState};
#[cfg(all(test, unix))]
use crate::backend_kind::features::{Detect, FeatureDecl};
#[cfg(unix)]
use crate::backend_kind::strata_knobs::{ENGINE_BUILD, STAGED_CAPTURE};
#[cfg(unix)]
use crate::backends::builds::{Found, evaluate};
#[cfg(unix)]
use crate::config::BackendRuntime;
use crate::platform;
#[cfg(target_os = "linux")]
use crate::platform::fs::FilesystemKind;
use crate::units::{Mib, Pid};
use std::io::{Seek, SeekFrom};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use std::thread::JoinHandle;

const STAGED_FILENAME: &str = "inference-writeback.state";
const GIB: u64 = 1024 * 1024 * 1024;
// Strata 0.1.44 Swift: 48 layers, 12 QSA, INT8, MTP4. Includes
// live+deepest checkpoint IDs, at most N image identities in each, recurrent
// state, rounded KV, pooled spare rows, headers and all vector count fields.
const GEOMETRY: [i64; 18] = [
    2560, 48, 4, 128, 16, 48, 4, 10240, 6144, 24, 2, 256, 4, 128, 4, 320, 512, 640,
];

#[derive(Debug)]
pub(super) struct StageDirectory {
    path: PathBuf,
    bound: u64,
    disk_reserve: u64,
    context: u64,
    /// `version` of the checkout whose sources passed `qualified_sources`; the
    /// running engine must report the same one before a capture is staged.
    engine: String,
}
impl Drop for StageDirectory {
    fn drop(&mut self) {
        // Only this create_new launch directory belongs to us. Never sweep the
        // configured root or another launch's files.
        // best effort: a leftover launch directory is under tmpfs and swept on reboot
        let _ = fs::remove_dir_all(&self.path);
    }
}

pub(crate) enum Capture {
    Complete(PromptCacheOutcome),
    Staged(StagedCacheSave),
}

pub(crate) struct StagedCacheSave {
    launch: CacheLaunch,
    source: fs::File,
    bytes: u64,
    started: Instant,
    counter_detail: Option<String>,
}

#[derive(Debug)]
pub(crate) struct PendingCacheWrite {
    pub model_key: String,
    cancel: Arc<AtomicBool>,
    worker: Option<JoinHandle<PromptCacheOutcome>>,
    deadline: Instant,
}
impl PendingCacheWrite {
    pub(crate) fn finished(&self) -> bool {
        self.worker.as_ref().is_none_or(JoinHandle::is_finished)
    }
    /// Wait for the launch's configured grace period, then request cooperative
    /// cancellation between chunks. Always join: kernel I/O cannot be forcibly
    /// interrupted safely, and quitting must never detach a checkpoint writer.
    pub(crate) fn finish(mut self, shutting_down: bool) -> PromptCacheOutcome {
        if shutting_down {
            self.cancel.store(true, Ordering::Release);
        }
        while !self.finished() && Instant::now() < self.deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        if !self.finished() {
            self.cancel.store(true, Ordering::Release);
        }
        // `finish` consumes the write and only it takes the worker, so `None` is a phase bug:
        // report it as a failed save rather than panic the thread that holds the Supervisor lock.
        match self.worker.take() {
            Some(worker) => worker.join().unwrap_or_else(|_| {
                PromptCacheOutcome::failed(CacheError::Save(SaveError::WritebackWorkerPanicked))
            }),
            None => {
                PromptCacheOutcome::failed(CacheError::Save(SaveError::WritebackWorkerCollected))
            }
        }
    }
}
impl Drop for PendingCacheWrite {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
        if let Some(worker) = self.worker.take() {
            // best effort: Drop cannot report, and a panicking writer already printed its panic
            let _ = worker.join();
        }
    }
}

impl StagedCacheSave {
    pub(crate) fn outcome(&self) -> PromptCacheOutcome {
        PromptCacheOutcome {
            state: CacheState::Staged,
            bytes: self.bytes,
            duration_ms: self.started.elapsed().as_millis(),
            detail: self.counter_detail.clone(),
        }
    }
    pub(crate) fn start(self) -> PendingCacheWrite {
        let model_key = self.launch.model_key.clone();
        let deadline = Instant::now() + self.launch.timeout();
        let cancel = Arc::new(AtomicBool::new(false));
        let worker_cancel = Arc::clone(&cancel);
        let worker = std::thread::spawn(move || self.commit(&worker_cancel));
        PendingCacheWrite {
            model_key,
            cancel,
            worker: Some(worker),
            deadline,
        }
    }
    fn commit(self, cancel: &AtomicBool) -> PromptCacheOutcome {
        self.commit_with_metadata(cancel, write_metadata)
    }
    fn commit_with_metadata(
        mut self,
        cancel: &AtomicBool,
        publish: impl FnOnce(&Path, &serde_json::Value) -> io::Result<()>,
    ) -> PromptCacheOutcome {
        if platform::machine::memory_available()
            .is_none_or(|available| available < 3 * GIB + 16 * 1024 * 1024)
        {
            return PromptCacheOutcome::failed(CacheError::Save(SaveError::WritebackNeedsMemory));
        }
        let metadata = serde_json::json!({
            "owner": OWNER, "model_key": self.launch.model_key,
            "fingerprint": self.launch.identity, "saved_at_ms": crate::clock::unix_ms(), "bytes": self.bytes,
        });
        if self.bytes.saturating_add(metadata.to_string().len() as u64)
            > self.launch.settings.max_bytes
        {
            return PromptCacheOutcome {
                state: CacheState::Skipped,
                bytes: self.bytes,
                duration_ms: self.started.elapsed().as_millis(),
                detail: Some(
                    "captured state exceeds cache budget; previous durable parent retained".into(),
                ),
            };
        }
        let result = self.publish_durable_copy(cancel, publish, &metadata);
        PromptCacheOutcome {
            state: if result.is_ok() {
                CacheState::Saved
            } else {
                CacheState::Failed
            },
            bytes: self.bytes,
            duration_ms: self.started.elapsed().as_millis(),
            detail: result
                .err()
                .map(|error| error.to_string())
                .or(self.counter_detail),
        }
    }
    /// Copies the captured checkpoint over the cache entry and publishes its metadata. Any
    /// failure after the copy landed takes the identity back, so new bytes are never
    /// authorized by the previous save's metadata.
    fn publish_durable_copy(
        &mut self,
        cancel: &AtomicBool,
        publish: impl FnOnce(&Path, &serde_json::Value) -> io::Result<()>,
        metadata: &serde_json::Value,
    ) -> Result<(), CacheError> {
        // No maintain/prune before publication: the previous good durable
        // parent stays usable if the new copy fails or is cancelled.
        let destination = state_path(&self.launch.settings.dir, &self.launch.model_key);
        if entry_present(&self.launch.settings.dir, &self.launch.model_key)
            && !inference_owns(
                &meta_path(&self.launch.settings.dir, &self.launch.model_key),
                self.launch.directory_mode,
            )
        {
            return Err(CacheError::Writeback(WritebackError::DestinationNotOwned));
        }
        if let Err(error) =
            crate::cache_writeback::copy_atomic(&mut self.source, &destination, cancel)
        {
            if error.published() {
                self.invalidate_published_identity()?;
            }
            return Err(CacheError::Writeback(WritebackError::Writeback(error)));
        }
        // The rename is the commit boundary. From here cancellation cannot
        // leave complete new bytes authorized by a preceding identity.
        if let Err(error) = publish(
            &meta_path(&self.launch.settings.dir, &self.launch.model_key),
            metadata,
        ) {
            self.invalidate_published_identity()?;
            return Err(CacheError::Writeback(WritebackError::PublishCacheMetadata(
                error,
            )));
        }
        // Strata has one self-contained native file, unlike llama.cpp.
        remove_file_if_present(&checkpoint_path(
            &self.launch.settings.dir,
            &self.launch.model_key,
        ))
        .map_err(WritebackError::RemoveObsoleteSidecar)?;
        maintain(&self.launch.settings, self.launch.directory_mode)?;
        Ok(())
    }
    fn invalidate_published_identity(&self) -> Result<(), CacheError> {
        let path = meta_path(&self.launch.settings.dir, &self.launch.model_key);
        if read_metadata(&path).is_some_and(|meta| {
            inference_metadata(&meta)
                && meta["model_key"].as_str() == Some(self.launch.model_key.as_str())
                && meta["fingerprint"].as_str() == Some(self.launch.identity.as_str())
        }) {
            remove_file_if_present(&path).map_err(WritebackError::InvalidateIdentity)?;
            crate::platform::fs::sync_directory(&self.launch.settings.dir)
                .map_err(WritebackError::FlushInvalidatedIdentity)?;
        }
        Ok(())
    }
}

#[cfg(unix)]
pub(crate) fn backend_group_gone(group: Pid) -> bool {
    !crate::platform::process::group_alive(group)
}

#[cfg(unix)]
fn bound(context: u64) -> Option<u64> {
    // Page alignment is explicit: unsupported maxima fall back to native disk SAVE.
    (context > 0 && context <= 1_048_576 && context.is_multiple_of(256))
        .then_some(15_304 * context + 2 * 118_063_152 + 7_784)
}

/// What Strata's rule for `feature` finds in the checkout at `root`, evaluated now (at the launch
/// decoration, as the pinned digests always were) and not read from the prober's last build.
/// `None` for a feature the spec does not declare, and for a rule that is not anchored at the
/// runtime directory: the record this evaluates against names the directory and nothing else (no
/// program), so a rule that reads anything more belongs to the catalog's runtime, not to this gate.
///
/// `root` is the `--runtime-dir` of the launch, which is the directory the catalog's runtime names
/// when the adapter built the command; the prober reads the catalog's directory, so its state for
/// the same rule is not this gate's answer if the two ever differ.
#[cfg(unix)]
fn checkout_finding(feature: Feature, root: &Path) -> Option<Found> {
    let mut runtime = BackendRuntime::declared(BackendKind::Strata, PathBuf::new());
    runtime.runtime_dir = Some(root.to_path_buf());
    let rule = BackendKind::Strata
        .spec()
        .rule(feature)
        .filter(|rule| rule.detect.anchor() == Some(Anchor::RuntimeDir))?;
    #[cfg(test)]
    let rule = &pinned_by_seam(rule, root);
    Some(evaluate(rule, &runtime))
}

/// The rule with the digests a test gave `root` in place of the pinned ones (the seam's
/// `pin_sources`), or the rule itself.
#[cfg(all(test, unix))]
fn pinned_by_seam(rule: &FeatureDecl, root: &Path) -> FeatureDecl {
    match (rule.detect, super::qualification_seam::pinned_sources(root)) {
        (Detect::SourceHashes { anchor, .. }, Some(files)) => FeatureDecl {
            feature: rule.feature,
            detect: Detect::SourceHashes { anchor, files },
        },
        _ => *rule,
    }
}

/// Whether the checkout holds the serializer the staged capture is qualified for: the five
/// sources of `STAGED_CAPTURE` (`backend_kind::strata_knobs`), each the pinned one. Only a
/// present rule qualifies; a source that differs, is missing or cannot be read does not.
#[cfg(unix)]
fn qualified_sources(root: &Path) -> bool {
    #[cfg(test)]
    if super::qualification_seam::trusted_runtime_version(root).is_some() {
        return true;
    }
    checkout_finding(STAGED_CAPTURE, root).is_some_and(|found| found.state == FeatureState::Present)
}

/// Version of the Strata checkout, from the `engine/BUILD.json` its installer writes
/// (`ENGINE_BUILD`). It decides nothing by itself: the running engine must report the same one
/// before a capture is staged, and a version outside the tried ones is only an `Untested` build.
#[cfg(unix)]
fn engine_version(root: &Path) -> Option<String> {
    #[cfg(test)]
    if let Some(version) = super::qualification_seam::trusted_runtime_version(root) {
        return Some(version);
    }
    checkout_finding(ENGINE_BUILD, root)?.version
}

fn admitted(memory: Option<u64>, stage_free: u64, disk_free: u64, stage: &StageDirectory) -> bool {
    memory.is_some_and(|free| free >= stage.bound + 4 * GIB)
        && stage_free >= stage.bound + stage.disk_reserve.max(4 * GIB)
        && disk_free >= stage.bound + stage.disk_reserve
}

/// The staging root must be a private directory of this user held in memory, and the durable
/// cache directory must not be: a checkpoint staged in RAM is copied to disk, never kept there.
#[cfg(target_os = "linux")]
pub(super) fn verify_stage_locations(root: &Path, durable: &Path) -> Result<(), CacheError> {
    let info = fs::symlink_metadata(root)?;
    if !info.is_dir()
        || !platform::fs::owned_by_current_user(&info)
        || info.permissions().mode() & 0o777 != 0o700
    {
        return Err(CacheError::Staging(StagingError::RootNotPrivate));
    }
    #[cfg(test)]
    if super::qualification_seam::trusts_stage_filesystems(root) {
        return Ok(());
    }
    if platform::fs::filesystem_kind(root)? != FilesystemKind::Tmpfs {
        return Err(CacheError::Staging(StagingError::RootNotTmpfs));
    }
    if platform::fs::filesystem_kind(durable)? == FilesystemKind::Tmpfs {
        return Err(CacheError::Staging(StagingError::NeedsDiskCache));
    }
    Ok(())
}

/// Stage transport is installed only for a backend that declares the capability;
/// it is not an operator-controlled native engine argument or a new cache identity.
///
/// Returns the private directory the capture is staged in, which the caller hands the launch as
/// its stage transport (`DecorateCtx::stage_dir`), or `None` when the launch stages nothing.
/// The command is only read.
#[cfg(unix)]
pub(crate) fn prepare_writeback(
    launch: &mut CacheLaunch,
    command: &crate::launch::LaunchCommand,
    root: &Path,
) -> Result<Option<PathBuf>, CacheError> {
    // A launch with several slots has no slot cache to stage (R-11): no stage directory, no
    // stage path for the engine, and no warning that staging is unavailable.
    if launch.preparation_error.is_some()
        || launch.slot_cache_disabled
        || !command.backend.capabilities().prompt_cache_writeback
    {
        return Ok(None);
    }
    let qualified = qualify_staging(launch, &command.args)?;
    let path = create_stage_directory(launch, root)?;
    launch.staging = Some(Arc::new(StageDirectory {
        path: path.clone(),
        bound: qualified.bound,
        disk_reserve: qualified.reserve,
        context: qualified.context,
        engine: qualified.engine,
    }));
    Ok(Some(path))
}

/// What the launch arguments qualify a staged writeback for.
#[cfg(unix)]
#[cfg_attr(test, derive(Debug))]
struct Qualified {
    bound: u64,
    context: u64,
    engine: String,
    /// Bytes of disk kept free beyond the bound.
    reserve: u64,
}

/// The last value `args` gives `name`, as `name value` or `name=value`.
#[cfg(unix)]
pub(super) fn last_option(args: &[String], name: &str) -> Option<String> {
    let mut value = None;
    let mut arguments = args.iter();
    while let Some(argument) = arguments.next() {
        if argument == name {
            value = arguments.next().cloned();
        } else if let Some(inline) = argument.strip_prefix(&format!("{name}=")) {
            value = Some(inline.to_string());
        }
    }
    value
}

/// Checks that the arguments describe a launch staging is qualified for: INT8 KV with four
/// speculative tokens, a geometry within the bound, one parent entry, and a checkout whose
/// serializer sources and running engine are the qualified ones.
#[cfg(unix)]
fn qualify_staging(launch: &CacheLaunch, args: &[String]) -> Result<Qualified, CacheError> {
    let option = |name: &str| last_option(args, name);
    if option("--kv").as_deref() != Some("int8") || option("--spec").as_deref() != Some("4") {
        return Err(CacheError::Staging(StagingError::NeedsInt8Mtp4));
    }
    let context = option("--max-context")
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(0);
    let Some(bound) = bound(context) else {
        return Err(CacheError::Staging(StagingError::Geometry));
    };
    if launch.settings.max_entries != 1 {
        return Err(CacheError::Staging(StagingError::NeedsOneParent));
    }
    let runtime = option("--runtime-dir")
        .map(PathBuf::from)
        .ok_or(CacheError::Staging(StagingError::NoRuntimeDirectory))?;
    if !qualified_sources(&runtime) {
        return Err(CacheError::Staging(StagingError::SerializerRevision));
    }
    let engine = engine_version(&runtime).ok_or(CacheError::Staging(StagingError::EngineBuild))?;
    let reserve = option("--session-min-free-mib")
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or(4096)
        .saturating_mul(1024 * 1024);
    Ok(Qualified {
        bound,
        context,
        engine,
        reserve,
    })
}

/// Makes this launch's private directory under the staging `root`.
#[cfg(unix)]
fn create_stage_directory(launch: &CacheLaunch, root: &Path) -> Result<PathBuf, CacheError> {
    if !root.is_absolute() {
        return Err(CacheError::Staging(StagingError::RootNotAbsolute));
    }
    // The per-user default root is created and checked link by link before anything is made in
    // it; a root the operator named is checked by `verify_stage_locations` alone.
    platform::paths::ensure_default_directory(root)
        .map_err(|error| CacheError::Directory(super::DirectoryError::UserDirectory(error)))?;
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(root)?;
    verify_stage_locations(root, &launch.settings.dir)?;
    let path = root.join(format!(
        "launch-{}-{}-{}",
        std::process::id(),
        crate::clock::unix_ms(),
        crate::platform::fs::next_sequence()
    ));
    fs::DirBuilder::new().mode(0o700).create(&path)?;
    Ok(path)
}

/// The `N` bytes at `offset` of a fixed-size header; reading past its end is an error.
fn array_at<const N: usize>(bytes: &[u8], offset: usize) -> io::Result<[u8; N]> {
    let mut remaining = bytes.get(offset..).unwrap_or_default();
    platform::fs::read_array(&mut remaining)
}

fn word_at(bytes: &[u8], offset: usize) -> io::Result<u64> {
    Ok(u64::from_le_bytes(array_at(bytes, offset)?))
}

fn native_header_hash(bytes: &[u8]) -> io::Result<u64> {
    // Strata SessionHasher's fixed 56-byte header, seed zero. This deliberately
    // follows the native variant rather than assuming standard XXH64.
    const P1: u64 = 0x9E3779B185EBCA87;
    const P2: u64 = 0xC2B2AE3D27D4EB4F;
    const P3: u64 = 0x165667B19E3779F9;
    const P4: u64 = 0x85EBCA77C2B2AE63;
    let round = |a: u64, b: u64| {
        a.wrapping_add(b.wrapping_mul(P2))
            .rotate_left(31)
            .wrapping_mul(P1)
    };
    let mut lanes = [P1.wrapping_add(P2), P2, 0, 0u64.wrapping_sub(P1)];
    for (index, lane) in lanes.iter_mut().enumerate() {
        *lane = round(*lane, word_at(bytes, index * 8)?);
    }
    let mut h = lanes[0]
        .rotate_left(1)
        .wrapping_add(lanes[1].rotate_left(7))
        .wrapping_add(lanes[2].rotate_left(12))
        .wrapping_add(lanes[3].rotate_left(18));
    for lane in lanes {
        h = (h ^ round(0, lane)).wrapping_mul(P1).wrapping_add(P4);
    }
    h = h.wrapping_add(56);
    for offset in [32, 40, 48] {
        h = (h ^ round(0, word_at(bytes, offset)?))
            .rotate_left(27)
            .wrapping_mul(P1)
            .wrapping_add(P4);
    }
    h ^= h >> 33;
    h = h.wrapping_mul(P2);
    h ^= h >> 29;
    h = h.wrapping_mul(P3);
    Ok(h ^ (h >> 32))
}

/// Whether the model geometry recorded in the header from byte 64 on is the one this build runs.
fn geometry_matches(header: &[u8]) -> io::Result<bool> {
    for (index, wanted) in GEOMETRY.iter().enumerate() {
        if i64::from_le_bytes(array_at(header, 64 + index * 8)?) != *wanted {
            return Ok(false);
        }
    }
    Ok(true)
}

fn native_header(file: &mut fs::File) -> Result<([u8; 232], u64), CacheError> {
    let mut header = [0; 232];
    file.seek(SeekFrom::Start(0))?;
    file.read_exact(&mut header)?;
    let value = |offset| word_at(&header, offset);
    if &header[..8] != b"STRSESS\x01"
        || header[8..12] != 1u32.to_le_bytes()
        || header[12..16] != 64u32.to_le_bytes()
        || value(16)? == 0
        || value(24)? == 0
        || value(40)? != 0
        || value(48)? != 0
        || value(56)? != native_header_hash(&header[..56])?
        || value(32)?.checked_add(80) != Some(file.metadata()?.len())
        || value(208)? != 0
        || value(216)? != 48
        || value(224)? > 1
        || !geometry_matches(&header)?
    {
        return Err(CacheError::Staging(StagingError::UnsupportedNativeHeader));
    }
    let tokens = u64::from_le_bytes(platform::fs::read_array(file)?);
    file.seek(SeekFrom::Start(0))?;
    Ok((header, tokens))
}

fn previous_native_identity(launch: &CacheLaunch) -> Result<[u8; 16], CacheError> {
    let meta = read_metadata(&meta_path(&launch.settings.dir, &launch.model_key))
        .ok_or(CacheError::Staging(StagingError::NoPriorCheckpoint))?;
    if !inference_metadata(&meta) || meta["fingerprint"].as_str() != Some(launch.identity.as_str())
    {
        return Err(CacheError::Staging(StagingError::PriorCheckpointForeign));
    }
    let mut file = private_file(&state_path(&launch.settings.dir, &launch.model_key))?;
    if meta["bytes"].as_u64() != Some(file.metadata()?.len()) {
        return Err(CacheError::Staging(StagingError::PriorCheckpointLength));
    }
    let (header, tokens) = native_header(&mut file)?;
    if tokens == 0
        || launch
            .staging
            .as_ref()
            .is_none_or(|stage| tokens > stage.context)
    {
        return Err(CacheError::Staging(
            StagingError::PriorTokensOutsideGeometry,
        ));
    }
    Ok(array_at(&header, 16)?)
}

pub(crate) fn capture_launch(
    launch: &CacheLaunch,
    pre_capture_gpu_sample: Option<(Mib, Mib)>,
) -> Capture {
    let Some(stage) = launch
        .staging
        .as_ref()
        .filter(|_| !launch.slot_cache_disabled)
    else {
        return Capture::Complete(save_launch(launch));
    };
    if pre_capture_gpu_sample.is_none() {
        let mut outcome = save_launch(launch);
        outcome.detail = Some(format!(
            "staging unavailable: no pre-capture GPU release baseline; synchronous SAVE{}",
            outcome
                .detail
                .map(|detail| format!(": {detail}"))
                .unwrap_or_default()
        ));
        return Capture::Complete(outcome);
    }
    match attempt_staged_capture(launch, stage) {
        Ok(staged) => Capture::Staged(staged),
        Err(error) => {
            let mut outcome = save_launch(launch);
            outcome.detail = Some(format!(
                "staging unavailable: {error}; synchronous SAVE{}",
                outcome
                    .detail
                    .map(|detail| format!(": {detail}"))
                    .unwrap_or_default()
            ));
            Capture::Complete(outcome)
        }
    }
}

/// What one staged capture attempt knows before the backend is asked to save.
struct StagedAttempt {
    /// Where the backend writes the capture, in the staging directory.
    path: PathBuf,
    /// The native identity of the checkpoint the capture continues.
    native_identity: [u8; 16],
    started: Instant,
}

/// Asks the backend to write its state into the staging directory and takes ownership of the
/// file. A failed attempt removes what it left there.
fn attempt_staged_capture(
    launch: &CacheLaunch,
    stage: &StageDirectory,
) -> Result<StagedCacheSave, CacheError> {
    let native_identity = previous_native_identity(launch)?;
    check_engine(launch, stage)?;
    let path = stage.path.join(STAGED_FILENAME);
    if fs::symlink_metadata(&path).is_ok() {
        return Err(CacheError::Staging(StagingError::TargetExists));
    }
    wait_for_headroom(launch, stage)?;
    let attempt = StagedAttempt {
        path,
        native_identity,
        started: Instant::now(),
    };
    let response = post_slot_action(
        launch.port,
        "save",
        &serde_json::json!({"filename": STAGED_FILENAME}).to_string(),
        launch.timeout(),
    );
    let capture = take_staged_capture(launch, stage, &attempt, response);
    if capture.is_err() {
        // best effort: the failed export is reported by `capture`; its partial file is swept with the directory
        let _ = remove_file_if_present(&attempt.path);
    }
    capture
}

/// The running engine must be the qualified one, serving exactly one request, with a model
/// loaded.
fn check_engine(launch: &CacheLaunch, stage: &StageDirectory) -> Result<(), CacheError> {
    let status = crate::backend_http::fetch_body_with(
        launch.port,
        "/v1/status",
        &crate::http_lite::Limits::new(
            launch.timeout().min(Duration::from_secs(2)),
            MAX_RESPONSE_BYTES,
        ),
    )
    .map_err(StagingError::Status)?;
    let status: serde_json::Value = serde_json::from_str(&status)?;
    if status["engine"].as_str() != Some(stage.engine.as_str())
        || status["concurrency"]["serving"] != 1
        || status["loaded"] != true
    {
        return Err(CacheError::Staging(StagingError::EngineUnqualified));
    }
    Ok(())
}

/// RESTORED is emitted before its large host image is destructed. Allow up to five seconds for
/// real MemAvailable to recover, never lower floors.
fn wait_for_headroom(launch: &CacheLaunch, stage: &StageDirectory) -> Result<(), CacheError> {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        let stage_free = platform::fs::free_bytes(&stage.path)?;
        let disk_free = platform::fs::free_bytes(&launch.settings.dir)?;
        if admitted(
            platform::machine::memory_available(),
            stage_free,
            disk_free,
            stage,
        ) {
            return Ok(());
        }
        if Instant::now() >= deadline {
            return Err(CacheError::Staging(StagingError::Headroom));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

/// Checks the backend's answer against the bounds, the file against the answer and the
/// checkpoint it continues, and removes the file's name so that only the held descriptor
/// keeps it.
fn take_staged_capture(
    launch: &CacheLaunch,
    stage: &StageDirectory,
    attempt: &StagedAttempt,
    response: Result<serde_json::Value, SlotCacheError>,
) -> Result<StagedCacheSave, CacheError> {
    let response = response?;
    let bytes = response["n_written"]
        .as_u64()
        .ok_or(CacheError::Staging(StagingError::NoByteCount))?;
    let tokens = response["n_saved"]
        .as_u64()
        .ok_or(CacheError::Staging(StagingError::NoTokenCount))?;
    if response["staged"] != true
        || bytes == 0
        || bytes > stage.bound
        || tokens == 0
        || tokens > stage.context
    {
        return Err(CacheError::Staging(StagingError::ResponseBounds));
    }
    let mut source = private_file(&attempt.path)?;
    if source.metadata()?.len() != bytes {
        return Err(CacheError::Staging(StagingError::LengthMismatch));
    }
    let (header, saved_tokens) = native_header(&mut source)?;
    if header[16..32] != attempt.native_identity || saved_tokens == 0 || saved_tokens > tokens {
        return Err(CacheError::Staging(StagingError::IdentityMismatch));
    }
    // Hold the regular, no-follow descriptor BEFORE the old engine can
    // unload. Removing the RAM name makes daemon death reclaim the image.
    fs::remove_file(&attempt.path)?;
    Ok(StagedCacheSave {
        launch: launch.clone(),
        source,
        bytes,
        started: attempt.started,
        counter_detail: Some(format!(
            "rpc_saved_tokens={tokens} live_token_ids={saved_tokens}"
        )),
    })
}

#[cfg(all(test, unix))]
pub(crate) fn test_staged_capture(launch: CacheLaunch, bytes: &[u8]) -> StagedCacheSave {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    let path = launch.settings.dir.join(".test-owned-capture");
    fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&path)
        .unwrap()
        .write_all(bytes)
        .unwrap();
    let source = private_file(&path).unwrap();
    fs::remove_file(path).unwrap();
    StagedCacheSave {
        launch,
        source,
        bytes: bytes.len() as u64,
        started: Instant::now(),
        counter_detail: None,
    }
}

#[cfg(all(test, unix))]
pub(crate) fn delayed_test_write(
    launch: CacheLaunch,
    bytes: &[u8],
) -> (PendingCacheWrite, std::sync::mpsc::Sender<()>) {
    let staged = test_staged_capture(launch.clone(), bytes);
    let (release, gate) = std::sync::mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let writer_cancel = Arc::clone(&cancel);
    let worker = std::thread::spawn(move || {
        while !writer_cancel.load(Ordering::Acquire) {
            match gate.recv_timeout(Duration::from_millis(10)) {
                Ok(()) | Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                Err(std::sync::mpsc::RecvTimeoutError::Timeout) => (),
            }
        }
        staged.commit(&writer_cancel)
    });
    (
        PendingCacheWrite {
            model_key: launch.model_key,
            cancel,
            worker: Some(worker),
            deadline: Instant::now() + Duration::from_secs(5),
        },
        release,
    )
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::config::PromptCacheSettings;
    use crate::identity::fingerprint;
    use crate::prompt_cache::prepare;
    use crate::testkit::TempDir;
    use crate::units::Port;
    use std::io::Write;
    /// Engine version recorded in the status fixture and used by the synthetic stages.
    const TEST_ENGINE: &str = "0.1.44";
    #[test]
    fn finishing_a_write_whose_worker_is_gone_is_a_failed_save_not_a_panic() {
        let pending = PendingCacheWrite {
            model_key: "dense-test".into(),
            cancel: Arc::new(AtomicBool::new(false)),
            worker: None,
            deadline: Instant::now(),
        };

        let outcome = pending.finish(false);

        assert!(outcome.is_failure());
        assert_eq!(
            outcome.detail.as_deref(),
            Some("cache writeback worker already collected")
        );
    }
    #[test]
    fn recorded_v1_status_and_legacy_activity_status_are_distinct_schemas() {
        let versioned: serde_json::Value = serde_json::from_str(include_str!(
            "../backends/fixtures/strata-v1-status-0.1.44.json"
        ))
        .unwrap();
        let legacy: serde_json::Value = serde_json::from_str(include_str!(
            "../backends/fixtures/strata-legacy-status-0.1.41.json"
        ))
        .unwrap();
        assert_eq!(versioned["engine"], TEST_ENGINE);
        assert_eq!(versioned["loaded"], true);
        assert_eq!(versioned["concurrency"]["serving"], 1);
        assert_eq!(versioned["context"]["native"], 1048576);
        assert_eq!(legacy["busy"], false);
        assert!(legacy.get("engine").is_none());
        assert!(legacy.get("concurrency").is_none());
    }

    #[test]
    fn source_pin_digest_matches_portable_fnv1a_golden_vectors() {
        use crate::backend_kind::features::{Anchor, Detect, FeatureDecl};
        let scratch = TempDir::new("source-digest");
        let root = scratch.path();
        let path = root.join("source");
        let mut runtime = BackendRuntime::declared(BackendKind::Strata, PathBuf::new());
        runtime.runtime_dir = Some(root.to_path_buf());
        let digest_is = |pinned: &'static [(&'static str, u64)]| {
            let rule = FeatureDecl {
                feature: STAGED_CAPTURE,
                detect: Detect::SourceHashes {
                    anchor: Anchor::RuntimeDir,
                    files: pinned,
                },
            };
            evaluate(&rule, &runtime).state == FeatureState::Present
        };
        fs::write(&path, b"").unwrap();
        assert!(digest_is(&[("source", 0xcbf2_9ce4_8422_2325)]));
        assert!(!digest_is(&[("source", 0xa430_d846_80aa_bd0b)]));
        fs::write(&path, b"hello").unwrap();
        assert!(digest_is(&[("source", 0xa430_d846_80aa_bd0b)]));
        assert!(!digest_is(&[("source", 0xcbf2_9ce4_8422_2325)]));
    }

    #[test]
    fn strict_full_context_bound_and_admission_include_tmpfs_and_capture_allowance() {
        assert_eq!(bound(1_048_576), Some(16_283_541_192));
        assert_eq!(bound(1_048_577), None);
        assert_eq!(bound(1000), None);
        let stage = StageDirectory {
            path: PathBuf::new(),
            bound: bound(1_048_576).unwrap(),
            disk_reserve: 4 * GIB,
            context: 1_048_576,
            engine: TEST_ENGINE.into(),
        };
        let required = stage.bound + 4 * GIB;
        assert!(admitted(Some(required), required, required, &stage));
        assert!(!admitted(Some(required - 1), required, required, &stage));
        assert!(!admitted(Some(required), required - 1, required, &stage));
        assert!(!admitted(Some(required), required, required - 1, &stage));
        assert!(!admitted(None, u64::MAX, u64::MAX, &stage));
    }
    #[test]
    fn postcapture_quota_failure_keeps_the_previous_complete_durable_parent() {
        let scratch = TempDir::new("stage-quota");
        let root = scratch.path();
        let mut launch = test_launch(root);
        let path = state_path(&launch.settings.dir, &launch.model_key);
        let metadata = meta_path(&launch.settings.dir, &launch.model_key);
        fs::write(&path, b"previous parent").unwrap();
        fs::write(&metadata, b"previous metadata").unwrap();
        launch.settings.max_bytes = 1;
        let capture = test_staged_capture(launch, b"new parent");
        let outcome = capture.start().finish(false);
        assert_eq!(outcome.state, CacheState::Skipped);
        assert_eq!(fs::read(path).unwrap(), b"previous parent");
        assert_eq!(fs::read(metadata).unwrap(), b"previous metadata");
    }

    #[test]
    fn failed_metadata_publication_cannot_leave_old_identity_authorizing_new_bytes() {
        let scratch = TempDir::new("stage-metadata-fail");
        let root = scratch.path();
        let launch = test_launch(root);
        let destination = state_path(&launch.settings.dir, &launch.model_key);
        let metadata = meta_path(&launch.settings.dir, &launch.model_key);
        fs::write(&destination, b"old state").unwrap();
        write_metadata(&metadata, &serde_json::json!({"owner": OWNER, "model_key": launch.model_key, "fingerprint": launch.identity, "bytes": 9})).unwrap();
        let captured = root.join("captured");
        fs::write(&captured, b"new state").unwrap();
        let source = private_file(&captured).unwrap();
        fs::remove_file(&captured).unwrap();
        let staged = StagedCacheSave {
            launch,
            source,
            bytes: 9,
            started: Instant::now(),
            counter_detail: None,
        };
        let outcome = staged.commit_with_metadata(&AtomicBool::new(false), |_, _| {
            Err(io::Error::other("injected metadata failure"))
        });
        assert_eq!(outcome.state, CacheState::Failed);
        assert_eq!(fs::read(destination).unwrap(), b"new state");
        assert!(
            !metadata.exists(),
            "new bytes must not remain authorized by preceding metadata"
        );
    }

    fn test_launch(root: &Path) -> CacheLaunch {
        let command = crate::launch::LaunchCommand {
            program: "/nonexistent/python".into(),
            args: vec![
                "--kv".into(),
                "int8".into(),
                "--spec".into(),
                "4".into(),
                "--max-context".into(),
                "1048576".into(),
            ],
            env: vec![],
            model_key: "parent".into(),
            port: Port::from(0),
            backend: crate::backend_kind::BackendKind::Strata,
            backend_label: "strata".into(),
        };
        prepare(
            PromptCacheSettings {
                enabled: true,
                dir: root.join("durable"),
                timeout: Duration::from_secs(2),
                max_entries: 1,
                max_bytes: 16 * GIB,
            },
            &crate::testkit::plan_of(&command),
        )
    }

    #[test]
    fn engine_version_comes_from_the_checkout_build_record() {
        let scratch = TempDir::new("stage-build");
        let root = scratch.path();
        fs::create_dir_all(root.join("engine")).unwrap();
        assert_eq!(engine_version(root), None);
        fs::write(root.join("engine/BUILD.json"), r#"{"version": "0.1.44"}"#).unwrap();
        assert_eq!(engine_version(root).as_deref(), Some("0.1.44"));
        fs::write(root.join("engine/BUILD.json"), r#"{"version": ""}"#).unwrap();
        assert_eq!(engine_version(root), None);
        fs::write(root.join("engine/BUILD.json"), "not json").unwrap();
        assert_eq!(engine_version(root), None);
    }

    #[test]
    fn unqualified_source_layout_never_installs_ram_transport() {
        let scratch = TempDir::new("stage-layout");
        let root = scratch.path();
        let mut launch = test_launch(root);
        let mut command = crate::launch::LaunchCommand {
            program: "/nonexistent/python".into(),
            args: vec![
                "--kv".into(),
                "int8".into(),
                "--spec".into(),
                "4".into(),
                "--max-context".into(),
                "1048576".into(),
                "--runtime-dir".into(),
                root.display().to_string(),
            ],
            env: vec![],
            model_key: "parent".into(),
            port: Port::from(0),
            backend: crate::backend_kind::BackendKind::Strata,
            backend_label: "strata".into(),
        };
        let before = fingerprint(&command.args);
        assert!(
            prepare_writeback(&mut launch, &command, &root.join("stage"))
                .unwrap_err()
                .to_string()
                .contains("serializer")
        );
        assert!(launch.staging.is_none());
        assert_eq!(before, fingerprint(&command.args));
        command.args.extend(["--spec".into(), "3".into()]);
        assert!(
            prepare_writeback(&mut launch, &command, &root.join("stage"))
                .unwrap_err()
                .to_string()
                .contains("MTP4"),
            "effective last policy must decide qualification"
        );
    }

    #[test]
    fn first_cache_miss_or_missing_gpu_baseline_falls_back_to_synchronous_native_save() {
        for (label, sample) in [
            ("miss", Some((Mib::from(0), Mib::from(0)))),
            ("missing-baseline", None),
        ] {
            assert_synchronous_fallback(label, sample);
        }
    }

    fn assert_synchronous_fallback(label: &str, sample: Option<(Mib, Mib)>) {
        let scratch = TempDir::new(&format!("stage-{label}"));
        let root = scratch.path();
        let mut launch = test_launch(root);
        let stage = root.join("owned-launch");
        fs::create_dir(&stage).unwrap();
        launch.staging = Some(Arc::new(StageDirectory {
            path: stage,
            bound: bound(1_048_576).unwrap(),
            disk_reserve: 4 * GIB,
            context: 1_048_576,
            engine: TEST_ENGINE.into(),
        }));
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        launch.port = Port::from(listener.local_addr().unwrap().port());
        let destination = state_path(&launch.settings.dir, &launch.model_key);
        if sample.is_none() {
            // This prior native header is qualified; without the baseline gate
            // the next request would be /status followed by staged SAVE.
            let bytes = prior_checkpoint_bytes();
            fs::write(&destination, &bytes).unwrap();
            write_metadata(&meta_path(&launch.settings.dir, &launch.model_key), &serde_json::json!({"owner": OWNER, "model_key": launch.model_key, "fingerprint": launch.identity, "bytes": 240})).unwrap();
        }
        let saved = destination.clone();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let (request, body) = crate::testkit::read_stream_request(&mut stream);
            assert!(
                request.starts_with("POST /slots/0?action=save"),
                "a miss must not attempt RAM staging: {request}"
            );
            let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(body["filename"], "parent.state");
            fs::write(saved, b"native disk SAVE").unwrap();
            let body = r#"{"n_written":16,"n_saved":2}"#;
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        });
        let Capture::Complete(outcome) = capture_launch(&launch, sample) else {
            panic!("first miss staged without qualification");
        };
        server.join().unwrap();
        assert_eq!(outcome.state, CacheState::Saved);
        assert!(outcome.detail.unwrap().contains("synchronous SAVE"));
        assert_eq!(fs::read(destination).unwrap(), b"native disk SAVE");
        drop(launch);
    }

    /// A prior native checkpoint the writeback qualifies: valid header, geometry and checksum,
    /// holding two tokens.
    fn prior_checkpoint_bytes() -> Vec<u8> {
        let mut bytes = vec![0u8; 240];
        bytes[..8].copy_from_slice(b"STRSESS\x01");
        bytes[8..12].copy_from_slice(&1u32.to_le_bytes());
        bytes[12..16].copy_from_slice(&64u32.to_le_bytes());
        bytes[16..24].copy_from_slice(&7u64.to_le_bytes());
        bytes[24..32].copy_from_slice(&8u64.to_le_bytes());
        bytes[32..40].copy_from_slice(&160u64.to_le_bytes());
        for (index, field) in GEOMETRY.iter().enumerate() {
            bytes[64 + index * 8..72 + index * 8].copy_from_slice(&field.to_le_bytes());
        }
        bytes[216..224].copy_from_slice(&48u64.to_le_bytes());
        bytes[232..240].copy_from_slice(&2u64.to_le_bytes());
        let hash = native_header_hash(&bytes[..56]).unwrap();
        bytes[56..64].copy_from_slice(&hash.to_le_bytes());
        bytes
    }

    /// Answers a `/v1/status` request, then a staged `save` that writes `next` into `stage`.
    fn serve_status_then_staged_save(listener: &std::net::TcpListener, stage: &Path, next: &[u8]) {
        for count in 0..2 {
            let (mut stream, _) = listener.accept().unwrap();
            let (request, body) = crate::testkit::read_stream_request(&mut stream);
            let body = if count == 0 {
                assert!(
                    request.starts_with("GET /v1/status "),
                    "qualification must request the typed v1 status endpoint, not legacy busy/queued status: {request}"
                );
                include_str!("../backends/fixtures/strata-v1-status-0.1.44.json")
            } else {
                assert!(request.starts_with("POST /slots/0?action=save"));
                let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
                assert_eq!(body["filename"], STAGED_FILENAME);
                fs::write(stage.join(STAGED_FILENAME), next).unwrap();
                r#"{"staged":true,"n_written":240,"n_saved":11}"#
            };
            write!(
                stream,
                "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            )
            .unwrap();
        }
    }

    #[test]
    fn admitted_capture_is_unlinked_before_unload_and_published_only_after_writeback() {
        // The durable parent stays on disk under target/, as before: a TempDir lives on
        // $TMPDIR, which may be tmpfs and would test a different cache placement.
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join(format!(
            "target/inference-stage-positive-{}",
            std::process::id()
        ));
        fs::create_dir_all(&root).unwrap();
        let stages = TempDir::new("stage-positive-stages");
        let stage_root = stages.join("stages");
        fs::DirBuilder::new()
            .mode(0o700)
            .create(&stage_root)
            .unwrap();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let command = crate::launch::LaunchCommand {
            program: "/nonexistent/python".into(),
            args: vec![
                "--kv".into(),
                "int8".into(),
                "--spec".into(),
                "4".into(),
                "--max-context".into(),
                "1024".into(),
            ],
            env: vec![],
            model_key: "parent".into(),
            port: Port::from(listener.local_addr().unwrap().port()),
            backend: crate::backend_kind::BackendKind::Strata,
            backend_label: "strata".into(),
        };
        let mut launch = prepare(
            PromptCacheSettings {
                enabled: true,
                dir: root.join("durable"),
                timeout: Duration::from_secs(5),
                max_entries: 1,
                max_bytes: 512,
            },
            &crate::testkit::plan_of(&command),
        );
        let stage = stage_root.join("owned-launch");
        fs::create_dir(&stage).unwrap();
        launch.staging = Some(Arc::new(StageDirectory {
            path: stage.clone(),
            bound: bound(1024).unwrap(),
            disk_reserve: 4 * GIB,
            context: 1024,
            engine: TEST_ENGINE.into(),
        }));
        let mut bytes = prior_checkpoint_bytes();
        let durable = state_path(&launch.settings.dir, &launch.model_key);
        fs::write(&durable, &bytes).unwrap();
        write_metadata(&meta_path(&launch.settings.dir, &launch.model_key), &serde_json::json!({"owner": OWNER, "fingerprint": launch.identity, "model_key": launch.model_key, "bytes": bytes.len()})).unwrap();
        let previous = bytes.clone();
        bytes[232..240].copy_from_slice(&4u64.to_le_bytes());
        let next = bytes.clone();
        let server_stage = stage.clone();
        let server = std::thread::spawn(move || {
            serve_status_then_staged_save(&listener, &server_stage, &next)
        });
        let Capture::Staged(captured) = capture_launch(&launch, Some((Mib::from(0), Mib::from(0))))
        else {
            panic!("qualified capture did not stage");
        };
        server.join().unwrap();
        assert!(
            !stage.join(STAGED_FILENAME).exists(),
            "opened RAM image must be unlinked before teardown"
        );
        assert_eq!(
            fs::read(&durable).unwrap(),
            previous,
            "staged RAM bytes never replace the durable parent early"
        );
        assert_eq!(captured.outcome().state, CacheState::Staged);
        assert_eq!(captured.start().finish(false).state, CacheState::Saved);
        assert_eq!(fs::read(&durable).unwrap(), bytes);
        assert_eq!(
            read_metadata(&meta_path(&launch.settings.dir, &launch.model_key)).unwrap()["bytes"],
            240
        );
        drop(launch);
        assert!(!stage.exists());
        assert_eq!(
            fs::read_dir(&stage_root).unwrap().count(),
            0,
            "the stage root holds nothing else"
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn native_header_is_strict_and_rejects_changed_geometry_or_checksum() {
        let scratch = TempDir::new("native-header");
        let root = scratch.path();
        let path = root.join("session");
        let mut bytes = vec![0u8; 240];
        bytes[..8].copy_from_slice(b"STRSESS\x01");
        bytes[8..12].copy_from_slice(&1u32.to_le_bytes());
        bytes[12..16].copy_from_slice(&64u32.to_le_bytes());
        bytes[16..24].copy_from_slice(&7u64.to_le_bytes());
        bytes[24..32].copy_from_slice(&8u64.to_le_bytes());
        bytes[32..40].copy_from_slice(&160u64.to_le_bytes());
        for (index, field) in GEOMETRY.iter().enumerate() {
            bytes[64 + index * 8..72 + index * 8].copy_from_slice(&field.to_le_bytes());
        }
        bytes[216..224].copy_from_slice(&48u64.to_le_bytes());
        bytes[232..240].copy_from_slice(&2u64.to_le_bytes());
        let hash = native_header_hash(&bytes[..56]).unwrap();
        bytes[56..64].copy_from_slice(&hash.to_le_bytes());
        fs::write(&path, &bytes).unwrap();
        assert_eq!(
            native_header(&mut fs::File::open(&path).unwrap())
                .unwrap()
                .1,
            2
        );
        bytes[72] = 49;
        fs::write(&path, &bytes).unwrap();
        assert!(native_header(&mut fs::File::open(&path).unwrap()).is_err());
        bytes[72] = 48;
        bytes[56] ^= 1;
        fs::write(&path, &bytes).unwrap();
        assert!(native_header(&mut fs::File::open(&path).unwrap()).is_err());
    }
}

#[cfg(windows)]
pub(crate) fn backend_group_gone(pid: Pid) -> bool {
    !crate::platform::process::alive(pid)
}
#[cfg(windows)]
pub(crate) fn prepare_writeback(
    _launch: &mut CacheLaunch,
    command: &crate::launch::LaunchCommand,
    _root: &Path,
) -> Result<Option<PathBuf>, CacheError> {
    if command.backend.capabilities().prompt_cache_writeback {
        Err(CacheError::Staging(StagingError::LinuxOnly))
    } else {
        Ok(None)
    }
}

#[cfg(all(test, unix))]
mod default_root_tests;
#[cfg(all(test, unix))]
mod engine_check_tests;
#[cfg(all(test, unix))]
mod multi_slot_capture_tests;
#[cfg(all(test, unix))]
mod prepare_writeback_tests;
#[cfg(all(test, unix))]
mod qualification_tests;
