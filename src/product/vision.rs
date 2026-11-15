//! The images switch of a catalog row, as plain functions: which picture reader a model gets, what
//! "on" and "off" do to a row, what a model page is told of it, and whether a reader fits easily.
//!
//! The engine's own way is `BackendKind::capabilities().vision` (`VisionSwitch`); this module
//! applies it to a row and never branches on the kind. Nothing here reaches the network or writes
//! a file: the two small reads are a model's folder (`beside`) and a file's header
//! (`file_reads_images`, remembered per version of the file, because the model summary asks on
//! every poll). The action that downloads and writes is `service::vision`.
//!
//! **The row edit** ([`edit_row`]) changes the declared flag and its companions and nothing else
//! of the row: Strata's `--vision`, its `mmproj` key, `--image-max-tokens` and
//! `--vram-reserve-mib`; llama.cpp's `mmproj` key and the typed `vision.projector`; NInfer's
//! `--vision`. A raw `--mmproj` of `args` moves into the key first, because the typed `off` is
//! refused next to it. Every other token of `args` stays where it is, and an edit that finds the row
//! as it wants it changes nothing, so "on" twice is one change.
//!
//! **The choice** of a reader ([`choose`]) is by the engine's `prefer` words, then by size, then by
//! the name's likeness to the model file's. **Easily fits** ([`easy_resident`],
//! [`easy_on_demand`]) is the rule of the design "Vision by default", section 3.2, for a row: the
//! reader changes nothing of how the model is placed. Start at [`edit_row`] and [`offer`].

use crate::backend_kind::BackendKind;
use crate::backend_kind::vision::VisionSwitch;
use crate::launch::argv::{has_option, last_option_value, split_options};
use crate::launch::estimate::EstimateInput;
use crate::launch::kv_precision::StatedCache;
use crate::launch::kv_shape::{Basis, KvShape};
use crate::launch::kv_size::KvSize;
use crate::launch::projector::ProjectorBytes;
use crate::launcher::fit::{resident, screen_reserve};
use crate::launcher::preflight::{Holding, MemoryFacts, MemoryReading};
use crate::model_file::chat_template::reads_images_in_file;
use crate::model_file::gguf::GgufFacts;
use crate::product::types::{VisionOffer, VisionReader, VisionSwitchWord};
use crate::protocol::models::FitVerdict;
use crate::sync::LockExt;
use std::cmp::Reverse;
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
}

/// Whether `name` is the name of a picture reader file: a GGUF that says `mmproj`.
pub(crate) fn is_reader_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower.ends_with(".gguf") && lower.contains("mmproj")
}

/// The reader among `files` for a model file named `model`: the one whose quant word comes first in
/// `prefer`; else the smallest; ties go to the name that shares the longest start with the model's.
pub(crate) fn choose<'a>(
    files: &'a [ReaderFile],
    prefer: &[&str],
    model: &str,
) -> Option<&'a ReaderFile> {
    files.iter().min_by_key(|file| {
        let rank = prefer.iter().position(|word| names_word(&file.path, word));
        let (rank, size) = match rank {
            Some(rank) => (rank, 0),
            None => (prefer.len(), file.bytes),
        };
        (
            rank,
            size,
            Reverse(shared_start(leaf(&file.path), leaf(model))),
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
fn names_word(path: &str, word: &str) -> bool {
    leaf(path)
        .split(|ch: char| !ch.is_ascii_alphanumeric())
        .any(|part| part.eq_ignore_ascii_case(word))
}

/// How many characters the two names share at their start, in any case.
fn shared_start(left: &str, right: &str) -> usize {
    left.chars()
        .zip(right.chars())
        .take_while(|(a, b)| a.eq_ignore_ascii_case(b))
        .count()
}

/// The reader that lies in the folder of the model file `model`, chosen by `prefer`, and its size.
/// A model that is not there has no folder to look in.
pub(crate) fn beside(model: &Path, prefer: &[&str]) -> Option<(PathBuf, u64)> {
    let folder = model.parent().filter(|_| model.is_file())?;
    let files: Vec<ReaderFile> = std::fs::read_dir(folder)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            // the name first: a folder of many models is read on every refresh of the catalog
            let found = is_reader_name(&name)
                .then(|| std::fs::metadata(entry.path()).ok())
                .flatten()?;
            found.is_file().then_some(ReaderFile {
                path: name,
                bytes: found.len(),
            })
        })
        .collect();
    let model_name = model.file_name()?.to_string_lossy();
    let chosen = choose(&files, prefer, &model_name)?;
    Some((folder.join(&chosen.path), chosen.bytes))
}

/// The quant words an engine with a reader file wants, the first wanted first; `None` for an engine
/// whose switch has no such file.
pub(crate) fn prefer_of(switch: VisionSwitch) -> Option<&'static [&'static str]> {
    match switch {
        VisionSwitch::ProjectorKey { prefer } | VisionSwitch::ProjectorAndFlag { prefer, .. } => {
            Some(prefer)
        }
        VisionSwitch::Flag { .. } | VisionSwitch::Own | VisionSwitch::None => None,
    }
}

/// A picture reader a shipped pair pins for the row, when the row is the model of such a pair.
/// The pins are the candidates' (`pairs`), which state none yet: this is where they will be read.
pub(crate) fn pinned(_row: &RowView) -> Option<ReaderDownload> {
    None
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
    /// The typed `vision.projector` is `off`.
    pub(crate) typed_off: bool,
    /// The repository the model came from: `[models.source].repo`, else `model_ref`.
    pub(crate) repo: Option<String>,
    /// The words of the row's `capabilities`.
    capabilities: Vec<String>,
}

