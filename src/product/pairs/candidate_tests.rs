//! The format of a candidates file: one refusal per rule, each naming the candidate and the field,
//! and the machine's own directory of them (`library`): a file that cannot be used is skipped by
//! name, the shipped list stays authoritative, and a directory that is not there is no failure.

use super::check;
use super::error::PairsError;
use super::library::{Library, MAX_FILE_BYTES, MAX_OFFERS};
use super::synthetic::{
    PREPARED_TAIL, STRATA, Spec, file_of, prepared_file, sharded_file, shipped_offer,
    shipped_offers,
};
use crate::testkit::TempDir;

const A: &str = "example-a";
const REPO: &str = "example-org/Example-A-GGUF";

fn base() -> String {
    file_of(&[Spec::new(A, REPO)])
}

/// The words of the refusal of `text`.
fn refusal(text: &str) -> String {
    check::parse("c.toml", text)
        .expect_err("the file is refused")
        .to_string()
}

/// `base()` with `from` replaced by `to`, refused: the words.
fn refused_with(from: &str, to: &str) -> String {
    let text = base();
    assert!(text.contains(from), "the base has no {from:?}");
    refusal(&text.replacen(from, to, 1))
}

/// Refused with the candidate and the field named.
fn names(from: &str, to: &str, field: &str) {
    let words = refused_with(from, to);
    assert!(
        words.starts_with("c.toml: candidate \"example-a\""),
        "{words}"
    );
    assert!(words.contains(field), "{field} is not in {words}");
}

#[test]
fn the_base_candidate_is_valid() {
    let offers = check::parse("c.toml", &base()).expect("valid");
    assert_eq!(offers.len(), 1);
    assert_eq!(offers[0].id, A);
    assert_eq!(offers[0].context, 32_768);
}

#[test]
fn the_file_itself_is_checked_first() {
    assert!(refused_with("schema = 1", "schema = 2").contains("schema = 2"));
    assert!(refusal("schema = 1\ncandidate = []\n").contains("has no candidate"));
    assert!(refusal("this is not toml").starts_with("c.toml: "));
    // A key the format does not have is the parser's refusal, not an ignored key.
    let words = refused_with("label = ", "colour = \"red\"\nlabel = ");
    assert!(words.contains("colour"), "{words}");
    let words = refused_with("quant = ", "extra = 1\nquant = ");
    assert!(words.contains("extra"), "{words}");
    let words = refused_with("key_length = 128", "key_length = 128\nextra = 1");
    assert!(words.contains("extra"), "{words}");
}

#[test]
fn the_id_is_a_catalog_key_and_every_text_is_public() {
    let words = refused_with("id = \"example-a\"", "id = \"bad id\"");
    assert!(
        words.starts_with("c.toml: candidate \"bad id\": id: "),
        "{words}"
    );
    // A private id is not repeated in the name of the refusal.
    let words = refused_with("id = \"example-a\"", "id = \"me@example.org\"");
    assert!(words.starts_with("c.toml: candidate #1"), "{words}");
    names(
        "label = \"Example example-a\"",
        "label = \" \"",
        "label is empty",
    );
    names(
        "summary = \"An invented model for the tests.\"",
        "summary = \"\"",
        "summary is empty",
    );
    let long = "x".repeat(241);
    names(
        "An invented model for the tests.",
        &long,
        "summary is longer than 240 characters",
    );
    names(
        "An invented model for the tests.",
        "See http://example.org/model",
        "summary",
    );
    names(
        "label = \"Example example-a\"",
        "label = \"me@example.org\"",
        "label",
    );
    names(
        "label = \"Example example-a\"",
        "label = \"/home/someone/x\"",
        "is a path",
    );
    names(
        "licence = \"apache-2.0\"",
        "licence = \"\"",
        "model.licence is empty",
    );
}

