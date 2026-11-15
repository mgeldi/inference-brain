//! The pure half of the images switch (`product::vision`): which picture reader is chosen, what "on"
//! and "off" do to a row of each engine and to nothing else of it, what a model page is told, and
//! the rule of "easily fits". Rows are synthetic TOML; the only files are a few empty ones in a
//! `TempDir`, and the headers are built by `testkit::Gguf`.

use super::vision::{
    Change, ReaderFile, ResidentRow, Row, RowView, beside, choose, easy_on_demand, easy_resident,
    edit_row, is_reader_name, offer, prefer_of,
};
use crate::backend_kind::BackendKind;
use crate::backend_kind::vision::VisionSwitch;
use crate::model_file::gguf::{Want, read_from};
use crate::product::types::{VisionReader, VisionSwitchWord};
use crate::testkit::{Gguf, TempDir};
use std::io::BufReader;
use std::path::{Path, PathBuf};

const RESERVE: u64 = 2_717;

fn switch_of(kind: BackendKind) -> VisionSwitch {
    kind.capabilities().vision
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

fn text_of<'a>(row: &'a Row, key: &str) -> Option<&'a str> {
    row.get(key).and_then(toml::Value::as_str)
}

fn typed_projector(row: &Row) -> Option<&str> {
    row.get("profile")?
        .get("vision")?
        .get("projector")?
        .as_str()
}

fn on(reader: Option<&str>) -> Change {
    Change::On {
        reader: reader.map(PathBuf::from),
    }
}

fn files(items: &[(&str, u64)]) -> Vec<ReaderFile> {
    items
        .iter()
        .map(|(path, bytes)| ReaderFile {
            path: (*path).to_owned(),
            bytes: *bytes,
        })
        .collect()
}

// --- the choice ------------------------------------------------------------------------------------

#[test]
fn the_first_quant_word_the_engine_wants_wins_whatever_the_sizes_are() {
    let listed = files(&[
        ("mmproj-BF16.gguf", 700),
        ("mmproj-F16.gguf", 900),
        ("mmproj-F32.gguf", 100),
    ]);
    let pick = |prefer: &[&str]| choose(&listed, prefer, "model-Q4.gguf").map(|f| f.path.as_str());
    assert_eq!(pick(&["F16", "BF16"]), Some("mmproj-F16.gguf"), "llama.cpp");
    assert_eq!(pick(&["BF16", "F16"]), Some("mmproj-BF16.gguf"), "Strata");
}

#[test]
fn a_projector_that_states_no_wanted_word_is_chosen_by_size_and_a_wanted_one_beats_it() {
    let listed = files(&[("mmproj-Q8_0.gguf", 600), ("mmproj-F32.gguf", 1_800)]);
    assert_eq!(
        choose(&listed, &["F16", "BF16"], "m.gguf").map(|f| f.path.as_str()),
        Some("mmproj-Q8_0.gguf"),
        "the smallest when no word is wanted"
    );
    let with_f16 = files(&[("mmproj-Q8_0.gguf", 100), ("mmproj-F16.gguf", 900)]);
    assert_eq!(
        choose(&with_f16, &["F16", "BF16"], "m.gguf").map(|f| f.path.as_str()),
        Some("mmproj-F16.gguf")
    );
}

#[test]
fn the_name_that_starts_like_the_models_wins_a_tie() {
    let listed = files(&[
        ("mmproj-Other-F16.gguf", 900),
        ("mmproj-Widget-7B-F16.gguf", 900),
    ]);
    let chosen = choose(&listed, &["F16", "BF16"], "mmproj-Widget-7B-Q4_K_M.gguf");
    assert_eq!(
        chosen.map(|f| f.path.as_str()),
        Some("mmproj-Widget-7B-F16.gguf")
    );
    assert_eq!(choose(&[], &["F16"], "m.gguf"), None, "nothing listed");
}

