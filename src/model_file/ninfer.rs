//! Host-placeable PLE storage from a single-file NInfer v3 Qwen4 artifact.
//! The entry header points to a JSON directory followed by the aligned payload. Only the
//! directory is read. The PLE bindings name whole storage objects; their on-disk extents
//! are the part of the artifact that can be removed from the device estimate.
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::Read;
use std::path::Path;

const ENTRY_MAGIC: &[u8; 8] = b"NINFER\0\x03";
const MAX_DIRECTORY_BYTES: u64 = 8 * 1024 * 1024;
const ALIGNMENT: u64 = 4096;

#[derive(Deserialize)]
struct Directory {
    components: Components,
    files: Vec<Payload>,
    objects: Vec<Stored>,
    bindings: BTreeMap<String, Binding>,
}

#[derive(Deserialize)]
struct Components {
    text: Text,
}

#[derive(Deserialize)]
struct Text {
    config: Config,
}

#[derive(Deserialize)]
struct Config {
    model_type: String,
    architectures: Vec<String>,
    ple_layer_ids: Vec<u64>,
    ple_shard_shape: [u64; 2],
    split_ngram_parts: usize,
    num_hidden_layers: u64,
    ngram_size: u64,
    heads_per_ngram: u64,
}

#[derive(Deserialize)]
struct Payload {
    path: Option<String>,
    payload_bytes: u64,
}

#[derive(Deserialize)]
struct Stored {
    id: String,
    offset: u64,
    bytes: u64,
    kind: String,
    format: Option<String>,
    layout: Option<String>,
    shape: Option<Vec<u64>>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Binding {
    Single(Reference),
    Parts { parts: Vec<Reference> },
}

#[derive(Deserialize)]
struct Reference {
    object: String,
    range: Option<[u64; 2]>,
}

impl Binding {
    fn references(&self) -> &[Reference] {
        match self {
            Self::Single(part) => std::slice::from_ref(part),
            Self::Parts { parts } => parts,
        }
    }
}

/// Corrupt, incomplete, multi-file and unfamiliar artifacts have no priced table.
pub(crate) fn ple_bytes(path: &Path) -> Option<u64> {
    if !path.extension()?.eq_ignore_ascii_case("ninfer") || !path.is_file() {
        return None;
    }
    let mut file = File::open(path).ok()?;
    let size = file.metadata().ok()?.len();
    let mut header = [0; 32];
    file.read_exact(&mut header).ok()?;
    let length = u64::from_le_bytes(header[8..16].try_into().ok()?);
    if header[..8] != *ENTRY_MAGIC || length > MAX_DIRECTORY_BYTES {
        return None;
    }
    let start = (32 + length).next_multiple_of(ALIGNMENT);
    let payload = size.checked_sub(start)?;
    let mut bytes = vec![0; usize::try_from(length).ok()?];
    file.read_exact(&mut bytes).ok()?;
    let directory: Directory = serde_json::from_slice(&bytes).ok()?;
    directory.ple_bytes(payload)
}

impl Directory {
    fn ple_bytes(&self, payload: u64) -> Option<u64> {
        let config = &self.components.text.config;
        let [layer] = config.ple_layer_ids.as_slice() else {
            return None;
        };
        if !config.qwen4()
            || *layer >= config.num_hidden_layers
            || !matches!(self.files.as_slice(), [f] if f.path.is_none() && f.payload_bytes == payload)
        {
            return None;
        }
        let objects = self.objects_by_id(payload)?;
        let table = format!("text/layers/{layer}/ple/table");
        let parts = self.bindings.get(&table)?.references();
        if parts.len() != config.split_ngram_parts {
            return None;
        }
        let mut priced = BTreeSet::new();
        let mut total = 0u64;
        for part in parts {
            let object = objects.get(part.object.as_str())?;
            if !whole_tensor(part, object, config.ple_shard_shape)
                || !priced.insert(part.object.as_str())
            {
                return None;
            }
            total = total.checked_add(object.bytes)?;
        }
        let shared = self
            .bindings
            .iter()
            .filter(|(name, _)| *name != &table)
            .flat_map(|(_, binding)| binding.references())
            .any(|part| priced.contains(part.object.as_str()));
        (total > 0 && !shared).then_some(total)
    }

