//! The candidates and measurements the build ships: the embedded file loads and validates, holds
//! the curated model and engine pairs — the llama.cpp list,
//! the Strata and Edge0 entries and the four Basalt packs — and each of them is what one button
//! needs.

use super::check;
use super::shipped::{CANDIDATES, FILE, MEASURED, candidates};
use crate::backend_kind::BackendKind;
use crate::launch::kv_shape::{Basis, KvShape};
use crate::product::recipes::tuning::{self, RecipeStatus};
use std::collections::BTreeSet;
use std::path::Path;

const IDS: [&str; 34] = [
    "qwen3-0.6b",
    "qwen3-1.7b",
    "qwen3-4b",
    "qwen3-4b-vllm",
    "qwen3-4b-freetoken",
    "qwen3-8b",
    "qwen3-14b",
    "qwen3-32b",
    "qwen3-30b-a3b-instruct-2507",
    "qwen3-coder-30b-a3b",
    "gpt-oss-20b",
    "gpt-oss-120b",
    "mistral-small-3.2-24b",
    "qwen3.5-4b",
    "qwen3.5-2b",
    "qwen3.5-9b",
    "qwen3.6-35b-a3b",
    "qwen3.6-35b-a3b-iq4-xs",
    "qwen4-35b-a3b-q4-k-m",
    "qwen4-35b-a3b-q8-0",
    "strata-swift-1-5-iq3-s",
    "strata-swift-1-5-iq3-xxs",
    "strata-swift-1-5-iq2-xs",
    "strata-unsloth-ud-iq4-xs",
    "edge0-145b-q3k",
    "qwen38-27b-basalt",
    "qwen38-flash-next-basalt",
    "qwen4-35b-a3b-basalt",
    "qwen4-strata-compact",
    "qwen4-strata-balanced",
    "qwen4-strata-ultra",
    "mistral-5-nano-basalt",
    "mistral-5-nano-mxfp4",
    "mistral-5-nano-q2-k",
];

#[test]
fn the_embedded_file_parses_and_validates() {
    let parsed = check::parse(FILE, CANDIDATES).expect("the shipped candidates are valid");
    assert_eq!(parsed.len(), IDS.len());
    // `candidates` answers the same list: an empty answer would be a build that failed to parse.
    assert_eq!(candidates(), parsed.as_slice());
}

#[test]
fn it_holds_the_candidates_in_order_with_one_per_model_and_engine() {
    let ids = candidates()
        .iter()
        .map(|offer| offer.id.as_str())
        .collect::<Vec<_>>();
    assert_eq!(ids, IDS);
    let models = candidates()
        .iter()
        .map(|offer| {
            (
                offer.repo.as_str(),
                offer.file.as_str(),
                offer.backend.as_str(),
            )
        })
        .collect::<BTreeSet<_>>();
    assert_eq!(models.len(), IDS.len());
    // One model folder is offered for each engine that reads it: a digest belongs to one file on one
    // engine.
    let digests = candidates()
        .iter()
        .filter_map(|offer| Some((offer.sha256.as_deref()?, offer.backend.as_str())))
        .collect::<BTreeSet<_>>();
    assert_eq!(digests.len(), IDS.len());
}

