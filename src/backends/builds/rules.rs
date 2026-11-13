//! Reading one `Detect` rule against an installed engine: the file rules read files, the version
//! rule asks the `ProbeHost` to run the program. Every function answers with a [`Finding`]; none
//! refuses anything, and a rule that cannot be evaluated is `Unknown`, not `Absent`.

use super::{Budget, ProbeCtx, ProbeHost};
use crate::backend_kind::features::{Anchor, Detect, FeatureDecl, FeatureState};
use crate::config::BackendRuntime;
use crate::platform::fs::open_regular_within;
use std::cell::RefCell;
use std::collections::HashMap;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The most of a JSON rule's file that is read. The document is parsed whole and a version file is
/// small, so a longer file is not one: its rule is `Unknown`, never a verdict from a partial read.
pub(super) const MAX_JSON_FILE: u64 = 4 * 1024 * 1024;

/// The most of any file a rule reads, scanning it or taking its digest: 4 GiB, a CUDA build's
/// libraries and then some. A longer file is not read at all (the size is looked at before the
/// open) and one that grows past it while it is read stops the read; either way the rule is
/// `Unknown`, never a verdict from a partial read.
pub(super) const MAX_SCAN_BYTES: u64 = 4 * 1024 * 1024 * 1024;

/// How much of a file `FileContains` reads at a time.
const SCAN_CHUNK: usize = 64 * 1024;

/// What the process rules may do in this pass.
pub(super) struct Probing<'a> {
    pub(super) host: &'a dyn ProbeHost,
    /// Asked right before each process starts: no process starts next to a model that serves.
    pub(super) ctx: &'a ProbeCtx,
    /// The deadline of one probe. A probe starts only when the budget has this much left.
    pub(super) per_probe: Duration,
    pub(super) budget: &'a Budget,
}

/// What one rule found.
pub(super) struct Finding {
    pub(super) state: FeatureState,
    /// A version the rule read, when it read one.
    pub(super) version: Option<String>,
    /// The rule was put off (a model serves, the budget is short, the probe timed out) and runs
    /// again at the next pass. Its state is `Unknown`, never a verdict.
    pub(super) deferred: bool,
}

impl Finding {
    fn of(state: FeatureState) -> Self {
        Self {
            state,
            version: None,
            deferred: false,
        }
    }

    fn unknown() -> Self {
        Self::of(FeatureState::Unknown)
    }

    fn deferred() -> Self {
        Self {
            deferred: true,
            ..Self::unknown()
        }
    }

    fn present_if(found: bool) -> Self {
        Self::of(if found {
            FeatureState::Present
        } else {
            FeatureState::Absent
        })
    }
}

pub(super) fn evaluate(
    detect: &Detect,
    runtime: &BackendRuntime,
    probing: &Probing<'_>,
    scans: &Scans,
) -> Finding {
    match *detect {
        Detect::ProgramContains {
            libraries,
            needle,
            parser,
        } => program_contains(runtime, scans, libraries, (needle, parser)),
        Detect::VersionOutput { args, at_least } => {
            version_output(runtime, probing, args, at_least)
        }
        Detect::FileExists { .. }
        | Detect::FileContains { .. }
        | Detect::JsonField { .. }
        | Detect::SourceHashes { .. } => evaluate_files(detect, runtime),
    }
}

/// A rule that reads files and nothing else, for a caller with no process host and no scans of
/// the program (`builds::evaluate`). A rule that needs either is `Unknown` here: it is not
/// evaluated, and says nothing about the build.
pub(super) fn evaluate_files(detect: &Detect, runtime: &BackendRuntime) -> Finding {
    match *detect {
        Detect::FileExists { anchor, path } => file_exists(runtime, anchor, path),
        Detect::FileContains {
            anchor,
            path,
            needle,
        } => file_contains(runtime, anchor, path, needle),
        Detect::JsonField {
            anchor,
            path,
            pointer,
            at_least,
        } => json_field(runtime, anchor, path, pointer, at_least),
        Detect::SourceHashes { anchor, files } => source_hashes(runtime, anchor, files),
        Detect::ProgramContains { .. } | Detect::VersionOutput { .. } => Finding::unknown(),
    }
}

