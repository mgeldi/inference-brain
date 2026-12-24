//! The images switch of a catalog row, as plain functions: which picture reader a model gets, what
//! "on" and "off" do to a row, what a model page is told of it, and whether a reader fits easily.
//!
//! The engine's own way is `BackendKind::capabilities().vision` (`VisionSwitch`); this module
//! applies it to a row and never branches on the kind. Nothing here reaches the network or writes
//! a file: the two small reads are a model's folder (`beside`) and a file's header (`file_facts`,
//! remembered per version of the file, because the model summary asks on every poll). The action
//! that downloads and writes is `service::vision`.
//!
//! **The row edit** ([`edit_row`]) changes the declared flag and its companions and nothing else
//! of the row: Strata's `--vision`, its `mmproj` key, `--image-max-tokens` and
//! `--vram-reserve-mib`; llama.cpp's `mmproj` key, the typed `vision.projector` (off needs a
//! catalog with `schema = 2`; on an older one the `mmproj` key leaves the row instead) and a raw
//! `--mmproj-url <url>` pair of `args`, which off takes out, because nothing typed stops it;
//! NInfer's `--vision`; Edge0's `mmproj` key and the pair `--strata-arg --vision`
//! (`vision_wrapped`), which off takes out and leaves the key. A raw `--mmproj` of `args` moves
//! into the key first, because the typed `off` is refused next to it (Edge0's launch refuses a raw
//! `--mmproj` altogether, and its edit leaves it alone). Every other token of `args` stays where it
//! is, and an edit that finds the row as it wants it changes nothing, so "on" twice is one change.
//!
//! **The reader beside a model** ([`beside`]) is a `mmproj*.gguf` of the model's folder (of the
//! model itself when the model is a folder, Edge0's) that is *this model's*: its name, with `mmproj`, the quantisation words and the marks taken out, is empty
//! or part of the model file's name (`mmproj-gemma-3-27b-it-F16.gguf` for `gemma-3-27b-it-Q4_K_M.gguf`,
//! never `mmproj-gemma-3-12b-it-F16.gguf`). Readers that differ in more than the quantisation are
//! told apart by their header, the reader projecting to the width of the model's embeddings
//! (`clip.vision.projection_dim` against `<arch>.embedding_length`), and are none of them when that
//! does not single one out: a folder shared by several models gives no reader, and the search goes
//! on to the repository. One reader that qualifies by its name is taken whatever its header says: the
//! width is too weak a fact to refuse on (a legacy LLaVA converter wrote CLIP's own). Among the
//! quantisations of one reader ([`choose`]) the engine's `prefer` words decide, then the larger
//! file. **Easily fits** ([`easy_resident`], [`easy_on_demand`]) is the rule of the design "Vision
//! by default", section 3.2, for a row: the reader changes nothing of how the model is placed.
//! Start at [`edit_row`] and [`offer`].

use crate::backend_kind::BackendKind;
use crate::backend_kind::vision::{TemplateReader, VisionSwitch};
use crate::launch::argv::{
    has_option, last_option_value, matches_abbreviation, names_option_abbreviated, split_options,
};
use crate::launch::estimate::EstimateInput;
use crate::launch::kv_precision::StatedCache;
use crate::launch::kv_shape::{Basis, KvShape};
use crate::launch::kv_size::KvSize;
use crate::launch::projector::ProjectorBytes;
use crate::launch::vision::states_images;
use crate::launcher::fit::{resident, screen_reserve};
use crate::launcher::preflight::{Holding, MemoryFacts, MemoryReading};
use crate::model_file::basalt::holds_reader;
use crate::model_file::chat_template::metadata_of;
use crate::model_file::gguf::GgufFacts;
use crate::product::types::{VisionOffer, VisionReader, VisionSwitchWord};
use crate::product::vision_wrapped as wrapped;
use crate::protocol::models::FitVerdict;
use crate::sync::LockExt;
use std::cmp::Reverse;
use std::collections::BTreeMap;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::SystemTime;

/// The row of a model in the catalog, as a table.
pub(crate) type Row = toml::map::Map<String, toml::Value>;