#[test]
fn the_backend_the_words_and_the_purposes_are_known() {
    names(
        "backend = \"llama-cpp\"",
        "backend = \"nope\"",
        "unknown backend `nope`",
    );
    names(
        "quality = \"good\"",
        "quality = \"great\"",
        "quality = \"great\"",
    );
    names(
        "purposes = [\"general\", \"coding\"]",
        "purposes = []",
        "purposes is empty",
    );
    names(
        "purposes = [\"general\", \"coding\"]",
        "purposes = [\"chat\"]",
        "purposes = \"chat\"",
    );
    names(
        "purposes = [\"general\", \"coding\"]",
        "purposes = [\"general\", \"general\"]",
        "purposes names \"general\" twice",
    );
}

#[test]
fn the_contexts_are_in_range_in_order_and_within_the_model() {
    names(
        "context = 32768",
        "context = 512",
        "context = 512 is outside 1024..=1048576",
    );
    names(
        "context = 32768",
        "context = 2000000",
        "context = 2000000 is outside",
    );
    names(
        "min_context = 8192",
        "min_context = 100",
        "min_context = 100 is outside",
    );
    names(
        "min_context = 8192",
        "min_context = 65536",
        "min_context = 65536 is more than context = 32768",
    );
    names(
        "context = 32768",
        "context = 65536",
        "context = 65536 is more than the model's header.context_length = 40960",
    );
}

#[test]
fn the_model_is_a_public_repository_and_a_bare_gguf_file() {
    names(
        "repo = \"example-org/Example-A-GGUF\"",
        "repo = \"solo\"",
        "model.repo = \"solo\"",
    );
    names(
        "repo = \"example-org/Example-A-GGUF\"",
        "repo = \"a/b/c\"",
        "model.repo = \"a/b/c\"",
    );
    names(
        "repo = \"example-org/Example-A-GGUF\"",
        "repo = \"a b/c\"",
        "model.repo",
    );
    names(
        "file = \"Example-Q4_K_M.gguf\"",
        "file = \"Example.bin\"",
        "model.file = \"Example.bin\"",
    );
    names(
        "file = \"Example-Q4_K_M.gguf\"",
        "file = \"dir/../Example.gguf\"",
        "model.file",
    );
    names(
        "file = \"Example-Q4_K_M.gguf\"",
        "file = \"/tmp/Example.gguf\"",
        "is a path",
    );
    names("quant = \"Q4_K_M\"", "quant = \"Q4 K M\"", "model.quant");
}

#[test]
fn what_one_button_needs_is_required_of_a_gguf_engine() {
    let digest = "d98cdcbd03e17ce47681435b5150e34c1417f50b5c0019dd560e4882c5745785";
    names(
        "size_bytes = 5027783488",
        "size_bytes = 0",
        "model.size_bytes = 0 is outside",
    );
    names(
        "size_bytes = 5027783488",
        "size_bytes = 2000000000000",
        "model.size_bytes = 2000000000000 is outside",
    );
    let sha = format!("sha256 = \"{digest}\"\n");
    names(&sha, "", "model.sha256 is required");
    names(&sha, "sha256 = \"abc\"\n", "model.sha256 = \"abc\"");
    names(
        &sha,
        &format!("sha256 = \"{}\"\n", digest.to_uppercase()),
        "is not 64 lowercase hexadecimal digits",
    );
    let size = "size_bytes = 5027783488\n";
    names(size, "", "model.size_bytes is required");
    // A header that sizes no cache is refused, so the fit never falls back to the calibration.
    names("block_count = 36\n", "", "the header states too little");
    names("head_count_kv = 8\n", "", "the header states too little");
    names("key_length = 128\n", "", "the header states too little");
    let bare = base();
    let header_at = bare.find("[candidate.header]").expect("a header");
    assert!(refusal(&bare[..header_at]).contains("the header states too little"));
}