/// The files the rules of `decls` read, for the cache key: a change to one of them is a new build.
pub(super) fn rule_files(runtime: &BackendRuntime, decls: &[FeatureDecl]) -> Vec<PathBuf> {
    let mut paths = Vec::new();
    for decl in decls {
        match decl.detect {
            Detect::FileExists { anchor, path }
            | Detect::FileContains { anchor, path, .. }
            | Detect::JsonField { anchor, path, .. } => {
                paths.extend(anchored(runtime, anchor, path));
            }
            Detect::ProgramContains { libraries, .. } => {
                paths.extend(library_paths(runtime, libraries));
            }
            Detect::SourceHashes { anchor, files } => {
                paths.extend(
                    files
                        .iter()
                        .filter_map(|(path, _)| anchored(runtime, anchor, path)),
                );
            }
            Detect::VersionOutput { .. } => {}
        }
    }
    paths
}

/// `relative` under the directory `anchor` names, without looking at the disk.
fn anchored(runtime: &BackendRuntime, anchor: Anchor, relative: &str) -> Option<PathBuf> {
    let base = match anchor {
        Anchor::Program => runtime
            .program
            .parent()
            .filter(|directory| !directory.as_os_str().is_empty())?,
        Anchor::RuntimeDir => runtime.runtime_dir.as_deref()?,
    };
    Some(base.join(relative))
}

/// Like [`anchored`], but only when the directory is there: a rule cannot say a file is missing
/// from a directory that does not exist.
fn located(runtime: &BackendRuntime, anchor: Anchor, relative: &str) -> Option<PathBuf> {
    let path = anchored(runtime, anchor, relative)?;
    let base = match anchor {
        Anchor::Program => runtime.program.parent()?,
        Anchor::RuntimeDir => runtime.runtime_dir.as_deref()?,
    };
    base.is_dir().then_some(path)
}

enum Contents {
    Bytes(Vec<u8>),
    Missing,
    Unreadable,
}

/// A JSON rule's file, whole; `Unreadable` when it is longer than [`MAX_JSON_FILE`] or is not a
/// regular file (a FIFO or a device is never opened).
fn read_json_file(runtime: &BackendRuntime, anchor: Anchor, relative: &str) -> Contents {
    let Some(path) = located(runtime, anchor, relative) else {
        return Contents::Unreadable;
    };
    let mut bytes = Vec::new();
    let read = open_regular_within(&path, MAX_JSON_FILE).and_then(|file| {
        file.take(MAX_JSON_FILE.saturating_add(1))
            .read_to_end(&mut bytes)
    });
    match read {
        Ok(_) if u64::try_from(bytes.len()).unwrap_or(u64::MAX) > MAX_JSON_FILE => {
            Contents::Unreadable
        }
        Ok(_) => Contents::Bytes(bytes),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Contents::Missing,
        Err(_) => Contents::Unreadable,
    }
}

fn file_exists(runtime: &BackendRuntime, anchor: Anchor, relative: &str) -> Finding {
    match located(runtime, anchor, relative).map(|path| path.try_exists()) {
        Some(Ok(found)) => Finding::present_if(found),
        Some(Err(_)) | None => Finding::unknown(),
    }
}

fn file_contains(
    runtime: &BackendRuntime,
    anchor: Anchor,
    relative: &str,
    needle: &str,
) -> Finding {
    let Some(path) = located(runtime, anchor, relative) else {
        return Finding::unknown();
    };
    let mut file = match open_regular_within(&path, MAX_SCAN_BYTES) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Finding::of(FeatureState::Absent);
        }
        Err(_) => return Finding::unknown(),
    };
    // The file is a program of any size up to the cap: it is streamed, never loaded, and a read
    // that fails part way is a rule that was not evaluated, not a needle that is missing.
    match stream_contains(&mut file, needle.as_bytes()) {
        Ok(found) => Finding::present_if(found),
        Err(_) => Finding::unknown(),
    }
}

/// What reading one file for the texts of a runtime's program rules found.
#[derive(Clone)]
pub(super) enum Scanned {
    Missing,
    Unreadable,
    /// Read to its end; entry `i` says whether text `i` of the [`Scans`] is in it.
    Read(Vec<bool>),
}

