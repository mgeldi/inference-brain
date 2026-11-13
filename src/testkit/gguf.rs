//! A synthetic GGUF document, in bytes, from what a test states.
//!
//! `Gguf::new()` starts a version 3 file with no tensors; `number`, `string`, `integer`,
//! `integers`, `array` and `entry` add one metadata entry each, `tensor` one tensor-info record,
//! `tail` bytes after the tables, and `bytes` finishes the document. The key/value count and the
//! tensor count are the builder's to write (the count of the entries and of the `tensor` records
//! added), so a test never states them by hand.
//!
//! A test that wants the reader to meet a length it must refuse uses `entry` (a declared string
//! length with no bytes behind it), `tensor_count` (a count no file holds that many tensors for,
//! the one place a test states the count) or `array` (a declared element count with no
//! elements). `metadata_end` is the offset the key/value table ends at: the bound a reader that
//! stops there may not pass.
//!
//! `synthetic_gguf` is the shape the context-probe fixtures already used: one unsigned 64-bit
//! integer per key, in order, and no tensors.

/// The GGUF type numbers a document is built from.
pub(crate) const UINT8: u32 = 0;
pub(crate) const INT8: u32 = 1;
pub(crate) const UINT16: u32 = 2;
pub(crate) const INT16: u32 = 3;
pub(crate) const UINT32: u32 = 4;
pub(crate) const INT32: u32 = 5;
pub(crate) const FLOAT32: u32 = 6;
pub(crate) const BOOL: u32 = 7;
pub(crate) const STRING: u32 = 8;
pub(crate) const ARRAY: u32 = 9;
pub(crate) const UINT64: u32 = 10;
pub(crate) const INT64: u32 = 11;
pub(crate) const FLOAT64: u32 = 12;

/// The smallest whole GGUF: the magic, version 3, no tensor and no key. A test that registers a
/// model file writes it (and may grow the file with zeroes past it): the add refuses a file that is
/// no GGUF (`model_file::soundness`).
pub(crate) const WHOLE_GGUF: [u8; 24] = [
    b'G', b'G', b'U', b'F', 3, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
];

/// The width of an integer type, in bytes.
fn width(typ: u32) -> usize {
    match typ {
        UINT8 | INT8 | BOOL => 1,
        UINT16 | INT16 => 2,
        UINT32 | INT32 | FLOAT32 => 4,
        _ => 8,
    }
}

/// One metadata entry: the key, the type, and the bytes of its value.
type Entry = (String, u32, Vec<u8>);

/// One tensor-info record: the name, its dimensions, its type and its offset in the data.
type Tensor = (String, Vec<u64>, u32, u64);

/// A GGUF document being built.
#[derive(Clone, Debug)]
pub(crate) struct Gguf {
    version: u32,
    /// The count the header states when a test chose one; else the number of `tensor` records.
    tensor_count: Option<u64>,
    entries: Vec<Entry>,
    tensors: Vec<Tensor>,
    tail: Vec<u8>,
}

impl Gguf {
    /// A version 3 document with no entries and no tensors.
    pub(crate) fn new() -> Self {
        Self {
            version: 3,
            tensor_count: None,
            entries: Vec::new(),
            tensors: Vec::new(),
            tail: Vec::new(),
        }
    }

    /// The version the header states, for a file whose version the reader must refuse.
    pub(crate) fn version(mut self, version: u32) -> Self {
        self.version = version;
        self
    }

    /// The tensor count the header states, for a count the reader must refuse: without it the
    /// header states the number of `tensor` records added.
    pub(crate) fn tensor_count(mut self, count: u64) -> Self {
        self.tensor_count = Some(count);
        self
    }

    /// One unsigned 64-bit integer: the field the context-probe fixtures use.
    pub(crate) fn number(self, key: &str, value: u64) -> Self {
        self.entry(key, UINT64, value.to_le_bytes().to_vec())
    }

    /// One integer of `typ`, its value written in the width of that type.
    pub(crate) fn integer(self, key: &str, typ: u32, value: i64) -> Self {
        let bytes = value.to_le_bytes();
        self.entry(key, typ, bytes[..width(typ)].to_vec())
    }

