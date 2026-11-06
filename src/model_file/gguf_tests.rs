//! The bounded GGUF reader: what it reads out of a document, the caps it holds an untrusted file
//! to, how short a read has to be to be an error, and how far it goes into a file it was not
//! asked about.

use super::gguf::{
    GgufError, GgufFacts, LayerCounts, MAX_ARRAY_ELEMENTS, MAX_TENSORS, Want, read, read_counted,
    read_from, weights_of_shards,
};
use crate::testkit::gguf::{
    ARRAY, BOOL, FLOAT32, FLOAT64, INT8, INT16, INT32, INT64, STRING, UINT8, UINT16, UINT32, UINT64,
};
use crate::testkit::{Gguf, TempDir, measured};
use std::fs;
use std::io::{BufRead, BufReader, Cursor, Read};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

/// The document the reader is checked against: the metadata both callers use, the MTP key, and
/// two tensors, one of them the MTP head.
fn document() -> Gguf {
    Gguf::new()
        .string("general.architecture", "qwen35")
        .number("qwen35.context_length", 262_144)
        .number("qwen35.block_count", 96)
        .number("qwen35.embedding_length", 4_096)
        .number("qwen35.attention.key_length", 128)
        .number("qwen35.attention.value_length", 128)
        .number("qwen35.attention.head_count", 32)
        .number("qwen35.attention.head_count_kv", 8)
        .number("qwen35.nextn_predict_layers", 1)
        .tensor("blk.0.attn_q.weight", &[4_096, 4_096], UINT16, 0)
        .tensor("blk.0.nextn.predict.weight", &[4_096, 4_096], UINT16, 4_096)
}

/// The reader over `document`, as far as `want` asks.
fn facts_from(document: &Gguf, want: Want) -> Result<GgufFacts, GgufError> {
    let bytes = document.bytes();
    read_from(&mut BufReader::new(bytes.as_slice()), want)
}

/// A document followed by endless zeroes: the bytes behind a length the file declared.
fn facts_past(document: &Gguf, want: Want) -> Result<GgufFacts, GgufError> {
    let source = Cursor::new(document.bytes()).chain(Zeroes);
    read_from(&mut BufReader::with_capacity(64 * 1024, source), want)
}

#[test]
fn the_reader_reads_the_header_and_the_metadata_it_uses() {
    let facts = facts_from(&document(), Want::Metadata).expect("the fixture parses");

    assert_eq!(facts.architecture.as_deref(), Some("qwen35"));
    assert_eq!(facts.context_length, Some(262_144));
    assert_eq!(facts.block_count, Some(96));
    assert_eq!(facts.embedding_length, Some(4_096));
    assert_eq!(facts.key_length, Some(128));
    assert_eq!(facts.value_length, Some(128));
    assert_eq!(facts.head_count, Some(LayerCounts::one(32)));
    assert_eq!(facts.head_count_kv, Some(LayerCounts::one(8)));
    assert_eq!(facts.nextn_predict_layers, Some(1));
    assert_eq!(
        facts.nextn_tensor, None,
        "the key/value table is the whole of what was asked for"
    );
}

#[test]
fn a_field_of_every_integer_width_is_read_and_the_fields_no_caller_uses_are_skipped() {
    let facts = facts_from(
        &Gguf::new()
            .integer("qwen35.attention.head_count", UINT8, 64)
            .integer("qwen35.attention.head_count_kv", INT8, 8)
            .integer("qwen35.embedding_length", UINT16, 4_096)
            .integer("qwen35.block_count", INT16, 96)
            .integer("qwen35.context_length", UINT32, 262_144)
            .integer("qwen35.attention.key_length", INT64, 128)
            .entry("qwen35.rope_freq_base", BOOL, vec![1])
            .entry("qwen35.rope_freq_scale", FLOAT64, vec![0; 8])
            .array(
                "tokens",
                STRING,
                2,
                b"\x02\x00\x00\x00\x00\x00\x00\x00ab\x02\x00\x00\x00\x00\x00\x00\x00cd",
            )
            .string("general.file_type", "q8_0"),
        Want::Metadata,
    )
    .expect("the widths parse");

    assert_eq!(facts.head_count, Some(LayerCounts::one(64)));
    assert_eq!(facts.head_count_kv, Some(LayerCounts::one(8)));
    assert_eq!(facts.embedding_length, Some(4_096));
    assert_eq!(facts.block_count, Some(96));
    assert_eq!(facts.context_length, Some(262_144));
    assert_eq!(facts.key_length, Some(128));
}

