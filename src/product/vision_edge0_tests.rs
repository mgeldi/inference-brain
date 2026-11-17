//! The images switch of an Edge0 row (`VisionSwitch::ProjectorInTemplate`), on the pure half of
//! `product::vision`: what "on" and "off" do to the row and to nothing else of it, over a table of the
//! shapes a row comes in (the shipped one, a hand-written one with other words behind
//! `--strata-arg`, one that states the flag in the inline spelling, one with no `args`); what the row
//! reads; what the model page is told for a model that is a folder; where a reader is looked for
//! (inside the folder, or the shipped candidate's pin); and the same edits written into catalog text,
//! comments and Windows-style paths included. Rows are synthetic TOML and the folders are a few small
//! files in a `TempDir`.

use super::catalog::row_table;
use super::vision::{Change, Row, RowView, beside, edit_row, offer, pinned, prefer_of};
use super::vision_edit::{Edit, edit_text};
use crate::backend_kind::BackendKind;
use crate::backend_kind::vision::VisionSwitch;
use crate::product::types::{VisionReader, VisionSwitchWord};
use crate::testkit::{Gguf, TempDir};
use std::path::{Path, PathBuf};

const RESERVE: u64 = 2_717;
const READER: &str = "mmproj-BF16.gguf";

fn switch() -> VisionSwitch {
    BackendKind::Edge0.capabilities().vision
}

fn row(text: &str) -> Row {
    text.parse::<toml::Table>().expect("a row")
}

fn args_of(row: &Row) -> Vec<String> {
    row.get("args")
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(toml::Value::as_str)
        .map(str::to_owned)
        .collect()
}

fn on(reader: Option<&str>) -> Change {
    Change::On {
        reader: reader.map(PathBuf::from),
    }
}

fn view(text: &str, dir: &Path) -> RowView {
    RowView::of(&toml::Value::Table(row(text)), dir)
}

/// The row of the shipped Edge0 pair as the setup writes it, with `tail` after its arguments.
fn shipped(tail: &str) -> String {
    format!(
        "key = \"edge0-145b-q3k\"\nfile = \"Edge0/Edge0-145B-q3k\"\n\
         model_ref = \"Edge0/Edge0-145B-q3k\"\nbackend_kind = \"edge0\"\ncontext = 131072\n\
         args = [\"--model-option\", \"du=q8\", \"--model-option\", \"ple-io=direct\", \
         \"--strata-arg\", \"--vram-reserve-mib\", \"--strata-arg\", \"4096\"]\n{tail}"
    )
}

const SHIPPED_ARGS: [&str; 8] = [
    "--model-option",
    "du=q8",
    "--model-option",
    "ple-io=direct",
    "--strata-arg",
    "--vram-reserve-mib",
    "--strata-arg",
    "4096",
];

// --- the declaration -----------------------------------------------------------------------------

#[test]
fn edge0_names_the_reader_quants_a_projector_engine_names() {
    assert!(matches!(switch(), VisionSwitch::ProjectorInTemplate(_)));
    assert_eq!(prefer_of(switch()), Some(&["BF16", "F16"][..]));
}

// --- the row edit --------------------------------------------------------------------------------

#[test]
fn on_writes_the_key_and_the_wrapped_flag_to_the_shipped_row_and_nothing_else() {
    let mut row = row(&shipped("hint = \"mine\"\n"));
    let before = row.clone();

    assert!(edit_row(
        &mut row,
        switch(),
        &on(Some("/models/m.gguf")),
        RESERVE
    ));

    let mut wanted = SHIPPED_ARGS.map(str::to_owned).to_vec();
    wanted.extend(["--strata-arg".to_owned(), "--vision".to_owned()]);
    assert_eq!(args_of(&row), wanted);
    assert_eq!(row["mmproj"].as_str(), Some("/models/m.gguf"));
    // no companion of Strata's: the reader runs on the processor
    for word in ["--image-max-tokens", "--vram-reserve-mib"] {
        let n = args_of(&row).iter().filter(|arg| *arg == word).count();
        assert_eq!(n, usize::from(word == "--vram-reserve-mib"), "{word}");
    }
    let mut rest = row.clone();
    rest.remove("mmproj");
    rest.insert("args".into(), before["args"].clone());
    assert_eq!(rest, before, "no other key or word moves");

    assert!(
        !edit_row(&mut row, switch(), &on(Some("/models/m.gguf")), RESERVE),
        "on twice is one change"
    );
    assert!(!edit_row(&mut row, switch(), &on(None), RESERVE));
}