#[test]
fn every_candidate_is_ungated_with_its_context_and_hub_licence() {
    for offer in candidates() {
        // The Strata candidates' Hub licence field says "other"; a Swift summary names both licences.
        let strata = offer.backend == BackendKind::Strata;
        let swift = offer.id.starts_with("strata-swift-");
        let edge0 = offer.backend == BackendKind::Edge0;
        let basalt = offer.backend == BackendKind::Basalt;
        let mistral = offer.id.starts_with("mistral-5-nano-");
        let (backend, licence) = if offer.is_strata_pack() {
            (BackendKind::Strata, "apache-2.0")
        } else if strata {
            (BackendKind::Strata, "other")
        } else if edge0 {
            // The Edge0 Community Model License beside the Qwen licence of the base model.
            (BackendKind::Edge0, "other")
        } else if basalt {
            // A Basalt pack carries its makers' own terms; its summary names the checkpoint the
            // pack was built from, and the 27B's Apache-2.0 checkpoint with it. The Qwen4 pack
            // records the Apache License 2.0 of the checkpoint it was built from.
            if offer.id == "qwen4-35b-a3b-basalt" {
                (BackendKind::Basalt, "apache-2.0")
            } else {
                (BackendKind::Basalt, "other")
            }
        } else if offer.is_folder() {
            // A model folder runs on the engine that reads that layout.
            (offer.backend, "apache-2.0")
        } else if mistral {
            // Mistral 5 Nano Preview's Hub licence is the makers' own terms.
            (BackendKind::LlamaCpp, "other")
        } else {
            (BackendKind::LlamaCpp, "apache-2.0")
        };
        assert_eq!(offer.backend, backend, "{}", offer.id);
        assert_eq!(offer.licence, licence, "{}", offer.id);
        let says = |text: &str| offer.summary.contains(text) && offer.summary_de.contains(text);
        assert!(!swift || says("Swift Open License 1.0") && says("Qwen Community License"));
        assert!(
            !edge0 || says("Edge0 Community Model License 1.0") && says("Qwen Community License")
        );
        assert!(!basalt || says("NVFP4") || says("MXFP4"));
        assert!(
            !mistral || says("Mistral 5 Ecosystem Open-Weight License"),
            "{}",
            offer.id
        );
        assert!(offer.id != "qwen38-27b-basalt" || says("Apache-2.0"));
        assert!(offer.id != "qwen38-flash-next-basalt" || says("NVIDIA"));
        assert!(offer.id != "qwen4-35b-a3b-basalt" || says("Apache-2.0"));
        // Edge0 offers 128K, measured on a 32 GB card at no cost in speed. The long-context families
        // offer what agent programs ask for; every other candidate 32K.
        let long = ["qwen4-35b-a3b-", "mistral-5-nano-"]
            .iter()
            .any(|family| offer.id.starts_with(family))
            && offer.id != "mistral-5-nano-q2-k";
        let context = if edge0 || offer.is_strata_pack() {
            131_072
        } else if long {
            65_536
        } else {
            32_768
        };
        assert_eq!(offer.context, context, "{}", offer.id);
        assert!(offer.min_context <= offer.context, "{}", offer.id);
        assert!(!offer.summary.is_empty() && !offer.summary_de.is_empty());
    }
}

#[test]
fn every_header_sizes_the_cache_of_its_model_and_every_candidate_is_one_button() {
    for offer in candidates() {
        if offer.is_own_pack() {
            // A Basalt pack states no head shapes the product reads, so no launch is sized from
            // its header: it ships the hub's facts of its one file and the measured floor its
            // `needs` answers with (the `basalt_pair_tests` tests hold the figures).
            assert!(offer.shape().is_none(), "{}", offer.id);
            assert!(offer.kv().is_none(), "{}", offer.id);
            assert!(offer.floor.is_some(), "{}", offer.id);
            assert!(offer.has_download_facts(), "{}", offer.id);
            continue;
        }
        let shape = offer.shape().expect("the header states a shape");
        assert_eq!(shape.basis, Basis::Model, "{}", offer.id);
        assert!(offer.kv().is_some(), "{}", offer.id);
        assert!(offer.has_download_facts(), "{}", offer.id);
        // All the files: a split model's first shard may hold only its metadata (Unsloth's does).
        let (size, dense) = (
            offer.total_bytes().expect("a size"),
            offer.header.dense_bytes,
        );
        assert!(dense.expect("dense bytes") <= size, "{}", offer.id);
    }
}

#[test]
fn the_mixture_of_experts_models_state_their_experts() {
    let with_experts = candidates()
        .iter()
        .filter(|offer| offer.experts().is_some())
        .map(|offer| offer.id.as_str())
        .collect::<Vec<_>>();
    assert_eq!(
        with_experts,
        [
            "qwen3-30b-a3b-instruct-2507",
            "qwen3-coder-30b-a3b",
            "gpt-oss-20b",
            "gpt-oss-120b",
            "qwen3.6-35b-a3b",
            "qwen3.6-35b-a3b-iq4-xs",
            "qwen4-35b-a3b-q4-k-m",
            "qwen4-35b-a3b-q8-0",
            "strata-swift-1-5-iq3-s",
            "strata-swift-1-5-iq3-xxs",
            "strata-swift-1-5-iq2-xs",
            "strata-unsloth-ud-iq4-xs",
            "edge0-145b-q3k",
            "mistral-5-nano-mxfp4",
            "mistral-5-nano-q2-k"
        ]
    );
}