/// The option that bounds the tokens one image takes, and the value the switch states (upstream's
/// default, and the knob's maximum).
const IMAGE_TOKENS_FLAG: &str = "--image-max-tokens";
const IMAGE_TOKENS: &str = "1024";
/// The option that names the memory the engine leaves free of the card.
const RESERVE_FLAG: &str = "--vram-reserve-mib";
/// The options that name the picture reader in a row's arguments.
const PROJECTOR_FLAGS: [&str; 2] = ["--mmproj", "-mm"];
/// The options that name a picture reader by URL, which llama.cpp downloads and loads.
const PROJECTOR_URL_FLAGS: [&str; 2] = ["--mmproj-url", "-mmu"];
/// The reserve below which a Strata reader does not start on demand inside it (upstream wants it).
const ON_DEMAND_RESERVE_MIB: u64 = 2_048;
/// Strata's options that set how many requests run at once; the reader stays on the card from two.
const SLOT_FLAGS: [&str; 2] = ["--batch", "--slots"];

/// One file of a repository or a folder that may be the picture reader: its path as the listing or
/// the folder names it, and its size.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ReaderFile {
    pub(crate) path: String,
    pub(crate) bytes: u64,
}

/// A picture reader to download: where it is and the bytes it must be (a pin of a shipped pair, or
/// a file of the origin repository's listing, whose digest is the hub's).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ReaderDownload {
    pub(crate) repo: String,
    pub(crate) file: String,
    pub(crate) bytes: u64,
    pub(crate) sha256: String,
}

/// What "on" or "off" is asked to do to a row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Change {
    /// Turn images on. `reader` is the file `mmproj` must name, or `None` when the row's own key
    /// already names the file to use.
    On {
        reader: Option<PathBuf>,
    },
    Off,
    /// Images off for a catalog that cannot hold the typed `vision.projector` (no `schema = 2`):
    /// the same as [`Self::Off`], but a llama.cpp row gives up its `mmproj` key instead of stating
    /// the typed word. The file stays where it is, and "on" finds it again.
    OffByKey,
}

/// Whether `name` is the name of a picture reader file: a GGUF that says `mmproj`.
pub(crate) fn is_reader_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".gguf") && lower.contains("mmproj")
}

/// The reader among the quantisations `files` of one reader: the one whose quant word comes first in
/// `prefer`, then the larger file, then the name.
pub(crate) fn choose<'a>(files: &'a [ReaderFile], prefer: &[&str]) -> Option<&'a ReaderFile> {
    files.iter().min_by_key(|file| {
        let rank = prefer.iter().position(|word| names_word(&file.path, word));
        (
            rank.unwrap_or(prefer.len()),
            Reverse(file.bytes),
            file.path.as_str(),
        )
    })
}

