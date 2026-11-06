//! The raw arguments of a row that no typed field holds.
//!
//! The Expert view lists the typed profile and, below it, the row's raw arguments. Most of those
//! state a typed setting a second time (`-ngl 99` is `placement.gpu_layers`) and are listed by the
//! knobs they hold. The rest are options the engine's knob table has no row for (`--jinja`,
//! `--chat-template-file x.jinja`): they are appended to the command as written, and the typed
//! profile can neither show nor change them. This answers which those are, by the same table the
//! lift reads, so what the window says is what a typed edit would and would not move.
//!
//! An option is one flag and the values that follow it, or one positional word. A flag written
//! with its value (`--flag=value`) is one token. Pure: it reads no file.

use super::preview::occurrences;
use crate::backend_kind::engine::EngineSpec;

/// The options of `raw` that none of the engine's knob declarations lists, in the order the row
/// states them, each joined with the values it takes (`--chat-template-file x.jinja`).
pub(super) fn untyped_args(spec: &EngineSpec, raw: &[String]) -> Vec<String> {
    let mut typed = vec![false; raw.len()];
    for decl in spec.knobs {
        for (index, len, _) in occurrences(raw, decl) {
            for slot in typed.iter_mut().skip(index).take(len) {
                *slot = true;
            }
        }
    }
    let mut found: Vec<Vec<&str>> = Vec::new();
    for (token, typed) in raw.iter().zip(&typed) {
        if *typed {
            continue;
        }
        let value = !token.starts_with('-') || token.parse::<f64>().is_ok();
        match found.last_mut() {
            // A word after an option that is not typed is its value, unless the option is
            // written with its value already or the word is typed itself.
            Some(last) if value && takes_value(last) => last.push(token),
            _ => found.push(vec![token]),
        }
    }
    found.into_iter().map(|words| words.join(" ")).collect()
}

/// Whether the untyped option `words` can still take a value: it starts with a flag, has no
/// inline value, and has none yet.
fn takes_value(words: &[&str]) -> bool {
    matches!(words, [flag] if flag.starts_with('-') && !flag.contains('='))
}
