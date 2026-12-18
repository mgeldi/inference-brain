//! The rules a candidates file must obey after it parses, so that a refusal can name the candidate
//! and the field instead of the parser's offset. Start at `parse`.
//!
//! Three rules are the format's, as a tuning recipe's are: **public only** (no value may name a file
//! of a machine or a private place; the helpers are the recipe loader's), **shape** (the id is a
//! catalog key, the repository `owner/name`, the file a path inside it, the words and the numbers in
//! range), and **what one button needs**: a candidate whose engine reads the GGUF file as it comes
//! from the hub must state the size, the SHA-256 and a header that sizes its cache, because the
//! download refuses a file it cannot verify and the fit arithmetic needs the cache.
//!
//! The names themselves are the repository's privacy gate's, which reads every file a change adds.

use super::candidate::{
    Candidate, CandidateHeader, CandidateKvHeads, CandidateModel, CandidatesFile,
};
use super::curation::curation_of;
use super::error::PairsError;
use super::offer::{Offer, candidate_format, is_folder_weights};
use super::prepared::unknown_word;
use super::types::{Purpose, QualityTier};
use crate::backend_kind::basalt::BASALT_PACK_SUFFIX;
use crate::backend_kind::{BackendKind, ModelFormat};
use crate::ident::{self, IdentKind, MAX_KEY_BYTES};
use crate::product::recipes::tuning::{
    MAX_CONTEXT, MAX_FILE_BYTES, MAX_TEXT_CHARS, looks_like_path, looks_private,
};
use crate::product::service::hf::{is_folder_file, is_repo_path};
use crate::product::vision::prefer_of;

/// The one version of the format this build reads.
const SCHEMA: u32 = 1;
/// The least context a candidate may offer or ask for, in tokens.
const MIN_CONTEXT: u64 = 1_024;
/// The largest figure a header may state: far past any model, so a typo is caught before it
/// overflows an estimate.
const MAX_HEADER_FIGURE: u64 = 1 << 32;
/// The length of a SHA-256 digest in hexadecimal digits.
const DIGEST_DIGITS: usize = 64;

/// The candidates of one file, validated. `file` is what a refusal calls the file by.
pub(crate) fn parse(file: &str, text: &str) -> Result<Vec<Offer>, PairsError> {
    let raw: CandidatesFile = toml::from_str(text).map_err(|source| PairsError::Parse {
        name: file.to_owned(),
        source,
    })?;
    if raw.schema != SCHEMA {
        return Err(PairsError::Schema {
            name: file.to_owned(),
            found: raw.schema,
        });
    }
    if raw.candidate.is_empty() {
        return Err(PairsError::NoCandidate {
            name: file.to_owned(),
        });
    }
    let mut offers = Vec::with_capacity(raw.candidate.len());
    for (index, candidate) in raw.candidate.into_iter().enumerate() {
        let offer = offer_of(&name_of(file, index, &candidate.id), candidate)?;
        conflict(file, &offers, &offer)?;
        offers.push(offer);
    }
    Ok(offers)
}

/// Refuses `offer` when `known` already lists its id, or its model file on its engine: the shipped list
/// stays authoritative. Two quantisations of one repository are two candidates.
pub(crate) fn conflict(file: &str, known: &[Offer], offer: &Offer) -> Result<(), PairsError> {
    let name = name_of(file, 0, &offer.id);
    if let Some(other) = known.iter().find(|other| other.id == offer.id) {
        return Err(PairsError::DuplicateId {
            name,
            other: other.id.clone(),
        });
    }
    match known.iter().find(|other| {
        other.repo == offer.repo && other.file == offer.file && other.backend == offer.backend
    }) {
        Some(other) => Err(PairsError::DuplicateModel {
            name,
            repo: offer.repo.clone(),
            backend: offer.backend.as_str(),
            other: other.id.clone(),
        }),
        None => Ok(()),
    }
}

