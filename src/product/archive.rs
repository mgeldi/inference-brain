//! Installing a backend runtime from an `InstallPlan` into a staging directory: fetch, verify,
//! unpack, check. The runtime actions of `ProductService` call `install_with` and move the result
//! into place.
//!
//! An `InstallSource::Archive` is downloaded over https into the **download cache** below the data
//! root (`cache`, `product::fetch`: a dropped or silent connection is resumed with a `Range`, the
//! deadline is idle and not total, the size is bounded), compared with the pinned SHA-256 **there**
//! before a single byte is extracted, and only a verified file moves into the job's staging
//! (`fetch_to_stage`, then `install_staged`): a cancelled or failed install keeps its bytes, and
//! the next install of the same file continues them. The archive is then unpacked (zip, tar,
//! tar.gz or a raw executable) and its payload checked. A `PythonEnvironment` creates a venv and
//! installs pinned `==` packages. Both end by running the plan's `validation_args` against the staged
//! executable, a version or help check and never inference. An `InstallSource::Archives` plan is
//! several such archives that end in one tree (`parts`): each is downloaded, verified and unpacked
//! in turn below one payload, the host is judged first (`glibcxx`), and a list of checks is run
//! against the whole before anything is published. An `InstallSource::SourceBuild` plan is such
//! parts compiled on this PC with the PC's own tools (`source_build`, `toolchain`): the PC is judged
//! first, the build happens in the job's staging, and only the plan's outputs are published; a cancel
//! or a deadline ends the compile jobs `ninja` started in groups of their own as well (`ending`).
//! `validate_plan` rejects an incomplete plan, a non-https URL, a malformed digest and an unpinned
//! package before anything is fetched.
//!
//! Extraction treats the archive as hostile: entries and unpacked bytes are limited, a name that is
//! absolute, climbs out (`..`) or carries a Windows drive component is refused on every host
//! (`strip_path`), and members are private to their owner. A tar symbolic link is kept on Unix when
//! it leads to a place inside the payload and refused otherwise, and no entry is written through a
//! link that leaves it (`links`); Windows refuses every one. Every long step checks the job for
//! cancellation. Start at `install_with`.

use super::Cancelled;
use super::fetch::{self, Terms};
use super::jobs::JobHandle;
use super::recipes::windows_python;
use super::types::{ArchiveFormat, InstallPlan, InstallSource};
use crate::platform::process::{OwnedProcess, spawn_owned};
use ending::Ending;
use job_log::JobLog;
use sha2::{Digest, Sha256};
use std::ffi::OsStr;
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const MAX_ARCHIVE_BYTES: u64 = 2 * 1024 * 1024 * 1024;
const MAX_EXTRACTED_BYTES: u64 = 12 * 1024 * 1024 * 1024;
const MAX_ARCHIVE_ENTRIES: usize = 250_000;

mod cache;
mod ending;
mod error;
mod install_fault;
mod job_log;
mod links;
mod parts;
mod python_env;
mod relocate;
mod source_build;
mod toolchain;

pub(super) use cache::Cache;
pub use error::{ArchiveError, PythonStep};
pub use install_fault::InstallFault;
#[cfg(all(test, unix))]
pub(super) use parts::LoopbackHttp;
pub use source_build::BuildError;

/// How the archive of a plan reaches the stage: the one download of the product, or a test's own,
/// which puts bytes where the download would (`install_with`). Everything after it, the checksum
/// included, is the product's.
pub(super) type Fetch =
    std::sync::Arc<dyn Fn(&str, &Path, &JobHandle) -> Result<(), ArchiveError> + Send + Sync>;

/// The two folders one install works in. `stage` is the job's own staging directory, which the
/// service removes when an install fails; `cache` is the download cache below the data root
/// (`ProductPaths::downloads`), which **outlives the job** and keeps the part of an archive for the
/// next install of the same file (`cache`).
#[derive(Clone, Copy, Debug)]
pub(super) struct Site<'a> {
    stage: &'a Path,
    cache: &'a Cache,
}

impl<'a> Site<'a> {
    pub(super) fn new(stage: &'a Path, cache: &'a Cache) -> Self {
        Self { stage, cache }
    }
}

#[cfg(test)]
pub(super) fn install(
    plan: &InstallPlan,
    stage: &Path,
    job: &JobHandle,
) -> Result<PathBuf, ArchiveError> {
    let cache = Cache::for_stage(stage);
    install_with(plan, &Site::new(stage, &cache), job, None)
}

/// [`install`] with the archive fetched by `fetch` instead of downloaded; `None` is the download.
pub(super) fn install_with(
    plan: &InstallPlan,
    site: &Site<'_>,
    job: &JobHandle,
    fetch: Option<&Fetch>,
) -> Result<PathBuf, ArchiveError> {
    install_on(plan, site, job, fetch, &super::glibcxx::host_library_dirs())
}

