//! Bounded persistent snapshots for the native single inference slot.
//! Callers serialize admission through the end of the HTTP/SSE request and join
//! legacy writeback before entering this module. Metadata stores prefix digests,
//! never caller IDs or message text.
//!
//! A request identity is built by taking the body's document apart (§1.4 of the BC-13 fix): the
//! map is moved out of the tree, the canonically sorted text the digests are hashed from is
//! written from the borrowed value, and the chain costs one digest per item. The identity is
//! **shared**: `Active::context` is an `Arc<RequestContext>`, and the answer that rides a request's
//! completion and the live context the archive keeps are the one allocation. A clone of `Active` —
//! the capture of a predecessor, the retirement into `suspended`, the park in `pending_legacy`, the
//! continuation from a completion — copies a pointer and this module's small words (the id, the
//! model, the fingerprint), never the chain and never a kept prompt text, so no clone stands
//! resident with bytes the charge does not name (R-M3-56).
//!
//! The live context carries the room those bytes hold in the gateway's body budget as an **opaque**
//! drop token (`Active::reserve`): this module names no budget type, owns no accounting, and the
//! token's `Drop` is the release — replaced with the context, retired into `suspended` with it, and
//! given back when the live context is discarded (BC-13, R-M3-52). The **lifetime** of that token
//! is the lifetime of the memory it pays for, and it is long: the room rides every clone, so a big
//! prompt keeps its retained part charged while the live context is current (until the next request
//! replaces it), while it is retired into `suspended` through a whole hibernation sleep
//! (`discard_live` clears only `active`), and while a legacy write parks a copy in `pending_legacy`
//! until that SAVE is imported (M-N4). Nothing here holds a second copy of the identity for that
//! time, which is what sharing the `Arc` is for.

use crate::identity;
use crate::prompt_cache::{
    self, CacheError, CacheLaunch, CacheState, ConversationArchiveError, LegacyError, RequestError,
    TransactionError,
};
use serde::ser::{SerializeMap as _, SerializeSeq as _};
use serde::{Deserialize, Serialize};
use std::fs;
#[cfg(all(test, unix))]
use std::io;
#[cfg(unix)]
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

const OWNER: &str = "inference-brain";
const KIND: &str = "conversation-v1";
#[derive(Clone, Copy, Debug, Serialize)]
pub(crate) struct CacheLimits {
    pub max_contexts: usize,
    pub max_bytes: u64,
}
#[derive(Clone, Debug, Default, Serialize)]
pub(crate) struct CacheUsage {
    pub contexts: usize,
    pub bytes: u64,
    pub error: Option<String>,
}
/// The identity's own test probes, beside the type and out of this file's size (the accessors
/// are test-only, and the do-not-grow list counts the file, not its modules).
#[cfg(test)]
mod identity_probe;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct RequestContext {
    explicit: Option<String>,
    scope: String,
    prefixes: Vec<String>,
    prefix_count: usize,
    text_prefix: Option<TextPrefix>,
    #[serde(skip)]
    text: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct TextPrefix {
    bytes: usize,
    digest: String,
}
#[derive(Clone, Copy, Debug, Serialize)]
pub(crate) struct ContextPreparation {
    pub state: CacheState,
    pub bytes: u64,
}
#[derive(Clone, Copy, Debug, Serialize)]
pub(crate) struct CacheCapture {
    pub state: CacheState,
    pub bytes: u64,
}
#[derive(Clone, Debug)]
struct Active {
    id: String,
    model: String,
    fingerprint: String,
    /// The request identity, **shared** and not copied: every clone of an `Active` — the capture
    /// of a predecessor, the `suspended` retirement, the pending legacy write, the live context
    /// the completion continues — takes the same chain and the same kept text, so a clone holds
    /// no memory the charge does not name (R-M3-56).
    context: std::sync::Arc<RequestContext>,
    dirty: bool,
    durable_filename: Option<String>,
    /// The room this live context's identity holds in the gateway's body budget, as an opaque
    /// token: the archive names no budget type and owns no accounting. Its `Drop` is the
    /// release, and it rides the context — replaced with the next request's, retired into
    /// `suspended` with it, and given back when the live context is discarded. `None` is a
    /// context that came off the disk and is bounded by the archive's own quota.
    reserve: Option<std::sync::Arc<dyn std::fmt::Debug + Send + Sync>>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
struct FileBirth {
    device: u64,
    inode: u64,
    seconds: i64,
    nanoseconds: i64,
}
fn file_birth(path: &Path) -> Result<Option<FileBirth>, CacheError> {
    match fs::symlink_metadata(path) {
        Ok(metadata) if metadata.is_file() => {
            let (device, inode) = crate::platform::fs::identity(path)?;
            #[cfg(unix)]
            let (seconds, nanoseconds) = (metadata.ctime(), metadata.ctime_nsec());
            #[cfg(windows)]
            let (seconds, nanoseconds) = {
                use std::os::windows::fs::MetadataExt;
                (crate::units::to_i64_saturating(metadata.creation_time()), 0)
            };
            Ok(Some(FileBirth {
                device,
                inode,
                seconds,
                nanoseconds,
            }))
        }
        Ok(_) => Err(CacheError::Legacy(LegacyError::MetadataNotRegular)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}
#[derive(Debug)]
struct PendingLegacy {
    launch: CacheLaunch,
    active: Active,
    previous: Option<FileBirth>,
}
#[derive(Clone, Serialize, Deserialize)]
struct Snapshot {
    owner: String,
    kind: String,
    model_key: String,
    fingerprint: String,
    conversation: String,
    context: RequestContext,
    filename: String,
    accessed: u64,
    capture_nonce: String,
}
struct Entry {
    metadata: PathBuf,
    files: Vec<PathBuf>,
    bytes: u64,
    inodes: Vec<((u64, u64), u64)>,
    accessed: u64,
    snapshot: Option<Snapshot>,
    pending: bool,
    ownership: serde_json::Value,
    has_state: bool,
}
#[derive(Serialize, Deserialize)]
struct Retirement {
    metadata: String,
    ownership: serde_json::Value,
    files: Vec<String>,
}
fn logical_key(entry: &Entry) -> String {
    entry
        .snapshot
        .as_ref()
        .map(|snapshot| {
            format!(
                "conversation:{}:{}:{}",
                snapshot.model_key, snapshot.fingerprint, snapshot.conversation
            )
        })
        .unwrap_or_else(|| entry.metadata.to_string_lossy().into_owned())
}

/// The last component of `path` as text. A path without one (such as `..`) is an error, not a
/// panic: these paths come from directory listings and metadata files.
fn file_name_of(path: &Path) -> Result<String, CacheError> {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .ok_or_else(|| {
            CacheError::Archive(ConversationArchiveError::NoFileName {
                path: path.to_path_buf(),
            })
        })
}

fn plain_filename(name: &str) -> bool {
    !name.is_empty()
        && Path::new(name).file_name().and_then(|name| name.to_str()) == Some(name)
        && name != "."
        && name != ".."
}
fn totals(entries: &[&Entry]) -> Result<(usize, u64), CacheError> {
    let mut contexts = std::collections::HashSet::new();
    let mut inodes = std::collections::HashMap::<(u64, u64), u64>::new();
    for entry in entries {
        contexts.insert(logical_key(entry));
        for (inode, size) in &entry.inodes {
            let stored = inodes.entry(*inode).or_default();
            *stored = (*stored).max(*size);
        }
    }
    let bytes = inodes.values().try_fold(0u64, |total, size| {
        total
            .checked_add(*size)
            .ok_or(CacheError::Archive(ConversationArchiveError::SizeOverflow))
    })?;
    Ok((contexts.len(), bytes))
}
/// A capture transaction read back from its metadata file.
struct Transaction {
    metadata: serde_json::Value,
    snapshot: Snapshot,
    /// The metadata file's name.
    name: String,
    /// What the capture replaces.
    retire: Vec<Retirement>,
}

/// Turns the transaction's metadata into the snapshot's own by dropping the fields only a
/// capture in flight carries, and writes it.
fn publish_committed(path: &Path, metadata: &mut serde_json::Value) -> Result<(), CacheError> {
    let Some(object) = metadata.as_object_mut() else {
        return Err(CacheError::Transaction(
            TransactionError::CommitMetadataNotObject,
        ));
    };
    for field in [
        "phase",
        "retire",
        "owner_pid",
        "owner_birth",
        "owner_boot",
        "backend_pgid",
        "native_completed",
    ] {
        object.remove(field);
    }
    prompt_cache::write_metadata(path, metadata)?;
    Ok(())
}

#[derive(Debug)]
pub(crate) struct ConversationCache {
    directory: PathBuf,
    limits: CacheLimits,
    active: Option<Active>,
    suspended: Option<Active>,
    protect_suspended: bool,
    pending_legacy: std::collections::BTreeMap<String, PendingLegacy>,
    clock: u64,
    /// Failures an operation could not return because it returned a different error; the
    /// supervisor takes them after each operation and records them as events.
    warnings: Vec<String>,
    #[cfg(all(test, unix))]
    fail_removal: bool,
    #[cfg(all(test, unix))]
    fail_after_unlink: bool,
}

/// The request options that change what is sampled or how it is returned, not the prompt.
const SAMPLING_OPTIONS: [&str; 17] = [
    "stream",
    "stream_options",
    "max_tokens",
    "max_completion_tokens",
    "temperature",
    "top_p",
    "top_k",
    "min_p",
    "seed",
    "stop",
    "n",
    "presence_penalty",
    "frequency_penalty",
    "logprobs",
    "top_logprobs",
    "id_slot",
    "cache_prompt",
];

/// The hash of a caller-supplied conversation id; an empty, long or control-character id is
/// refused.
fn explicit_id(id: &str) -> Result<String, CacheError> {
    if id.is_empty() || id.len() > 1024 || id.chars().any(char::is_control) {
        Err(CacheError::Request(RequestError::InvalidConversationId))
    } else {
        Ok(hash(id.as_bytes()))
    }
}

/// The running hash after each item of `sequence`: item `n`'s digest covers items `0..=n`.
fn prefix_chain(
    sequence: Vec<serde_json::Value>,
    reserve: usize,
) -> Result<Vec<String>, CacheError> {
    let mut state = 0xcbf29ce484222325u64;
    let mut prefixes = Vec::with_capacity(sequence.len());
    // The canonical text of the items is written into one buffer that is cleared between them and
    // reserved once, to the bytes the document it came from is made of: no item's canonical text
    // is longer than the text it was parsed from, so the buffer never grows, and the peak of the
    // chain is the tree plus that one buffer — never the sum of the items' texts.
    let mut text = Vec::with_capacity(reserve);
    for item in &sequence {
        canonical_into(item, &mut text)?;
        prefixes.push(digest(&mut state, &text));
    }
    drop(sequence);
    Ok(prefixes)
}

/// The chain's next digest: `text` fed into the running state, as the 16 hex digits the chain
/// stores. `text` is the canonical form of one item, which is what makes two requests with the
/// same prompt items hash the same whatever order their keys were sent in.
fn digest(state: &mut u64, text: &[u8]) -> String {
    feed(state, &(text.len() as u64).to_le_bytes());
    feed(state, text);
    format!("{state:016x}")
}

/// The digest chain of the prompt the request supplies, and the whole text of a string prompt.
/// The sequence is taken out of the document — `messages`, then `input`, then `prompt`, the first
/// that is there — and consumed by the chain, so the only thing a chain of `n` items costs
/// beside the tree is the `n` digests it stores.
fn chain_of(
    object: &mut serde_json::Map<String, serde_json::Value>,
    explicit: &Option<String>,
    reserve: usize,
) -> Result<(Vec<String>, Option<String>), CacheError> {
    let messages = object.remove("messages");
    let input = object.remove("input");
    let prompt = object.remove("prompt");
    match messages.or(input).or(prompt) {
        Some(serde_json::Value::Array(sequence)) if !sequence.is_empty() => {
            Ok((prefix_chain(sequence, reserve)?, None))
        }
        Some(serde_json::Value::String(value)) => {
            // One copy of the prompt, not two: the chain of a string is the digest of its
            // canonical text, written without building the value that holds it.
            let mut state = 0xcbf29ce484222325u64;
            let item = digest(&mut state, &canonical_string(&value)?);
            Ok((vec![item], Some(value)))
        }
        Some(value) => Ok((prefix_chain(vec![value], reserve)?, None)),
        None if explicit.is_some() => Ok((Vec::new(), None)),
        None => Err(CacheError::Request(RequestError::NoConversationPrefix)),
    }
}

impl RequestContext {
    /// The identity of one request, built by taking its document **apart**: the map is moved out
    /// of the tree and consumed, not cloned, and the canonical text every digest is hashed from
    /// is written straight from the borrowed value into one reused buffer. Nothing here holds a
    /// second copy of the body.
    pub(crate) fn from_request(
        path: &str,
        id: Option<&str>,
        body: &[u8],
    ) -> Result<Self, CacheError> {
        let value: serde_json::Value = serde_json::from_slice(body).map_err(RequestError::Json)?;
        let mut object = match value {
            serde_json::Value::Object(object) => object,
            _ => return Err(CacheError::Request(RequestError::NotObject)),
        };
        if object
            .get("id_slot")
            .is_some_and(|slot| slot.as_u64() != Some(0))
        {
            return Err(CacheError::Request(RequestError::SlotNotZero));
        }
        let explicit = id.map(explicit_id).transpose()?;
        let (prefixes, text) = chain_of(&mut object, &explicit, body.len())?;
        // Sampling/output options do not change the supplied prompt. Everything
        // else (tools, system, images, model, template flags) scopes its identity.
        for key in SAMPLING_OPTIONS {
            object.remove(key);
        }
        let mut canonical = Vec::with_capacity(body.len());
        canonical_into(&serde_json::Value::Object(object), &mut canonical)?;
        let scope = hash(
            format!(
                "{}\n{}",
                path.split('?').next().unwrap_or(path),
                String::from_utf8_lossy(&canonical)
            )
            .as_bytes(),
        );
        let prefix_count = prefixes.len();
        Ok(Self {
            explicit,
            scope,
            prefixes,
            prefix_count,
            text_prefix: text.as_ref().map(|value| TextPrefix {
                bytes: value.len(),
                digest: hash(value.as_bytes()),
            }),
            text,
        })
    }
    fn is_prefix_of(&self, other: &Self) -> bool {
        if let Some(prefix) = &self.text_prefix {
            return self.scope == other.scope
                && other
                    .text
                    .as_ref()
                    .and_then(|text| text.get(..prefix.bytes))
                    .is_some_and(|text| hash(text.as_bytes()) == prefix.digest);
        }
        if other.text_prefix.is_some() {
            return false;
        }
        self.scope == other.scope
            && self.prefix_count > 0
            && self.prefix_count <= other.prefix_count
            && self.prefixes.last() == other.prefixes.get(self.prefix_count - 1)
    }
    fn compact(&self) -> Self {
        let mut context = self.clone();
        context.prefixes = self.prefixes.last().cloned().into_iter().collect();
        context.text = None;
        context
    }
    fn key(&self) -> String {
        self.explicit.clone().unwrap_or_else(|| {
            hash(format!("{}:{}", self.scope, self.prefixes.join(":")).as_bytes())
        })
    }
    fn matches(&self, other: &Self) -> bool {
        match (&self.explicit, &other.explicit) {
            (Some(a), Some(b)) => a == b && self.is_prefix_of(other),
            (None, None) => self.is_prefix_of(other),
            _ => false,
        }
    }
}
/// The canonically sorted text of `value`, written straight from the borrowed tree into `text`:
/// the keys of each object are sorted and serialized in that order, and no copy of the tree, no
/// map and no rebuilt `Value` stands on the way. The bytes are what `sorted(value).to_string()`
/// gave: the same order (`String` and `&str` compare by bytes), the same compact separators, and
/// the same escapes, because the writing is serde_json's own.
fn canonical_into(value: &serde_json::Value, text: &mut Vec<u8>) -> Result<(), CacheError> {
    text.clear();
    serde_json::to_writer(text, &Sorted(value)).map_err(CacheError::from)
}

/// The canonical text of one string, in a buffer reserved to its exact span: the quoted form of a
/// string is its bytes, the two quotes, and one byte per escape the text already spends on the
/// escaped character — never longer than what the body wrote.
fn canonical_string(text: &str) -> Result<Vec<u8>, CacheError> {
    let mut out = Vec::with_capacity(text.len() + 2);
    serde_json::to_writer(&mut out, &text).map_err(CacheError::from)?;
    Ok(out)
}

/// A borrowed `Value`, serialized with the keys of every object sorted.
struct Sorted<'a>(&'a serde_json::Value);

impl serde::Serialize for Sorted<'_> {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self.0 {
            serde_json::Value::Object(map) => sorted_map(map, serializer),
            serde_json::Value::Array(items) => {
                let mut array = serializer.serialize_seq(Some(items.len()))?;
                for item in items {
                    array.serialize_element(&Sorted(item))?;
                }
                array.end()
            }
            other => other.serialize(serializer),
        }
    }
}

