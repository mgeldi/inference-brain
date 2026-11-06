//! The bounded store of a child's raw output, and its optional copy on disk.
//!
//! `RawLogStore` keeps the last `max_lines_per_stream` lines of four streams: the model's and the
//! approval sidecar's, each with its stdout and stderr. `record` cuts a line to
//! `MAX_LOG_LINE_BYTES`, and `RawLogSnapshot::json` renders the streams within
//! `MAX_LOG_SNAPSHOT_BYTES`, leaving out the oldest lines first and saying so (`truncated`,
//! `dropped_lines`).
//!
//! With persistence (`with_persistence`) every line is also appended to a JSON-lines file per
//! stream under `<root>/raw/`, rotated at `max_file_bytes`. A failed write does not fail the
//! caller: it is counted and shown in the snapshot.
//!
//! On Unix every step goes through a directory descriptor and no link is followed (`LogDirectory`):
//! directories created here are private (0700), and a file must be a regular file with one link
//! (0600). On Windows `LogDirectory` keeps that contract over paths.

#[cfg(unix)]
use crate::platform::{self, fs::OpenAt};
use crate::protocol::logs::{
    LogLineDto, LogPersistenceDto, LogPersistenceState, LogStreamDto, LogsDto,
};
use crate::protocol::to_json;
use crate::units::Pid;
use std::collections::VecDeque;
use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::Write;
#[cfg(unix)]
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};

const MAX_LOG_LINE_BYTES: usize = 16 * 1024;
const MAX_LOG_SNAPSHOT_BYTES: usize = 4 * 1024 * 1024 - 16 * 1024;
const TRUNCATION_MARKER: &str = "... [truncated]";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LogRole {
    Model,
    Approval,
}

impl LogRole {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            LogRole::Model => "model",
            LogRole::Approval => "approval",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum LogStream {
    Stdout,
    Stderr,
}

impl LogStream {
    pub(crate) fn as_str(self) -> &'static str {
        match self {
            LogStream::Stdout => "stdout",
            LogStream::Stderr => "stderr",
        }
    }
}

/// Where a captured line came from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct LogSource {
    pub role: LogRole,
    pub stream: LogStream,
    pub model: String,
    pub pid: Option<Pid>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RawLogLine {
    pub timestamp_ms: u64,
    pub role: LogRole,
    pub stream: LogStream,
    pub model: String,
    pub pid: Option<Pid>,
    pub text: String,
}

#[derive(Debug)]
pub(crate) struct RawLogStore {
    max_lines_per_stream: usize,
    model_stdout: VecDeque<RawLogLine>,
    model_stderr: VecDeque<RawLogLine>,
    approval_stdout: VecDeque<RawLogLine>,
    approval_stderr: VecDeque<RawLogLine>,
    persistence: Option<RawLogPersistence>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RawLogSnapshot {
    model_stdout: Vec<RawLogLine>,
    model_stderr: Vec<RawLogLine>,
    approval_stdout: Vec<RawLogLine>,
    approval_stderr: Vec<RawLogLine>,
    persistence: Option<RawLogPersistenceStatus>,
}

#[derive(Debug)]
struct RawLogPersistence {
    root_dir: PathBuf,
    max_file_bytes: u64,
    generations: usize,
    status: RawLogPersistenceStatus,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct RawLogPersistenceStatus {
    error: Option<String>,
    failed_writes: u64,
}

impl RawLogStore {
    pub(crate) fn new(max_lines_per_stream: usize) -> Self {
        Self {
            max_lines_per_stream,
            model_stdout: VecDeque::new(),
            model_stderr: VecDeque::new(),
            approval_stdout: VecDeque::new(),
            approval_stderr: VecDeque::new(),
            persistence: None,
        }
    }

    /// Four streams, each retaining an active 4 MiB file and three archives.
    pub(crate) fn with_persistence(max_lines_per_stream: usize, root_dir: PathBuf) -> Self {
        Self::with_persistence_limits(max_lines_per_stream, root_dir, 4 * 1024 * 1024, 3)
    }

    pub(crate) fn with_persistence_limits(
        max_lines_per_stream: usize,
        root_dir: PathBuf,
        max_file_bytes: u64,
        generations: usize,
    ) -> Self {
        let mut store = Self::new(max_lines_per_stream);
        store.persistence = Some(RawLogPersistence {
            root_dir,
            max_file_bytes: max_file_bytes.max(1),
            generations,
            status: RawLogPersistenceStatus::default(),
        });
        store
    }

