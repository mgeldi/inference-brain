//! The GGUF reader: the metadata it takes from a file and from bytes that are cut short, and the
//! KV size per token it derives.
use super::error::GgufError;
use super::gguf::{GgufMetadata, kv_mib_per_token_from_metadata, read_gguf_metadata_from_bytes};
use crate::testkit::Gguf;
use crate::testkit::gguf::{FLOAT32, INT32};

#[test]
fn gguf_metadata_parser_reads_context_and_attention_dimensions() {
    let bytes = synthetic_gguf(&[
        ("qwen35.context_length", 262_144),
        ("qwen35.block_count", 96),
        ("qwen35.embedding_length", 4_096),
        ("qwen35.attention.key_length", 128),
        ("qwen35.attention.value_length", 128),
    ]);

    let metadata = read_gguf_metadata_from_bytes(&bytes).unwrap();

    assert_eq!(metadata.context_length, Some(262_144));
    assert_eq!(metadata.block_count, Some(96));
    assert_eq!(metadata.embedding_length, Some(4_096));
    assert_eq!(metadata.key_length, Some(128));
    assert_eq!(metadata.value_length, Some(128));
}

#[test]
fn gguf_metadata_parser_rejects_non_gguf_data() {
    let error = read_gguf_metadata_from_bytes(b"nope").unwrap_err();

    assert!(matches!(error, GgufError::NotGguf), "{error:?}");
    assert_eq!(error.to_string(), "not a GGUF file");
}

#[test]
fn gguf_metadata_parser_reports_a_truncated_file_at_every_length() {
    let bytes = synthetic_gguf(&[
        ("qwen35.context_length", 262_144),
        ("qwen35.block_count", 96),
    ]);
    assert!(read_gguf_metadata_from_bytes(&bytes).is_ok());

    for length in 0..bytes.len() {
        assert!(
            read_gguf_metadata_from_bytes(&bytes[..length]).is_err(),
            "a file cut at {length} bytes parsed"
        );
    }
    // Cut inside the version number: the short read keeps its message.
    let error = read_gguf_metadata_from_bytes(&bytes[..6]).unwrap_err();
    assert!(matches!(error, GgufError::UnexpectedEof), "{error:?}");
    assert_eq!(
        error.to_string(),
        "unexpected EOF while reading GGUF metadata"
    );
}

#[test]
fn gguf_signed_integers_are_read_and_a_negative_one_is_refused() {
    // One `block_count` field of GGUF integer type `typ` (1 INT8, 3 INT16, 5 INT32, 11 INT64).
    fn signed_field(typ: u32, value: &[u8]) -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"GGUF");
        bytes.extend_from_slice(&3u32.to_le_bytes());
        bytes.extend_from_slice(&0u64.to_le_bytes());
        bytes.extend_from_slice(&1u64.to_le_bytes());
        bytes.extend_from_slice(&11u64.to_le_bytes());
        bytes.extend_from_slice(b"block_count");
        bytes.extend_from_slice(&typ.to_le_bytes());
        bytes.extend_from_slice(value);
        bytes
    }
    let block_count = |typ: u32, value: &[u8]| {
        read_gguf_metadata_from_bytes(&signed_field(typ, value)).map(|m| m.block_count)
    };

    assert_eq!(block_count(1, &96_i8.to_le_bytes()).unwrap(), Some(96));
    assert_eq!(
        block_count(3, &4_096_i16.to_le_bytes()).unwrap(),
        Some(4_096)
    );
    assert_eq!(
        block_count(5, &262_144_i32.to_le_bytes()).unwrap(),
        Some(262_144)
    );
    assert_eq!(
        block_count(11, &i64::MAX.to_le_bytes()).unwrap(),
        Some(i64::MAX.unsigned_abs())
    );
    // A negative count used to read as an enormous unsigned one.
    for (typ, value) in [
        (1, (-1_i8).to_le_bytes().to_vec()),
        (3, (-2_i16).to_le_bytes().to_vec()),
        (5, i32::MIN.to_le_bytes().to_vec()),
        (11, i64::MIN.to_le_bytes().to_vec()),
    ] {
        let error = block_count(typ, &value).unwrap_err();
        assert!(matches!(error, GgufError::NegativeInteger(_)), "{error:?}");
    }
    assert_eq!(
        block_count(5, &(-7_i32).to_le_bytes())
            .unwrap_err()
            .to_string(),
        "metadata integer field is negative: -7"
    );
}

