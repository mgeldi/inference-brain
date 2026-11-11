//! The statements of the maintainer in a candidates file (`standing`, `leads`, `[[candidate.curated]]`):
//! what parses, what is refused with the candidate and the field named, and that a candidate which
//! states none is the candidate it was before.

use super::check;
use super::curation::{Curated, CuratedRole, Curation, Leads, Standing};
use super::synthetic::{Spec, file_of, shipped_offers};

const A: &str = "example-a";
const REPO: &str = "example-org/Example-A-GGUF";

const BALANCED: &str = r#"
[[candidate.curated]]
role = "balanced"
card_mib = 32000
ram_mib = 90000
stated_on = "2026-11-11"
"#;

/// A candidate with `keys` in its table and `curated` after it.
fn text(keys: &str, curated: &str) -> String {
    file_of(&[Spec {
        keys,
        curated,
        ..Spec::new(A, REPO)
    }])
}

/// The words of the refusal of a candidate with `keys` and `curated`.
fn refusal(keys: &str, curated: &str) -> String {
    check::parse("c.toml", &text(keys, curated))
        .expect_err("the file is refused")
        .to_string()
}

#[test]
fn a_candidate_that_states_nothing_has_the_default_statements_and_so_has_every_shipped_one() {
    let offers = check::parse("c.toml", &text("", "")).expect("valid");
    assert_eq!(offers[0].curation, Curation::default());
    assert_eq!(Curation::default().standing, Standing::Current);
    assert_eq!(Curation::default().leads, Leads::Anywhere);
    assert_eq!(shipped_offers().len(), 12);
    assert!(
        shipped_offers()
            .iter()
            .all(|offer| offer.curation == Curation::default())
    );
}

#[test]
fn every_statement_parses_into_the_offer() {
    let keys = "standing = \"legacy\"\nleads = \"where_backed\"";
    let ladder = format!(
        "{BALANCED}{}",
        BALANCED
            .replace("balanced", "speed")
            .replace("90000", "48000")
            .replace("2026-11-11", "2026-11-12")
    );
    let offers = check::parse("c.toml", &text(keys, &ladder)).expect("valid");
    let curation = &offers[0].curation;
    assert_eq!(curation.standing, Standing::Legacy);
    assert_eq!(curation.leads, Leads::WhereBacked);
    assert_eq!(curation.curated.len(), 2);
    assert_eq!(
        curation.curated[0],
        Curated {
            role: CuratedRole::Balanced,
            card_mib: 32_000,
            ram_mib: 90_000,
            stated_on: "2026-11-11".to_owned(),
        }
    );
    assert_eq!(curation.curated[1].role, CuratedRole::Speed);
    assert_eq!(curation.curated[1].ram_mib, 48_000);
}

#[test]
fn an_unknown_word_is_refused_with_the_candidate_and_the_field() {
    for (keys, field) in [
        ("standing = \"old\"", "standing = \"old\""),
        ("leads = \"always\"", "leads = \"always\""),
    ] {
        let words = refusal(keys, "");
        assert!(
            words.starts_with("c.toml: candidate \"example-a\""),
            "{words}"
        );
        assert!(words.contains(field), "{words}");
    }
    let words = refusal("", &BALANCED.replace("\"balanced\"", "\"best\""));
    assert!(words.contains("curated[0].role = \"best\""), "{words}");
    assert!(words.contains("speed, balanced, quality"), "{words}");
}

#[test]
fn a_statement_needs_its_class_and_its_date_and_knows_no_other_key() {
    for key in ["card_mib", "ram_mib", "stated_on", "role"] {
        let without = BALANCED
            .lines()
            .filter(|line| !line.starts_with(key))
            .collect::<Vec<_>>()
            .join("\n");
        let words = refusal("", &without);
        assert!(words.contains(&format!("missing field `{key}`")), "{words}");
    }
    let words = refusal("", &format!("{BALANCED}note = \"x\"\n"));
    assert!(words.contains("note"), "{words}");
}

#[test]
fn an_impossible_class_or_date_is_refused() {
    for (from, to, field) in [
        (
            "card_mib = 32000",
            "card_mib = 0",
            "curated[0].card_mib = 0",
        ),
        ("ram_mib = 90000", "ram_mib = 0", "curated[0].ram_mib = 0"),
        (
            "ram_mib = 90000",
            "ram_mib = 99999999999",
            "curated[0].ram_mib = 99999999999",
        ),
    ] {
        let words = refusal("", &BALANCED.replace(from, to));
        assert!(words.contains(field), "{words}");
        assert!(words.contains("outside 1..="), "{words}");
    }
    for date in ["last Tuesday", "2026-13-01", "2026-11-1x", ""] {
        let words = refusal("", &BALANCED.replace("2026-11-11", date));
        assert!(words.contains("curated[0].stated_on"), "{words}");
        assert!(words.contains("YYYY-MM-DD"), "{words}");
    }
}

#[test]
fn the_same_role_for_the_same_class_twice_is_refused_but_a_ladder_is_not() {
    let twice = format!("{BALANCED}{}", BALANCED.replace("2026-11-11", "2026-11-12"));
    let words = refusal("", &twice);
    assert!(words.contains("\"balanced\" twice"), "{words}");
    assert!(words.contains("32000 MiB card"), "{words}");
    let ladder = format!("{BALANCED}{}", BALANCED.replace("32000", "16000"));
    assert!(check::parse("c.toml", &text("", &ladder)).is_ok());
    let other_role = format!("{BALANCED}{}", BALANCED.replace("balanced", "quality"));
    assert!(check::parse("c.toml", &text("", &other_role)).is_ok());
}