/// One object, written with its keys sorted: the keys are borrowed pointers, sorted by byte
/// order — the order a `BTreeMap` of them walked — and each value is written by the same walk.
/// Nothing is copied: the only memory is the table of pointers, alive for this object's members
/// and freed as the walk climbs out.
fn sorted_map<S: serde::Serializer>(
    map: &serde_json::Map<String, serde_json::Value>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    let mut keys: Vec<&String> = map.keys().collect();
    keys.sort();
    let mut object = serializer.serialize_map(Some(keys.len()))?;
    for key in keys {
        // A key of the map always has a value beside it; the map is not touched between.
        let value = map
            .get(key)
            .ok_or_else(|| serde::ser::Error::custom("a key of no value"))?;
        object.serialize_key(key)?;
        object.serialize_value(&Sorted(value))?;
    }
    object.end()
}

fn feed(state: &mut u64, bytes: &[u8]) {
    for byte in bytes {
        *state ^= u64::from(*byte);
        *state = state.wrapping_mul(0x100000001b3);
    }
}
fn hash(bytes: &[u8]) -> String {
    let mut state = 0xcbf29ce484222325;
    feed(&mut state, bytes);
    format!("{state:016x}")
}
/// The stored snapshot of this launch whose context `context` continues: the one that covers
/// the most of the request, the most recently used among equals.
fn best_match<'a>(
    entries: &'a [Entry],
    launch: &CacheLaunch,
    context: &RequestContext,
) -> Option<(&'a Entry, &'a Snapshot)> {
    entries
        .iter()
        .filter(|entry| !entry.pending && entry.has_state)
        .filter_map(|entry| entry.snapshot.as_ref().map(|s| (entry, s)))
        .filter(|(_, s)| {
            s.model_key == launch.model_key()
                && s.fingerprint == launch.identity()
                && s.context.matches(context)
        })
        .max_by_key(|(_, s)| {
            (
                s.context
                    .text_prefix
                    .as_ref()
                    .map(|p| p.bytes)
                    .unwrap_or(s.context.prefix_count),
                s.accessed,
            )
        })
}

/// Whether `value` is the claim of a capture that is still running, or died running, and not a
/// finished snapshot.
fn is_pending_capture(value: &serde_json::Value) -> bool {
    value["kind"].as_str() == Some(KIND)
        && matches!(value["phase"].as_str(), Some("capturing" | "committing"))
}

/// When the entry was last used: its snapshot says, else the time its metadata was saved.
fn last_use(snapshot: Option<&Snapshot>, value: &serde_json::Value) -> u64 {
    snapshot.map(|s| s.accessed).unwrap_or_else(|| {
        value["accessed"]
            .as_u64()
            .or_else(|| value["saved_at_ms"].as_u64())
            .or_else(|| value["saved_at"].as_u64())
            .unwrap_or(0)
    })
}

/// The files among a set of paths that exist, with their total size and their identities.
#[derive(Debug)]
struct Measured {
    files: Vec<PathBuf>,
    bytes: u64,
    /// `((device, inode), size)` of each file.
    inodes: Vec<((u64, u64), u64)>,
}

/// Measures the files among `paths` that exist. Anything that exists must be a regular file.
fn measure_files(paths: Vec<PathBuf>) -> Result<Measured, CacheError> {
    let mut measured = Measured {
        files: Vec::new(),
        bytes: 0,
        inodes: Vec::new(),
    };
    for file in paths {
        if let Some(stat) = regular_bytes(&file)? {
            measured.bytes = measured
                .bytes
                .checked_add(stat.len())
                .ok_or(CacheError::Archive(ConversationArchiveError::SizeOverflow))?;
            measured
                .inodes
                .push((crate::platform::fs::identity(&file)?, stat.len()));
            measured.files.push(file);
        }
    }
    Ok(measured)
}

/// Whether `entry` is the snapshot of the conversation `(model, fingerprint, id)` that must
/// stay.
fn is_protected(entry: &Entry, protected: Option<(&str, &str, &str)>) -> bool {
    protected.is_some_and(|(model, fp, id)| {
        entry
            .snapshot
            .as_ref()
            .is_some_and(|s| s.model_key == model && s.fingerprint == fp && s.conversation == id)
    })
}

fn regular_bytes(path: &Path) -> Result<Option<fs::Metadata>, CacheError> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() => Ok(Some(meta)),
        Ok(_) => Err(CacheError::Archive(
            ConversationArchiveError::NotRegularCacheFile {
                path: path.to_path_buf(),
            },
        )),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

