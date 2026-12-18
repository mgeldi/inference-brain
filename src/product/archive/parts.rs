//! Installing an `InstallSource::Archives` plan: several release archives that end in one tree,
//! the way Strata's Control bundle and its engine package do.
//!
//! `check_system` judges the host before a byte is fetched (`product::glibcxx`: the engine needs a
//! C++ runtime of GCC 12 or newer). `install` then stages every part below **one payload** and
//! takes them strictly in turn: download into the part's entry of the **download cache**
//! (`product::fetch`, resumable, and the entry outlives this job), SHA-256 of the whole file
//! against the part's own pin **there**, the verified file moved into the job's staging and
//! unpacked below the part's `dest` with its own `strip`, `include` and `exclude` filters, and that
//! staged copy deleted before the next part is fetched. A part that fails ends the install with its number and
//! file name; nothing is published by this module, and the caller removes the stage on any error,
//! so a bad digest on the last part leaves nothing behind — the cache entry of a cancelled part is
//! the exception, and is there for the next install of the same file.
//! When every part is in, the links of the finished tree are audited (`links::audit`, because a
//! later part can change where an earlier link leads), the payload is checked for the program and
//! the required files, and the plan's **checks** are run, in order, against the staged tree: each is
//! one program with its arguments, a version or help check or an import line run with the bundled
//! interpreter, and never inference. A tree no check was run on is not installed: `validate`
//! refuses a plan without one.
//!
//! Entries of every part are held to the rules of one archive (`strip_path`, `links`, the entry limit
//! of each archive, the size limit counted over all parts together), and a part can never write over
//! a file an earlier part made. Start at `install`.

use super::{
    ArchiveError, Cache, Extraction, MAX_ARCHIVE_BYTES, Scope, Site, extract_scoped, links,
    make_executable, run_validation, validate_payload, validate_relative, verify_cached,
};
use crate::product::fetch::{self, FetchError, Terms};
use crate::product::glibcxx;
use crate::product::jobs::JobHandle;
use crate::product::types::{
    ArchiveFormat, ArchivePart, InstallPlan, InstallSource, JobStage, SystemRequirement,
    ValidationCheck,
};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The most archives one plan may have.
pub(super) const MAX_PARTS: usize = 8;
/// How long one check may run: a cold import of a bundled interpreter's packages compiles them.
const CHECK_SECONDS: u64 = if cfg!(windows) { 120 } else { 60 };

/// Refuses an `Archives` plan that is incomplete or unsafe before anything is fetched. Any other
/// kind of plan passes: its own rules are in `validate_plan`.
pub(super) fn validate(plan: &InstallPlan) -> Result<(), ArchiveError> {
    let InstallSource::Archives {
        parts,
        executable,
        required_files,
        checks,
        system_requirements,
    } = &plan.source
    else {
        return Ok(());
    };
    if parts.is_empty() || checks.is_empty() {
        return Err(ArchiveError::PlanIncomplete);
    }
    if parts.len() > MAX_PARTS {
        return Err(ArchiveError::TooManyParts);
    }
    parts.iter().try_for_each(validate_part)?;
    validate_relative(executable)?;
    required_files
        .iter()
        .try_for_each(|path| validate_relative(path))?;
    checks.iter().try_for_each(validate_check)?;
    for requirement in system_requirements {
        let SystemRequirement::Glibcxx { minimum } = requirement;
        minimum.parse::<glibcxx::Version>()?;
    }
    Ok(())
}

pub(super) fn validate_part(part: &ArchivePart) -> Result<(), ArchiveError> {
    require_https(&part.url)?;
    if part.bytes.is_some_and(|bytes| bytes > MAX_ARCHIVE_BYTES) {
        return Err(ArchiveError::ArchiveTooLarge);
    }
    if part.sha256.len() != 64 || !part.sha256.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err(ArchiveError::ChecksumShape);
    }
    if matches!(part.format, ArchiveFormat::RawExecutable) {
        return Err(ArchiveError::PartNotAnArchive);
    }
    if !part.dest.as_os_str().is_empty() {
        validate_relative(&part.dest)?;
    }
    part.include
        .iter()
        .chain(part.exclude.iter())
        .try_for_each(|path| validate_relative(path))
}

pub(super) fn validate_check(check: &ValidationCheck) -> Result<(), ArchiveError> {
    let unsafe_text = |text: &str| text.contains(['\0', '\n', '\r']);
    if check.label.trim().is_empty()
        || unsafe_text(&check.label)
        || check.args.iter().any(|arg| arg.contains('\0'))
    {
        return Err(ArchiveError::PlanIncomplete);
    }
    validate_relative(&check.program)
}