/// [`install_with`] on a host whose system libraries are in `library_dirs`: the folders the C++
/// runtime check of an `Archives` plan looks in. A test names them; `install_with` names the
/// host's.
fn install_on(
    plan: &InstallPlan,
    site: &Site<'_>,
    job: &JobHandle,
    fetch: Option<&Fetch>,
    library_dirs: &[PathBuf],
) -> Result<PathBuf, ArchiveError> {
    validate_plan(plan)?;
    parts::check_system(plan, library_dirs)?;
    std::fs::create_dir_all(site.stage).map_err(ArchiveError::CreateStaging)?;
    match &plan.source {
        InstallSource::Archives { .. } => parts::install(plan, site, job),
        InstallSource::SourceBuild { .. } => {
            source_build::install(plan, site, job, &toolchain::Places::host())
        }
        InstallSource::Archive { .. } => {
            let single = Single::of(plan)?;
            let staged = fetch_to_stage(&single, site, job, fetch)?;
            install_staged(&single, &staged, site.stage, job)
        }
        InstallSource::PythonEnvironment { .. } => python_env::install(plan, site, job),
    }
}

/// The setup of a newer version of the app: one file, moved to the stage under a name of its own
/// once its digest is right.
pub(super) fn fetch_app_setup(
    url: &str,
    sha256: &str,
    site: &Site<'_>,
    job: &JobHandle,
) -> Result<PathBuf, ArchiveError> {
    let staged = fetch_app(url, sha256, site, job)?;
    let setup = site.stage.join("inference-brain-setup.exe");
    site.cache.promote(&staged, &setup)?;
    Ok(setup)
}

/// The Linux package of a newer version of the app, unpacked into the stage: its digest is right,
/// its files are complete, and its `ib` runs on this system.
pub(super) fn fetch_app_package(
    url: &str,
    sha256: &str,
    site: &Site<'_>,
    job: &JobHandle,
) -> Result<PathBuf, ArchiveError> {
    let staged = fetch_app(url, sha256, site, job)?;
    let package = Single {
        url,
        sha256,
        format: &ArchiveFormat::TarGz,
        executable: Path::new("bin/ib"),
        required: &["install.sh".into(), "bin/inference-brain".into()],
        strip: 1,
        validation_args: &["--version".to_owned()],
    };
    install_staged(&package, &staged, site.stage, job)
}

/// The verified file at `url`, in the stage.
fn fetch_app(
    url: &str,
    sha256: &str,
    site: &Site<'_>,
    job: &JobHandle,
) -> Result<PathBuf, ArchiveError> {
    std::fs::create_dir_all(site.stage).map_err(ArchiveError::CreateStaging)?;
    let file = Single {
        url,
        sha256,
        format: &ArchiveFormat::RawExecutable,
        executable: Path::new(""),
        required: &[],
        strip: 0,
        validation_args: &[],
    };
    fetch_to_stage(&file, site, job, None)
}

/// The archive of the plan in its entry of the download cache — downloaded there, or put there by
/// `fetch` — its digest taken over the whole file **there**, and only then the verified file moved
/// into the job's staging for extraction. A cancel and every failure of the transfer leave the
/// entry for the next install of the same file; a digest that does not match the complete file
/// deletes it.
fn fetch_to_stage(
    single: &Single<'_>,
    site: &Site<'_>,
    job: &JobHandle,
    fetch: Option<&Fetch>,
) -> Result<PathBuf, ArchiveError> {
    site.cache.prepare()?;
    let cached = site.cache.part(single.sha256);
    match fetch {
        Some(fetch) => fetch(single.url, &cached, job)?,
        None => download(single.url, &cached, job)?,
    }
    job.check_cancelled()?;
    job.running(
        super::types::JobStage::Verifying,
        "Checking release checksum",
    );
    verify_cached(&cached, single.sha256, site.cache)?;
    let staged = site.stage.join("backend.download");
    site.cache.promote(&cached, &staged)?;
    Ok(staged)
}

/// The pinned digest of the whole cached file, with the cache's rule: bytes that do not match it
/// are thrown away, so no install continues from a file that is not the one the plan pins.
fn verify_cached(cached: &Path, sha256: &str, cache: &Cache) -> Result<(), ArchiveError> {
    match verify_sha256(cached, sha256) {
        Ok(()) => Ok(()),
        Err(error) => {
            cache.discard(cached);
            Err(error)
        }
    }
}

/// Checks `path` against the pinned SHA-256 digest, ignoring the case of the hex digits.
pub(super) fn verify_sha256(path: &Path, expected: &str) -> Result<(), ArchiveError> {
    let actual = digest(path)?;
    if actual.eq_ignore_ascii_case(expected) {
        Ok(())
    } else {
        Err(ArchiveError::ChecksumMismatch {
            expected: expected.to_owned(),
            actual,
        })
    }
}

/// What a single-archive plan states, read once: where the bytes come from, the digest that pins
/// them and names their entry in the download cache, and how the payload is built from them.
struct Single<'a> {
    url: &'a str,
    sha256: &'a str,
    format: &'a ArchiveFormat,
    executable: &'a Path,
    required: &'a [PathBuf],
    strip: usize,
    validation_args: &'a [String],
}

