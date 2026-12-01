//! Native context length from the `meta.gguf_kv` object of a Basalt v2 model pack.
//! The fixed-size section directory points straight to the JSON. Tensor sections stay on disk.

use super::gguf::GgufFacts;
use serde::de::{IgnoredAny, MapAccess, Visitor};
use serde::{Deserialize, Deserializer};
use std::fmt;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

const HEADER_BYTES: u64 = 65_536;
const SECTION_ALIGNMENT: u64 = 2 * 1024 * 1024;
const MAX_SECTIONS: u32 = 511;
// The Inkling pack includes tokenizer metadata in this section (about 8 MiB).
const MAX_META_BYTES: u64 = 32 * 1024 * 1024;

#[derive(Deserialize)]
struct Meta {
    #[serde(deserialize_with = "context_fields")]
    gguf_kv: GgufFacts,
}

/// An unreadable or unsupported pack leaves the model ceiling unknown.
pub(crate) fn facts_of(path: &Path) -> Option<GgufFacts> {
    let mut file = File::open(path).ok()?;
    let stat = file.metadata().ok()?;
    if !stat.is_file() {
        return None;
    }
    let size = seek_meta(&mut file, stat.len())?;
    let mut bytes = vec![0; usize::try_from(size).ok()?];
    file.read_exact(&mut bytes).ok()?;
    let meta: Meta = serde_json::from_slice(&bytes).ok()?;
    meta.gguf_kv.context_length?;
    Some(meta.gguf_kv)
}

fn seek_meta(file: &mut File, file_size: u64) -> Option<u64> {
    let mut header = [0; 64];
    file.read_exact(&mut header).ok()?;
    if &header[..8] != b"BASALTMF" || header[8..12] != 2u32.to_le_bytes() {
        return None;
    }
    let count = u32::from_le_bytes(header[12..16].try_into().ok()?);
    if count > MAX_SECTIONS || file_size < HEADER_BYTES {
        return None;
    }
    for _ in 0..count {
        let mut section = [0; 128];
        file.read_exact(&mut section).ok()?;
        if !section.starts_with(b"meta\0") {
            continue;
        }
        let offset = u64::from_le_bytes(section[64..72].try_into().ok()?);
        let size = u64::from_le_bytes(section[72..80].try_into().ok()?);
        if offset < HEADER_BYTES
            || !offset.is_multiple_of(SECTION_ALIGNMENT)
            || size > MAX_META_BYTES
            || offset.checked_add(size)? > file_size
        {
            return None;
        }
        file.seek(SeekFrom::Start(offset)).ok()?;
        return Some(size);
    }
    None
}

fn context_fields<'de, D: Deserializer<'de>>(reader: D) -> Result<GgufFacts, D::Error> {
    reader.deserialize_map(ContextFields)
}

struct ContextFields;

impl<'de> Visitor<'de> for ContextFields {
    type Value = GgufFacts;

    fn expecting(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        out.write_str("a GGUF metadata object")
    }

    fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Self::Value, A::Error> {
        let mut facts = GgufFacts::default();
        let mut length = None;
        while let Some(key) = map.next_key::<&str>()? {
            match key {
                "general.architecture" => facts.architecture = Some(map.next_value()?),
                "general.name" => facts.name = Some(map.next_value()?),
                key if key.ends_with(".context_length") && length.is_some() => {
                    return Err(serde::de::Error::custom("ambiguous context length"));
                }
                key if key.ends_with(".context_length") => {
                    let tokens: u32 = map.next_value()?;
                    length = key
                        .strip_suffix(".context_length")
                        .map(|arch| (arch, tokens));
                }
                _ => {
                    map.next_value::<IgnoredAny>()?;
                }
            }
        }
        let arch = facts.architecture.as_deref();
        // Hy4's converter keeps the checkpoint's prefix on the geometry.
        let prefix = if arch == Some("hy4flash") {
            Some("hy_v4_flash")
        } else {
            arch
        };
        facts.context_length = length
            .filter(|(field, tokens)| {
                *tokens > 0 && (Some(*field) == arch || Some(*field) == prefix)
            })
            .map(|(_, tokens)| u64::from(tokens));
        Ok(facts)
    }
}