impl ConversationCache {
    pub(crate) fn new(directory: PathBuf, limits: CacheLimits) -> Self {
        let mut cache = Self {
            directory,
            limits,
            active: None,
            suspended: None,
            protect_suspended: false,
            pending_legacy: Default::default(),
            clock: crate::clock::unix_ms(),
            warnings: Vec::new(),
            #[cfg(all(test, unix))]
            fail_removal: false,
            #[cfg(all(test, unix))]
            fail_after_unlink: false,
        };
        if let Ok(entries) = cache.entries() {
            cache.clock = cache.clock.max(
                entries
                    .iter()
                    .map(|entry| entry.accessed)
                    .max()
                    .unwrap_or(0),
            );
        }
        cache
    }
    /// What recent operations failed at on top of the error they returned; empties the list.
    pub(crate) fn take_warnings(&mut self) -> Vec<String> {
        std::mem::take(&mut self.warnings)
    }
    #[cfg(all(test, unix))]
    pub(crate) fn push_warning_for_test(&mut self, warning: &str) {
        self.warnings.push(warning.to_string());
    }
    fn tick(&mut self) -> u64 {
        self.clock = self.clock.max(crate::clock::unix_ms()).saturating_add(1);
        self.clock
    }
    fn validate_launch(&self, launch: &CacheLaunch) -> Result<(), CacheError> {
        if !launch.conversation_supported() {
            return Err(CacheError::Request(RequestError::ConversationsUnsupported));
        }
        if let Some(error) = launch.preparation_failure() {
            return Err(error);
        }
        if launch.cache_directory() != self.directory {
            return Err(CacheError::Request(RequestError::ArchiveDirectoryMismatch));
        }
        Ok(())
    }
    /// Makes `context` the live conversation of `launch`. `reserve` is the caller's room for the
    /// bytes this context's identity holds in the gateway's body budget, kept as an opaque drop
    /// token and given back the moment the context it pays for stops being the live one.
    pub(crate) fn prepare_context(
        &mut self,
        launch: &CacheLaunch,
        context: &std::sync::Arc<RequestContext>,
        reserve: Option<std::sync::Arc<dyn std::fmt::Debug + Send + Sync>>,
    ) -> Result<ContextPreparation, CacheError> {
        self.validate_launch(launch)?;
        self.recover_pending()?;
        self.set_limits(self.limits)?;
        if let Some(active) = self.active.as_mut().filter(|a| {
            a.model == launch.model_key()
                && a.fingerprint == launch.identity()
                && a.context.matches(context)
        }) {
            // The context this reserve pays for replaces the one the old reserve paid for: the
            // two change hands in one statement, so no window leaves the live context uncharged.
            active.context = std::sync::Arc::clone(context);
            active.reserve = reserve;
            active.dirty = true;
            return Ok(ContextPreparation {
                state: CacheState::Live,
                bytes: 0,
            });
        }
        // Never use a new launch's transport to capture an old process's slot.
        if self.active.is_some() {
            self.capture_active(launch)?;
        }
        let entries = self.entries()?;
        let (id, state, bytes) = match best_match(&entries, launch, context) {
            Some((entry, snapshot)) => (
                self.restore_snapshot(launch, entry, snapshot)?,
                CacheState::Restored,
                entry.bytes,
            ),
            None => (context.key(), CacheState::Cold, 0),
        };
        // Admission is conservatively dirty, including disconnect/cancellation.
        self.active = Some(Active {
            id,
            model: launch.model_key().into(),
            fingerprint: launch.identity().into(),
            context: std::sync::Arc::clone(context),
            dirty: true,
            durable_filename: None,
            reserve,
        });
        Ok(ContextPreparation { state, bytes })
    }
    /// Restores `snapshot` into the live slot and records the use. A metadata match is
    /// necessary; native prefix validation on the next full request still decides which tokens
    /// can be reused. Returns the conversation the snapshot belongs to.
    fn restore_snapshot(
        &mut self,
        launch: &CacheLaunch,
        entry: &Entry,
        snapshot: &Snapshot,
    ) -> Result<String, CacheError> {
        for path in &entry.files {
            prompt_cache::private_file(path)?;
        }
        prompt_cache::restore_named(launch, &snapshot.filename)?;
        let accessed = self.tick();
        let mut metadata = entry.ownership.clone();
        metadata["accessed"] = accessed.into();
        prompt_cache::write_metadata(&entry.metadata, &metadata)?;
        Ok(snapshot.conversation.clone())
    }
    /// Persist live state before allowing process retirement or displacement.
    /// On any error the live identity remains held and the caller must keep it.
    pub(crate) fn capture_active(
        &mut self,
        launch: &CacheLaunch,
    ) -> Result<CacheCapture, CacheError> {
        self.validate_launch(launch)?;
        self.recover_pending()?;
        let Some(active) = self.active.clone() else {
            return Ok(CacheCapture {
                state: CacheState::Skipped,
                bytes: 0,
            });
        };
        if active.model != launch.model_key() || active.fingerprint != launch.identity() {
            return Err(CacheError::Request(RequestError::CaptureWrongLaunch));
        }
        if !active.dirty
            && active
                .durable_filename
                .as_ref()
                .is_some_and(|filename| filename.ends_with(".conversation"))
        {
            self.suspended = Some(active);
            self.active = None;
            return Ok(CacheCapture {
                state: CacheState::Retained,
                bytes: 0,
            });
        }
        let capture = prompt_cache::capture_named(launch, &mut self.warnings)?;
        let snapshot = self.snapshot_of(&active, capture.filename());
        let value = serde_json::to_value(&snapshot)?;
        let bytes = capture
            .bytes()
            .checked_add(value.to_string().len() as u64)
            .ok_or(CacheError::Archive(
                ConversationArchiveError::ConversationSizeOverflow,
            ))?;
        if self.limits.max_contexts == 0 || bytes > self.limits.max_bytes {
            return Err(CacheError::Archive(
                ConversationArchiveError::ConversationOverBudget,
            ));
        }
        let retired = self.plan_replacement(capture.filename(), &active, bytes)?;
        let transaction = capture.publish(value, serde_json::to_value(retired)?)?;
        self.complete_transaction(&transaction)?;
        self.suspended = Some(active);
        self.active = None;
        Ok(CacheCapture {
            state: CacheState::Saved,
            bytes,
        })
    }

    /// The record of a capture of `active` that was exported to `filename`, stamped as just used.
    fn snapshot_of(&mut self, active: &Active, filename: &str) -> Snapshot {
        Snapshot {
            owner: OWNER.into(),
            kind: KIND.into(),
            model_key: active.model.clone(),
            fingerprint: active.fingerprint.clone(),
            conversation: active.id.clone(),
            context: active.context.compact(),
            filename: filename.to_owned(),
            accessed: self.tick(),
            capture_nonce: filename
                .trim_start_matches("inference-")
                .trim_end_matches(".conversation")
                .into(),
        }
    }

