//! The read-only look for what the machine already holds: an LM Studio install, a Hugging Face
//! hub cache, a `llama-server` on `PATH`.
//!
//! The wizard's "found → adopt, nothing is copied" step (T-052, SET-002) asks this module what is
//! there. Start at [`existing_installs`]: it takes the roots from `platform::paths` (the only
//! place that names them), walks them, and answers one [`FoundInstall`] per thing found. Adoption
//! is not this module's business: an answer is the input of the actions that already exist,
//! `AdoptRuntime` for a runtime and `RegisterModel` for a model file, and both reference the files
//! **in place**.
//!
//! It reads only. Nothing is created, renamed, moved, deleted or written, no directory's
//! modification time is touched, and no model file is ever opened: a model is counted by a name
//! that ends in `.gguf` and sized by the `stat` of that name. The roots are data ([`ScanRoots`]),
//! so a test points the scan at a synthetic tree and no gate run walks a real home directory.
//!
//! A link is the root's business. A symbolic link is entered, followed or counted only when its
//! target, resolved by the operating system, stays inside the root it was found in — which is what
//! a Hugging Face snapshot is: its files are links into `../blobs`. A link that leaves the root is
//! ignored, and nothing is opened, listed, sized or counted through it. Every path the scan asked
//! about is in [`ScanOutcome::reads`], which is how the test of that promise sees it.
//!
//! The one place the scan does not walk is a directory of `PATH`: it asks for one **name** in it —
//! `llama-server`, and its Windows `.exe` — lists nothing, and reports the name it found, which is
//! the entry a packager's link points at. A found path is never a copy, and the walk's answer about
//! a models folder is the folder itself.
//!
//! Bounds, so that one scan of a full home cannot hang: [`MAX_DEPTH`] directories below a root and
//! `MAX_LISTINGS` listings per root, and a directory is entered once per scan (a tree of links
//! therefore ends). A root that is missing, is not a directory, or cannot be opened answers nothing
//! for itself: the wizard says "nothing found", and that is not a failure of the scan.

use crate::backend_kind::BackendKind;
use crate::model_file::gguf;
use crate::platform::fs::canonical_path;
use crate::platform::paths;
use serde::Serialize;
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// Directories below a root that the walk enters.
pub(crate) const MAX_DEPTH: usize = 6;

/// The listings (`read_dir` calls) one root's walk may make. A home directory is bigger than any
/// answer the wizard needs, so a root is looked at for a bounded time and the walk moves on.
const MAX_LISTINGS: usize = 512;

/// What the scan found on this host: every finding sorted by the kind's word, then by its path.
pub fn existing_installs() -> Vec<FoundInstall> {
    scan(&ScanRoots::host()).installs
}

/// What kind of install the scan found. The words are the webview's vocabulary.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum InstallKind {
    /// A folder of model files LM Studio downloaded.
    #[serde(rename = "lm-studio-models")]
    LmStudioModels,
    /// One of LM Studio's own runtime builds.
    #[serde(rename = "lm-studio-runtime")]
    LmStudioRuntime,
    /// One repository of the Hugging Face hub cache.
    #[serde(rename = "huggingface-cache")]
    HuggingFaceCache,
    /// A `llama-server` already on `PATH`.
    #[serde(rename = "llama-server-path")]
    LlamaServerPath,
}

impl InstallKind {
    /// Every kind, in the order the enum declares them. A scan's answer is sorted by the **word**,
    /// not by this order; the words of a new kind must be listed by the test of the vocabulary.
    pub const ALL: [Self; 4] = [
        Self::LmStudioModels,
        Self::LmStudioRuntime,
        Self::HuggingFaceCache,
        Self::LlamaServerPath,
    ];

    /// The word of this kind.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::LmStudioModels => "lm-studio-models",
            Self::LmStudioRuntime => "lm-studio-runtime",
            Self::HuggingFaceCache => "huggingface-cache",
            Self::LlamaServerPath => "llama-server-path",
        }
    }
}

impl std::fmt::Display for InstallKind {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// One thing the scan found, and the place to adopt it from.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FoundInstall {
    /// What it is.
    pub kind: InstallKind,
    /// The place that was found: the models folder, one runtime build, one repository of the hub
    /// cache, or the `llama-server` file itself. It is never a copy: adoption reads it in place.
    pub path: PathBuf,
    /// The engine that can serve what is there, when the finding says so.
    pub engine_hint: Option<BackendKind>,
    /// Model files below `path`. A runtime has none of its own.
    pub model_count: usize,
    /// Their total size in bytes.
    pub bytes: u64,
}