/// The last component of a path written with `/`.
fn leaf(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// Whether the file name of `path` has `word` as one of its words (cut at every mark that is no
/// letter or digit), in any case: `mmproj-F16.gguf` names `F16`, `Qwen3.8-BF16.gguf` names `BF16`.
pub(crate) fn names_word(path: &str, word: &str) -> bool {
    leaf(path)
        .split(|ch: char| !ch.is_ascii_alphanumeric())
        .any(|part| part.eq_ignore_ascii_case(word))
}

/// The name of a file without its folders and its `.gguf`, in lower case, as letters and digits
/// alone.
fn plain_name(path: &str) -> String {
    let name = leaf(path).to_ascii_lowercase();
    let stem = name.strip_suffix(".gguf").unwrap_or(&name);
    stem.chars().filter(char::is_ascii_alphanumeric).collect()
}

/// What a reader file's name says of the model it belongs to: the name without `mmproj` and the
/// quantisation words, as letters and digits alone. `mmproj-gemma-3-27b-it-F16.gguf` is
/// `gemma327bit`; `mmproj-F16.gguf` says nothing.
fn model_of_reader(path: &str) -> String {
    let name = leaf(path).to_ascii_lowercase().replace("mmproj", "");
    let stem = name.strip_suffix(".gguf").unwrap_or(&name);
    stem.split(['-', '.', ' '])
        .filter(|piece| !is_quant(piece))
        .flat_map(|piece| piece.chars().filter(char::is_ascii_alphanumeric))
        .collect()
}

/// Whether a lower-case piece of a file name is a quantisation word: `f16`, `bf16`, `f32`, `q8_0`,
/// `q4_k_m`, `iq3_xs`.
fn is_quant(piece: &str) -> bool {
    let tier = |rest: &str| {
        rest.starts_with(|ch: char| ch.is_ascii_digit())
            && rest
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
    };
    matches!(piece, "f16" | "bf16" | "f32" | "fp16" | "fp32")
        || piece
            .strip_prefix('i')
            .unwrap_or(piece)
            .strip_prefix('q')
            .is_some_and(tier)
}

/// The reader that lies in the folder of the model file `model` and is its own (see the module
/// header), chosen among its quantisations by `prefer`, and its size. A model that is not there has
/// no folder to look in; a model that is a folder (Edge0's released folder) holds its reader inside
/// itself, and its own name is the model's. One reader that qualifies by its name is taken whatever
/// its header says (a legacy converter wrote CLIP's own width there); several that differ are told
/// apart by the header, and are none of them when it does not single one out.
pub(crate) fn beside(model: &Path, prefer: &[&str]) -> Option<(PathBuf, u64)> {
    let folder = if model.is_dir() {
        model
    } else {
        model.parent().filter(|_| model.is_file())?
    };
    let model_name = plain_name(&model.file_name()?.to_string_lossy());
    let mut readers: BTreeMap<String, Vec<ReaderFile>> = BTreeMap::new();
    for file in std::fs::read_dir(folder)
        .ok()?
        .flatten()
        .filter_map(|entry| reader_in_folder(&entry))
    {
        let own = model_of_reader(&file.path);
        if own.is_empty() || model_name.contains(&own) {
            readers.entry(own).or_default().push(file);
        }
    }
    let mut chosen: Vec<&ReaderFile> = readers
        .values()
        .filter_map(|quants| choose(quants, prefer))
        .collect();
    if chosen.len() > 1 {
        chosen.retain(|file| agrees(model, &folder.join(&file.path)));
    }
    match chosen.as_slice() {
        [one] => Some((folder.join(&one.path), one.bytes)),
        _ => None,
    }
}

/// The file of a folder entry when it is a reader's name and a file: the name is looked at first,
/// because a folder of many models is read on every refresh of the catalog.
fn reader_in_folder(entry: &std::fs::DirEntry) -> Option<ReaderFile> {
    let name = entry.file_name().to_string_lossy().into_owned();
    let found = is_reader_name(&name)
        .then(|| std::fs::metadata(entry.path()).ok())
        .flatten()?;
    found.is_file().then_some(ReaderFile {
        path: name,
        bytes: found.len(),
    })
}

/// Whether both files state it and the reader projects to the width of the model's embeddings
/// (`clip.vision.projection_dim` against `<arch>.embedding_length`). A weak fact (a legacy
/// converter wrote another width in a reader that is right), so it only tells readers apart: a
/// header that says nothing is no agreement.
fn agrees(model: &Path, reader: &Path) -> bool {
    let projects = file_facts(reader).and_then(|facts| facts.projection_dim);
    let embeds = file_facts(model).and_then(|facts| facts.embedding_length);
    projects.is_some() && projects == embeds
}

/// The quant words an engine with a reader file wants, the first wanted first; `None` for an engine
/// whose switch has no such file.
pub(crate) fn prefer_of(switch: VisionSwitch) -> Option<&'static [&'static str]> {
    match switch {
        VisionSwitch::ProjectorKey { prefer } | VisionSwitch::ProjectorAndFlag { prefer, .. } => {
            Some(prefer)
        }
        VisionSwitch::ProjectorInTemplate(declared) => Some(declared.prefer),
        VisionSwitch::Flag { .. }
        | VisionSwitch::FlagWithValue { .. }
        | VisionSwitch::Own
        | VisionSwitch::None => None,
    }
}

/// A picture reader a shipped pair pins for the row, when the row is the model of such a pair: the
/// row came from the candidate's repository and its file ends in the candidate's file, as
/// `pairs::world::available_row` finds the row of a candidate. The row of a model that is a folder
/// (Edge0's released folder, named by its `experts.bin`) is the folder itself, so it ends in the
/// candidate's repository path; the reader is downloaded into that same folder of the models folder
/// (`hf::projector::fetch` writes `<repo>/<file>`, and the folder's own files lie at `<repo>/…`).
pub(crate) fn pinned(row: &RowView) -> Option<ReaderDownload> {
    let repo = row.repo.as_deref()?;
    super::pairs::shipped_candidates()
        .iter()
        .find(|offer| {
            let place = if offer.is_folder() {
                offer.repo.as_str()
            } else {
                offer.file.as_str()
            };
            offer.repo == repo && row.file.ends_with(place.split('/').collect::<PathBuf>())
        })
        .and_then(super::pairs::Offer::reader)
}

