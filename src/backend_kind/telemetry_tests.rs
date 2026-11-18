//! The contract of the telemetry declaration: a backend kind either names the source its
//! request figures come from, or declares, as data, why the engine gives none. There is no third
//! state, so the UI never has to guess why a busy model shows nothing.
use super::BackendKind;
use super::telemetry::{
    BASALT_METRICS_SOURCE, FREETOKEN_STATS_SOURCE, LLAMA_METRICS_SOURCE, NINFER_REQUEST_LOG_SOURCE,
    STRATA_METRICS_SOURCE, TelemetryGap, TelemetryStrategy,
};

/// A stable machine word: lower-case ASCII, digits and the given separator, starting with a letter.
fn is_word(text: &str, separator: char) -> bool {
    text.chars()
        .next()
        .is_some_and(|first| first.is_ascii_lowercase())
        && text
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == separator)
}

/// The test that stands between a new backend kind and a silent gap. A kind that lists no
/// telemetry does not compile (`telemetry` is a required field of every capability table, and the
/// strategy an exhaustive enum); a kind that lists a gap must give it a word and a sentence.
#[test]
fn every_kind_declares_a_source_or_a_reason() {
    for kind in BackendKind::ALL {
        let strategy = kind.capabilities().telemetry;
        let name = kind.as_str();
        match (strategy.source(), strategy.gap()) {
            (Some(source), None) => {
                assert!(
                    is_word(source, '-'),
                    "{name}: source `{source}` is not a word"
                );
            }
            (None, Some(gap)) => {
                assert!(is_word(gap.code(), '_'), "{name}: code `{}`", gap.code());
                let sentence = gap.sentence();
                assert!(
                    sentence.ends_with('.')
                        && sentence.chars().next().is_some_and(char::is_uppercase),
                    "{name}: `{sentence}` is not a sentence"
                );
                assert!(!sentence.contains('\n'), "{name}: one line");
            }
            (source, gap) => panic!(
                "{name} declares {source:?} and {gap:?}: exactly one of a source and a reason"
            ),
        }
    }
}

#[test]
fn a_strategy_with_a_source_never_has_a_gap_and_the_other_way_round() {
    for strategy in [
        TelemetryStrategy::LlamaCppMetrics,
        TelemetryStrategy::NinferRequestLog,
        TelemetryStrategy::FreeTokenStats,
        TelemetryStrategy::StrataMetrics,
        TelemetryStrategy::BasaltMetrics,
    ] {
        assert!(strategy.source().is_some(), "{strategy:?}");
        assert_eq!(strategy.gap(), None, "{strategy:?}");
    }
    for gap in TelemetryGap::ALL {
        let strategy = TelemetryStrategy::Unavailable(*gap);
        assert_eq!(strategy.source(), None, "{gap:?}");
        assert_eq!(strategy.gap(), Some(*gap));
        assert!(!strategy.times_requests(), "{gap:?}");
        assert!(!strategy.readable_after_exit(), "{gap:?}");
    }
}

#[test]
fn the_reasons_are_distinct_and_each_is_declared_by_a_kind() {
    let mut codes = std::collections::BTreeSet::new();
    for gap in TelemetryGap::ALL {
        assert!(codes.insert(gap.code()), "{gap:?} repeats a code");
        assert!(
            BackendKind::ALL
                .into_iter()
                .any(|kind| kind.capabilities().telemetry.gap() == Some(*gap)),
            "{gap:?} is declared by no kind: delete it or declare it"
        );
    }
}

#[test]
fn the_source_words_are_the_ones_the_telemetry_document_has_always_used() {
    let words = [
        (TelemetryStrategy::LlamaCppMetrics, "llama-cpp-metrics"),
        (TelemetryStrategy::NinferRequestLog, "ninfer-request-log"),
        (TelemetryStrategy::FreeTokenStats, "freetoken-stats"),
        (TelemetryStrategy::StrataMetrics, "strata-metrics"),
        (TelemetryStrategy::BasaltMetrics, "basalt-metrics"),
    ];
    for (strategy, word) in words {
        assert_eq!(strategy.source(), Some(word));
    }
    assert_eq!(LLAMA_METRICS_SOURCE, "llama-cpp-metrics");
    assert_eq!(NINFER_REQUEST_LOG_SOURCE, "ninfer-request-log");
    assert_eq!(FREETOKEN_STATS_SOURCE, "freetoken-stats");
    assert_eq!(STRATA_METRICS_SOURCE, "strata-metrics");
    assert_eq!(BASALT_METRICS_SOURCE, "basalt-metrics");
}