    pub(crate) fn record(&mut self, source: LogSource, text: &str) {
        let max_lines_per_stream = self.max_lines_per_stream;
        let LogSource {
            role,
            stream,
            model,
            pid,
        } = source;
        let line = RawLogLine {
            timestamp_ms: crate::clock::unix_ms(),
            role,
            stream,
            model,
            pid,
            text: truncate_line(text),
        };
        let target = self.stream_mut(role, stream);
        target.push_back(line.clone());
        while target.len() > max_lines_per_stream {
            target.pop_front();
        }
        if let Some(persistence) = &mut self.persistence {
            match persistence.append(&line) {
                Ok(()) => persistence.status.error = None,
                Err(error) => {
                    persistence.status.failed_writes =
                        persistence.status.failed_writes.saturating_add(1);
                    persistence.status.error = Some(error.to_string());
                }
            }
        }
    }

    pub(crate) fn snapshot(&self) -> RawLogSnapshot {
        RawLogSnapshot {
            model_stdout: self.model_stdout.iter().cloned().collect(),
            model_stderr: self.model_stderr.iter().cloned().collect(),
            approval_stdout: self.approval_stdout.iter().cloned().collect(),
            approval_stderr: self.approval_stderr.iter().cloned().collect(),
            persistence: self
                .persistence
                .as_ref()
                .map(|persistence| persistence.status.clone()),
        }
    }

    #[cfg(all(test, unix))]
    pub(crate) fn lines(&self, role: LogRole, stream: LogStream) -> Vec<RawLogLine> {
        self.stream(role, stream).iter().cloned().collect()
    }

    #[cfg(all(test, unix))]
    fn stream(&self, role: LogRole, stream: LogStream) -> &VecDeque<RawLogLine> {
        match (role, stream) {
            (LogRole::Model, LogStream::Stdout) => &self.model_stdout,
            (LogRole::Model, LogStream::Stderr) => &self.model_stderr,
            (LogRole::Approval, LogStream::Stdout) => &self.approval_stdout,
            (LogRole::Approval, LogStream::Stderr) => &self.approval_stderr,
        }
    }

    fn stream_mut(&mut self, role: LogRole, stream: LogStream) -> &mut VecDeque<RawLogLine> {
        match (role, stream) {
            (LogRole::Model, LogStream::Stdout) => &mut self.model_stdout,
            (LogRole::Model, LogStream::Stderr) => &mut self.model_stderr,
            (LogRole::Approval, LogStream::Stdout) => &mut self.approval_stdout,
            (LogRole::Approval, LogStream::Stderr) => &mut self.approval_stderr,
        }
    }
}

impl RawLogPersistence {
    fn append(&self, line: &RawLogLine) -> std::io::Result<()> {
        let encoded = format!("{}\n", to_json(&raw_line_dto(line)));
        if encoded.len() as u64 > self.max_file_bytes {
            return Err(std::io::Error::other(
                "raw log record exceeds file byte budget",
            ));
        }
        // The root is the operator's directory; only directories inference creates
        // are made private, and only at creation (see LogDirectory::child).
        let root = LogDirectory::open(&self.root_dir)?;
        let raw = root.child(OsStr::new("raw"))?;
        let filename = raw_log_filename(line.role, line.stream);
        let mut file = raw.regular_file(&filename, true)?;
        if file.metadata()?.len().saturating_add(encoded.len() as u64) > self.max_file_bytes {
            self.make_room(&raw, &filename)?;
            file = raw.regular_file(&filename, true)?;
        }
        file.write_all(encoded.as_bytes())
    }