/// What a refusal calls a candidate by: the file and the id, or the place in the file when the id
/// is itself a private name that a refusal must not repeat.
fn name_of(file: &str, index: usize, id: &str) -> String {
    if looks_private(id) || looks_like_path(id) {
        format!("{file}: candidate #{}", index + 1)
    } else {
        format!("{file}: candidate {id:?}")
    }
}

fn backend_of(name: &str, word: &str) -> Result<BackendKind, PairsError> {
    word.parse::<BackendKind>()
        .map_err(|source| PairsError::Backend {
            name: name.to_owned(),
            source,
        })
}

fn offer_of(name: &str, candidate: Candidate) -> Result<Offer, PairsError> {
    check_public(name, &candidate)?;
    check_identity(name, &candidate)?;
    let backend = backend_of(name, &candidate.backend)?;
    let quality = quality_of(name, &candidate.quality)?;
    let purposes = purposes_of(name, &candidate.purposes)?;
    let (context, min_context) = contexts_of(name, &candidate)?;
    check_model(name, backend, &candidate.model)?;
    check_projector(name, backend, &candidate)?;
    check_header(name, &candidate)?;
    check_prepared(
        name,
        candidate_format(backend, &candidate.model.file),
        &candidate,
    )?;
    check_low_ram(name, &candidate)?;
    let curation = curation_of(name, &candidate)?;
    let offer = Offer {
        min_engine_version: candidate.min_engine_version,
        id: candidate.id,
        label: candidate.label,
        summary: candidate.summary,
        summary_de: candidate.summary_de,
        backend,
        quality,
        purposes,
        context,
        min_context,
        repo: candidate.model.repo,
        file: candidate.model.file,
        quant: candidate.model.quant,
        licence: candidate.model.licence,
        size_bytes: candidate.model.size_bytes,
        sha256: candidate.model.sha256,
        projector: candidate.projector,
        header: candidate.header,
        extra: candidate.extra,
        prepare: candidate.prepare,
        row_args: candidate.row_args,
        floor: candidate.floor,
        low_ram: candidate.low_ram,
        curation,
    };
    check_shares(name, &offer)?;
    check_one_button(name, &offer)?;
    Ok(offer)
}

/// Every string a candidate states, with the field that holds it.
fn strings(candidate: &Candidate) -> Vec<(String, &str)> {
    let mut values = vec![
        ("id".to_owned(), candidate.id.as_str()),
        ("label".to_owned(), candidate.label.as_str()),
        ("summary".to_owned(), candidate.summary.as_str()),
        ("summary_de".to_owned(), candidate.summary_de.as_str()),
        ("backend".to_owned(), candidate.backend.as_str()),
        ("quality".to_owned(), candidate.quality.as_str()),
        ("model.repo".to_owned(), candidate.model.repo.as_str()),
        ("model.file".to_owned(), candidate.model.file.as_str()),
        ("model.quant".to_owned(), candidate.model.quant.as_str()),
        ("model.licence".to_owned(), candidate.model.licence.as_str()),
    ];
    for (index, purpose) in candidate.purposes.iter().enumerate() {
        values.push((format!("purposes[{index}]"), purpose.as_str()));
    }
    if let Some(digest) = &candidate.model.sha256 {
        values.push(("model.sha256".to_owned(), digest.as_str()));
    }
    if let Some(projector) = &candidate.projector {
        let repo = projector.repo.as_deref();
        values.extend(repo.map(|repo| ("projector.repo".to_owned(), repo)));
        values.push(("projector.file".to_owned(), projector.file.as_str()));
        values.push(("projector.sha256".to_owned(), projector.sha256.as_str()));
    }
    for extra in &candidate.extra {
        values.push(("extra.file".to_owned(), extra.file.as_str()));
        values.push(("extra.sha256".to_owned(), extra.sha256.as_str()));
    }
    for step in &candidate.prepare {
        values.push(("prepare.tool".to_owned(), step.tool.as_str()));
        values.push(("prepare.makes".to_owned(), step.makes.as_str()));
        let args = step
            .args
            .iter()
            .map(|arg| ("prepare.args".to_owned(), arg.as_str()));
        values.extend(args);
    }
    let rows = candidate
        .row_args
        .iter()
        .map(|arg| ("row_args".to_owned(), arg.as_str()));
    values.extend(rows);
    values
}