impl<'a> Single<'a> {
    /// `plan` as a single-archive plan; [`ArchiveError::NotAnArchivePlan`] for any other kind.
    fn of(plan: &'a InstallPlan) -> Result<Self, ArchiveError> {
        let InstallSource::Archive {
            url,
            sha256,
            format,
            executable,
            required_files,
            strip_components,
        } = &plan.source
        else {
            return Err(ArchiveError::NotAnArchivePlan);
        };
        Ok(Self {
            url,
            sha256,
            format,
            executable,
            required: required_files,
            strip: *strip_components,
            validation_args: &plan.validation_args,
        })
    }
}

/// The whole of an install of one archive once its bytes are in the **stage**: verify the checksum,
/// extract, check the payload, make the executable runnable, run the validation command. A checksum
/// that does not match stops the install before a single byte is extracted. The entry point of the
/// tests that start from bytes already staged; `install` gets there through the download cache
/// (`fetch_to_stage`), which verifies in its own place. Returns the payload directory.
#[cfg(test)]
fn install_downloaded(
    plan: &InstallPlan,
    downloaded: &Path,
    stage: &Path,
    job: &JobHandle,
) -> Result<PathBuf, ArchiveError> {
    let single = Single::of(plan)?;
    job.running(
        super::types::JobStage::Verifying,
        "Checking release checksum",
    );
    verify_sha256(downloaded, single.sha256)?;
    install_staged(&single, downloaded, stage, job)
}

/// Everything after a verified archive: extract it, audit its links, check the payload, make the
/// program runnable, and run the plan's validation command. The archive file it unpacked is
/// removed. Returns the payload directory.
fn install_staged(
    single: &Single<'_>,
    downloaded: &Path,
    stage: &Path,
    job: &JobHandle,
) -> Result<PathBuf, ArchiveError> {
    job.check_cancelled()?;
    job.running(
        super::types::JobStage::Extracting,
        "Extracting verified runtime",
    );
    let payload = stage.join("payload");
    std::fs::create_dir(&payload)?;
    extract(&Extraction {
        archive: downloaded,
        destination: &payload,
        format: single.format,
        executable: single.executable,
        strip: single.strip,
        job,
    })?;
    std::fs::remove_file(downloaded)?;
    links::audit(&payload)?;
    validate_payload(&payload, single.executable, single.required)?;
    make_executable(&payload.join(single.executable))?;
    job.running(
        super::types::JobStage::Validating,
        "Checking the staged backend",
    );
    validate_program(
        &payload.join(single.executable),
        single.validation_args,
        job,
    )?;
    Ok(payload)
}

/// An `Archives` or `SourceBuild` plan states what it runs in its own list of checks, and
/// `parts::validate` or `source_build::validate` judges that list; the single `validation_args`
/// belongs to the other kinds.
fn runs_its_own_checks(plan: &InstallPlan) -> bool {
    matches!(
        plan.source,
        InstallSource::Archives { .. } | InstallSource::SourceBuild { .. }
    )
}

pub(super) fn validate_plan(plan: &InstallPlan) -> Result<(), ArchiveError> {
    let several = runs_its_own_checks(plan);
    if plan.id.is_empty()
        || plan.version.is_empty()
        || (plan.validation_args.is_empty() && !several)
        || plan.validation_args.iter().any(|arg| arg.contains('\0'))
    {
        return Err(ArchiveError::PlanIncomplete);
    }
    parts::validate(plan)?;
    source_build::validate(plan)?;
    if let InstallSource::Archive {
        url,
        sha256,
        executable,
        ..
    } = &plan.source
    {
        if !url.starts_with("https://") {
            return Err(ArchiveError::NotHttps);
        }
        if sha256.len() != 64 || !sha256.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return Err(ArchiveError::ChecksumShape);
        }
        validate_relative(executable)?;
    }
    validate_python(plan)
}

/// The part of [`validate_plan`] about a Python environment; another source has nothing to say here.
fn validate_python(plan: &InstallPlan) -> Result<(), ArchiveError> {
    if let InstallSource::PythonEnvironment {
        python,
        packages,
        executable,
        lock,
    } = &plan.source
    {
        let lock = crate::product::recipes::python_lock::by_reference(lock).ok_or_else(|| {
            ArchiveError::LockUnknown {
                id: lock.id.clone(),
            }
        })?;
        if lock.platform == windows_python::PLATFORM {
            if plan.platform != crate::product::ProductPlatform::Windows
                || plan.backend != lock.engine
                || python != Path::new(windows_python::PYTHON)
                || executable != python
            {
                return Err(ArchiveError::PlanIncomplete);
            }
        } else if !python.is_file() {
            return Err(ArchiveError::PythonUnavailable {
                path: python.clone(),
            });
        }
        if packages.is_empty()
            || packages.iter().any(|package| {
                package.contains(['\0', '\n', '\r'])
                    || !(package.contains("==")
                        || windows_python::is_release_wheel(lock.engine, package))
            })
        {
            return Err(ArchiveError::PackageSpecs);
        }
        validate_relative(executable)?;
    }
    Ok(())
}