    /// Frees the active file for a new record: removed when no archives are kept, else every
    /// archive moves up one generation, the oldest falling off.
    fn make_room(&self, raw: &LogDirectory, filename: &str) -> std::io::Result<()> {
        if self.generations == 0 {
            return raw.remove(filename);
        }
        for generation in (1..=self.generations).rev() {
            let source = if generation == 1 {
                filename.to_owned()
            } else {
                format!("{filename}.{}", generation - 1)
            };
            let target = format!("{filename}.{generation}");
            raw.rotate(&source, &target)?;
        }
        Ok(())
    }
}

/// Directory descriptors anchor every operation, so replacing a pathname with a
/// symlink cannot redirect writes, permission changes or archive rotation.
#[cfg(unix)]
struct LogDirectory(File);

#[cfg(unix)]
impl LogDirectory {
    /// The configured root is the operator's path: `$HOME`, `.local` or the
    /// root itself may legitimately be symlinks, so its existing prefix is
    /// canonicalized. Only the part inference creates is walked without
    /// following links.
    fn open(path: &Path) -> std::io::Result<Self> {
        let (canonical, missing) = canonical_prefix(path)?;
        let mut directory = Self(platform::fs::open_dir_nofollow(&canonical)?);
        for name in missing.into_iter().rev() {
            directory = directory.child(name)?;
        }
        Ok(directory)
    }

    fn child(&self, name: &OsStr) -> std::io::Result<Self> {
        let created = platform::fs::make_dir_at(&self.0, name)?;
        let directory = Self(platform::fs::open_nofollow_at(
            &self.0,
            name,
            OpenAt::Directory,
        )?);
        // A directory inference created is private regardless of umask; a
        // pre-existing one keeps whatever mode its owner chose.
        if created {
            directory
                .0
                .set_permissions(fs::Permissions::from_mode(0o700))?;
        }
        Ok(directory)
    }

    fn regular_file(&self, name: &str, append: bool) -> std::io::Result<File> {
        // The open never waits for a FIFO, so an unexpected one cannot pin the log writer.
        let how = if append { OpenAt::Append } else { OpenAt::Read };
        let file = platform::fs::open_nofollow_at(&self.0, OsStr::new(name), how)?;
        let metadata = file.metadata()?;
        if !metadata.is_file() || metadata.nlink() != 1 {
            return Err(std::io::Error::other(
                "raw log path must be a regular file with no additional hard links",
            ));
        }
        file.set_permissions(fs::Permissions::from_mode(0o600))?;
        Ok(file)
    }

    fn rotate(&self, source: &str, target: &str) -> std::io::Result<()> {
        // Validate both sides without following links; chmod uses those opened
        // files, never a path that could be replaced between rename and chmod.
        for name in [source, target] {
            match self.regular_file(name, false) {
                Ok(_) => (),
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => (),
                Err(error) => return Err(error),
            }
        }
        match platform::fs::rename_at(&self.0, OsStr::new(source), OsStr::new(target)) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(error),
            _ => Ok(()),
        }
    }

    fn remove(&self, name: &str) -> std::io::Result<()> {
        platform::fs::unlink_at(&self.0, OsStr::new(name))
    }
}

/// The longest existing prefix of `path`, canonicalized, and the names below it that do not
/// exist yet, nearest the root last.
#[cfg(unix)]
fn canonical_prefix(path: &Path) -> std::io::Result<(PathBuf, Vec<&OsStr>)> {
    let mut missing = Vec::new();
    let mut existing = path;
    loop {
        match fs::canonicalize(existing) {
            Ok(canonical) => return Ok((canonical, missing)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                let name = existing.file_name().ok_or_else(|| {
                    std::io::Error::other("log directory path cannot be resolved")
                })?;
                missing.push(name);
                existing = parent_or_current(existing);
            }
            Err(error) => return Err(error),
        }
    }
}

/// The directory above `path`, or `.` for a bare name.
#[cfg(unix)]
fn parent_or_current(path: &Path) -> &Path {
    match path.parent() {
        Some(parent) if !parent.as_os_str().is_empty() => parent,
        _ => Path::new("."),
    }
}

fn raw_log_filename(role: LogRole, stream: LogStream) -> String {
    format!("{}-{}.jsonl", role.as_str(), stream.as_str())
}

/// The order the snapshot lists its streams in.
const TABS: [(LogRole, LogStream); 4] = [
    (LogRole::Model, LogStream::Stderr),
    (LogRole::Model, LogStream::Stdout),
    (LogRole::Approval, LogStream::Stderr),
    (LogRole::Approval, LogStream::Stdout),
];

impl RawLogSnapshot {
    pub(crate) fn json(&self) -> String {
        let candidates = self.newest_first();
        let total = candidates.len();
        let mut body = LogsDto {
            streams: TABS
                .iter()
                .map(|&(role, stream)| LogStreamDto {
                    role: role.as_str(),
                    stream: stream.as_str(),
                    lines: Vec::new(),
                })
                .collect(),
            persistence: self.persistence_dto(),
            truncated: false,
            dropped_lines: total,
        };
        let (kept, retained) = keep_within_budget(candidates, to_json(&body).len());
        for (stream, mut lines) in body.streams.iter_mut().zip(kept) {
            lines.reverse();
            stream.lines = lines;
        }
        body.truncated = retained < total;
        body.dropped_lines = total - retained;
        to_json(&body)
    }