/// The texts the program rules of one runtime look for and the files read for them. A file is
/// read once, for every text at a time, however many rules name it: a static server of hundreds
/// of megabytes is not read once per feature.
pub(super) struct Scans {
    texts: Vec<&'static str>,
    files: RefCell<HashMap<PathBuf, Scanned>>,
}

impl Scans {
    /// The scans for the program rules among `decls`.
    pub(super) fn of(decls: &[FeatureDecl]) -> Self {
        let mut texts: Vec<&'static str> = Vec::new();
        let wanted = decls.iter().filter_map(|decl| match decl.detect {
            Detect::ProgramContains { needle, parser, .. } => Some([needle, parser]),
            _ => None,
        });
        for text in wanted.flatten() {
            if !texts.contains(&text) {
                texts.push(text);
            }
        }
        Self {
            texts,
            files: RefCell::default(),
        }
    }

    /// What reading `path` found, from the first time it was read.
    pub(super) fn scanned(&self, path: &Path) -> Scanned {
        if let Some(known) = self.files.borrow().get(path) {
            return known.clone();
        }
        let found = self.read(path);
        self.files
            .borrow_mut()
            .insert(path.to_path_buf(), found.clone());
        found
    }

    fn read(&self, path: &Path) -> Scanned {
        let mut file = match open_regular_within(path, MAX_SCAN_BYTES) {
            Ok(file) => file,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Scanned::Missing,
            Err(_) => return Scanned::Unreadable,
        };
        let needles: Vec<&[u8]> = self.texts.iter().map(|text| text.as_bytes()).collect();
        stream_find(&mut file, &needles).map_or(Scanned::Unreadable, Scanned::Read)
    }

    /// Whether `text`, one of the rules', is among `found`.
    fn holds(&self, found: &[bool], text: &str) -> bool {
        self.texts
            .iter()
            .position(|known| *known == text)
            .is_some_and(|at| found.get(at).copied().unwrap_or(false))
    }
}

/// The program as the rules read it: the file `PATH` finds for a bare name, with symbolic links
/// followed, so that the libraries are looked for beside the real file (the loader finds them
/// there). `None` for a bare name `PATH` does not find: the working directory is no place to look
/// for an engine.
pub(super) fn program_path(runtime: &BackendRuntime) -> Option<PathBuf> {
    let found = super::program_file(&runtime.program);
    if found.components().count() == 1 {
        return None;
    }
    Some(std::fs::canonicalize(&found).unwrap_or(found))
}

/// The shared `libraries` beside the program. Without a program to look beside there are none.
pub(super) fn library_paths(runtime: &BackendRuntime, libraries: &[&str]) -> Vec<PathBuf> {
    let program = program_path(runtime);
    let Some(directory) = program.as_deref().and_then(Path::parent) else {
        return Vec::new();
    };
    libraries
        .iter()
        .map(|library| directory.join(library))
        .collect()
}

/// The program, then the libraries that exist beside it, for `needle`, each file read once. The
/// program decides first: one that cannot be read leaves the rule unevaluated, so that a program
/// being replaced or a wrong path never reads as a build without the feature. A build is absent
/// the feature only when a file read has the `parser` text, which proves the options were read.
fn program_contains(
    runtime: &BackendRuntime,
    scans: &Scans,
    libraries: &[&str],
    (needle, parser): (&str, &str),
) -> Finding {
    let Some(program) = program_path(runtime) else {
        return Finding::unknown();
    };
    if !matches!(scans.scanned(&program), Scanned::Read(_)) {
        return Finding::unknown();
    }
    let (mut unreadable, mut parsed) = (false, false);
    let files = std::iter::once(program).chain(library_paths(runtime, libraries));
    for file in files {
        match scans.scanned(&file) {
            Scanned::Read(found) if scans.holds(&found, needle) => {
                return Finding::of(FeatureState::Present);
            }
            Scanned::Read(found) => parsed |= scans.holds(&found, parser),
            Scanned::Missing => {}
            Scanned::Unreadable => unreadable = true,
        }
    }
    if unreadable || !parsed {
        Finding::unknown()
    } else {
        Finding::of(FeatureState::Absent)
    }
}