/// Downloads the archive at `url` into `destination` through `fetch`: a connection that drops or
/// goes silent is resumed with a `Range` where the file ended, and the transfer has an idle timeout
/// and no total one, so a package of many hundred megabytes finishes on a slow link. The size stays
/// bounded by [`MAX_ARCHIVE_BYTES`], announced or not.
fn download(url: &str, destination: &Path, job: &JobHandle) -> Result<(), ArchiveError> {
    job.running(
        super::types::JobStage::Downloading,
        "Downloading runtime archive",
    );
    fetch::get_file(url, destination, &Terms::installer(MAX_ARCHIVE_BYTES), job)?;
    Ok(())
}

/// The SHA-256 of `path`, streamed.
fn digest(path: &Path) -> Result<String, ArchiveError> {
    let found = digest_of(File::open(path)?, || false)?;
    Ok(found.unwrap_or_default())
}

/// The SHA-256 of what `source` yields, read in 1 MiB steps: the one digest implementation of the
/// product, used by the runtime install (through `digest`) and by the Hugging Face model client.
/// `None` when `stop` said so between two steps: a digest of a file of many gigabytes takes
/// minutes, and a cancellation must not wait for it.
pub(super) fn digest_of(
    mut source: impl Read,
    stop: impl Fn() -> bool,
) -> std::io::Result<Option<String>> {
    let mut hasher = Sha256::new();
    let mut buffer = vec![0u8; 1024 * 1024];
    loop {
        if stop() {
            return Ok(None);
        }
        let count = source.read(&mut buffer)?;
        if count == 0 {
            return Ok(Some(hex::encode(hasher.finalize())));
        }
        hasher.update(&buffer[..count]);
    }
}

/// One extraction: what is unpacked, how, and where to.
struct Extraction<'a> {
    archive: &'a Path,
    destination: &'a Path,
    format: &'a ArchiveFormat,
    /// Where a raw executable is put, relative to `destination`.
    executable: &'a Path,
    /// How many leading components of an entry's name are dropped.
    strip: usize,
    job: &'a JobHandle,
}

/// What an extraction may touch and take: the tree its links and folders are judged against, the
/// entries it unpacks and the bytes earlier parts of the same payload already unpacked.
struct Scope<'a> {
    /// The payload root. It is `destination` for one archive and the root of the payload for a
    /// part that goes into a folder of it.
    root: &'a Path,
    /// Only entries at or below one of these paths (as named after the strip) are unpacked; empty
    /// takes all of them.
    include: &'a [PathBuf],
    /// Entries at or below one of these paths (as named after the strip) are skipped; an excluded
    /// path wins over an included one.
    exclude: &'a [PathBuf],
    /// Bytes the earlier parts unpacked, counted against the same limit.
    unpacked: u64,
}

impl Scope<'_> {
    fn takes(&self, path: &Path) -> bool {
        let included =
            self.include.is_empty() || self.include.iter().any(|prefix| path.starts_with(prefix));
        included && !self.exclude.iter().any(|prefix| path.starts_with(prefix))
    }

    /// `target`, a path below the destination, as a path below the root.
    fn relative(&self, target: &Path) -> Result<PathBuf, ArchiveError> {
        target
            .strip_prefix(self.root)
            .map(Path::to_path_buf)
            .map_err(|_| ArchiveError::UnsafePath {
                name: target.display().to_string(),
            })
    }
}

fn extract(extraction: &Extraction<'_>) -> Result<(), ArchiveError> {
    let scope = Scope {
        root: extraction.destination,
        include: &[],
        exclude: &[],
        unpacked: 0,
    };
    extract_scoped(extraction, &scope).map(|_| ())
}

/// Unpacks `extraction` as `scope` allows and returns the bytes unpacked so far, the earlier
/// parts' included.
fn extract_scoped(extraction: &Extraction<'_>, scope: &Scope<'_>) -> Result<u64, ArchiveError> {
    match extraction.format {
        ArchiveFormat::Zip => extract_zip(extraction, scope),
        ArchiveFormat::Tar | ArchiveFormat::TarGz => extract_tar(extraction, scope),
        ArchiveFormat::RawExecutable => extract_raw(extraction).map(|()| scope.unpacked),
    }
}

