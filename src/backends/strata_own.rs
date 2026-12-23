//! How Strata runs a model file a person brought (not a pair of the library): the form of its row,
//! decided from the file's own header by Strata upstream's model table (`setup.py` of the pinned
//! runtime: `FAMILIES`, `MODELS`, `OWN_PATH_FAMILIES`, `install_own_path`), here and not at the
//! places a model is added.
//!
//! - **Pack path** (`general.architecture = qwen4exp`: Qwen3.8 Flash Next and its fine-tunes, Swift
//!   1.5, the Coder, Unsloth's and Gyro's files): the engine starts from a pack folder that
//!   `tools/iq_pack.py --gguf <first shard> --out <work>/pack` writes in seconds (the experts stay in
//!   the GGUF, read at start). Files that are not ISTA-DASLab's GSQ-RCO builds keep some small
//!   projections as quantized tensors the engine reads as BF16, so upstream packs them with
//!   `--compat-bf16`, which imports llama.cpp's gguf-py; a GSQ-RCO file has nothing to convert. A
//!   file of 256 experts is the Coder's release, whose expert profile is its own.
//! - **Own path** (`qwen35moe`, Qwen3.6-35B-A3B): upstream starts the GGUF itself with `--native
//!   <file> --mtp 2`, no pack and no expert profile. The launch of this adapter is built on a pack,
//!   so the path is refused with its reason (llama.cpp runs the file as it is).
//! - Every other architecture (a dense Qwen3.8 27B among them): the engine runs no such model
//!   (`strata --families` names `qwen4exp` and `qwen35moe`), refused with the architecture it found.
//!
//! The memory placement is upstream's low-RAM rule (`low_ram_needed`, `low_ram_gpu_gb`,
//! `low_ram_resident`): every expert in RAM when RAM holds them with 10 GB beside; else the experts
//! the card's cache does not hold copied into RAM (`--resident-experts`) when they fit there, else
//! read through the file cache (`--mmap-experts`).

use crate::model_file::gguf::GgufFacts;
use std::path::Path;

/// The architecture of the pack path's files.
pub(crate) const PACK_ARCHITECTURE: &str = "qwen4exp";
/// The architecture of Qwen3.6-35B-A3B, which upstream runs on its own path.
pub(crate) const OWN_PATH_ARCHITECTURE: &str = "qwen35moe";
/// The tool that writes the pack, below the runtime's directory.
pub(crate) const PACK_TOOL: &str = "tools/iq_pack.py";
/// The Coder's release keeps 256 of the 512 experts.
const CODER_EXPERTS: u64 = 256;
/// RAM upstream keeps beside the experts (`LOW_RAM_HEADROOM_GB`).
const HEADROOM_GB: f64 = 10.0;
/// What the card holds beside its expert cache at 32K of context (`low_ram_gpu_gb`).
const CARD_BESIDE_GB: f64 = 5.0;
/// The int8 cache of one context token over the 13 attending layers (`KV_CELL_BYTES`, 13 layers).
const KV_TOKEN_BYTES: f64 = 13.0 * 1056.0;

/// How Strata runs a file, or why it does not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OwnForm {
    /// A native Inkling component and its o200k tokenizer.
    Inkling,
    /// Muse Glimmer, which its own engine reads as it is (`strata_glimmer`).
    Muse,
    /// A pack is prepared from the file.
    Pack(PackForm),
    /// The engine does not run the file through this adapter.
    Refused(OwnRefusal),
}

/// What the pack of a file needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct PackForm {
    /// `iq_pack.py --compat-bf16`, with llama.cpp's gguf-py.
    pub(crate) compat_bf16: bool,
    /// The Coder's expert profile (`--expert-profile-kind coder`).
    pub(crate) coder: bool,
}

/// Why Strata does not run a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum OwnRefusal {
    /// Qwen3.6-35B-A3B: upstream's own path, which this adapter does not build.
    OwnPath,
    /// A Qwen4 GGUF needs the dedicated q4_lite geometry.
    Qwen4,
    /// An architecture the engine does not run.
    Architecture,
}

impl OwnRefusal {
    /// The stable word the window words the refusal by.
    pub(crate) fn code(self) -> &'static str {
        match self {
            Self::OwnPath => "own_path",
            Self::Qwen4 => "qwen4_gguf",
            Self::Architecture => "architecture",
        }
    }
}