/// A value is refused before its field: the words of a refusal repeat it, so a private name never
/// reaches a log.
fn check_public(name: &str, candidate: &Candidate) -> Result<(), PairsError> {
    for (field, value) in strings(candidate) {
        if looks_private(value) {
            return Err(PairsError::PrivateName {
                name: name.to_owned(),
                field,
                value: value.to_owned(),
            });
        }
        if looks_like_path(value) {
            return Err(PairsError::LocalPath {
                name: name.to_owned(),
                field,
                value: value.to_owned(),
            });
        }
        if value.chars().count() > MAX_TEXT_CHARS {
            return Err(PairsError::TooLong {
                name: name.to_owned(),
                field,
                max: MAX_TEXT_CHARS,
            });
        }
    }
    Ok(())
}

fn check_identity(name: &str, candidate: &Candidate) -> Result<(), PairsError> {
    if let Some(version) = &candidate.min_engine_version
        && crate::product::engine_recommendation::version_numbers(version).is_none()
    {
        return Err(PairsError::Word {
            name: name.to_owned(),
            field: "min_engine_version".to_owned(),
            value: version.clone(),
            allowed: "a dotted numeric version or build number",
        });
    }
    key(name, "id", &candidate.id)?;
    repo_path(name, "model.file", &candidate.model.file)?;
    if !candidate.model.quant.is_empty() {
        key(name, "model.quant", &candidate.model.quant)?;
    }
    for (field, value) in [
        ("label", &candidate.label),
        ("summary", &candidate.summary),
        ("model.licence", &candidate.model.licence),
    ] {
        if value.trim().is_empty() {
            return Err(PairsError::Empty {
                name: name.to_owned(),
                field: field.to_owned(),
            });
        }
    }
    check_repo(name, "model.repo", &candidate.model.repo)
}

/// A repository named `owner/name`, each side a catalog key.
fn check_repo(name: &str, field: &'static str, value: &str) -> Result<(), PairsError> {
    let parts = value.split('/').collect::<Vec<_>>();
    if parts.len() != 2 {
        return Err(PairsError::ModelRepo {
            name: name.to_owned(),
            field,
            value: value.to_owned(),
        });
    }
    parts
        .into_iter()
        .try_for_each(|part| key(name, field, part))
}

fn key(name: &str, field: &str, value: &str) -> Result<(), PairsError> {
    ident::validate(IdentKind::Key(field), value, MAX_KEY_BYTES).map_err(|source| {
        PairsError::Ident {
            name: name.to_owned(),
            field: field.to_owned(),
            source,
        }
    })
}

fn quality_of(name: &str, word: &str) -> Result<QualityTier, PairsError> {
    match word {
        "basic" => Ok(QualityTier::Basic),
        "good" => Ok(QualityTier::Good),
        "strong" => Ok(QualityTier::Strong),
        "very_strong" => Ok(QualityTier::VeryStrong),
        other => Err(PairsError::Word {
            name: name.to_owned(),
            field: "quality".to_owned(),
            value: other.to_owned(),
            allowed: "basic, good, strong, very_strong",
        }),
    }
}

fn purposes_of(name: &str, words: &[String]) -> Result<Vec<Purpose>, PairsError> {
    if words.is_empty() {
        return Err(PairsError::Empty {
            name: name.to_owned(),
            field: "purposes".to_owned(),
        });
    }
    let mut purposes = Vec::with_capacity(words.len());
    for word in words {
        let purpose = match word.as_str() {
            "general" => Purpose::General,
            "coding" => Purpose::Coding,
            other => {
                return Err(PairsError::Word {
                    name: name.to_owned(),
                    field: "purposes".to_owned(),
                    value: other.to_owned(),
                    allowed: "general, coding",
                });
            }
        };
        if purposes.contains(&purpose) {
            return Err(PairsError::PurposeRepeated {
                name: name.to_owned(),
                value: word.clone(),
            });
        }
        purposes.push(purpose);
    }
    Ok(purposes)
}