#[test]
fn a_negative_integer_an_unknown_type_and_a_bad_version_are_typed_errors() {
    let negative = facts_from(
        &Gguf::new().integer("qwen35.block_count", INT8, -1),
        Want::Metadata,
    )
    .unwrap_err();
    assert!(
        matches!(negative, GgufError::NegativeInteger(-1)),
        "{negative:?}"
    );

    // An unknown type behind a key no reader uses is refused when its value is stepped over.
    let typ = facts_from(
        &Gguf::new().entry("qwen35.unused_field", 42, vec![0]),
        Want::Metadata,
    )
    .unwrap_err();
    assert!(
        matches!(typ, GgufError::UnsupportedMetadataType(42)),
        "{typ:?}"
    );

    let version = facts_from(&Gguf::new().version(1), Want::Metadata).unwrap_err();
    assert!(
        matches!(version, GgufError::UnsupportedVersion(1)),
        "{version:?}"
    );

    let magic = read_from(&mut BufReader::new(b"nope".as_slice()), Want::Metadata).unwrap_err();
    assert!(matches!(magic, GgufError::NotGguf), "{magic:?}");
}

#[test]
fn every_hard_cap_is_a_typed_error() {
    // A string that declares two gibibytes (and one that declares more than a file can hold), an
    // array that declares more than 16 Mi elements, a header that declares more than 1 Mi
    // tensors, and a table that runs past 128 MiB.
    let two_gibibytes = Gguf::new().entry(
        "general.architecture",
        STRING,
        (2u64 << 30).to_le_bytes().to_vec(),
    );
    let endless_string = Gguf::new().entry(
        "general.architecture",
        STRING,
        u64::MAX.to_le_bytes().to_vec(),
    );
    let huge_array = Gguf::new().array("tokens", UINT64, MAX_ARRAY_ELEMENTS + 1, &[]);
    let many_tensors = Gguf::new().tensor_count(MAX_TENSORS + 1);
    // One array of 16 Mi 64-bit elements: with the header it passes the 128 MiB bound of the
    // header and the key/value table, and the reader refuses it before it reads a byte of it.
    let big_table = Gguf::new().array("tokens", UINT64, MAX_ARRAY_ELEMENTS, &[]);

    for (name, document) in [("2 GiB", &two_gibibytes), ("u64::MAX", &endless_string)] {
        let string = facts_from(document, Want::Metadata).unwrap_err();
        assert!(
            matches!(string, GgufError::StringTooLarge),
            "a string of {name}: {string:?}"
        );
    }
    let array = facts_from(&huge_array, Want::Metadata).unwrap_err();
    assert!(
        matches!(array, GgufError::ArrayTooLarge { .. }),
        "a 17 Mi-element array: {array:?}"
    );
    let tensors = facts_from(&many_tensors, Want::Metadata).unwrap_err();
    assert!(
        matches!(tensors, GgufError::TensorCountTooLarge { .. }),
        "a 1 Mi+1 tensor count: {tensors:?}"
    );
    let table = facts_past(&big_table, Want::Metadata).unwrap_err();
    assert!(
        matches!(table, GgufError::MetadataTooLarge { .. }),
        "a 128 MiB key/value table: {table:?}"
    );
}

#[test]
fn a_declared_length_never_sizes_an_allocation() {
    // The 2 GiB string, measured: the cap is checked before the bytes. A reader that sized a
    // buffer from the declared length would ask for 2 GiB (and for 16 EiB, the second case).
    for declared in [2u64 << 30, u64::MAX] {
        let document = Gguf::new().entry(
            "general.architecture",
            STRING,
            declared.to_le_bytes().to_vec(),
        );
        let (answer, peak) = measured(move || facts_from(&document, Want::Metadata));

        assert!(
            matches!(answer.unwrap_err(), GgufError::StringTooLarge),
            "the declared length {declared} was not refused"
        );
        assert!(
            peak < 64 * 1024,
            "the reader allocated {peak} bytes for a declared string of {declared} bytes"
        );
    }
}

