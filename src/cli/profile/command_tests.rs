//! The words of `ib profile set`: how its arguments are read, what it says of the two identities,
//! and what each refusal reads like.

use super::*;
use crate::backend_kind::knobs::Knob;
#[cfg(unix)]
use crate::testkit::{TempDir, toml_path};

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(ToString::to_string).collect()
}

#[test]
fn the_flag_stands_anywhere_and_the_assignment_splits_at_the_first_equals() {
    for args in [
        words(&["set", "m", "sampling.temperature=0.6", "--write"]),
        words(&["--write", "set", "m", "sampling.temperature=0.6"]),
        words(&["set", "--write", "m", "sampling.temperature=0.6"]),
    ] {
        let plan = parse(args).unwrap();
        assert_eq!(
            (plan.key.as_str(), plan.field.as_str(), plan.value.as_str()),
            ("m", "sampling.temperature", "0.6")
        );
        assert!(plan.write);
    }
    let plan = parse(words(&["set", "m", "speculative.model=/a=b/c.gguf"])).unwrap();
    assert_eq!(plan.value, "/a=b/c.gguf");
    assert!(!plan.write);
}

#[test]
fn an_argument_that_is_not_an_edit_is_refused() {
    let refused = |args: &[&str]| parse(words(args)).err().unwrap().to_string();
    assert_eq!(
        refused(&[]),
        "profile needs a command; the only one is `set KEY FIELD=VALUE [--write]`"
    );
    assert_eq!(
        refused(&["get", "m", "x=1"]),
        "unknown profile command: get; the only one is `set KEY FIELD=VALUE [--write]`"
    );
    assert_eq!(
        refused(&["set"]),
        "profile set needs KEY FIELD=VALUE [--write]"
    );
    assert_eq!(
        refused(&["set", "m"]),
        "profile set needs KEY FIELD=VALUE [--write]"
    );
    for bare in ["x", "=1", "x="] {
        assert_eq!(
            refused(&["set", "m", bare]),
            format!("`{bare}` is not FIELD=VALUE")
        );
    }
    assert_eq!(
        refused(&["set", "m", "x=1", "y"]),
        "unexpected argument to profile set: y"
    );
}

#[test]
fn identity_lines_say_unchanged_once_or_each_id_that_moved() {
    let diff = |profile: (&str, &str), cache: (&str, &str)| IdentityDiff {
        profile: (profile.0.to_owned(), profile.1.to_owned()),
        cache: (cache.0.to_owned(), cache.1.to_owned()),
    };
    assert_eq!(
        identity_lines(&diff(("p1", "p1"), ("c1", "c1"))),
        ["identity unchanged: profile p1, cache c1"]
    );
    assert_eq!(
        identity_lines(&diff(("p1", "p2"), ("c1", "c1"))),
        ["profile id: p1 -> p2", "cache identity: c1 (unchanged)"]
    );
    assert_eq!(
        identity_lines(&diff(("p1", "p2"), ("c1", "c2"))),
        ["profile id: p1 -> p2", "cache identity: c1 -> c2"]
    );
}

#[test]
fn a_note_of_the_lift_speaks_of_arguments_that_are_gone() {
    let note = PrecedenceNote::RawOverridesTyped {
        knob: Knob::Sampling,
    };
    assert_eq!(
        note_text(&note),
        "the row's raw arguments for sampling outranked its typed value; the edit moved them into the profile, so the typed value is the one that counts now"
    );
    let other = PrecedenceNote::AmbiguousAbbreviation {
        option: "--max".to_owned(),
    };
    assert_eq!(note_text(&other), other.to_string());
}

