//! Which `GLIBCXX_*` symbol versions the host's C++ runtime library (`libstdc++.so.6`) defines,
//! read from the library's ELF file **without running anything**, and the refusal, in plain words,
//! of an install whose engine needs a newer one.
//!
//! A prebuilt engine links the system's `libstdc++` and fails at start (`version 'GLIBCXX_3.4.30'
//! not found`) when the host's library is older than the compiler that built it. That is known
//! before a package of hundreds of megabytes is downloaded: the library lists every symbol version
//! it defines in its `.gnu.version_d` section. [`require`] finds the library in the usual folders
//! ([`library_dirs`]) and judges it; [`defined_versions`] is the reader, over bytes, so a test hands
//! it a library it built itself.
//!
//! The reader accepts little-endian ELF64, the only kind a 64-bit Linux engine is linked against,
//! and treats every offset as untrusted: a truncated or hostile file is an error, never a panic or
//! an out-of-range read. The file is read whole but at most [`MAX_LIBRARY_BYTES`]. Start at
//! [`require`]. No locks, no process, no network.
//!
//! Platforms: the reader and the version logic are portable bytes-and-paths code and are tested on
//! every target (a Windows build can read a Linux library file). The folders and the `:`-separated
//! `LD_LIBRARY_PATH` are Linux's on every host, and the install makes the check on Linux only
//! (`archive::parts::check_system`); the plan type that asks for it exists everywhere.

use std::ffi::{OsStr, OsString};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::str::FromStr;

/// The most bytes of a library file that are read; `libstdc++` is a few megabytes.
const MAX_LIBRARY_BYTES: u64 = 64 * 1024 * 1024;
/// The most symbol versions one library may list before the reader gives up.
const MAX_DEFINITIONS: usize = 100_000;
const LIBRARY_NAME: &str = "libstdc++.so.6";
/// `sh_type` of the section that lists the versions a library defines (`SHT_GNU_verdef`).
const SHT_GNU_VERDEF: u32 = 0x6fff_fffd;
const ELF_MAGIC: &[u8] = b"\x7fELF";
const ELFCLASS64: u8 = 2;
const ELFDATA2LSB: u8 = 1;

/// A dotted version such as `3.4.30`. Missing trailing parts count as zero when two are compared,
/// so `3.4` equals `3.4.0`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Version(Vec<u32>);

impl Ord for Version {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        let length = self.0.len().max(other.0.len());
        let part = |version: &Self, index: usize| version.0.get(index).copied().unwrap_or(0);
        (0..length)
            .map(|index| part(self, index).cmp(&part(other, index)))
            .find(|order| order.is_ne())
            .unwrap_or(std::cmp::Ordering::Equal)
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl FromStr for Version {
    type Err = GlibcxxError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let parts = text
            .split('.')
            .map(|part| {
                let numeric = !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit());
                numeric.then(|| part.parse::<u32>().ok()).flatten()
            })
            .collect::<Option<Vec<_>>>();
        match parts {
            Some(parts) if (1..=4).contains(&parts.len()) => Ok(Self(parts)),
            _ => Err(GlibcxxError::VersionShape {
                text: text.to_owned(),
            }),
        }
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let text = self
            .0
            .iter()
            .map(u32::to_string)
            .collect::<Vec<_>>()
            .join(".");
        formatter.write_str(&text)
    }
}

/// Why the host's C++ runtime is not enough, or could not be judged.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum GlibcxxError {
    #[error("\"{text}\" is not a version such as 3.4.30")]
    VersionShape { text: String },
    #[error(
        "This system has no libstdc++ in the usual library folders, and the engine needs it \
         (symbol version GLIBCXX_{needed} or newer). Install the C++ runtime library of your \
         distribution (the libstdc++ package), then try again."
    )]
    NotFound { needed: String },
    #[error(
        "This system's libstdc++ is too old for the engine: {} defines GLIBCXX_{found} at most \
         and the engine needs GLIBCXX_{needed}. Update the system's C++ runtime library (the \
         libstdc++ package of your distribution, from a GCC release that has GLIBCXX_{needed}), \
         then try again.",
        path.display()
    )]
    TooOld {
        path: PathBuf,
        found: String,
        needed: String,
    },
    #[error("cannot read {}: {reason}", path.display())]
    Unreadable { path: PathBuf, reason: String },
}