fn extract_zip(extraction: &Extraction<'_>, scope: &Scope<'_>) -> Result<u64, ArchiveError> {
    let mut total = scope.unpacked;
    let file = File::open(extraction.archive)?;
    let mut zip = zip::ZipArchive::new(file).map_err(ArchiveError::OpenZip)?;
    if zip.len() > MAX_ARCHIVE_ENTRIES {
        return Err(ArchiveError::TooManyEntries);
    }
    for index in 0..zip.len() {
        extraction.job.check_cancelled()?;
        let mut entry = zip.by_index(index).map_err(ArchiveError::Zip)?;
        let name = entry.name().map_err(ArchiveError::Zip)?.into_owned();
        let Some(path) = strip_path(&name.replace('\\', "/"), extraction.strip)? else {
            continue;
        };
        if !scope.takes(&path) {
            continue;
        }
        let target = extraction.destination.join(path);
        let relative = scope.relative(&target)?;
        if entry.is_dir() {
            links::admit(scope.root, &relative, links::Entry::Folder)?;
            std::fs::create_dir_all(&target)?;
        } else if stored_unix_mode(entry.external_attributes())
            .is_some_and(|mode| mode & 0o170000 == 0o120000)
        {
            return Err(ArchiveError::ZipSymlink { name });
        } else {
            links::admit(scope.root, &relative, links::Entry::Leaf)?;
            create_parent(&target)?;
            let mut output = create_member(&target, &relative)?;
            copy_limited(&mut entry, &mut output, &mut total)?;
            keep_owner_execute(&output, stored_unix_mode(entry.external_attributes()))?;
            output.sync_all()?;
        }
    }
    Ok(total)
}

/// The Unix mode a ZIP entry stores in the high half of its external attributes, whatever host
/// system the entry names, or `None` when that half is empty.
///
/// `ZipFile::unix_mode` of zip 9 reads an entry made on MS-DOS from the DOS attributes alone and
/// calls it a plain file, which would let a symlink entry through the refusal and drop an owner
/// execute bit the archive stores. The stored bits are read the way zip 8 read them.
fn stored_unix_mode(external_attributes: u32) -> Option<u32> {
    let mode = external_attributes >> 16;
    (mode != 0).then_some(mode)
}

fn extract_tar(extraction: &Extraction<'_>, scope: &Scope<'_>) -> Result<u64, ArchiveError> {
    let mut total = scope.unpacked;
    let file = File::open(extraction.archive)?;
    let reader: Box<dyn Read> = match extraction.format {
        ArchiveFormat::TarGz => Box::new(flate2::read::MultiGzDecoder::new(file)),
        _ => Box::new(file),
    };
    let mut tar = tar::Archive::new(reader);
    let entries = tar.entries().map_err(ArchiveError::ReadTarEntries)?;
    for (index, entry) in entries.enumerate() {
        extraction.job.check_cancelled()?;
        if index >= MAX_ARCHIVE_ENTRIES {
            return Err(ArchiveError::TooManyEntries);
        }
        extract_tar_entry(&mut entry?, extraction, scope, &mut total)?;
    }
    Ok(total)
}

/// Unpacks one tar entry below the destination, counting what it writes in `total`.
fn extract_tar_entry(
    entry: &mut tar::Entry<'_, Box<dyn Read>>,
    extraction: &Extraction<'_>,
    scope: &Scope<'_>,
    total: &mut u64,
) -> Result<(), ArchiveError> {
    let entry_type = entry.header().entry_type();
    let original = entry.path()?.to_string_lossy().into_owned();
    let Some(path) = strip_path(&original, extraction.strip)? else {
        return Ok(());
    };
    if !scope.takes(&path) {
        return Ok(());
    }
    let target = extraction.destination.join(path);
    let relative = scope.relative(&target)?;
    if entry_type.is_dir() {
        links::admit(scope.root, &relative, links::Entry::Folder)?;
        std::fs::create_dir_all(&target)?;
    } else if entry_type.is_symlink() {
        extract_symlink(entry, &target, &relative, scope)?;
    } else {
        if !entry_type.is_file() {
            return Err(ArchiveError::TarSpecialFile);
        }
        let size = entry.header().size()?;
        if size > MAX_EXTRACTED_BYTES {
            return Err(ArchiveError::ExtractedTooLarge);
        }
        links::admit(scope.root, &relative, links::Entry::Leaf)?;
        create_parent(&target)?;
        let mut output = create_member(&target, &relative)?;
        copy_limited(entry, &mut output, total)?;
        keep_owner_execute(&output, entry.header().mode().ok())?;
        output.sync_all()?;
    }
    Ok(())
}

/// Makes the symbolic link `target` of a tar entry when it leads to a place inside the payload,
/// and refuses it otherwise (`links`).
#[cfg(unix)]
fn extract_symlink(
    entry: &tar::Entry<'_, Box<dyn Read>>,
    target: &Path,
    relative: &Path,
    scope: &Scope<'_>,
) -> Result<(), ArchiveError> {
    let link = entry
        .link_name()?
        .ok_or(ArchiveError::TarLinkWithoutTarget)?;
    links::check_symlink(scope.root, relative, &link)?;
    links::admit(scope.root, relative, links::Entry::Leaf)?;
    create_parent(target)?;
    std::os::unix::fs::symlink(&link, target).map_err(|error| member_error(error, relative))
}