/// The reader of a Qwen4 model on Strata whose own repository lists none: the native packs come
/// with a vision shard no reader program opens. Every edition of the model keeps the released
/// vision tower, so one projector serves them all.
pub(crate) fn qwen4_reader(row: &RowView) -> Option<ReaderDownload> {
    let qwen4 = row.kind == Some(BackendKind::Strata)
        && (crate::backends::strata_qwen4::gguf_row(&row.args)
            || crate::backends::strata_qwen4::local_pack(&row.file));
    qwen4.then(|| ReaderDownload {
        repo: "unsloth/Qwen4-35B-A3B-GGUF".to_owned(),
        file: "mmproj-BF16.gguf".to_owned(),
        bytes: 902_822_144,
        sha256: "db3ccef727493272bd338ca87a3e186caaf5fe442118de1c561f7e07ac15a70e".to_owned(),
    })
}

/// What the switch reads of one catalog row.
#[derive(Clone, Debug)]
pub(crate) struct RowView {
    /// The engine of the row, `None` for a kind this build does not know.
    pub(crate) kind: Option<BackendKind>,
    /// The model file as the engine opens it.
    pub(crate) file: PathBuf,
    /// The picture reader the launch would load: the last raw `--mmproj`, else the row's `mmproj`.
    pub(crate) reader: Option<PathBuf>,
    /// The row's `args`.
    pub(crate) args: Vec<String>,
    /// The row's `context`, the memory it is launched with, in tokens.
    pub(crate) context: Option<u32>,
    /// The typed `slots` of the row's profile: how many requests it decodes at once.
    slots: Option<u64>,
    /// The typed `vision.projector` is `off`.
    pub(crate) typed_off: bool,
    /// The repository the model came from: `[models.source].repo`, else `model_ref`.
    pub(crate) repo: Option<String>,
    /// The words of the row's `capabilities`.
    capabilities: Vec<String>,
}

impl RowView {
    /// Inkling's own reader is an artifact this app does not prepare; every other Strata model
    /// reads images through a projector GGUF.
    pub(crate) fn switch(&self) -> Option<VisionSwitch> {
        let kind = self.kind?;
        if kind == BackendKind::Strata && crate::backends::strata_inkling::row(&self.args) {
            return Some(VisionSwitch::None);
        }
        if kind == BackendKind::Strata && crate::backends::strata_setup::row(&self.args) {
            return Some(VisionSwitch::Flag { flag: "--vision" });
        }
        Some(kind.capabilities().vision)
    }

    /// The view of `row`, whose relative paths are under `model_dir`.
    pub(crate) fn of(row: &toml::Value, model_dir: &Path) -> Self {
        let text = |name: &str| row.get(name).and_then(toml::Value::as_str);
        let args = strings(row.get("args"));
        let raw = last_option_value(&args, &PROJECTOR_FLAGS);
        let key = text("mmproj").map(str::to_owned);
        Self {
            kind: super::catalog::kind_of(row),
            file: model_dir.join(text("file").unwrap_or_default()),
            reader: raw.or(key).map(|path| model_dir.join(path)),
            args,
            context: (row.get("context").and_then(toml::Value::as_integer))
                .and_then(|tokens| u32::try_from(tokens).ok())
                .filter(|tokens| *tokens > 0),
            slots: row
                .get("profile")
                .and_then(|profile| profile.get("slots"))
                .and_then(toml::Value::as_integer)
                .and_then(|slots| u64::try_from(slots).ok()),
            typed_off: text_at(row, &["profile", "vision", "projector"]) == Some("off"),
            repo: origin_repo(row),
            capabilities: strings(row.get("capabilities")),
        }
    }

    /// Whether the launch of the row loads a reader now, by what the row states: what the engine
    /// declares it needs (a reader file, a flag, both) and no typed `off`.
    pub(crate) fn reads(&self, switch: VisionSwitch) -> bool {
        match switch {
            // A projector fetched from a URL reads images, and the typed `off` leaves it as it is.
            VisionSwitch::ProjectorKey { .. } => {
                (self.reader.is_some() && !self.typed_off) || self.names_projector_url()
            }
            VisionSwitch::ProjectorAndFlag { flag, .. } => {
                self.reader.is_some() && has_option(&self.args, flag)
            }
            // The row's `mmproj` and the flag behind the wrapper, as `ProjectorAndFlag` reads the
            // bare flag: a bare `--vision` is no word of Edge0's.
            VisionSwitch::ProjectorInTemplate(declared) => {
                self.reader.is_some() && states_images(declared, &self.args)
            }
            VisionSwitch::Flag { flag } => has_option(&self.args, flag),
            // The flag with a word of the engine's own that is not its off word: `--vision off`
            // states no images, which is the engine's default.
            VisionSwitch::FlagWithValue { flag, off, .. } => {
                stated_value(&self.args, flag).is_some_and(|word| !word.is_empty() && word != off)
            }
            VisionSwitch::Own | VisionSwitch::None => false,
        }
    }
}