    /// What publishing a capture of `active` (`bytes` large, named `filename`) retires: the
    /// conversation's earlier snapshots, and whatever else the budget then needs gone.
    /// Replacement generations and old owned one-parent files all count. The eviction plan is
    /// checked before publishing; no deletion on a failed SAVE.
    fn plan_replacement(
        &self,
        filename: &str,
        active: &Active,
        bytes: u64,
    ) -> Result<Vec<Retirement>, CacheError> {
        let mut entries = self.entries()?;
        let own_claim = self.directory.join(format!("{filename}.json"));
        entries.retain(|entry| entry.metadata != own_claim);
        let obsolete: Vec<_> = entries
            .iter()
            .filter(|e| {
                e.snapshot.as_ref().is_some_and(|s| {
                    s.model_key == active.model
                        && s.fingerprint == active.fingerprint
                        && s.conversation == active.id
                })
            })
            .map(|e| e.metadata.clone())
            .collect();
        let evictions = self.evictions(&entries, Some((&obsolete, bytes, 1)), None)?;
        entries
            .iter()
            .filter(|entry| {
                obsolete.contains(&entry.metadata) || evictions.contains(&entry.metadata)
            })
            .map(|entry| {
                Ok(Retirement {
                    metadata: file_name_of(&entry.metadata)?,
                    ownership: entry.ownership.clone(),
                    files: entry
                        .files
                        .iter()
                        .map(|path| file_name_of(path))
                        .collect::<Result<_, CacheError>>()?,
                })
            })
            .collect()
    }
    pub(crate) fn after_request(
        &mut self,
        launch: &CacheLaunch,
        context: &std::sync::Arc<RequestContext>,
    ) {
        if let Some(active) = self
            .active
            .as_mut()
            .filter(|a| a.model == launch.model_key() && a.fingerprint == launch.identity())
        {
            // The completion's context is the **same** one the live slot holds, shared: the
            // request that made it and the archive that keeps it are one identity, not two
            // copies of it (R-M3-56).
            active.context = std::sync::Arc::clone(context);
        }
    }
    /// Configure the existing exactly-once readiness worker for a native warm
    /// wake. This is disk selection only; RESTORE remains behind serving proof.
    pub(crate) fn configure_wake(&self, launch: &mut CacheLaunch) -> Result<bool, CacheError> {
        self.validate_launch(launch)?;
        let Some(active) = self.suspended.as_ref().filter(|active| {
            active.model == launch.model_key() && active.fingerprint == launch.identity()
        }) else {
            return Ok(false);
        };
        let entries = self.entries()?;
        let snapshot = entries
            .iter()
            .filter(|entry| !entry.pending && entry.has_state)
            .filter_map(|entry| entry.snapshot.as_ref())
            .filter(|snapshot| {
                snapshot.model_key == active.model
                    && snapshot.fingerprint == active.fingerprint
                    && snapshot.conversation == active.id
                    && snapshot.context.matches(&active.context)
            })
            .max_by_key(|snapshot| snapshot.accessed)
            .ok_or(CacheError::Request(RequestError::WakeContextMissing))?;
        launch.set_conversation_restore(snapshot.filename.clone());
        Ok(true)
    }
    /// Caller passes the completed readiness worker's native restore outcome.
    pub(crate) fn accept_wake(&mut self, launch: &CacheLaunch, restored: bool) {
        if !restored {
            return;
        }
        let filename = launch
            .conversation_restore()
            .map(str::to_owned)
            .unwrap_or_else(|| identity::state_file_name(launch.model_key()));
        let Some(metadata) =
            prompt_cache::read_metadata(&self.directory.join(format!("{filename}.json")))
        else {
            return;
        };
        if metadata["owner"].as_str() != Some(OWNER)
            || metadata["kind"].as_str() != Some(KIND)
            || metadata["model_key"].as_str() != Some(launch.model_key())
            || metadata["fingerprint"].as_str() != Some(launch.identity())
            || metadata["filename"].as_str() != Some(&filename)
            || metadata
                .get("phase")
                .is_some_and(|phase| phase.as_str() != Some("ready"))
        {
            return;
        }
        let suspended = self.suspended.as_ref().cloned().filter(|active| {
            active.model == launch.model_key()
                && active.fingerprint == launch.identity()
                && metadata["conversation"].as_str() == Some(&active.id)
        });
        let reconstructed = serde_json::from_value::<Snapshot>(metadata)
            .ok()
            .map(|snapshot| Active {
                id: snapshot.conversation,
                model: snapshot.model_key,
                fingerprint: snapshot.fingerprint,
                context: std::sync::Arc::new(snapshot.context),
                dirty: false,
                durable_filename: Some(filename.clone()),
                // A context read off the disk is bounded by the archive's own quota, not by a
                // body this gateway holds a reservation for.
                reserve: None,
            });
        if let Some(mut active) = suspended.or(reconstructed) {
            active.dirty = false;
            active.durable_filename = Some(filename);
            self.active = Some(active);
            if self.suspended.as_ref().is_some_and(|suspended| {
                suspended.model == launch.model_key() && suspended.fingerprint == launch.identity()
            }) {
                self.suspended = None;
            }
        }
        if let Ok(entries) = self.entries() {
            self.clock = self.clock.max(
                entries
                    .iter()
                    .map(|entry| entry.accessed)
                    .max()
                    .unwrap_or(0),
            );
        }
    }
    /// Forgets the live context: the reserve it carries is given back with it, which is the
    /// release of the identity bytes a body charged for a context that is no longer live.
    pub(crate) fn discard_live(&mut self) {
        self.active = None;
    }
    /// Core pins only a successfully captured native sleep target, and clears
    /// the pin after completed wake or explicit retirement.
    pub(crate) fn protect_suspended_for_retention(&mut self, protect: bool) {
        self.protect_suspended = protect;
    }
    fn retention_identity(&self) -> Option<(&str, &str, &str)> {
        self.active
            .as_ref()
            .or_else(|| self.suspended.as_ref().filter(|_| self.protect_suspended))
            .map(|context| {
                (
                    context.model.as_str(),
                    context.fingerprint.as_str(),
                    context.id.as_str(),
                )
            })
    }
    /// Remember before the original SAVE, independently of the model current
    /// when its asynchronous writeback completes. No backend work happens here.
    pub(crate) fn remember_legacy(&mut self, launch: &CacheLaunch) -> Result<(), CacheError> {
        self.validate_launch(launch)?;
        let Some(active) = self
            .active
            .as_ref()
            .filter(|active| {
                active.model == launch.model_key() && active.fingerprint == launch.identity()
            })
            .cloned()
        else {
            return Ok(());
        };
        let path = self.directory.join(format!(
            "{}.json",
            identity::state_file_name(launch.model_key())
        ));
        let previous = file_birth(&path)?;
        self.pending_legacy.insert(
            launch.model_key().into(),
            PendingLegacy {
                launch: launch.clone(),
                active,
                previous,
            },
        );
        Ok(())
    }
    /// Tag only a fresh, completed, exact-owned legacy publication. Existing
    /// legacy readers/pruners ignore these additional conversation fields.
    pub(crate) fn import_completed_legacy(
        &mut self,
        model: &str,
        outcome: &prompt_cache::PromptCacheOutcome,
    ) -> Result<bool, CacheError> {
        let Some(pending) = self.pending_legacy.remove(model) else {
            return Ok(false);
        };
        if outcome.state != CacheState::Saved {
            return Ok(false);
        }
        let filename = identity::state_file_name(model);
        let path = self.directory.join(format!("{filename}.json"));
        let birth = file_birth(&path)?.ok_or(CacheError::Legacy(LegacyError::MetadataMissing))?;
        if Some(&birth) == pending.previous.as_ref() {
            return Err(CacheError::Legacy(LegacyError::NotRepublished));
        }
        let mut metadata = prompt_cache::read_metadata(&path)
            .ok_or(CacheError::Legacy(LegacyError::MetadataUnreadable))?;
        if !prompt_cache::owned_legacy_metadata(&metadata)
            || metadata["model_key"].as_str() != Some(model)
            || metadata["fingerprint"].as_str() != Some(pending.launch.identity())
        {
            return Err(CacheError::Legacy(LegacyError::IdentityChanged));
        }
        let state = prompt_cache::private_file(&self.directory.join(&filename))?;
        if state.metadata()?.len() == 0 {
            return Err(CacheError::Legacy(LegacyError::StateEmpty));
        }
        metadata["owner"] = OWNER.into();
        metadata["kind"] = KIND.into();
        metadata["conversation"] = pending.active.id.clone().into();
        metadata["context"] = serde_json::to_value(pending.active.context.compact())?;
        metadata["filename"] = filename.into();
        metadata["accessed"] = self.tick().into();
        metadata["capture_nonce"] = format!(
            "legacy-{}-{}-{}",
            birth.inode, birth.seconds, birth.nanoseconds
        )
        .into();
        if file_birth(&path)?.as_ref() != Some(&birth) {
            return Err(CacheError::Legacy(LegacyError::ChangedDuringImport));
        }
        prompt_cache::write_metadata(&path, &metadata)?;
        self.suspended = Some(pending.active);
        self.set_limits(self.limits)?;
        Ok(path.exists())
    }
    /// The gateway must establish native idle for this exact launch first.
    pub(crate) fn confirm_native_idle(&self, launch: &CacheLaunch) -> Result<(), CacheError> {
        self.validate_launch(launch)?;
        for entry in self.entries()?.iter().filter(|entry| entry.pending) {
            prompt_cache::confirm_capture_idle(launch, &entry.metadata)?;
        }
        Ok(())
    }
    pub(crate) fn usage(&self) -> CacheUsage {
        match self
            .entries()
            .and_then(|entries| totals(entries.iter().collect::<Vec<_>>().as_slice()))
        {
            Ok((contexts, bytes)) => CacheUsage {
                contexts,
                bytes,
                error: None,
            },
            Err(error) => CacheUsage {
                error: Some(error.to_string()),
                ..CacheUsage::default()
            },
        }
    }
    pub(crate) fn set_limits(&mut self, limits: CacheLimits) -> Result<(), CacheError> {
        self.recover_pending()?;
        let previous = self.limits;
        self.limits = limits;
        let result = (|| {
            let entries = self.entries()?;
            let protected = self.retention_identity();
            let evictions = self.evictions(&entries, None, protected)?;
            self.remove_entries(&entries, &evictions)
        })();
        if result.is_err() {
            self.limits = previous;
        }
        result
    }
    pub(crate) fn preflight_limits(&self, limits: CacheLimits) -> Result<(), CacheError> {
        let entries = self.entries()?;
        let protected = self.retention_identity();
        self.evictions_with_limits(&entries, None, protected, limits)
            .map(|_| ())
    }
    fn evictions(
        &self,
        entries: &[Entry],
        replacement: Option<(&[PathBuf], u64, usize)>,
        protected: Option<(&str, &str, &str)>,
    ) -> Result<Vec<PathBuf>, CacheError> {
        self.evictions_with_limits(entries, replacement, protected, self.limits)
    }
    fn evictions_with_limits(
        &self,
        entries: &[Entry],
        replacement: Option<(&[PathBuf], u64, usize)>,
        protected: Option<(&str, &str, &str)>,
        limits: CacheLimits,
    ) -> Result<Vec<PathBuf>, CacheError> {
        let (obsolete, new_bytes, new_count) = replacement.unwrap_or((&[], 0, 0));
        let mut retained: Vec<_> = entries
            .iter()
            .filter(|entry| !obsolete.contains(&entry.metadata))
            .collect();
        let mut groups = std::collections::BTreeMap::<String, Vec<&Entry>>::new();
        for entry in &retained {
            groups.entry(logical_key(entry)).or_default().push(entry);
        }
        let mut groups: Vec<_> = groups.into_values().collect();
        groups.sort_by_key(|group| group.iter().map(|entry| entry.accessed).max().unwrap_or(0));
        let mut evictions = Vec::new();
        for group in groups {
            let (count, bytes) = totals(&retained)?;
            if count + new_count <= limits.max_contexts
                && bytes
                    .checked_add(new_bytes)
                    .ok_or(CacheError::Archive(ConversationArchiveError::SizeOverflow))?
                    <= limits.max_bytes
            {
                break;
            }
            if group
                .iter()
                .any(|entry| entry.pending || is_protected(entry, protected))
            {
                continue;
            }
            for entry in group {
                evictions.push(entry.metadata.clone());
            }
            retained.retain(|entry| !evictions.contains(&entry.metadata));
        }
        let (count, bytes) = totals(&retained)?;
        if count + new_count > limits.max_contexts
            || bytes
                .checked_add(new_bytes)
                .ok_or(CacheError::Archive(ConversationArchiveError::SizeOverflow))?
                > limits.max_bytes
        {
            Err(CacheError::Archive(
                ConversationArchiveError::BudgetBlockedByActive,
            ))
        } else {
            Ok(evictions)
        }
    }
    fn entries(&self) -> Result<Vec<Entry>, CacheError> {
        let mut entries = Vec::new();
        let paths = match fs::read_dir(&self.directory) {
            Ok(paths) => paths,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(entries),
            Err(e) => return Err(e.into()),
        };
        for path in paths {
            if let Some(entry) = self.read_entry(path?.path())? {
                entries.push(entry);
            }
        }
        Ok(entries)
    }

    /// The cache entry whose metadata file is `metadata`; `None` for a file that is not an
    /// entry or is not ours.
    fn read_entry(&self, metadata: PathBuf) -> Result<Option<Entry>, CacheError> {
        let Some(name) = metadata.file_name().and_then(|s| s.to_str()) else {
            return Ok(None);
        };
        let archive = name.ends_with(".conversation.json");
        let legacy = name.ends_with(".state.json");
        if !archive && !legacy {
            return Ok(None);
        }
        let Some(value) = prompt_cache::read_metadata(&metadata) else {
            return Ok(None);
        };
        if archive && value["owner"].as_str() != Some(OWNER)
            || legacy && !prompt_cache::owned_legacy_metadata(&value)
        {
            return Ok(None);
        }
        let stem = name.trim_end_matches(".json");
        let snapshot = serde_json::from_value::<Snapshot>(value.clone())
            .ok()
            .filter(|s| s.kind == KIND && s.filename == stem && s.owner == OWNER);
        // In-progress reservations belong to a current/crashed capture. Do
        // not prune them as completed snapshots or claim them restoreable.
        let pending = archive && is_pending_capture(&value);
        if archive && snapshot.is_none() && !pending {
            return Err(CacheError::Archive(
                ConversationArchiveError::InvalidOwnedMetadata,
            ));
        }
        let state = metadata.with_file_name(stem);
        let checkpoint = metadata.with_file_name(format!("{stem}.ckpt"));
        let mut paths = vec![state.clone(), checkpoint, metadata.clone()];
        if pending
            && value["capture_nonce"]
                .as_str()
                .is_some_and(|nonce| name == format!("inference-{nonce}.conversation.json"))
        {
            paths.extend(prompt_cache::capture_temporary_files(
                &self.directory,
                stem,
            )?);
        }
        let Measured {
            mut files,
            bytes,
            inodes,
        } = measure_files(paths)?;
        let has_state = files.iter().any(|p| p == &state);
        files.sort_by_key(|path| path == &metadata);
        Ok(Some(Entry {
            metadata,
            files,
            bytes,
            inodes,
            accessed: last_use(snapshot.as_ref(), &value),
            snapshot,
            pending,
            ownership: value,
            has_state,
        }))
    }
    fn complete_transaction(&mut self, path: &Path) -> Result<(), CacheError> {
        let mut transaction = self.load_transaction(path)?;
        for record in &transaction.retire {
            self.check_retirement(record, &transaction.name)?;
        }
        self.retire_snapshots(&transaction.retire)?;
        crate::platform::fs::sync_directory(&self.directory)?;
        publish_committed(path, &mut transaction.metadata)?;
        let snapshot = transaction.snapshot;
        if let Some(active) = self.active.as_mut().filter(|active| {
            active.model == snapshot.model_key
                && active.fingerprint == snapshot.fingerprint
                && active.id == snapshot.conversation
                && snapshot.context.matches(&active.context)
        }) {
            active.dirty = false;
            active.durable_filename = Some(snapshot.filename);
        }
        Ok(())
    }