impl RowView {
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
            typed_off: text_at(row, &["profile", "vision", "projector"]) == Some("off"),
            repo: origin_repo(row),
            capabilities: strings(row.get("capabilities")),
        }
    }

    /// Whether the launch of the row loads a reader now, by what the row states: what the engine
    /// declares it needs (a reader file, a flag, both) and no typed `off`.
    pub(crate) fn reads(&self, switch: VisionSwitch) -> bool {
        match switch {
            VisionSwitch::ProjectorKey { .. } => self.reader.is_some() && !self.typed_off,
            VisionSwitch::ProjectorAndFlag { flag, .. } => {
                self.reader.is_some() && has_option(&self.args, flag)
            }
            VisionSwitch::Flag { flag } => has_option(&self.args, flag),
            VisionSwitch::Own | VisionSwitch::None => false,
        }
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

/// llama.cpp: the key names the reader, and the typed `vision.projector` turns it on or off.
fn projector_key(row: &mut Row, change: &Change) {
    match change {
        Change::On { reader } => {
            put_reader(row, reader.as_deref());
            if let Some(projector) = typed_projector(row) {
                *projector = toml::Value::String("auto".to_owned());
            }
        }
        // A row with no reader reads no images: there is nothing to turn off.
        Change::Off if row.contains_key("mmproj") => set_typed_projector(row, "off"),
        Change::Off => {}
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
        Change::Off => args.retain(|arg| arg != flag),
    }
    put_args(row, args);
}

/// NInfer: the flag is the whole switch, the weights carry the reader.
fn flag_only(row: &mut Row, flag: &str, change: &Change) {
    let mut args = args_of(row);
    match change {
        Change::On { .. } => add_flag(&mut args, flag),
        Change::Off => args.retain(|arg| arg != flag),
    }
    put_args(row, args);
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

fn add_option(args: &mut Vec<String>, option: &str, value: &str) {
    if !has_option(args, option) {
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
    let switch = view.kind?.capabilities().vision;
    let (can, reader) = match switch {
        VisionSwitch::ProjectorKey { prefer } | VisionSwitch::ProjectorAndFlag { prefer, .. } => {
            projector_offer(&view, prefer)
        }
        VisionSwitch::Flag { flag } => {
            let says =
                has_option(&view.args, flag) || view.capabilities.iter().any(|c| c == "vision");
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
fn projector_offer(view: &RowView, prefer: &[&str]) -> (Option<bool>, Option<VisionReader>) {
    let on_disk = (view.reader.as_deref())
        .and_then(file_len)
        .or_else(|| beside(&view.file, prefer).map(|(_, bytes)| bytes));
    let reader = on_disk
        .map(|bytes| VisionReader {
            bytes: Some(bytes),
            here: true,
        })
        .or_else(|| {
            pinned(view).map(|pin| VisionReader {
                bytes: Some(pin.bytes),
                here: false,
            })
        });
    let can = if reader.is_some() || view.reader.is_some() {
        Some(true)
    } else {
        file_reads_images(&view.file)
    };
    (can, reader)
}

/// The size of the file at `path`, `None` when it is not a file.
pub(crate) fn file_len(path: &Path) -> Option<u64> {
    let found = std::fs::metadata(path).ok()?;
    found.is_file().then_some(found.len())
}

/// One version of a file: its length and modification time.
type Version = (u64, Option<SystemTime>);

/// The answer per file, with the version it was read at.
type Memo = HashMap<PathBuf, (Version, Option<bool>)>;

/// The files the memo keeps at most; past it, it starts again empty.
const MEMO_FILES: usize = 512;

static READS_IMAGES: LazyLock<Mutex<Memo>> = LazyLock::new(|| Mutex::new(HashMap::new()));

/// Whether the model file at `path` says in its own chat template that it reads images, read once
/// per version of the file. `None` for a file that is not there, is no GGUF or says nothing.
pub(crate) fn file_reads_images(path: &Path) -> Option<bool> {
    let found = std::fs::metadata(path)
        .ok()
        .filter(|found| found.is_file())?;
    let version = (found.len(), found.modified().ok());
    let known = READS_IMAGES
        .lock_recover()
        .get(path)
        .filter(|(seen, _)| *seen == version)
        .map(|(_, answer)| *answer);
    if let Some(answer) = known {
        return answer;
    }
    let answer = reads_images_in_file(path);
    let mut memo = READS_IMAGES.lock_recover();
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

/// Whether a reader of `reader_bytes` changes nothing for a model that stands on the card: the
/// resident fit says `gpu` without it and with it, on the card emptied less its reserve. A header
/// the cache cannot be sized from is not easy.
pub(crate) fn easy_resident(row: &ResidentRow<'_>, reader_bytes: u64) -> bool {
    [ProjectorBytes::Absent, ProjectorBytes::Known(reader_bytes)]
        .into_iter()
        .all(|projector| resident_verdict(row, projector) == Some(FitVerdict::Gpu))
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
    Some(resident::verdict(
        &resident::resident_split(&parts),
        &memory,
    ))
}

/// Whether the reader of a Strata row starts on demand inside the reserve: the row states a reserve
/// of at least what upstream wants for it, and no `--batch` or `--slots` of two or more, which keep
/// the reader on the card.
pub(crate) fn easy_on_demand(args: &[String]) -> bool {
    let number =
        |options: &[&str]| -> Option<u64> { last_option_value(args, options)?.parse().ok() };
    number(&[RESERVE_FLAG]).is_some_and(|reserve| reserve >= ON_DEMAND_RESERVE_MIB)
        && number(&SLOT_FLAGS).is_none_or(|slots| slots < 2)
}
