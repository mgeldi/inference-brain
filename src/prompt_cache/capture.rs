//! Native named export transactions and safe interrupted-capture recovery.

use super::{
    CacheError, CacheLaunch, CaptureError, ConversationArchiveError, Instant, MAX_RESPONSE_BYTES,
    OWNER, Path, PathBuf, PromptCacheOutcome, Write, backend_group_gone, fs, io, post_slot_action,
    private_file, read_metadata, write_metadata,
};
use crate::sync::LockExt;
use crate::units::Pid;

/// An export attempt owns only its unique reservation. Until final metadata is
/// durable, this claim cannot be restored and dropping it removes the attempt.
pub(crate) struct NamedCapture {
    filename: String,
    bytes: u64,
    directory: PathBuf,
    nonce: String,
    published: bool,
    native_completed: bool,
    claim: serde_json::Value,
}

fn in_flight_captures() -> &'static std::sync::Mutex<std::collections::HashSet<String>> {
    static ACTIVE: std::sync::OnceLock<std::sync::Mutex<std::collections::HashSet<String>>> =
        std::sync::OnceLock::new();
    ACTIVE.get_or_init(Default::default)
}

/// The birth time of process `pid` as the text a claim records it in. `NotFound` when no such
/// process exists (an id beyond `u32` names none), so a claim of a dead owner can be told apart
/// from a process whose birth time cannot be read.
fn process_birth(pid: u64) -> io::Result<String> {
    let pid = u32::try_from(pid)
        .map(Pid::from)
        .map_err(|_| io::Error::new(io::ErrorKind::NotFound, "process no longer exists"))?;
    crate::platform::process::try_birth(pid).map(|birth| birth.to_string())
}

/// A positive dead-owner AND dead-writer proof is required for recovery. A
/// completed RPC no longer has a native writer; unknown old claims stay counted.
pub(crate) fn abandoned_capture(meta: &serde_json::Value, filename: &str) -> bool {
    let Some(nonce) = meta["capture_nonce"].as_str() else {
        return false;
    };
    if filename != format!("inference-{nonce}.conversation") {
        return false;
    }
    let (Some(pid), Some(birth), Some(boot)) = (
        meta["owner_pid"].as_u64(),
        meta["owner_birth"].as_str(),
        meta["owner_boot"].as_str(),
    ) else {
        return false;
    };
    let Ok(current_boot) = crate::platform::machine::boot_id() else {
        return false;
    };
    if current_boot.trim() != boot {
        return true;
    }
    let own = pid == u64::from(std::process::id())
        && process_birth(pid).is_ok_and(|current| current == birth);
    let dead = if own {
        !in_flight_captures().lock_recover().contains(nonce)
    } else {
        match process_birth(pid) {
            Ok(current) => current != birth,
            Err(error) => error.kind() == io::ErrorKind::NotFound,
        }
    };
    if !dead {
        return false;
    }
    if meta["native_completed"].as_bool() == Some(true) {
        return true;
    }
    let Some(group) = meta["backend_pgid"]
        .as_u64()
        .and_then(|group| u32::try_from(group).ok())
        .filter(|group| *group > 1)
    else {
        return false;
    };
    backend_group_gone(Pid::from(group))
}

/// Caller has just established native idle for this exact owned launch. Only
/// the current daemon's inactive transaction can use that fresh confirmation.
pub(crate) fn confirm_capture_idle(launch: &CacheLaunch, path: &Path) -> Result<(), CacheError> {
    let Some(mut meta) = read_metadata(path) else {
        return Err(CacheError::Capture(
            CaptureError::PendingOwnershipUnreadable,
        ));
    };
    let Some(nonce) = meta["capture_nonce"].as_str().map(str::to_owned) else {
        return Ok(());
    };
    let filename = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .trim_end_matches(".json");
    if meta["owner"].as_str() != Some(OWNER)
        || meta["kind"].as_str() != Some("conversation-v1")
        || meta["phase"].as_str() != Some("capturing")
        || filename != format!("inference-{nonce}.conversation")
        || meta["owner_pid"].as_u64() != Some(u64::from(std::process::id()))
        || meta["model_key"].as_str() != Some(launch.model_key())
        || meta["fingerprint"].as_str() != Some(launch.identity())
        || launch.capture_process_group.is_none()
        || meta["backend_pgid"].as_u64()
            != launch
                .capture_process_group
                .map(|group| u64::from(group.get()))
    {
        return Ok(());
    }
    if process_birth(u64::from(std::process::id())).ok().as_deref() != meta["owner_birth"].as_str()
        || in_flight_captures().lock_recover().contains(&nonce)
    {
        return Ok(());
    }
    meta["native_completed"] = true.into();
    Ok(write_metadata(path, &meta)?)
}