impl RowView {
    /// Whether the row's arguments name a projector by URL (`--mmproj-url`, `-mmu`), which llama.cpp
    /// downloads and loads.
    /// Whether the row decodes two or more requests at once, which keeps a reader that is otherwise
    /// on demand on the card: the rule of `launch::projector::stands_on_card`, read off the row. A
    /// raw `--batch` or `--slots` stands later in the command than the typed `slots` and wins.
    pub(crate) fn decodes_together(&self) -> bool {
        let raw = SLOT_FLAGS
            .iter()
            .filter_map(|flag| stated_value(&self.args, flag)?.parse::<u64>().ok())
            .max();
        raw.or(self.slots).is_some_and(|slots| slots >= 2)
    }

    fn names_projector_url(&self) -> bool {
        PROJECTOR_URL_FLAGS
            .iter()
            .any(|flag| has_option(&self.args, flag))
    }
}

fn strings(value: Option<&toml::Value>) -> Vec<String> {
    value
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(toml::Value::as_str)
        .map(str::to_owned)
        .collect()
}

/// The string at `path` below `row`.
fn text_at<'a>(row: &'a toml::Value, path: &[&str]) -> Option<&'a str> {
    path.iter()
        .try_fold(row, |value, name| value.get(name))
        .and_then(toml::Value::as_str)
}

/// The repository a row came from, when it is a hub id (`owner/name`).
fn origin_repo(row: &toml::Value) -> Option<String> {
    text_at(row, &["source", "repo"])
        .or_else(|| text_at(row, &["model_ref"]))
        .filter(|repo| {
            repo.split_once('/').is_some_and(|(owner, name)| {
                !owner.is_empty()
                    && !name.is_empty()
                    && !name.contains('/')
                    && !owner.starts_with('.')
            })
        })
        .map(str::to_owned)
}

/// `row` changed as `change` asks, in the way `switch` says. Answers whether the row is different:
/// a row that already is as asked is left alone and answers `false`.
pub(crate) fn edit_row(
    row: &mut Row,
    switch: VisionSwitch,
    change: &Change,
    reserve_mib: u64,
) -> bool {
    let before = row.clone();
    match switch {
        VisionSwitch::ProjectorKey { .. } => {
            move_raw_projector(row);
            projector_key(row, change);
        }
        VisionSwitch::ProjectorAndFlag { flag, .. } => {
            move_raw_projector(row);
            projector_and_flag(row, flag, change, reserve_mib);
        }
        VisionSwitch::Flag { flag } => flag_only(row, flag, change),
        VisionSwitch::FlagWithValue { flag, on, .. } => flag_with_value(row, flag, on, change),
        VisionSwitch::ProjectorInTemplate(declared) => in_template(row, declared, change),
        VisionSwitch::Own | VisionSwitch::None => {}
    }
    *row != before
}

/// The row's `args`, the string members.
fn args_of(row: &Row) -> Vec<String> {
    strings(row.get("args"))
}

/// Gives the row these `args`, and writes nothing when they are the ones it has.
fn put_args(row: &mut Row, args: Vec<String>) {
    if args_of(row) != args {
        let list = args.into_iter().map(toml::Value::String).collect();
        row.insert("args".to_owned(), toml::Value::Array(list));
    }
}

/// A raw `--mmproj <path>` of `args` becomes the row's `mmproj`, which the typed `off` can stand
/// beside; the path is kept as it was written, and every other argument stays.
fn move_raw_projector(row: &mut Row) {
    let args = args_of(row);
    let Some(raw) = last_option_value(&args, &PROJECTOR_FLAGS) else {
        return;
    };
    put_args(row, split_options(&args, &PROJECTOR_FLAGS).kept);
    row.insert("mmproj".to_owned(), toml::Value::String(raw));
}

/// llama.cpp: the key names the reader, and the typed `vision.projector` turns it on or off. A
/// reader named by URL (`--mmproj-url`) is a raw pair of `args` nothing typed stops, so off takes it
/// out.
fn projector_key(row: &mut Row, change: &Change) {
    match change {
        Change::On { reader } => {
            put_reader(row, reader.as_deref());
            if let Some(projector) = typed_projector(row) {
                *projector = toml::Value::String("auto".to_owned());
            }
        }
        Change::Off | Change::OffByKey => {
            let args = args_of(row);
            put_args(row, split_options(&args, &PROJECTOR_URL_FLAGS).kept);
            // A row with no reader file reads no images by it: there is nothing more to turn off.
            if !row.contains_key("mmproj") {
                return;
            }
            if matches!(change, Change::OffByKey) {
                row.remove("mmproj");
            } else {
                set_typed_projector(row, "off");
            }
        }
    }
}