/// The roots the scan may read, in the order it reads them. A test builds these; only
/// [`ScanRoots::host`] asks the platform for them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ScanRoots {
    /// Folders of model files LM Studio downloaded.
    pub(crate) lm_studio_models: Vec<PathBuf>,
    /// Folders that hold one of LM Studio's runtime builds.
    pub(crate) lm_studio_runtimes: Vec<PathBuf>,
    /// Hub caches, whose `models--<org>--<repo>` trees hold downloads.
    pub(crate) huggingface_hub: Vec<PathBuf>,
    /// The directories of `PATH`, each read for a `llama-server` in it.
    pub(crate) path_dirs: Vec<PathBuf>,
}

impl ScanRoots {
    /// The roots of this host, as `platform::paths` names them: the vendor folders below the
    /// user's home and cache, and the directories of `PATH`. The scan asks where to look and names
    /// no place of its own.
    fn host() -> Self {
        let roots = paths::install_roots();
        Self {
            lm_studio_models: roots.lm_studio_models,
            lm_studio_runtimes: roots.lm_studio_runtimes,
            huggingface_hub: roots.huggingface_hub,
            path_dirs: roots.path_dirs,
        }
    }
}

/// One scan's answer, and every path it looked at. The audit is not decoration:
/// `scan_tests::reads_nothing_outside_the_known_roots` is only as strong as it is.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct ScanOutcome {
    pub(crate) installs: Vec<FoundInstall>,
    pub(crate) reads: Vec<PathBuf>,
}

/// The scan of `roots`: every root it was given, and nothing beyond them. A root that is missing,
/// is not a directory, or cannot be opened answers nothing for itself, which is the same answer a
/// root with nothing in it gives.
pub(crate) fn scan(roots: &ScanRoots) -> ScanOutcome {
    let mut audit = Audit::default();
    let mut found = Vec::new();
    for root in &roots.lm_studio_models {
        models_root(root, &mut audit, &mut found);
    }
    for root in &roots.lm_studio_runtimes {
        runtime_root(root, &mut audit, &mut found);
    }
    for root in &roots.huggingface_hub {
        hub_root(root, &mut audit, &mut found);
    }
    for dir in &roots.path_dirs {
        path_dir(dir, &mut audit, &mut found);
    }
    ScanOutcome {
        installs: in_one_order(found),
        reads: audit.reads,
    }
}

/// The findings in one order: the kind's word, then the path. Two scans of one tree answer the
/// same, so the wizard's list never shuffles between them.
fn in_one_order(mut found: Vec<FoundInstall>) -> Vec<FoundInstall> {
    found.sort_by_key(|f| (f.kind.as_str(), f.path.display().to_string()));
    found
}

/// One LM Studio models folder: a finding the wizard can adopt, when the folder holds a model.
fn models_root(root: &Path, audit: &mut Audit, found: &mut Vec<FoundInstall>) {
    audit.open_root();
    let Some(base) = audit.directory(root) else {
        return;
    };
    let counts = count_models(&base, &base, audit);
    if counts.models > 0 {
        found.push(finding(InstallKind::LmStudioModels, base, counts));
    }
}

/// The runtime builds of one root: the root itself when a program sits in it (LM Studio's active
/// `bin`), else every build folder with a program at its top or below its own `bin`. A folder
/// with no program in it is an unpacked build, not a runtime.
fn runtime_root(root: &Path, audit: &mut Audit, found: &mut Vec<FoundInstall>) {
    audit.open_root();
    let Some(base) = audit.directory(root) else {
        return;
    };
    if has_program(&base, audit) {
        found.push(program_finding(InstallKind::LmStudioRuntime, base));
        return;
    }
    for build in audit.subdirectories(&base, None) {
        if has_program(&build, audit) || has_program(&build.join(paths::RUNTIME_BIN_LEAF), audit) {
            found.push(program_finding(InstallKind::LmStudioRuntime, build));
        }
    }
}

/// One hub cache: one finding per `models--<org>--<repo>` folder that has a model file below it.
/// A repository of configs only is nothing the wizard could adopt.
fn hub_root(root: &Path, audit: &mut Audit, found: &mut Vec<FoundInstall>) {
    audit.open_root();
    let Some(base) = audit.directory(root) else {
        return;
    };
    for repo in audit.subdirectories(&base, Some(paths::HUB_REPO_PREFIX)) {
        let counts = count_models(&repo, &base, audit);
        if counts.models > 0 {
            found.push(finding(InstallKind::HuggingFaceCache, repo, counts));
        }
    }
}