/// Strata's Publisher (conversation_file.cpp, unchanged 0.1.41-0.1.44) uses .<first 64 filename bytes>.<16 hex>.tmp.
/// These files are attributable only through a matching owned capture claim.
pub(crate) fn capture_temporary_files(
    directory: &Path,
    filename: &str,
) -> Result<Vec<PathBuf>, CacheError> {
    let prefix = format!(".{}.", filename.chars().take(64).collect::<String>());
    let mut files = Vec::new();
    for entry in fs::read_dir(directory)? {
        let entry = entry?;
        let name = entry.file_name();
        let Some(name) = name.to_str() else {
            continue;
        };
        let Some(random) = name
            .strip_prefix(&prefix)
            .and_then(|name| name.strip_suffix(".tmp"))
        else {
            continue;
        };
        if random.len() != 16 || !random.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            continue;
        }
        if !entry.file_type()?.is_file() {
            return Err(CacheError::Capture(
                CaptureError::CaptureTemporaryNotRegular,
            ));
        }
        files.push(entry.path());
    }
    Ok(files)
}

impl NamedCapture {
    /// The name of the exported state file, in the cache directory.
    pub(crate) fn filename(&self) -> &str {
        &self.filename
    }

    /// The size of the exported files so far.
    pub(crate) fn bytes(&self) -> u64 {
        self.bytes
    }

    pub(crate) fn publish(
        mut self,
        mut metadata: serde_json::Value,
        retire: serde_json::Value,
    ) -> Result<PathBuf, CacheError> {
        #[cfg(all(test, unix))]
        if FAIL_PUBLICATION.with(|fail| fail.replace(false)) {
            return Err(io::Error::other("injected metadata publication failure").into());
        }
        if read_metadata(&self.directory.join(format!("{}.json", self.filename)))
            != Some(self.claim.clone())
        {
            return Err(CacheError::Capture(CaptureError::CaptureOwnershipChanged));
        }
        metadata["capture_nonce"] = self.nonce.clone().into();
        for field in [
            "owner_pid",
            "owner_birth",
            "owner_boot",
            "backend_pgid",
            "native_completed",
        ] {
            metadata[field] = self.claim[field].clone();
        }
        metadata["phase"] = "committing".into();
        metadata["retire"] = retire;
        if metadata.to_string().len() > MAX_RESPONSE_BYTES {
            return Err(CacheError::Capture(
                CaptureError::RetirementMetadataTooLarge,
            ));
        }
        let path = self.directory.join(format!("{}.json", self.filename));
        write_metadata(
            &self.directory.join(format!("{}.json", self.filename)),
            &metadata,
        )
        .map_err(CaptureError::PublishConversationMetadata)?;
        self.published = true;
        Ok(path)
    }
}
#[cfg(all(test, unix))]
std::thread_local! {static FAIL_PUBLICATION:std::cell::Cell<bool>=const {std::cell::Cell::new(false)};}
#[cfg(all(test, unix))]
pub(crate) fn fail_next_publication() {
    FAIL_PUBLICATION.with(|fail| fail.set(true));
}