#[test]
fn off_takes_the_pair_out_and_keeps_the_key_so_that_on_finds_the_file_again() {
    let mut row = row(&shipped("mmproj = \"/models/m.gguf\"\n"));
    assert!(edit_row(&mut row, switch(), &on(None), RESERVE));
    assert!(edit_row(&mut row, switch(), &Change::Off, RESERVE));
    assert_eq!(args_of(&row), SHIPPED_ARGS);
    assert_eq!(row["mmproj"].as_str(), Some("/models/m.gguf"));
    assert!(!edit_row(&mut row, switch(), &Change::Off, RESERVE));
    assert!(!edit_row(&mut row, switch(), &Change::OffByKey, RESERVE));
    assert!(edit_row(&mut row, switch(), &on(None), RESERVE));
    assert_eq!(args_of(&row).len(), SHIPPED_ARGS.len() + 2);
}

/// A row with these `args`, the key named or not, as a person could have written it.
fn hand_written(args: &[&str], key: bool) -> Row {
    let list = args
        .iter()
        .map(|arg| format!("{arg:?}"))
        .collect::<Vec<_>>()
        .join(", ");
    let key = if key { "mmproj = \"m.gguf\"\n" } else { "" };
    row(&format!(
        "key = \"h\"\nbackend_kind = \"edge0\"\n{key}args = [{list}]\n"
    ))
}

#[test]
fn a_hand_written_row_is_switched_in_place_and_never_gets_the_flag_twice() {
    let other = [
        "--strata-arg",
        "--reasoning-effort",
        "--strata-arg",
        "low",
        "--model-option",
        "du=q4",
    ];
    // the flag stated in the middle, behind the wrapper
    let mut stated = vec!["--strata-arg", "--vision"];
    stated.extend(other);
    let mut row = hand_written(&stated, true);
    assert!(
        !edit_row(&mut row, switch(), &on(None), RESERVE),
        "as it is"
    );
    assert!(edit_row(&mut row, switch(), &Change::Off, RESERVE));
    assert_eq!(args_of(&row), other, "the other words keep their order");

    // the inline spelling is the same word
    let mut row = hand_written(&["--strata-arg=--vision", "--x"], true);
    assert!(!edit_row(&mut row, switch(), &on(None), RESERVE));
    assert!(edit_row(&mut row, switch(), &Change::Off, RESERVE));
    assert_eq!(args_of(&row), ["--x"]);

    // a bare `--vision` is no word of Edge0's: the pair is added beside it, and off leaves it
    let mut row = hand_written(&["--vision"], true);
    assert!(edit_row(&mut row, switch(), &on(None), RESERVE));
    assert_eq!(args_of(&row), ["--vision", "--strata-arg", "--vision"]);
    assert!(edit_row(&mut row, switch(), &Change::Off, RESERVE));
    assert_eq!(args_of(&row), ["--vision"]);

    // a raw llama.cpp spelling of the reader is not moved: the launch refuses it as it is
    let mut row = hand_written(&["--mmproj", "/x.gguf"], false);
    assert!(edit_row(&mut row, switch(), &on(Some("/y.gguf")), RESERVE));
    assert_eq!(
        args_of(&row),
        ["--mmproj", "/x.gguf", "--strata-arg", "--vision"]
    );
    assert_eq!(row["mmproj"].as_str(), Some("/y.gguf"));
}

#[test]
fn a_row_with_no_arguments_is_given_the_pair_and_a_row_already_off_is_left_alone() {
    let mut bare = row("key = \"b\"\nbackend_kind = \"edge0\"\n");
    assert!(!edit_row(&mut bare, switch(), &Change::Off, RESERVE));
    assert!(edit_row(&mut bare, switch(), &on(Some("m.gguf")), RESERVE));
    assert_eq!(args_of(&bare), ["--strata-arg", "--vision"]);
    assert_eq!(bare["mmproj"].as_str(), Some("m.gguf"));

    // "on" with no file to name changes the arguments and leaves a missing key missing
    let mut keyless = row("key = \"b\"\nbackend_kind = \"edge0\"\nargs = [\"--x\"]\n");
    assert!(edit_row(&mut keyless, switch(), &on(None), RESERVE));
    assert!(keyless.get("mmproj").is_none());
}

