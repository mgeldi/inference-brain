//! The fold of a schema 1 history into the launches of a catalog: the pooling rule, the
//! conservation of every sum, the refusals, and that the result is a history the daemon opens.
//! Every name and number is synthetic; the sums use values a float holds exactly, so equal means
//! equal.
use super::import::{ImportError, fold_history};
use super::*;
use crate::testkit::{TempDir, error_chain};
use serde_json::{Value, json};

const CURRENT_ALPHA: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
const CURRENT_BETA: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
const ALPHA_LABEL: &str = "engine · ctx 4096";
const BETA_LABEL: &str = "engine · ctx 8192";

fn launches() -> Vec<CurrentLaunch> {
    vec![
        launch("alpha", CURRENT_ALPHA, ALPHA_LABEL),
        launch("beta", CURRENT_BETA, BETA_LABEL),
    ]
}

fn launch(model: &str, profile_id: &str, label: &str) -> CurrentLaunch {
    CurrentLaunch {
        model: model.to_owned(),
        profile_id: profile_id.to_owned(),
        label: label.to_owned(),
    }
}

/// The id `digit` repeated: 32 lowercase hexadecimal characters.
fn id(digit: char) -> String {
    digit.to_string().repeat(32)
}

/// A valid profile whose every counter is a multiple of `n`, so profiles of different `n` differ
/// in every field, and the electricity block is consistent (GPU requests within the observed
/// ones, system within GPU, GPU tokens within the reported).
fn profile(model: &str, profile_id: &str, label: &str, n: u64) -> StoredProfile {
    let ledger = |joules: f64, tokens: u64| EnergyLedger {
        energy_j: joules * n as f64,
        output_tokens: tokens * n,
        requests: n,
        approximate_requests: 0,
    };
    StoredProfile {
        model: model.to_owned(),
        profile_id: profile_id.to_owned(),
        label: label.to_owned(),
        prompt_tokens: 100 * n,
        decode_tokens: 40 * n,
        prompt_seconds: 0.25 * n as f64,
        decode_seconds: 0.5 * n as f64,
        sessions: n,
        last_used_ms: Some(1_000 + 10 * n),
        peak_vram_mib: 500 + n,
        electricity: ElectricityTotals {
            gpu: ledger(0.5, 10),
            system: ledger(0.75, 8),
            reported_output_tokens: 12 * n,
            observed_requests: n + 1,
        },
    }
}

fn document(profiles: Vec<StoredProfile>) -> StoredDocument {
    StoredDocument {
        schema_version: 1,
        saved_at_ms: 1_700_000_000_000,
        profiles,
    }
}

/// Alpha with four ids that share the launch's label; beta with three ids of three labels, one of
/// them the launch's; and a model the catalog does not have, with two ids.
fn history() -> StoredDocument {
    document(vec![
        profile("alpha", &id('1'), ALPHA_LABEL, 1),
        profile("alpha", &id('2'), ALPHA_LABEL, 2),
        profile("alpha", &id('3'), ALPHA_LABEL, 3),
        profile("alpha", &id('4'), ALPHA_LABEL, 4),
        profile("beta", &id('5'), BETA_LABEL, 5),
        profile("beta", &id('6'), "engine · ctx 16384", 6),
        profile("beta", &id('7'), "engine · ctx 2048", 7),
        profile("retired", &id('8'), "engine · ctx 4096", 8),
        profile("retired", &id('9'), "engine · ctx 1024", 9),
    ])
}

fn fold(document: StoredDocument) -> super::import::Folded {
    fold_history(document, &launches()).unwrap()
}

fn refusal(document: StoredDocument) -> ImportError {
    fold_history(document, &launches()).err().unwrap()
}

fn json_of(document: &StoredDocument) -> Value {
    serde_json::to_value(document).unwrap()
}

fn profile_of<'a>(
    document: &'a StoredDocument,
    model: &str,
    profile_id: &str,
) -> &'a StoredProfile {
    document
        .profiles
        .iter()
        .find(|profile| profile.model == model && profile.profile_id == profile_id)
        .unwrap_or_else(|| panic!("no profile {model} {profile_id}"))
}