impl Drop for NamedCapture {
    fn drop(&mut self) {
        in_flight_captures().lock_recover().remove(&self.nonce);
        if self.published || !self.native_completed {
            return;
        }
        let meta = self.directory.join(format!("{}.json", self.filename));
        if read_metadata(&meta).is_some_and(|v| {
            v["owner"].as_str() == Some(OWNER)
                && v["kind"].as_str() == Some("conversation-v1")
                && v["capture_nonce"].as_str() == Some(&self.nonce)
        }) {
            for path in capture_temporary_files(&self.directory, &self.filename).unwrap_or_default()
            {
                // best effort: a leftover temporary file is swept with the next capture
                let _ = fs::remove_file(path);
            }
            for suffix in ["", ".ckpt", ".json"] {
                // best effort: an unpublished capture that stays behind is swept as unowned by the next start
                let _ = fs::remove_file(self.directory.join(format!("{}{suffix}", self.filename)));
            }
            // best effort: the removals above are durable on the next sync of the directory
            let _ = fs::File::open(&self.directory).and_then(|file| file.sync_all());
        }
    }
}

/// Exports the live conversation slot to a new named file. A failure that comes on top of the
/// returned error, and that the caller cannot repair, is pushed onto `unrecorded` (today: the
/// claim of a finished native export that could not be written) for the caller to record.
pub(crate) fn capture_named(
    launch: &CacheLaunch,
    unrecorded: &mut Vec<String>,
) -> Result<NamedCapture, CacheError> {
    if let Some(error) = launch.preparation_failure() {
        return Err(error);
    }
    if !launch.conversation_supported {
        return Err(CacheError::Capture(
            CaptureError::ConversationSlotUnsupported,
        ));
    }
    if launch.snapshot_refusal().refused() {
        return Err(CacheError::Capture(CaptureError::SnapshotRefused));
    }
    let (mut capture, meta_path) = reserve_capture(launch)?;
    export_to_reservation(launch, &mut capture, &meta_path, unrecorded)?;
    measure_export(&mut capture)?;
    Ok(capture)
}

/// Claims a unique name: writes the ownership claim, then creates the empty state file the
/// native export will fill. The capture removes both again if it is dropped unpublished.
fn reserve_capture(launch: &CacheLaunch) -> Result<(NamedCapture, PathBuf), CacheError> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let nonce = format!(
        "{}-{}-{}",
        std::process::id(),
        crate::clock::unix_ms(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    );
    let filename = format!("inference-{nonce}.conversation");
    let directory = launch.settings.dir.clone();
    let meta_path = directory.join(format!("{filename}.json"));
    let claim = serde_json::json!({"owner":OWNER,"kind":"conversation-v1","capture_nonce":nonce,"phase":"capturing"});
    let mut claim = claim;
    claim["owner_pid"] = std::process::id().into();
    claim["model_key"] = launch.model_key.clone().into();
    claim["fingerprint"] = launch.identity.clone().into();
    claim["owner_birth"] = process_birth(u64::from(std::process::id()))?.into();
    claim["owner_boot"] = crate::platform::machine::boot_id()?.trim().into();
    claim["backend_pgid"] = serde_json::json!(launch.capture_process_group);
    claim["native_completed"] = false.into();
    let mut file =
        crate::platform::fs::private_file(&meta_path, crate::platform::fs::PrivateOpen::CreateNew)
            .map_err(CaptureError::ReserveCapture)?;
    file.write_all(claim.to_string().as_bytes())?;
    let capture = NamedCapture {
        filename,
        bytes: 0,
        directory,
        nonce,
        published: false,
        native_completed: true,
        claim,
    };
    in_flight_captures()
        .lock_recover()
        .insert(capture.nonce.clone());
    file.sync_all()?;
    crate::platform::fs::sync_directory(&capture.directory)?;
    let state = capture.directory.join(&capture.filename);
    crate::platform::fs::private_file(&state, crate::platform::fs::PrivateOpen::CreateNew)
        .map_err(CaptureError::ReserveNativeExport)?;
    Ok((capture, meta_path))
}

/// Asks the backend to export its conversation slot to the reserved file, and records in the
/// claim that the export finished.
fn export_to_reservation(
    launch: &CacheLaunch,
    capture: &mut NamedCapture,
    meta_path: &Path,
    unrecorded: &mut Vec<String>,
) -> Result<(), CacheError> {
    let body = serde_json::json!({"filename":capture.filename}).to_string();
    capture.native_completed = false;
    if let Err(error) = post_slot_action(launch.port, "save", &body, launch.settings.timeout) {
        launch.snapshot_refusal().note(&error);
        capture.native_completed = error.answered();
        if capture.native_completed {
            capture.claim["native_completed"] = true.into();
            // The native export finished, so the claim must say so for the next sweep.
            if let Err(write_error) = write_metadata(meta_path, &capture.claim) {
                unrecorded.push(format!(
                    "recording the completed native export {} failed: {write_error}",
                    capture.filename
                ));
            }
        }
        return Err(error.into());
    }
    capture.native_completed = true;
    capture.claim["native_completed"] = true.into();
    write_metadata(meta_path, &capture.claim)?;
    Ok(())
}