#[test]
fn a_per_layer_array_of_the_cap_size_is_folded_and_never_held() {
    // The array cap is 16 Mi elements. Held one `u64` per element — the widest the reader
    // allows — a file that states two of them (the heads and the key/value heads) is 128 MiB of
    // vector each, and a third when a key repeats. All a consumer of a head count asks for is the
    // one number the layers agree on, so that is all the reader keeps: the array is folded while
    // its elements are read.
    let elements = usize::try_from(MAX_ARRAY_ELEMENTS).expect("the cap fits a 64-bit usize");
    let document = Gguf::new()
        .string("general.architecture", "hybrid")
        .array(
            "hybrid.attention.head_count",
            UINT8,
            MAX_ARRAY_ELEMENTS,
            &vec![16u8; elements],
        )
        .array(
            "hybrid.attention.head_count_kv",
            UINT8,
            MAX_ARRAY_ELEMENTS,
            &vec![4u8; elements],
        );
    // The document is built outside the measured window: the reader's own allocations are the
    // number, not the fixture it reads.
    let bytes = document.bytes();

    let (answer, peak) =
        measured(move || read_from(&mut BufReader::new(bytes.as_slice()), Want::Metadata));

    let facts = answer.expect("two arrays of the cap size read");
    assert_eq!(
        facts.head_count.as_ref().map(|counts| counts.shared()),
        Some(Some(16))
    );
    assert_eq!(
        facts.head_count_kv.as_ref().map(|counts| counts.shared()),
        Some(Some(4))
    );
    assert!(
        peak < 64 * 1024,
        "the reader allocated {peak} bytes for two per-layer arrays of {} elements",
        MAX_ARRAY_ELEMENTS
    );
    // The same proof, in the type: the facts of a file hold a summary of a head count, never the
    // elements of one.
    let size = std::mem::size_of::<LayerCounts>();
    assert!(
        size <= 16,
        "a head count is {size} bytes, the array it folds is not in it"
    );
}

#[test]
fn a_document_cut_short_is_a_typed_error_at_every_length() {
    let bytes = document().bytes();
    assert!(facts_from(&document(), Want::TensorNames).is_ok());

    for length in 0..bytes.len() {
        let error = read_from(
            &mut BufReader::new(bytes[..length].to_vec().as_slice()),
            Want::TensorNames,
        )
        .expect_err("a file cut at {length} parsed");
        assert!(
            matches!(error, GgufError::UnexpectedEof),
            "a file cut at {length} reads as {error:?}"
        );
    }
}

/// A reader that counts the bytes the `BufReader` above it pulls out of the document.
#[derive(Clone)]
struct Counted {
    inner: Cursor<Vec<u8>>,
    pulled: Arc<AtomicU64>,
}

impl Read for Counted {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let taken = self.inner.read(buf)?;
        self.pulled
            .fetch_add(u64::try_from(taken).unwrap_or(u64::MAX), Ordering::Relaxed);
        Ok(taken)
    }
}

impl BufRead for Counted {
    fn fill_buf(&mut self) -> std::io::Result<&[u8]> {
        let available = self.inner.fill_buf()?;
        self.pulled.fetch_add(
            u64::try_from(available.len()).unwrap_or(u64::MAX),
            Ordering::Relaxed,
        );
        Ok(available)
    }

    fn consume(&mut self, amount: usize) {
        self.inner.consume(amount);
    }
}

/// A reader of zeroes with no end, filled a block at a time.
struct Zeroes;

static ZERO_BLOCK: [u8; 64 * 1024] = [0; 64 * 1024];

impl Read for Zeroes {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = buf.len().min(ZERO_BLOCK.len());
        buf[..n].copy_from_slice(&ZERO_BLOCK[..n]);
        Ok(n)
    }
}