/// Succeeds when a `libstdc++.so.6` in `dirs` defines `GLIBCXX_<minimum>` or newer. Several
/// folders can hold one (a toolchain's own, the system's): the engine loads one of them and which
/// one depends on the loader's cache, which is not read here, so the install goes on when **any**
/// does. A wrong "yes" is caught by the check that runs the staged engine; a wrong "no" would
/// refuse an install that works.
pub(crate) fn require(minimum: &Version, dirs: &[PathBuf]) -> Result<(), GlibcxxError> {
    let mut best: Option<(PathBuf, Version)> = None;
    let mut unreadable = None;
    for path in dirs.iter().map(|dir| dir.join(LIBRARY_NAME)) {
        if !path.is_file() {
            continue;
        }
        match highest_defined(&path) {
            Ok(found) if &found >= minimum => return Ok(()),
            Ok(found) if best.as_ref().is_none_or(|(_, kept)| &found > kept) => {
                best = Some((path, found));
            }
            Ok(_) => {}
            Err(error) => {
                unreadable.get_or_insert(error);
            }
        }
    }
    if let Some((path, found)) = best {
        return Err(GlibcxxError::TooOld {
            path,
            found: found.to_string(),
            needed: minimum.to_string(),
        });
    }
    Err(unreadable.unwrap_or_else(|| GlibcxxError::NotFound {
        needed: minimum.to_string(),
    }))
}

/// The folders a program started by this application finds a system library in, in the order of
/// the search: the ones `ld_library_path` names, then the usual ones of the distributions
/// (`/usr/lib64` of Fedora and SUSE, the multiarch folder of Debian and Ubuntu, `/usr/lib` of Arch).
///
/// `LD_LIBRARY_PATH` is a Linux variable and is **always** separated by `:`, whatever system this
/// code is built for: `std::env::split_paths` would split on `;` on Windows, where the check is
/// not made at all but the function still runs under test.
pub(crate) fn library_dirs(ld_library_path: Option<&OsStr>) -> Vec<PathBuf> {
    let mut dirs = ld_library_path.map(split_search_path).unwrap_or_default();
    let multiarch = format!("{}-linux-gnu", std::env::consts::ARCH);
    dirs.extend(
        [
            "/usr/lib64".to_owned(),
            "/lib64".to_owned(),
            format!("/usr/lib/{multiarch}"),
            format!("/lib/{multiarch}"),
            "/usr/lib".to_owned(),
            "/lib".to_owned(),
            "/usr/local/lib64".to_owned(),
            "/usr/local/lib".to_owned(),
        ]
        .map(PathBuf::from),
    );
    dirs
}

/// The non-empty entries of a `:`-separated search path, byte for byte where the system's paths
/// are bytes.
#[cfg(unix)]
fn split_search_path(paths: &OsStr) -> Vec<PathBuf> {
    use std::os::unix::ffi::OsStrExt;
    paths
        .as_bytes()
        .split(|byte| *byte == b':')
        .filter(|entry| !entry.is_empty())
        .map(|entry| PathBuf::from(OsStr::from_bytes(entry)))
        .collect()
}

/// The non-empty entries of a `:`-separated search path.
#[cfg(not(unix))]
fn split_search_path(paths: &OsStr) -> Vec<PathBuf> {
    paths
        .to_string_lossy()
        .split(':')
        .filter(|entry| !entry.is_empty())
        .map(PathBuf::from)
        .collect()
}

/// The folders of [`library_dirs`] for the environment this process runs in.
pub(crate) fn host_library_dirs() -> Vec<PathBuf> {
    let search: Option<OsString> = std::env::var_os("LD_LIBRARY_PATH");
    library_dirs(search.as_deref())
}

/// The newest `GLIBCXX_*` version the library at `path` defines.
fn highest_defined(path: &Path) -> Result<Version, GlibcxxError> {
    let unreadable = |reason: String| GlibcxxError::Unreadable {
        path: path.to_owned(),
        reason,
    };
    let mut bytes = Vec::new();
    std::fs::File::open(path)
        .and_then(|file| file.take(MAX_LIBRARY_BYTES).read_to_end(&mut bytes))
        .map_err(|error| unreadable(error.to_string()))?;
    defined_versions(&bytes)
        .map_err(|problem| unreadable(problem.to_string()))?
        .iter()
        .filter_map(|name| name.strip_prefix("GLIBCXX_"))
        .filter_map(|text| text.parse::<Version>().ok())
        .max()
        .ok_or_else(|| unreadable("it defines no GLIBCXX version".to_owned()))
}

/// What is wrong with a file that is not the library the reader expects.
#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub(crate) enum ElfProblem {
    #[error("it is not an ELF file")]
    NotElf,
    #[error("it is not a 64-bit little-endian ELF file")]
    Unsupported,
    #[error("its section table is cut short or inconsistent")]
    Malformed,
    #[error("it lists no symbol versions")]
    NoVersionSection,
}