#[test]
fn profiles_of_a_launch_with_its_label_fold_into_its_current_id() {
    let folded = fold(history());
    let ids: Vec<(&str, &str)> = folded
        .document
        .profiles
        .iter()
        .map(|profile| (profile.model.as_str(), profile.profile_id.as_str()))
        .collect();
    let (six, seven) = (id('6'), id('7'));
    let (eight, nine) = (id('8'), id('9'));
    assert_eq!(
        ids,
        vec![
            ("alpha", CURRENT_ALPHA),
            ("beta", six.as_str()),
            ("beta", seven.as_str()),
            ("beta", CURRENT_BETA),
            ("retired", eight.as_str()),
            ("retired", nine.as_str()),
        ],
        "sorted by model and id, as the writer keeps them"
    );
    assert_eq!(
        (
            folded.report.rows_merged,
            folded.report.profiles_folded,
            folded.report.profiles_kept
        ),
        (2, 5, 4)
    );
    assert_eq!(
        (folded.report.profiles_in(), folded.report.profiles_out()),
        (9, 6)
    );
}

#[test]
fn every_sum_is_conserved_and_the_peak_and_last_use_are_maxima() {
    let folded = fold(history());
    let report = &folded.report;
    assert_eq!(report.before, report.after, "the totals did not move");
    let expected = Counters {
        sessions: 45,
        prompt_tokens: 4_500,
        decode_tokens: 1_800,
        prompt_seconds: 11.25,
        decode_seconds: 22.5,
        electricity: ElectricityTotals {
            gpu: EnergyLedger {
                energy_j: 22.5,
                output_tokens: 450,
                requests: 45,
                approximate_requests: 0,
            },
            system: EnergyLedger {
                energy_j: 33.75,
                output_tokens: 360,
                requests: 45,
                approximate_requests: 0,
            },
            reported_output_tokens: 540,
            observed_requests: 54,
        },
    };
    assert_eq!(report.before, expected);

    let alpha = profile_of(&folded.document, "alpha", CURRENT_ALPHA);
    assert_eq!(alpha.label, ALPHA_LABEL);
    assert_eq!(
        (alpha.sessions, alpha.prompt_tokens, alpha.decode_tokens),
        (10, 1_000, 400)
    );
    assert_eq!(
        (alpha.prompt_seconds, alpha.decode_seconds),
        (2.5, 5.0),
        "seconds are summed"
    );
    assert_eq!(alpha.electricity.gpu.energy_j, 5.0);
    assert_eq!(alpha.electricity.system.energy_j, 7.5);
    assert_eq!(alpha.electricity.observed_requests, 14);
    assert_eq!(alpha.peak_vram_mib, 504, "the largest of 501 to 504");
    assert_eq!(alpha.last_used_ms, Some(1_040), "the latest of the four");
}

#[test]
fn what_does_not_fold_is_kept_as_it_was() {
    let source = history();
    let folded = fold(history());
    for (model, digit) in [
        ("beta", '6'),
        ("beta", '7'),
        ("retired", '8'),
        ("retired", '9'),
    ] {
        let kept = profile_of(&folded.document, model, &id(digit));
        let original = profile_of(&source, model, &id(digit));
        assert_eq!(
            serde_json::to_value(kept).unwrap(),
            serde_json::to_value(original).unwrap()
        );
    }
    let moved = profile_of(&folded.document, "beta", CURRENT_BETA);
    let original = profile_of(&source, "beta", &id('5'));
    assert_eq!(moved.sessions, original.sessions);
    assert_eq!(moved.peak_vram_mib, original.peak_vram_mib);
}

#[test]
fn a_profile_that_already_holds_the_current_id_is_pooled_with_the_rest() {
    let folded = fold(document(vec![
        profile("alpha", &id('1'), ALPHA_LABEL, 1),
        profile("alpha", CURRENT_ALPHA, ALPHA_LABEL, 2),
    ]));
    assert_eq!(folded.document.profiles.len(), 1);
    let pooled = profile_of(&folded.document, "alpha", CURRENT_ALPHA);
    assert_eq!(pooled.sessions, 3);
    assert_eq!(
        (folded.report.rows_merged, folded.report.profiles_folded),
        (1, 2)
    );
}

#[test]
fn the_order_of_the_file_changes_nothing() {
    let mut reversed = history();
    reversed.profiles.reverse();
    assert_eq!(
        json_of(&fold(history()).document),
        json_of(&fold(reversed).document)
    );
}

#[test]
fn the_result_is_a_document_of_the_current_writer() {
    let folded = fold(history());
    assert_eq!(folded.document.schema_version, DOCUMENT_VERSION);
    assert_eq!(folded.document.saved_at_ms, 1_700_000_000_000);
}