#[test]
fn a_word_is_a_whole_word_of_the_file_name_and_never_part_of_another() {
    // `F16` is not found inside `BF16`, so only the word that is there ranks.
    let listed = files(&[("folder/mmproj-BF16.gguf", 10), ("mmproj-F16.gguf", 20)]);
    assert_eq!(
        choose(&listed, &["F16"], "m.gguf").map(|f| f.path.as_str()),
        Some("mmproj-F16.gguf")
    );
}

#[test]
fn a_reader_name_says_mmproj_and_is_a_gguf() {
    for name in [
        "mmproj-F16.gguf",
        "Model-mmproj-f16.GGUF",
        "mmproj-mistralai_Mistral-Small-3.2-24B-Instruct-2506-f16.gguf",
    ] {
        assert!(is_reader_name(name), "{name}");
    }
    for name in ["model-Q4.gguf", "mmproj-F16.bin", "mmproj.txt", "readme.md"] {
        assert!(!is_reader_name(name), "{name}");
    }
}

#[test]
fn a_reader_beside_the_model_is_found_by_the_engines_words() {
    let tmp = TempDir::new("vision-beside");
    let model = tmp.write("owner/repo/Widget-Q4.gguf", "model");
    tmp.write("owner/repo/other-Q4.gguf", "another model");
    tmp.write("owner/repo/mmproj-BF16.gguf", "bf16 reader");
    tmp.write("owner/repo/mmproj-F16.gguf", "f16");
    tmp.write("elsewhere/mmproj-F16.gguf", "not beside");

    let (path, bytes) = beside(&model, &["F16", "BF16"]).expect("a reader beside");
    assert_eq!(
        path.file_name().and_then(|n| n.to_str()),
        Some("mmproj-F16.gguf")
    );
    assert_eq!(bytes, 3);
    let (path, _) = beside(&model, &["BF16", "F16"]).expect("a reader beside");
    assert_eq!(
        path.file_name().and_then(|n| n.to_str()),
        Some("mmproj-BF16.gguf")
    );

    let alone = tmp.write("alone/Widget-Q4.gguf", "model");
    assert_eq!(beside(&alone, &["F16"]), None, "no reader in its folder");
    assert_eq!(beside(Path::new("/no/such/folder/m.gguf"), &["F16"]), None);
}

// --- the row edit: llama.cpp ------------------------------------------------------------------------

const LLAMA_ROW: &str = r#"
key = "widget"
file = "widget.gguf"
alias = "widget"
context = 32768
env = ["A=1"]
args = ["-t", "6", "--mmproj", "/models/mm.gguf", "-ngl", "99", "--flash-attn", "on"]
"#;

#[test]
fn a_raw_projector_moves_into_the_key_and_nothing_else_of_args_moves() {
    let mut row = row(LLAMA_ROW);
    let before = row.clone();

    assert!(edit_row(
        &mut row,
        switch_of(BackendKind::LlamaCpp),
        &on(None),
        RESERVE
    ));

    assert_eq!(text_of(&row, "mmproj"), Some("/models/mm.gguf"));
    assert_eq!(
        args_of(&row),
        ["-t", "6", "-ngl", "99", "--flash-attn", "on"]
    );
    for key in ["key", "file", "alias", "context", "env"] {
        assert_eq!(row.get(key), before.get(key), "{key} is not the switch's");
    }
    assert!(
        typed_projector(&row).is_none(),
        "on states no typed word of its own"
    );
}

#[test]
fn off_keeps_the_reader_in_the_key_and_states_the_typed_word_once() {
    let switch = switch_of(BackendKind::LlamaCpp);
    let mut row = row(LLAMA_ROW);

    assert!(edit_row(&mut row, switch, &Change::Off, RESERVE));
    assert_eq!(
        text_of(&row, "mmproj"),
        Some("/models/mm.gguf"),
        "on finds it again"
    );
    assert_eq!(typed_projector(&row), Some("off"));
    assert_eq!(
        args_of(&row),
        ["-t", "6", "-ngl", "99", "--flash-attn", "on"]
    );

    let off = row.clone();
    assert!(
        !edit_row(&mut row, switch, &Change::Off, RESERVE),
        "off twice is one change"
    );
    assert_eq!(row, off);
}