#[test]
fn vllm_is_the_kind_that_declares_a_gap() {
    let gapped: Vec<&str> = BackendKind::ALL
        .into_iter()
        .filter(|kind| kind.capabilities().telemetry.gap().is_some())
        .map(BackendKind::as_str)
        .collect();
    assert_eq!(gapped, ["vllm"]);
    assert_eq!(
        BackendKind::Vllm.capabilities().telemetry,
        TelemetryStrategy::Unavailable(TelemetryGap::NotRead)
    );
}

/// The words a client can read are written down in `docs/control-api.md`, in the
/// `## Request telemetry` section that documents the keys carrying them, and in the backticked
/// form the table uses. A substring search over the whole file would pass on prose that
/// names nothing: the section and the backticks are what make the check mean what it says.
#[test]
fn the_docs_name_every_declared_word_in_their_own_section() {
    let problems = undocumented_words(include_str!("../../docs/control-api.md"));
    assert!(problems.is_empty(), "{problems:#?}");
}

/// What `docs` leaves unsaid: one line per declared word its `## Request telemetry` section does
/// not list in backticks, or the one line saying the section is not there.
fn undocumented_words(docs: &str) -> Vec<String> {
    let Some(section) = telemetry_section(docs) else {
        return vec!["the docs have no `## Request telemetry` section".to_owned()];
    };
    let mut problems = Vec::new();
    for gap in TelemetryGap::ALL {
        if !section.contains(&format!("`{}`", gap.code())) {
            problems.push(format!(
                "the `## Request telemetry` section lists no `{}`",
                gap.code()
            ));
        }
    }
    let sources = BackendKind::ALL
        .into_iter()
        .filter_map(|kind| kind.capabilities().telemetry.source());
    for source in sources {
        if !section.contains(&format!("`{source}`")) {
            problems.push(format!(
                "the `## Request telemetry` section lists no `{source}`"
            ));
        }
    }
    problems
}

/// The `## Request telemetry` section of the docs: from its heading to the next heading of the
/// same level, `None` when the docs have no such section.
fn telemetry_section(docs: &str) -> Option<&str> {
    let start = docs.find("## Request telemetry")?;
    let rest = &docs[start..];
    let end = rest[3..].find("\n## ").map_or(rest.len(), |at| at + 3);
    Some(&rest[..end])
}

/// A docs file whose section heading is gone (renamed, or moved) fails the check, even when
/// every word is still written somewhere else in the file.
#[test]
fn a_docs_file_without_the_section_fails_the_check_even_if_it_names_every_word() {
    let mut elsewhere = String::from("## Something else\n");
    for gap in TelemetryGap::ALL {
        elsewhere.push_str(&format!("`{}`\n", gap.code()));
    }
    for kind in BackendKind::ALL {
        if let Some(source) = kind.capabilities().telemetry.source() {
            elsewhere.push_str(&format!("`{source}`\n"));
        }
    }
    let problems = undocumented_words(&elsewhere);
    assert!(
        problems
            .iter()
            .any(|problem| problem.contains("have no `## Request telemetry` section")),
        "a missing section is its own problem: {problems:#?}"
    );
    let renamed = elsewhere.replace("## Something else", "## Request telemetry (old)");
    assert!(
        undocumented_words(&renamed).is_empty(),
        "the heading may carry more words after its title"
    );
}

#[test]
fn the_section_helper_finds_the_telemetry_section_and_nothing_wider() {
    let docs = "## Request telemetry\none `not_read`\n\n## The roles table\nnot_read elsewhere\n";
    let found = telemetry_section(docs).expect("the docs have the section");
    assert!(found.contains("`not_read`"), "{found}");
    assert!(!found.contains("elsewhere"), "{found}");
    assert_eq!(telemetry_section("no sections here"), None);
}
