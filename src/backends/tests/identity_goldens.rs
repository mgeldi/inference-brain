//! Identity goldens for the 22 pinned launch commands of `backends::tests`: what each command
//! hashes to as a prompt-cache fingerprint and as a speed-history profile, the parameters,
//! slot and offload facts read from its arguments, and the digest of the embedded Python
//! launch adapter where there is one. The values are what the code produced on the commit the
//! pins were taken from; they are the proof that moving the launch code changes no persisted
//! identity, so a refactor never edits them. Only a decision to change a launch argument may.
//!
//! The commands are made machine-independent first (`neutral`): the temporary directory of the
//! fixture becomes `/synthetic` in every argument and environment value and the program becomes
//! `/synthetic/runtime`. No such path exists, so no identity reads a size or a modification
//! time, and the hashes are the same on every host of this architecture (the identities hash
//! `std::env::consts::ARCH`, so the module is compiled on x86_64 only).

use super::{EXPECTED, all_cases};
use crate::backend_kind::BackendKind;
use crate::identity::digest;
use crate::launch::LaunchCommand;
use crate::launch::params::launch_params_json;
use crate::model_profile::{from_launch, offloads_weights};
use crate::model_slots::{ModelSlots, derive};
use crate::testkit::TempDir;
use crate::testkit::plan_of;
use std::path::{Path, PathBuf};

const SYNTHETIC_ROOT: &str = "/synthetic";

/// Stands for the catalog `context` of a row, which a built command does not carry; the slot
/// facts divide it by the slot count the arguments state.
pub(super) const PINNED_CONTEXT: u32 = 262_144;

/// The facts of one command that persist or are published. `params` is the compact JSON of
/// `launch_params_json`; `script_digest` is set for the five commands run through an embedded
/// Python adapter, whose script is `args[1]`.
pub(super) struct IdentityGolden {
    pub(super) cache_identity: &'static str,
    pub(super) profile_id: &'static str,
    pub(super) profile_label: &'static str,
    params: &'static str,
    pub(super) parallel_slots: Option<u32>,
    pub(super) slot_context: Option<u32>,
    pub(super) offloads_weights: bool,
    script_digest: Option<&'static str>,
}

