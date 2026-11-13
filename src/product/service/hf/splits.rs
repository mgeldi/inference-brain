//! A model split over several files, offered as the one model it is (WIN-222). Large GGUF
//! repositories publish every quant in parts (`Model-Q4_K_M-00001-of-00003.gguf`, often in a folder
//! of its own), and the picker listed each part as "not a complete model": a repository of split
//! quants offered nothing, and a repository with one unsplit file offered only that one.
//!
//! Start at [`grouped`]. The parts of one model are the files that share a folder, a name before
//! `-NNNNN-of-MMMMM.gguf` and the same `MMMMM`; when every index from 1 to `MMMMM` is listed, they
//! become one entry of role `Model`: its path the first part's (the file llama.cpp is given, and
//! the one a registered row names), its bytes the sum, its quant the first part's, its digest the
//! first part's when **every** part publishes one (a part without one cannot be verified, so the
//! model is not offered for download), and the parts themselves in order. A set with a part
//! missing stays a list of shards, which no fit chooses.

use super::files::{FileRole, HubFile};
use std::collections::BTreeMap;

/// `files` with every complete set of shards replaced by the one model it is, smallest first.
pub(super) fn grouped(files: Vec<HubFile>) -> Vec<HubFile> {
    let mut sets: BTreeMap<(String, u32), Vec<(u32, HubFile)>> = BTreeMap::new();
    let mut rest = Vec::new();
    for file in files {
        match shard_of(&file.path) {
            Some((base, index, total)) if file.role == FileRole::Shard => {
                sets.entry((base, total)).or_default().push((index, file));
            }
            _ => rest.push(file),
        }
    }
    for ((_, total), mut parts) in sets {
        parts.sort_by_key(|(index, _)| *index);
        let complete = parts.iter().map(|(index, _)| *index).eq(1..=total);
        let parts: Vec<HubFile> = parts.into_iter().map(|(_, file)| file).collect();
        if complete {
            rest.push(whole(parts));
        } else {
            rest.extend(parts);
        }
    }
    rest.sort_by_key(|file| (file.bytes, file.path.clone()));
    rest
}

/// The one model `parts` (complete, in order, at least one) make up.
fn whole(parts: Vec<HubFile>) -> HubFile {
    let bytes = parts
        .iter()
        .fold(0_u64, |total, part| total.saturating_add(part.bytes));
    let verified = parts.iter().all(|part| part.sha256.is_some());
    let first = parts.first();
    HubFile {
        path: first.map(|part| part.path.clone()).unwrap_or_default(),
        quant: first.and_then(|part| part.quant.clone()),
        role: FileRole::Model,
        bytes,
        sha256: first
            .and_then(|part| part.sha256.clone())
            .filter(|_| verified),
        parts,
    }
}

/// The set a shard belongs to (its path before `-NNNNN-of-MMMMM.gguf`), its index and the count,
/// for a name in that form; `None` for any other name.
fn shard_of(path: &str) -> Option<(String, u32, u32)> {
    let stem = path
        .len()
        .checked_sub(".gguf".len())
        .filter(|end| path.is_char_boundary(*end) && path[*end..].eq_ignore_ascii_case(".gguf"))
        .map(|end| &path[..end])?;
    let (head, total) = stem.rsplit_once("-of-")?;
    let (base, index) = head.rsplit_once('-')?;
    let number = |text: &str| {
        (text.len() == 5 && text.bytes().all(|byte| byte.is_ascii_digit()))
            .then(|| text.parse::<u32>().ok())
            .flatten()
    };
    let (index, total) = (number(index)?, number(total)?);
    (index >= 1 && index <= total).then(|| (base.to_owned(), index, total))
}