#[test]
fn the_header_figures_are_in_range_and_the_experts_come_together() {
    names(
        "dense_bytes = 5027783488",
        "dense_bytes = 5027783489",
        "header.dense_bytes = 5027783489",
    );
    names(
        "block_count = 36",
        "block_count = 0",
        "header.block_count = 0 is outside",
    );
    names(
        "dense_bytes = 5027783488",
        "dense_bytes = 5027783488\nexpert_count = 8",
        "header.expert_count and header.expert_used_count",
    );
    names(
        "dense_bytes = 5027783488",
        "expert_count = 8\nexpert_used_count = 2",
        "header.expert_count and header.expert_used_count",
    );
    names(
        "dense_bytes = 5027783488",
        "dense_bytes = 5027783488\nexpert_count = 8\nexpert_used_count = 9",
        "header.expert_used_count = 9 is outside 1..=8",
    );
    // The hybrid figures: whole, with the interval, within the layers.
    let state = "ssm_conv_kernel = 4
ssm_state_size = 128
ssm_group_count = 16
ssm_inner_size = 4096";
    let hybrid = format!(
        "full_attention_interval = 4
{state}"
    );
    let tail = "dense_bytes = 5027783488";
    let at = |extra: &str| {
        format!(
            "{tail}
{extra}"
        )
    };
    let invalid = |extra: &str| refusal(&base().replacen(tail, &at(extra), 1));
    assert!(check::parse("c.toml", &base().replacen(tail, &at(&hybrid), 1)).is_ok());
    for (extra, words) in [
        (
            "full_attention_interval = 0",
            "header.full_attention_interval = 0 is outside",
        ),
        (
            "full_attention_interval = 37",
            "header.full_attention_interval = 37 is outside 1..=36",
        ),
        (
            "full_attention_interval = 4
ssm_state_size = 0",
            "header.ssm_state_size = 0 is outside",
        ),
        (state, "header.full_attention_interval beside them"),
        (
            "full_attention_interval = 4
ssm_conv_kernel = 4",
            "stated together",
        ),
    ] {
        assert!(invalid(extra).contains(words), "{extra}");
    }
    // All three together are the experts of a mixture of experts.
    let moe = base().replacen(
        "dense_bytes = 5027783488",
        "dense_bytes = 1000000000\nexpert_count = 8\nexpert_used_count = 2",
        1,
    );
    let offers = check::parse("c.toml", &moe).expect("valid");
    assert!(offers[0].experts().is_some());
}

#[test]
fn an_id_or_a_model_is_listed_once() {
    let twice = file_of(&[
        Spec::new(A, REPO),
        Spec::new(A, "example-org/Example-B-GGUF"),
    ]);
    let words = refusal(&twice);
    assert!(words.contains("candidate \"example-a\"") && words.contains("which is already listed"));
    let same_model = file_of(&[Spec::new(A, REPO), Spec::new("example-b", REPO)]);
    let words = refusal(&same_model);
    assert!(words.contains("candidate \"example-b\""), "{words}");
    assert!(
        words.contains("llama-cpp is also listed as example-a"),
        "{words}"
    );
    // The same repository on another engine is another pair.
    let other_engine = file_of(&[
        Spec::new(A, REPO),
        Spec {
            backend: "vllm",
            ..Spec::new("example-b", REPO)
        },
    ]);
    assert_eq!(
        check::parse("c.toml", &other_engine).expect("valid").len(),
        2
    );
}

#[test]
fn an_engine_that_needs_preparation_states_only_what_it_knows() {
    let offers = check::parse("strata.toml", STRATA).expect("valid");
    assert_eq!(offers.len(), 1);
    assert!(!offers[0].has_download_facts());
    assert!(offers[0].shape().is_none());
    // An engine with its own format does not read a GGUF file by name.
    let vllm = file_of(&[Spec {
        backend: "vllm",
        ..Spec::new(A, REPO)
    }])
    .replacen("Example-Q4_K_M.gguf", "model-folder", 1);
    assert_eq!(check::parse("v.toml", &vllm).expect("valid").len(), 1);
}