/// An https URL; in a test build a thread that holds a [`LoopbackHttp`] may also use plain http to
/// `127.0.0.1`, so the install can be exercised against a local server. Nothing else is allowed.
fn require_https(url: &str) -> Result<(), ArchiveError> {
    if url.starts_with("https://") || loopback_allowed(url) {
        Ok(())
    } else {
        Err(ArchiveError::NotHttps)
    }
}

#[cfg(all(test, unix))]
thread_local! {
    static LOOPBACK_HTTP: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Lets the thread that holds it install from `http://127.0.0.1:<port>/..` (Unix test builds only):
/// the HTTPS rule stays what `install` enforces everywhere else, and a test that checks it simply
/// holds no guard.
#[cfg(all(test, unix))]
pub(in crate::product) struct LoopbackHttp;

#[cfg(all(test, unix))]
impl LoopbackHttp {
    pub(in crate::product) fn allow() -> Self {
        LOOPBACK_HTTP.set(true);
        Self
    }
}

#[cfg(all(test, unix))]
impl Drop for LoopbackHttp {
    fn drop(&mut self) {
        LOOPBACK_HTTP.set(false);
    }
}

#[cfg(all(test, unix))]
fn loopback_allowed(url: &str) -> bool {
    LOOPBACK_HTTP.get() && url.starts_with("http://127.0.0.1:")
}

#[cfg(not(all(test, unix)))]
fn loopback_allowed(_url: &str) -> bool {
    false
}

/// Judges the host against what the plan says it needs, looking for libraries in `dirs`. Reads
/// files and runs nothing; a host this does not apply to (not Linux) passes.
pub(super) fn check_system(plan: &InstallPlan, dirs: &[PathBuf]) -> Result<(), ArchiveError> {
    let InstallSource::Archives {
        system_requirements,
        ..
    } = &plan.source
    else {
        return Ok(());
    };
    if !cfg!(target_os = "linux") {
        return Ok(());
    }
    for requirement in system_requirements {
        let SystemRequirement::Glibcxx { minimum } = requirement;
        let minimum = minimum.parse::<glibcxx::Version>()?;
        glibcxx::require(&minimum, dirs)?;
    }
    Ok(())
}

/// Which archive of how many.
#[derive(Clone, Copy)]
struct Turn {
    number: usize,
    count: usize,
}

impl std::fmt::Display for Turn {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{} of {}", self.number, self.count)
    }
}

/// Stages every part of an `Archives` plan below `site.stage/payload`, checks the whole and returns
/// the payload directory. The stage is the caller's to remove when this fails. Every part is
/// downloaded into its own entry of the download cache (`site.cache`) and verified there: a cancel
/// or a failed transfer leaves that entry for the next install of the same file.
pub(super) fn install(
    plan: &InstallPlan,
    site: &Site<'_>,
    job: &JobHandle,
) -> Result<PathBuf, ArchiveError> {
    let InstallSource::Archives {
        parts,
        executable,
        required_files,
        checks,
        ..
    } = &plan.source
    else {
        return Err(ArchiveError::NotAnArchivePlan);
    };
    let payload = stage_parts(parts, site, job)?;
    validate_payload(&payload, executable, required_files)?;
    make_executable(&payload.join(executable))?;
    let log = super::JobLog::open(job)?;
    run_checks(&payload, checks, job, log.as_ref())?;
    Ok(payload)
}

pub(super) fn stage_parts(
    parts: &[ArchivePart],
    site: &Site<'_>,
    job: &JobHandle,
) -> Result<PathBuf, ArchiveError> {
    parts.iter().try_for_each(validate_part)?;
    site.cache.prepare()?;
    let payload = site.stage.join("payload");
    std::fs::create_dir(&payload)?;
    // One bar for every part: with each part's size in the plan, the job counts the bytes of all
    // of them against their sum, so the total does not change from part to part.
    let whole = parts.iter().map(|part| part.bytes).sum::<Option<u64>>();
    let mut before = 0u64;
    let mut unpacked = 0u64;
    for (index, part) in parts.iter().enumerate() {
        let turn = Turn {
            number: index + 1,
            count: parts.len(),
        };
        let spanned = whole.map(|whole| job.within(before, whole));
        let staging = Staging {
            payload: &payload,
            stage: site.stage,
            cache: site.cache,
            job: spanned.as_ref().unwrap_or(job),
        };
        unpacked = staging
            .part(part, turn, unpacked)
            .map_err(|error| in_part(error, turn, part))?;
        before = before.saturating_add(part.bytes.unwrap_or(0));
    }
    links::audit(&payload)?;
    Ok(payload)
}