// --- what a row reads ------------------------------------------------------------------------------

#[test]
fn a_row_reads_images_when_it_names_a_reader_and_states_the_flag_behind_the_wrapper() {
    let dir = Path::new("/models");
    let reads = |text: &str| view(text, dir).reads(switch());
    let with = "args = [\"--strata-arg\", \"--vision\"]\n";
    assert!(reads(&format!("mmproj = \"m.gguf\"\n{with}")));
    assert!(reads(
        "mmproj = \"m.gguf\"\nargs = [\"--model-option\", \"du=q8\", \"--strata-arg=--vision\"]\n"
    ));
    assert!(!reads(with), "no reader file named");
    assert!(
        !reads("mmproj = \"m.gguf\"\nargs = [\"--vision\"]\n"),
        "a bare flag is nobody's word"
    );
    assert!(!reads("mmproj = \"m.gguf\"\nargs = []\n"), "no flag");
    assert!(!reads(&shipped("")), "the shipped row without either");
    assert!(reads(&shipped("mmproj = \"m.gguf\"\n").replace(
        "\"4096\"]",
        "\"4096\", \"--strata-arg\", \"--vision\"]"
    )));
}

// --- the page --------------------------------------------------------------------------------------

/// A folder as the setup leaves an Edge0 model: the text model with the template `template` says,
/// and a reader file of ten bytes when `reader`.
fn folder(tmp: &TempDir, name: &str, template: Option<&str>, reader: bool) -> PathBuf {
    let skeleton = match template {
        Some(text) => Gguf::new()
            .string("general.architecture", "widget")
            .string("tokenizer.chat_template", text)
            .bytes(),
        None => Gguf::new().bytes(),
    };
    tmp.write(format!("{name}/model-skeleton.gguf"), skeleton);
    tmp.write(format!("{name}/experts.bin"), "experts");
    if reader {
        tmp.write(format!("{name}/{READER}"), "0123456789");
    }
    tmp.join(name)
}

fn offered(file: &Path, tail: &str) -> crate::product::types::VisionOffer {
    let text = format!(
        "backend_kind = \"edge0\"\nfile = '{}'\n{tail}",
        file.display()
    );
    offer(&toml::Value::Table(row(&text)), Path::new("/models")).expect("Edge0 has an offer")
}

#[test]
fn a_folder_that_holds_the_reader_is_offered_it_as_here_and_on_the_processor() {
    let tmp = TempDir::new("edge0-offer-here");
    let found = offered(&folder(&tmp, "Own/Folder-q3k", None, true), "");
    assert_eq!(found.switch, VisionSwitchWord::Projector);
    assert_eq!(found.can, Some(true));
    assert_eq!(
        found.reader,
        Some(VisionReader {
            bytes: Some(10),
            here: true,
            on_demand: false,
            on_processor: true,
        })
    );
}

#[test]
fn a_folder_without_the_reader_says_what_its_text_model_says_and_never_no() {
    let tmp = TempDir::new("edge0-offer-header");
    let sees = folder(&tmp, "Own/sees", Some("{{ '<start_of_image>' }}"), false);
    let blind = folder(&tmp, "Own/blind", Some("{{ messages }}"), false);
    let quiet = folder(&tmp, "Own/quiet", None, false);
    assert_eq!(
        offered(&sees, "").can,
        Some(true),
        "the template names images"
    );
    assert_eq!(offered(&sees, "").reader, None, "nothing to size yet");
    assert_eq!(offered(&blind, "").can, None);
    assert_eq!(offered(&quiet, "").can, None);
    let gone = tmp.join("Own/gone");
    let found = offered(&gone, "");
    assert_eq!(
        (found.can, found.reader),
        (None, None),
        "no folder says nothing"
    );
}