/// `context` and `min_context` in range, in order, and within what the model supports.
fn contexts_of(name: &str, candidate: &Candidate) -> Result<(u32, u32), PairsError> {
    let (context, min) = (candidate.context, candidate.min_context);
    ranged(name, "context", context, MIN_CONTEXT, MAX_CONTEXT)?;
    ranged(name, "min_context", min, MIN_CONTEXT, MAX_CONTEXT)?;
    if min > context {
        return Err(PairsError::ContextOrder {
            name: name.to_owned(),
            min,
            context,
        });
    }
    if let Some(limit) = candidate
        .header
        .context_length
        .filter(|limit| context > *limit)
    {
        return Err(PairsError::ContextBeyondModel {
            name: name.to_owned(),
            context,
            limit,
        });
    }
    // The range check above keeps both inside u32.
    Ok((
        u32::try_from(context).unwrap_or(u32::MAX),
        u32::try_from(min).unwrap_or(u32::MAX),
    ))
}

fn ranged(name: &str, field: &str, value: u64, least: u64, most: u64) -> Result<(), PairsError> {
    if (least..=most).contains(&value) {
        return Ok(());
    }
    Err(PairsError::OutOfRange {
        name: name.to_owned(),
        field: field.to_owned(),
        value,
        least,
        most,
    })
}

/// The file, the size and the digest, as far as the engine's format makes them matter.
fn check_model(name: &str, backend: BackendKind, model: &CandidateModel) -> Result<(), PairsError> {
    let reads_gguf = candidate_format(backend, &model.file) != ModelFormat::Own;
    if reads_gguf && !downloadable_gguf(&model.file) {
        return Err(PairsError::ModelFile {
            name: name.to_owned(),
            field: "model.file",
            value: model.file.clone(),
        });
    }
    if let Some(size) = model.size_bytes {
        ranged(name, "model.size_bytes", size, 1, MAX_FILE_BYTES)?;
    }
    match &model.sha256 {
        Some(digest) if !is_digest(digest) => Err(PairsError::Digest {
            name: name.to_owned(),
            field: "model.sha256",
            value: digest.clone(),
        }),
        _ => Ok(()),
    }
}

/// A path that ends in `.gguf` exactly as the downloader asks (`hf::download::check_file`: case
/// counts, and `.gguf` alone is no name), so a candidate that loads is one the button can fetch.
fn downloadable_gguf(file: &str) -> bool {
    file.ends_with(".gguf") && file.len() > ".gguf".len()
}