#[rustfmt::skip]
pub(super) const IDENTITY_GOLDENS: &[(&str, IdentityGolden)] = &[
    (
        "llama defaults",
        IdentityGolden {
            cache_identity: "d9fbe29553faaccb",
            profile_id: "b0ef9cb99cfe322b47fd657f90faeca2",
            profile_label: "llama-cpp · ctx 153600 · K q8_0 · V q8_0",
            params: r#"{"context":"153600","predict":"32768","batch":"2048","ubatch":"1024","threads":"15","threads_batch":"15","cache_type_k":"q8_0","cache_type_v":"q8_0"}"#,
            parallel_slots: None,
            slot_context: None,
            offloads_weights: false,
            script_digest: None,
        },
    ),
    (
        "llama preset with context, explicit port and request options",
        IdentityGolden {
            cache_identity: "1963c5144346833b",
            profile_id: "b98eb892dbe7d0d769d9bcfca02c9e07",
            profile_label: "llama-cpp · ctx 4096 · K q8_0 · V q8_0",
            params: r#"{"context":"4096","predict":"32768","batch":"1024","ubatch":"1024","threads":"8","threads_batch":"6","cache_type_k":"q8_0","cache_type_v":"q8_0","reasoning":"off","temperature":"0.3"}"#,
            parallel_slots: None,
            slot_context: None,
            offloads_weights: false,
            script_digest: None,
        },
    ),
    (
        "llama model owns its port and slot path",
        IdentityGolden {
            cache_identity: "f2ab2e770ad66d52",
            profile_id: "b0ef9cb99cfe322b47fd657f90faeca2",
            profile_label: "llama-cpp · ctx 153600 · K q8_0 · V q8_0",
            params: r#"{"context":"153600","predict":"32768","batch":"2048","ubatch":"1024","threads":"15","threads_batch":"15","cache_type_k":"q8_0","cache_type_v":"q8_0"}"#,
            parallel_slots: None,
            slot_context: None,
            offloads_weights: false,
            script_digest: None,
        },
    ),
    (
        "llama prompt cache off",
        IdentityGolden {
            cache_identity: "1b8f4a4ac08a82ae",
            profile_id: "ee7d51e09f9be85b43caf4b115acb740",
            profile_label: "llama-cpp · ctx 65536 · K q8_0 · V q8_0",
            params: r#"{"context":"65536","predict":"32768","batch":"1024","ubatch":"1024","threads":"15","threads_batch":"15","parallel":"2","cache_type_k":"q8_0","cache_type_v":"q8_0"}"#,
            parallel_slots: Some(2),
            slot_context: Some(131072),
            offloads_weights: false,
            script_digest: None,
        },
    ),
    (
        "llama vision and preset context",
        IdentityGolden {
            cache_identity: "7a4535b50d7a4a1f",
            profile_id: "d742750d7667285fdbd353f4c15a02c4",
            profile_label: "llama-cpp · ctx 32768 · K q8_0 · V q8_0",
            params: r#"{"context":"32768","threads":"15","threads_batch":"15","cache_type_k":"q8_0","cache_type_v":"q8_0"}"#,
            parallel_slots: None,
            slot_context: None,
            offloads_weights: false,
            script_digest: None,
        },
    ),
    (
        "llama model environment",
        IdentityGolden {
            cache_identity: "181ddd6f9e643812",
            profile_id: "5f0d75773dcaa96748450bf4bd91a4b5",
            profile_label: "llama-cpp · ctx 153600 · K q8_0 · V q8_0",
            params: r#"{"context":"153600","predict":"32768","batch":"2048","ubatch":"1024","threads":"15","threads_batch":"15","cache_type_k":"q8_0","cache_type_v":"q8_0"}"#,
            parallel_slots: None,
            slot_context: None,
            offloads_weights: false,
            script_digest: None,
        },
    ),
    (
        "vllm defaults",
        IdentityGolden {
            cache_identity: "69118229135a53db",
            profile_id: "c5fb76a74499370b99bc14057e8528d2",
            profile_label: "vllm · ctx 4096",
            params: r#"{"context":"4096"}"#,
            parallel_slots: None,
            slot_context: None,
            offloads_weights: false,
            script_digest: None,
        },
    ),
    (
        "vllm aliases, preset context, request options",
        IdentityGolden {
            cache_identity: "81fbf852fd68bb35",
            profile_id: "6fd3549b4d8333f990e3e394bd42005f",
            profile_label: "vllm · ctx 8192",
            params: r#"{"context":"8192"}"#,
            parallel_slots: None,
            slot_context: None,
            offloads_weights: false,
            script_digest: None,
        },
    ),
    (
        "vllm model owns host, name and length",
        IdentityGolden {
            cache_identity: "9a786430c770de38",
            profile_id: "e59c1a2522fe71a7221a2e764d27eab3",
            profile_label: "vllm · ctx 2048",
            params: r#"{"context":"2048"}"#,
            parallel_slots: None,
            slot_context: None,
            offloads_weights: false,
            script_digest: None,
        },
    ),
    (
        "vllm weights from the model directory",
        IdentityGolden {
            cache_identity: "b383ca9a8db24edc",
            profile_id: "598f78cccbf34a270db18efaad01dd21",
            profile_label: "vllm · ctx 4096",
            params: r#"{"context":"4096"}"#,
            parallel_slots: None,
            slot_context: None,
            offloads_weights: false,
            script_digest: None,
        },
    ),
    (
        "vllm model environment",
        IdentityGolden {
            cache_identity: "aacf5e47fdf23b62",
            profile_id: "987c7b6c0757cd3a3d6eaa86bb3e5965",
            profile_label: "vllm · ctx 4096",
            params: r#"{"context":"4096"}"#,
            parallel_slots: None,
            slot_context: None,
            offloads_weights: false,
            script_digest: None,
        },
    ),
    (
        "ninfer defaults",
        IdentityGolden {
            cache_identity: "621c5657c1d1af62",
            profile_id: "ecabb6da35790e7fef01787f12eb3535",
            profile_label: "ninfer · ctx 4096",
            params: r#"{"context":"4096","kv_capacity":"4096"}"#,
            parallel_slots: None,
            slot_context: None,
            offloads_weights: false,
            script_digest: None,
        },
    ),
    (
        "ninfer options at every level",
        IdentityGolden {
            cache_identity: "197bcfd3c5b6c603",
            profile_id: "ee62c417f20b35c7670cf35aed412d91",
            profile_label: "ninfer · ctx 3072",
            params: r#"{"context":"3072","kv_capacity":"auto"}"#,
            parallel_slots: None,
            slot_context: None,
            offloads_weights: false,
            script_digest: None,
        },
    ),
    (
        "ninfer explicit capacity",
        IdentityGolden {
            cache_identity: "5f4c810f1d9ab18b",
            profile_id: "d0bb8fdbf4f8892238c5dec180e75597",
            profile_label: "ninfer · ctx 4096",
            params: r#"{"context":"4096","kv_capacity":"9000"}"#,
            parallel_slots: None,
            slot_context: None,
            offloads_weights: false,
            script_digest: None,
        },
    ),
    (
        "ninfer model environment",
        IdentityGolden {
            cache_identity: "5044b9776d9b4713",
            profile_id: "2ed58fda0d0c99e7b41caf4a12fefada",
            profile_label: "ninfer · ctx 4096",
            params: r#"{"context":"4096","kv_capacity":"4096"}"#,
            parallel_slots: None,
            slot_context: None,
            offloads_weights: false,
            script_digest: None,
        },
    ),
    (
        "freetoken defaults",
        IdentityGolden {
            cache_identity: "62a34201b1cc74af",
            profile_id: "4a955e569f87ca5ac057f922b275cac6",
            profile_label: "freetoken · ctx 4096",
            params: r#"{"context":"4096","max_seq_len_override":"4096","num_tokens":"4096"}"#,
            parallel_slots: None,
            slot_context: None,
            offloads_weights: false,
            script_digest: None,
        },
    ),
    (
        "freetoken options at every level",
        IdentityGolden {
            cache_identity: "1168c58dc4a73b14",
            profile_id: "255859865cc92405717504d92919db83",
            profile_label: "freetoken · ctx 4096",
            params: r#"{"context":"4096","max_seq_len_override":"4096","num_tokens":"4096"}"#,
            parallel_slots: None,
            slot_context: None,
            offloads_weights: false,
            script_digest: None,
        },
    ),
    // The three Strata commands were re-taken by decision: argv[1] is the embedded
    // adapter, which now reads `--batch`/`--slots`. With the earlier script as argv[1] the earlier
    // identities come out again, so nothing else in these commands changed.
    (
        "strata defaults",
        IdentityGolden {
            cache_identity: "be83e00944ea9556",
            profile_id: "91cb7c137004fa395ab2c81ab38389a0",
            profile_label: "strata · ctx 262144 · spec 4",
            params: r#"{"context":"262144","temperature":"1.0","top_k":"20","top_p":"0.95","spec":"4","default_max_tokens":"100000","reasoning_effort":"xhigh","expert_cache":"auto","prefill":"auto","spec_min_p":"0.5","kv":"int8","kv_resident":"32768","vram_reserve_mib":"700","image_max_tokens":"1024","vision":true}"#,
            parallel_slots: None,
            slot_context: None,
            offloads_weights: false,
            script_digest: Some("149e440f590015fe"),
        },
    ),
    (
        "strata coder profile, options at every level, cache off",
        IdentityGolden {
            cache_identity: "3a08b7c4c0904663",
            profile_id: "7f3f0a0b2df75b1bb21072f36f5612fc",
            profile_label: "strata · ctx 262144 · spec 2",
            params: r#"{"context":"262144","temperature":"0.5","top_k":"32","top_p":"0.95","spec":"2","default_max_tokens":"100000","reasoning_effort":"xhigh","expert_cache":"auto","prefill":"auto","spec_min_p":"0.5","kv":"int8","kv_resident":"32768","vram_reserve_mib":"700","image_max_tokens":"1024","vision":true}"#,
            parallel_slots: None,
            slot_context: None,
            offloads_weights: false,
            script_digest: Some("149e440f590015fe"),
        },
    ),
    (
        "strata without vision",
        IdentityGolden {
            cache_identity: "9524830034f7b215",
            profile_id: "9724875de3ec33cd2a9b353fd5f5bb1a",
            profile_label: "strata · ctx 262144 · spec 4",
            params: r#"{"context":"262144","temperature":"1.0","top_k":"20","top_p":"0.95","spec":"4","default_max_tokens":"100000","reasoning_effort":"xhigh","expert_cache":"auto","prefill":"auto","spec_min_p":"0.5","kv":"int8","kv_resident":"32768","vram_reserve_mib":"512"}"#,
            parallel_slots: None,
            slot_context: None,
            offloads_weights: false,
            script_digest: Some("149e440f590015fe"),
        },
    ),
    (
        "polystrata defaults",
        IdentityGolden {
            cache_identity: "91eed64009d7dea0",
            profile_id: "11373978678567c92d2e6b5ca75be925",
            profile_label: "polystrata · ctx 131072",
            params: r#"{"context":"131072"}"#,
            parallel_slots: None,
            slot_context: None,
            offloads_weights: false,
            script_digest: Some("3847a4f4eb1334fb"),
        },
    ),
    (
        "polystrata options at every level",
        IdentityGolden {
            cache_identity: "8fd22cfa6650991b",
            profile_id: "f76eb3f5215deb9b0a92c98f7fe07e4e",
            profile_label: "polystrata · ctx 131072",
            params: r#"{"context":"131072","threads":"8","temperature":"0.5"}"#,
            parallel_slots: None,
            slot_context: None,
            offloads_weights: false,
            script_digest: Some("3847a4f4eb1334fb"),
        },
    ),
];