impl BufRead for Zeroes {
    fn fill_buf(&mut self) -> std::io::Result<&[u8]> {
        Ok(&ZERO_BLOCK)
    }

    fn consume(&mut self, _amount: usize) {}
}

#[test]
fn the_reader_stops_at_the_key_value_table_when_tensor_names_are_not_asked() {
    let document = document();
    let bytes = document.bytes();
    let bound = u64::try_from(document.metadata_end() + 64).expect("a small fixture");

    let pulled = Arc::new(AtomicU64::new(0));
    let counting = Counted {
        inner: Cursor::new(bytes.clone()),
        pulled: Arc::clone(&pulled),
    };
    let facts = read_from(&mut BufReader::with_capacity(64, counting), Want::Metadata)
        .expect("the metadata reads");
    let stopped = pulled.load(Ordering::Relaxed);
    assert_eq!(facts.nextn_tensor, None);
    assert!(
        stopped <= bound,
        "the reader pulled {stopped} bytes for a key/value table that ends at {}",
        document.metadata_end()
    );

    // Asked for the names, the same reader goes past that bound: the bound measures a real
    // difference and not a document the reader never looked at.
    let pulled = Arc::new(AtomicU64::new(0));
    let counting = Counted {
        inner: Cursor::new(bytes),
        pulled: Arc::clone(&pulled),
    };
    let facts = read_from(
        &mut BufReader::with_capacity(64, counting),
        Want::TensorNames,
    )
    .expect("the names read");
    assert_eq!(facts.nextn_tensor, Some(true));
    let named = pulled.load(Ordering::Relaxed);
    assert!(
        named > bound,
        "the reader stopped at the key/value table, {named} bytes, when the names were asked for"
    );
}

#[test]
fn the_tensor_names_witness_an_mtp_head_only_when_they_are_read() {
    let with = Gguf::new().tensor("blk.0.nextn.predict.weight", &[8, 8], UINT16, 0);
    let facts = facts_from(&with, Want::TensorNames).expect("the names parse");
    assert_eq!(facts.nextn_tensor, Some(true));

    let without = Gguf::new().tensor("blk.0.attn_q.weight", &[8, 8], UINT16, 0);
    let facts = facts_from(&without, Want::TensorNames).expect("the names parse");
    assert_eq!(facts.nextn_tensor, Some(false));

    let facts = facts_from(&with, Want::Metadata).expect("the metadata parses");
    assert_eq!(facts.nextn_tensor, None, "names not read is unknown");
}

#[test]
fn a_version_two_document_reads_with_sixty_four_bit_dimensions() {
    // ggml's `gguf.cpp` reads an `int64_t` for every dimension of every version it accepts, so a
    // v2 file's second record starts after 8-byte dimensions: read as 4-byte ones, the first
    // record would swallow half of the second and the walk would end in an error.
    const F16: u32 = 1;
    let document = Gguf::new()
        .version(2)
        .tensor("blk.0.nextn.predict.weight", &[8, 8], F16, 0)
        .tensor("blk.1.attn_q.weight", &[8, 8], F16, 128);

    let facts = facts_from(&document, Want::TensorNames).expect("a version 2 file parses");

    assert_eq!(facts.nextn_tensor, Some(true));
    assert_eq!(facts.context_length, None);
    let weights = facts_from(&document, Want::TensorWeights).expect("a version 2 file weighs");
    assert_eq!(
        weights.weights.map(|w| w.tensors),
        Some(2),
        "both records are read in full"
    );
}

#[test]
fn a_two_gibibyte_artifact_is_read_as_far_as_its_metadata() {
    // BC-093-2: the probe reads the metadata of a model file, not the file.
    let temp = TempDir::new("model-file-bounded");
    let document = document().tail(vec![0u8; 4 * 1024]);
    let path = temp.write("models/big.gguf", document.bytes());
    let file = fs::OpenOptions::new()
        .write(true)
        .open(&path)
        .expect("open the artifact");
    file.set_len(2 << 30).expect("size the artifact at 2 GiB");
    drop(file);

    let (facts, pulled) =
        read_counted(&path, Want::Metadata).expect("the metadata of the artifact");

    assert_eq!(facts.context_length, Some(262_144));
    assert_eq!(facts.key_length, Some(128));
    assert!(
        pulled <= 64 * 1024,
        "the reader pulled {pulled} bytes out of a 2 GiB file"
    );
    assert_eq!(
        read(&path, Want::Metadata)
            .expect("the same file reads")
            .context_length,
        Some(262_144)
    );
}