    /// One array of integers of `element_type`, each written in the width of that type: the
    /// per-layer shape a converter writes for a head count.
    pub(crate) fn integers(self, key: &str, element_type: u32, values: &[i64]) -> Self {
        let mut body = Vec::new();
        for value in values {
            body.extend_from_slice(&value.to_le_bytes()[..width(element_type)]);
        }
        self.array(
            key,
            element_type,
            u64::try_from(values.len()).unwrap_or(u64::MAX),
            &body,
        )
    }

    /// One string.
    pub(crate) fn string(self, key: &str, value: &str) -> Self {
        let mut bytes = length(value.len());
        bytes.extend_from_slice(value.as_bytes());
        self.entry(key, STRING, bytes)
    }

    /// One array of `element_type`: the element type, a declared element count and the bytes of
    /// the elements the test really wrote.
    pub(crate) fn array(self, key: &str, element_type: u32, count: u64, body: &[u8]) -> Self {
        let mut bytes = element_type.to_le_bytes().to_vec();
        bytes.extend_from_slice(&count.to_le_bytes());
        bytes.extend_from_slice(body);
        self.entry(key, ARRAY, bytes)
    }

    /// One metadata entry with the value bytes as the test chose them: a declared length with
    /// nothing behind it, a type no reader knows.
    pub(crate) fn entry(mut self, key: &str, typ: u32, value: Vec<u8>) -> Self {
        self.entries.push((key.to_owned(), typ, value));
        self
    }

    /// One tensor-info record.
    pub(crate) fn tensor(
        mut self,
        name: &str,
        dims: &[u64],
        element_type: u32,
        offset: u64,
    ) -> Self {
        self.tensors
            .push((name.to_owned(), dims.to_vec(), element_type, offset));
        self
    }

    /// Bytes after the tables: what a reader that stops at the key/value table never sees.
    pub(crate) fn tail(mut self, bytes: Vec<u8>) -> Self {
        self.tail = bytes;
        self
    }

    /// The whole document.
    pub(crate) fn bytes(&self) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(b"GGUF");
        out.extend_from_slice(&self.version.to_le_bytes());
        let tensors = self
            .tensor_count
            .unwrap_or_else(|| u64::try_from(self.tensors.len()).unwrap_or(u64::MAX));
        out.extend_from_slice(&tensors.to_le_bytes());
        out.extend_from_slice(&length(self.entries.len()));
        for (key, typ, value) in &self.entries {
            out.extend_from_slice(&length(key.len()));
            out.extend_from_slice(key.as_bytes());
            out.extend_from_slice(&typ.to_le_bytes());
            out.extend_from_slice(value);
        }
        for tensor in &self.tensors {
            out.extend_from_slice(&self.tensor_bytes(tensor));
        }
        out.extend_from_slice(&self.tail);
        out
    }

    /// The bytes of one tensor-info record: its name, its dimension count and dimensions (64-bit
    /// in versions 2 and 3 alike), its type and its offset.
    fn tensor_bytes(
        &self,
        (name, dims, element_type, offset): &(String, Vec<u64>, u32, u64),
    ) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(&length(name.len()));
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(&length(dims.len())[..4]);
        for dim in dims {
            out.extend_from_slice(&dim.to_le_bytes());
        }
        out.extend_from_slice(&element_type.to_le_bytes());
        out.extend_from_slice(&offset.to_le_bytes());
        out
    }

    /// The offset the key/value table ends at: the header and every entry.
    pub(crate) fn metadata_end(&self) -> usize {
        let entries: usize = self
            .entries
            .iter()
            .map(|(key, _, value)| 8 + key.len() + 4 + value.len())
            .sum();
        24 + entries
    }
}

/// The 64-bit length prefix a string field of the format carries.
fn length(len: usize) -> Vec<u8> {
    u64::try_from(len)
        .unwrap_or(u64::MAX)
        .to_le_bytes()
        .to_vec()
}

/// A document of unsigned 64-bit integers, one per key, and no tensors: the shape the
/// context-probe fixtures state. Unix-only, like the test modules that build their fixtures from
/// it; a reader test of this crate's own writes a `Gguf` document instead.
#[cfg(unix)]
pub(crate) fn synthetic_gguf(fields: &[(&str, u64)]) -> Vec<u8> {
    let mut gguf = Gguf::new();
    for (key, value) in fields {
        gguf = gguf.number(key, *value);
    }
    gguf.bytes()
}