/// The form of the model whose first file is `file`, from its header `facts`.
pub(crate) fn own_form(file: &Path, facts: &GgufFacts) -> OwnForm {
    match facts.architecture.as_deref() {
        Some("inkling2_loop") if super::strata_inkling::pin(file).is_some() => OwnForm::Inkling,
        Some(super::strata_glimmer::ARCHITECTURE) => OwnForm::Muse,
        Some(PACK_ARCHITECTURE) if qwen4_gguf(file, facts) => OwnForm::Refused(OwnRefusal::Qwen4),
        Some(PACK_ARCHITECTURE) => OwnForm::Pack(PackForm {
            compat_bf16: !gsq_rco(file),
            coder: facts.expert_count == Some(CODER_EXPERTS),
        }),
        Some(OWN_PATH_ARCHITECTURE) => OwnForm::Refused(OwnRefusal::OwnPath),
        _ => OwnForm::Refused(OwnRefusal::Architecture),
    }
}

/// Qwen4's trunk and optional in-file MTP layer share the qwen4exp architecture name with Flash Next.
fn qwen4_gguf(file: &Path, facts: &GgufFacts) -> bool {
    (facts.embedding_length == Some(2_048) && matches!(facts.block_count, Some(40 | 41)))
        || file
            .file_name()
            .and_then(|name| name.to_str())
            .into_iter()
            .chain(facts.name.as_deref())
            .any(|name| {
                name.to_ascii_lowercase()
                    .replace([' ', '_'], "-")
                    .contains("qwen4-35b-a3b")
            })
}

/// Whether the file is one of ISTA-DASLab's GSQ-RCO builds (Qwen3.8 Flash Next, Swift 1.5, the
/// Coder), which upstream packs without `--compat-bf16`: their names say so.
fn gsq_rco(file: &Path) -> bool {
    file.file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.to_ascii_uppercase().contains("GSQ-RCO"))
}

/// The arguments of the pack tool for the model's first file `model` and the pack folder `pack`.
pub(crate) fn pack_args(form: PackForm, model: &str, pack: &str) -> Vec<String> {
    let mut args = vec![
        "--gguf".to_owned(),
        model.to_owned(),
        "--out".to_owned(),
        pack.to_owned(),
    ];
    if form.compat_bf16 {
        args.push("--compat-bf16".to_owned());
    }
    args
}

/// The arguments of the row: the pack, upstream's start settings without draft layers (the file has
/// none of its own; prompt-lookup drafts of up to 4 tokens), the card's reserve, the expert
/// placement and the Coder's profile.
pub(crate) fn row_args(
    form: PackForm,
    pack: &str,
    reserve_mib: Option<u64>,
    hold: Option<&'static str>,
) -> Vec<String> {
    let mut args = [
        "--pack",
        pack,
        "--expert-cache",
        "auto",
        "--prefill",
        "auto",
        "--spec",
        "4",
        "--kv",
        "int8",
    ]
    .map(str::to_owned)
    .to_vec();
    if let Some(reserve) = reserve_mib {
        args.extend(["--vram-reserve-mib".to_owned(), reserve.to_string()]);
    }
    args.extend(hold.map(str::to_owned));
    if form.coder {
        args.extend(["--expert-profile-kind".to_owned(), "coder".to_owned()]);
    }
    args
}

/// The placement flag of a model whose experts take `expert_bytes`, on a PC of `ram_mib` of RAM
/// and a card of `card_mib`, at `context` tokens: `None` when RAM holds every expert, else
/// `--resident-experts` or `--mmap-experts` (upstream's low-RAM rule, its units: the experts in
/// GB, the memory in GiB). A PC whose memory is unknown keeps upstream's default (every expert in
/// RAM): the fit of the launch judges it.
pub(crate) fn expert_hold(
    expert_bytes: u64,
    ram_mib: Option<u64>,
    card_mib: Option<u64>,
    context: u32,
) -> Option<&'static str> {
    let ram = gib(ram_mib?);
    let arena = expert_bytes as f64 / 1e9;
    if ram >= arena + HEADROOM_GB {
        return None;
    }
    let longer = f64::from(context.saturating_sub(32_768)) * KV_TOKEN_BYTES / 1e9;
    let card = card_mib.map_or(0.0, gib);
    let on_card = (card - CARD_BESIDE_GB - longer).clamp(0.0, arena);
    Some(if ram >= arena - on_card + HEADROOM_GB {
        "--resident-experts"
    } else {
        "--mmap-experts"
    })
}