/// The document of a model with per-layer head counts: 8 layers, every fourth one attends.
fn hybrid(head_count_type: u32) -> Gguf {
    Gguf::new()
        .string("general.architecture", "hybrid")
        .number("hybrid.context_length", 4_096)
        .integers(
            "hybrid.attention.head_count",
            head_count_type,
            &[0, 0, 0, 16, 0, 0, 0, 16],
        )
        .number("hybrid.block_count", 8)
        .integers(
            "hybrid.attention.head_count_kv",
            head_count_type,
            &[0, 0, 0, 4, 0, 0, 0, 4],
        )
        .number("hybrid.embedding_length", 2_048)
}

#[test]
fn a_per_layer_head_count_is_folded_and_the_fields_around_it_still_are() {
    // The head counts of a hybrid or sliding-window model are arrays (llama.cpp reads them with
    // `get_key_or_arr`): a legal shape, never a reason for the read to fail. The reader keeps the
    // number the layers that attend agree on, which is all its consumers ask.
    for width in [UINT8, INT8, UINT16, INT16, UINT32, INT32, UINT64, INT64] {
        let facts = facts_from(&hybrid(width), Want::Metadata)
            .unwrap_or_else(|error| panic!("array of type {width}: {error:?}"));

        assert_eq!(
            facts.head_count,
            Some(LayerCounts::per_layer(vec![0, 0, 0, 16, 0, 0, 0, 16])),
            "type {width}"
        );
        assert_eq!(
            facts.head_count_kv,
            Some(LayerCounts::per_layer(vec![0, 0, 0, 4, 0, 0, 0, 4])),
            "type {width}"
        );
        // What was stated before and after the arrays is read as ever.
        assert_eq!(facts.context_length, Some(4_096), "type {width}");
        assert_eq!(facts.block_count, Some(8), "type {width}");
        assert_eq!(facts.embedding_length, Some(2_048), "type {width}");
    }
}

#[test]
fn layers_share_a_head_count_only_when_every_layer_with_attention_agrees() {
    assert_eq!(LayerCounts::one(32).shared(), Some(32));
    assert_eq!(
        LayerCounts::per_layer(vec![0, 16, 0, 16, 16]).shared(),
        Some(16),
        "layers without attention state 0 and take no part"
    );
    assert_eq!(LayerCounts::per_layer(vec![16, 8, 16]).shared(), None);
    assert_eq!(LayerCounts::per_layer(vec![0, 0]).shared(), None);
    assert_eq!(LayerCounts::one(0).shared(), None);
    assert_eq!(LayerCounts::per_layer(Vec::new()).shared(), None);
}

#[test]
fn a_lenient_field_of_a_shape_the_reader_does_not_know_is_unknown_and_the_rest_reads() {
    // The head counts and the MTP key are read for the file rules only: the context probe never
    // read them, so a value it would have stepped over must not fail the read.
    let document = Gguf::new()
        .entry(
            "odd.attention.head_count",
            FLOAT32,
            8.0_f32.to_le_bytes().to_vec(),
        )
        .string("odd.attention.head_count_kv", "eight")
        .integer("odd.nextn_predict_layers", INT32, -1)
        .array("odd.attention.head_count_kv", FLOAT32, 2, &[0; 8])
        .integers("odd.attention.head_count", INT32, &[8, -8])
        .array("odd.nextn_predict_layers", UINT32, 1, &1u32.to_le_bytes())
        .number("odd.block_count", 12)
        .number("odd.attention.key_length", 64);

    let facts = facts_from(&document, Want::Metadata).expect("nothing here is an error");

    assert_eq!(facts.head_count, None);
    assert_eq!(facts.head_count_kv, None);
    assert_eq!(facts.nextn_predict_layers, None);
    assert_eq!(facts.block_count, Some(12));
    assert_eq!(facts.key_length, Some(64));
}

