//! The quantisation a GGUF file states, in the name a person knows it by (`Q5_K_M`).
//!
//! The file's header carries `general.file_type`, llama.cpp's `llama_ftype` enumeration: the mix
//! of tensor types the converter or `llama-quantize` wrote. [`name_of`] turns that number into the
//! name, `None` for a number this table does not know (a type of a later llama.cpp, or one of the
//! retired values 4 to 6): a registration then keeps the quant it was given, and never invents
//! one. [`of_file`] is the whole read, from a path.
//!
//! The table is `enum llama_ftype` of `include/llama.h`, the names without the `MOSTLY_` prefix.

use super::gguf::{self, Want};
use std::path::Path;

/// The name of `file_type` (`general.file_type`), `None` for a number the table does not know.
pub(crate) fn name_of(file_type: u32) -> Option<&'static str> {
    Some(match file_type {
        0 => "F32",
        1 => "F16",
        2 => "Q4_0",
        3 => "Q4_1",
        7 => "Q8_0",
        8 => "Q5_0",
        9 => "Q5_1",
        10 => "Q2_K",
        11 => "Q3_K_S",
        12 => "Q3_K_M",
        13 => "Q3_K_L",
        14 => "Q4_K_S",
        15 => "Q4_K_M",
        16 => "Q5_K_S",
        17 => "Q5_K_M",
        18 => "Q6_K",
        19 => "IQ2_XXS",
        20 => "IQ2_XS",
        21 => "Q2_K_S",
        22 => "IQ3_XS",
        23 => "IQ3_XXS",
        24 => "IQ1_S",
        25 => "IQ4_NL",
        26 => "IQ3_S",
        27 => "IQ3_M",
        28 => "IQ2_S",
        29 => "IQ2_M",
        30 => "IQ4_XS",
        31 => "IQ1_M",
        32 => "BF16",
        36 => "TQ1_0",
        37 => "TQ2_0",
        38 => "MXFP4_MOE",
        _ => return None,
    })
}

/// The quantisation the GGUF at `path` states in its header, `None` for a file that is not a GGUF,
/// cannot be read, states no file type, or states one the table does not know. Reads the header
/// and the key/value table and no further: the weights are never opened.
pub(crate) fn of_file(path: &Path) -> Option<&'static str> {
    if !gguf::named_gguf(path) {
        return None;
    }
    let facts = gguf::read(path, Want::Metadata).ok()?;
    name_of(facts.file_type?)
}
