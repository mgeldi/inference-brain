//! An empty file, a text file named `.gguf` and a GGUF cut off inside its tensor data are
//! told apart from a whole one by the header and the tensor table alone.

use super::soundness::{FileFault, fault_of};
use crate::testkit::{Gguf, TempDir};

/// F32, ggml type 0: four bytes a value.
const F32: u32 = 0;

/// A document of two F32 tensors of 16 values each (64 bytes apiece), the second at offset 64,
/// followed by `data` bytes of tensor data after the table is padded to 32.
fn model(data: usize) -> Vec<u8> {
    let document = Gguf::new()
        .string("general.architecture", "llama")
        .tensor("token_embd.weight", &[16], F32, 0)
        .tensor("output.weight", &[16], F32, 64);
    let mut bytes = document.bytes();
    let padded = bytes.len().next_multiple_of(32);
    bytes.resize(padded + data, 0);
    bytes
}

#[test]
fn a_whole_model_has_no_fault_and_each_kind_of_bad_file_has_its_own() {
    let temp = TempDir::new("gguf-soundness");
    assert_eq!(fault_of(&temp.write("whole.gguf", model(128))), None);
    assert_eq!(
        fault_of(&temp.write("empty.gguf", Vec::<u8>::new())),
        Some(FileFault::Empty)
    );
    assert_eq!(
        fault_of(&temp.write("notes.gguf", "my notes, renamed")),
        Some(FileFault::NotGguf)
    );
    assert_eq!(
        fault_of(&temp.write("cut.gguf", model(100))),
        Some(FileFault::Truncated),
        "the second tensor ends at 128 bytes of data"
    );
    let whole = model(128);
    assert_eq!(
        fault_of(&temp.write("cut-in-table.gguf", &whole[..40])),
        Some(FileFault::Unreadable)
    );
    assert_eq!(fault_of(&temp.join("not-there.gguf")), None);
}

#[test]
fn a_renamed_lora_adapter_is_not_a_standalone_model() {
    let temp = TempDir::new("gguf-adapter-kind");
    let adapter = Gguf::new()
        .string("general.architecture", "qwen4exp")
        .string("general.type", "adapter")
        .string("adapter.type", "lora");
    assert_eq!(
        fault_of(&temp.write("my-model.gguf", adapter.bytes())),
        Some(FileFault::AdapterOnly)
    );
}