/// The command with the fixture directory replaced by `/synthetic`, as a machine with no such
/// path sees it.
pub(super) fn neutral(command: LaunchCommand, root: &str) -> LaunchCommand {
    let swap = |text: &str| text.replace(root, SYNTHETIC_ROOT);
    LaunchCommand {
        program: PathBuf::from(format!("{SYNTHETIC_ROOT}/runtime")),
        args: command.args.iter().map(|arg| swap(arg)).collect(),
        env: command
            .env
            .iter()
            .map(|(key, value)| (key.clone(), swap(value)))
            .collect(),
        ..command
    }
}

/// The 22 pinned commands, neutral, with the case names of `backends::tests`.
pub(super) fn neutral_commands() -> Vec<(&'static str, LaunchCommand)> {
    assert!(
        !Path::new(SYNTHETIC_ROOT).exists(),
        "{SYNTHETIC_ROOT} must not exist: the goldens assume no weight or runtime has a size"
    );
    let root = TempDir::new("identity-goldens");
    let root_text = root.path().display().to_string();
    all_cases(&root)
        .into_iter()
        .map(|(name, built)| {
            let command = built.unwrap_or_else(|error| panic!("{name}: {error}"));
            (name, neutral(command, &root_text))
        })
        .collect()
}

/// Runs `check` on every pinned command with its golden, after the two lists are known to line
/// up name for name.
fn check_each(check: impl Fn(&str, &LaunchCommand, &IdentityGolden)) {
    let commands = neutral_commands();
    assert_eq!(commands.len(), IDENTITY_GOLDENS.len());
    for ((name, command), (golden_name, golden)) in commands.iter().zip(IDENTITY_GOLDENS) {
        assert_eq!(name, golden_name);
        check(name, command, golden);
    }
}