#[test]
fn a_key_that_leaves_its_fact_unknown_does_not_erase_what_another_key_stated() {
    let document = Gguf::new()
        .number("llm.attention.head_count", 32)
        .string("other.attention.head_count", "unknown shape");

    let facts = facts_from(&document, Want::Metadata).expect("both parse");

    assert_eq!(facts.head_count, Some(LayerCounts::one(32)));
}

#[test]
fn a_strict_field_that_is_not_an_integer_is_still_an_error() {
    // The five fields the context probe read before the reader moved are strict, so the probe
    // sees what it always saw: an array there is an error, not a skipped field.
    for key in [
        "qwen35.context_length",
        "qwen35.block_count",
        "qwen35.embedding_length",
        "qwen35.attention.key_length",
        "qwen35.attention.value_length",
    ] {
        let document = Gguf::new().integers(key, INT32, &[1, 2]);
        let error = facts_from(&document, Want::Metadata).unwrap_err();
        assert!(
            matches!(error, GgufError::UnsupportedIntegerType(9)),
            "{key}: {error:?}"
        );
    }
}

#[test]
fn a_name_of_the_architecture_that_is_not_a_string_is_unknown_and_stepped_over() {
    let document = Gguf::new()
        .integer("general.architecture", INT32, 7)
        .number("qwen35.block_count", 96);

    let facts = facts_from(&document, Want::Metadata).expect("the table still parses");

    assert_eq!(facts.architecture, None);
    assert_eq!(facts.block_count, Some(96));
}

#[test]
fn an_array_of_fixed_width_elements_is_stepped_over_whole_and_the_next_field_reads() {
    for (element, width) in [
        (UINT8, 1),
        (INT8, 1),
        (BOOL, 1),
        (UINT16, 2),
        (INT16, 2),
        (UINT32, 4),
        (INT32, 4),
        (FLOAT32, 4),
        (UINT64, 8),
        (INT64, 8),
        (FLOAT64, 8),
    ] {
        let body = vec![0xAB; 1_000 * width];
        let document = Gguf::new()
            .array("tokenizer.ggml.scores", element, 1_000, &body)
            .number("qwen35.block_count", 96);

        let facts = facts_from(&document, Want::Metadata)
            .unwrap_or_else(|error| panic!("an array of type {element}: {error:?}"));

        assert_eq!(facts.block_count, Some(96), "type {element}");
    }
    // A string array carries a length per element.
    let strings = Gguf::new()
        .array(
            "tokenizer.ggml.tokens",
            STRING,
            2,
            b"\x01\x00\x00\x00\x00\x00\x00\x00a\x02\x00\x00\x00\x00\x00\x00\x00bc",
        )
        .number("qwen35.block_count", 7);
    assert_eq!(
        facts_from(&strings, Want::Metadata).unwrap().block_count,
        Some(7)
    );
}

#[test]
fn an_array_whose_elements_the_reader_cannot_step_over_is_a_typed_error() {
    // An empty array states no element, so its element type is never looked at; one element of an
    // unknown type, or of the array type (nested), is refused; a short body is a short file.
    let empty = Gguf::new()
        .array("odd", 42, 0, &[])
        .number("qwen35.block_count", 3);
    assert_eq!(
        facts_from(&empty, Want::Metadata).unwrap().block_count,
        Some(3)
    );

    for element in [42, ARRAY] {
        let error = facts_from(
            &Gguf::new().array("odd", element, 1, &[0; 8]),
            Want::Metadata,
        )
        .unwrap_err();
        assert!(
            matches!(error, GgufError::UnsupportedMetadataType(typ) if typ == element),
            "{error:?}"
        );
    }

    let cut = Gguf::new().array("odd", UINT32, 100, &[0; 8]);
    let error = facts_from(&cut, Want::Metadata).unwrap_err();
    assert!(matches!(error, GgufError::UnexpectedEof), "{error:?}");
}