#[test]
fn on_after_off_turns_the_typed_word_back_and_a_second_on_changes_nothing() {
    let switch = switch_of(BackendKind::LlamaCpp);
    let mut row = row(LLAMA_ROW);
    edit_row(&mut row, switch, &Change::Off, RESERVE);

    assert!(edit_row(&mut row, switch, &on(None), RESERVE));
    assert_eq!(typed_projector(&row), Some("auto"));
    assert_eq!(text_of(&row, "mmproj"), Some("/models/mm.gguf"));

    let again = row.clone();
    assert!(!edit_row(&mut row, switch, &on(None), RESERVE));
    assert_eq!(row, again);
}

#[test]
fn a_row_with_no_reader_has_nothing_to_turn_off_and_on_names_the_one_found() {
    let switch = switch_of(BackendKind::LlamaCpp);
    let mut row = row("key = \"w\"\nfile = \"w.gguf\"\nargs = [\"-t\", \"6\"]\n");
    let before = row.clone();

    assert!(!edit_row(&mut row, switch, &Change::Off, RESERVE));
    assert_eq!(row, before);

    assert!(edit_row(
        &mut row,
        switch,
        &on(Some("/m/dir/mm.gguf")),
        RESERVE
    ));
    assert_eq!(text_of(&row, "mmproj"), Some("/m/dir/mm.gguf"));
    assert_eq!(args_of(&row), ["-t", "6"]);
    assert!(
        typed_projector(&row).is_none(),
        "a row that states no word gains none"
    );
}

#[test]
fn the_other_forms_of_a_raw_projector_move_too() {
    let switch = switch_of(BackendKind::LlamaCpp);
    for raw in [&["-mm", "/x/mm.gguf"][..], &["--mmproj=/x/mm.gguf"][..]] {
        let mut args = vec!["-t".to_owned(), "2".to_owned()];
        args.extend(raw.iter().map(|word| (*word).to_owned()));
        let mut row = Row::new();
        row.insert(
            "args".into(),
            toml::Value::Array(args.into_iter().map(toml::Value::String).collect()),
        );
        edit_row(&mut row, switch, &Change::Off, RESERVE);
        assert_eq!(text_of(&row, "mmproj"), Some("/x/mm.gguf"), "{raw:?}");
        assert_eq!(args_of(&row), ["-t", "2"], "{raw:?}");
    }
}

#[test]
fn a_profile_the_row_has_keeps_its_other_knobs() {
    let switch = switch_of(BackendKind::LlamaCpp);
    let mut row = row(
        "key = \"w\"\nmmproj = \"mm.gguf\"\n[profile]\nkv = \"q8_0\"\n[profile.sampling]\ntemperature = \"0.7\"\n",
    );

    assert!(edit_row(&mut row, switch, &Change::Off, RESERVE));

    let profile = row.get("profile").expect("the profile");
    assert_eq!(profile["kv"].as_str(), Some("q8_0"));
    assert_eq!(profile["sampling"]["temperature"].as_str(), Some("0.7"));
    assert_eq!(profile["vision"]["projector"].as_str(), Some("off"));
}

// --- the row edit: Strata ---------------------------------------------------------------------------

const STRATA_ROW: &str = r#"
key = "swift"
file = "swift.gguf"
context = 262144
args = ["--pack", "/models/swift.prepared/pack", "--mtp", "/models/swift.prepared/mtp", "--vram-reserve-mib", "3000", "--expert-cache", "auto"]
"#;

