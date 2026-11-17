//! What the build ships about how far each model family's memory reaches: `pairs/context.toml`,
//! embedded as text and parsed once, in the types and under the rules of
//! `launch::context_reach`. Start at [`table`].
//!
//! The table decides what the Memory slider of the model page may offer past the length a model's
//! file states (`desktop::preview_reach`). A file that does not parse or breaks a rule would be a
//! defect of the build, not of the machine: [`table`] then answers an empty table, which offers no
//! extension for any model (the safe side of the owner's rule), and the tests of `reach_tests` load
//! the file first and fail on it. The file is the build's alone; a machine's own table is not read.

use crate::launch::context_reach::ReachTable;
use std::sync::OnceLock;

/// The shipped table, as text.
pub(crate) const CONTEXT: &str = include_str!("../../../pairs/context.toml");

/// The shipped table, parsed once. Empty when the shipped text is refused.
pub(crate) fn table() -> &'static ReachTable {
    static TABLE: OnceLock<ReachTable> = OnceLock::new();
    TABLE.get_or_init(|| ReachTable::parse(CONTEXT).unwrap_or_default())
}
