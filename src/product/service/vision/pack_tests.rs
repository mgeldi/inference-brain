//! Images of a model that was just added and holds its picture reader inside its own file (a
//! Basalt pack): on where the pack has the reader's section, and no word where it has none.

use super::super::profile_edit_tests::Fixture;
use super::auto::Decision;
use super::{Reach, plan};
use crate::sync::LockExt;
use crate::testkit::TempDir;

/// The directory of a pack with the section `name`, and the few bytes the section names.
fn pack(name: &[u8]) -> Vec<u8> {
    const PLACE: usize = 65_536;
    let mut bytes = vec![0; PLACE];
    bytes[..8].copy_from_slice(b"BASALTMF");
    bytes[8..12].copy_from_slice(&2u32.to_le_bytes());
    bytes[12..16].copy_from_slice(&1u32.to_le_bytes());
    bytes[64..64 + name.len()].copy_from_slice(name);
    bytes[128..136].copy_from_slice(&65_536u64.to_le_bytes());
    bytes[136..144].copy_from_slice(&6u64.to_le_bytes());
    bytes.extend_from_slice(b"reader");
    bytes
}

/// What the setup decides for a pack of a model nobody has listed, and the catalog after it.
fn added(section: &[u8]) -> (Option<Decision>, String, Option<bool>) {
    let tmp = TempDir::new("pack-vision");
    tmp.write("models/Released-Tomorrow.basalt", pack(section));
    let fixture = Fixture::on(&format!(
        r#"schema = 2

[settings]
default_model = "new"
default_preset = "balanced"
default_port = 18081
model_dir = '{}'
prompt_cache = false

[backends.basalt]
kind = "basalt"
program = "bin/basalt"

[presets.balanced]
args = []

[[models]]
key = "new"
file = "Released-Tomorrow.basalt"
alias = "new"
purpose = "test"
context = 65536
quant = "NVFP4"
kv = "backend-default"
hint = "test"
backend = "basalt"
backend_kind = "basalt"
backend_runtime = "basalt"
"#,
        tmp.join("models").display()
    ));
    let job = fixture.job();
    let pin = fixture.service.inner.binding.lock_recover().clone();
    let decision = fixture.service.auto_vision(&pin, "new", Reach::Files, &job);
    let text = fixture.text();
    let root: toml::Table = text.parse().expect("the catalog parses");
    let can = plan::offer(&root["models"][0], &tmp.join("models"))
        .expect("an offer")
        .can;
    (decision, text, can)
}

#[test]
fn a_pack_with_a_reader_inside_reads_images_from_the_start() {
    let (decision, text, can) = added(b"vision/mmproj");
    assert_eq!(decision, Some(Decision::On));
    assert!(text.contains("--vision"), "{text}");
    assert_eq!(can, Some(true));
}

#[test]
fn a_text_only_pack_keeps_images_off() {
    let (decision, text, can) = added(b"tokenizer/vocab.json");
    assert_eq!(decision, None);
    assert!(!text.contains("--vision"), "{text}");
    assert_eq!(can, None);
}