fn gib(mib: u64) -> f64 {
    mib as f64 / 1024.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts(architecture: &str, experts: u64) -> GgufFacts {
        GgufFacts {
            architecture: Some(architecture.into()),
            expert_count: Some(experts),
            ..GgufFacts::default()
        }
    }

    #[test]
    fn flash_next_files_are_packed_and_only_other_builds_convert() {
        let ista = Path::new("Qwen3.8-Flash-Next-GSQ-RCO-Q2_0-00001-of-00002.gguf");
        assert_eq!(
            own_form(ista, &facts("qwen4exp", 512)),
            OwnForm::Pack(PackForm {
                compat_bf16: false,
                coder: false
            })
        );
        let unsloth = Path::new("UD-IQ4_XS/Qwen3.8-Flash-Next-UD-IQ4_XS-00001-of-00004.gguf");
        assert_eq!(
            own_form(unsloth, &facts("qwen4exp", 512)),
            OwnForm::Pack(PackForm {
                compat_bf16: true,
                coder: false
            })
        );
        let coder = Path::new("Qwen3.8-Flash-Next-GSQ-RCO-IQ1_M-00001-of-00002.gguf");
        assert_eq!(
            own_form(coder, &facts("qwen4exp", 256)),
            OwnForm::Pack(PackForm {
                compat_bf16: false,
                coder: true
            })
        );
    }

    #[test]
    fn qwen4_lite_gguf_never_selects_the_coder_pack_tool() {
        let shape = GgufFacts {
            embedding_length: Some(2048),
            block_count: Some(41),
            ..facts("qwen4exp", 256)
        };
        let expected = OwnForm::Refused(OwnRefusal::Qwen4);
        assert_eq!(own_form(Path::new("renamed.gguf"), &shape), expected);
        assert_eq!(
            own_form(
                Path::new("Qwen4-35B-A3B-Q4_K_M.gguf"),
                &facts("qwen4exp", 256)
            ),
            expected
        );
    }

    #[test]
    fn qwen36_and_other_architectures_are_refused_with_their_reason() {
        let file = Path::new("Qwen3.6-35B-A3B-UD-Q4_K_XL.gguf");
        assert_eq!(
            own_form(file, &facts("qwen35moe", 256)),
            OwnForm::Refused(OwnRefusal::OwnPath)
        );
        let dense = GgufFacts {
            architecture: Some("qwen35".into()),
            ..GgufFacts::default()
        };
        assert_eq!(
            own_form(Path::new("Qwen3.8-27B-Q4_K_M.gguf"), &dense),
            OwnForm::Refused(OwnRefusal::Architecture)
        );
        assert_eq!(
            own_form(Path::new("x.gguf"), &GgufFacts::default()),
            OwnForm::Refused(OwnRefusal::Architecture)
        );
    }

    #[test]
    fn the_pack_tool_and_the_row_carry_what_the_form_needs() {
        let form = PackForm {
            compat_bf16: true,
            coder: true,
        };
        assert_eq!(
            pack_args(form, "m.gguf", "w/pack"),
            ["--gguf", "m.gguf", "--out", "w/pack", "--compat-bf16"]
        );
        let row = row_args(form, "w/pack", Some(2037), Some("--resident-experts"));
        assert_eq!(&row[..2], ["--pack", "w/pack"]);
        assert!(row.windows(2).any(|p| p == ["--vram-reserve-mib", "2037"]));
        assert!(row.contains(&"--resident-experts".to_owned()));
        assert!(
            row.windows(2)
                .any(|p| p == ["--expert-profile-kind", "coder"])
        );
    }

    #[test]
    fn the_placement_follows_upstreams_low_ram_rule() {
        // ISTA's Q2_0: 34.0 GB of experts.
        let q2 = 34_000_000_000;
        // A 24 GB card with 47.6 GiB: RAM holds every expert with 10 GB beside.
        assert_eq!(expert_hold(q2, Some(48_742), Some(24_564), 32_768), None);
        // IQ3_S (50.3 GB) on the same PC: the experts the card does not hold fit RAM.
        let iq3s = 50_300_000_000;
        assert_eq!(
            expert_hold(iq3s, Some(48_742), Some(24_564), 32_768),
            Some("--resident-experts")
        );
        // 32 GiB of RAM and a 12 GB card: read through the file cache.
        assert_eq!(
            expert_hold(iq3s, Some(32_768), Some(12_288), 32_768),
            Some("--mmap-experts")
        );
        // An unknown PC keeps every expert in RAM.
        assert_eq!(expert_hold(iq3s, None, Some(24_564), 32_768), None);
    }
}