#[test]
fn every_shipped_measurement_parses_as_a_measured_tuning_recipe() {
    // The ids of the twelve shipped measurements, in file-name order, as `MEASURED` lists them.
    const RECIPE_IDS: [&str; 12] = [
        "measured-edge0-145b-q3k-rtx5090-edge0-0.2.0",
        "measured-gpt-oss-20b-rtx5090-b11960",
        "measured-qwen3-14b-rtx5090-b11960",
        "measured-qwen3-30b-a3b-instruct-2507-rtx5090-b11960",
        "measured-qwen3-4b-rtx5090-b11960",
        "measured-qwen3-8b-rtx5090-b11960",
        "measured-qwen38-27b-basalt-rtx5090-basalt-0.4.1",
        "measured-qwen38-flash-next-basalt-rtx5090-basalt-0.4.1",
        "measured-strata-swift-1-5-iq3-s-rtx5090-strata-0.1.57",
        "measured-strata-swift-1-5-iq3-s-rtx5090-strata-0.1.59",
        "measured-strata-swift-1-5-iq3-xxs-rtx5090-strata-0.1.57",
        "measured-strata-unsloth-ud-iq4-xs-rtx5090-strata-0.1.57",
    ];
    // The same loader the engine ranking reads `<data root>/recipes` with.
    let recipes = MEASURED
        .iter()
        .map(|text| tuning::parse(text).expect("a shipped measurement parses as a tuning recipe"))
        .collect::<Vec<_>>();
    assert_eq!(recipes.len(), RECIPE_IDS.len());
    let ids = recipes
        .iter()
        .map(|recipe| recipe.id.as_str())
        .collect::<Vec<_>>();
    assert_eq!(ids, RECIPE_IDS);
    for recipe in &recipes {
        assert_eq!(recipe.status, RecipeStatus::Measured, "{}", recipe.id);
        assert!(recipe.throughput.is_some(), "{}", recipe.id);
        assert!(recipe.model.size_bytes.is_some(), "{}", recipe.id);
    }
}

#[test]
fn the_shipped_measurements_are_the_files_of_the_directory() {
    let directory = Path::new(env!("CARGO_MANIFEST_DIR")).join("pairs/measured");
    if directory.is_dir() {
        let mut files = std::fs::read_dir(&directory)
            .expect("read pairs/measured")
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .filter(|path| path.extension().is_some_and(|ext| ext == "toml"))
            .collect::<Vec<_>>();
        files.sort();
        let texts = files
            .iter()
            .map(|path| std::fs::read_to_string(path).expect("read a measured recipe"))
            .collect::<Vec<_>>();
        assert_eq!(
            texts,
            MEASURED
                .iter()
                .map(|text| (*text).to_owned())
                .collect::<Vec<_>>(),
            "MEASURED in src/product/pairs/shipped.rs is not the files of pairs/measured"
        );
    }
    // Every shipped measurement is a measured tuning recipe that states a throughput.
    for text in MEASURED {
        let recipe = tuning::parse(text).expect("a shipped measurement parses");
        assert_eq!(recipe.status, RecipeStatus::Measured);
        assert!(recipe.throughput.is_some());
    }
}