#[test]
fn strata_on_adds_the_flag_the_image_bound_and_the_reserve_it_lacks_and_names_the_reader() {
    let switch = switch_of(BackendKind::Strata);
    let mut row = row("key = \"s\"\nargs = [\"--pack\", \"/p\", \"--kv\", \"int8\"]\n");

    assert!(edit_row(&mut row, switch, &on(Some("/m/mm.gguf")), RESERVE));

    assert_eq!(text_of(&row, "mmproj"), Some("/m/mm.gguf"));
    assert_eq!(
        args_of(&row),
        [
            "--pack",
            "/p",
            "--kv",
            "int8",
            "--vision",
            "--image-max-tokens",
            "1024",
            "--vram-reserve-mib",
            "2717"
        ]
    );
    let done = row.clone();
    assert!(
        !edit_row(&mut row, switch, &on(Some("/m/mm.gguf")), RESERVE),
        "on twice"
    );
    assert_eq!(row, done);
}

#[test]
fn strata_on_keeps_a_reserve_and_a_bound_the_row_states() {
    let switch = switch_of(BackendKind::Strata);
    let mut row = row(STRATA_ROW);
    let mut args = args_of(&row);
    args.extend(["--image-max-tokens".into(), "512".into()]);
    row.insert(
        "args".into(),
        toml::Value::Array(args.into_iter().map(toml::Value::String).collect()),
    );

    assert!(edit_row(&mut row, switch, &on(Some("/m/mm.gguf")), RESERVE));

    let args = args_of(&row);
    assert_eq!(args.last().map(String::as_str), Some("--vision"));
    assert_eq!(
        args.iter().filter(|a| *a == "--vram-reserve-mib").count(),
        1
    );
    assert!(
        args.windows(2).any(|w| w == ["--vram-reserve-mib", "3000"]),
        "{args:?}"
    );
    assert!(
        args.windows(2).any(|w| w == ["--image-max-tokens", "512"]),
        "{args:?}"
    );
}

#[test]
fn strata_off_takes_out_the_flag_and_only_the_flag() {
    let switch = switch_of(BackendKind::Strata);
    let mut row = row(STRATA_ROW);
    edit_row(&mut row, switch, &on(Some("/m/mm.gguf")), RESERVE);
    let on_state = row.clone();

    assert!(edit_row(&mut row, switch, &Change::Off, RESERVE));

    assert_eq!(
        text_of(&row, "mmproj"),
        Some("/m/mm.gguf"),
        "the reader stays"
    );
    let expected: Vec<String> = args_of(&on_state)
        .into_iter()
        .filter(|arg| arg != "--vision")
        .collect();
    assert_eq!(args_of(&row), expected, "the bound and the reserve stay");
    assert!(args_of(&row).contains(&"--image-max-tokens".to_owned()));
    let off = row.clone();
    assert!(
        !edit_row(&mut row, switch, &Change::Off, RESERVE),
        "off twice"
    );
    assert_eq!(row, off);
}

#[test]
fn a_hand_written_strata_row_switches_in_place_both_ways() {
    // The owner's row: `--vision` raw, the reader in the key, every companion stated.
    let switch = switch_of(BackendKind::Strata);
    let mut row = row(
        "key = \"own\"\nmmproj = \"vision/mm.gguf\"\nargs = [\"--pack\", \"/p\", \"--image-max-tokens\", \"1024\", \"--vram-reserve-mib\", \"2717\", \"--vision\", \"--batch\", \"1\"]\n",
    );
    assert!(
        !edit_row(&mut row, switch, &on(None), RESERVE),
        "already on"
    );

    assert!(edit_row(&mut row, switch, &Change::Off, RESERVE));
    assert_eq!(
        args_of(&row),
        [
            "--pack",
            "/p",
            "--image-max-tokens",
            "1024",
            "--vram-reserve-mib",
            "2717",
            "--batch",
            "1"
        ]
    );
    assert!(edit_row(&mut row, switch, &on(None), RESERVE));
    assert_eq!(args_of(&row).last().map(String::as_str), Some("--vision"));
    assert_eq!(
        text_of(&row, "mmproj"),
        Some("vision/mm.gguf"),
        "the key is the row's own"
    );
}