#[test]
fn kv_mib_per_token_uses_metadata_dimensions_and_cache_types() {
    let metadata = GgufMetadata {
        context_length: Some(262_144),
        block_count: Some(96),
        embedding_length: Some(4_096),
        key_length: Some(128),
        value_length: Some(128),
        ..GgufMetadata::default()
    };

    let mib = kv_mib_per_token_from_metadata(&metadata, "K=q8_0,V=turbo4").unwrap();

    assert!(mib > 0.017 && mib < 0.018);
}

/// The pre-move reader (`src/context_probe/gguf.rs` before the shared reader) read five fields and
/// stepped over every other one by its type, so a file whose `head_count` and `head_count_kv` are
/// per-layer **arrays** (a hybrid or sliding-window model writes them so) gave the probe the five
/// fields and nothing else. The shared reader must give the probe exactly that: an array there is a
/// legal shape, never a reason for the whole read to fail and the estimate to fall back.
#[test]
fn per_layer_head_counts_leave_the_probe_the_values_the_old_reader_gave_it() {
    // 48 layers: every fourth one attends with 16 heads, the others have none (0).
    let heads: Vec<i64> = (0..48)
        .map(|layer| if layer % 4 == 3 { 16 } else { 0 })
        .collect();
    let kv_heads: Vec<i64> = (0..48)
        .map(|layer| if layer % 4 == 3 { 8 } else { 0 })
        .collect();
    let arrays = Gguf::new()
        .string("general.architecture", "hybrid")
        .integers("hybrid.attention.head_count", INT32, &heads)
        .number("hybrid.context_length", 262_144)
        .number("hybrid.block_count", 48)
        .integers("hybrid.attention.head_count_kv", INT32, &kv_heads)
        .number("hybrid.embedding_length", 5_376)
        .number("hybrid.attention.key_length", 256)
        .number("hybrid.attention.value_length", 256)
        .integers("hybrid.attention.layer_pattern", INT32, &kv_heads);
    // The same file with no head counts at all: what the old reader made of both.
    let plain = Gguf::new()
        .string("general.architecture", "hybrid")
        .number("hybrid.context_length", 262_144)
        .number("hybrid.block_count", 48)
        .number("hybrid.embedding_length", 5_376)
        .number("hybrid.attention.key_length", 256)
        .number("hybrid.attention.value_length", 256);

    let metadata = read_gguf_metadata_from_bytes(&arrays.bytes()).expect("the arrays are legal");

    let old = GgufMetadata {
        context_length: Some(262_144),
        block_count: Some(48),
        embedding_length: Some(5_376),
        key_length: Some(256),
        value_length: Some(256),
        ..GgufMetadata::default()
    };
    assert_eq!(metadata, old);
    assert_eq!(read_gguf_metadata_from_bytes(&plain.bytes()).unwrap(), old);
    // The estimate the old reader's values gave: 48 layers of (256 + 256) one-byte values, in MiB.
    assert_eq!(
        kv_mib_per_token_from_metadata(&metadata, "K=q8_0,V=q8_0"),
        Some(48.0 * (256.0 + 256.0) / 1_048_576.0)
    );
}

/// A head count of a type the old reader would have stepped over (a float, say) is no failure of
/// the probe either: the old reader never looked at it.
#[test]
fn a_head_count_of_a_type_the_probe_never_read_is_skipped_as_before() {
    let document = Gguf::new()
        .entry(
            "odd.attention.head_count",
            FLOAT32,
            8.0_f32.to_le_bytes().to_vec(),
        )
        .string("odd.attention.head_count_kv", "eight")
        .integer("odd.nextn_predict_layers", INT32, -1)
        .number("odd.block_count", 12)
        .number("odd.attention.key_length", 64);

    let metadata = read_gguf_metadata_from_bytes(&document.bytes()).expect("nothing here is read");

    assert_eq!(metadata.block_count, Some(12));
    assert_eq!(metadata.key_length, Some(64));
}

/// The synthetic document, built by `testkit::gguf` and named as this module's users take it.
pub(super) fn synthetic_gguf(fields: &[(&str, u64)]) -> Vec<u8> {
    crate::testkit::synthetic_gguf(fields)
}