/// Strata: the key names the reader, and the row's `args` hold the flag and what a launch with it
/// needs (the image bound and the reserve). "Off" takes the flag out and keeps the rest.
fn projector_and_flag(row: &mut Row, flag: &str, change: &Change, reserve_mib: u64) {
    let mut args = args_of(row);
    match change {
        Change::On { reader } => {
            put_reader(row, reader.as_deref());
            add_flag(&mut args, flag);
            add_option(&mut args, IMAGE_TOKENS_FLAG, IMAGE_TOKENS);
            add_option(&mut args, RESERVE_FLAG, &reserve_mib.to_string());
        }
        Change::Off | Change::OffByKey => args.retain(|arg| arg != flag),
    }
    put_args(row, args);
}

/// Edge0: the key names the reader, and the pair `--strata-arg --vision` of `args` states the
/// images; the launcher writes the engine's launch template from them. Nothing else is needed (no
/// bound on the image and no reserve: the reader runs on the processor). "Off" takes the pair out
/// and leaves the key, so that "on" finds the file again; a row that states the pair already, in
/// whatever spelling, is not given a second one, and no other word of `args` moves.
fn in_template(row: &mut Row, declared: &TemplateReader, change: &Change) {
    let args = args_of(row);
    match change {
        Change::On { reader } => {
            put_reader(row, reader.as_deref());
            put_args(row, wrapped::with_flag(args, declared));
        }
        Change::Off | Change::OffByKey => put_args(row, wrapped::without_flag(args, declared)),
    }
}

/// NInfer: the flag is the whole switch, the weights carry the reader.
fn flag_only(row: &mut Row, flag: &str, change: &Change) {
    let mut args = args_of(row);
    match change {
        Change::On { .. } => add_flag(&mut args, flag),
        Change::Off | Change::OffByKey => args.retain(|arg| arg != flag),
    }
    put_args(row, args);
}

/// Basalt: one flag with a word of the engine's own, the projector inside the model file
/// (`docs/running.md`: "All of them read the projector in place from the model file's
/// `vision/mmproj` section"). On writes the pair the engine's table names
/// (`--vision dynamic`), unless the row states the flag in a spelling its engine already reads —
/// a row that says `--vision cpu`, or a card number, keeps the person's word. Off takes the pair
/// away, which is the engine's own default ("`off` … Default | `off`").
fn flag_with_value(row: &mut Row, flag: &str, on: &str, change: &Change) {
    match change {
        Change::On { .. } => {
            let mut args = args_of(row);
            add_option(&mut args, flag, on);
            put_args(row, args);
        }
        Change::Off | Change::OffByKey => {
            let all = args_of(row);
            let prefix = format!("{flag}=");
            let mut args: Vec<String> = Vec::with_capacity(all.len());
            let mut rest = all.iter();
            while let Some(arg) = rest.next() {
                if arg == flag {
                    // The word of the engine that stands behind the flag goes with it.
                    rest.next();
                } else if !arg.starts_with(&prefix) {
                    args.push(arg.clone());
                }
            }
            put_args(row, args);
        }
    }
}

/// The row's `mmproj` as `reader`, when there is one to name.
fn put_reader(row: &mut Row, reader: Option<&Path>) {
    if let Some(reader) = reader {
        let text = reader.to_string_lossy().into_owned();
        row.insert("mmproj".to_owned(), toml::Value::String(text));
    }
}

fn add_flag(args: &mut Vec<String>, flag: &str) {
    if !has_option(args, flag) {
        args.push(flag.to_owned());
    }
}

/// Adds `option value` unless the arguments state the option, in full or as the abbreviation
/// Strata's argparse reads as the same (`--vram-res`).
fn add_option(args: &mut Vec<String>, option: &str, value: &str) {
    if !names_option_abbreviated(args, option) {
        args.push(option.to_owned());
        args.push(value.to_owned());
    }
}

/// The typed `vision.projector` of the row, when it states one.
fn typed_projector(row: &mut Row) -> Option<&mut toml::Value> {
    row.get_mut("profile")?
        .get_mut("vision")?
        .get_mut("projector")
}

