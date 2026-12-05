//! The shipped context table (`pairs/context.toml`): it parses and keeps every rule of its format,
//! every record carries its source, its quote, the day it was read and a basis of the closed set,
//! every candidate it lists exists and agrees with it, every shipped candidate belongs to a family,
//! and the owner's rule holds over the whole table: **no family without a `yarn` record for an
//! engine is offered an extension on it**. The decisions of the research are pinned here, so that
//! changing a family's reach is a visible edit of this file and of the table together.

use super::reach::{CONTEXT, table};
use super::shipped::candidates;
use crate::backend_kind::BackendKind;
use crate::launch::LaunchCommand;
use crate::launch::context_reach::table::{Method, ReachTable};
use crate::launch::context_reach::{Basis, family_of, offer};
use crate::model_file::gguf::GgufFacts;
use crate::testkit::plan_of;
use crate::units::Port;
use std::path::{Path, PathBuf};

fn plan(kind: BackendKind) -> crate::launch::plan::LaunchPlan {
    plan_of(&LaunchCommand {
        program: PathBuf::from("engine"),
        args: Vec::new(),
        env: Vec::new(),
        model_key: "m".to_owned(),
        port: Port::from(8081),
        backend: kind,
        backend_label: kind.as_str().to_owned(),
    })
}

/// The file of a family's model as its header states it.
fn file_of(family: &crate::launch::context_reach::Family) -> GgufFacts {
    GgufFacts {
        context_length: Some(family.header_length()),
        architecture: family.architecture.clone(),
        ..GgufFacts::default()
    }
}

fn family<'t>(id: &str) -> &'t crate::launch::context_reach::Family {
    table()
        .families()
        .iter()
        .find(|family| family.id == id)
        .unwrap_or_else(|| panic!("no family {id}"))
}

#[test]
fn the_shipped_table_parses_and_keeps_every_rule() {
    let parsed = ReachTable::parse(CONTEXT).unwrap_or_else(|error| panic!("{error}"));
    assert!(parsed.families().len() >= 12, "{}", parsed.families().len());
    assert_eq!(
        &parsed,
        table(),
        "the build reads the table the file states, not an empty one"
    );
}

#[test]
fn every_record_has_a_source_a_quote_a_date_and_a_basis_of_the_closed_set() {
    let raw: toml::Table = CONTEXT.parse().expect("the file is TOML");
    let families = raw["family"].as_array().expect("families");
    let mut records = 0;
    for family in families {
        let id = family["id"].as_str().expect("an id");
        for record in family["reach"].as_array().expect("records") {
            records += 1;
            let text = |key: &str| {
                record
                    .get(key)
                    .and_then(toml::Value::as_str)
                    .unwrap_or_else(|| panic!("{id}: a record without `{key}`"))
            };
            let basis = text("basis");
            assert!(
                ["maker", "engine", "measured"].contains(&basis),
                "{id}: basis `{basis}` is not one of the three"
            );
            let source = text("source");
            if basis == "measured" {
                assert!(
                    Path::new(env!("CARGO_MANIFEST_DIR")).join(source).exists(),
                    "{id}: a measured record names a path of this repository that exists: {source}"
                );
            } else {
                assert!(source.starts_with("https://"), "{id}: {source}");
            }
            let quote = text("quote");
            assert!(
                !quote.trim().is_empty() && quote.chars().count() <= 300,
                "{id}: the quote is a sentence of at most 300 characters"
            );
            assert!(
                !quote.contains('@'),
                "{id}: no handle or address in a quote"
            );
            let checked = text("checked");
            let digits: Vec<&str> = checked.split('-').collect();
            assert!(
                digits.len() == 3
                    && digits[0].len() == 4
                    && digits
                        .iter()
                        .all(|part| part.bytes().all(|b| b.is_ascii_digit())),
                "{id}: {checked} is a YYYY-MM-DD date"
            );
            assert!(
                checked >= "2026-01-01",
                "{id}: {checked} is a date of a reading"
            );
        }
    }
    let parsed: usize = table()
        .families()
        .iter()
        .map(|family| family.reach.len())
        .sum();
    assert_eq!(
        records, parsed,
        "every record of the file was read, and none was skipped"
    );
}

#[test]
fn the_header_says_why_the_stop_is_the_makers_factor() {
    assert!(
        CONTEXT.contains("a round figure just below a stop"),
        "the file's comment states the rule of the ×4 stop"
    );
}