#[test]
fn folding_the_result_again_changes_nothing() {
    let first = fold(history());
    let again = fold_history(
        StoredDocument {
            schema_version: first.document.schema_version,
            saved_at_ms: first.document.saved_at_ms,
            profiles: first.document.profiles.iter().map(copy).collect(),
        },
        &launches(),
    )
    .unwrap();
    assert_eq!(json_of(&first.document), json_of(&again.document));
    assert_eq!(again.report.before, first.report.after);
    assert_eq!(again.report.profiles_in(), first.report.profiles_out());
    assert_eq!(again.report.profiles_folded, again.report.rows_merged);
}

fn copy(profile: &StoredProfile) -> StoredProfile {
    serde_json::from_value(serde_json::to_value(profile).unwrap()).unwrap()
}

#[test]
fn a_catalog_with_no_launch_keeps_every_profile() {
    let folded = fold_history(history(), &[]).unwrap();
    assert_eq!(folded.document.profiles.len(), 9);
    assert_eq!(
        (folded.report.rows_merged, folded.report.profiles_kept),
        (0, 9)
    );
    assert_eq!(folded.report.before, folded.report.after);
}

#[test]
fn only_schema_1_is_read() {
    for version in [0, 2, 7] {
        let mut other = history();
        other.schema_version = version;
        assert!(matches!(
            refusal(other),
            ImportError::UnsupportedSchema { version: found } if found == version
        ));
    }
    assert_eq!(
        refusal(StoredDocument {
            schema_version: 2,
            ..history()
        })
        .to_string(),
        "only a schema 1 speed history can be imported; this one is schema 2"
    );
}

#[test]
fn the_same_model_and_id_twice_is_refused() {
    let mut twice = history();
    twice
        .profiles
        .push(profile("alpha", &id('2'), "engine · ctx 99", 20));
    let error = refusal(twice);
    assert!(
        matches!(&error, ImportError::DuplicateProfile { model, profile_id }
            if model == "alpha" && *profile_id == id('2')),
        "{error}"
    );
    // The same id under another model is another profile.
    let mut shared = history();
    shared
        .profiles
        .push(profile("gamma", &id('2'), ALPHA_LABEL, 20));
    assert_eq!(fold(shared).document.profiles.len(), 7);
}

#[test]
fn a_label_over_the_writers_limit_is_refused() {
    let longest = "l".repeat(MAX_PROFILE_LABEL_BYTES);
    let mut fits = history();
    fits.profiles.push(profile("gamma", &id('a'), &longest, 1));
    assert_eq!(fold(fits).document.profiles.len(), 7);

    let mut over = history();
    over.profiles
        .push(profile("gamma", &id('a'), &(longest + "l"), 1));
    let error = refusal(over);
    assert!(
        matches!(&error, ImportError::LabelTooLong { model, bytes, limit, .. }
            if model == "gamma" && *bytes == MAX_PROFILE_LABEL_BYTES + 1 && *limit == MAX_PROFILE_LABEL_BYTES),
        "{error}"
    );
}

#[test]
fn a_profile_the_daemon_would_refuse_is_refused_with_its_reason() {
    type Damage = fn(&mut StoredProfile);
    let damages: [(&str, Damage, &str); 5] = [
        (
            "an id of the wrong shape",
            |p| p.profile_id = "XYZ".into(),
            "profile id must be exactly 32",
        ),
        (
            "an empty model",
            |p| p.model.clear(),
            "model must be non-empty",
        ),
        (
            "negative seconds",
            |p| p.prompt_seconds = -1.0,
            "non-finite or negative seconds",
        ),
        (
            "tokens without seconds",
            |p| p.decode_seconds = 0.0,
            "counters without paired work",
        ),
        (
            "no session",
            |p| p.sessions = 0,
            "counters without paired work",
        ),
    ];
    for (what, damage, reason) in damages {
        let mut broken = history();
        damage(&mut broken.profiles[0]);
        let error = refusal(broken);
        assert!(
            matches!(error, ImportError::InvalidProfile { .. })
                && error_chain(&error).contains(reason),
            "{what}: {}",
            error_chain(&error)
        );
    }
}

#[test]
fn more_profiles_than_the_history_keeps_are_refused() {
    let many = (0..=MAX_PROFILES)
        .map(|n| profile("alpha", &format!("{n:032x}"), "engine · ctx 1", 1))
        .collect();
    assert!(matches!(
        refusal(document(many)),
        ImportError::TooManyProfiles { count, limit } if count == MAX_PROFILES + 1 && limit == MAX_PROFILES
    ));
}

