//! The readers of [`VersionFile`]: where an engine's files state its version. Each reads a few small
//! files and nothing else; none starts a process, and none writes.
//!
//! Start at [`read`]. A file is opened only as a regular file of at most [`MAX_TEXT`] bytes
//! (`platform::fs::open_regular_within`), so a FIFO, a device or a huge file a registration points
//! at reads as no version instead of holding the read. A directory is listed for at most
//! [`MAX_LISTED`] entries. The places looked at around the program are bounded too: its folder and
//! the folders above it, [`LEVELS`] in all, so a build tree (`<source>/build/bin/<program>`)
//! reaches its source tree and a stray repository far above an installation is never taken for it.

use super::Place;
use crate::backends::program::{VersionFile, VersionRead, WINDOWS_PYTHON};
use crate::platform::fs::open_regular_within;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};

/// The most of one text file that is read: a version file is small.
const MAX_TEXT: u64 = 256 * 1024;

/// The entries of one directory that are looked at.
const MAX_LISTED: usize = 4096;

/// The folders looked in around a program, its own included (`bin`, `build`, the source tree).
const LEVELS: usize = 3;

/// The tag files and packed-refs lines of a checkout that are compared with its commit.
const MAX_TAGS: usize = 4096;

/// The version `file` states for the engine at `place`, `None` when it states none.
pub(super) fn read(file: VersionFile, place: &Place<'_>) -> Option<String> {
    match file {
        VersionFile::Record { path, pointer } => record(place, path, pointer),
        VersionFile::LlamaBuildInfo => llama_build_info(place),
        VersionFile::Package { distribution } => package(place, distribution),
        VersionFile::CmakeProject => cmake_project(place),
        VersionFile::GitCheckout => git_checkout(place),
    }
}

/// The text of the regular file `path`, at most [`MAX_TEXT`] bytes of it; `None` when it cannot be
/// read as text.
fn text_of(path: &Path) -> Option<String> {
    let mut bytes = Vec::new();
    open_regular_within(path, MAX_TEXT)
        .ok()?
        .take(MAX_TEXT)
        .read_to_end(&mut bytes)
        .ok()?;
    String::from_utf8(bytes).ok()
}

/// The folders to look in around the program: its runtime directory, then its own folder and the
/// ones above it, [`LEVELS`] in all. The person's home folder and the top of the file system are
/// never one of them: a repository of the dotfiles is not the engine's.
fn surroundings(place: &Place<'_>) -> Vec<PathBuf> {
    let mut folders: Vec<PathBuf> = place
        .runtime_dir
        .map(Path::to_path_buf)
        .into_iter()
        .collect();
    if let Some(folder) = place.program.parent() {
        folders.extend(folder.ancestors().take(LEVELS).map(Path::to_path_buf));
    }
    folders.retain(|folder| !super::at_top(folder));
    let mut seen = Vec::new();
    folders.retain(|folder| {
        let fresh = !seen.contains(folder);
        seen.push(folder.clone());
        fresh
    });
    folders
}

/// The string at `pointer` of the JSON file `path` below the runtime directory.
fn record(place: &Place<'_>, path: &str, pointer: &str) -> Option<String> {
    let file = place.runtime_dir?.join(path);
    let document: serde_json::Value = serde_json::from_str(&text_of(&file)?).ok()?;
    VersionRead::clean(document.pointer(pointer)?.as_str()?)
}

/// `b6871` from the `LLAMA_BUILD_NUMBER` llama.cpp's CMake writes into the build tree. A build made
/// without its git history writes 0, which names no build.
fn llama_build_info(place: &Place<'_>) -> Option<String> {
    let folder = place.program.parent()?;
    folder.ancestors().take(LEVELS).find_map(|dir| {
        ["common/build-info.cpp", "build-info.cpp"]
            .iter()
            .find_map(|name| build_number(&text_of(&dir.join(name))?))
    })
}

fn build_number(source: &str) -> Option<String> {
    let line = source
        .lines()
        .find(|line| line.contains("LLAMA_BUILD_NUMBER"))?;
    let number = line
        .split('=')
        .nth(1)?
        .trim()
        .trim_end_matches(';')
        .trim()
        .parse::<u64>()
        .ok()?;
    (number > 0).then(|| format!("b{number}"))
}

/// The version of the package `distribution` in the Python environment the program sits in
/// (`<env>/bin/<program>`, `<env>\Scripts\<program>.exe`, or the portable Windows interpreter
/// `<env>\python.exe` the product installs), from its `dist-info` folder.
fn package(place: &Place<'_>, distribution: &str) -> Option<String> {
    let folder = place.program.parent()?;
    let environment = if place.program.ends_with(WINDOWS_PYTHON) {
        folder
    } else {
        folder.parent()?
    };
    let wanted = normalized(distribution);
    site_packages(environment)
        .iter()
        .flat_map(|folder| dist_infos(folder, &wanted))
        .max_by_key(|(_, modified)| *modified)
        .and_then(|(path, _)| dist_version(&path))
}