#[test]
fn the_folder_of_the_shipped_pair_names_its_pin_before_the_reader_is_fetched() {
    // The setup's folder is `<models>/Edge0/Edge0-145B-q3k`, and so is the row's, whatever the
    // folder holds: the row of an install of the first revision finds the pin the pair states.
    let tmp = TempDir::new("edge0-offer-pinned");
    let file = folder(&tmp, "Edge0/Edge0-145B-q3k", None, false);
    let found = offered(&file, "model_ref = \"Edge0/Edge0-145B-q3k\"\n");
    assert_eq!(found.can, Some(true));
    assert_eq!(
        found.reader,
        Some(VisionReader {
            bytes: Some(907_543_008),
            here: false,
            on_demand: false,
            on_processor: true,
        })
    );
    // another repository's folder of the same name is nobody's pin
    let other = offered(&file, "model_ref = \"someone/Edge0-145B-q3k\"\n");
    assert_eq!(other.reader, None);
}

#[test]
fn only_the_folder_of_the_shipped_pair_finds_its_pin() {
    let dir = Path::new("/models");
    let pin = |text: &str| pinned(&view(text, dir));
    let own = pin(&shipped(""));
    let reader = own.expect("the pair pins a reader");
    assert_eq!(reader.repo, "Edge0/Edge0-145B-q3k");
    assert_eq!(reader.file, READER);
    assert_eq!(reader.bytes, 907_543_008);
    assert_eq!(
        reader.sha256,
        "b1a82259702816a5330d7bd7607cd9676b11780e79ff7348c21103ff3ce49bd0"
    );
    // an absolute folder of the same two last components is the same folder (`file` of a row the
    // setup wrote is absolute)
    let absolute = shipped("").replace(
        "file = \"Edge0/Edge0-145B-q3k\"",
        "file = '/data/models/Edge0/Edge0-145B-q3k'",
    );
    assert_eq!(pin(&absolute), Some(reader));
    // the folders of the other releases state no reader of their own
    for name in ["Edge0-120B-q3k", "Edge0-145B-NVFP4"] {
        let other = shipped("")
            .replace("Edge0/Edge0-145B-q3k", &format!("Edge0/{name}"))
            .replace("key = \"edge0-145b-q3k\"", "key = \"k\"");
        assert_eq!(pin(&other), None, "{name}");
    }
    assert_eq!(
        pin("backend_kind = \"edge0\"\nfile = \"Edge0/Edge0-145B-q3k\"\n"),
        None
    );
}

// --- where a reader is looked for ------------------------------------------------------------------

#[test]
fn a_reader_inside_a_model_folder_is_found_by_the_quant_words_and_a_stranger_is_not() {
    let tmp = TempDir::new("edge0-beside");
    let folder = folder(&tmp, "Own/Folder-q3k", None, false);
    let prefer = prefer_of(switch()).expect("quant words");
    assert_eq!(beside(&folder, prefer), None, "no reader in it");

    tmp.write("Own/Folder-q3k/mmproj-F16.gguf", "0123");
    tmp.write("Own/Folder-q3k/mmproj-BF16.gguf", "012345");
    tmp.write("Own/Folder-q3k/mmproj-other-model-BF16.gguf", "0123456789");
    let (path, bytes) = beside(&folder, prefer).expect("the folder's reader");
    assert_eq!(
        (path.file_name().and_then(|name| name.to_str()), bytes),
        (Some("mmproj-BF16.gguf"), 6),
        "BF16 before F16, and another model's reader is not this one's"
    );
    // a path that is neither a folder nor a file has nothing beside it
    assert_eq!(beside(&tmp.join("Own/gone"), prefer), None);
}

#[test]
fn the_pin_of_the_shipped_pair_lands_inside_the_folder_the_setup_registers() {
    use crate::product::ProductPaths;
    use crate::product::pairs::shipped_candidates;
    use crate::product::service::hf::model_target;
    let offer = shipped_candidates()
        .iter()
        .find(|offer| offer.id == "edge0-145b-q3k")
        .expect("the shipped pair");
    let reader = offer.reader().expect("a pinned reader");
    let paths = ProductPaths::from_root(PathBuf::from("/data/ib"));
    let folder = model_target(&paths, &offer.repo, &offer.file)
        .expect("the folder's weights")
        .parent()
        .expect("a folder")
        .to_path_buf();
    let target = model_target(&paths, &reader.repo, &reader.file).expect("the reader");
    assert_eq!(target.parent(), Some(folder.as_path()));
    assert!(target.ends_with(Path::new("Edge0").join("Edge0-145B-q3k").join(READER)));
}