#[test]
fn strata_moves_a_raw_projector_into_the_key_too() {
    let mut row = row(
        "key = \"s\"\nargs = [\"--pack\", \"/p\", \"--mmproj\", \"/m/raw.gguf\", \"--vision\"]\n",
    );
    edit_row(
        &mut row,
        switch_of(BackendKind::Strata),
        &Change::Off,
        RESERVE,
    );
    assert_eq!(text_of(&row, "mmproj"), Some("/m/raw.gguf"));
    assert_eq!(args_of(&row), ["--pack", "/p"]);
}

// --- the row edit: the flag engine and the engines with none -----------------------------------------

#[test]
fn ninfer_is_the_flag_alone() {
    let switch = switch_of(BackendKind::NInfer);
    let mut row = row("key = \"n\"\nargs = [\"--max-context\", \"4096\", \"--vision\"]\n");

    assert!(
        !edit_row(&mut row, switch, &on(None), RESERVE),
        "already on"
    );
    assert!(edit_row(&mut row, switch, &Change::Off, RESERVE));
    assert_eq!(args_of(&row), ["--max-context", "4096"]);
    assert!(!edit_row(&mut row, switch, &Change::Off, RESERVE));
    assert!(edit_row(&mut row, switch, &on(None), RESERVE));
    assert_eq!(args_of(&row), ["--max-context", "4096", "--vision"]);
    assert!(row.get("mmproj").is_none(), "the weights carry the reader");
}

#[test]
fn an_engine_with_no_switch_is_left_alone() {
    for kind in [
        BackendKind::Vllm,
        BackendKind::FreeToken,
        BackendKind::Edge0,
        BackendKind::PolyStrata,
    ] {
        let mut row =
            row("key = \"x\"\nmmproj = \"mm.gguf\"\nargs = [\"--vision\", \"--mmproj\", \"y\"]\n");
        let before = row.clone();
        assert!(
            !edit_row(&mut row, switch_of(kind), &Change::Off, RESERVE),
            "{kind:?}"
        );
        assert!(
            !edit_row(&mut row, switch_of(kind), &on(Some("/z")), RESERVE),
            "{kind:?}"
        );
        assert_eq!(row, before, "{kind:?}");
    }
}

#[test]
fn only_the_two_projector_engines_name_the_wanted_quants() {
    for kind in BackendKind::ALL {
        let wanted = prefer_of(switch_of(kind));
        let has_file = matches!(
            switch_of(kind),
            VisionSwitch::ProjectorKey { .. } | VisionSwitch::ProjectorAndFlag { .. }
        );
        assert_eq!(wanted.is_some(), has_file, "{kind:?}");
    }
}

// --- what a row reads now and what the page is told --------------------------------------------------

fn view(text: &str) -> RowView {
    RowView::of(&toml::Value::Table(row(text)), Path::new("/models"))
}

#[test]
fn a_row_reads_images_by_what_its_engine_needs_stated() {
    let llama = switch_of(BackendKind::LlamaCpp);
    assert!(view("mmproj = \"m.gguf\"\n").reads(llama));
    assert!(view("args = [\"--mmproj\", \"/m.gguf\"]\n").reads(llama));
    assert!(!view("args = []\n").reads(llama));
    assert!(
        !view("mmproj = \"m.gguf\"\n[profile.vision]\nprojector = \"off\"\n").reads(llama),
        "the typed off"
    );

    let strata = switch_of(BackendKind::Strata);
    assert!(view("mmproj = \"m.gguf\"\nargs = [\"--vision\"]\n").reads(strata));
    assert!(
        !view("mmproj = \"m.gguf\"\nargs = []\n").reads(strata),
        "no flag"
    );
    assert!(!view("args = [\"--vision\"]\n").reads(strata), "no reader");

    assert!(view("args = [\"--vision\"]\n").reads(switch_of(BackendKind::NInfer)));
    assert!(!view("args = [\"--vision\"]\n").reads(switch_of(BackendKind::Vllm)));
}