#[test]
fn a_listed_candidate_exists_and_agrees_with_its_family() {
    let shipped = candidates();
    for family in table().families() {
        for id in &family.candidates {
            let candidate = shipped
                .iter()
                .find(|candidate| &candidate.id == id)
                .unwrap_or_else(|| panic!("{}: no shipped candidate {id}", family.id));
            assert!(
                family
                    .repos
                    .iter()
                    .any(|repo| repo.eq_ignore_ascii_case(&candidate.repo)),
                "{}: {id}'s repository {} is not in the family's repos",
                family.id,
                candidate.repo
            );
            assert_eq!(
                candidate.header.context_length,
                Some(family.header_length()),
                "{}: {id}'s header states another length than the family's files",
                family.id
            );
        }
    }
}

#[test]
fn every_shipped_candidate_belongs_to_one_family_so_a_new_one_asks_for_its_evidence() {
    for candidate in candidates() {
        let owners: Vec<&str> = table()
            .families()
            .iter()
            .filter(|family| family.candidates.contains(&candidate.id))
            .map(|family| family.id.as_str())
            .collect();
        assert_eq!(
            owners.len(),
            1,
            "{}: add it to a family of pairs/context.toml, with a record that states how far \
             its memory is known to reach (a native one says nothing longer is described); \
             found in {owners:?}",
            candidate.id
        );
    }
}

#[test]
fn a_shipped_candidates_row_matches_its_family_by_the_repository_the_setup_writes() {
    for family in table().families() {
        for id in &family.candidates {
            let candidate = candidates()
                .iter()
                .find(|candidate| &candidate.id == id)
                .expect("listed");
            let found = family_of(table(), &file_of(family), Some(&candidate.repo));
            assert_eq!(
                found.map(|found| found.id.as_str()),
                Some(family.id.as_str()),
                "{id}"
            );
        }
    }
}

#[test]
fn no_family_without_a_yarn_record_for_an_engine_is_offered_an_extension_on_it() {
    for family in table().families() {
        let repo = family.repos.first().map(String::as_str);
        for kind in BackendKind::ALL {
            let reach = offer(table(), &plan(kind), &file_of(family), repo, false)
                .unwrap_or_else(|| panic!("{}: the file states a length", family.id));
            let evidence = family
                .reach
                .iter()
                .any(|record| record.method == Method::Yarn && record.engines.contains(&kind));
            let has_words = crate::launch::context_reach::has_typed_rope(kind);
            assert_eq!(
                reach.extension.is_some(),
                evidence && has_words,
                "{} on {kind:?}: an extension needs a yarn record that lists the engine, \
                 and nothing else offers one",
                family.id
            );
            assert_eq!(
                reach.family.map(|found| found.id),
                Some(family.id.clone()),
                "{}",
                family.id
            );
        }
    }
}