#[test]
fn identity_goldens_cover_the_22_pinned_commands() {
    let golden_names: Vec<&str> = IDENTITY_GOLDENS.iter().map(|(name, _)| *name).collect();
    let pinned_names: Vec<&str> = EXPECTED.iter().map(|(name, _)| *name).collect();
    assert_eq!(golden_names, pinned_names);
    let commands = neutral_commands();
    let command_names: Vec<&str> = commands.iter().map(|(name, _)| *name).collect();
    assert_eq!(command_names, pinned_names);
    let count = |kind: BackendKind| {
        commands
            .iter()
            .filter(|(_, command)| command.backend == kind)
            .count()
    };
    assert_eq!(commands.len(), 22);
    assert_eq!(count(BackendKind::LlamaCpp), 6);
    assert_eq!(count(BackendKind::Vllm), 5);
    assert_eq!(count(BackendKind::NInfer), 4);
    assert_eq!(count(BackendKind::Strata), 3);
    assert_eq!(count(BackendKind::FreeToken), 2);
    assert_eq!(count(BackendKind::PolyStrata), 2);
}

#[test]
fn cache_identity_of_the_pinned_commands_is_unchanged() {
    check_each(|name, command, golden| {
        assert_eq!(
            plan_of(command).cache_identity(),
            golden.cache_identity,
            "{name}: cache identity"
        );
    });
}