/// The names of the symbol versions an ELF64 little-endian library defines (`GLIBCXX_3.4.30`,
/// `CXXABI_1.3.13`, ...), read from its `.gnu.version_d` section.
pub(crate) fn defined_versions(bytes: &[u8]) -> Result<Vec<String>, ElfProblem> {
    if !bytes.starts_with(ELF_MAGIC) {
        return Err(ElfProblem::NotElf);
    }
    if bytes.get(4) != Some(&ELFCLASS64) || bytes.get(5) != Some(&ELFDATA2LSB) {
        return Err(ElfProblem::Unsupported);
    }
    let file = Reader(bytes);
    let sections = file.sections()?;
    let verdef = sections
        .iter()
        .find(|section| section.kind == SHT_GNU_VERDEF)
        .ok_or(ElfProblem::NoVersionSection)?;
    let strings = sections
        .get(verdef.link)
        .ok_or(ElfProblem::Malformed)?
        .contents(bytes)?;
    names_of(verdef, strings, &file)
}

/// The version names of the definitions in `verdef`: the first auxiliary entry of a definition is
/// the version's own name, the ones after it are the versions it inherits.
fn names_of(
    verdef: &Section,
    strings: &[u8],
    file: &Reader<'_>,
) -> Result<Vec<String>, ElfProblem> {
    let table = verdef.contents(file.0)?;
    let table_reader = Reader(table);
    let mut names = Vec::new();
    let mut at = 0usize;
    for _ in 0..verdef.info.min(MAX_DEFINITIONS) {
        let auxiliary = at
            .checked_add(table_reader.u32_index(at, 12)?)
            .ok_or(ElfProblem::Malformed)?;
        names.push(c_string(strings, table_reader.u32_index(auxiliary, 0)?)?);
        let next = table_reader.u32_index(at, 16)?;
        if next == 0 {
            break;
        }
        at = at.checked_add(next).ok_or(ElfProblem::Malformed)?;
    }
    Ok(names)
}

/// The NUL-terminated string at `at` in `strings`.
fn c_string(strings: &[u8], at: usize) -> Result<String, ElfProblem> {
    let tail = strings.get(at..).ok_or(ElfProblem::Malformed)?;
    let end = tail
        .iter()
        .position(|byte| *byte == 0)
        .ok_or(ElfProblem::Malformed)?;
    Ok(String::from_utf8_lossy(&tail[..end]).into_owned())
}

/// The fields of one section header the reader uses.
struct Section {
    kind: u32,
    offset: usize,
    size: usize,
    link: usize,
    info: usize,
}

impl Section {
    /// The bytes of the section, which must lie inside the file.
    fn contents<'a>(&self, bytes: &'a [u8]) -> Result<&'a [u8], ElfProblem> {
        let end = self
            .offset
            .checked_add(self.size)
            .ok_or(ElfProblem::Malformed)?;
        bytes.get(self.offset..end).ok_or(ElfProblem::Malformed)
    }
}

/// Little-endian reads that fail instead of going out of range. Every read is `delta` bytes past
/// `at`, so a field offset is added to an untrusted position with a checked sum.
struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn array<const N: usize>(&self, at: usize, delta: usize) -> Result<[u8; N], ElfProblem> {
        let start = at.checked_add(delta).ok_or(ElfProblem::Malformed)?;
        let end = start.checked_add(N).ok_or(ElfProblem::Malformed)?;
        self.0
            .get(start..end)
            .and_then(|slice| slice.try_into().ok())
            .ok_or(ElfProblem::Malformed)
    }

    fn u16(&self, at: usize, delta: usize) -> Result<u16, ElfProblem> {
        self.array(at, delta).map(u16::from_le_bytes)
    }

    fn u32(&self, at: usize, delta: usize) -> Result<u32, ElfProblem> {
        self.array(at, delta).map(u32::from_le_bytes)
    }

    fn u32_index(&self, at: usize, delta: usize) -> Result<usize, ElfProblem> {
        usize::try_from(self.u32(at, delta)?).map_err(|_| ElfProblem::Malformed)
    }

    fn u64_index(&self, at: usize, delta: usize) -> Result<usize, ElfProblem> {
        let value = self.array(at, delta).map(u64::from_le_bytes)?;
        usize::try_from(value).map_err(|_| ElfProblem::Malformed)
    }

    /// The section headers of an ELF64 file.
    fn sections(&self) -> Result<Vec<Section>, ElfProblem> {
        let table = self.u64_index(0x28, 0)?;
        let entry = usize::from(self.u16(0x3a, 0)?);
        let count = usize::from(self.u16(0x3c, 0)?);
        if entry < 64 || count == 0 {
            return Err(ElfProblem::Malformed);
        }
        (0..count)
            .map(|index| {
                let at = index
                    .checked_mul(entry)
                    .and_then(|offset| offset.checked_add(table))
                    .ok_or(ElfProblem::Malformed)?;
                Ok(Section {
                    kind: self.u32(at, 4)?,
                    offset: self.u64_index(at, 24)?,
                    size: self.u64_index(at, 32)?,
                    link: self.u32_index(at, 40)?,
                    info: self.u32_index(at, 44)?,
                })
            })
            .collect()
    }
}

#[cfg(test)]
pub(in crate::product) mod glibcxx_tests;