/// Windows has no symbolic link to make from an archive, and a link that is not made can neither
/// be checked nor be trusted: every one is refused.
#[cfg(windows)]
fn extract_symlink(
    _entry: &tar::Entry<'_, Box<dyn Read>>,
    _target: &Path,
    _relative: &Path,
    _scope: &Scope<'_>,
) -> Result<(), ArchiveError> {
    Err(ArchiveError::TarSymlinkOnWindows)
}

/// Creates the file of an archive member, which must not be there yet: a name that repeats, or
/// that an earlier part or a link already holds, is refused instead of written over.
fn create_member(target: &Path, relative: &Path) -> Result<File, ArchiveError> {
    crate::platform::fs::private_file(target, crate::platform::fs::PrivateOpen::CreateNew)
        .map_err(|error| member_error(error, relative))
}

/// An I/O failure of creating a member: a name that was taken is `EntryExists`.
fn member_error(error: std::io::Error, relative: &Path) -> ArchiveError {
    if error.kind() == std::io::ErrorKind::AlreadyExists {
        ArchiveError::EntryExists {
            name: relative.display().to_string(),
        }
    } else {
        ArchiveError::Io(error)
    }
}

fn extract_raw(extraction: &Extraction<'_>) -> Result<(), ArchiveError> {
    let mut input = File::open(extraction.archive)?;
    let target = extraction.destination.join(extraction.executable);
    create_parent(&target)?;
    let mut output =
        crate::platform::fs::private_file(&target, crate::platform::fs::PrivateOpen::CreateNew)?;
    std::io::copy(&mut input, &mut output)?;
    output.sync_all()?;
    Ok(())
}

/// The path an archive entry is extracted to once `strip` leading components are dropped, or
/// `None` when nothing is left of it.
///
/// Every component of the name is judged before any is dropped, so a stripped component cannot
/// hide a problem. A `.` component names the same place as the folder it is in (`./` is the
/// archive root, `./name` the same member as `name`) and is dropped; the PolyStrata release
/// archive writes its members that way. A `..` component is refused wherever it stands. A name
/// with a Windows drive in any component is refused, on every host: a `C:` after a stripped
/// `top/` becomes `C:x` once joined on Windows, which replaces the destination, and on Unix the
/// same name would pass as an ordinary one. A component that is `<letter>:` followed by anything
/// (`C:`, `C:x`, and so `a:b`) is refused on purpose: the archives we install are engine
/// releases, none of which needs such a name, and one rule that reads the same everywhere beats
/// one that depends on where the archive is opened.
fn strip_path(name: &str, strip: usize) -> Result<Option<PathBuf>, ArchiveError> {
    let path = Path::new(name);
    if path.is_absolute() {
        return Err(ArchiveError::AbsolutePath {
            name: name.to_owned(),
        });
    }
    let components = path.components().collect::<Vec<_>>();
    if components
        .iter()
        .any(|component| matches!(component, Component::Prefix(_)) || is_drive_letter(component))
    {
        return Err(ArchiveError::DriveLetterPath {
            name: name.to_owned(),
        });
    }
    let mut parts = Vec::new();
    for component in components {
        match component {
            Component::Normal(part) => parts.push(part),
            Component::CurDir => {}
            _ => {
                return Err(ArchiveError::UnsafePath {
                    name: name.to_owned(),
                });
            }
        }
    }
    if parts.len() <= strip {
        return Ok(None);
    }
    let result = parts[strip..].iter().collect::<PathBuf>();
    if result.as_os_str().is_empty() {
        Ok(None)
    } else {
        Ok(Some(result))
    }
}

/// Whether a path component starts with a Windows drive: `C:`, also as `C:name`, which Windows
/// reads as relative to the current directory of that drive, and as `C:\name`.
fn is_drive_letter(component: &Component<'_>) -> bool {
    matches!(
        component.as_os_str().as_encoded_bytes(),
        [letter, b':', ..] if letter.is_ascii_alphabetic()
    )
}

fn validate_relative(path: &Path) -> Result<(), ArchiveError> {
    if path.as_os_str().is_empty()
        || path.is_absolute()
        || path
            .components()
            .any(|component| !matches!(component, Component::Normal(_)))
    {
        return Err(ArchiveError::PathNotRelative {
            path: path.to_path_buf(),
        });
    }
    Ok(())
}

fn validate_payload(
    root: &Path,
    executable: &Path,
    required: &[PathBuf],
) -> Result<(), ArchiveError> {
    validate_relative(executable)?;
    let program = root.join(executable);
    if !program.is_file() {
        return Err(ArchiveError::MissingExecutable {
            path: executable.to_path_buf(),
        });
    }
    for relative in required {
        validate_relative(relative)?;
        if !root.join(relative).is_file() && !root.join(relative).is_dir() {
            return Err(ArchiveError::MissingRequiredFile {
                path: relative.clone(),
            });
        }
    }
    Ok(())
}

fn create_parent(path: &Path) -> Result<(), ArchiveError> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    Ok(())
}

fn enforce_unpacked_limit(total: u64) -> Result<(), ArchiveError> {
    if total > MAX_EXTRACTED_BYTES {
        Err(ArchiveError::ExtractedTooLarge)
    } else {
        Ok(())
    }
}