#[test]
fn error_text_is_unchanged() {
    let cases = [
        (
            ProfileCommandError::NeedsCommand,
            "profile needs a command; the only one is `set KEY FIELD=VALUE [--write]`".to_owned(),
        ),
        (
            ProfileCommandError::UnknownField {
                model: "m".to_owned(),
                field: "x.y".to_owned(),
                engine: "llama-cpp",
                known: "slots, sampling.top_k".to_owned(),
            },
            "model m has no field `x.y`; the fields of llama-cpp are: slots, sampling.top_k"
                .to_owned(),
        ),
        (
            ProfileCommandError::NotInCatalog {
                model: "m".to_owned(),
            },
            "model m is defined in the user catalog, not in the catalog being edited".to_owned(),
        ),
        (
            ProfileCommandError::Lift {
                model: "m".to_owned(),
                source: LiftError::SlotCountUnstated,
            },
            "model m: the row states no slot count, so the server picks it; state the count first (edit `slots`)"
                .to_owned(),
        ),
        (
            ProfileCommandError::NotReproduced {
                model: "m".to_owned(),
            },
            "model m: the rewritten catalog does not read back as the edit made it; nothing was changed"
                .to_owned(),
        ),
        (
            ProfileCommandError::Edit(ConfigEditError::NeedsMigration {
                path: "/c/models.toml".into(),
            }),
            "the catalog /c/models.toml is schema v1; run `ib migrate`".to_owned(),
        ),
    ];
    for (error, text) in cases {
        assert_eq!(error.to_string(), text);
    }
}

/// A schema 2 catalog with one Strata row whose catalog entry names a projector. The launch
/// carries no projector option, so the file is in the id only through the catalog.
#[cfg(unix)]
fn strata_catalog(temp: &TempDir) -> std::path::PathBuf {
    let text = format!(
        "schema = 2\n\n[settings]\ndefault_model = \"delta\"\ndefault_preset = \"balanced\"\n\
         default_port = 18081\nmodel_dir = {models}\nprompt_cache = false\n\n\
         [backends.strata]\nkind = \"strata\"\nprogram = {engine}\nruntime_dir = {runtime}\n\n\
         [presets.balanced]\nargs = []\n\n\
         [[models]]\nkey = \"delta\"\nfile = \"delta.gguf\"\nmmproj = \"delta-projector.gguf\"\n\
         alias = \"delta\"\npurpose = \"test\"\ncontext = 4096\nquant = \"backend-defined\"\n\
         kv = \"int8\"\nbackend = \"Strata\"\nbackend_kind = \"strata\"\nbackend_runtime = \"strata\"\n\
         hint = \"test\"\nargs = [\"--pack\", {pack}, \"--mtp\", {mtp}, \"--kv\", \"int8\"]\n",
        models = toml_path(&temp.join("models")),
        engine = toml_path(&temp.join("runtime/engine")),
        runtime = toml_path(&temp.join("runtime/strata")),
        pack = toml_path(&temp.join("models/delta-pack")),
        mtp = toml_path(&temp.join("models/delta-mtp")),
    );
    temp.write("catalog.toml", text)
}

/// The ids `ib profile set` prints are the ones the daemon files the history under, also for a
/// row whose engine takes no projector option: an id that ignored the catalog's projector would
/// tell the person an edit starts no new history when the daemon reads another.
#[cfg(unix)]
#[test]
fn the_profile_id_it_prints_for_a_strata_row_with_a_projector_is_the_daemons() {
    use crate::supervisor::Supervisor;
    let temp = TempDir::new("profile-set-strata-projector");
    let catalog = strata_catalog(&temp);
    let plan = Plan {
        key: "delta".to_owned(),
        field: "sampling.temperature".to_owned(),
        value: "0.5".to_owned(),
        write: false,
    };

    let preview = prepare(&catalog, &plan)
        .unwrap()
        .expect("the edit changes the file");

    let supervisor = Supervisor::new(Config::load(&catalog).unwrap(), None);
    let stats: serde_json::Value = serde_json::from_str(&supervisor.stats_json()).unwrap();
    let row = stats["models"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["model"] == "delta")
        .unwrap();
    // A sampling edit moves neither id, so both sides are the id the daemon reads now.
    assert_eq!(preview.diff.profile.0, preview.diff.profile.1);
    assert_eq!(
        preview.diff.profile.0,
        row["profile"]["id"].as_str().unwrap()
    );
}