/// States the typed `vision.projector`, making the two tables that hold it when the row has none.
/// A row whose `profile` or `vision` is no table is left as it is.
fn set_typed_projector(row: &mut Row, word: &str) {
    if let Some(vision) = table_in(row, "profile").and_then(|profile| table_in(profile, "vision")) {
        vision.insert("projector".to_owned(), toml::Value::String(word.to_owned()));
    }
}

/// The table `name` of `parent`, made when there is none; `None` where the name holds another
/// kind of value.
fn table_in<'a>(parent: &'a mut Row, name: &str) -> Option<&'a mut Row> {
    parent
        .entry(name)
        .or_insert_with(|| toml::Value::Table(Row::new()))
        .as_table_mut()
}

/// What the model page is told of the images switch of a row: the engine's way, whether the model
/// reads images at all, and the reader "on" loads. `None` for a kind this build does not know.
pub(crate) fn offer(row: &toml::Value, model_dir: &Path) -> Option<VisionOffer> {
    let view = RowView::of(row, model_dir);
    let switch = view.switch()?;
    let (can, reader) = match switch {
        VisionSwitch::ProjectorKey { prefer } | VisionSwitch::ProjectorAndFlag { prefer, .. } => {
            projector_offer(&view, prefer, switch)
        }
        VisionSwitch::ProjectorInTemplate(declared) => {
            projector_offer(&view, declared.prefer, switch)
        }
        VisionSwitch::Flag { flag } | VisionSwitch::FlagWithValue { flag, .. } => {
            let says = has_option(&view.args, flag)
                || view.capabilities.iter().any(|c| c == "vision")
                || (view.kind == Some(BackendKind::Basalt) && holds_reader(&view.file));
            (says.then_some(true), None)
        }
        VisionSwitch::Own | VisionSwitch::None => (None, None),
    };
    Some(VisionOffer {
        switch: VisionSwitchWord::from(switch),
        can,
        reader,
    })
}

/// Whether the model can read images and what "on" would load, for an engine with a reader file:
/// the file the row names or one beside the model, else the one a pair pins, else the model file's
/// own template.
fn projector_offer(
    view: &RowView,
    prefer: &[&str],
    switch: VisionSwitch,
) -> (Option<bool>, Option<VisionReader>) {
    // The engine starts its reader on demand, unless the row decodes several requests at once.
    let on_demand = switch.reader_on_demand() && !view.decodes_together();
    let on_processor = switch.reader_on_processor();
    let on_disk = (view.reader.as_deref())
        .and_then(file_len)
        .or_else(|| beside(&view.file, prefer).map(|(_, bytes)| bytes));
    let reader = on_disk
        .map(|bytes| VisionReader {
            bytes: Some(bytes),
            here: true,
            on_demand,
            on_processor,
        })
        .or_else(|| {
            pinned(view).map(|pin| VisionReader {
                bytes: Some(pin.bytes),
                here: false,
                on_demand,
                on_processor,
            })
        });
    // Never "cannot": a template that names no image proves nothing (`GgufFacts::reads_images`), and
    // a model that has no reader yet is found one when "on" looks for it.
    let can = if reader.is_some() || view.reader.is_some() || view.names_projector_url() {
        Some(true)
    } else {
        file_facts(&header_file(view, switch)).and_then(|facts| facts.reads_images)
    };
    (can, reader)
}

/// The file whose header says what the model reads: the model file itself, or, for a model that is
/// a folder, the text model inside it that the engine's reader is started with.
fn header_file(view: &RowView, switch: VisionSwitch) -> PathBuf {
    match switch {
        VisionSwitch::ProjectorInTemplate(declared) if view.file.is_dir() => {
            view.file.join(declared.text_model)
        }
        _ => view.file.clone(),
    }
}

/// The size of the file at `path`, `None` when it is not a file.
pub(crate) fn file_len(path: &Path) -> Option<u64> {
    let found = std::fs::metadata(path).ok()?;
    found.is_file().then_some(found.len())
}

/// One version of a file: its length and modification time.
type Version = (u64, Option<SystemTime>);

/// What the images switch reads of a GGUF header.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct FileFacts {
    /// The template names an image part (`Some(true)`) or says nothing.
    reads_images: Option<bool>,
    /// The width of the model's embeddings.
    embedding_length: Option<u64>,
    /// What a picture reader projects to.
    projection_dim: Option<u64>,
}

/// The answer per file, with the version it was read at.
type Memo = HashMap<PathBuf, (Version, Option<FileFacts>)>;

/// The files the memo keeps at most; past it, it starts again empty.
const MEMO_FILES: usize = 512;