/// Whether `reader` holds `needle`, however long it is. See [`stream_find`].
pub(super) fn stream_contains(reader: &mut impl Read, needle: &[u8]) -> io::Result<bool> {
    Ok(stream_find(reader, &[needle])?[0])
}

/// Which of `needles` `reader` holds, in one pass, up to [`MAX_SCAN_BYTES`]. See
/// [`stream_find_within`].
pub(super) fn stream_find(reader: &mut impl Read, needles: &[&[u8]]) -> io::Result<Vec<bool>> {
    stream_find_within(reader, needles, MAX_SCAN_BYTES)
}

/// Which of `needles` `reader` holds, in one pass. It reads chunks that overlap by one byte less
/// than the longest needle, so a match across two chunks is found, keeps no more than one chunk,
/// and stops at once when every needle is found (an empty needle always is, and a reader that
/// would fail is not read when nothing is left to look for). A reader that goes on past `limit`
/// bytes with a needle still missing is `ErrorKind::FileTooLarge`: the scan stops, since a text
/// not found in a part of the input says nothing about the rest.
pub(super) fn stream_find_within(
    reader: &mut impl Read,
    needles: &[&[u8]],
    limit: u64,
) -> io::Result<Vec<bool>> {
    let mut found: Vec<bool> = needles.iter().map(|needle| needle.is_empty()).collect();
    let longest = needles.iter().map(|needle| needle.len()).max().unwrap_or(0);
    let Some(overlap) = longest.checked_sub(1) else {
        return Ok(found);
    };
    if found.iter().all(|hit| *hit) {
        return Ok(found);
    }
    let mut buffer = vec![0; overlap + SCAN_CHUNK.max(longest)];
    let (mut kept, mut total) = (0, 0u64);
    loop {
        let count = match reader.read(&mut buffer[kept..]) {
            Ok(0) => return Ok(found),
            Ok(count) => count,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };
        total = total.saturating_add(u64::try_from(count).unwrap_or(u64::MAX));
        let filled = kept + count;
        for (needle, hit) in needles.iter().zip(&mut found) {
            *hit = *hit
                || buffer[..filled]
                    .windows(needle.len())
                    .any(|window| window == *needle);
        }
        if found.iter().all(|hit| *hit) {
            return Ok(found);
        }
        if total > limit {
            return Err(io::Error::from(io::ErrorKind::FileTooLarge));
        }
        kept = overlap.min(filled);
        buffer.copy_within(filled - kept..filled, 0);
    }
}

fn json_field(
    runtime: &BackendRuntime,
    anchor: Anchor,
    relative: &str,
    pointer: &str,
    at_least: Option<&str>,
) -> Finding {
    let bytes = match read_json_file(runtime, anchor, relative) {
        Contents::Bytes(bytes) => bytes,
        Contents::Missing => return Finding::of(FeatureState::Absent),
        Contents::Unreadable => return Finding::unknown(),
    };
    let Ok(document) = serde_json::from_slice::<serde_json::Value>(&bytes) else {
        return Finding::unknown();
    };
    match document.pointer(pointer) {
        None | Some(serde_json::Value::Null) => Finding::of(FeatureState::Absent),
        Some(serde_json::Value::String(text)) if text.is_empty() => {
            Finding::of(FeatureState::Absent)
        }
        Some(serde_json::Value::String(version)) => Finding {
            state: version_state(version, at_least),
            version: Some(version.clone()),
            deferred: false,
        },
        Some(_) => Finding::of(FeatureState::Present),
    }
}

fn version_output(
    runtime: &BackendRuntime,
    probing: &Probing<'_>,
    args: &[&str],
    at_least: &str,
) -> Finding {
    // A probe starts only with its whole deadline: one cut short by the budget would be killed
    // for want of time and read as a failure. The model question comes last, right before the
    // process, since a model may have started while the pass ran.
    if probing.budget.remaining() < probing.per_probe || probing.ctx.model_serving() {
        return Finding::deferred();
    }
    let output = match probing.host.run(&runtime.program, args, probing.per_probe) {
        Ok(output) => output,
        // The engine may only have been slow once (a cold start): try it again at the next pass.
        Err(error) if error.kind() == io::ErrorKind::TimedOut => return Finding::deferred(),
        Err(_) => return Finding::unknown(),
    };
    let version = output
        .success
        .then(|| first_version(&output.text))
        .flatten();
    match version {
        Some(version) => Finding {
            state: version_state(&version, Some(at_least)),
            version: Some(version),
            deferred: false,
        },
        None => Finding::unknown(),
    }
}