#[test]
fn the_families_of_the_research_are_in_the_table_as_it_decided() {
    // Qwen3.8 Flash Next and its derivative: the makers' own recipe, for both engines that have the
    // words, and the engine project's own record for Strata.
    let flash = family("qwen3.8-flash-next");
    assert_eq!(
        (flash.trained_context, flash.architecture.as_deref()),
        (262_144, Some("qwen4exp"))
    );
    let kinds = |record: &crate::launch::context_reach::Reach| {
        record
            .engines
            .iter()
            .map(|kind| kind.as_str())
            .collect::<Vec<_>>()
    };
    let basis_engines: Vec<(Basis, Vec<&str>, u64)> = flash
        .reach
        .iter()
        .map(|record| (record.basis, kinds(record), record.max_context))
        .collect();
    assert_eq!(
        basis_engines,
        [
            (Basis::Maker, vec!["llama-cpp", "strata"], 1_000_000),
            (Basis::Maker, vec!["llama-cpp", "strata"], 1_000_000),
            (Basis::Engine, vec!["strata"], 1_048_576),
            (Basis::Maker, vec!["basalt"], 262_144),
        ],
        "the Qwen card, the Swift card (which defers to it), the Strata project, the Basalt \
         release's own table (native only: it names no ceiling past 262,144)"
    );
    assert!(
        flash
            .reach
            .iter()
            .any(|record| record.source.contains("Swift1.5-Qwen3.8-Flash-Next")),
        "the Swift derivative's own source is recorded"
    );
    // The Qwen3 dense four: 32,768 natively, 131,072 with YaRN, the files state 40,960.
    let dense = family("qwen3-dense");
    assert_eq!(
        (dense.trained_context, dense.header_length()),
        (32_768, 40_960)
    );
    assert_eq!(dense.reach[0].max_context, 131_072);
    assert_eq!(dense.reach[0].original_context, Some(32_768));
    // Qwen3.5 4B and 9B, Qwen3.6-35B-A3B, Qwen3-Coder: YaRN, on llama.cpp.
    for id in ["qwen3.5-4b-9b", "qwen3.6-35b-a3b", "qwen3-coder-30b-a3b"] {
        let record = &family(id).reach[0];
        assert_eq!(record.method, Method::Yarn, "{id}");
        assert_eq!(record.original_context, Some(262_144), "{id}");
        assert_eq!(kinds(record), ["llama-cpp"], "{id}");
    }
    let coder = &family("qwen3-coder-30b-a3b").reach[0];
    assert!(
        coder
            .note
            .as_deref()
            .is_some_and(|note| note.contains("derived")),
        "the factor of the Coder is derived, and the record says so"
    );
    // No extension record: native length only.
    for id in [
        "qwen3-small",
        "qwen3.5-2b",
        "qwen3-30b-a3b-instruct-2507",
        "gpt-oss",
        "mistral-small-3.2",
        "edge0-145b-120b",
        "glm-5.3-flash",
    ] {
        assert!(
            family(id)
                .reach
                .iter()
                .all(|record| record.method == Method::Native),
            "{id} has a record that extends"
        );
    }
    assert!(
        family("qwen3-30b-a3b-instruct-2507").reach[0]
            .note
            .as_deref()
            .is_some_and(|note| note.contains("Dual Chunk Attention")),
        "the note says why the million tokens of this model are not offered"
    );
    // GLM 5.3 Flash: its own length is a million tokens.
    let glm = family("glm-5.3-flash");
    assert_eq!(
        (glm.trained_context, glm.reach[0].max_context),
        (1_048_576, 1_048_576)
    );
    assert_eq!(glm.architecture.as_deref(), Some("glm5-next"));
}

#[test]
fn swift_extends_and_edge0_does_not_on_the_shipped_table() {
    let swift = GgufFacts {
        context_length: Some(262_144),
        architecture: Some("qwen4exp".to_owned()),
        base_model_repos: vec!["https://huggingface.co/Qwen/Qwen3.8-Flash-Next".to_owned()],
        ..GgufFacts::default()
    };
    let edge0 = GgufFacts {
        base_model_repos: Vec::new(),
        name: Some("Nvfp4 Src".to_owned()),
        ..swift.clone()
    };
    for kind in [BackendKind::LlamaCpp, BackendKind::Strata] {
        let swift = offer(
            table(),
            &plan(kind),
            &swift,
            Some("ukisai/Swift-1.5-Qwen3.8-Flash-Next-GSQ-RCO-GGUF"),
            false,
        )
        .expect("a length");
        let stops: Vec<u64> = swift
            .extension
            .expect("Swift 1.5 is offered the stops")
            .stops
            .iter()
            .map(|stop| stop.tokens)
            .collect();
        assert_eq!(stops, [524_288, 1_048_576], "{kind:?}");
    }
    let edge = offer(
        table(),
        &plan(BackendKind::Strata),
        &edge0,
        Some("Edge0/Edge0-145B-q3k"),
        false,
    )
    .expect("a length");
    assert_eq!(edge.family.expect("its own family").id, "edge0-145b-120b");
    assert_eq!(
        edge.extension, None,
        "the architecture string is the same, the model is not"
    );
    let anonymous =
        offer(table(), &plan(BackendKind::Strata), &edge0, None, false).expect("a length");
    assert_eq!((anonymous.family, anonymous.extension), (None, None));
}