static FILE_FACTS: LazyLock<Mutex<Memo>> = LazyLock::new(|| Mutex::new(HashMap::new()));

/// The facts the switch reads of the GGUF at `path`, read once per version of the file. `None` for
/// a file that is not there, is no GGUF or cannot be read.
fn file_facts(path: &Path) -> Option<FileFacts> {
    let found = std::fs::metadata(path)
        .ok()
        .filter(|found| found.is_file())?;
    let version = (found.len(), found.modified().ok());
    let known = FILE_FACTS
        .lock_recover()
        .get(path)
        .filter(|(seen, _)| *seen == version)
        .map(|(_, answer)| *answer);
    if let Some(answer) = known {
        return answer;
    }
    let answer = metadata_of(path).map(|facts| FileFacts {
        reads_images: facts.reads_images(),
        embedding_length: facts.embedding_length,
        projection_dim: facts.projection_dim,
    });
    let mut memo = FILE_FACTS.lock_recover();
    if memo.len() >= MEMO_FILES {
        memo.clear();
    }
    memo.insert(path.to_path_buf(), (version, answer));
    answer
}

/// What the card's share of a row that keeps its weights on the card is judged on.
pub(crate) struct ResidentRow<'a> {
    /// The header of the model file.
    pub(crate) header: &'a GgufFacts,
    pub(crate) weights_bytes: u64,
    /// The row's memory, in tokens.
    pub(crate) context: u32,
    pub(crate) card_mib: u64,
    pub(crate) ram_mib: Option<u64>,
}

/// Whether a reader of `reader_bytes` leaves the model where it is, on the card emptied less its
/// reserve: wholly on the card without it and with it, or, for a mixture-of-experts model, partly
/// in system memory without it and with it (the engine's fit makes room for the reader there). A
/// header the cache cannot be sized from is not easy.
pub(crate) fn easy_resident(row: &ResidentRow<'_>, reader_bytes: u64) -> bool {
    let alone = resident_verdict(row, ProjectorBytes::Absent);
    let experts = row.header.expert_count.is_some_and(|count| count > 1);
    let stays =
        alone == Some(FitVerdict::Gpu) || (experts && alone == Some(FitVerdict::SystemMemory));
    stays && resident_verdict(row, ProjectorBytes::Known(reader_bytes)) == alone
}

fn resident_verdict(row: &ResidentRow<'_>, projector: ProjectorBytes) -> Option<FitVerdict> {
    let shape = KvShape::of(row.header).filter(|shape| shape.basis != Basis::Calibration)?;
    let parts = EstimateInput {
        kind: BackendKind::LlamaCpp,
        weights_bytes: Some(row.weights_bytes),
        offloads_weights: false,
        weights_on_the_card: true,
        tokens: u64::from(row.context),
        copies: 1,
        kv: Some(KvSize::of(&StatedCache::default(), &shape, 1)?),
        projector,
    }
    .parts();
    let card = MemoryFacts::of(&MemoryReading {
        total_mib: Some(row.card_mib),
        free_mib: Some(row.card_mib),
        ram_total_mib: row.ram_mib,
        holding: Holding::Absent,
    });
    let memory = screen_reserve::emptied(&card);
    Some(resident::auto_fit_verdict(
        &resident::resident_split(&parts),
        &memory,
    ))
}

/// Whether the reader of a Strata row starts on demand inside the reserve: the row states a reserve
/// of at least what upstream wants for it, and decodes one request at a time (no `--batch`,
/// `--slots` or typed `slots` of two or more, which keep the reader on the card).
pub(crate) fn easy_on_demand(view: &RowView) -> bool {
    let reserve =
        stated_value(&view.args, RESERVE_FLAG).and_then(|value| value.parse::<u64>().ok());
    reserve.is_some_and(|reserve| reserve >= ON_DEMAND_RESERVE_MIB) && !view.decodes_together()
}

/// The value the last statement of `option` in `args` gives, `--option value` or `--option=value`,
/// the option spelled in full or as the abbreviation Strata's argparse reads as the same.
fn stated_value<'a>(args: &'a [String], option: &str) -> Option<&'a str> {
    let mut value = None;
    for (at, arg) in args.iter().enumerate() {
        let (name, inline) = arg
            .split_once('=')
            .map_or((arg.as_str(), None), |(name, text)| (name, Some(text)));
        if matches_abbreviation(name, option) {
            value = inline.or_else(|| args.get(at + 1).map(String::as_str));
        }
    }
    value
}
