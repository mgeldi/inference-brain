//! Recognition for renamed native packs. File length and the published 4 KiB section header
//! locate the tier; registration still verifies the SHA-256 of every byte against its release pin.

use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::Path;

fn release_name(path: &Path) -> Option<&'static str> {
    if !path.extension()?.eq_ignore_ascii_case("strata") {
        return None;
    }
    let mut file = crate::platform::fs::open_regular_within(path, 28_078_309_376).ok()?;
    let (name, expected) = match file.metadata().ok()?.len() {
        11_489_329_152 => (
            "Qwen4-35B-A3B-Compact.strata",
            "0933a88519c6d790b16e7e8ea189d53e8925fbd4f12777ad899563806bc9c698",
        ),
        22_636_199_936 => (
            "Qwen4-35B-A3B-Balanced.strata",
            "7b2fba245f701537db5a82d49e7aaee3a35e971f374fd5ad4fa92059fb5a7bee",
        ),
        28_078_309_376 => (
            "Qwen4-35B-A3B-Ultra.strata",
            "e2cf0064333032754827f9779b20ba79cd7918c43d7876da3ada682d88e612c4",
        ),
        _ => return None,
    };
    let mut header = [0; 4096];
    file.read_exact(&mut header).ok()?;
    (hex::encode(Sha256::digest(header)) == expected).then_some(name)
}

pub(crate) const MTP_FILE: &str = "Qwen4-35B-A3B-MTP.strata";

/// The tier a pack belongs to (`Compact`, `Balanced` or `Ultra`): its released name, or the
/// header of a renamed file that carries a released tier's bytes.
pub(crate) fn build_of(path: &Path) -> Option<&'static str> {
    let name = if main_pack(path) {
        path.file_name()?.to_str()?
    } else {
        release_name(path)?
    };
    match name {
        "Qwen4-35B-A3B-Compact.strata" => Some("Compact"),
        "Qwen4-35B-A3B-Balanced.strata" => Some("Balanced"),
        "Qwen4-35B-A3B-Ultra.strata" => Some("Ultra"),
        _ => None,
    }
}

pub(crate) fn local_pack(path: &Path) -> bool {
    main_pack(path) || release_name(path).is_some()
}

pub(crate) fn local_pin(path: &Path) -> Option<(u64, &'static str)> {
    pin(path).or_else(|| pin(Path::new(release_name(path)?)))
}

pub(crate) fn main_pack(path: &Path) -> bool {
    matches!(
        path.file_name().and_then(|name| name.to_str()),
        Some(
            "Qwen4-35B-A3B-Compact.strata"
                | "Qwen4-35B-A3B-Balanced.strata"
                | "Qwen4-35B-A3B-Ultra.strata"
        )
    )
}

pub(crate) fn pin(path: &Path) -> Option<(u64, &'static str)> {
    match path.file_name()?.to_str()? {
        "Qwen4-35B-A3B-Compact.strata" => Some((
            11_489_329_152,
            "57bd0ebba1813cbbc0677803fe63ea35a09bb6131273da765a8a2dde979a4829",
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

    /// The tier a conversion is made for comes from the file itself: its released name, or the
    /// length and header of a renamed one. Nothing else names a tier.
    #[test]
    fn a_released_name_names_its_tier_and_another_file_names_none() {
        let dir = TempDir::new("strata-qwen4-build");
        for (name, build) in [
            ("Qwen4-35B-A3B-Compact.strata", "Compact"),
            ("Qwen4-35B-A3B-Balanced.strata", "Balanced"),
            ("Qwen4-35B-A3B-Ultra.strata", "Ultra"),
        ] {
            assert_eq!(build_of(&dir.join(name)), Some(build), "{name}");
        }
        assert_eq!(build_of(&dir.write("renamed.strata", b"short")), None);
        assert_eq!(build_of(&dir.write("notes.txt", b"not a pack")), None);
        assert_eq!(build_of(&dir.join("Qwen4-35B-A3B-MTP.strata")), None);
    }
}