    fn objects_by_id(&self, payload: u64) -> Option<BTreeMap<&str, &Stored>> {
        let mut objects: Vec<_> = self.objects.iter().collect();
        objects.sort_unstable_by_key(|object| object.offset);
        let mut ids = BTreeMap::new();
        let mut end = 0;
        for object in objects {
            if object.offset < end || ids.insert(object.id.as_str(), object).is_some() {
                return None;
            }
            end = object.offset.checked_add(object.bytes)?;
        }
        (end <= payload).then_some(ids)
    }
}

impl Config {
    fn qwen4(&self) -> bool {
        let [arch] = self.architectures.as_slice() else {
            return false;
        };
        let family = arch
            .strip_suffix("ForCausalLM")
            .or_else(|| arch.strip_suffix("ForConditionalGeneration"));
        let kind = self
            .model_type
            .strip_suffix("_text")
            .unwrap_or(&self.model_type);
        self.ngram_size == 3
            && self.heads_per_ngram == 8
            && matches!(
                (family, kind),
                (Some("Qwen4Moe"), "qwen4_moe")
                    | (Some("Qwen4"), "qwen4")
                    | (Some("Qwen4Exp"), "qwen4_exp")
            )
    }
}

/// Mirrors the upstream row-paged NF4 geometry: 4 KiB pages and a final f32 scale.
fn whole_tensor(part: &Reference, object: &Stored, shape: [u64; 2]) -> bool {
    let [rows, width] = shape;
    if rows == 0
        || !matches!(width, 128 | 160)
        || object.shape.as_deref() != Some(&shape)
        || object.format.as_deref() != Some("nf4_g16_e4m3fn")
        || object.layout.as_deref() != Some("row_paged_g16_4k_v1")
        || object.kind != "tensor"
    {
        return false;
    }
    let rows_per_page = ALIGNMENT / (width / 2 + width / 16);
    let extent = rows
        .div_ceil(rows_per_page)
        .checked_mul(ALIGNMENT)
        .and_then(|bytes| bytes.checked_add(4));
    object.offset.is_multiple_of(ALIGNMENT)
        && extent == Some(object.bytes)
        && rows
            .checked_mul(width)
            .is_some_and(|elements| part.range.is_none_or(|range| range == [0, elements]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::TempDir;
    use serde_json::{Value, json};

    fn custom() -> Value {
        json!({
            "components":{"text":{"config":{"model_type":"qwen4_moe_text",
                "architectures":["Qwen4MoeForCausalLM"],"ple_layer_ids":[1],"num_hidden_layers":40,"ple_shard_shape":[8,128],"split_ngram_parts":1,"ngram_size":3,"heads_per_ngram":8}}},
            "files":[{"path":null,"payload_bytes":8192}],
            "objects":[{"id":"table-abc","offset":0,"bytes":4100,"kind":"tensor","shape":[8,128],"format":"nf4_g16_e4m3fn","layout":"row_paged_g16_4k_v1"}],
            "bindings":{"text/layers/1/ple/table":{"parts":[{"object":"table-abc","range":[0,1024]}]}}
        })
    }

    fn artifact(tmp: &TempDir, value: &Value) -> std::path::PathBuf {
        let directory = serde_json::to_vec(value).unwrap();
        let mut bytes = [0; 32].to_vec();
        bytes[..8].copy_from_slice(ENTRY_MAGIC);
        bytes[8..16].copy_from_slice(&(directory.len() as u64).to_le_bytes());
        bytes[16..].fill(42);
        bytes.extend(directory);
        bytes.resize(bytes.len().next_multiple_of(4096) + 8192, 0);
        tmp.write("private-name.ninfer", &bytes)
    }

    #[test]
    fn native_derivatives_price_their_own_table_without_a_filename_or_hash_match() {
        let tmp = TempDir::new("ninfer-custom-ple");
        assert_eq!(ple_bytes(&artifact(&tmp, &custom())), Some(4100));
        let mut conditional = custom();
        conditional["components"]["text"]["config"]["architectures"] =
            json!(["Qwen4MoeForConditionalGeneration"]);
        conditional["components"]["text"]["config"]["model_type"] = json!("qwen4_moe");
        assert_eq!(ple_bytes(&artifact(&tmp, &conditional)), Some(4100));
        for (pointer, replacement) in [
            (
                "/bindings/text~1layers~11~1ple~1table/parts/0/range",
                json!([1, 64]),
            ),
            ("/objects/0/offset", json!(4090)),
            ("/objects/0/layout", json!("row_scale_v1")),
            ("/objects/0/format", json!("f32")),
            ("/objects/0/bytes", json!(8000)),
            ("/components/text/config/model_type", json!("other")),
            ("/files/0/payload_bytes", json!(4096)),
        ] {
            let mut value = custom();
            *value.pointer_mut(pointer).unwrap() = replacement;
            assert_eq!(ple_bytes(&artifact(&tmp, &value)), None);
        }
        let mut shared = custom();
        shared["bindings"]["text/other"] = json!({"object":"table-abc"});
        assert_eq!(ple_bytes(&artifact(&tmp, &shared)), None);
    }
}
