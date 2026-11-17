//! The rules the table `pairs/context.toml` is held to, on synthetic texts: a table that breaks a
//! rule is refused whole, and refusing it is what keeps a defective file from offering a model a
//! memory nobody vouched for. The shipped file is held to the same rules by
//! `product::pairs::reach_tests`.

use super::context_reach::table::{ReachError, ReachTable, Rule};

/// A table of one family that follows every rule, with `extra` added to the family and `record`
/// as its one record.
fn text(extra: &str, record: &str) -> String {
    format!(
        r#"schema = 1

[[family]]
id = "widget-8b"
label = "Widget 8B"
trained_context = 32768
repos = ["widget-org/Widget-8B"]
{extra}

[[family.reach]]
{record}
"#
    )
}

const YARN: &str = r#"method = "yarn"
max_context = 131072
original_context = 32768
engines = ["llama-cpp", "strata"]
basis = "maker"
source = "https://example.org/widget"
quote = "Context Length: 32,768 natively and 131,072 tokens with YaRN."
checked = "2026-11-17""#;

const NATIVE: &str = r#"method = "native"
max_context = 32768
engines = ["llama-cpp"]
basis = "maker"
source = "https://example.org/widget"
quote = "Context Length: 32,768"
checked = "2026-11-17""#;

fn refused(text: &str) -> Rule {
    match ReachTable::parse(text) {
        Err(ReachError::Family { rule, .. }) => rule,
        other => panic!("expected a refused family, got {other:?}"),
    }
}

#[test]
fn a_table_that_follows_every_rule_is_read() {
    let table = ReachTable::parse(&text("", YARN)).expect("the rules hold");
    assert_eq!(table.families().len(), 1);
    assert_eq!(table.families()[0].id, "widget-8b");
    assert_eq!(table.families()[0].header_length(), 32_768);
    ReachTable::parse(&text("", NATIVE)).expect("a native record is a record");
}

#[test]
fn an_empty_table_is_a_table_and_another_schema_is_not() {
    assert!(
        ReachTable::parse("schema = 1")
            .expect("no family")
            .families()
            .is_empty()
    );
    assert!(matches!(
        ReachTable::parse("schema = 2"),
        Err(ReachError::Schema { found: 2 })
    ));
    assert!(matches!(
        ReachTable::parse("family = 3"),
        Err(ReachError::Parse { .. })
    ));
    assert!(
        matches!(
            ReachTable::parse(&text("surprise = 1", YARN)),
            Err(ReachError::Parse { .. })
        ),
        "a key the format does not know is refused, not ignored"
    );
}