/// 64 lowercase hexadecimal digits.
fn is_digest(text: &str) -> bool {
    text.len() == DIGEST_DIGITS
        && text
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

/// The picture reader: only an engine that loads one has a use for it, the file is a reader's name
/// the downloader fetches, and the size and the digest are the hub's.
fn check_projector(
    name: &str,
    backend: BackendKind,
    candidate: &Candidate,
) -> Result<(), PairsError> {
    let Some(projector) = &candidate.projector else {
        return Ok(());
    };
    if prefer_of(backend.capabilities().vision).is_none() {
        return Err(PairsError::ProjectorEngine {
            name: name.to_owned(),
        });
    }
    if let Some(repo) = &projector.repo {
        check_repo(name, "projector.repo", repo)?;
    }
    let file = projector.file.as_str();
    repo_path(name, "projector.file", file)?;
    // A picture reader's name says `mmproj`, as the readers found beside a model are named.
    if !downloadable_gguf(file) || !file.to_ascii_lowercase().contains("mmproj") {
        return Err(PairsError::ProjectorFile {
            name: name.to_owned(),
            value: file.to_owned(),
        });
    }
    ranged(
        name,
        "projector.size_bytes",
        projector.size_bytes,
        1,
        MAX_FILE_BYTES,
    )?;
    match is_digest(&projector.sha256) {
        true => Ok(()),
        false => Err(PairsError::Digest {
            name: name.to_owned(),
            field: "projector.sha256",
            value: projector.sha256.clone(),
        }),
    }
}

/// The header's figures in range and the experts stated together.
fn check_header(name: &str, candidate: &Candidate) -> Result<(), PairsError> {
    let header: &CandidateHeader = &candidate.header;
    for (field, value) in [
        ("header.context_length", header.context_length),
        ("header.block_count", header.block_count),
        ("header.head_count", header.head_count),
        ("header.key_length", header.key_length),
        ("header.value_length", header.value_length),
        ("header.sliding_window", header.sliding_window),
        ("header.kv_lora_rank", header.kv_lora_rank),
        ("header.expert_count", header.expert_count),
        (
            "header.full_attention_interval",
            header.full_attention_interval,
        ),
        ("header.ssm_conv_kernel", header.ssm_conv_kernel),
        ("header.ssm_state_size", header.ssm_state_size),
        ("header.ssm_group_count", header.ssm_group_count),
        ("header.ssm_inner_size", header.ssm_inner_size),
    ] {
        if let Some(value) = value {
            ranged(name, field, value, 1, MAX_HEADER_FIGURE)?;
        }
    }
    if let Some(heads) = &header.head_count_kv {
        check_kv_heads(name, header, heads)?;
    }
    check_experts(name, header)?;
    check_hybrid(name, header)
}

/// The key/value heads: one figure in range, or one per layer of the model (a layer without
/// attention states 0).
fn check_kv_heads(
    name: &str,
    header: &CandidateHeader,
    heads: &CandidateKvHeads,
) -> Result<(), PairsError> {
    let layers = match heads {
        CandidateKvHeads::One(count) => {
            return ranged(name, "header.head_count_kv", *count, 1, MAX_HEADER_FIGURE);
        }
        CandidateKvHeads::PerLayer(layers) => layers,
    };
    if let Some(count) = header.block_count
        && u64::try_from(layers.len()).ok() != Some(count)
    {
        return Err(PairsError::KvLayers {
            name: name.to_owned(),
            found: layers.len(),
            layers: count,
        });
    }
    for (index, count) in layers.iter().enumerate() {
        if *count > MAX_HEADER_FIGURE {
            return Err(PairsError::OutOfRange {
                name: name.to_owned(),
                field: format!("header.head_count_kv[{index}]"),
                value: *count,
                least: 0,
                most: MAX_HEADER_FIGURE,
            });
        }
    }
    Ok(())
}

/// The recurrent state is stated whole and with the interval that says which layers hold it, and
/// the interval is no wider than the model is deep.
fn check_hybrid(name: &str, header: &CandidateHeader) -> Result<(), PairsError> {
    let state = [
        header.ssm_conv_kernel,
        header.ssm_state_size,
        header.ssm_group_count,
        header.ssm_inner_size,
    ];
    let stated = state.iter().filter(|figure| figure.is_some()).count();
    let whole = stated == 0 || (stated == state.len() && header.full_attention_interval.is_some());
    if !whole {
        return Err(PairsError::HybridHalf {
            name: name.to_owned(),
        });
    }
    match (header.full_attention_interval, header.block_count) {
        (Some(interval), Some(layers)) => {
            ranged(name, "header.full_attention_interval", interval, 1, layers)
        }
        _ => Ok(()),
    }
}

/// The dense tensors and the table together are within the files of the model.
fn check_shares(name: &str, offer: &Offer) -> Result<(), PairsError> {
    let (Some(dense), Some(size)) = (offer.header.dense_bytes, offer.total_bytes()) else {
        return Ok(());
    };
    let table = offer.header.table_bytes.unwrap_or(0);
    match dense.saturating_add(table) > size {
        true => Err(PairsError::DenseTooBig {
            name: name.to_owned(),
            dense,
            table,
            size,
        }),
        false => Ok(()),
    }
}

/// `expert_count`, `expert_used_count` and `dense_bytes` go together: the judge splits the weights
/// of a mixture-of-experts model by them.
fn check_experts(name: &str, header: &CandidateHeader) -> Result<(), PairsError> {
    match (header.expert_count, header.expert_used_count) {
        (None, None) => Ok(()),
        (Some(count), Some(used)) if header.dense_bytes.is_some() => {
            ranged(name, "header.expert_used_count", used, 1, count)
        }
        _ => Err(PairsError::ExpertsHalf {
            name: name.to_owned(),
        }),
    }
}

/// Plain GGUF pairs may pin the complete set of shards in the order the engine opens them.
fn check_split_gguf(name: &str, candidate: &Candidate) -> Result<bool, PairsError> {
    use crate::backend_kind::artifacts::artifact_files;
    use std::path::Path;

    let first = Path::new(&candidate.model.file);
    let shards = artifact_files(first);
    if shards.len() == 1 {
        return Ok(false);
    }
    let listed = std::iter::once(first).chain(candidate.extra.iter().map(|x| Path::new(&x.file)));
    if !shards.iter().map(|path| path.as_path()).eq(listed) {
        return Err(PairsError::IncompleteShards {
            name: name.to_owned(),
        });
    }
    check_extras(name, candidate, check_gguf_file)?;
    Ok(true)
}

/// The preparation fields belong to a prepared format only; there the extra files state a name,
/// a size and a digest, and `check_steps` reads the steps. A model folder (`Offer::is_folder`) states
/// its further files as `extra` too, and nothing else of a preparation. The two formats that state
/// no preparation of their own take a `floor` of their own: a folder (Edge0) and a pack of an
/// engine's own format (a Basalt `.basalt` file).
fn check_prepared(
    name: &str,
    format: ModelFormat,
    candidate: &Candidate,
) -> Result<(), PairsError> {
    let folder = format == ModelFormat::Own && is_folder_weights(&candidate.model.file);
    // A pack of an engine's own format (a Basalt `.basalt` file) is one file with a size and a
    // digest; it may state the memory floor its load needs at the least, and nothing else of a
    // preparation.
    let strata_pack = format == ModelFormat::Own
        && crate::backends::strata_qwen4::main_pack(std::path::Path::new(&candidate.model.file));
    if strata_pack {
        check_extras(name, candidate, |name, field, file| {
            if file == crate::backends::strata_qwen4::MTP_FILE {
                Ok(())
            } else {
                check_released_folder_file(name, field, file)
            }
        })?;
    }
    let pack = strata_pack
        || format == ModelFormat::Own && candidate.model.file.ends_with(BASALT_PACK_SUFFIX);
    // A folder states its further files as `extra`, and may state the arguments of its row and the
    // memory floor its engine needs (Edge0); it is never prepared.
    let split = format == ModelFormat::Gguf && check_split_gguf(name, candidate)?;
    let stated = [
        (
            "extra",
            !candidate.extra.is_empty() && !(folder || strata_pack || split),
        ),
        ("prepare", !candidate.prepare.is_empty()),
        ("row_args", !candidate.row_args.is_empty() && !folder),
        ("floor", candidate.floor.is_some() && !(folder || pack)),
        ("low_ram", candidate.low_ram.is_some() && !folder),
    ];
    if folder {
        // A Hugging Face folder holds no GGUF file; a released Edge0 folder holds two.
        let file_check = if candidate.model.file.ends_with(".safetensors") {
            check_folder_file
        } else {
            check_released_folder_file
        };
        file_check(name, "model.file", &candidate.model.file)?;
        check_extras(name, candidate, file_check)?;
        check_folder_args(name, &candidate.row_args)?;
    }
    if format != ModelFormat::GgufPrepared {
        return match stated.iter().find(|(_, stated)| *stated) {
            Some((field, _)) => Err(PairsError::NotPrepared {
                name: name.to_owned(),
                field: (*field).to_owned(),
            }),
            None => Ok(()),
        };
    }
    check_extras(name, candidate, check_gguf_file)?;
    check_steps(name, candidate)
}

/// Each extra file: a path inside the repository that `accepts` takes, a size and a digest.
fn check_extras(
    name: &str,
    candidate: &Candidate,
    accepts: fn(&str, &'static str, &str) -> Result<(), PairsError>,
) -> Result<(), PairsError> {
    for extra in &candidate.extra {
        repo_path(name, "extra.file", &extra.file)?;
        accepts(name, "extra.file", &extra.file)?;
        ranged(
            name,
            "extra.size_bytes",
            extra.size_bytes,
            1,
            MAX_FILE_BYTES,
        )?;
        if !is_digest(&extra.sha256) {
            return Err(PairsError::Digest {
                name: name.to_owned(),
                field: "extra.sha256",
                value: extra.sha256.clone(),
            });
        }
    }
    Ok(())
}

/// The arguments of a folder's row are plain words: a folder is never prepared, so there is no place
/// for a placeholder to name, and a path would name a place of this machine.
fn check_folder_args(name: &str, row_args: &[String]) -> Result<(), PairsError> {
    match row_args.iter().find(|arg| arg.contains(['/', '\\', '{'])) {
        Some(arg) => Err(PairsError::Separator {
            name: name.to_owned(),
            field: "row_args".to_owned(),
            value: arg.clone(),
        }),
        None => Ok(()),
    }
}

/// The low-RAM floor stands below the pair's `floor`, which the pair states, and adds plain words to
/// its row (no place, no path).
fn check_low_ram(name: &str, candidate: &Candidate) -> Result<(), PairsError> {
    let Some(low) = &candidate.low_ram else {
        return Ok(());
    };
    let Some(floor) = candidate.floor else {
        return Err(PairsError::Missing {
            name: name.to_owned(),
            field: "floor".to_owned(),
        });
    };
    ranged(name, "low_ram.ram_mib", low.ram_mib, 1, floor.ram_mib)?;
    ranged(
        name,
        "low_ram.memory_mib",
        low.memory_mib,
        1,
        floor.memory_mib,
    )?;
    match low
        .row_args
        .iter()
        .find(|arg| arg.contains(['/', '\\', '{']))
    {
        Some(arg) => Err(PairsError::Separator {
            name: name.to_owned(),
            field: "low_ram.row_args".to_owned(),
            value: arg.clone(),
        }),
        None if low.row_args.is_empty() => Err(PairsError::Empty {
            name: name.to_owned(),
            field: "low_ram.row_args".to_owned(),
        }),
        None => Ok(()),
    }
}

/// A GGUF file the button can fetch.
fn check_gguf_file(name: &str, field: &'static str, file: &str) -> Result<(), PairsError> {
    if downloadable_gguf(file) {
        return Ok(());
    }
    Err(PairsError::ModelFile {
        name: name.to_owned(),
        field,
        value: file.to_owned(),
    })
}

/// A file of a released folder the button can fetch: a file of a model folder, or a GGUF file (an
/// Edge0 folder holds its skeleton and its embedding table as GGUF files).
fn check_released_folder_file(
    name: &str,
    field: &'static str,
    file: &str,
) -> Result<(), PairsError> {
    if downloadable_gguf(file) {
        return Ok(());
    }
    check_folder_file(name, field, file)
}

/// A file of a model folder the button can fetch (`download::is_folder_file`).
fn check_folder_file(name: &str, field: &'static str, file: &str) -> Result<(), PairsError> {
    if is_folder_file(file) {
        return Ok(());
    }
    Err(PairsError::ModelFile {
        name: name.to_owned(),
        field,
        value: file.to_owned(),
    })
}

/// The steps: the tool is a file under `tools/`, the file a step makes is under `{work}/`, no
/// argument has a `..` part, one with a path separator starts with a placeholder (so it names a
/// place of the model, never an absolute path), every placeholder is known, and a candidate that
/// prepares states the `floor` and the experts the placement relies on.
fn check_steps(name: &str, candidate: &Candidate) -> Result<(), PairsError> {
    let mut texts = candidate
        .row_args
        .iter()
        .map(|arg| ("row_args", arg))
        .collect::<Vec<_>>();
    for step in &candidate.prepare {
        under(name, "prepare.tool", &step.tool, "tools/")?;
        under(name, "prepare.makes", &step.makes, "{work}/")?;
        texts.extend(step.args.iter().map(|arg| ("prepare.args", arg)));
    }
    for (field, text) in texts {
        if text.split(['/', '\\']).any(|part| part == "..") {
            return Err(PairsError::Parent {
                name: name.to_owned(),
                field: field.to_owned(),
                value: text.clone(),
            });
        }
        if text.contains(['/', '\\']) && !text.starts_with('{') {
            return Err(PairsError::Separator {
                name: name.to_owned(),
                field: field.to_owned(),
                value: text.clone(),
            });
        }
        if let Some(word) = unknown_word(text, candidate.extra.len(), field) {
            return Err(PairsError::Placeholder {
                name: name.to_owned(),
                field: field.to_owned(),
                value: text.clone(),
                word,
            });
        }
    }
    if candidate.prepare.is_empty() {
        return Ok(());
    }
    // A required step after an optional one could need what the optional one did not make.
    let first_optional = candidate.prepare.iter().position(|step| step.optional);
    if first_optional.is_some_and(|at| candidate.prepare.iter().skip(at).any(|step| !step.optional))
    {
        return Err(PairsError::RequiredAfterOptional {
            name: name.to_owned(),
        });
    }
    for (field, stated) in [
        ("floor", candidate.floor.is_some()),
        (
            "header.expert_count",
            candidate.header.expert_count.is_some(),
        ),
    ] {
        if !stated {
            return Err(PairsError::Missing {
                name: name.to_owned(),
                field: field.to_owned(),
            });
        }
    }
    Ok(())
}

/// `value` is a path inside the repository: components joined by `/`, each a catalog key (so no
/// empty component, no `.` or `..`, no backslash, drive, stream or space) that Windows keeps as
/// written (no device name, no trailing dot). The downloader asks the same of the path.
fn repo_path(name: &str, field: &str, value: &str) -> Result<(), PairsError> {
    if is_repo_path(value) {
        return Ok(());
    }
    Err(PairsError::RepoPath {
        name: name.to_owned(),
        field: field.to_owned(),
        value: value.to_owned(),
    })
}

/// `value` is `prefix` and then parts, each a catalog key: no empty part, no `..`, no separator
/// of another host, no drive and no stream.
fn under(name: &str, field: &str, value: &str, prefix: &'static str) -> Result<(), PairsError> {
    let Some(rest) = value.strip_prefix(prefix) else {
        return Err(PairsError::NotUnder {
            name: name.to_owned(),
            field: field.to_owned(),
            value: value.to_owned(),
            prefix,
        });
    };
    rest.split('/').try_for_each(|part| key(name, field, part))
}

/// A candidate whose engine reads the GGUF file as it comes from the hub, or a model folder, must
/// state what the button needs.
fn check_one_button(name: &str, offer: &Offer) -> Result<(), PairsError> {
    if offer.format() != ModelFormat::Gguf && !offer.prepares() && !offer.is_folder() {
        return Ok(());
    }
    for (field, stated) in [
        ("model.size_bytes", offer.size_bytes.is_some()),
        ("model.sha256", offer.sha256.is_some()),
    ] {
        if !stated {
            return Err(PairsError::Missing {
                name: name.to_owned(),
                field: field.to_owned(),
            });
        }
    }
    match offer.shape() {
        Some(_) => Ok(()),
        None => Err(PairsError::HeaderShape {
            name: name.to_owned(),
        }),
    }
}