/// `site-packages` folders of an environment: `lib/python3.x/` and `lib64/python3.x/` on Unix,
/// `Lib/` on Windows.
fn site_packages(environment: &Path) -> Vec<PathBuf> {
    let mut found = vec![environment.join("Lib").join("site-packages")];
    for library in ["lib", "lib64"] {
        let Ok(entries) = fs::read_dir(environment.join(library)) else {
            continue;
        };
        found.extend(entries.flatten().take(MAX_LISTED).filter_map(|entry| {
            let name = entry.file_name();
            name.to_str()
                .is_some_and(|name| name.starts_with("python"))
                .then(|| entry.path().join("site-packages"))
        }));
    }
    found.retain(|folder| folder.is_dir());
    found
}

/// A package name as the package tools compare it: lower case, runs of `-`, `_` and `.` as one `_`.
fn normalized(name: &str) -> String {
    let mut out = String::new();
    for character in name.chars() {
        if matches!(character, '-' | '_' | '.') {
            if !out.ends_with('_') {
                out.push('_');
            }
        } else {
            out.push(character.to_ascii_lowercase());
        }
    }
    out
}

/// The `dist-info` folders of `wanted` in `folder`, with the time each was last changed.
fn dist_infos(folder: &Path, wanted: &str) -> Vec<(PathBuf, Option<std::time::SystemTime>)> {
    let Ok(entries) = fs::read_dir(folder) else {
        return Vec::new();
    };
    entries
        .flatten()
        .take(MAX_LISTED)
        .filter(|entry| {
            let name = entry.file_name();
            name.to_str()
                .and_then(|name| name.strip_suffix(".dist-info"))
                .and_then(|stem| stem.split_once('-'))
                .is_some_and(|(package, _)| normalized(package) == wanted)
        })
        .map(|entry| {
            let modified = modified_of(&entry);
            (entry.path(), modified)
        })
        .collect()
}

/// When the entry was last changed, `None` where the system does not say.
fn modified_of(entry: &fs::DirEntry) -> Option<std::time::SystemTime> {
    entry.metadata().ok()?.modified().ok()
}

/// The version a `dist-info` folder states: its `METADATA`, else its name.
fn dist_version(folder: &Path) -> Option<String> {
    let from_metadata = text_of(&folder.join("METADATA")).and_then(|text| {
        text.lines()
            .take(64)
            .find_map(|line| line.strip_prefix("Version:"))
            .map(|value| value.trim().to_owned())
    });
    let from_name = || {
        let stem = folder.file_name()?.to_str()?.strip_suffix(".dist-info")?;
        Some(stem.split_once('-')?.1.to_owned())
    };
    let version = from_metadata.or_else(from_name)?;
    // `0.11.0+cu121`: the local part names the build, not the release.
    VersionRead::clean(version.split('+').next().unwrap_or_default())
}

/// The `VERSION` of the first `project(...)` call that has one, in the `CMakeLists.txt` of the
/// folders around the program.
fn cmake_project(place: &Place<'_>) -> Option<String> {
    surroundings(place)
        .iter()
        .find_map(|folder| project_version(&text_of(&folder.join("CMakeLists.txt"))?))
}

fn project_version(source: &str) -> Option<String> {
    let without_comments = source
        .lines()
        .map(|line| line.split('#').next().unwrap_or_default())
        .collect::<Vec<_>>()
        .join(" ");
    let lowered = without_comments.to_ascii_lowercase();
    let mut from = 0;
    while let Some(found) = lowered[from..].find("project") {
        let start = from + found + "project".len();
        from = start;
        let after = without_comments[start..].trim_start();
        let Some(inside) = after.strip_prefix('(') else {
            continue;
        };
        let call = inside.split(')').next().unwrap_or_default();
        if let Some(version) = version_in(call) {
            return Some(version);
        }
    }
    None
}

/// The number after the word `VERSION` in the arguments of a `project(...)` call.
fn version_in(call: &str) -> Option<String> {
    let mut words = call.split_whitespace();
    words.find(|word| word.eq_ignore_ascii_case("VERSION"))?;
    let number = words.next()?.trim_matches('"');
    let dotted = number
        .split('.')
        .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()));
    (dotted && number.len() <= 32).then(|| number.to_owned())
}

