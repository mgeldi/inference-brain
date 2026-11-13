//! The cache dimensions of a Hugging Face model folder (a vLLM or FreeToken artifact), from the
//! `config.json` beside its weights.
//!
//! A folder states no GGUF header, but its `config.json` states the same figures a header does:
//! the layers (`num_hidden_layers`), the attention heads and the key/value heads, the head size
//! (`head_dim`, else the hidden size over the heads) and the context the model was trained at
//! (`max_position_embeddings`). A multimodal folder keeps them under `text_config`. They are read
//! into [`GgufFacts`], so `launch::kv_shape` sizes the cache of a folder by the one arithmetic it
//! sizes a GGUF's by. A sliding window is not read: every layer is counted as caching the whole
//! context, which errs toward a larger cache and never toward "fits".
//!
//! Start at [`facts_of`]. A file that is not there, is larger than [`MAX_CONFIG_BYTES`], does not
//! parse, or states too little gives `None`: the row keeps the calibration. A leaf of the file
//! formats: it names no module of the crate but `gguf`.

use super::gguf::{GgufFacts, LayerCounts};
use serde::Deserialize;
use std::io::Read;
use std::path::Path;

/// The largest `config.json` read: far past any model's (a few KiB), so a stray large file is
/// not read whole.
const MAX_CONFIG_BYTES: u64 = 1024 * 1024;

/// The keys of a `config.json` this reader takes; every other key is ignored.
#[derive(Debug, Default, Deserialize)]
struct Config {
    num_hidden_layers: Option<u64>,
    num_attention_heads: Option<u64>,
    num_key_value_heads: Option<u64>,
    head_dim: Option<u64>,
    hidden_size: Option<u64>,
    max_position_embeddings: Option<u64>,
    text_config: Option<Box<Config>>,
}

/// The cache dimensions the folder at `folder` states in its `config.json`, as the facts of a
/// GGUF header; `None` when it states none.
pub(crate) fn facts_of(folder: &Path) -> Option<GgufFacts> {
    let file = std::fs::File::open(folder.join("config.json")).ok()?;
    let mut text = String::new();
    file.take(MAX_CONFIG_BYTES + 1)
        .read_to_string(&mut text)
        .ok()?;
    if u64::try_from(text.len()).unwrap_or(u64::MAX) > MAX_CONFIG_BYTES {
        return None;
    }
    let config: Config = serde_json::from_str(&text).ok()?;
    facts_of_config(config)
}

/// The facts of a parsed `config.json`: its own figures, else its `text_config`'s.
fn facts_of_config(config: Config) -> Option<GgufFacts> {
    let Config {
        num_hidden_layers,
        num_attention_heads,
        num_key_value_heads,
        head_dim,
        hidden_size,
        max_position_embeddings,
        text_config,
    } = config;
    let (Some(layers), Some(heads)) = (num_hidden_layers, num_attention_heads) else {
        return text_config.and_then(|text| facts_of_config(*text));
    };
    let head = head_dim.or_else(|| hidden_size?.checked_div(heads))?;
    Some(GgufFacts {
        context_length: max_position_embeddings,
        block_count: Some(layers),
        key_length: Some(head),
        value_length: Some(head),
        head_count: Some(LayerCounts::Shared(heads)),
        // A config without key/value heads has one per attention head (no grouping).
        head_count_kv: Some(LayerCounts::Shared(num_key_value_heads.unwrap_or(heads))),
        ..GgufFacts::default()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::TempDir;

    fn folder_with(text: &str) -> TempDir {
        let temp = TempDir::new("hf-config");
        std::fs::write(temp.path().join("config.json"), text).expect("a config");
        temp
    }

    #[test]
    fn a_folder_states_the_figures_of_its_cache_as_a_header_would() {
        let temp = folder_with(
            r#"{"num_hidden_layers": 36, "num_attention_heads": 32, "num_key_value_heads": 8,
                "head_dim": 128, "hidden_size": 2560, "max_position_embeddings": 40960}"#,
        );
        let facts = facts_of(temp.path()).expect("the config states a shape");
        assert_eq!(facts.block_count, Some(36));
        assert_eq!(facts.head_count_kv, Some(LayerCounts::Shared(8)));
        assert_eq!(facts.context_length, Some(40960));
        assert_eq!(facts.key_length, Some(128));
    }

    #[test]
    fn the_head_size_falls_back_to_the_width_and_a_text_config_is_read() {
        let temp = folder_with(
            r#"{"model_type": "vision", "text_config": {"num_hidden_layers": 2,
                "num_attention_heads": 8, "hidden_size": 512}}"#,
        );
        let facts = facts_of(temp.path()).expect("the text config states a shape");
        assert_eq!(facts.key_length, Some(64));
        assert_eq!(facts.head_count_kv, Some(LayerCounts::Shared(8)));
    }

    #[test]
    fn a_folder_without_a_config_that_says_enough_states_nothing() {
        let empty = TempDir::new("hf-config-none");
        assert!(facts_of(empty.path()).is_none());
        assert!(facts_of(folder_with("not json").path()).is_none());
        assert!(facts_of(folder_with(r#"{"num_hidden_layers": 2}"#).path()).is_none());
    }
}