    /// Every line with the tab it belongs to and its place in that tab, the newest first.
    fn newest_first(&self) -> Vec<(usize, usize, &RawLogLine)> {
        let mut candidates = TABS
            .iter()
            .enumerate()
            .flat_map(|(tab, &(role, stream))| {
                self.stream(role, stream)
                    .iter()
                    .enumerate()
                    .map(move |(index, line)| (tab, index, line))
            })
            .collect::<Vec<_>>();
        candidates.sort_by_key(|(_, index, line)| std::cmp::Reverse((line.timestamp_ms, *index)));
        candidates
    }

    fn persistence_dto(&self) -> LogPersistenceDto<'_> {
        match &self.persistence {
            Some(status) => LogPersistenceDto {
                status: if status.error.is_some() {
                    LogPersistenceState::Error
                } else {
                    LogPersistenceState::Ok
                },
                error: status.error.as_deref(),
                failed_writes: status.failed_writes,
            },
            None => LogPersistenceDto {
                status: LogPersistenceState::Disabled,
                error: None,
                failed_writes: 0,
            },
        }
    }

    fn stream(&self, role: LogRole, stream: LogStream) -> &[RawLogLine] {
        match (role, stream) {
            (LogRole::Model, LogStream::Stdout) => &self.model_stdout,
            (LogRole::Model, LogStream::Stderr) => &self.model_stderr,
            (LogRole::Approval, LogStream::Stdout) => &self.approval_stdout,
            (LogRole::Approval, LogStream::Stderr) => &self.approval_stderr,
        }
    }
}

/// Fills the per-tab line lists newest first until the byte budget is spent, so the budget
/// keeps the newest lines. `bytes` is what the document already weighs. Returns the lines
/// kept per tab (newest first) and how many there are.
fn keep_within_budget(
    candidates: Vec<(usize, usize, &RawLogLine)>,
    mut bytes: usize,
) -> (Vec<Vec<LogLineDto<'_>>>, usize) {
    let mut retained = 0;
    let mut kept: Vec<Vec<LogLineDto<'_>>> = vec![Vec::new(); TABS.len()];
    for (tab, _, line) in candidates {
        let dto = raw_line_dto(line);
        let added = to_json(&dto).len() + 1; // includes an array separator
        if added > MAX_LOG_SNAPSHOT_BYTES.saturating_sub(bytes) {
            break;
        }
        if let Some(lines) = kept.get_mut(tab) {
            lines.push(dto);
        }
        bytes += added;
        retained += 1;
    }
    (kept, retained)
}

fn truncate_line(text: &str) -> String {
    if text.len() <= MAX_LOG_LINE_BYTES {
        return text.to_string();
    }

    let mut end = MAX_LOG_LINE_BYTES;
    while !text.is_char_boundary(end) {
        end -= 1;
    }

    let mut truncated = text[..end].to_string();
    truncated.push_str(TRUNCATION_MARKER);
    truncated
}

fn raw_line_dto(line: &RawLogLine) -> LogLineDto<'_> {
    LogLineDto {
        timestamp_ms: line.timestamp_ms,
        role: line.role.as_str(),
        stream: line.stream.as_str(),
        model: &line.model,
        pid: line.pid,
        text: &line.text,
    }
}

#[cfg(all(test, unix))]
mod limits_tests;