/// The commit of the git checkout around the program: a tag that names it, else its short hash.
fn git_checkout(place: &Place<'_>) -> Option<String> {
    let git = surroundings(place)
        .iter()
        .find_map(|folder| git_directory(&folder.join(".git")))?;
    let commit = head_commit(&git)?;
    tag_of(&git, &commit)
        .and_then(|tag| VersionRead::clean(&tag).or_else(|| safe_name(&tag)))
        .or_else(|| commit.get(..7).map(str::to_owned))
}

/// A tag name that is safe to show where a version goes (`v1.2.0`, `b6871`).
fn safe_name(tag: &str) -> Option<String> {
    let safe = !tag.is_empty()
        && tag.len() <= 64
        && tag.starts_with(|first: char| first.is_ascii_alphanumeric())
        && tag
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_'));
    safe.then(|| tag.to_owned())
}

/// The directory of the repository `dot_git` stands for: itself when it is a directory, the folder
/// its `gitdir:` line names when it is the file a worktree or a submodule leaves.
fn git_directory(dot_git: &Path) -> Option<PathBuf> {
    if dot_git.is_dir() {
        return Some(dot_git.to_path_buf());
    }
    let text = text_of(dot_git)?;
    let target = text.lines().next()?.strip_prefix("gitdir:")?.trim();
    let target = Path::new(target);
    let resolved = if target.is_absolute() {
        target.to_path_buf()
    } else {
        dot_git.parent()?.join(target)
    };
    resolved.is_dir().then_some(resolved)
}

/// The folder that holds `refs/` and `packed-refs`: the common directory of a worktree, else the
/// repository itself.
fn common_directory(git: &Path) -> PathBuf {
    text_of(&git.join("commondir"))
        .map(|text| {
            let path = PathBuf::from(text.trim());
            if path.is_absolute() {
                path
            } else {
                git.join(path)
            }
        })
        .filter(|path| path.is_dir())
        .unwrap_or_else(|| git.to_path_buf())
}

fn is_hash(text: &str) -> bool {
    matches!(text.len(), 40 | 64) && text.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// The commit `HEAD` names, lower case.
fn head_commit(git: &Path) -> Option<String> {
    let head = text_of(&git.join("HEAD"))?;
    let head = head.trim();
    if let Some(reference) = head.strip_prefix("ref:") {
        return resolve_ref(git, reference.trim());
    }
    is_hash(head).then(|| head.to_ascii_lowercase())
}

/// The commit a reference names: its loose file, else its line in `packed-refs`.
fn resolve_ref(git: &Path, reference: &str) -> Option<String> {
    if reference.contains("..") {
        return None;
    }
    let common = common_directory(git);
    for base in [git, common.as_path()] {
        if let Some(text) = text_of(&base.join(reference)) {
            let hash = text.trim();
            return is_hash(hash).then(|| hash.to_ascii_lowercase());
        }
    }
    packed_refs(&common)?.lines().find_map(|line| {
        let (hash, name) = line.split_once(' ')?;
        (name.trim() == reference && is_hash(hash)).then(|| hash.to_ascii_lowercase())
    })
}

fn packed_refs(common: &Path) -> Option<String> {
    text_of(&common.join("packed-refs"))
}

/// A tag that names `commit`: a lightweight tag file, a packed lightweight tag, or an annotated tag
/// whose peeled line in `packed-refs` names it. The last in name order when several do.
fn tag_of(git: &Path, commit: &str) -> Option<String> {
    let common = common_directory(git);
    let mut names = loose_tags(&common.join("refs").join("tags"), commit);
    if let Some(packed) = packed_refs(&common) {
        names.extend(packed_tags(&packed, commit));
    }
    names.sort();
    names.pop()
}

/// The tags directly below `folder` whose file holds `commit`.
fn loose_tags(folder: &Path, commit: &str) -> Vec<String> {
    let Ok(entries) = fs::read_dir(folder) else {
        return Vec::new();
    };
    let mut names = Vec::new();
    for entry in entries.flatten().take(MAX_TAGS) {
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        let holds = text_of(&entry.path()).is_some_and(|text| text.trim() == commit);
        if holds {
            names.push(name);
        }
    }
    names
}

/// The tag names of `packed-refs` that name `commit`; a `^hash` line is the commit an annotated
/// tag above it points at.
fn packed_tags(packed: &str, commit: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut previous: Option<&str> = None;
    for line in packed.lines().take(MAX_TAGS) {
        if let Some(peeled) = line.strip_prefix('^') {
            if peeled.trim() == commit {
                names.extend(previous.map(str::to_owned));
            }
            previous = None;
            continue;
        }
        previous = None;
        let Some((hash, name)) = line.split_once(' ') else {
            continue;
        };
        let Some(tag) = name.trim().strip_prefix("refs/tags/") else {
            continue;
        };
        if hash == commit {
            names.push(tag.to_owned());
        }
        previous = Some(tag);
    }
    names
}