/// Syncs the exported files and adds their sizes to the capture. An export that wrote no state
/// at all is an error. The sync goes through a handle opened for writing: `private_file` opens
/// for reading, and Windows refuses to flush such a handle (os error 5), which failed every sleep
/// capture there.
fn measure_export(capture: &mut NamedCapture) -> Result<(), CacheError> {
    for suffix in ["", ".ckpt"] {
        let path = capture
            .directory
            .join(format!("{}{suffix}", capture.filename));
        match private_file(&path) {
            Ok(file) => {
                crate::platform::fs::flush_regular(&path)?;
                capture.bytes = capture.bytes.checked_add(file.metadata()?.len()).ok_or(
                    CacheError::Archive(ConversationArchiveError::ConversationSizeOverflow),
                )?;
            }
            Err(error) if suffix == ".ckpt" && error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(CacheError::Capture(CaptureError::NativeExport(error))),
        }
    }
    let state = capture.directory.join(&capture.filename);
    if fs::metadata(&state)?.len() == 0 {
        return Err(CacheError::Capture(CaptureError::NativeExportEmpty));
    }
    Ok(())
}

pub(crate) fn restore_named(launch: &CacheLaunch, filename: &str) -> Result<u64, CacheError> {
    if let Some(error) = launch.preparation_failure() {
        return Err(error);
    }
    if filename.starts_with('.')
        || filename.contains('/')
        || !(filename.ends_with(".conversation") || filename.ends_with(".state"))
    {
        return Err(CacheError::Capture(
            CaptureError::InvalidConversationFilename,
        ));
    }
    let body = serde_json::json!({"filename":filename}).to_string();
    let response = post_slot_action(launch.port, "restore", &body, launch.settings.timeout)?;
    Ok(response["n_read"].as_u64().unwrap_or(0))
}

pub(super) fn restore_for_readiness(launch: &CacheLaunch, filename: &str) -> PromptCacheOutcome {
    let started = Instant::now();
    let result = (|| -> Result<u64, CacheError> {
        let metadata_path = launch.settings.dir.join(format!("{filename}.json"));
        let mut metadata = read_metadata(&metadata_path).ok_or(CacheError::Capture(
            CaptureError::ConversationMetadataMissing,
        ))?;
        if metadata["owner"].as_str() != Some(OWNER)
            || metadata["kind"].as_str() != Some("conversation-v1")
            || metadata["model_key"].as_str() != Some(launch.model_key())
            || metadata["fingerprint"].as_str() != Some(launch.identity())
            || metadata["filename"].as_str() != Some(filename)
            || metadata
                .get("phase")
                .is_some_and(|phase| phase.as_str() != Some("ready"))
        {
            return Err(CacheError::Capture(
                CaptureError::ConversationIdentityChanged,
            ));
        }
        for suffix in ["", ".ckpt"] {
            match private_file(&launch.settings.dir.join(format!("{filename}{suffix}"))) {
                Ok(_) => {}
                Err(e) if suffix == ".ckpt" && e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(e.into()),
            }
        }
        let bytes = restore_named(launch, filename)?;
        metadata["accessed"] = crate::clock::unix_ms()
            .max(metadata["accessed"].as_u64().unwrap_or(0).saturating_add(1))
            .into();
        write_metadata(&metadata_path, &metadata)?;
        Ok(bytes)
    })();
    match result {
        Ok(bytes) => PromptCacheOutcome {
            state: super::CacheState::Restored,
            bytes,
            duration_ms: started.elapsed().as_millis(),
            detail: None,
        },
        Err(error) => PromptCacheOutcome::failed(error),
    }
}
