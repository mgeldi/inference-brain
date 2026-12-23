//! Which files are native Qwen4 packs of Strata, and the tier each belongs to.
//!
//! A pack is one of the tiers Compact, Balanced and Ultra, in the released layout (`v2`) or the
//! newer `v3`. An edited pack (an abliterated one) has the layout and the length of the tier it was
//! made from and other weights, so the tier is what decides whether the engine runs a file:
//! its name (`Qwen4-35B-A3B-Balanced-v3-abliterated.strata`), or for a renamed file its length and
//! the header every `.strata` file starts with. The released files also have a pinned digest, which
//! registration checks ([`pin`]).

use std::io::Read;
use std::path::Path;

/// What every `.strata` file starts with.
const MAGIC: &[u8; 8] = b"STRATA\0\x01";
const PREFIX: &str = "Qwen4-35B-A3B-";

/// The tiers by the length of their packs, with the name each is released under.
const TIERS: [(u64, &str, &str); 5] = [
    (11_489_329_152, "Compact", "Qwen4-35B-A3B-Compact.strata"),
    (15_262_613_504, "Compact", "Qwen4-35B-A3B-Compact-v3.strata"),
    (22_636_199_936, "Balanced", "Qwen4-35B-A3B-Balanced.strata"),
    (
        24_869_666_816,
        "Balanced",
        "Qwen4-35B-A3B-Balanced-v3.strata",
    ),
    (28_078_309_376, "Ultra", "Qwen4-35B-A3B-Ultra.strata"),
];

pub(crate) const MTP_FILE: &str = "Qwen4-35B-A3B-MTP.strata";

fn file_name(path: &Path) -> Option<&str> {
    path.file_name()?.to_str()
}

/// The tier a pack's name states: the word after the model's, alone or before a `-`.
fn named_tier(path: &Path) -> Option<&'static str> {
    let rest = file_name(path)?
        .strip_prefix(PREFIX)?
        .strip_suffix(".strata")?;
    let word = rest.split('-').next()?;
    ["Compact", "Balanced", "Ultra"]
        .into_iter()
        .find(|tier| *tier == word)
}

/// The tier of a renamed pack, from its length and its header.
fn measured_tier(path: &Path) -> Option<&'static str> {
    if !path.extension()?.eq_ignore_ascii_case("strata") {
        return None;
    }
    let mut file = crate::platform::fs::open_regular_within(path, 28_078_309_376).ok()?;
    let length = file.metadata().ok()?.len();
    let (_, tier, _) = TIERS.iter().find(|(bytes, ..)| *bytes == length)?;
    let mut header = [0; 8];
    file.read_exact(&mut header).ok()?;
    (&header == MAGIC).then_some(*tier)
}

/// The tier a pack belongs to (`Compact`, `Balanced` or `Ultra`).
pub(crate) fn build_of(path: &Path) -> Option<&'static str> {
    named_tier(path).or_else(|| measured_tier(path))
}

pub(crate) fn local_pack(path: &Path) -> bool {
    build_of(path).is_some()
}

/// Whether a path names a pack, judged by the name alone (a file of a repository).
pub(crate) fn main_pack(path: &Path) -> bool {
    named_tier(path).is_some()
}

/// Whether the pack has the plain released name of its tier, whose conversion lies beside it.
pub(crate) fn released_name(path: &Path) -> bool {
    file_name(path).is_some_and(|name| {
        ["Compact", "Balanced", "Ultra"]
            .iter()
            .any(|tier| name == format!("{PREFIX}{tier}.strata"))
    })
}

/// Whether the file on the disk is as long as a pack of its tier is and starts like one: all that
/// can be asked of an edited pack, whose digest nobody pinned.
pub(crate) fn whole_pack(path: &Path) -> bool {
    measured_tier(path).is_some_and(|tier| build_of(path) == Some(tier))
}