fn copy_limited(
    input: &mut impl Read,
    output: &mut impl Write,
    total: &mut u64,
) -> Result<(), ArchiveError> {
    let mut buffer = [0u8; 128 * 1024];
    loop {
        let read = input.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        *total = total.saturating_add(read as u64);
        enforce_unpacked_limit(*total)?;
        output.write_all(&buffer[..read])?;
    }
    Ok(())
}

/// An extracted member is private to its owner: mode 0600, or 0700 when the archive marks it
/// executable for its owner. Group and other bits, setuid and setgid are never applied, so a
/// helper executable in a release keeps working and nothing is made reachable by other users.
#[cfg(unix)]
fn keep_owner_execute(file: &File, archive_mode: Option<u32>) -> Result<(), ArchiveError> {
    use std::os::unix::fs::PermissionsExt;
    if archive_mode.is_some_and(|mode| mode & 0o100 != 0) {
        file.set_permissions(std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

/// Windows has no execute bit: the file stays as `private_file` created it.
#[cfg(not(unix))]
fn keep_owner_execute(_file: &File, _archive_mode: Option<u32>) -> Result<(), ArchiveError> {
    Ok(())
}

fn make_executable(path: &Path) -> Result<(), ArchiveError> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut permissions = std::fs::metadata(path)?.permissions();
        permissions.set_mode(0o700);
        std::fs::set_permissions(path, permissions)?;
    }
    #[cfg(windows)]
    {
        // best effort: nothing is discarded, Windows has no mode bits to set
        let _ = path;
    }
    Ok(())
}

fn validate_program(path: &Path, args: &[String], job: &JobHandle) -> Result<(), ArchiveError> {
    let timeout = Duration::from_secs(if cfg!(windows) { 120 } else { 20 });
    ToolLog::open(job)?.run(path, args, timeout, job)
}

/// The log of one job's tools, opened once: every tool the job runs writes into it, one after the
/// other, and none truncates what the one before wrote.
pub(crate) struct ToolLog(Option<JobLog>);

impl ToolLog {
    pub(crate) fn open(job: &JobHandle) -> Result<Self, ArchiveError> {
        Ok(Self(JobLog::open(job)?))
    }

    /// Adds `line` to the log, marked as the installer's own; nothing when the job has no log.
    pub(crate) fn note(&self, line: &str) {
        if let Some(log) = &self.0 {
            log.note(line);
        }
    }

    /// Runs `path` with `args` as an owned child that is given `timeout`; the log names the command.
    pub(crate) fn run(
        &self,
        path: &Path,
        args: &[String],
        timeout: Duration,
        job: &JobHandle,
    ) -> Result<(), ArchiveError> {
        let tool = Tool {
            path,
            args,
            timeout,
            env: &[],
        };
        self.run_tool(&tool, job)
    }

    /// [`ToolLog::run`] with the environment `tool` names; the log names each variable it sets.
    pub(crate) fn run_tool(&self, tool: &Tool<'_>, job: &JobHandle) -> Result<(), ArchiveError> {
        let log = self.0.as_ref();
        if let Some(log) = log {
            for (name, value) in tool.env.iter().filter_map(|(n, v)| Some((n, (*v)?))) {
                log.note(&format!("With {name}={}", value.to_string_lossy()));
            }
            let (path, args) = (tool.path.display(), tool.args.join(" "));
            log.note(&format!("Running {path} {args}"));
        }
        let scratch = Scratch {
            log,
            temp: None,
            env: tool.env,
            ..Scratch::default()
        };
        run_validation(tool.path, tool.args, tool.timeout, job, scratch)
    }
}

/// What a tool is given of the environment: `Some` sets a variable, `None` removes it, and every
/// other variable is inherited.
pub(crate) type Env<'a> = &'a [(&'a str, Option<&'a OsStr>)];

/// One run of a tool: the program, its arguments, its deadline and its environment.
pub(crate) struct Tool<'a> {
    pub(crate) path: &'a Path,
    pub(crate) args: &'a [String],
    pub(crate) timeout: Duration,
    pub(crate) env: Env<'a>,
}

fn run_validation(
    path: &Path,
    args: &[String],
    timeout: Duration,
    job: &JobHandle,
    scratch: Scratch<'_>,
) -> Result<(), ArchiveError> {
    let (started, log) = (Instant::now(), scratch.log);
    if let Some(log) = log {
        log.note(&format!(
            "Checking {} ({} s limit)",
            path.display(),
            timeout.as_secs()
        ));
    }
    let result = run_checked(path, args, timeout, job, scratch);
    if let Some(log) = log {
        let outcome = result
            .as_ref()
            .map_or_else(ToString::to_string, |()| "OK".into());
        log.note(&format!(
            "Check finished after {} ms: {outcome}",
            started.elapsed().as_millis()
        ));
    }
    result
}