/// Where the parts of one install are put: the payload they unpack into, the job's staging folder
/// a verified archive is moved into, and the download cache the transfer writes into.
struct Staging<'a> {
    payload: &'a Path,
    stage: &'a Path,
    cache: &'a Cache,
    job: &'a JobHandle,
}

impl Staging<'_> {
    /// Downloads, verifies and unpacks one part; returns the bytes unpacked by all parts so far.
    /// The bytes land in the part's entry of the download cache and are checked there; only the
    /// verified file is moved into the stage, and the entry of a part whose digest did not match is
    /// dropped.
    fn part(&self, part: &ArchivePart, turn: Turn, unpacked: u64) -> Result<u64, ArchiveError> {
        self.job.check_cancelled()?;
        self.job.running(
            JobStage::Downloading,
            format!("Downloading runtime archive {turn}"),
        );
        let bound = part
            .bytes
            .map_or(MAX_ARCHIVE_BYTES, |bytes| bytes.min(MAX_ARCHIVE_BYTES));
        let cached = self.cache.part(&part.sha256);
        fetch::get_file(&part.url, &cached, &Terms::installer(bound), self.job)
            .map_err(|error| over_stated_size(error, part))?;
        self.job.check_cancelled()?;
        self.job.running(
            JobStage::Verifying,
            format!("Checking release checksum {turn}"),
        );
        verify_cached(&cached, &part.sha256, self.cache)?;
        self.job.check_cancelled()?;
        self.job.running(
            JobStage::Extracting,
            format!("Extracting verified runtime {turn}"),
        );
        let staged = self.stage.join(format!("part-{}.download", turn.number));
        self.cache.promote(&cached, &staged)?;
        let total = self.unpack(part, &staged, unpacked)?;
        std::fs::remove_file(&staged)?;
        Ok(total)
    }

    /// Extracts the verified archive `downloaded` below the part's folder of the payload.
    fn unpack(
        &self,
        part: &ArchivePart,
        downloaded: &Path,
        unpacked: u64,
    ) -> Result<u64, ArchiveError> {
        links::admit(self.payload, &part.dest, links::Entry::Folder)?;
        let destination = self.payload.join(&part.dest);
        std::fs::create_dir_all(&destination)?;
        extract_scoped(
            &Extraction {
                archive: downloaded,
                destination: &destination,
                format: &part.format,
                executable: Path::new(""),
                strip: part.strip_components,
                job: self.job,
            },
            &Scope {
                root: self.payload,
                include: &part.include,
                exclude: &part.exclude,
                unpacked,
            },
        )
    }
}

/// A download that went past the size the release states says so, instead of naming the 2 GiB
/// limit of the installer that it did not reach.
fn over_stated_size(error: FetchError, part: &ArchivePart) -> ArchiveError {
    match (&error, part.bytes) {
        (FetchError::TooLarge { .. } | FetchError::LimitExceeded { .. }, Some(bytes))
            if bytes < MAX_ARCHIVE_BYTES =>
        {
            ArchiveError::PartLargerThanStated { bytes }
        }
        _ => error.into(),
    }
}

/// `error` with the archive it happened in, except a cancel, which is not a failure of the archive.
fn in_part(error: ArchiveError, turn: Turn, part: &ArchivePart) -> ArchiveError {
    if matches!(error, ArchiveError::Cancelled(_)) {
        return error;
    }
    ArchiveError::Part {
        number: turn.number,
        count: turn.count,
        name: file_name_of(&part.url),
        source: Box::new(error),
    }
}

/// The last segment of the URL's path: the file the release calls the archive.
fn file_name_of(url: &str) -> String {
    let path = url.split(['?', '#']).next().unwrap_or(url);
    path.rsplit('/')
        .find(|segment| !segment.is_empty())
        .unwrap_or(path)
        .to_owned()
}

/// Runs the plan's checks against the staged tree, in order; the first that fails ends the install
/// and is named. Their output goes into `log`, which the caller opened: opening the job's log
/// empties it, so a caller that has written to it already (a build's compiler output) passes its own.
pub(super) fn run_checks(
    payload: &Path,
    checks: &[ValidationCheck],
    job: &JobHandle,
    log: Option<&super::JobLog>,
) -> Result<(), ArchiveError> {
    for check in checks {
        job.check_cancelled()?;
        job.running(JobStage::Validating, format!("Checking {}", check.label));
        run_validation(
            &payload.join(&check.program),
            &check.args,
            Duration::from_secs(CHECK_SECONDS),
            job,
            super::Scratch {
                log,
                ..super::Scratch::default()
            },
        )
        .map_err(|error| match error {
            ArchiveError::Cancelled(_) => error,
            other => ArchiveError::CheckFailed {
                label: check.label.clone(),
                source: Box::new(other),
            },
        })?;
    }
    Ok(())
}