pub(crate) fn pin(path: &Path) -> Option<(u64, &'static str)> {
    match path.file_name()?.to_str()? {
        "Qwen4-35B-A3B-Compact.strata" => Some((
            11_489_329_152,
            "57bd0ebba1813cbbc0677803fe63ea35a09bb6131273da765a8a2dde979a4829",
        )),
        "Qwen4-35B-A3B-Compact-v3.strata" => Some((
            15_262_613_504,
            "8719b8a8062958b26345759020c6f72317ef1a1acd83df2387ca032cf226cbf7",
        )),
        "Qwen4-35B-A3B-Balanced-v3.strata" => Some((
            24_869_666_816,
            "ee776ee9d5603d0c61d8242e536235c908ba99a582a9f1a7527a0044216a8044",
        )),
        "Qwen4-35B-A3B-Balanced.strata" => Some((
            22_636_199_936,
            "8f2ee55fe78b42653909e2d21caa8a120e7e9cf055b4af30506b2beca1340be7",
        )),
        "Qwen4-35B-A3B-Ultra.strata" => Some((
            28_078_309_376,
            "63c6473c4e561457590e9b209ad6b0366011a60fdec12f6d74781e2bb2205438",
        )),
        MTP_FILE => Some((
            375_226_368,
            "a88c15d27b271bb379ff03755c49bea761d5c17ec55ddb0b3ef36e1a3eebcbc2",
        )),
        "Qwen4-35B-A3B-PLE-Q8_0.gguf" => Some((
            21_760_423_792,
            "d40e5a44c5859d1a9c215c219feb1108d212898f8f3b74565703e3147d7bbf56",
        )),
        "Qwen4-35B-A3B-PLE-Q4.gguf" => Some((
            11_520_226_288,
            "2d98fe1c307fa80497dfc5e10ac47afddee0154a210f420431fe51831cda2c60",
        )),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::TempDir;

    /// The tier a conversion is made for comes from the file itself; nothing else names one.
    #[test]
    fn every_edition_names_its_tier_and_another_file_names_none() {
        let dir = TempDir::new("strata-qwen4-build");
        for (name, build, plain) in [
            ("Qwen4-35B-A3B-Compact.strata", "Compact", true),
            ("Qwen4-35B-A3B-Compact-v3.strata", "Compact", false),
            ("Qwen4-35B-A3B-Balanced.strata", "Balanced", true),
            (
                "Qwen4-35B-A3B-Balanced-v3-abliterated.strata",
                "Balanced",
                false,
            ),
            ("Qwen4-35B-A3B-Ultra-abliterated.strata", "Ultra", false),
        ] {
            let path = dir.join(name);
            assert_eq!(build_of(&path), Some(build), "{name}");
            assert_eq!(released_name(&path), plain, "{name}");
            assert!(!whole_pack(&path), "{name} is not there");
        }
        for name in [
            "Qwen4-35B-A3B-MTP.strata",
            "Qwen4-35B-A3B-Vision.strata",
            "Qwen4-35B-A3B-Compacted.strata",
            "Qwen4-35B-A3B-Compact.gguf",
        ] {
            assert_eq!(build_of(&dir.join(name)), None, "{name}");
        }
        assert_eq!(build_of(&dir.write("renamed.strata", b"short")), None);
    }

    /// Every released pack has a pin, and the pin has the length of its tier.
    #[test]
    fn the_released_packs_are_pinned_at_the_length_of_their_tier() {
        for (bytes, tier, name) in TIERS {
            assert_eq!(pin(Path::new(name)).map(|(size, _)| size), Some(bytes));
            assert_eq!(build_of(Path::new(name)), Some(tier));
        }
    }

    /// A renamed pack is known by its length and header (a sparse file, so no gigabytes).
    #[cfg(unix)]
    #[test]
    fn a_renamed_pack_is_known_by_its_length_and_header() {
        use std::io::Write;
        let dir = TempDir::new("strata-qwen4-renamed");
        let path = dir.join("mine.strata");
        let mut file = std::fs::File::create(&path).unwrap();
        file.write_all(MAGIC).unwrap();
        file.set_len(24_869_666_816).unwrap();
        assert_eq!(build_of(&path), Some("Balanced"));
        assert!(whole_pack(&path));
    }
}
