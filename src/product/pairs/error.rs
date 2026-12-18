//! Why a candidates file was refused. Every variant is one rule of the format, and its `Display`
//! text is what a person reads: it names the file or candidate, the field, and the value found.
//! `candidate_tests` pins each one.

use crate::backend_kind::UnknownBackend;
use crate::ident::IdentError;
use std::path::PathBuf;

#[derive(Debug, thiserror::Error)]
pub(crate) enum PairsError {
    #[error("cannot read {path}: {source}")]
    Read {
        path: PathBuf,
        #[source]
        source: std::io::Error,
    },
    #[error("{name}: {source}")]
    Parse {
        name: String,
        #[source]
        source: toml::de::Error,
    },
    #[error("{name}: schema = {found}, but this build reads schema 1")]
    Schema { name: String, found: u32 },
    #[error(
        "{name}: a split GGUF must pin shard 1 in model and all following shards in extra, in order"
    )]
    IncompleteShards { name: String },
    #[error("{name}: has no candidate")]
    NoCandidate { name: String },
    #[error("{name}: is larger than {max} bytes")]
    FileTooLarge { name: String, max: u64 },
    #[error("{name}: would make more than {max} candidates of this machine")]
    TooManyCandidates { name: String, max: usize },
    #[error("{name}: {field}: {source}")]
    Ident {
        name: String,
        field: String,
        #[source]
        source: IdentError,
    },
    #[error("{name}: {field} is empty")]
    Empty { name: String, field: String },
    #[error("{name}: {field} is longer than {max} characters")]
    TooLong {
        name: String,
        field: String,
        max: usize,
    },
    #[error(
        "{name}: {field} = {value:?} is a path. A candidate names a public model and a file \
         inside a repository, never a file of this machine."
    )]
    LocalPath {
        name: String,
        field: String,
        value: String,
    },
    #[error(
        "{name}: {field} = {value:?} names a private place. A candidate is public data: no \
         account, no mail address, no host, no URL."
    )]
    PrivateName {
        name: String,
        field: String,
        value: String,
    },
    #[error("{name}: {source}")]
    Backend {
        name: String,
        #[source]
        source: UnknownBackend,
    },
    #[error("{name}: {field} = {value:?} is not one of {allowed}")]
    Word {
        name: String,
        field: String,
        value: String,
        allowed: &'static str,
    },
    #[error("{name}: {field} = {value:?} is not a date of the form YYYY-MM-DD")]
    Date {
        name: String,
        field: String,
        value: String,
    },
    #[error(
        "{name}: curated names the role {role:?} twice for the class of a {card_mib} MiB card and          {ram_mib} MiB of system memory"
    )]
    CuratedRepeated {
        name: String,
        role: String,
        card_mib: u64,
        ram_mib: u64,
    },
    #[error("{name}: purposes names {value:?} twice")]
    PurposeRepeated { name: String, value: String },
    #[error("{name}: {field} = {value} is outside {least}..={most}")]
    OutOfRange {
        name: String,
        field: String,
        value: u64,
        least: u64,
        most: u64,
    },
    #[error("{name}: min_context = {min} is more than context = {context}")]
    ContextOrder {
        name: String,
        min: u64,
        context: u64,
    },
    #[error("{name}: context = {context} is more than the model's header.context_length = {limit}")]
    ContextBeyondModel {
        name: String,
        context: u64,
        limit: u64,
    },
    #[error("{name}: {field} = {value:?} is not a public `owner/name` model reference")]
    ModelRepo {
        name: String,
        field: &'static str,
        value: String,
    },
    #[error("{name}: {field} = {value:?} is not a repository path that ends in .gguf")]
    ModelFile {
        name: String,
        field: &'static str,
        value: String,
    },
    #[error(
        "{name}: {field} = {value:?} is not a path inside the repository: folders and a file joined by `/`, each of ASCII letters, digits, `.`, `_` and `-`, none a Windows device name"
    )]
    RepoPath {
        name: String,
        field: String,
        value: String,
    },
    #[error("{name}: {field} = {value:?} is not 64 lowercase hexadecimal digits")]
    Digest {
        name: String,
        field: &'static str,
        value: String,
    },
    #[error(
        "{name}: projector is for a model that reads images, and this engine reads images \
         without a picture reader file of the model's"
    )]
    ProjectorEngine { name: String },
    #[error(
        "{name}: projector.file = {value:?} is not a picture reader's name: a `.gguf` file whose \
         name says `mmproj`"
    )]
    ProjectorFile { name: String, value: String },
    #[error("{name}: {field} is required for an engine that is set up with one button")]
    Missing { name: String, field: String },
    #[error(
        "{name}: the header states too little to size the cache of the model: it needs \
         block_count, head_count_kv and the size of a key head and of a value head"
    )]
    HeaderShape { name: String },
    #[error(
        "{name}: header.head_count_kv lists {found} layers, but header.block_count is {layers}"
    )]
    KvLayers {
        name: String,
        found: usize,
        layers: u64,
    },
    #[error(
        "{name}: header.dense_bytes = {dense} with header.table_bytes = {table} is more than the \
         files of the model, {size} bytes"
    )]
    DenseTooBig {
        name: String,
        dense: u64,
        table: u64,
        size: u64,
    },
    #[error(
        "{name}: header.expert_count and header.expert_used_count are stated together, with \
         header.dense_bytes beside them, or not at all"
    )]
    ExpertsHalf { name: String },
    #[error(
        "{name}: header.ssm_conv_kernel, ssm_state_size, ssm_group_count and ssm_inner_size are          stated together, with header.full_attention_interval beside them, or not at all"
    )]
    HybridHalf { name: String },
    #[error(
        "{name}: {field} is for a model that is prepared for its engine, and this engine's is not"
    )]
    NotPrepared { name: String, field: String },
    #[error("{name}: {field} = {value:?} is not a file under {prefix}")]
    NotUnder {
        name: String,
        field: String,
        value: String,
        prefix: &'static str,
    },
    #[error("{name}: {field} = {value:?} has a `..` part")]
    Parent {
        name: String,
        field: String,
        value: String,
    },
    #[error(
        "{name}: {field} = {value:?} has a path separator but does not start with a placeholder"
    )]
    Separator {
        name: String,
        field: String,
        value: String,
    },
    #[error(
        "{name}: {field} = {value:?} has the placeholder {{{word}}}, which is not {{model}}, \
         {{work}}, {{reserve}} (a row's), {{runtime}} (a step's argument) or {{extraN}} of a \
         listed extra file"
    )]
    Placeholder {
        name: String,
        field: String,
        value: String,
        word: String,
    },
    #[error("{name}: a required prepare step follows an optional one; optional steps come last")]
    RequiredAfterOptional { name: String },
    #[error("{name}: id is the id of {other}, which is already listed")]
    DuplicateId { name: String, other: String },
    #[error("{name}: {repo} (the same file) on {backend} is also listed as {other}")]
    DuplicateModel {
        name: String,
        repo: String,
        backend: &'static str,
        other: String,
    },
}

impl PairsError {
    /// The refusal for a log: its `Display`, except that a value which names a private place or a
    /// path is left out (the field is enough to find it), so that a log never repeats it.
    pub(crate) fn words(&self) -> String {
        match self {
            Self::PrivateName { name, field, .. } => {
                format!("{name}: {field} names a private place")
            }
            Self::LocalPath { name, field, .. } => format!("{name}: {field} is a path"),
            other => other.to_string(),
        }
    }
}