#[test]
fn an_id_kept_under_another_label_blocks_a_fold_into_it() {
    let clash = || profile("alpha", CURRENT_ALPHA, "engine · ctx 99", 3);
    for profiles in [
        vec![clash(), profile("alpha", &id('1'), ALPHA_LABEL, 1)],
        vec![profile("alpha", &id('1'), ALPHA_LABEL, 1), clash()],
    ] {
        let error = refusal(document(profiles));
        assert!(
            matches!(&error, ImportError::IdentityConflict { model, kept, current, .. }
                if model == "alpha" && kept == "engine · ctx 99" && current == ALPHA_LABEL),
            "{error}"
        );
    }
    // Alone, that profile is simply kept.
    let alone = fold(document(vec![clash()]));
    assert_eq!(alone.report.profiles_kept, 1);
}

#[test]
fn counters_that_do_not_fit_are_refused_not_wrapped() {
    let mut pooled = profile("alpha", &id('1'), ALPHA_LABEL, 1);
    pooled.sessions = u64::MAX;
    let error = refusal(document(vec![
        pooled,
        profile("alpha", &id('2'), ALPHA_LABEL, 1),
    ]));
    assert!(matches!(error, ImportError::Overflow { .. }), "{error}");

    let mut first = profile("alpha", &id('1'), ALPHA_LABEL, 1);
    first.sessions = u64::MAX;
    let second = profile("retired", &id('2'), "engine · ctx 1", 1);
    let error = refusal(document(vec![first, second]));
    assert!(matches!(error, ImportError::Overflow { .. }), "{error}");
}

#[test]
fn a_launch_the_history_could_not_hold_is_refused() {
    for (what, launches) in [
        (
            "an id of the wrong shape",
            vec![launch("alpha", "short", ALPHA_LABEL)],
        ),
        ("an empty label", vec![launch("alpha", CURRENT_ALPHA, "")]),
        (
            "an empty model",
            vec![launch("", CURRENT_ALPHA, ALPHA_LABEL)],
        ),
    ] {
        let error = fold_history(history(), &launches).err().unwrap();
        assert!(
            matches!(error, ImportError::InvalidLaunch { .. }),
            "{what}: {error}"
        );
    }
    let twice = vec![
        launch("alpha", CURRENT_ALPHA, ALPHA_LABEL),
        launch("alpha", CURRENT_BETA, BETA_LABEL),
    ];
    assert!(matches!(
        fold_history(history(), &twice).err().unwrap(),
        ImportError::DuplicateLaunch { model } if model == "alpha"
    ));
}

#[test]
fn the_result_opens_as_a_history_at_daemon_start() {
    let folded = fold(history());
    let bytes = serialize_document(&folded.document).unwrap();
    let temp = TempDir::new("import-opens");
    let path = temp.join("telemetry/model-speeds.json");
    temp.write("telemetry/model-speeds.json", &bytes);

    let opened = ModelHistory::open(Some(path));
    let view = opened.persistence();
    assert_eq!(view.status, PersistenceStatus::Writable, "{:?}", view.error);
    assert_eq!(opened.all_profiles().len(), 6);
    let alpha = opened.lookup("alpha", CURRENT_ALPHA).unwrap();
    assert_eq!(
        (alpha.sessions, alpha.prompt_tokens, alpha.decode_tokens),
        (10, 1_000, 400)
    );
    assert_eq!(alpha.last_used_ms, Some(1_040));
    assert_eq!(opened.peak_vram_mib("alpha", CURRENT_ALPHA), Some(504));
    let energy = opened.lookup_electricity("alpha", CURRENT_ALPHA).unwrap();
    assert_eq!(energy.gpu.energy_j, 5.0);
    assert_eq!(opened.count_other_profiles("beta", CURRENT_BETA), 2);
    assert_eq!(opened.count_other_profiles("alpha", CURRENT_ALPHA), 0);
    assert_eq!(opened.count_other_profiles("retired", &id('8')), 1);
}

#[test]
fn a_refusal_reads_as_a_sentence() {
    let mut other = history();
    other.profiles.push(profile("alpha", &id('2'), "x", 1));
    assert_eq!(
        refusal(other).to_string(),
        format!("the history lists model alpha profile {} twice", id('2'))
    );
}

#[test]
fn an_empty_history_folds_to_an_empty_one() {
    let value = json!({"schema_version": 1, "saved_at_ms": 5, "profiles": []});
    let empty: StoredDocument = serde_json::from_value(value).unwrap();
    let folded = fold(empty);
    assert!(folded.document.profiles.is_empty());
    assert_eq!(folded.report.before, Counters::default());
}