fn offer_of(text: &str, dir: &Path) -> crate::product::types::VisionOffer {
    offer(&toml::Value::Table(row(text)), dir).expect("an engine this build knows")
}

#[test]
fn the_offer_of_a_row_with_a_reader_beside_its_file_is_here_and_can() {
    let tmp = TempDir::new("vision-offer");
    tmp.write("w/model.gguf", "m");
    tmp.write("w/mmproj-F16.gguf", "0123456789");
    let found = offer_of(
        "backend_kind = \"llama-cpp\"\nfile = \"w/model.gguf\"\n",
        tmp.path(),
    );
    assert_eq!(found.switch, VisionSwitchWord::Projector);
    assert_eq!(found.can, Some(true));
    assert_eq!(
        found.reader,
        Some(VisionReader {
            bytes: Some(10),
            here: true
        })
    );
}

#[test]
fn the_offer_of_a_row_that_names_its_reader_says_the_file_s_size() {
    let tmp = TempDir::new("vision-offer-named");
    tmp.write("model.gguf", "m");
    tmp.write("readers/mm.gguf", "123456");
    let found = offer_of(
        "backend_kind = \"strata\"\nfile = \"model.gguf\"\nmmproj = \"readers/mm.gguf\"\n",
        tmp.path(),
    );
    assert_eq!(
        found.switch,
        VisionSwitchWord::Projector,
        "Strata has a projector file too"
    );
    assert_eq!(
        found.reader,
        Some(VisionReader {
            bytes: Some(6),
            here: true
        })
    );
    assert_eq!(found.can, Some(true));
}

#[test]
fn a_named_reader_that_is_not_there_still_says_the_model_can_but_names_no_file() {
    let tmp = TempDir::new("vision-offer-gone");
    tmp.write("model.gguf", "m");
    let found = offer_of(
        "backend_kind = \"llama-cpp\"\nfile = \"model.gguf\"\nmmproj = \"gone.gguf\"\n",
        tmp.path(),
    );
    assert_eq!(found.can, Some(true));
    assert_eq!(found.reader, None, "nothing to size: \"on\" looks for it");
}

#[test]
fn without_a_reader_the_files_own_template_decides_and_a_file_that_says_nothing_is_unknown() {
    let tmp = TempDir::new("vision-offer-template");
    let template = |text: &str| {
        Gguf::new()
            .string("general.architecture", "widget")
            .string("tokenizer.chat_template", text)
            .bytes()
    };
    std::fs::write(tmp.join("sees.gguf"), template("{{ '<start_of_image>' }}")).expect("write");
    std::fs::write(tmp.join("blind.gguf"), template("{{ messages }}")).expect("write");
    std::fs::write(tmp.join("quiet.gguf"), Gguf::new().bytes()).expect("write");
    let can = |file: &str| {
        offer_of(
            &format!("backend_kind = \"llama-cpp\"\nfile = \"{file}\"\n"),
            tmp.path(),
        )
        .can
    };
    assert_eq!(can("sees.gguf"), Some(true));
    assert_eq!(can("blind.gguf"), Some(false));
    assert_eq!(can("quiet.gguf"), None, "no template is never \"cannot\"");
    assert_eq!(
        can("missing.gguf"),
        None,
        "a file that is not there says nothing"
    );
}

