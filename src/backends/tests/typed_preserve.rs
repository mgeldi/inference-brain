//! The lift of the thinking-history flag into `reasoning.preserve` (Task 34): a row with a lone
//! `--reasoning-preserve` or `--no-reasoning-preserve` and its lifted twin are the same launch for
//! every request that does not set the history through the `preserve_thinking` key alone. The
//! request beats the row, so next to a mode of the qwen or qwen40b tables (the key alone) the
//! typed flag is not written while the raw one stays: the lifted launch is the raw one without
//! that flag. The harness rows that state the flag also state the key, which the lift keeps raw (a
//! carrier), so they never lift it; this is the case they leave out.

use super::llama_render::{assert_same_launch, plan_of, with_lift};
use super::{catalog, model_mut, request, strings};
use crate::backend_kind::BackendKind;
use crate::backend_kind::knobs::Knob;
use crate::config::{BuiltInProfile, Config, Profile, RuntimeModeProfile};
use crate::launch::knobs::RowKeys;
use crate::launch::lift::{KnobEdit, lift};
use crate::runtime_modes::profile_mode_launch;
use crate::testkit::TempDir;

const KEY: &str = "llama-test";
const CONTEXT: u32 = 8192;

/// The row of a lone `flag` and the same row once the flag is lifted into the profile: the
/// catalog as it stands and as the lift leaves it.
fn lifted_pair(root: &TempDir, flag: &str, word: &str) -> (Config, Config) {
    let row = ["--jinja", flag, "--temp", "0.7", "-fa", "on"];
    let mut config = catalog(root);
    let model = model_mut(&mut config, KEY);
    model.args = strings(&row);
    model.context = CONTEXT;
    let keys = RowKeys {
        context: Some(CONTEXT),
        ..RowKeys::default()
    };
    let edit = KnobEdit {
        knob: Knob::Reasoning,
        field: "preserve",
        value: word.into(),
    };
    let mut profile = Profile::default();
    let spec = BackendKind::LlamaCpp.spec();
    let lifted = lift(spec, &strings(&row), &mut profile, &edit, &keys).unwrap();
    // The flag left the row for the profile; every other token kept its place.
    let rest = strings(&["--jinja", "--temp", "0.7", "-fa", "on"]);
    assert_eq!(lifted.args, rest);
    let kept = profile.reasoning.as_ref().and_then(|r| r.preserve);
    assert_eq!(kept, Some(word == "on"));
    let edited = with_lift(&config, KEY, &profile, &lifted);
    (config, edited)
}

const FLAGS: [(&str, &str); 2] = [
    ("--reasoning-preserve", "on"),
    ("--no-reasoning-preserve", "off"),
];

#[test]
fn a_lone_preserve_flag_lifts_into_the_profile_and_launches_the_same_for_every_request() {
    let root = TempDir::new("typed-preserve-lift");
    let mode = |name, keeps| {
        profile_mode_launch(
            &RuntimeModeProfile::BuiltIn(BuiltInProfile::Qwen38),
            name,
            keeps,
        )
        .unwrap()
        .args
    };
    // The qwen38 table writes the flag and the key, so its mode deletes the row's flag, typed or raw.
    let modes = [mode("deep", false), mode("coding", true)];
    let mut lifts = 0;
    for (flag, word) in FLAGS {
        let (config, edited) = lifted_pair(&root, flag, word);
        let plain = [("balanced", Vec::new()), ("fast", Vec::new())];
        let asks = plain
            .into_iter()
            .chain(modes.iter().map(|args| ("balanced", args.clone())));
        for (preset, extra) in asks {
            let extra: Vec<&str> = extra.iter().map(String::as_str).collect();
            let asked = request(KEY, preset, None, &extra);
            let raw = plan_of(&config, &asked).unwrap();
            let typed = plan_of(&edited, &asked).unwrap();
            assert_same_launch(
                (&config, &raw),
                (&edited, &typed),
                true,
                &format!("{flag} {preset} {extra:?}"),
            );
            lifts += 1;
        }
    }
    assert_eq!(lifts, 8);
}

#[test]
fn next_to_a_mode_that_sets_the_key_alone_the_lifted_row_is_the_raw_one_without_its_flag() {
    let root = TempDir::new("typed-preserve-key-alone");
    let modes = [
        (BuiltInProfile::Qwen, "thinking"),
        (BuiltInProfile::Qwen40b, "coding"),
    ];
    for (flag, word) in FLAGS {
        let (config, edited) = lifted_pair(&root, flag, word);
        for (profile, name) in modes {
            let mode = profile_mode_launch(&RuntimeModeProfile::BuiltIn(profile), name, true)
                .unwrap()
                .args;
            let extra: Vec<&str> = mode.iter().map(String::as_str).collect();
            let asked = request(KEY, "balanced", None, &extra);
            let raw = plan_of(&config, &asked).unwrap().built().args.clone();
            let typed = plan_of(&edited, &asked).unwrap().built().args.clone();
            let at = format!("{flag} {} mode", profile.as_str());
            // Raw rows keep their flag; the typed one gives way to the mode's key.
            assert_eq!(raw.iter().filter(|arg| *arg == flag).count(), 1, "{at}");
            assert_eq!(typed.iter().filter(|arg| *arg == flag).count(), 0, "{at}");
            let without: Vec<String> = raw.into_iter().filter(|arg| arg != flag).collect();
            assert_eq!(typed, without, "{at}");
        }
    }
}