/// One directory of `PATH`: a finding per engine program sitting in it. A directory without one
/// answers nothing, which is the common case and no failure.
fn path_dir(dir: &Path, audit: &mut Audit, found: &mut Vec<FoundInstall>) {
    audit.open_root();
    let Some(base) = audit.directory(dir) else {
        return;
    };
    for name in paths::SERVER_NAMES {
        let program = base.join(name);
        if audit.is_file(&program) {
            found.push(program_finding(InstallKind::LlamaServerPath, program));
        }
    }
}

/// Does a build hold one of the engine's programs at its top?
fn has_program(dir: &Path, audit: &mut Audit) -> bool {
    paths::SERVER_NAMES
        .into_iter()
        .any(|name| audit.is_file(&dir.join(name)))
}

/// The finding for a program: a runtime build, or one `llama-server` on `PATH`. It has no model of
/// its own, and adoption reads the program in place.
fn program_finding(kind: InstallKind, path: PathBuf) -> FoundInstall {
    finding(kind, path, Counts::default())
}

/// The finding for `path`: every kind here is a llama.cpp thing, so the hint is the same engine,
/// and adoption reads `path` in place.
fn finding(kind: InstallKind, path: PathBuf, counts: Counts) -> FoundInstall {
    FoundInstall {
        kind,
        path,
        engine_hint: Some(BackendKind::LlamaCpp),
        model_count: counts.models,
        bytes: counts.bytes,
    }
}

/// The tree below one directory, walked with a stack so a deep home costs no deep call chain.
fn count_models(from: &Path, root: &Path, audit: &mut Audit) -> Counts {
    let mut counts = Counts::default();
    let mut stack = vec![Step {
        dir: from.to_path_buf(),
        depth: 0,
    }];
    while let Some(step) = stack.pop() {
        if !audit.enter(&step.dir) {
            continue;
        }
        for entry in audit.entries(&step.dir, root) {
            walk_entry(entry, step.depth, &mut stack, &mut counts);
        }
    }
    counts
}

/// Where one entry of a listed directory leads: a file to count, a directory to enter while the
/// walk is above its depth bound, and nothing at all for a link that leaves the root.
fn walk_entry(entry: Entry, depth: usize, stack: &mut Vec<Step>, counts: &mut Counts) {
    match entry {
        Entry::Outside => {}
        Entry::File { path, bytes } => counts.add(&path, bytes),
        Entry::Directory { path } if depth < MAX_DEPTH => stack.push(Step {
            dir: path,
            depth: depth + 1,
        }),
        Entry::Directory { .. } => {}
    }
}

/// One directory of a walk, and how far below the root it is.
struct Step {
    dir: PathBuf,
    depth: usize,
}

/// What the walk may do with one entry of a directory.
enum Entry {
    /// A file: the name the tree shows for it (a link's own name, which is the name a snapshot
    /// entry of a hub cache has), and the bytes of what it holds.
    File { path: PathBuf, bytes: u64 },
    /// A directory, or a link into one, that the walk may enter: at the place the operating system
    /// resolves it to, so a tree of links is entered once.
    Directory { path: PathBuf },
    /// Nothing to read: a link out of the root, a broken link, a socket, a device.
    Outside,
}

/// What one tree answered: how many model files, and how many bytes between them.
#[derive(Clone, Copy, Default)]
struct Counts {
    models: usize,
    bytes: u64,
}

impl Counts {
    /// One file the walk read: the name decides, the size is the file's.
    fn add(&mut self, name: &Path, bytes: u64) {
        if gguf::named_gguf(name) {
            self.models += 1;
            self.bytes = self.bytes.saturating_add(bytes);
        }
    }
}

/// The running record of one scan: every path it asked about, the roots it has read, the
/// directories it has entered, and the listings its current root has left.
#[derive(Default)]
struct Audit {
    reads: Vec<PathBuf>,
    asked: HashSet<PathBuf>,
    entered: HashSet<PathBuf>,
    listings: usize,
}

impl Audit {
    /// A root's walk may make [`MAX_LISTINGS`] listings.
    fn open_root(&mut self) {
        self.listings = MAX_LISTINGS;
    }