/// How long to wait before each retry of a program that is briefly busy.
const BUSY_RETRY_DELAYS: [Duration; 5] = [
    Duration::from_millis(20),
    Duration::from_millis(40),
    Duration::from_millis(80),
    Duration::from_millis(160),
    Duration::from_millis(320),
];

/// Where the tools of one install write: their output, and their scratch files.
#[derive(Clone, Copy, Default)]
struct Scratch<'a> {
    /// The job's log, which takes the output of every tool; `None` discards it.
    log: Option<&'a JobLog>,
    /// The folder the tools put their temporary files in (`TMPDIR`), `None` for the system's. A
    /// package of several hundred megabytes is unpacked there, so it is a folder of the data disk:
    /// a small or full `/tmp` must not decide whether an engine can be installed.
    temp: Option<&'a Path>,
    /// What the tools are given of the environment beside `temp`.
    env: Env<'a>,
    /// What is ended when a tool is cancelled or past its deadline: its group, or, for a build,
    /// the descendants that left the group as well (`ending`).
    ending: Ending,
}

/// Starts `program` as an owned child, retrying while it is briefly busy; see
/// [`retry_while_busy`]. The program leads its own process group and dies with this process. Its
/// output goes to the log of `scratch` when there is one, else nowhere, and its temporary files to
/// the folder `scratch` names.
fn spawn_checked(
    program: &Path,
    args: &[String],
    job: &JobHandle,
    scratch: Scratch<'_>,
) -> Result<OwnedProcess, ArchiveError> {
    retry_while_busy(program, &BUSY_RETRY_DELAYS, job, || {
        // Starting consumes the command, so every attempt builds its own.
        let mut command = Command::new(program);
        let (out, err) = match scratch.log {
            Some(log) => log.stdio()?,
            None => (Stdio::null(), Stdio::null()),
        };
        command
            .args(args)
            .stdin(Stdio::null())
            .stdout(out)
            .stderr(err);
        if let Some(temp) = scratch.temp {
            command
                .env("TMPDIR", temp)
                .env("TEMP", temp)
                .env("TMP", temp);
        }
        for (name, value) in scratch.env {
            match value {
                Some(value) => command.env(name, value),
                None => command.env_remove(name),
            };
        }
        spawn_owned(&mut command)
    })
}

/// Runs `attempt`, which starts `program`. A file that is open for writing cannot be executed
/// ("Text file busy"), and that includes the copy of a descriptor held by a child that another
/// thread of this process has forked and not yet exec'd. The installer runs files it has just
/// written, so that case is retried after each of `delays`, checking for cancellation between
/// attempts; any other error, and the last busy error, is returned at once.
fn retry_while_busy<T>(
    program: &Path,
    delays: &[Duration],
    job: &JobHandle,
    mut attempt: impl FnMut() -> std::io::Result<T>,
) -> Result<T, ArchiveError> {
    let mut delays = delays.iter();
    loop {
        let error = match attempt() {
            Ok(started) => return Ok(started),
            Err(error) => error,
        };
        let busy = error.kind() == std::io::ErrorKind::ExecutableFileBusy;
        let Some(delay) = delays.next().filter(|_| busy) else {
            return Err(ArchiveError::Run {
                program: program.to_path_buf(),
                source: error,
            });
        };
        std::thread::sleep(*delay);
        job.check_cancelled()?;
    }
}

fn run_checked(
    program: &Path,
    args: &[String],
    timeout: Duration,
    job: &JobHandle,
    scratch: Scratch<'_>,
) -> Result<(), ArchiveError> {
    job.check_cancelled()?;
    let mut child = spawn_checked(program, args, job, scratch)?;
    let deadline = Instant::now() + timeout;
    loop {
        if job.is_cancelled() {
            scratch.ending.end(&mut child);
            return Err(Cancelled.into());
        }
        if let Some(status) = child.try_wait()? {
            if status.success() {
                return Ok(());
            }
            return Err(ArchiveError::ExitedWithStatus {
                program: program.to_path_buf(),
                status,
            });
        }
        if Instant::now() >= deadline {
            scratch.ending.end(&mut child);
            return Err(ArchiveError::DidNotFinish {
                program: program.to_path_buf(),
                seconds: timeout.as_secs(),
            });
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn python_in(root: &Path) -> PathBuf {
    #[cfg(windows)]
    {
        root.join("Scripts").join("python.exe")
    }
    #[cfg(unix)]
    {
        root.join("bin").join("python")
    }
}

#[cfg(test)]
mod archive_tests;
#[cfg(all(test, unix))]
mod cache_tests;
#[cfg(test)]
mod download_tests;
#[cfg(test)]
mod install_tests;
#[cfg(test)]
mod links_tests;
#[cfg(all(test, unix))]
mod parts_tests;
#[cfg(all(test, unix))]
mod python_env_tests;
#[cfg(test)]
mod resume_tests;
#[cfg(test)]
mod source_build_tests;
#[cfg(all(test, unix))]
pub(super) mod strata_layout_tests;
#[cfg(all(test, unix))]
mod toolchain_tests;