/// The ggml types the tests weigh with: F16 (2 bytes a value), Q2_0 (id 42: 64 values in 18
/// bytes, the type a real pack stores its `ffn_down_exps` in) and IQ4_NL (id 20: 32 in 18).
const F16_TYPE: u32 = 1;
const IQ4_NL_TYPE: u32 = 20;
const Q2_0_TYPE: u32 = 42;

#[test]
fn the_expert_count_the_metadata_states_is_read_with_its_architecture_prefix() {
    let with = Gguf::new().number("llama.expert_count", 512);
    let facts = facts_from(&with, Want::Metadata).expect("parses");
    assert_eq!(facts.expert_count, Some(512));
    // The counts beside it are other facts: used, shared and grouped experts are not the count.
    let others = Gguf::new()
        .number("llama.expert_used_count", 10)
        .number("llama.expert_shared_count", 1)
        .number("llama.expert_group_count", 8);
    let facts = facts_from(&others, Want::Metadata).expect("parses");
    assert_eq!(facts.expert_count, None);
}

#[test]
fn a_q2_0_expert_and_a_per_layer_table_are_weighed_into_their_own_parts() {
    // 512 experts of 2048 rows of 512 values at Q2_0, a dense matrix, and a table of 1000 rows of
    // 4096 values at IQ4_NL, the shapes of a real pack's `ffn_down_exps` and PLE table.
    let document = Gguf::new()
        .number("llama.expert_count", 512)
        .tensor(
            "blk.0.ffn_down_exps.weight",
            &[512, 2_048, 512],
            Q2_0_TYPE,
            0,
        )
        .tensor("token_embd.weight", &[1_024, 1_024], F16_TYPE, 0)
        .tensor(
            "per_layer_token_embd.weight",
            &[4_096, 1_000],
            IQ4_NL_TYPE,
            0,
        );
    let facts = facts_from(&document, Want::TensorWeights).expect("parses");
    let weights = facts.weights.expect("every tensor costs a figure");
    assert_eq!(weights.expert_bytes, 512 / 64 * 18 * 2_048 * 512);
    assert_eq!(weights.dense_bytes, 1_024 * 1_024 * 2);
    assert_eq!(weights.table_bytes, 4_096 / 32 * 18 * 1_000);
    assert_eq!(weights.tensors, 3);
}

#[test]
fn a_type_the_table_lacks_leaves_the_split_unknown_and_never_a_dense_file() {
    // A tensor of a type id the table does not name: the split is `None`, which every caller
    // reads as "not judged". It is not the other tensors' sum.
    let document = Gguf::new()
        .tensor("token_embd.weight", &[1_024, 1_024], F16_TYPE, 0)
        .tensor("blk.0.ffn_down_exps.weight", &[512, 512], 99, 0);
    let facts = facts_from(&document, Want::TensorWeights).expect("parses");
    assert_eq!(facts.weights, None);
}

#[test]
fn shards_are_one_split_only_when_every_shard_weighs_and_the_experts_are_there() {
    let shard = |document: Gguf| facts_from(&document, Want::TensorWeights).expect("parses");
    let first = shard(Gguf::new().number("llama.expert_count", 8).tensor(
        "token_embd.weight",
        &[1_024, 1_024],
        F16_TYPE,
        0,
    ));
    let second = shard(Gguf::new().tensor(
        "blk.0.ffn_down_exps.weight",
        &[1_024, 1_024, 8],
        F16_TYPE,
        0,
    ));
    let both = weights_of_shards(&[first.clone(), second.clone()]).expect("two shards add up");
    assert_eq!(both.dense_bytes, 1_024 * 1_024 * 2);
    assert_eq!(both.expert_bytes, 1_024 * 1_024 * 8 * 2);
    // The experts are in the second shard, not the first: a per-shard check would refuse this.
    assert!(
        weights_of_shards(std::slice::from_ref(&first)).is_none(),
        "experts stated, none held"
    );
    // A shard the reader could not weigh leaves the whole split unknown.
    let broken = shard(Gguf::new().tensor("blk.1.ffn_down_exps.weight", &[512, 512], 99, 0));
    assert!(weights_of_shards(&[first, second, broken]).is_none());
}