/// The cache the daemon sizes from a file that states what `offer`'s header states: the same
/// keys as a real `qwen35` GGUF, read by `KvShape::of`.
fn daemon_mib(offer: &super::offer::Offer, tokens: u64) -> u64 {
    use super::candidate::CandidateKvHeads;
    use crate::launch::kv_precision::StatedCache;
    use crate::launch::kv_size::KvSize;
    use crate::model_file::gguf::{Want, read_from};
    use crate::testkit::Gguf;
    use crate::testkit::gguf::UINT32;
    let header = &offer.header;
    let fields = [
        ("block_count", header.block_count),
        ("attention.head_count", header.head_count),
        ("attention.key_length", header.key_length),
        ("attention.value_length", header.value_length),
        ("full_attention_interval", header.full_attention_interval),
        ("ssm.conv_kernel", header.ssm_conv_kernel),
        ("ssm.state_size", header.ssm_state_size),
        ("ssm.group_count", header.ssm_group_count),
        ("ssm.inner_size", header.ssm_inner_size),
    ];
    let mut file = Gguf::new().string("general.architecture", "qwen35");
    for (key, value) in fields {
        file = file.number(&format!("qwen35.{key}"), value.expect("a stated figure"));
    }
    file = match &header.head_count_kv {
        Some(CandidateKvHeads::One(count)) => file.number("qwen35.attention.head_count_kv", *count),
        Some(CandidateKvHeads::PerLayer(layers)) => {
            let values = layers
                .iter()
                .filter_map(|count| i64::try_from(*count).ok())
                .collect::<Vec<_>>();
            file.integers("qwen35.attention.head_count_kv", UINT32, &values)
        }
        None => file,
    };
    let bytes = file.bytes();
    let facts = read_from(
        &mut std::io::BufReader::new(bytes.as_slice()),
        Want::Metadata,
    )
    .expect("the file parses");
    let shape = KvShape::of(&facts).expect("a shape");
    KvSize::of(&StatedCache::default(), &shape, 1)
        .expect("a size")
        .mib(tokens, 1)
}

#[test]
fn the_hybrid_candidates_size_their_cache_by_the_layers_that_attend_as_the_daemon_does() {
    // Cache at 32K and f16 for one sequence: the attending layers plus the recurrent state.
    let expected = [
        ("qwen3.5-2b", 403),
        ("qwen3.5-4b", 1_074),
        ("qwen3.5-9b", 1_074),
        ("qwen3.6-35b-a3b", 702),
        ("qwen3.6-35b-a3b-iq4-xs", 702),
    ];
    for (id, mib) in expected {
        let offer = candidates().iter().find(|o| o.id == id).expect("listed");
        assert_eq!(offer.header.full_attention_interval, Some(4), "{id}");
        assert_eq!(offer.kv().expect("a cache").mib(32_768, 1), mib, "{id}");
        assert_eq!(daemon_mib(offer, 32_768), mib, "{id}: the daemon's figure");
    }
    // A header without the fields keeps the figure of every layer attending.
    let mut plain = candidates()
        .iter()
        .find(|o| o.id == "qwen3.5-4b")
        .expect("listed")
        .clone();
    plain.header = super::candidate::CandidateHeader {
        full_attention_interval: None,
        ssm_conv_kernel: None,
        ssm_state_size: None,
        ssm_group_count: None,
        ssm_inner_size: None,
        ..plain.header
    };
    assert_eq!(plain.kv().expect("a cache").mib(32_768, 1), 4_096);
}

/// Swift 1.5 IQ3_S makes its draft layers after its pack, every MTP step optional, and its row
/// names the folder they fill: a setup whose MTP steps fail still starts the model, without MTP
/// (`backends::strata_mtp`). The other Strata candidates were not measured with MTP and make none.
#[test]
fn swift_iq3_s_prepares_its_draft_layers_as_optional_steps_and_its_row_names_them() {
    let offer = |id: &str| {
        candidates()
            .iter()
            .find(|offer| offer.id == id)
            .expect("listed")
    };
    let swift = offer("strata-swift-1-5-iq3-s");
    let steps = swift
        .prepare
        .iter()
        .map(|step| (step.tool.as_str(), step.optional))
        .collect::<Vec<_>>();
    assert_eq!(
        steps,
        [
            ("tools/iq_pack.py", false),
            ("tools/mtp_fetch.py", true),
            ("tools/mtp_pack.py", true),
            ("tools/mtp_rt.py", true),
            ("tools/draft_vocab.py", true),
        ]
    );
    let row = swift.row_args.join(" ");
    assert!(
        row.contains("--spec 4 --spec-min-p 0.5 --mtp {work}/mtp/rt"),
        "{row}"
    );
    assert!(
        !swift.needs(super::PrepareNeed::GgufPy),
        "gguf-py is an optional step's need: it never stops the download"
    );
    for id in ["strata-swift-1-5-iq3-xxs", "strata-unsloth-ud-iq4-xs"] {
        assert!(!offer(id).row_args.iter().any(|arg| arg == "--mtp"), "{id}");
    }
}