fn source_hashes(runtime: &BackendRuntime, anchor: Anchor, files: &[(&str, u64)]) -> Finding {
    let mut unreadable = false;
    for (relative, pinned) in files {
        let digest = located(runtime, anchor, relative).map(|path| file_digest(&path));
        match digest {
            Some(Ok(found)) if found == *pinned => {}
            Some(Ok(_)) => return Finding::of(FeatureState::Absent),
            // A pinned file that is not there was not read, so it cannot differ: an install
            // without its sources says nothing about the feature.
            Some(Err(_)) | None => unreadable = true,
        }
    }
    if unreadable {
        Finding::unknown()
    } else {
        Finding::of(FeatureState::Present)
    }
}

/// FNV-1a 64 of the file's bytes, the digest the pinned source hashes were taken with. A file
/// that is not a regular file, or is longer than [`MAX_SCAN_BYTES`], has none.
fn file_digest(path: &Path) -> io::Result<u64> {
    digest_within(
        &mut open_regular_within(path, MAX_SCAN_BYTES)?,
        MAX_SCAN_BYTES,
    )
}

/// The digest of `reader`, `ErrorKind::FileTooLarge` when it has more than `limit` bytes.
pub(super) fn digest_within(reader: &mut impl Read, limit: u64) -> io::Result<u64> {
    let mut buffer = [0; 16 * 1024];
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    let mut total = 0u64;
    loop {
        let count = match reader.read(&mut buffer) {
            Ok(0) => return Ok(hash),
            Ok(count) => count,
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        };
        total = total.saturating_add(u64::try_from(count).unwrap_or(u64::MAX));
        if total > limit {
            return Err(io::Error::from(io::ErrorKind::FileTooLarge));
        }
        for byte in &buffer[..count] {
            hash = (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
}

/// Present when `found` is at least `at_least` (or there is no minimum), absent when older,
/// unknown when it does not read as a version.
fn version_state(found: &str, at_least: Option<&str>) -> FeatureState {
    let Some(minimum) = at_least else {
        return FeatureState::Present;
    };
    match version_at_least(found, minimum) {
        Some(true) => FeatureState::Present,
        Some(false) => FeatureState::Absent,
        None => FeatureState::Unknown,
    }
}

/// The first dotted number in `text` (`strata 0.1.50`, `version: 4567 (abc)`, `v1.2.3-rc1`), as
/// written, without a leading `v` or a trailing suffix.
pub(super) fn first_version(text: &str) -> Option<String> {
    text.split(|c: char| c.is_whitespace() || "(),;:=[]".contains(c))
        .map(|word| word.strip_prefix(['v', 'V']).unwrap_or(word))
        .find(|word| word.starts_with(|c: char| c.is_ascii_digit()))
        .map(|word| {
            let end = word
                .find(|c: char| !(c.is_ascii_digit() || c == '.'))
                .unwrap_or(word.len());
            word[..end].trim_end_matches('.').to_owned()
        })
}

/// Whether `found` is not older than `minimum`, comparing the dotted numbers component by
/// component (a missing component is 0). `None` when either does not start with a number.
pub(super) fn version_at_least(found: &str, minimum: &str) -> Option<bool> {
    let (found, minimum) = (components(found)?, components(minimum)?);
    let width = found.len().max(minimum.len());
    let pad = |mut parts: Vec<u64>| {
        parts.resize(width, 0);
        parts
    };
    Some(pad(found) >= pad(minimum))
}

fn components(version: &str) -> Option<Vec<u64>> {
    version
        .trim()
        .trim_start_matches(['v', 'V'])
        .split('.')
        .map(|part| {
            let digits = part
                .find(|c: char| !c.is_ascii_digit())
                .map_or(part, |end| &part[..end]);
            digits.parse::<u64>().ok()
        })
        .collect()
}