// --- the edit written into catalog text ------------------------------------------------------------

const CATALOG: &str = r#"# my catalog, written by hand
schema = 2

[settings]
default_model = "e"
default_preset = "balanced"
default_port = 18081
model_dir = "/models"
prompt_cache = false

[backends.edge0]
kind = "edge0"
program = "/runtimes/edge0/edge0-infer"
runtime_dir = "/runtimes/edge0"

[presets.balanced]
args = []

# the Edge0 row, by hand
[[models]]
key = "e"
file = "Edge0/Edge0-145B-q3k"
alias = "e"
purpose = "test"
context = 131072
quant = "Q3_K"
kv = "backend-default"
backend = "edge0"
backend_kind = "edge0"
backend_runtime = "edge0"
hint = "mine"
args = [
    "--model-option", "du=q8",   # the projection
    "--strata-arg", "--vram-reserve-mib", "--strata-arg", "4096",
]

# another row, which no edit of `e` touches
[[models]]
key = "other"
file = "other.gguf"
alias = "other"
purpose = "test"
context = 8192
quant = "Q4"
kv = "q8_0"
backend = "llama-cpp"
backend_kind = "llama-cpp"
hint = "mine"
args = ["-t", "2"]
"#;

fn run(text: &str, change: &Change) -> Option<String> {
    let before = row_table(text, "e").expect("the row");
    let edit = Edit {
        switch: switch(),
        change,
        reserve_mib: RESERVE,
    };
    edit_text(text, "e", &before, &edit).expect("the edit")
}

#[test]
fn the_switch_is_written_into_the_text_of_a_hand_written_row_and_every_other_byte_stays() {
    let reader = on(Some("/models/Edge0/Edge0-145B-q3k/mmproj-BF16.gguf"));
    let switched = run(CATALOG, &reader).expect("on changes the row");

    let table = row_table(&switched, "e").expect("the row");
    assert_eq!(
        table["mmproj"].as_str(),
        Some("/models/Edge0/Edge0-145B-q3k/mmproj-BF16.gguf")
    );
    assert_eq!(
        args_of(&table),
        [
            "--model-option",
            "du=q8",
            "--strata-arg",
            "--vram-reserve-mib",
            "--strata-arg",
            "4096",
            "--strata-arg",
            "--vision"
        ]
    );
    assert!(switched.starts_with("# my catalog, written by hand\nschema = 2\n"));
    assert!(switched.contains("# the Edge0 row, by hand"), "{switched}");
    assert!(switched.contains("# the projection"), "{switched}");
    assert_eq!(
        row_table(&switched, "other").expect("another row"),
        row_table(CATALOG, "other").expect("another row"),
        "no other row moves"
    );
    assert_eq!(run(&switched, &reader), None, "on twice writes nothing");

    let off = run(&switched, &Change::Off).expect("off changes the row");
    let table = row_table(&off, "e").expect("the row");
    assert_eq!(
        args_of(&table).len(),
        6,
        "the pair is out and every other word is not"
    );
    assert!(table.contains_key("mmproj"), "the key stays");
    assert!(off.contains("# the projection"), "{off}");
    assert_eq!(run(&off, &Change::Off), None, "off twice writes nothing");
}

/// The Windows form of a path: drive letter, backslashes and a space in a folder name.
#[test]
fn a_windows_path_with_a_space_goes_into_the_key_and_reads_back_as_it_was() {
    let path = r"D:\Data Files\InferenceBrain\models\Edge0\Edge0-145B-q3k\mmproj-BF16.gguf";
    let switched = run(CATALOG, &on(Some(path))).expect("on");
    let table = row_table(&switched, "e").expect("the row");
    assert_eq!(table["mmproj"].as_str(), Some(path));
    assert_eq!(run(&switched, &on(Some(path))), None);
    // the row reads it back as a path of the models folder
    let dir = Path::new("/models");
    let reads = RowView::of(&toml::Value::Table(table), dir);
    assert!(reads.reads(switch()));
}