#[cfg(test)]
mod wire_tests;

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::testkit::TempDir;
    use std::fs;

    #[test]
    fn persistence_follows_symlinked_ancestors_of_the_log_root() {
        use std::os::unix::fs::symlink;
        let temp = TempDir::new("raw-logs");
        let base = temp.path();
        // A $HOME-style layout: the real state directory lives elsewhere and
        // the configured path reaches it through a symlink.
        let real_home = base.join("real-home");
        fs::create_dir_all(real_home.join(".local/state")).unwrap();
        let linked_home = base.join("home");
        symlink(&real_home, &linked_home).unwrap();
        // The root does not exist yet; inference has to create it below the link.
        let root = linked_home.join(".local/state/inference-brain/logs");
        let mut store = RawLogStore::with_persistence(8, root);
        store.record(
            LogSource {
                role: LogRole::Model,
                stream: LogStream::Stderr,
                model: "m".into(),
                pid: None,
            },
            "through the link",
        );
        let snapshot: serde_json::Value = serde_json::from_str(&store.snapshot().json()).unwrap();
        assert_eq!(
            snapshot["persistence"]["status"], "ok",
            "{}",
            snapshot["persistence"]
        );
        let canonical_root = real_home.join(".local/state/inference-brain/logs");
        let persisted = fs::read_to_string(canonical_root.join("raw/model-stderr.jsonl")).unwrap();
        assert!(persisted.contains("through the link"));
        for created in [
            canonical_root.parent().unwrap().to_path_buf(),
            canonical_root.clone(),
            canonical_root.join("raw"),
        ] {
            assert_eq!(
                fs::metadata(&created).unwrap().permissions().mode() & 0o777,
                0o700,
                "{} created by inference must be private",
                created.display()
            );
        }
    }

    /// A log root whose `raw` directory is a symlink to `victim`, a directory of mode 0755.
    fn plant_directory_symlink(root: &Path, victim: &Path) {
        fs::create_dir(victim).unwrap();
        fs::set_permissions(victim, fs::Permissions::from_mode(0o755)).unwrap();
        fs::create_dir(root).unwrap();
        std::os::unix::fs::symlink(victim, root.join("raw")).unwrap();
    }

    /// A log root whose active file (`component` is `active`) or first archive (`archive`) is a
    /// symlink to `victim`, a file of mode 0644.
    fn plant_file_symlink(component: &str, root: &Path, victim: &Path) {
        fs::create_dir_all(root.join("raw")).unwrap();
        fs::write(victim, b"original\n").unwrap();
        fs::set_permissions(victim, fs::Permissions::from_mode(0o644)).unwrap();
        let name = if component == "active" {
            "model-stderr.jsonl"
        } else {
            "model-stderr.jsonl.1"
        };
        std::os::unix::fs::symlink(victim, root.join("raw").join(name)).unwrap();
        if component == "archive" {
            fs::write(root.join("raw/model-stderr.jsonl"), [0; 500]).unwrap();
        }
    }

    /// The configured root is the operator's path and may sit behind symlinks;
    /// everything inference creates below it must not be redirectable.
    #[test]
    fn persistence_rejects_symlinks_without_changing_their_targets() {
        for component in ["raw", "active", "archive"] {
            let temp = TempDir::new("raw-logs");
            let base = temp.path();
            let victim = base.join("unrelated");
            let root = base.join("logs");
            if component == "raw" {
                plant_directory_symlink(&root, &victim);
            } else {
                plant_file_symlink(component, &root, &victim);
            }
            let mut store = RawLogStore::with_persistence_limits(10, root, 512, 2);
            store.record(
                LogSource {
                    role: LogRole::Model,
                    stream: LogStream::Stderr,
                    model: "m".into(),
                    pid: None,
                },
                "new output",
            );
            let snapshot: serde_json::Value =
                serde_json::from_str(&store.snapshot().json()).unwrap();
            assert_eq!(
                snapshot["persistence"]["status"], "error",
                "accepted {component} symlink"
            );
            if victim.is_dir() {
                assert_eq!(
                    fs::read_dir(&victim).unwrap().count(),
                    0,
                    "wrote through {component} symlink"
                );
                assert_eq!(
                    fs::metadata(&victim).unwrap().permissions().mode() & 0o777,
                    0o755
                );
            } else {
                assert_eq!(fs::read(&victim).unwrap(), b"original\n");
                assert_eq!(
                    fs::metadata(&victim).unwrap().permissions().mode() & 0o777,
                    0o644
                );
            }
        }
    }

    #[test]
    fn snapshot_keeps_recent_lines_within_transport_byte_limit() {
        let mut store = RawLogStore::new(1000);
        for index in 0..1000 {
            for (role, stream) in [
                (LogRole::Model, LogStream::Stderr),
                (LogRole::Model, LogStream::Stdout),
                (LogRole::Approval, LogStream::Stderr),
                (LogRole::Approval, LogStream::Stdout),
            ] {
                store.record(
                    LogSource {
                        role,
                        stream,
                        model: "model".into(),
                        pid: None,
                    },
                    &format!("{index:04} {}", "\u{0007}".repeat(MAX_LOG_LINE_BYTES)),
                );
            }
        }
        let json = store.snapshot().json();
        assert!(
            json.len() < 4 * 1024 * 1024 - 1024,
            "snapshot exceeds transport cap: {}",
            json.len()
        );
        let value: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(value["truncated"], true);
        assert!(value["dropped_lines"].as_u64().unwrap() > 0);
        for stream in value["streams"].as_array().unwrap() {
            let lines = stream["lines"].as_array().unwrap();
            assert!(
                lines.last().unwrap()["text"]
                    .as_str()
                    .unwrap()
                    .starts_with("0999 ")
            );
            assert!(lines.first().unwrap()["text"].as_str().unwrap() > "0000 ");
        }
    }

    #[test]
    fn persistence_rotates_with_bounded_files_and_private_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let temp = TempDir::new("raw-logs");
        let dir = temp.path().to_path_buf();
        let mut store = RawLogStore::with_persistence_limits(8, dir.clone(), 512, 2);
        for i in 0..20 {
            store.record(
                LogSource {
                    role: LogRole::Model,
                    stream: LogStream::Stderr,
                    model: "model".into(),
                    pid: None,
                },
                &format!("line {i} {}", "x".repeat(90)),
            );
        }
        let files = fs::read_dir(dir.join("raw"))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        assert_eq!(files.len(), 3);
        for file in files {
            let metadata = file.metadata().unwrap();
            assert!(metadata.len() <= 512);
            assert_eq!(metadata.permissions().mode() & 0o777, 0o600);
        }
        assert_eq!(
            fs::metadata(dir.join("raw")).unwrap().permissions().mode() & 0o777,
            0o700
        );
    }

    #[test]
    fn append_keeps_the_mode_of_a_preexisting_operator_log_root() {
        let temp = TempDir::new("raw-logs");
        let dir = temp.path().to_path_buf();
        fs::set_permissions(&dir, fs::Permissions::from_mode(0o755)).unwrap();
        let mut store = RawLogStore::with_persistence(8, dir.clone());
        // Every recorded line appends; none of them may re-chmod the root.
        for text in ["first", "second"] {
            store.record(
                LogSource {
                    role: LogRole::Model,
                    stream: LogStream::Stderr,
                    model: "m".into(),
                    pid: None,
                },
                text,
            );
        }
        let snapshot: serde_json::Value = serde_json::from_str(&store.snapshot().json()).unwrap();
        assert_eq!(snapshot["persistence"]["status"], "ok");
        assert_eq!(
            fs::metadata(&dir).unwrap().permissions().mode() & 0o777,
            0o755,
            "operator-supplied log root was re-chmodded"
        );
        assert_eq!(
            fs::metadata(dir.join("raw")).unwrap().permissions().mode() & 0o777,
            0o700,
            "inference-created raw/ must stay private"
        );
    }

    #[test]
    fn a_preexisting_raw_directory_keeps_the_mode_its_owner_chose() {
        let temp = TempDir::new("raw-logs");
        let dir = temp.path().to_path_buf();
        let raw = dir.join("raw");
        fs::create_dir(&raw).unwrap();
        fs::set_permissions(&raw, fs::Permissions::from_mode(0o750)).unwrap();
        let mut store = RawLogStore::with_persistence(8, dir);

        store.record(
            LogSource {
                role: LogRole::Model,
                stream: LogStream::Stderr,
                model: "m".into(),
                pid: None,
            },
            "line",
        );

        let snapshot: serde_json::Value = serde_json::from_str(&store.snapshot().json()).unwrap();
        assert_eq!(snapshot["persistence"]["status"], "ok");
        assert_eq!(
            fs::metadata(&raw).unwrap().permissions().mode() & 0o777,
            0o750,
            "only a directory inference created is made private"
        );
    }

    #[test]
    fn persistence_reports_failure_and_recovery_in_snapshot() {
        let temp = TempDir::new("raw-logs");
        let dir = temp.path().to_path_buf();
        fs::write(dir.join("raw"), "blocks directory creation").unwrap();
        let mut store = RawLogStore::with_persistence(8, dir.clone());
        store.record(
            LogSource {
                role: LogRole::Model,
                stream: LogStream::Stderr,
                model: "model".into(),
                pid: None,
            },
            "retained in memory",
        );
        let failed: serde_json::Value = serde_json::from_str(&store.snapshot().json()).unwrap();
        assert_eq!(failed["persistence"]["status"], "error");
        assert!(failed["persistence"]["error"].as_str().is_some());
        assert_eq!(failed["persistence"]["failed_writes"], 1);
        assert_eq!(store.lines(LogRole::Model, LogStream::Stderr).len(), 1);
        fs::remove_file(dir.join("raw")).unwrap();
        store.record(
            LogSource {
                role: LogRole::Model,
                stream: LogStream::Stderr,
                model: "model".into(),
                pid: None,
            },
            "persisted",
        );
        let recovered: serde_json::Value = serde_json::from_str(&store.snapshot().json()).unwrap();
        assert_eq!(recovered["persistence"]["status"], "ok");
        assert!(recovered["persistence"]["error"].is_null());
        assert_eq!(recovered["persistence"]["failed_writes"], 1);
    }

    #[test]
    fn raw_log_store_keeps_newest_lines_per_stream() {
        let mut store = RawLogStore::new(2);

        store.record(
            LogSource {
                role: LogRole::Model,
                stream: LogStream::Stderr,
                model: "qwen".to_string(),
                pid: Some(Pid::from(42)),
            },
            "one",
        );
        store.record(
            LogSource {
                role: LogRole::Model,
                stream: LogStream::Stderr,
                model: "qwen".to_string(),
                pid: Some(Pid::from(42)),
            },
            "two",
        );
        store.record(
            LogSource {
                role: LogRole::Model,
                stream: LogStream::Stderr,
                model: "qwen".to_string(),
                pid: Some(Pid::from(42)),
            },
            "three",
        );

        let lines = store.lines(LogRole::Model, LogStream::Stderr);
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0].text, "two");
        assert_eq!(lines[1].text, "three");
    }

    #[test]
    fn raw_log_store_separates_roles_and_streams() {
        let mut store = RawLogStore::new(8);

        store.record(
            LogSource {
                role: LogRole::Model,
                stream: LogStream::Stdout,
                model: "main".to_string(),
                pid: Some(Pid::from(1)),
            },
            "model out",
        );
        store.record(
            LogSource {
                role: LogRole::Model,
                stream: LogStream::Stderr,
                model: "main".to_string(),
                pid: Some(Pid::from(1)),
            },
            "model err",
        );
        store.record(
            LogSource {
                role: LogRole::Approval,
                stream: LogStream::Stderr,
                model: "approval".to_string(),
                pid: Some(Pid::from(2)),
            },
            "approval err",
        );

        assert_eq!(
            store.lines(LogRole::Model, LogStream::Stdout)[0].text,
            "model out"
        );
        assert_eq!(
            store.lines(LogRole::Model, LogStream::Stderr)[0].text,
            "model err"
        );
        assert_eq!(
            store.lines(LogRole::Approval, LogStream::Stderr)[0].text,
            "approval err"
        );
        assert!(store.lines(LogRole::Approval, LogStream::Stdout).is_empty());
    }

    #[test]
    fn raw_log_store_json_escapes_line_text() {
        let mut store = RawLogStore::new(8);

        store.record(
            LogSource {
                role: LogRole::Model,
                stream: LogStream::Stderr,
                model: "qwen".to_string(),
                pid: Some(Pid::from(42)),
            },
            "bad \"line\"\u{0007}",
        );

        let json = store.snapshot().json();
        let parsed: serde_json::Value = serde_json::from_str(&json).unwrap();
        let line = &parsed["streams"][0]["lines"][0];

        assert_eq!(parsed["streams"][0]["role"], "model");
        assert_eq!(parsed["streams"][0]["stream"], "stderr");
        assert_eq!(line["role"], "model");
        assert_eq!(line["stream"], "stderr");
        assert_eq!(line["model"], "qwen");
        assert_eq!(line["pid"], 42);
        assert_eq!(line["text"], "bad \"line\"\u{0007}");
        assert!(json.contains("\"text\":\"bad \\\"line\\\"\\u0007\""));
    }

    #[test]
    fn raw_log_snapshot_is_stable_after_store_mutates() {
        let mut store = RawLogStore::new(8);

        store.record(
            LogSource {
                role: LogRole::Model,
                stream: LogStream::Stderr,
                model: "qwen".to_string(),
                pid: Some(Pid::from(42)),
            },
            "before snapshot",
        );
        let snapshot = store.snapshot();
        store.record(
            LogSource {
                role: LogRole::Model,
                stream: LogStream::Stderr,
                model: "qwen".to_string(),
                pid: Some(Pid::from(42)),
            },
            "after snapshot",
        );

        let json = snapshot.json();
        assert!(json.contains("\"text\":\"before snapshot\""));
        assert!(!json.contains("\"text\":\"after snapshot\""));
    }

    #[test]
    fn raw_log_store_truncates_oversized_lines() {
        let mut store = RawLogStore::new(8);
        let long_line = format!(
            "{}é{}",
            "a".repeat(MAX_LOG_LINE_BYTES - 1),
            "b".repeat(1024)
        );

        store.record(
            LogSource {
                role: LogRole::Model,
                stream: LogStream::Stderr,
                model: "qwen".to_string(),
                pid: Some(Pid::from(42)),
            },
            &long_line,
        );

        let stored = &store.lines(LogRole::Model, LogStream::Stderr)[0].text;
        assert!(stored.len() < long_line.len());
        assert!(!stored.contains('é'));
        assert!(stored.ends_with(TRUNCATION_MARKER));
    }

    #[test]
    fn raw_log_store_persists_captured_lines_as_jsonl() {
        let temp = TempDir::new("raw-logs");
        let log_dir = temp.path().to_path_buf();
        let mut store = RawLogStore::with_persistence(8, log_dir.clone());

        store.record(
            LogSource {
                role: LogRole::Model,
                stream: LogStream::Stderr,
                model: "qwen".to_string(),
                pid: Some(Pid::from(42)),
            },
            "persistent raw line",
        );

        let persisted = fs::read_to_string(log_dir.join("raw").join("model-stderr.jsonl"))
            .expect("persistent raw log should be written");
        assert!(persisted.contains("\"role\":\"model\""));
        assert!(persisted.contains("\"stream\":\"stderr\""));
        assert!(persisted.contains("\"model\":\"qwen\""));
        assert!(persisted.contains("\"pid\":42"));
        assert!(persisted.contains("\"text\":\"persistent raw line\""));
    }
}