#[test]
fn a_family_needs_an_id_a_label_a_length_and_a_way_to_be_found() {
    let bad_id = text("", YARN).replace("widget-8b", "Widget 8B");
    assert_eq!(refused(&bad_id), Rule::Id);
    let label = text("", YARN).replace("label = \"Widget 8B\"", "label = \" \"");
    assert_eq!(refused(&label), Rule::Label);
    let long = text("", YARN).replace("Widget 8B", &"w".repeat(61));
    assert_eq!(refused(&long), Rule::Label);
    let small = text("", YARN).replace("32768\nrepos", "512\nrepos");
    assert_eq!(refused(&small), Rule::TrainedRange);
    let no_key = text("", YARN).replace(r#"repos = ["widget-org/Widget-8B"]"#, "");
    assert_eq!(refused(&no_key), Rule::NoKey);
    let header = text("header_context = 100", YARN);
    assert_eq!(
        refused(&header),
        Rule::HeaderRange,
        "a file never states less than the makers train"
    );
}

#[test]
fn a_repository_is_owner_slash_name() {
    for bad in ["widget", "a/b/c", "/b", "a/", ".a/b", "a b/c"] {
        let table = text("", YARN).replace("widget-org/Widget-8B", bad);
        assert_eq!(refused(&table), Rule::Repo(bad.to_owned()), "{bad}");
    }
}

#[test]
fn a_family_has_a_record_and_a_native_one_states_the_trained_length() {
    let none = "schema = 1\n[[family]]\nid = \"a\"\nlabel = \"A\"\ntrained_context = 4096\nnames = [\"A\"]\nreach = []\n";
    assert_eq!(refused(none), Rule::NoRecord);
    let longer = text("", NATIVE).replace("max_context = 32768", "max_context = 65536");
    assert_eq!(refused(&longer), Rule::Native { index: 0 });
    let with_original = text("", NATIVE).replace("engines", "original_context = 32768\nengines");
    assert_eq!(refused(&with_original), Rule::Native { index: 0 });
}

#[test]
fn a_yarn_record_starts_from_the_trained_length_and_goes_past_it() {
    let same = text("", YARN).replace("max_context = 131072", "max_context = 32768");
    assert_eq!(refused(&same), Rule::Yarn { index: 0 });
    let other_start =
        text("", YARN).replace("original_context = 32768", "original_context = 16384");
    assert_eq!(refused(&other_start), Rule::Yarn { index: 0 });
    let none = text("", YARN).replace("original_context = 32768\n", "");
    assert_eq!(refused(&none), Rule::Yarn { index: 0 });
    let too_far = text("", YARN).replace("131072", "4294967296");
    assert_eq!(refused(&too_far), Rule::Yarn { index: 0 });
}

#[test]
fn a_yarn_record_lists_only_engines_that_take_the_three_rope_fields() {
    let none = text("", YARN).replace(r#"["llama-cpp", "strata"]"#, "[]");
    assert_eq!(refused(&none), Rule::Engines { index: 0 });
    for engine in ["vllm", "ninfer", "freetoken", "polystrata", "edge0"] {
        let table =
            text("", YARN).replace(r#"["llama-cpp", "strata"]"#, &format!("[\"{engine}\"]"));
        assert_eq!(
            refused(&table),
            Rule::Engines { index: 0 },
            "{engine} has no typed rope fields"
        );
    }
    // A native record may name any engine: it offers nothing.
    let native = text("", NATIVE).replace(r#"["llama-cpp"]"#, r#"["polystrata"]"#);
    ReachTable::parse(&native).expect("a native record names where it was read");
}

#[test]
fn a_record_names_its_source_quotes_it_and_dates_it() {
    let http = text("", YARN).replace("https://", "http://");
    assert_eq!(refused(&http), Rule::Source { index: 0 });
    let path = text("", YARN).replace(
        "https://example.org/widget",
        "docs/development/long-context.md",
    );
    assert_eq!(
        refused(&path),
        Rule::Source { index: 0 },
        "a path is a source of a measured record only"
    );
    let measured = path.replace("basis = \"maker\"", "basis = \"measured\"");
    ReachTable::parse(&measured).expect("a measured record names a path of this repository");
    let outside = measured.replace("docs/development", "../docs");
    assert_eq!(refused(&outside), Rule::Source { index: 0 });
    let quote = text("", YARN).replace(
        "quote = \"Context Length: 32,768 natively and 131,072 tokens with YaRN.\"",
        "quote = \"\"",
    );
    assert_eq!(refused(&quote), Rule::Quote { index: 0 });
    let long = text("", YARN).replace("Context Length", &"q".repeat(300));
    assert_eq!(refused(&long), Rule::Quote { index: 0 });
    for date in ["2026-13-01", "2026-1-01", "yesterday", "2026-11-32"] {
        let table = text("", YARN).replace("2026-11-17", date);
        assert_eq!(refused(&table), Rule::Checked { index: 0 }, "{date}");
    }
}

#[test]
fn the_basis_is_one_of_three_words() {
    for basis in ["maker", "engine", "measured"] {
        let source = if basis == "measured" {
            "docs/development/long-context.md"
        } else {
            "https://example.org/widget"
        };
        let table = text("", YARN)
            .replace("basis = \"maker\"", &format!("basis = \"{basis}\""))
            .replace("https://example.org/widget", source);
        ReachTable::parse(&table).unwrap_or_else(|error| panic!("{basis}: {error}"));
    }
    let other = text("", YARN).replace("basis = \"maker\"", "basis = \"rumour\"");
    assert!(matches!(
        ReachTable::parse(&other),
        Err(ReachError::Parse { .. })
    ));
}

#[test]
fn a_repository_or_a_name_belongs_to_one_family() {
    let second = |keys: &str| {
        format!(
            "{}\n[[family]]\nid = \"gadget\"\nlabel = \"Gadget\"\ntrained_context = 4096\n{keys}\n\n[[family.reach]]\n{NATIVE}\n",
            text("", YARN)
        )
        .replace("max_context = 32768\nengines", "max_context = 4096\nengines")
    };
    let twice = second(r#"repos = ["Widget-Org/widget-8b"]"#);
    assert!(
        matches!(ReachTable::parse(&twice), Err(ReachError::Twice { .. })),
        "a repository is compared without case"
    );
    let name_twice = text("names = [\"Widget\"]", YARN)
        + &format!(
            "\n[[family]]\nid = \"gadget\"\nlabel = \"Gadget\"\ntrained_context = 32768\nnames = [\"widget\"]\n\n[[family.reach]]\n{NATIVE}\n"
        );
    assert!(
        matches!(
            ReachTable::parse(&name_twice),
            Err(ReachError::Twice { .. })
        ),
        "a name is compared without case: {name_twice}"
    );
    let id_twice = second("names = [\"Gadget\"]").replace("id = \"gadget\"", "id = \"widget-8b\"");
    assert!(matches!(
        ReachTable::parse(&id_twice),
        Err(ReachError::Family { rule: Rule::Id, .. })
    ));
}

#[test]
fn a_maximum_just_above_a_stop_is_refused_since_it_would_need_a_factor_no_source_states() {
    // 32,768 x 4 = 131,072: a figure within 5 % above a stop needs the next power of two.
    for max in [131_073, 137_000, 137_625] {
        let record = YARN.replace("max_context = 131072", &format!("max_context = {max}"));
        assert_eq!(
            refused(&text("", &record)),
            Rule::RoundAbove { index: 0 },
            "{max}"
        );
    }
    // Far enough above is its own figure; at the stop and below it are fine.
    for max in [65_536, 100_000, 130_000, 131_072, 150_000] {
        let record = YARN.replace("max_context = 131072", &format!("max_context = {max}"));
        ReachTable::parse(&text("", &record))
            .unwrap_or_else(|error| panic!("{max} is a figure of its own: {error}"));
    }
}

#[test]
fn a_record_states_its_factor_unless_it_says_it_does_not() {
    let stated = ReachTable::parse(&text("", YARN)).expect("parses");
    assert!(stated.families()[0].reach[0].scale_stated);
    let derived =
        ReachTable::parse(&text("", &format!("{YARN}\nscale_stated = false"))).expect("parses");
    assert!(!derived.families()[0].reach[0].scale_stated);
}