    /// The root of a walk: `path` as the operating system names it after its own links, recorded
    /// as asked about. `None` when it is not a directory, is not there, or was asked about
    /// before: the same root named twice, spelled twice, must not answer twice.
    fn directory(&mut self, path: &Path) -> Option<PathBuf> {
        self.reads.push(path.to_path_buf());
        let base = canonical_path(path).ok()?;
        self.reads.push(base.clone());
        if !self.asked.insert(base.clone()) {
            return None;
        }
        std::fs::metadata(&base)
            .is_ok_and(|metadata| metadata.is_dir())
            .then_some(base)
    }

    /// May the walk list `dir`? Once per scan, and only while its root has listings left.
    fn enter(&mut self, dir: &Path) -> bool {
        if self.listings == 0 {
            return false;
        }
        self.listings -= 1;
        self.entered.insert(dir.to_path_buf())
    }

    /// Every entry of `dir`, each path recorded as asked about. `root` is the root the walk
    /// belongs to: a link that leaves it is [`Entry::Outside`] and is never read through.
    fn entries(&mut self, dir: &Path, root: &Path) -> Vec<Entry> {
        let mut entries = Vec::new();
        let Ok(reader) = std::fs::read_dir(dir) else {
            return entries;
        };
        for found in reader.flatten() {
            let path = found.path();
            self.reads.push(path.clone());
            entries.push(classify(&path, root, self));
        }
        entries
    }

    /// The directories directly below `dir`, as the walk may enter them. `named` keeps only the
    /// ones whose own name starts with it.
    fn subdirectories(&mut self, dir: &Path, named: Option<&str>) -> Vec<PathBuf> {
        let mut below = Vec::new();
        if !self.enter(dir) {
            return below;
        }
        for entry in self.entries(dir, dir) {
            if let Some(path) = directory_named(entry, named) {
                below.push(path);
            }
        }
        below
    }

    /// Is `path` a file? Recorded as asked about. `path` is one name below a directory the scan
    /// already holds — `llama-server` in a `PATH` directory, in a build folder, or below its
    /// `bin` — so nothing is listed here, and a link at that name is read as the program it points
    /// at while the finding stays the name that was asked for.
    fn is_file(&mut self, path: &Path) -> bool {
        self.reads.push(path.to_path_buf());
        path.metadata().is_ok_and(|metadata| metadata.is_file())
    }
}

/// What the walk may do with `path`: as its own name, and at the place its bytes are.
fn classify(path: &Path, root: &Path, audit: &mut Audit) -> Entry {
    let Ok(metadata) = std::fs::symlink_metadata(path) else {
        return Entry::Outside;
    };
    if metadata.is_symlink() {
        return following(path, root, audit);
    }
    entry_of(path, path, &metadata)
}

/// A link the walk found: its target, recorded and entered only when the target stays below
/// `root`. A link out of the root is read through by nothing: no listing, no size, no count.
fn following(path: &Path, root: &Path, audit: &mut Audit) -> Entry {
    let Some(target) = canonical_path(path).ok() else {
        return Entry::Outside;
    };
    if !target.starts_with(root) {
        return Entry::Outside;
    }
    audit.reads.push(target.clone());
    let Ok(metadata) = std::fs::metadata(&target) else {
        return Entry::Outside;
    };
    entry_of(path, &target, &metadata)
}

/// A file, a directory, or nothing, out of what `at` is. The name that decides is the entry's own
/// `name`: a hub cache's snapshot entry is a link to a blob with no extension of its own, and the
/// snapshot's name is the one that says GGUF.
fn entry_of(name: &Path, at: &Path, metadata: &std::fs::Metadata) -> Entry {
    if metadata.is_dir() {
        return Entry::Directory {
            path: at.to_path_buf(),
        };
    }
    if metadata.is_file() {
        return Entry::File {
            path: name.to_path_buf(),
            bytes: metadata.len(),
        };
    }
    Entry::Outside
}

/// The path of a directory entry, when `named` fits its own name or names nothing.
fn directory_named(entry: Entry, named: Option<&str>) -> Option<PathBuf> {
    let Entry::Directory { path } = entry else {
        return None;
    };
    let Some(prefix) = named else {
        return Some(path);
    };
    named_prefix(&path, prefix).then_some(path)
}

/// Does `path`'s own name start with `prefix`?
fn named_prefix(path: &Path, prefix: &str) -> bool {
    path.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.starts_with(prefix))
}