#[cfg(windows)]
struct LogDirectory {
    path: PathBuf,
    _anchor: File,
}
#[cfg(windows)]
impl LogDirectory {
    fn open(path: &Path) -> std::io::Result<Self> {
        if !path.exists() {
            crate::platform::fs::private_directory(path)?;
        }
        let path = fs::canonicalize(path)?;
        let anchor = crate::platform::fs::open_nofollow(&path, true)?;
        Ok(Self {
            path,
            _anchor: anchor,
        })
    }
    fn child(&self, name: &OsStr) -> std::io::Result<Self> {
        if Path::new(name).components().count() != 1
            || !matches!(
                Path::new(name).components().next(),
                Some(std::path::Component::Normal(_))
            )
        {
            return Err(std::io::Error::other("invalid log directory component"));
        }
        let path = self.path.join(name);
        crate::platform::fs::private_directory(&path)?;
        Ok(Self {
            _anchor: crate::platform::fs::open_nofollow(&path, true)?,
            path,
        })
    }
    fn regular_file(&self, name: &str, append: bool) -> std::io::Result<File> {
        let path = self.path.join(name);
        let file = if append {
            crate::platform::fs::private_file(&path, crate::platform::fs::PrivateOpen::Append)?
        } else {
            crate::platform::fs::read_regular(&path)?
        };
        let info = crate::platform::fs::information(&file)?;
        if info.nNumberOfLinks != 1 {
            return Err(std::io::Error::other(
                "raw log must not have additional hard links",
            ));
        }
        crate::platform::fs::protect_handle(&file)?;
        Ok(file)
    }
    fn rotate(&self, source: &str, target: &str) -> std::io::Result<()> {
        for name in [source, target] {
            match self.regular_file(name, false) {
                Ok(_) => (),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
                Err(e) => return Err(e),
            }
        }
        match crate::platform::fs::replace(&self.path.join(source), &self.path.join(target)) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            result => result,
        }
    }
    fn remove(&self, name: &str) -> std::io::Result<()> {
        fs::remove_file(self.path.join(name))
    }
}