    /// Reads a capture transaction's metadata and checks that it is ours, still committing,
    /// and names a replacement that exists and is not empty.
    fn load_transaction(&self, path: &Path) -> Result<Transaction, CacheError> {
        let metadata = prompt_cache::read_metadata(path).ok_or(CacheError::Transaction(
            TransactionError::CommitMetadataMissing,
        ))?;
        if metadata["owner"].as_str() != Some(OWNER)
            || metadata["kind"].as_str() != Some(KIND)
            || metadata["phase"].as_str() != Some("committing")
        {
            return Err(CacheError::Transaction(
                TransactionError::CommitOwnershipChanged,
            ));
        }
        let snapshot: Snapshot = serde_json::from_value(metadata.clone())?;
        let name = file_name_of(path)?;
        if snapshot.filename != name.trim_end_matches(".json")
            || !plain_filename(&snapshot.filename)
        {
            return Err(CacheError::Transaction(
                TransactionError::ReplacementFilenameChanged,
            ));
        }
        let replacement = prompt_cache::private_file(&self.directory.join(&snapshot.filename))
            .map_err(TransactionError::ReplacementMissing)?;
        if replacement.metadata()?.len() == 0 {
            return Err(CacheError::Transaction(TransactionError::ReplacementEmpty));
        }
        let retire: Vec<Retirement> = serde_json::from_value(metadata["retire"].clone())
            .map_err(TransactionError::RetirementPlan)?;
        Ok(Transaction {
            metadata,
            snapshot,
            name,
            retire,
        })
    }

