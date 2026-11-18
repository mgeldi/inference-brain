//! What the build ships: the curated candidates (`pairs/candidates.toml`, embedded as text, parsed
//! and validated once) and the measurements that go with them (`MEASURED`, the tuning recipes of
//! `pairs/measured/`: five on llama.cpp b11960 CUDA 13.4, three on Strata 0.1.57 cuda13, one on 0.1.59,
//! one Edge0 on Linux (Edge0 0.2.0) and the two Basalt packs (Basalt 0.4.1, Linux), all on one 32 GB
//! card).
//!
//! The shipped list is authoritative: a machine's own candidates (`library`) may add to it and never
//! replace an entry. A list that failed to parse would be a defect of the build, not of the machine,
//! so `candidates` answers an empty list and the recommendation says `no_candidates`; a test loads
//! the file and fails on it first.

use super::check;
use super::offer::Offer;
use std::sync::OnceLock;

/// The file the curated candidates are read from, by the name a refusal calls it.
pub(crate) const FILE: &str = "pairs/candidates.toml";

/// The curated candidates, as text.
pub(crate) const CANDIDATES: &str = include_str!("../../../pairs/candidates.toml");

/// The measured tuning recipes of `pairs/measured/*.toml`, as text. `shipped_tests` fails when this
/// list is not the files of the directory, in file-name order.
pub(crate) const MEASURED: [&str; 12] = [
    include_str!("../../../pairs/measured/edge0-145b-q3k-rtx5090-edge0-0.2.0-cuda13.toml"),
    include_str!("../../../pairs/measured/gpt-oss-20b-rtx5090-llama-b11960-cuda13.4.toml"),
    include_str!("../../../pairs/measured/qwen3-14b-rtx5090-llama-b11960-cuda13.4.toml"),
    include_str!(
        "../../../pairs/measured/qwen3-30b-a3b-instruct-2507-rtx5090-llama-b11960-cuda13.4.toml"
    ),
    include_str!("../../../pairs/measured/qwen3-4b-rtx5090-llama-b11960-cuda13.4.toml"),
    include_str!("../../../pairs/measured/qwen3-8b-rtx5090-llama-b11960-cuda13.4.toml"),
    include_str!("../../../pairs/measured/qwen38-27b-basalt-rtx5090-basalt-0.4.1-cuda13.toml"),
    include_str!(
        "../../../pairs/measured/qwen38-flash-next-basalt-rtx5090-basalt-0.4.1-cuda13.toml"
    ),
    include_str!(
        "../../../pairs/measured/strata-swift-1-5-iq3-s-rtx5090-strata-0.1.57-cuda13.toml"
    ),
    include_str!(
        "../../../pairs/measured/strata-swift-1-5-iq3-s-rtx5090-strata-0.1.59-cuda13.toml"
    ),
    include_str!(
        "../../../pairs/measured/strata-swift-1-5-iq3-xxs-rtx5090-strata-0.1.57-cuda13.toml"
    ),
    include_str!(
        "../../../pairs/measured/strata-unsloth-ud-iq4-xs-rtx5090-strata-0.1.57-cuda13.toml"
    ),
];

/// The curated candidates, in file order.
pub(crate) fn candidates() -> &'static [Offer] {
    static LIST: OnceLock<Vec<Offer>> = OnceLock::new();
    LIST.get_or_init(|| check::parse(FILE, CANDIDATES).unwrap_or_default())
}
