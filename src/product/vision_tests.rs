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
        ("mmproj-F32.gguf", 1_800),
    ]);
    let pick = |prefer: &[&str]| choose(&listed, prefer).map(|f| f.path.as_str());
    assert_eq!(pick(&["F16", "BF16"]), Some("mmproj-F16.gguf"), "llama.cpp");
    assert_eq!(pick(&["BF16", "F16"]), Some("mmproj-BF16.gguf"), "Strata");
}

#[test]
fn the_larger_file_decides_where_the_wanted_words_do_not() {
    // No quant word is wanted: the larger of the two, not the smaller.
    let listed = files(&[("mmproj-Q8_0.gguf", 600), ("mmproj-F32.gguf", 1_800)]);
    assert_eq!(
        choose(&listed, &["F16", "BF16"]).map(|f| f.path.as_str()),
        Some("mmproj-F32.gguf")
    );
    // The same word twice (two folders of a listing): the larger file, then the name.
    let twice = files(&[("a/mmproj-F16.gguf", 900), ("b/mmproj-F16.gguf", 950)]);
    assert_eq!(
        choose(&twice, &["F16"]).map(|f| f.path.as_str()),
        Some("b/mmproj-F16.gguf")
    );
    let same = files(&[("b/mmproj-F16.gguf", 900), ("a/mmproj-F16.gguf", 900)]);
    assert_eq!(
        choose(&same, &["F16"]).map(|f| f.path.as_str()),
        Some("a/mmproj-F16.gguf")
    );
    // A wanted word beats size.
    let with_f16 = files(&[("mmproj-Q8_0.gguf", 5_000), ("mmproj-F16.gguf", 900)]);
    assert_eq!(
        choose(&with_f16, &["F16", "BF16"]).map(|f| f.path.as_str()),
        Some("mmproj-F16.gguf")
    );
    assert_eq!(choose(&[], &["F16"]), None, "nothing listed");
}