    /// Checks, before anything is removed, that `record` is still the snapshot it was planned
    /// as: a plain name that is not the transaction, owned as recorded, with regular files
    /// inside its own family.
    fn check_retirement(
        &self,
        record: &Retirement,
        transaction_name: &str,
    ) -> Result<(), CacheError> {
        if !plain_filename(&record.metadata) || record.metadata == transaction_name {
            return Err(CacheError::Transaction(
                TransactionError::RetirementMetadataPath,
            ));
        }
        let target = self.directory.join(&record.metadata);
        match fs::symlink_metadata(&target) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(e.into()),
            Ok(meta) if !meta.is_file() => {
                return Err(CacheError::Transaction(
                    TransactionError::RetirementMetadataNotRegular,
                ));
            }
            Ok(_) => {}
        }
        if prompt_cache::read_metadata(&target).as_ref() != Some(&record.ownership) {
            return Err(CacheError::Transaction(
                TransactionError::RetirementOwnershipChanged,
            ));
        }
        for name in &record.files {
            self.check_retirement_file(record, name)?;
        }
        Ok(())
    }

    fn check_retirement_file(&self, record: &Retirement, name: &str) -> Result<(), CacheError> {
        if !plain_filename(name) {
            return Err(CacheError::Transaction(
                TransactionError::RetirementFileInvalid,
            ));
        }
        let base = record.metadata.trim_end_matches(".json");
        if name != base && name != record.metadata && name != format!("{base}.ckpt") {
            return Err(CacheError::Transaction(
                TransactionError::RetirementFileOutside,
            ));
        }
        match fs::symlink_metadata(self.directory.join(name)) {
            Ok(meta) if !meta.is_file() => Err(CacheError::Transaction(
                TransactionError::RetirementFileNotRegular,
            )),
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        }
    }

    /// Removes the snapshots a committed capture replaces.
    fn retire_snapshots(&self, retire: &[Retirement]) -> Result<(), CacheError> {
        for record in retire {
            let target = self.directory.join(&record.metadata);
            if !target.exists() {
                continue;
            }
            #[cfg(all(test, unix))]
            if self.fail_removal {
                return Err(CacheError::Archive(
                    ConversationArchiveError::EvictSnapshot(io::Error::other(
                        "injected unlink failure",
                    )),
                ));
            }
            self.remove_companions(record)?;
            fs::remove_file(target)?;
        }
        Ok(())
    }

    /// Keeps the ownership marker until every data/companion file is gone,
    /// so a crash at any unlink still leaves fully accounted owned data.
    fn remove_companions(&self, record: &Retirement) -> Result<(), CacheError> {
        for name in record.files.iter().filter(|name| *name != &record.metadata) {
            match fs::remove_file(self.directory.join(name)) {
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => {
                    return Err(CacheError::Transaction(TransactionError::RetireSnapshot(e)));
                }
                Ok(()) => {}
            }
            #[cfg(all(test, unix))]
            if self.fail_after_unlink {
                return Err(
                    io::Error::other("injected interrupted retirement after data unlink").into(),
                );
            }
        }
        Ok(())
    }
    fn recover_pending(&mut self) -> Result<(), CacheError> {
        let entries = self.entries()?;
        for entry in entries.iter().filter(|entry| entry.pending) {
            let filename = entry
                .metadata
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .trim_end_matches(".json");
            if !prompt_cache::abandoned_capture(&entry.ownership, filename) {
                return Err(CacheError::Archive(
                    ConversationArchiveError::PendingCaptureLive,
                ));
            }
            if entry.ownership["phase"].as_str() == Some("committing") {
                self.complete_transaction(&entry.metadata)?;
            } else {
                self.remove_entries(&entries, std::slice::from_ref(&entry.metadata))?;
            }
        }
        Ok(())
    }
    fn remove_entries(&self, entries: &[Entry], remove: &[PathBuf]) -> Result<(), CacheError> {
        for entry in entries.iter().filter(|e| remove.contains(&e.metadata)) {
            let Some(value) = prompt_cache::read_metadata(&entry.metadata) else {
                return Err(CacheError::Archive(
                    ConversationArchiveError::EvictionOwnershipChanged,
                ));
            };
            if value != entry.ownership {
                return Err(CacheError::Archive(
                    ConversationArchiveError::EvictionOwnershipChanged,
                ));
            }
            let legacy = entry
                .metadata
                .file_name()
                .and_then(|s| s.to_str())
                .is_some_and(|s| s.ends_with(".state.json"));
            if if legacy {
                !prompt_cache::owned_legacy_metadata(&value)
            } else {
                value["owner"].as_str() != Some(OWNER)
            } {
                return Err(CacheError::Archive(
                    ConversationArchiveError::EvictionOwnershipChanged,
                ));
            }
            #[cfg(all(test, unix))]
            if self.fail_removal {
                return Err(CacheError::Archive(
                    ConversationArchiveError::EvictSnapshot(io::Error::other(
                        "injected unlink failure",
                    )),
                ));
            }
            for file in &entry.files {
                fs::remove_file(file).map_err(ConversationArchiveError::EvictSnapshot)?;
            }
        }
        if !remove.is_empty() {
            crate::platform::fs::sync_directory(&self.directory)?;
        }
        Ok(())
    }
}
#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use crate::sync::LockExt;
    use crate::testkit::{TempDir, target_dir};
    use crate::units::{Pid, Port};
    use std::fs;
    use std::io::Write;
    use std::net::TcpListener;
    use std::sync::{Arc, Mutex};
    use std::thread;
    use std::time::Duration;
    /// The native-slot fixture the tests of this module drive: the fake slot's save and restore
    /// answers, a launch built over it, a request identity built from a prompt, and the
    /// disk-backed directory the archive insists on. Beside the tests, so the module under test
    /// keeps the size it was given.
    mod native_fixture;
    use native_fixture::*;
    /// The name of a path, and the prefix a stored context continues.
    mod prefix_and_path_tests;
    /// The room of an identity the archive keeps, and the token that hands it back.
    mod reserve_tests;
    #[test]
    fn displaced_same_model_is_saved_then_restored_before_admission() {
        let temp = disk_temp();
        let dir = temp.path().to_path_buf();
        let native = Native::new(dir.clone(), 3, false);
        let launch = launch(&dir, native.port);
        let mut cache = ConversationCache::new(
            dir,
            CacheLimits {
                max_contexts: 4,
                max_bytes: 64 * 1024,
            },
        );
        let a = request(
            Some("A"),
            serde_json::json!([{"role":"user","content":"A"}]),
        );
        let b = request(
            Some("B"),
            serde_json::json!([{"role":"user","content":"B"}]),
        );
        assert_eq!(
            cache.prepare_context(&launch, &a, None).unwrap().state,
            CacheState::Cold
        );
        cache.after_request(&launch, &a);
        assert_eq!(
            cache.prepare_context(&launch, &b, None).unwrap().state,
            CacheState::Cold
        );
        *native.live.lock_recover() = b"live-B".to_vec();
        cache.after_request(&launch, &b);
        assert_eq!(
            cache.prepare_context(&launch, &a, None).unwrap().state,
            CacheState::Restored
        );
        assert_eq!(*native.live.lock_recover(), b"live-A");
        assert_eq!(*native.log.lock_recover(), ["save", "save", "restore"]);
        assert_eq!(cache.usage().contexts, 2);
        native.join();
    }
    /// Makes the directory writable again when dropped, so the temp tree can be deleted.
    #[cfg(unix)]
    struct Unlock(PathBuf);
    #[cfg(unix)]
    impl Drop for Unlock {
        fn drop(&mut self) {
            use std::os::unix::fs::PermissionsExt;
            // best effort: the test is over, a directory that stays locked only fails cleanup
            let _ = fs::set_permissions(&self.0, fs::Permissions::from_mode(0o755));
        }
    }
    #[cfg(unix)]
    #[test]
    fn a_finished_native_export_whose_claim_cannot_be_written_is_a_warning() {
        if crate::platform::fs::is_root() {
            return;
        }
        let temp = disk_temp();
        let dir = temp.path().to_path_buf();
        let _unlock = Unlock(dir.clone());
        let native = Native::refusing_save_in_a_locked_directory(dir.clone());
        let launch = launch(&dir, native.port);
        let mut cache = ConversationCache::new(
            dir,
            CacheLimits {
                max_contexts: 4,
                max_bytes: 64 * 1024,
            },
        );
        let a = request(
            Some("A"),
            serde_json::json!([{"role":"user","content":"A"}]),
        );
        let b = request(
            Some("B"),
            serde_json::json!([{"role":"user","content":"B"}]),
        );
        cache.prepare_context(&launch, &a, None).unwrap();

        let error = cache.prepare_context(&launch, &b, None).unwrap_err();

        assert!(
            matches!(
                &error,
                CacheError::Slot(prompt_cache::SlotCacheError::Http { status, .. })
                    if status.starts_with("HTTP/1.1 500")
            ),
            "{error:?}"
        );
        let warnings = cache.take_warnings();
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(
            warnings[0].starts_with("recording the completed native export inference-"),
            "{warnings:?}"
        );
        assert!(cache.take_warnings().is_empty(), "taking empties the list");
        native.join();
    }
    #[test]
    fn failed_displacement_keeps_live_context_and_refuses_new_admission() {
        let temp = disk_temp();
        let dir = temp.path().to_path_buf();
        let native = Native::new(dir.clone(), 1, true);
        let launch = launch(&dir, native.port);
        let mut cache = ConversationCache::new(
            dir,
            CacheLimits {
                max_contexts: 4,
                max_bytes: 64 * 1024,
            },
        );
        let a = request(
            Some("A"),
            serde_json::json!([{"role":"user","content":"A"}]),
        );
        let b = request(
            Some("B"),
            serde_json::json!([{"role":"user","content":"B"}]),
        );
        cache.prepare_context(&launch, &a, None).unwrap();
        assert!(cache.prepare_context(&launch, &b, None).is_err());
        assert_eq!(*native.live.lock_recover(), b"live-A");
        assert_eq!(cache.usage().contexts, 0);
        native.join();
    }
    #[test]
    fn disk_restart_restores_only_matching_launch_and_prefix() {
        let temp = disk_temp();
        let dir = temp.path().to_path_buf();
        let native = Native::new(dir.clone(), 2, false);
        let launch = launch(&dir, native.port);
        let limits = CacheLimits {
            max_contexts: 4,
            max_bytes: 64 * 1024,
        };
        let a = request(
            Some("A"),
            serde_json::json!([{"role":"user","content":"A"}]),
        );
        let mut cache = ConversationCache::new(dir.clone(), limits);
        cache.prepare_context(&launch, &a, None).unwrap();
        cache.capture_active(&launch).unwrap();
        let mut cache = ConversationCache::new(dir.clone(), limits);
        let wrong = request(
            Some("A"),
            serde_json::json!([{"role":"user","content":"different"}]),
        );
        // The same caller ID never overrides actual request-prefix validation.
        assert!(!a.matches(&wrong));
        assert_eq!(
            cache.prepare_context(&launch, &a, None).unwrap().state,
            CacheState::Restored
        );
        let mut cache = ConversationCache::new(dir.clone(), limits);
        let changed = launch_with_args(
            &dir,
            native.port,
            &["--ctx-size", "8192"],
            crate::backend_kind::BackendKind::LlamaCpp,
        );
        assert_eq!(
            cache.prepare_context(&changed, &a, None).unwrap().state,
            CacheState::Cold
        );
        assert_eq!(*native.log.lock_recover(), ["save", "restore"]);
        native.join();
    }
    #[test]
    fn count_budget_uses_restore_access_not_file_mtime() {
        let temp = disk_temp();
        let dir = temp.path().to_path_buf();
        let native = Native::new(dir.clone(), 5, false);
        let launch = launch(&dir, native.port);
        let mut cache = ConversationCache::new(
            dir,
            CacheLimits {
                max_contexts: 2,
                max_bytes: 64 * 1024,
            },
        );
        let a = request(
            Some("A"),
            serde_json::json!([{"role":"user","content":"A"}]),
        );
        let b = request(
            Some("B"),
            serde_json::json!([{"role":"user","content":"B"}]),
        );
        let c = request(
            Some("C"),
            serde_json::json!([{"role":"user","content":"C"}]),
        );
        for context in [&a, &b] {
            cache.prepare_context(&launch, context, None).unwrap();
            cache.capture_active(&launch).unwrap();
        }
        assert_eq!(
            cache.prepare_context(&launch, &a, None).unwrap().state,
            CacheState::Restored
        );
        cache.capture_active(&launch).unwrap();
        cache.prepare_context(&launch, &c, None).unwrap();
        cache.capture_active(&launch).unwrap();
        assert_eq!(cache.usage().contexts, 2);
        let entries = cache.entries().unwrap();
        assert!(entries.iter().any(|e| {
            e.snapshot
                .as_ref()
                .is_some_and(|s| s.conversation == a.key())
        }));
        assert!(!entries.iter().any(|e| {
            e.snapshot
                .as_ref()
                .is_some_and(|s| s.conversation == b.key())
        }));
        native.join();
    }
    #[test]
    fn oversize_export_keeps_previous_snapshot_and_live_context() {
        let temp = disk_temp();
        let dir = temp.path().to_path_buf();
        let native = Native::new(dir.clone(), 3, false);
        let launch = launch(&dir, native.port);
        let mut cache = ConversationCache::new(
            dir.clone(),
            CacheLimits {
                max_contexts: 4,
                max_bytes: 1024,
            },
        );
        let a = request(
            Some("A"),
            serde_json::json!([{"role":"user","content":"A"}]),
        );
        cache.prepare_context(&launch, &a, None).unwrap();
        cache.capture_active(&launch).unwrap();
        let previous = cache.entries().unwrap()[0].metadata.clone();
        cache.prepare_context(&launch, &a, None).unwrap();
        *native.live.lock_recover() = vec![1; 2048];
        assert!(
            cache
                .capture_active(&launch)
                .unwrap_err()
                .to_string()
                .contains("budget")
        );
        assert!(cache.active.is_some());
        assert!(previous.exists());
        assert_eq!(cache.usage().contexts, 1);
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 3);
        native.join();
    }
    #[test]
    fn legacy_state_checkpoint_and_metadata_share_budget_without_operator_deletion() {
        let temp = disk_temp();
        let dir = temp.path().to_path_buf();
        let native = Native::new(dir.clone(), 1, false);
        let launch = launch(&dir, native.port);
        let mut cache = ConversationCache::new(
            dir.clone(),
            CacheLimits {
                max_contexts: 1,
                max_bytes: 64 * 1024,
            },
        );
        fs::write(dir.join("parent.state"), vec![0; 64]).unwrap();
        fs::write(dir.join("parent.state.ckpt"), vec![0; 32]).unwrap();
        fs::write(
            dir.join("parent.state.json"),
            serde_json::json!({"owner":OWNER,"model_key":"parent","fingerprint":"old"}).to_string(),
        )
        .unwrap();
        fs::write(dir.join("operator.state"), vec![2; 64]).unwrap();
        fs::write(
            dir.join("operator.state.json"),
            serde_json::json!({"owner":"operator"}).to_string(),
        )
        .unwrap();
        assert_eq!(cache.usage().contexts, 1);
        assert!(cache.usage().bytes >= 96);
        let a = request(
            Some("A"),
            serde_json::json!([{"role":"user","content":"A"}]),
        );
        cache.prepare_context(&launch, &a, None).unwrap();
        cache.capture_active(&launch).unwrap();
        assert_eq!(cache.usage().contexts, 1);
        assert!(!dir.join("parent.state").exists());
        assert!(!dir.join("parent.state.ckpt").exists());
        assert_eq!(fs::read(dir.join("operator.state")).unwrap(), vec![2; 64]);
        native.join();
    }
    #[test]
    fn parallel_profiles_and_other_explicit_slots_cannot_claim_single_slot_snapshots() {
        let temp = disk_temp();
        let dir = temp.path().to_path_buf();
        let launch = launch_with_args(
            &dir,
            1,
            &["--parallel", "4"],
            crate::backend_kind::BackendKind::LlamaCpp,
        );
        let mut cache = ConversationCache::new(
            dir,
            CacheLimits {
                max_contexts: 4,
                max_bytes: 1024,
            },
        );
        let a = request(None, serde_json::json!([{"role":"user","content":"A"}]));
        assert!(cache.prepare_context(&launch, &a, None).is_err());
        assert!(
            RequestContext::from_request(
                "/v1/chat/completions",
                Some("A"),
                br#"{"messages":[],"id_slot":1}"#
            )
            .is_err()
        );
    }
    #[test]
    fn raw_string_continuation_restores_without_storing_prompt_text() {
        let temp = disk_temp();
        let dir = temp.path().to_path_buf();
        let native = Native::new(dir.clone(), 2, false);
        let launch = launch(&dir, native.port);
        let limits = CacheLimits {
            max_contexts: 4,
            max_bytes: 64 * 1024,
        };
        let request_text = |text: &str| {
            std::sync::Arc::new(
                RequestContext::from_request(
                    "/v1/completions",
                    None,
                    serde_json::json!({"prompt":text}).to_string().as_bytes(),
                )
                .unwrap(),
            )
        };
        let a = request_text("secret prompt Ä");
        let next = request_text("secret prompt Ä followed by continuation");
        let different = request_text("secret prompt Ö");
        assert!(a.is_prefix_of(&next));
        assert!(!a.is_prefix_of(&different));
        let mut cache = ConversationCache::new(dir.clone(), limits);
        cache.prepare_context(&launch, &a, None).unwrap();
        cache.capture_active(&launch).unwrap();
        let metadata = fs::read_to_string(&cache.entries().unwrap()[0].metadata).unwrap();
        assert!(!metadata.contains("secret prompt"));
        let mut cache = ConversationCache::new(dir, limits);
        assert_eq!(
            cache.prepare_context(&launch, &next, None).unwrap().state,
            CacheState::Restored
        );
        native.join();
    }
    #[test]
    fn active_snapshot_and_unknown_capture_owner_are_protected_on_limit_reduction() {
        let temp = disk_temp();
        let dir = temp.path().to_path_buf();
        let native = Native::new(dir.clone(), 2, false);
        let launch = launch(&dir, native.port);
        let mut cache = ConversationCache::new(
            dir.clone(),
            CacheLimits {
                max_contexts: 4,
                max_bytes: 64 * 1024,
            },
        );
        let a = request(None, serde_json::json!([{"role":"user","content":"A"}]));
        cache.prepare_context(&launch, &a, None).unwrap();
        cache.capture_active(&launch).unwrap();
        cache.prepare_context(&launch, &a, None).unwrap();
        assert!(
            cache
                .set_limits(CacheLimits {
                    max_contexts: 0,
                    max_bytes: 0
                })
                .is_err()
        );
        assert_eq!(cache.usage().contexts, 1);
        fs::write(dir.join("other.conversation"), vec![1; 64]).unwrap();
        fs::write(dir.join("other.conversation.json"),serde_json::json!({"owner":OWNER,"kind":KIND,"phase":"capturing","capture_nonce":"another-owner"}).to_string()).unwrap();
        assert_eq!(cache.usage().contexts, 2);
        assert!(
            cache
                .set_limits(CacheLimits {
                    max_contexts: 1,
                    max_bytes: 64 * 1024
                })
                .is_err()
        );
        assert!(dir.join("other.conversation").exists());
        native.join();
    }
    fn interrupted_capture(dir: &Path, group: Pid) -> PathBuf {
        let name = "inference-interrupted.conversation";
        fs::write(dir.join(name), [0; 16]).unwrap();
        fs::write(
            dir.join(format!(".{name}.1234567890abcdef.tmp")),
            vec![0; 8192],
        )
        .unwrap();
        let metadata = dir.join(format!("{name}.json"));
        fs::write(&metadata,serde_json::json!({"owner":OWNER,"kind":KIND,"phase":"capturing","capture_nonce":"interrupted","owner_pid":std::process::id(),"owner_birth":"expired-birth","owner_boot":fs::read_to_string("/proc/sys/kernel/random/boot_id").unwrap().trim(),"backend_pgid":group,"native_completed":false}).to_string()).unwrap();
        metadata
    }
    #[test]
    fn crashed_capture_reclaims_only_proven_dead_owner_and_writer_with_native_temporary_bytes() {
        let temp = disk_temp();
        let dir = temp.path().to_path_buf();
        let metadata = interrupted_capture(&dir, Pid::from(i32::MAX.unsigned_abs()));
        fs::write(
            dir.join(".inference-interrupted.conversation.operator.tmp"),
            b"operator",
        )
        .unwrap();
        let mut cache = ConversationCache::new(
            dir.clone(),
            CacheLimits {
                max_contexts: 4,
                max_bytes: 64 * 1024,
            },
        );
        assert!(cache.usage().bytes > 8192);
        let launch = launch(&dir, 1);
        let context = request(None, serde_json::json!([{"role":"user","content":"A"}]));
        cache.prepare_context(&launch, &context, None).unwrap();
        assert!(!metadata.exists());
        assert!(
            !dir.join(".inference-interrupted.conversation.1234567890abcdef.tmp")
                .exists()
        );
        assert!(
            dir.join(".inference-interrupted.conversation.operator.tmp")
                .exists()
        );
        assert_eq!(cache.usage().contexts, 0);
    }
    #[test]
    fn interrupted_capture_with_live_writer_blocks_new_native_admission() {
        let temp = disk_temp();
        let dir = temp.path().to_path_buf();
        let metadata = interrupted_capture(&dir, crate::platform::process::own_group());
        let mut cache = ConversationCache::new(
            dir.clone(),
            CacheLimits {
                max_contexts: 4,
                max_bytes: 64 * 1024,
            },
        );
        let launch = launch(&dir, 1);
        let context = request(None, serde_json::json!([{"role":"user","content":"A"}]));
        assert!(
            cache
                .prepare_context(&launch, &context, None)
                .unwrap_err()
                .to_string()
                .contains("owner/writer")
        );
        assert!(metadata.exists());
        assert!(cache.usage().bytes > 8192);
    }
    #[test]
    fn unlink_failure_keeps_durable_commit_intent_and_blocks_admission_until_recovery() {
        let temp = disk_temp();
        let dir = temp.path().to_path_buf();
        let native = Native::new(dir.clone(), 2, false);
        let launch = launch(&dir, native.port);
        let mut cache = ConversationCache::new(
            dir.clone(),
            CacheLimits {
                max_contexts: 1,
                max_bytes: 64 * 1024,
            },
        );
        let a = request(
            Some("A"),
            serde_json::json!([{"role":"user","content":"A"}]),
        );
        let b = request(
            Some("B"),
            serde_json::json!([{"role":"user","content":"B"}]),
        );
        cache.prepare_context(&launch, &a, None).unwrap();
        cache.capture_active(&launch).unwrap();
        let old = cache.entries().unwrap()[0].metadata.clone();
        cache.prepare_context(&launch, &b, None).unwrap();
        cache.fail_removal = true;
        assert!(
            cache
                .capture_active(&launch)
                .unwrap_err()
                .to_string()
                .contains("unlink failure")
        );
        assert!(cache.active.is_some());
        assert!(old.exists());
        assert_eq!(cache.usage().contexts, 2);
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 6);
        assert!(cache.prepare_context(&launch, &a, None).is_err());
        assert!(
            cache
                .entries()
                .unwrap()
                .iter()
                .any(|entry| entry.pending && entry.ownership["phase"] == "committing")
        );
        cache.fail_removal = false;
        cache.recover_pending().unwrap();
        assert_eq!(cache.usage().contexts, 1);
        assert!(!old.exists());
        assert_eq!(
            cache.capture_active(&launch).unwrap().state,
            CacheState::Retained
        );
        native.join();
    }
    #[test]
    fn native_http_success_without_main_state_does_not_commit_metadata() {
        let temp = disk_temp();
        let dir = temp.path().to_path_buf();
        let native = Native::new(dir.clone(), 3, false);
        let launch = launch(&dir, native.port);
        let mut cache = ConversationCache::new(
            dir,
            CacheLimits {
                max_contexts: 4,
                max_bytes: 64 * 1024,
            },
        );
        let a = request(
            Some("A"),
            serde_json::json!([{"role":"user","content":"A"}]),
        );
        cache.prepare_context(&launch, &a, None).unwrap();
        cache.capture_active(&launch).unwrap();
        let old = cache.entries().unwrap()[0].metadata.clone();
        cache.prepare_context(&launch, &a, None).unwrap();
        native.live.lock_recover().clear();
        assert!(
            cache
                .capture_active(&launch)
                .unwrap_err()
                .to_string()
                .contains("did not write a state")
        );
        assert!(old.exists());
        assert!(cache.active.is_some());
        assert_eq!(cache.usage().contexts, 1);
        native.join();
    }
    #[test]
    fn all_backend_and_parallel_flag_variants_qualify_only_the_real_single_slot() {
        use crate::backend_kind::BackendKind::*;
        let temp = disk_temp();
        let dir = temp.path().to_path_buf();
        for (backend, flags, expected) in [
            (LlamaCpp, vec!["--slots"], true),
            (LlamaCpp, vec!["-np=4"], false),
            (LlamaCpp, vec!["--parallel=0"], false),
            (LlamaCpp, vec!["--parallel", "auto"], false),
            (Strata, vec![], true),
            (Strata, vec!["--batch", "2"], false),
            // A count of one is one slot (T-029): the engine turns a batch of one off.
            (Strata, vec!["--slots=1"], true),
            (Strata, vec!["--batch", "0"], true),
            (NInfer, vec![], false),
            (FreeToken, vec![], false),
            (Vllm, vec![], false),
        ] {
            assert_eq!(
                launch_with_args(&dir, 1, &flags, backend).conversation_supported(),
                expected,
                "{backend:?} {flags:?}"
            );
        }
    }
    #[test]
    fn transport_rebind_keeps_legacy_identity_and_preparation_never_prunes_parent() {
        let temp = disk_temp();
        let dir = temp.path().to_path_buf();
        fs::write(dir.join("parent.state"), vec![3; 512]).unwrap();
        fs::write(
            dir.join("parent.state.json"),
            serde_json::json!({"owner":OWNER,"model_key":"parent","fingerprint":"old"}).to_string(),
        )
        .unwrap();
        let mut launch = launch(&dir, 8081);
        assert_eq!(fs::read(dir.join("parent.state")).unwrap(), vec![3; 512]);
        let identity = launch.identity().to_string();
        launch.rebind_port(Port::from(18081));
        assert_eq!(launch.identity(), identity);
        assert_eq!(fs::read(dir.join("parent.state")).unwrap(), vec![3; 512]);
    }
    #[test]
    fn named_snapshot_restores_through_the_existing_readiness_worker_before_first_admission() {
        let temp = disk_temp();
        let dir = temp.path().to_path_buf();
        let native = Native::new(dir.clone(), 2, false);
        let launch = launch(&dir, native.port);
        let mut cache = ConversationCache::new(
            dir,
            CacheLimits {
                max_contexts: 4,
                max_bytes: 64 * 1024,
            },
        );
        let a = request(
            Some("A"),
            serde_json::json!([{"role":"user","content":"A"}]),
        );
        cache.prepare_context(&launch, &a, None).unwrap();
        cache.capture_active(&launch).unwrap();
        let mut wake = launch.clone();
        assert!(cache.configure_wake(&mut wake).unwrap());
        *native.live.lock_recover() = b"empty-engine".to_vec();
        let restored = prompt_cache::restore_launch(&wake);
        assert_eq!(restored.state, CacheState::Restored);
        assert_eq!(*native.live.lock_recover(), b"live-A");
        cache.accept_wake(&wake, true);
        assert!(!cache.active.as_ref().unwrap().dirty);
        assert_eq!(
            cache.prepare_context(&wake, &a, None).unwrap().state,
            CacheState::Live
        );
        assert_eq!(*native.log.lock_recover(), ["save", "restore"]);
        native.join();
    }
    #[test]
    fn newer_legacy_import_is_selected_and_later_in_place_save_cannot_mutate_displaced_context() {
        let temp = disk_temp();
        let dir = temp.path().to_path_buf();
        let native = Native::new(dir.clone(), 6, false);
        let launch = launch(&dir, native.port);
        let mut cache = ConversationCache::new(
            dir.clone(),
            CacheLimits {
                max_contexts: 4,
                max_bytes: 64 * 1024,
            },
        );
        let a = request(
            Some("A"),
            serde_json::json!([{"role":"user","content":"A"}]),
        );
        let b = request(
            Some("B"),
            serde_json::json!([{"role":"user","content":"B"}]),
        );
        cache.prepare_context(&launch, &a, None).unwrap();
        cache.capture_active(&launch).unwrap();
        cache.prepare_context(&launch, &a, None).unwrap();
        *native.live.lock_recover() = b"A-newer".to_vec();
        cache.remember_legacy(&launch).unwrap();
        let saved = prompt_cache::save_launch(&launch);
        assert_eq!(saved.state, CacheState::Saved);
        assert!(
            cache
                .import_completed_legacy(launch.model_key(), &saved)
                .unwrap()
        );
        cache.discard_live();
        let entries = cache.entries().unwrap();
        assert_eq!(cache.usage().contexts, 1);
        assert_eq!(entries.len(), 2);
        assert_eq!(
            cache.prepare_context(&launch, &a, None).unwrap().state,
            CacheState::Restored
        );
        assert_eq!(*native.live.lock_recover(), b"A-newer");
        let legacy_metadata = prompt_cache::read_metadata(&dir.join(format!(
            "{}.json",
            identity::state_file_name(launch.model_key())
        )))
        .unwrap();
        assert_eq!(
            legacy_metadata["bytes"].as_u64(),
            Some(
                fs::metadata(dir.join(identity::state_file_name(launch.model_key())))
                    .unwrap()
                    .len()
            )
        );
        assert!(
            legacy_metadata["saved_at_ms"].is_u64(),
            "tagged restore must preserve the metadata used by staged SAVE qualification"
        );
        // Displacement captures A into an immutable generation before B runs.
        cache.prepare_context(&launch, &b, None).unwrap();
        let archived = cache
            .entries()
            .unwrap()
            .into_iter()
            .find(|entry| {
                entry
                    .snapshot
                    .as_ref()
                    .is_some_and(|snapshot| snapshot.conversation == a.key())
            })
            .unwrap();
        let a_file = archived.snapshot.unwrap().filename;
        assert_eq!(fs::read(dir.join(&a_file)).unwrap(), b"A-newer");
        *native.live.lock_recover() = b"B-content".to_vec();
        // The fake legacy exporter deliberately writes with in-place truncate,
        // matching llama.cpp's weaker publication semantics (no hardlinks).
        let saved = prompt_cache::save_launch(&launch);
        assert_eq!(saved.state, CacheState::Saved);
        assert_eq!(fs::read(dir.join(a_file)).unwrap(), b"A-newer");
        native.join();
    }
    #[test]
    fn unchanged_or_failed_legacy_publication_never_relabels_old_snapshot() {
        let temp = disk_temp();
        let dir = temp.path().to_path_buf();
        let launch = launch(&dir, 1);
        let mut cache = ConversationCache::new(
            dir.clone(),
            CacheLimits {
                max_contexts: 4,
                max_bytes: 64 * 1024,
            },
        );
        let a = request(
            Some("A"),
            serde_json::json!([{"role":"user","content":"A"}]),
        );
        cache.prepare_context(&launch, &a, None).unwrap();
        let file = identity::state_file_name(launch.model_key());
        fs::write(dir.join(&file), b"old-other-context").unwrap();
        fs::write(dir.join(format!("{file}.json")),serde_json::json!({"owner":OWNER,"model_key":launch.model_key(),"fingerprint":launch.identity()}).to_string()).unwrap();
        cache.remember_legacy(&launch).unwrap();
        let before = fs::read(dir.join(format!("{file}.json"))).unwrap();
        let outcome = prompt_cache::PromptCacheOutcome {
            state: CacheState::Saved,
            bytes: 17,
            duration_ms: 0,
            detail: None,
        };
        assert!(
            cache
                .import_completed_legacy(launch.model_key(), &outcome)
                .unwrap_err()
                .to_string()
                .contains("stale context label")
        );
        assert_eq!(fs::read(dir.join(format!("{file}.json"))).unwrap(), before);
    }
    #[test]
    fn logical_group_count_and_all_physical_bytes_survive_partial_generation_eviction() {
        let temp = disk_temp();
        let dir = temp.path().to_path_buf();
        let native = Native::new(dir.clone(), 3, false);
        let launch = launch(&dir, native.port);
        let mut cache = ConversationCache::new(
            dir.clone(),
            CacheLimits {
                max_contexts: 4,
                max_bytes: 64 * 1024,
            },
        );
        let a = request(
            Some("A"),
            serde_json::json!([{"role":"user","content":"A"}]),
        );
        let b = request(
            Some("B"),
            serde_json::json!([{"role":"user","content":"B"}]),
        );
        for context in [&a, &b] {
            cache.prepare_context(&launch, context, None).unwrap();
            cache.capture_active(&launch).unwrap();
        }
        let entries = cache.entries().unwrap();
        let original = entries
            .iter()
            .find(|entry| {
                entry
                    .snapshot
                    .as_ref()
                    .is_some_and(|snapshot| snapshot.conversation == a.key())
            })
            .unwrap();
        let mut duplicate = original.snapshot.clone().unwrap();
        duplicate.filename = "second-A.conversation".into();
        fs::copy(
            dir.join(&original.snapshot.as_ref().unwrap().filename),
            dir.join(&duplicate.filename),
        )
        .unwrap();
        fs::write(
            dir.join(format!("{}.ckpt", duplicate.filename)),
            vec![1; 128],
        )
        .unwrap();
        prompt_cache::write_metadata(
            &dir.join(format!("{}.json", duplicate.filename)),
            &serde_json::to_value(duplicate).unwrap(),
        )
        .unwrap();
        assert_eq!(cache.usage().contexts, 2);
        let physical: u64 = fs::read_dir(&dir)
            .unwrap()
            .map(|entry| entry.unwrap().metadata().unwrap().len())
            .sum();
        assert_eq!(cache.usage().bytes, physical);
        cache.prepare_context(&launch, &a, None).unwrap();
        cache
            .set_limits(CacheLimits {
                max_contexts: 1,
                max_bytes: 64 * 1024,
            })
            .unwrap();
        assert_eq!(cache.usage().contexts, 1);
        assert_eq!(cache.entries().unwrap().len(), 2);
        assert!(
            cache.entries().unwrap().iter().all(|entry| entry
                .snapshot
                .as_ref()
                .unwrap()
                .conversation
                == a.key())
        );
        assert!(cache.usage().bytes > 128);
        native.join();
    }
    #[test]
    fn failed_replacement_metadata_publication_never_removes_previous_snapshot() {
        let temp = disk_temp();
        let dir = temp.path().to_path_buf();
        let native = Native::new(dir.clone(), 2, false);
        let launch = launch(&dir, native.port);
        let mut cache = ConversationCache::new(
            dir,
            CacheLimits {
                max_contexts: 1,
                max_bytes: 64 * 1024,
            },
        );
        let a = request(
            Some("A"),
            serde_json::json!([{"role":"user","content":"A"}]),
        );
        let b = request(
            Some("B"),
            serde_json::json!([{"role":"user","content":"B"}]),
        );
        cache.prepare_context(&launch, &a, None).unwrap();
        cache.capture_active(&launch).unwrap();
        let old = cache.entries().unwrap()[0].metadata.clone();
        let original = fs::read(&old).unwrap();
        cache.prepare_context(&launch, &b, None).unwrap();
        prompt_cache::fail_next_publication();
        assert!(
            cache
                .capture_active(&launch)
                .unwrap_err()
                .to_string()
                .contains("publication failure")
        );
        assert_eq!(fs::read(old).unwrap(), original);
        assert_eq!(cache.usage().contexts, 1);
        assert!(cache.active.is_some());
        native.join();
    }
    #[test]
    fn crash_after_old_data_unlink_recovers_durable_replacement_and_accounts_remaining_companions()
    {
        let temp = disk_temp();
        let dir = temp.path().to_path_buf();
        let native = Native::new(dir.clone(), 3, false);
        let launch = launch(&dir, native.port);
        let limits = CacheLimits {
            max_contexts: 1,
            max_bytes: 64 * 1024,
        };
        let mut cache = ConversationCache::new(dir.clone(), limits);
        let a = request(
            Some("A"),
            serde_json::json!([{"role":"user","content":"A"}]),
        );
        let b = request(
            Some("B"),
            serde_json::json!([{"role":"user","content":"B"}]),
        );
        cache.prepare_context(&launch, &a, None).unwrap();
        cache.capture_active(&launch).unwrap();
        let old = cache.entries().unwrap()[0].metadata.clone();
        cache.prepare_context(&launch, &b, None).unwrap();
        *native.live.lock_recover() = b"durable-B".to_vec();
        cache.fail_after_unlink = true;
        assert!(
            cache
                .capture_active(&launch)
                .unwrap_err()
                .to_string()
                .contains("interrupted retirement")
        );
        assert!(old.exists());
        let entries = cache.entries().unwrap();
        assert!(
            entries
                .iter()
                .any(|entry| !entry.has_state && entry.bytes > 0)
        );
        assert!(entries.iter().any(|entry| entry.pending));
        let physical: u64 = fs::read_dir(&dir)
            .unwrap()
            .map(|entry| entry.unwrap().metadata().unwrap().len())
            .sum();
        assert_eq!(cache.usage().bytes, physical);
        drop(cache);
        let mut restarted = ConversationCache::new(dir.clone(), limits);
        assert_eq!(
            restarted.prepare_context(&launch, &b, None).unwrap().state,
            CacheState::Restored
        );
        assert_eq!(*native.live.lock_recover(), b"durable-B");
        assert!(!old.exists());
        assert_eq!(restarted.usage().contexts, 1);
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 3);
        native.join();
    }
    #[test]
    fn orphan_owned_archive_companion_and_pre_state_capture_claim_remain_accounted() {
        let temp = disk_temp();
        let dir = temp.path().to_path_buf();
        let metadata = interrupted_capture(&dir, Pid::from(i32::MAX.unsigned_abs()));
        fs::remove_file(dir.join("inference-interrupted.conversation")).unwrap();
        let mut cache = ConversationCache::new(
            dir.clone(),
            CacheLimits {
                max_contexts: 4,
                max_bytes: 64 * 1024,
            },
        );
        assert_eq!(cache.usage().contexts, 1);
        assert!(cache.usage().bytes > 8192);
        assert!(!cache.entries().unwrap()[0].has_state);
        let launch = launch(&dir, 1);
        let a = request(None, serde_json::json!([{"role":"user","content":"A"}]));
        cache.prepare_context(&launch, &a, None).unwrap();
        assert!(!metadata.exists());
        assert_eq!(cache.usage().bytes, 0);
    }
    #[test]
    fn archive_mode_legacy_save_and_restore_never_apply_the_old_one_entry_pruner() {
        let temp = disk_temp();
        let dir = temp.path().to_path_buf();
        let native = Native::new(dir.clone(), 2, false);
        let launch = launch(&dir, native.port);
        for key in ["older", "recent"] {
            fs::write(dir.join(format!("{key}.state")), [0; 32]).unwrap();
            fs::write(
                dir.join(format!("{key}.state.json")),
                serde_json::json!({"owner":OWNER,"model_key":key,"fingerprint":"old"}).to_string(),
            )
            .unwrap();
        }
        let saved = prompt_cache::save_launch(&launch);
        assert_eq!(saved.state, CacheState::Saved);
        assert!(dir.join("older.state").exists());
        assert!(dir.join("recent.state").exists());
        let restored = prompt_cache::restore_launch(&launch);
        assert_eq!(restored.state, CacheState::Restored);
        assert!(dir.join("older.state").exists());
        assert!(dir.join("recent.state").exists());
        native.join();
    }
    #[test]
    fn sleeping_native_context_rejects_impossible_quota_without_evicting_its_wake_snapshot() {
        let temp = disk_temp();
        let dir = temp.path().to_path_buf();
        let native = Native::new(dir.clone(), 1, false);
        let launch = launch(&dir, native.port);
        let mut cache = ConversationCache::new(
            dir,
            CacheLimits {
                max_contexts: 4,
                max_bytes: 64 * 1024,
            },
        );
        let context = request(
            Some("sleep-target"),
            serde_json::json!([{"role":"user","content":"A"}]),
        );
        cache.prepare_context(&launch, &context, None).unwrap();
        cache.capture_active(&launch).unwrap();
        assert!(cache.active.is_none());
        let snapshot = cache.entries().unwrap()[0].metadata.clone();
        let original = fs::read(&snapshot).unwrap();
        cache.protect_suspended_for_retention(true);
        let too_small = CacheLimits {
            max_contexts: 1,
            max_bytes: 1,
        };
        assert!(cache.preflight_limits(too_small).is_err());
        assert_eq!(fs::read(&snapshot).unwrap(), original);
        assert!(cache.set_limits(too_small).is_err());
        assert_eq!(fs::read(&snapshot).unwrap(), original);
        assert_eq!(cache.limits.max_bytes, 64 * 1024);
        let mut wake = launch.clone();
        assert!(cache.configure_wake(&mut wake).unwrap());
        cache.protect_suspended_for_retention(false);
        assert!(cache.preflight_limits(too_small).is_ok());
        assert!(snapshot.exists(), "preflight cannot remove data");
        cache.set_limits(too_small).unwrap();
        assert!(!snapshot.exists());
        native.join();
    }
}

#[cfg(test)]
mod limits_tests;