#[test]
fn the_files_the_owner_runs_name_their_families() {
    // The header keys of the owner's own files, as read from them: Swift 1.5 states its base model,
    // the Unsloth pack its name only, GLM 5.3 Flash Uncensored its base model and its own name.
    let swift = GgufFacts {
        context_length: Some(262_144),
        architecture: Some("qwen4exp".to_owned()),
        name: Some("Swift Flash Next".to_owned()),
        base_model_names: vec!["Qwen3.8 Flash Next".to_owned()],
        base_model_repos: vec!["https://huggingface.co/Qwen/Qwen3.8-Flash-Next".to_owned()],
        ..GgufFacts::default()
    };
    let unsloth = GgufFacts {
        name: Some("Qwen3.8 Flash Next".to_owned()),
        base_model_names: Vec::new(),
        base_model_repos: Vec::new(),
        ..swift.clone()
    };
    let glm = GgufFacts {
        context_length: Some(1_048_576),
        architecture: Some("glm5-next".to_owned()),
        name: Some("GLM 5.3 Flash Uncensored FP8".to_owned()),
        base_model_names: vec!["GLM 5.3 Flash".to_owned()],
        base_model_repos: vec!["https://huggingface.co/zai-org/GLM-5.3-Flash".to_owned()],
        ..GgufFacts::default()
    };
    let qwen35 = GgufFacts {
        context_length: Some(262_144),
        architecture: Some("qwen35".to_owned()),
        name: Some("Qwen3.5-9B".to_owned()),
        base_model_repos: vec!["https://huggingface.co/Qwen/Qwen3.5-9B".to_owned()],
        ..GgufFacts::default()
    };
    let id = |facts: &GgufFacts| family_of(table(), facts, None).map(|f| f.id.as_str());
    assert_eq!(id(&swift), Some("qwen3.8-flash-next"));
    assert_eq!(id(&unsloth), Some("qwen3.8-flash-next"));
    assert_eq!(id(&glm), Some("glm-5.3-flash"));
    assert_eq!(id(&qwen35), Some("qwen3.5-4b-9b"));
    // The same models with another length are other files.
    let longer = GgufFacts {
        context_length: Some(524_288),
        ..swift
    };
    assert_eq!(id(&longer), None);
    // Qwen3-4B-Instruct-2507, which the owner also runs, is no family of this table.
    let instruct = GgufFacts {
        context_length: Some(262_144),
        architecture: Some("qwen3".to_owned()),
        name: Some("Qwen3-4B-Instruct-2507".to_owned()),
        base_model_repos: vec!["https://huggingface.co/Qwen/Qwen3-4B-Instruct-2507".to_owned()],
        ..GgufFacts::default()
    };
    assert_eq!(id(&instruct), None);
}

#[test]
fn the_header_names_the_inference_the_precedence_and_the_derived_factor() {
    for phrase in [
        "this product's inference, not the makers' statement",
        "Only the makers round",
        "the makers' (`maker`)\n# before a recorded run (`measured`) before the engine's own document (`engine`)",
        "scale_stated = false",
    ] {
        assert!(
            CONTEXT.contains(phrase),
            "the file's comment says: {phrase}"
        );
    }
}

#[test]
fn a_maker_record_that_lists_an_engine_its_source_does_not_name_says_so_in_its_note() {
    // The cards name vLLM, SGLang, TokenSpeed, transformers or no engine at all; listing llama.cpp
    // and Strata is this product's inference from their having the recipe's three words. The
    // Qwen3 card gives the llama-server words itself and needs no such note.
    let inferred = [
        ("qwen3.8-flash-next", 0),
        ("qwen3.8-flash-next", 1),
        ("qwen3.6-35b-a3b", 0),
        ("qwen3.5-4b-9b", 0),
        ("qwen3-coder-30b-a3b", 0),
    ];
    for (id, index) in inferred {
        let record = &family(id).reach[index];
        assert_eq!(record.basis, Basis::Maker, "{id}");
        assert!(
            record
                .note
                .as_deref()
                .is_some_and(|note| note.contains("this product's inference")),
            "{id}: the note says the engine is this product's inference"
        );
    }
    assert!(
        !family("qwen3-dense").reach[0]
            .note
            .as_deref()
            .unwrap_or_default()
            .contains("inference"),
        "the Qwen3 card names the llama-server words itself"
    );
}

#[test]
fn an_engine_extension_says_the_feature_is_experimental_because_the_page_repeats_it() {
    let mut seen = 0;
    for family in table().families() {
        for record in family
            .reach
            .iter()
            .filter(|r| r.basis == Basis::Engine && r.method == Method::Yarn)
        {
            seen += 1;
            assert!(
                record
                    .note
                    .as_deref()
                    .is_some_and(|note| note.contains("experimental")),
                "{}: the engine's sentence on the page says its makers call it experimental, \
                 so the record must be one that does",
                family.id
            );
        }
    }
    assert!(seen > 0, "the Strata record is the engine's");
}