#[test]
fn a_word_is_a_whole_word_of_the_file_name_and_never_part_of_another() {
    // `F16` is not found inside `BF16`, so only the word that is there ranks.
    let listed = files(&[("folder/mmproj-BF16.gguf", 20), ("mmproj-F16.gguf", 10)]);
    assert_eq!(
        choose(&listed, &["F16"]).map(|f| f.path.as_str()),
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

/// The names of the folder `tmp/models`, written with a few bytes each.
fn folder(tmp: &TempDir, files: &[(&str, &str)]) -> PathBuf {
    for (name, body) in files {
        tmp.write(format!("models/{name}"), *body);
    }
    tmp.join("models")
}

fn name_of(found: Option<(PathBuf, u64)>) -> Option<String> {
    found.and_then(|(path, _)| path.file_name().map(|n| n.to_string_lossy().into_owned()))
}

#[test]
fn a_folder_of_gemmas_gives_the_model_its_own_reader_and_never_the_smaller_models() {
    // The input that failed: both readers are F16, the 12b one sorts first.
    let tmp = TempDir::new("vision-beside-gemma");
    let dir = folder(
        &tmp,
        &[
            ("gemma-3-27b-it-Q4_K_M.gguf", "27b model"),
            ("mmproj-gemma-3-12b-it-F16.gguf", "12b reader"),
            ("mmproj-gemma-3-27b-it-F16.gguf", "27b reader"),
        ],
    );

    let found = beside(&dir.join("gemma-3-27b-it-Q4_K_M.gguf"), &["F16", "BF16"]);

    assert_eq!(
        name_of(found).as_deref(),
        Some("mmproj-gemma-3-27b-it-F16.gguf")
    );
    assert_eq!(
        name_of(beside(&dir.join("gemma-3-27b-it-Q4_K_M.gguf"), &["F16"])),
        Some("mmproj-gemma-3-27b-it-F16.gguf".to_owned())
    );
}

#[test]
fn a_reader_of_no_model_in_particular_is_every_models_and_the_quantisations_are_one_reader() {
    let tmp = TempDir::new("vision-beside-plain");
    let dir = folder(
        &tmp,
        &[
            ("Widget-7B-Q4_K_M.gguf", "model"),
            ("mmproj-BF16.gguf", "bf16 reader"),
            ("mmproj-F16.gguf", "f16"),
            ("mmproj-F32.gguf", "the largest reader of the three"),
        ],
    );
    let model = dir.join("Widget-7B-Q4_K_M.gguf");

    assert_eq!(
        name_of(beside(&model, &["F16", "BF16"])).as_deref(),
        Some("mmproj-F16.gguf")
    );
    assert_eq!(
        name_of(beside(&model, &["BF16", "F16"])).as_deref(),
        Some("mmproj-BF16.gguf")
    );
    assert_eq!(
        name_of(beside(&model, &["Q8_0"])).as_deref(),
        Some("mmproj-F32.gguf"),
        "no word of the engine's: the larger file"
    );
}

#[test]
fn readers_that_differ_in_more_than_the_quantisation_are_none_of_them() {
    let tmp = TempDir::new("vision-beside-several");
    let dir = folder(
        &tmp,
        &[
            ("gemma-3-27b-it-Q4_K_M.gguf", "model"),
            ("mmproj-F16.gguf", "a reader of no name"),
            (
                "mmproj-gemma-3-27b-it-F16.gguf",
                "a reader of the model's name",
            ),
        ],
    );

    assert_eq!(
        beside(&dir.join("gemma-3-27b-it-Q4_K_M.gguf"), &["F16"]),
        None,
        "two different readers qualify: the folder is shared, so none is taken"
    );
}

#[test]
fn a_folder_whose_readers_belong_to_other_models_gives_none() {
    let tmp = TempDir::new("vision-beside-others");
    let dir = folder(
        &tmp,
        &[
            ("Qwen3-4B-Q4_K_M.gguf", "a text model"),
            (
                "mmproj-Qwen3-VL-8B-Instruct-F16.gguf",
                "another model's reader",
            ),
            ("mmproj-gemma-3-4b-it-BF16.gguf", "another's"),
        ],
    );
    assert_eq!(beside(&dir.join("Qwen3-4B-Q4_K_M.gguf"), &["F16"]), None);
}

#[test]
fn a_reader_named_for_the_model_under_other_marks_still_qualifies() {
    let tmp = TempDir::new("vision-beside-marks");
    let dir = folder(
        &tmp,
        &[
            ("Qwen_Qwen3.5-9B-Q4_K_M.gguf", "model"),
            ("mmproj-Qwen_Qwen3.5-9B-f16.gguf", "reader"),
        ],
    );
    assert_eq!(
        name_of(beside(&dir.join("Qwen_Qwen3.5-9B-Q4_K_M.gguf"), &["F16"])).as_deref(),
        Some("mmproj-Qwen_Qwen3.5-9B-f16.gguf")
    );
}

/// A model header that states its embedding width, and a reader's that states what it projects to.
fn model_header(width: u64) -> Vec<u8> {
    Gguf::new()
        .string("general.architecture", "gemma3")
        .number("gemma3.embedding_length", width)
        .bytes()
}

fn reader_header(width: u64) -> Vec<u8> {
    Gguf::new()
        .string("general.architecture", "clip")
        .number("clip.vision.embedding_length", 1152)
        .number("clip.vision.projection_dim", width)
        .bytes()
}

/// A folder `name` of `tmp` with the model `gemma-3-27b-it-Q4_K_M.gguf`, whose embeddings are
/// `width` wide, and the readers given as name and header; the model's path. Every case has a
/// folder of its own: the header of a file is remembered per version of the file.
fn gemma_folder(tmp: &TempDir, name: &str, width: u64, readers: &[(&str, Vec<u8>)]) -> PathBuf {
    let model = format!("{name}/gemma-3-27b-it-Q4_K_M.gguf");
    tmp.write(&model, model_header(width));
    for (reader, header) in readers {
        tmp.write(format!("{name}/{reader}"), header.clone());
    }
    tmp.join(model)
}

#[test]
fn the_only_reader_that_fits_by_name_is_taken_whatever_its_header_says() {
    // A legacy LLaVA converter wrote CLIP's own width (768) in a reader that is right for a model
    // whose embeddings are 4096 wide: the width is too weak a fact to refuse a reader on.
    let tmp = TempDir::new("vision-beside-legacy");
    let name = "mmproj-gemma-3-27b-it-F16.gguf";
    for (folder, width) in [("legacy", 768), ("same", 5376)] {
        let model = gemma_folder(&tmp, folder, 5376, &[(name, reader_header(width))]);
        assert_eq!(
            name_of(beside(&model, &["F16"])).as_deref(),
            Some(name),
            "{folder}"
        );
    }
}

#[test]
fn readers_that_differ_are_told_apart_by_their_width_and_none_is_taken_when_it_does_not_decide() {
    let tmp = TempDir::new("vision-beside-width");
    // A reader of no name and one of the model's name both qualify, and they differ.
    let (plain, named) = ("mmproj-F16.gguf", "mmproj-gemma-3-27b-it-F16.gguf");
    let case = |folder: &str, plain_width: u64, named_width: u64| {
        let readers = [
            (plain, reader_header(plain_width)),
            (named, reader_header(named_width)),
        ];
        beside(&gemma_folder(&tmp, folder, 5376, &readers), &["F16"])
    };

    assert_eq!(
        name_of(case("named-fits", 3840, 5376)).as_deref(),
        Some(named),
        "the one whose width is the model's"
    );
    assert_eq!(
        name_of(case("plain-fits", 5376, 3840)).as_deref(),
        Some(plain),
        "whichever it is"
    );
    assert_eq!(case("neither", 3840, 3840), None, "neither fits");
    assert_eq!(
        case("both", 5376, 5376),
        None,
        "both fit: the header does not decide"
    );

    let silent = [
        (plain, b"not a header".to_vec()),
        (named, b"not either".to_vec()),
    ];
    assert_eq!(
        beside(&gemma_folder(&tmp, "silent", 5376, &silent), &["F16"]),
        None,
        "a header that says nothing decides nothing"
    );
}

#[test]
fn a_model_that_is_not_there_has_no_folder_to_look_in() {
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
fn only_the_engines_with_a_reader_file_name_the_wanted_quants() {
    for kind in BackendKind::ALL {
        let wanted = prefer_of(switch_of(kind));
        let has_file = matches!(
            switch_of(kind),
            VisionSwitch::ProjectorKey { .. }
                | VisionSwitch::ProjectorAndFlag { .. }
                | VisionSwitch::ProjectorInTemplate(_)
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
            here: true,
            on_demand: false,
            on_processor: false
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
            here: true,
            on_demand: true,
            on_processor: false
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
fn without_a_reader_a_template_that_names_images_says_so_and_nothing_else_ever_says_no() {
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
    // MiniCPM-V, InternVL and Phi-3.5-vision look like this one: the file cannot say "no".
    assert_eq!(
        can("blind.gguf"),
        None,
        "a template that names no image is unknown"
    );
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

#[test]
fn a_projector_by_url_reads_images_and_the_typed_off_does_not_stop_it() {
    let llama = switch_of(BackendKind::LlamaCpp);
    assert!(view("args = [\"--mmproj-url\", \"https://example.invalid/mm.gguf\"]\n").reads(llama));
    assert!(view("args = [\"-mmu=https://example.invalid/mm.gguf\"]\n").reads(llama));
    assert!(
        view("args = [\"-mmu\", \"u\"]\n[profile.vision]\nprojector = \"off\"\n").reads(llama),
        "the typed off drops only the path the row names"
    );
    let found = offer_of(
        "backend_kind = \"llama-cpp\"\nargs = [\"--mmproj-url\", \"u\"]\n",
        Path::new("/models"),
    );
    assert_eq!(found.can, Some(true), "the row names a reader, by URL");
}

#[test]
fn strata_reads_its_options_as_argparse_does_so_an_abbreviation_states_the_option() {
    let switch = switch_of(BackendKind::Strata);
    let mut row = row(
        "key = \"s\"\nmmproj = \"/m/mm.gguf\"\nargs = [\"--pack\", \"/p\", \"--vram-res\", \"4096\", \"--image-max-tok=512\"]\n",
    );

    assert!(edit_row(&mut row, switch, &on(None), RESERVE));

    assert_eq!(
        args_of(&row),
        [
            "--pack",
            "/p",
            "--vram-res",
            "4096",
            "--image-max-tok=512",
            "--vision"
        ],
        "only the flag is added: the reserve and the image bound are stated"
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
fn a_model_partly_in_system_memory_gets_the_reader_only_when_its_experts_are_there() {
    let dense = header();
    let mut experts = header();
    experts.expert_count = Some(128);
    let large = |header| ResidentRow {
        weights_bytes: 44 * GIB,
        ..resident(header, 32, 8192)
    };
    assert!(easy_resident(&large(&experts), READER));
    assert!(!easy_resident(&large(&dense), READER));
    // The reader alone would push this one off the card: its place changes.
    assert!(!easy_resident(&resident(&experts, 8, 8192), READER));
    // No room beside the weights in the card and the memory together.
    let mut small = large(&experts);
    small.ram_mib = Some(8 * 1024);
    assert!(!easy_resident(&small, READER));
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

/// The Strata row whose arguments are `args` (a list of TOML strings) and whose tail is `tail`.
fn strata_view(args: &str, tail: &str) -> RowView {
    view(&format!(
        "backend_kind = \"strata\"\nargs = [{args}]\n{tail}"
    ))
}

#[test]
fn a_strata_reader_is_easy_inside_a_reserve_of_two_gib_and_with_no_second_slot() {
    let easy = |args: &str| easy_on_demand(&strata_view(args, ""));
    assert!(easy(r#""--vram-reserve-mib", "2717""#));
    assert!(easy(r#""--vram-reserve-mib", "2048", "--batch", "1""#));
    assert!(
        !easy(r#""--vram-reserve-mib", "2047""#),
        "below upstream's reserve"
    );
    assert!(!easy(r#""--pack", "/p""#), "no reserve stated");
    assert!(!easy(r#""--vram-reserve-mib", "2717", "--batch", "2""#));
    assert!(!easy(r#""--vram-reserve-mib", "2717", "--slots", "4""#));
    assert!(easy(r#""--vram-res", "3000""#), "an abbreviation states it");
    assert!(easy(r#""--vram-reserve-mib=3000", "--batch=1""#));
    assert!(!easy(r#""--vram-res=3000", "--bat", "2""#));
}

#[test]
fn a_typed_count_of_slots_decodes_together_exactly_as_the_launch_does() {
    let reserve = r#""--vram-reserve-mib", "2717""#;
    let typed = |slots: u32| strata_view(reserve, &format!("[profile]\nslots = {slots}\n"));
    assert!(easy_on_demand(&typed(1)));
    assert!(
        !easy_on_demand(&typed(2)),
        "two at once keep the reader on the card"
    );
    assert!(!easy_on_demand(&typed(8)));
    // A raw option stands later in the command than the typed one and wins.
    let raw = strata_view(
        r#""--vram-reserve-mib", "2717", "--batch", "1""#,
        "[profile]\nslots = 4\n",
    );
    assert!(easy_on_demand(&raw));
    let raw_two = strata_view(
        r#""--vram-reserve-mib", "2717", "--batch", "2""#,
        "[profile]\nslots = 1\n",
    );
    assert!(!easy_on_demand(&raw_two));
}

#[test]
fn a_strata_reader_is_on_demand_unless_the_row_decodes_several_requests_at_once() {
    let tmp = TempDir::new("vision-offer-on-demand");
    tmp.write("model.gguf", "m");
    tmp.write("mm.gguf", "123456");
    let on_demand = |extra: &str| {
        let row = format!(
            "backend_kind = \"strata\"\nfile = \"model.gguf\"\nmmproj = \"mm.gguf\"\n{extra}"
        );
        offer_of(&row, tmp.path())
            .reader
            .map(|reader| reader.on_demand)
    };
    assert_eq!(on_demand(""), Some(true), "one request at a time");
    assert_eq!(on_demand("args = [\"--batch\", \"1\"]\n"), Some(true));
    assert_eq!(on_demand("args = [\"--batch\", \"2\"]\n"), Some(false));
    assert_eq!(on_demand("args = [\"--slots=4\"]\n"), Some(false));
    assert_eq!(
        on_demand("[profile]\nslots = 2\n"),
        Some(false),
        "typed slots count too"
    );
    assert_eq!(on_demand("[profile]\nslots = 1\n"), Some(true));
}

#[test]
fn a_llama_cpp_reader_stands_on_the_card_for_as_long_as_the_model_runs() {
    let tmp = TempDir::new("vision-offer-standing");
    tmp.write("model.gguf", "m");
    tmp.write("mm.gguf", "123456");
    let found = offer_of(
        "backend_kind = \"llama-cpp\"\nfile = \"model.gguf\"\nmmproj = \"mm.gguf\"\n",
        tmp.path(),
    );
    assert_eq!(found.reader.map(|reader| reader.on_demand), Some(false));
}

#[test]
fn inkling_text_rows_never_offer_the_qwen_picture_reader() {
    let raw: toml::Value = toml::from_str("file = 'Inkling-2-Mini-SQ-15.strata'\nbackend = 'strata'\nbackend_kind = 'strata'\nargs = ['--inkling']\nmmproj = 'mmproj.gguf'").unwrap();
    let offer = offer(&raw, std::path::Path::new(".")).unwrap();
    assert_eq!(offer.switch, crate::product::types::VisionSwitchWord::None);
    assert!(offer.reader.is_none() && offer.can.is_none());
}

/// Qwen4 and Muse on Strata read images through a projector GGUF, as the Flash Next models do.
#[test]
fn the_models_of_the_other_strata_engines_have_the_images_switch() {
    let row = |file: &str, args: &str| {
        let text = format!(
            "file = '{file}'\nbackend = 'strata'\nbackend_kind = 'strata'\nargs = {args}\nmmproj = 'mm.gguf'"
        );
        RowView::of(&toml::from_str(&text).unwrap(), Path::new("."))
    };
    let pack = row("Qwen4-35B-A3B-Ultra-abliterated.strata", "[]");
    let gguf = row("a-00001-of-00002.gguf", "['--qwen4-gguf', '/p']");
    let muse = row("muse.gguf", "['--glimmer-tokenizer', '/t']");
    for view in [&pack, &gguf, &muse] {
        assert_eq!(view.switch(), Some(switch_of(BackendKind::Strata)));
    }
    let reader = crate::product::vision::qwen4_reader;
    assert!(reader(&pack).is_some() && reader(&gguf).is_some());
    assert!(reader(&muse).is_none(), "another vision tower");
}