#[test]
fn history_profile_of_the_pinned_commands_is_unchanged() {
    check_each(|name, command, golden| {
        let profile = from_launch(command, Path::new("/synthetic/artifact"), None);
        assert!(
            profile.id.len() == 32 && profile.id.chars().all(|c| c.is_ascii_hexdigit()),
            "{name}: the profile id is 32 hex digits, got {:?}",
            profile.id
        );
        assert_eq!(profile.id, golden.profile_id, "{name}: profile id");
        assert_eq!(profile.label, golden.profile_label, "{name}: profile label");
    });
}

#[test]
fn params_slots_and_offload_facts_of_the_pinned_commands_are_unchanged() {
    check_each(|name, command, golden| {
        assert_eq!(
            launch_params_json(&command.args).to_string(),
            golden.params,
            "{name}: params"
        );
        let slots = derive(command.backend, PINNED_CONTEXT, &command.args);
        let expected = ModelSlots {
            parallel_slots: golden.parallel_slots,
            slot_context: golden.slot_context,
        };
        assert_eq!(slots, expected, "{name}: slots");
        assert_eq!(
            offloads_weights(command.backend, &command.args),
            golden.offloads_weights,
            "{name}: offloads weights"
        );
    });
}

#[test]
fn adapter_script_digests_of_strata_and_polystrata_are_pinned() {
    check_each(|name, command, golden| {
        let digest_of_script = matches!(
            command.backend,
            BackendKind::Strata | BackendKind::PolyStrata
        )
        .then(|| {
            assert_eq!(command.args[0], "-c", "{name}: the script runs inline");
            digest(&[command.args[1].clone()])
        });
        assert_eq!(
            digest_of_script.as_deref(),
            golden.script_digest,
            "{name}: adapter script digest"
        );
    });
    let scripted = IDENTITY_GOLDENS
        .iter()
        .filter(|(_, golden)| golden.script_digest.is_some())
        .count();
    assert_eq!(scripted, 5, "three Strata and two PolyStrata commands");
}

/// T-029 changes the Strata adapter and no PolyStrata argument: the PolyStrata goldens are the
/// values taken before it, written out here so that re-pinning the table cannot move them.
#[test]
fn polystrata_goldens_are_unchanged_by_t029() {
    let before = [
        (
            "polystrata defaults",
            ("91eed64009d7dea0", "11373978678567c92d2e6b5ca75be925"),
        ),
        (
            "polystrata options at every level",
            ("8fd22cfa6650991b", "f76eb3f5215deb9b0a92c98f7fe07e4e"),
        ),
    ];
    for (name, (cache_identity, profile_id)) in before {
        let (_, golden) = IDENTITY_GOLDENS
            .iter()
            .find(|(golden_name, _)| *golden_name == name)
            .unwrap();
        assert_eq!(golden.cache_identity, cache_identity, "{name}");
        assert_eq!(golden.profile_id, profile_id, "{name}");
        assert_eq!(golden.script_digest, Some("3847a4f4eb1334fb"), "{name}");
    }
}