#[test]
fn only_the_coders_factor_is_derived_and_the_wire_carries_it() {
    for family in table().families() {
        for (index, record) in family.reach.iter().enumerate() {
            let derived = family.id == "qwen3-coder-30b-a3b" && index == 0;
            assert_eq!(
                record.scale_stated, !derived,
                "{} record {index}: a source states its factor unless the note says it derives it",
                family.id
            );
        }
    }
    let coder = family("qwen3-coder-30b-a3b");
    let reach = offer(
        table(),
        &plan(BackendKind::LlamaCpp),
        &file_of(coder),
        Some("Qwen/Qwen3-Coder-30B-A3B-Instruct"),
        false,
    )
    .expect("a length");
    let extension = reach.extension.expect("llama.cpp is listed");
    assert!(!extension.scale_stated);
    assert_eq!(
        extension.stops.last().map(|stop| stop.scale.as_str()),
        Some("4")
    );
}

#[test]
fn swift_on_strata_cites_the_model_card_and_not_the_engine_document() {
    let swift = GgufFacts {
        context_length: Some(262_144),
        architecture: Some("qwen4exp".to_owned()),
        base_model_repos: vec!["https://huggingface.co/Qwen/Qwen3.8-Flash-Next".to_owned()],
        ..GgufFacts::default()
    };
    let strata = offer(table(), &plan(BackendKind::Strata), &swift, None, false)
        .and_then(|reach| reach.extension)
        .expect("offered");
    assert_eq!(strata.basis, Basis::Maker);
    assert_eq!(
        strata.source,
        "https://huggingface.co/Qwen/Qwen3.8-Flash-Next"
    );
    assert_eq!(
        strata.stops.last().map(|stop| stop.tokens),
        Some(1_048_576),
        "the model card's 1,000,000 is the stop the engine's own run reached"
    );
    assert!(strata.scale_stated);
}

#[test]
fn qwen3_dense_names_the_length_the_makers_trained_for_not_the_header_s() {
    let dense = family("qwen3-dense");
    let reach = offer(
        table(),
        &plan(BackendKind::LlamaCpp),
        &file_of(dense),
        Some("Qwen/Qwen3-4B"),
        false,
    )
    .expect("a length");
    assert_eq!(reach.trained_tokens, 40_960, "what the file states");
    assert_eq!(
        reach.extension.expect("offered").original_context,
        32_768,
        "what the makers trained for: the page's sentence says this one"
    );
}

#[test]
fn a_family_that_extends_on_one_engine_says_so_on_every_engine_that_has_none() {
    for family in table().families() {
        let extends = family
            .reach
            .iter()
            .any(|record| record.method == Method::Yarn);
        let repo = family.repos.first().map(String::as_str);
        for kind in BackendKind::ALL {
            let reach = offer(table(), &plan(kind), &file_of(family), repo, false)
                .unwrap_or_else(|| panic!("{}: a length", family.id));
            assert_eq!(
                reach.family.map(|found| found.extends),
                Some(extends),
                "{} on {kind:?}",
                family.id
            );
        }
    }
    // The four vLLM and FreeToken candidates of Qwen3: the makers document 131,072 with YaRN for
    // the model, and neither engine takes the words the product writes.
    let dense = family("qwen3-dense");
    for kind in [BackendKind::Vllm, BackendKind::FreeToken] {
        let reach = offer(
            table(),
            &plan(kind),
            &file_of(dense),
            Some("Qwen/Qwen3-4B"),
            false,
        )
        .expect("a length");
        assert_eq!(reach.extension, None, "{kind:?}");
        assert!(reach.family.expect("matched").extends, "{kind:?}");
    }
}

#[test]
fn a_qwen4_derivative_matches_by_geometry_without_a_known_repo_or_name() {
    let model = GgufFacts {
        architecture: Some("qwen4exp".into()),
        context_length: Some(1_048_576),
        pre_tokenizer: Some("qwen4".into()),
        embedding_length: Some(2048),
        expert_count: Some(256),
        block_count: Some(40),
        name: Some("A Community Finetune".into()),
        ..GgufFacts::default()
    };
    let family = |facts: &GgufFacts| {
        family_of(table(), facts, Some("example/custom")).map(|f| f.id.as_str())
    };
    assert_eq!(family(&model), Some("qwen4-35b-a3b"));
    let embedded_mtp = GgufFacts {
        block_count: Some(41),
        nextn_predict_layers: Some(1),
        ..model.clone()
    };
    assert_eq!(family(&embedded_mtp), Some("qwen4-35b-a3b"));
    assert_eq!(
        family(&GgufFacts {
            expert_count: Some(512),
            ..model.clone()
        }),
        None
    );
    assert_eq!(
        family(&GgufFacts {
            pre_tokenizer: Some("qwen35".into()),
            ..model.clone()
        }),
        None
    );
    assert_eq!(
        family(&GgufFacts {
            context_length: Some(32_768),
            ..model
        }),
        None
    );
}