#[test]
fn the_flag_engine_can_when_its_row_says_so_and_the_others_say_no_such_thing() {
    let dir = Path::new("/models");
    let ninfer = |tail: &str| offer_of(&format!("backend_kind = \"ninfer\"\n{tail}"), dir);
    assert_eq!(ninfer("args = [\"--vision\"]\n").can, Some(true));
    assert_eq!(ninfer("capabilities = [\"vision\"]\n").can, Some(true));
    let plain = ninfer("args = []\n");
    assert_eq!(
        (plain.switch, plain.can, plain.reader),
        (VisionSwitchWord::Flag, None, None)
    );

    let vllm = offer_of("backend_kind = \"vllm\"\n", dir);
    assert_eq!(
        (vllm.switch, vllm.can, vllm.reader),
        (VisionSwitchWord::Own, None, None)
    );
    let poly = offer_of("backend_kind = \"polystrata\"\n", dir);
    assert_eq!((poly.switch, poly.can), (VisionSwitchWord::None, None));
    assert!(
        offer(
            &toml::Value::Table(row("backend_kind = \"nonesuch\"\n")),
            dir
        )
        .is_none()
    );
}

// --- easily fits -------------------------------------------------------------------------------------

fn header() -> crate::model_file::gguf::GgufFacts {
    // 32 layers of 8 key/value heads of 128: a cache of 0.125 MiB a token at f16.
    let bytes = Gguf::new()
        .string("general.architecture", "widget")
        .number("widget.block_count", 32)
        .number("widget.embedding_length", 4096)
        .number("widget.attention.head_count", 32)
        .number("widget.attention.head_count_kv", 8)
        .bytes();
    read_from(&mut BufReader::new(bytes.as_slice()), Want::Metadata).expect("the header parses")
}

const GIB: u64 = 1_073_741_824;
const READER: u64 = 900 * 1_048_576;

fn resident(
    header: &crate::model_file::gguf::GgufFacts,
    card_gib: u64,
    context: u32,
) -> ResidentRow<'_> {
    ResidentRow {
        header,
        weights_bytes: 4 * GIB,
        context,
        card_mib: card_gib * 1024,
        ram_mib: Some(64 * 1024),
    }
}

#[test]
fn a_reader_that_fits_beside_the_model_with_room_to_spare_is_easy() {
    let header = header();
    assert!(easy_resident(&resident(&header, 24, 8192), READER));
}

#[test]
fn a_reader_that_pushes_the_model_off_the_card_is_not_easy_though_the_model_alone_fits() {
    let header = header();
    // 4 GiB of weights, 1 GiB of cache and the 2 GiB allowance stand exactly on an 8 GiB card
    // emptied less its reserve: the reader is what does not fit.
    let row = resident(&header, 8, 8192);
    assert!(!easy_resident(&row, READER));
    assert!(
        easy_resident(&row, 0),
        "with no reader it is the model alone, which fits"
    );
}

#[test]
fn a_header_the_cache_cannot_be_sized_from_is_not_easy() {
    let blank = read_from(
        &mut BufReader::new(Gguf::new().bytes().as_slice()),
        Want::Metadata,
    )
    .expect("a header with no keys parses");
    assert!(!easy_resident(&resident(&blank, 24, 8192), READER));
}

#[test]
fn a_strata_reader_is_easy_inside_a_reserve_of_two_gib_and_with_no_second_slot() {
    let args = |items: &[&str]| items.iter().map(ToString::to_string).collect::<Vec<_>>();
    assert!(easy_on_demand(&args(&["--vram-reserve-mib", "2717"])));
    assert!(easy_on_demand(&args(&[
        "--vram-reserve-mib",
        "2048",
        "--batch",
        "1"
    ])));
    assert!(
        !easy_on_demand(&args(&["--vram-reserve-mib", "2047"])),
        "below upstream's reserve"
    );
    assert!(
        !easy_on_demand(&args(&["--pack", "/p"])),
        "no reserve stated"
    );
    assert!(!easy_on_demand(&args(&[
        "--vram-reserve-mib",
        "2717",
        "--batch",
        "2"
    ])));
    assert!(!easy_on_demand(&args(&[
        "--vram-reserve-mib",
        "2717",
        "--slots",
        "4"
    ])));
}