#[test]
fn the_preparation_fields_of_a_prepared_engine_parse() {
    let offers = check::parse("p.toml", &prepared_file(PREPARED_TAIL)).expect("valid");
    let offer = &offers[0];
    assert!(offer.prepares() && offer.has_download_facts());
    assert_eq!(offer.extra[0].file, "draft.gguf");
    assert_eq!(offer.prepare[0].tool, "tools/pack.py");
    assert_eq!(offer.prepare[0].args.len(), 3);
    assert_eq!(offer.row_args, ["--model", "{model}"]);
    let floor = offer.floor.expect("a floor");
    assert_eq!((floor.ram_mib, floor.memory_mib), (48_000, 62_000));
    // Without a preparation step the candidate does not prepare.
    let bare = check::parse("p.toml", &prepared_file("")).expect("valid");
    assert!(!bare[0].prepares());
}

#[test]
fn the_preparation_fields_are_refused_where_the_format_is_not_prepared() {
    let with = |text: &str| refusal(&format!("{}{text}", base()));
    for (tail, field) in [
        (
            "
[[candidate.extra]]
file = \"a.bin\"
size_bytes = 1
sha256 = \"0\"
",
            "extra",
        ),
        (
            "
[[candidate.prepare]]
tool = \"tools/a\"
makes = \"b\"
",
            "prepare",
        ),
        (
            "
[candidate.floor]
ram_mib = 1
memory_mib = 2
",
            "floor",
        ),
    ] {
        let words = with(tail);
        assert!(
            words.contains(&format!("{field} is for a model that is prepared")),
            "{words}"
        );
    }
    let words = refused_with(
        "min_context = 8192",
        "min_context = 8192
row_args = [\"x\"]",
    );
    assert!(
        words.contains("row_args is for a model that is prepared"),
        "{words}"
    );
}

#[test]
fn a_tool_outside_tools_and_an_unknown_placeholder_are_refused() {
    let with = |from: &str, to: &str| refusal(&prepared_file(PREPARED_TAIL).replacen(from, to, 1));
    for tool in [
        "bin/pack.py",
        "tools/",
        "tools//pack.py",
        "tools/../pack.py",
        "tools/a\\\\b",
        "tools/..\\\\pack.py",
        "tools/C:x",
        "tools/x:ads",
        "/etc/pack.py",
    ] {
        let words = with("tools/pack.py", tool);
        assert!(words.contains("prepare.tool"), "{tool}: {words}");
    }
    for (from, to, word) in [
        ("\"{work}\"]", "\"{scratch}\"]", "scratch"),
        ("{extra0}", "{extra1}", "extra1"),
        ("{extra0}", "{extra+0}", "extra+0"),
        ("{extra0}", "{extra00}", "extra00"),
        ("{extra0}", "{extra}", "extra"),
    ] {
        let words = with(from, to);
        assert!(
            words.contains(&format!("placeholder {{{word}}}")),
            "{words}"
        );
    }
}

/// An optional step comes after the required ones, may name the runtime's folder in its arguments,
/// and a row may not: `{runtime}` is a step's place only.
#[test]
fn optional_steps_come_last_and_only_a_step_names_the_runtime() {
    let step = |optional: bool, makes: &str| {
        format!(
            "
[[candidate.prepare]]
tool = \"tools/draft_vocab.py\"
args = [\"--base\", \"{{runtime}}/data/v.bin\"]
makes = \"{{work}}/{makes}\"
optional = {optional}
"
        )
    };
    let tail = |steps: &str| {
        PREPARED_TAIL.replacen(
            "
[candidate.floor]",
            &format!(
                "{steps}
[candidate.floor]"
            ),
            1,
        )
    };
    let fine = prepared_file(&tail(&step(true, "mtp/v.bin")));
    let offers = check::parse("p.toml", &fine).expect("an optional step after the required one");
    assert!(
        offers
            .first()
            .is_some_and(|offer| offer.prepare.last().is_some_and(|step| step.optional))
    );
    let backwards = prepared_file(&tail(&format!("{}{}", step(true, "a"), step(false, "b"))));
    assert!(refusal(&backwards).contains("optional steps come last"));
    let in_row = prepared_file(PREPARED_TAIL).replacen("\"{model}\"]", "\"{runtime}/x\"]", 1);
    assert!(refusal(&in_row).contains("placeholder {runtime}"));
}

#[test]
fn the_files_the_steps_make_and_the_arguments_stay_inside_their_places() {
    let with = |from: &str, to: &str| refusal(&prepared_file(PREPARED_TAIL).replacen(from, to, 1));
    for makes in [
        "/etc/x",
        "pack",
        "{work}/../../x",
        "{work}//x",
        "{work}/C:x",
    ] {
        assert!(
            with("{work}/pack", makes).contains("prepare.makes"),
            "{makes}"
        );
    }
    for (from, to, field) in [
        ("\"{work}\"]", "\"{work}/../x\"]", "prepare.args"),
        ("\"{work}\"]", "\"{work}\\\\..\\\\x\"]", "prepare.args"),
        ("\"{work}\"]", "\"C:\\\\x\"]", "prepare.args"),
        ("\"{model}\"]", "\"/home/user\"]", "row_args"),
        ("\"{model}\"]", "\"..\"]", "row_args"),
    ] {
        assert!(with(from, to).contains(field), "{to}");
    }
}

#[test]
fn an_argument_with_a_path_separator_starts_with_a_placeholder() {
    let with = |from: &str, to: &str| refusal(&prepared_file(PREPARED_TAIL).replacen(from, to, 1));
    for arg in [
        "/etc/x",
        "C:\\\\x",
        "data/x",
        "--out=/tmp/x",
        "--out={work}/x",
    ] {
        let words = with("\"{work}\"]", &format!("\"{arg}\"]"));
        assert!(words.contains("prepare.args"), "{arg}: {words}");
        let own_words = arg.starts_with("data") || arg.contains("{work}");
        assert!(
            !own_words || words.contains("does not start with a placeholder"),
            "{arg}: {words}"
        );
    }
    let row = with("\"{model}\"]", "\"/home/user\"]");
    assert!(row.contains("row_args"), "{row}");
    // A placeholder first, and values with no separator at all, are accepted.
    for arg in ["{work}/x", "{model}", "--flag", "7"] {
        let tail = PREPARED_TAIL.replacen("\"{work}\"]", &format!("\"{arg}\"]"), 1);
        check::parse("p.toml", &prepared_file(&tail)).expect("accepted");
    }
}

#[test]
fn a_model_in_two_files_is_as_big_as_both_and_a_single_file_as_it_states() {
    let offer = &check::parse("s.toml", &sharded_file()).expect("valid")[0];
    assert_eq!(offer.size_bytes, Some(5_027_783_488));
    assert_eq!(offer.total_bytes(), Some(5_027_783_488 + 42_949_672_960));
    // The dense tensors and the table must fit the files together, not the first file alone.
    let table = "table_bytes = 32212254720";
    let words = refusal(&sharded_file().replacen(table, "table_bytes = 47977456448", 1));
    assert!(
        words.contains("header.table_bytes = 47977456448"),
        "{words}"
    );
    for offer in shipped_offers() {
        if offer.extra.is_empty() {
            assert_eq!(offer.total_bytes(), offer.size_bytes, "{}", offer.id);
        }
    }
    // The shipped Swift 1.5 IQ3_S is two files of the Hub: 44900816736 + 38842920384 bytes.
    assert_eq!(
        shipped_offer("strata-swift-1-5-iq3-s").total_bytes(),
        Some(83_743_737_120)
    );
}

#[test]
fn an_extra_file_must_be_a_gguf() {
    let words = refusal(&prepared_file(PREPARED_TAIL).replacen("draft.gguf", "draft.bin", 1));
    assert!(words.contains("extra.file = \"draft.bin\""), "{words}");
    assert!(words.contains("ends in .gguf"), "{words}");
    // The downloader matches the ending as written: a name it would refuse does not load.
    let upper = refusal(&prepared_file(PREPARED_TAIL).replacen("draft.gguf", "draft.GGUF", 1));
    assert!(upper.contains("extra.file = \"draft.GGUF\""), "{upper}");
}

#[test]
fn a_file_may_name_a_path_in_a_folder_of_the_repository_and_nothing_else() {
    let with = |to: &str| prepared_file(PREPARED_TAIL).replacen("draft.gguf", to, 1);
    let folder = check::parse("p.toml", &with("UD-IQ4_XS/draft.gguf")).expect("a folder is fine");
    assert_eq!(folder[0].extra[0].file, "UD-IQ4_XS/draft.gguf");
    for bad in [
        "/draft.gguf",
        "a//draft.gguf",
        "./draft.gguf",
        "a/../draft.gguf",
        "a\\\\draft.gguf",
        "C:/draft.gguf",
        "a/draft.gguf:s",
        "NUL/draft.gguf",
        "a/aux.gguf",
        "a./draft.gguf",
        "a/draft .gguf",
    ] {
        let words = refusal(&with(bad));
        assert!(words.contains("extra.file"), "{bad}: {words}");
    }
}

#[test]
fn the_extra_files_state_a_bare_name_a_size_and_a_digest() {
    let with = |from: &str, to: &str| refusal(&prepared_file(PREPARED_TAIL).replacen(from, to, 1));
    assert!(with("draft.gguf", "../../x").contains("extra.file"));
    assert!(with("draft.gguf", "C:\\\\x").contains("extra.file"));
    assert!(with("size_bytes = 1000", "size_bytes = 0").contains("extra.size_bytes"));
    let digest = "sha256 = \"d98cdcbd03e17ce47681435b5150e34c1417f50b5c0019dd560e4882c5745785\"";
    let bad = PREPARED_TAIL.replacen(digest, "sha256 = \"0\"", 1);
    assert!(refusal(&prepared_file(&bad)).contains("is not 64"));
}

#[test]
fn a_candidate_that_prepares_states_its_floor_and_its_experts() {
    let at = PREPARED_TAIL.find("\n[candidate.floor]").expect("a floor");
    let words = refusal(&prepared_file(&PREPARED_TAIL[..at]));
    assert!(words.contains("floor is required"), "{words}");
    let dense =
        prepared_file(PREPARED_TAIL).replacen("expert_count = 64\nexpert_used_count = 4", "", 1);
    assert!(refusal(&dense).contains("header.expert_count"));
}

fn library_dir() -> (TempDir, std::path::PathBuf) {
    let temp = TempDir::new("pairs-library");
    let dir = temp.join("pairs");
    (temp, dir)
}

#[test]
fn a_directory_that_is_not_there_has_no_candidates_and_no_failure() {
    let (_temp, dir) = library_dir();
    let loaded = Library::default().read(&dir);
    assert!(loaded.offers.is_empty() && loaded.skipped.is_empty());
}

#[test]
fn the_files_of_the_directory_add_candidates_and_a_broken_file_is_named_and_left_out() {
    let (temp, dir) = library_dir();
    temp.write(
        "pairs/b-good.toml",
        file_of(&[Spec::new("example-b", "example-org/Example-B-GGUF")]),
    );
    temp.write("pairs/a-good.toml", file_of(&[Spec::new(A, REPO)]));
    temp.write("pairs/broken.toml", "this is not a candidates file");
    temp.write("pairs/bytes.toml", [0xff_u8, 0xfe, 0x00]);
    temp.write("pairs/notes.txt", "ignored: not a toml file");
    let loaded = Library::default().read(&dir);
    assert_eq!(
        loaded
            .offers
            .iter()
            .map(|offer| offer.id.as_str())
            .collect::<Vec<_>>(),
        [A, "example-b"]
    );
    assert_eq!(loaded.skipped, ["broken.toml", "bytes.toml"]);
}

#[test]
fn the_shipped_list_stays_authoritative_and_an_earlier_file_wins() {
    let (temp, dir) = library_dir();
    // The id of a shipped candidate, and the model of one on the same engine.
    temp.write(
        "pairs/a-id.toml",
        file_of(&[Spec::new("qwen3-8b", "example-org/Example-A-GGUF")]),
    );
    temp.write(
        "pairs/b-model.toml",
        file_of(&[Spec::new("example-b", "Qwen/Qwen3-8B-GGUF")])
            .replace("Example-Q4_K_M.gguf", &shipped_offer("qwen3-8b").file),
    );
    temp.write(
        "pairs/c-first.toml",
        file_of(&[Spec::new("example-c", "example-org/Example-C-GGUF")]),
    );
    temp.write(
        "pairs/d-again.toml",
        file_of(&[Spec::new("example-c", "example-org/Example-D-GGUF")]),
    );
    let loaded = Library::default().read(&dir);
    assert_eq!(
        loaded
            .offers
            .iter()
            .map(|offer| offer.id.as_str())
            .collect::<Vec<_>>(),
        ["example-c"]
    );
    assert_eq!(
        loaded.skipped,
        ["a-id.toml", "b-model.toml", "d-again.toml"]
    );
}

#[test]
fn the_look_is_kept_until_the_directory_changes() {
    let (temp, dir) = library_dir();
    let library = Library::default();
    temp.write("pairs/a.toml", file_of(&[Spec::new(A, REPO)]));
    assert_eq!(library.read(&dir).offers.len(), 1);
    assert_eq!(library.read(&dir).offers.len(), 1);
    temp.write(
        "pairs/b.toml",
        file_of(&[Spec::new("example-b", "example-org/Example-B-GGUF")]),
    );
    assert_eq!(library.read(&dir).offers.len(), 2);
    std::fs::remove_file(dir.join("a.toml")).expect("remove a file");
    assert_eq!(library.read(&dir).offers.len(), 1);
}

#[test]
fn a_directory_that_cannot_be_read_is_named() {
    let temp = TempDir::new("pairs-library-file");
    temp.write("pairs", "a file where a directory should be");
    let loaded = Library::default().read(&temp.join("pairs"));
    assert!(loaded.offers.is_empty());
    assert_eq!(loaded.skipped, ["pairs"]);
}

#[test]
fn a_file_larger_than_the_bound_is_not_read_and_is_skipped_by_name() {
    let (temp, dir) = library_dir();
    let valid = file_of(&[Spec::new(A, REPO)]);
    let bound = usize::try_from(MAX_FILE_BYTES).expect("the bound fits");
    let padded = |length: usize| format!("{valid}{}", "#".repeat(length - valid.len()));
    // A file of exactly the bound is read; one byte more is not.
    temp.write("pairs/a-exact.toml", padded(bound));
    temp.write(
        "pairs/b-large.toml",
        padded(bound + 1)
            .replace(A, "example-b")
            .replace(REPO, "example-org/Example-B-GGUF"),
    );
    let loaded = Library::default().read(&dir);
    assert_eq!(
        loaded
            .offers
            .iter()
            .map(|offer| offer.id.as_str())
            .collect::<Vec<_>>(),
        [A]
    );
    assert_eq!(loaded.skipped, ["b-large.toml"]);
}

#[test]
fn the_candidates_of_a_machine_are_bounded_and_the_file_that_passes_the_bound_is_skipped() {
    let (temp, dir) = library_dir();
    let ids = (0..=MAX_OFFERS)
        .map(|n| format!("example-{n}"))
        .collect::<Vec<_>>();
    let repos = (0..=MAX_OFFERS)
        .map(|n| format!("example-org/Example-{n}-GGUF"))
        .collect::<Vec<_>>();
    let specs = |range: std::ops::Range<usize>| {
        range
            .map(|n| Spec::new(&ids[n], &repos[n]))
            .collect::<Vec<_>>()
    };
    temp.write("pairs/a-full.toml", file_of(&specs(0..MAX_OFFERS)));
    temp.write(
        "pairs/b-one-more.toml",
        file_of(&specs(MAX_OFFERS..MAX_OFFERS + 1)),
    );
    let loaded = Library::default().read(&dir);
    assert_eq!(loaded.offers.len(), MAX_OFFERS);
    assert_eq!(loaded.skipped, ["b-one-more.toml"]);
}

fn error_of(from: &str, to: &str) -> PairsError {
    check::parse("c.toml", &base().replacen(from, to, 1)).expect_err("the file is refused")
}

#[test]
fn a_refusal_for_a_log_names_the_field_and_never_repeats_a_private_value() {
    let label = "label = \"Example example-a\"";
    let mail = error_of(label, "label = \"me@example.org\"").words();
    assert!(
        mail.contains("label") && !mail.contains("me@example.org"),
        "{mail}"
    );
    let path = error_of(label, "label = \"/home/someone/x\"").words();
    assert!(
        path.contains("label") && !path.contains("someone"),
        "{path}"
    );
    // Any other refusal is its own words.
    let other = error_of("quality = \"good\"", "quality = \"great\"");
    assert_eq!(other.words(), other.to_string());
}

#[test]
fn a_candidate_may_offer_a_model_file_in_a_folder_of_the_repository() {
    let text = base().replacen("Example-Q4_K_M.gguf", "UD-IQ4_XS/Example-A.gguf", 1);
    let offers = check::parse("c.toml", &text).expect("a folder is fine");
    assert_eq!(offers[0].file, "UD-IQ4_XS/Example-A.gguf");
    let bad = base().replacen("Example-Q4_K_M.gguf", "UD/../Example-A.gguf", 1);
    assert!(refusal(&bad).contains("model.file"));
}

#[test]
fn a_split_gguf_requires_the_following_shards_in_order() {
    let text = base().replace("Example-Q4_K_M.gguf", "model-00001-of-00003.gguf");
    assert!(matches!(
        check::parse("c.toml", &text),
        Err(PairsError::IncompleteShards { .. })
    ));
    let next = |index: u8| {
        format!(
            "\n[[candidate.extra]]\nfile = \"model-{index:05}-of-00003.gguf\"\nsize_bytes = 16\nsha256 = \"{}\"\n",
            "a".repeat(64)
        )
    };
    let complete = format!("{text}{}{}", next(2), next(3));
    assert!(check::parse("c.toml", &complete).is_ok());
    let repeated = format!("{text}{}{}", next(2), next(2));
    assert!(matches!(
        check::parse("c.toml", &repeated),
        Err(PairsError::IncompleteShards { .. })
    ));
}

#[test]
fn per_layer_kv_heads_must_match_the_layers_and_stay_in_range() {
    // 36 layers, one of them attends with four key/value heads: the cache is that one layer's.
    let layers = (0..36)
        .map(|index| if index == 0 { "4" } else { "0" })
        .collect::<Vec<_>>()
        .join(", ");
    let valid = base().replacen(
        "head_count_kv = 8",
        &format!("head_count_kv = [{layers}]"),
        1,
    );
    let offers = check::parse("c.toml", &valid).expect("a per-layer list is a header");
    assert_eq!(offers[0].kv().expect("a cache").mib(32_768, 1), 64);
    let short = vec!["0"; 35].join(", ");
    let words = refused_with("head_count_kv = 8", &format!("head_count_kv = [{short}]"));
    assert!(
        words.contains("header.head_count_kv lists 35 layers, but header.block_count is 36"),
        "{words}"
    );
    let big = (0..36)
        .map(|index| if index == 0 { "4294967297" } else { "0" })
        .collect::<Vec<_>>()
        .join(", ");
    let words = refused_with("head_count_kv = 8", &format!("head_count_kv = [{big}]"));
    assert!(
        words.contains("header.head_count_kv[0] = 4294967297 is outside 0..=4294967296"),
        "{words}"
    );
    names(
        "head_count_kv = 8",
        "head_count_kv = 0",
        "header.head_count_kv = 0 is outside 1..=4294967296",
    );
}
