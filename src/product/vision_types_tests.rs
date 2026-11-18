//! The wire shapes of the images switch, which a window reads and writes: the action
//! (`set_vision`), the offer on a model summary (`vision`) and the words of the engine's way.
//! Every kind's switch has a word, and an absent offer is an absent key.

use super::{ModelSummary, ProductAction, VisionOffer, VisionReader, VisionSwitchWord};
use crate::backend_kind::BackendKind;
use serde_json::{Value, json};

#[test]
fn the_action_reads_and_writes_the_shape_the_window_sends() {
    let on: ProductAction =
        serde_json::from_value(json!({"action": "set_vision", "key": "m", "on": true}))
            .expect("the action without a file");
    assert!(matches!(
        &on,
        ProductAction::SetVision { key, on: true, file: None } if key == "m"
    ));
    assert_eq!(
        serde_json::to_value(&on).expect("serialises"),
        json!({"action": "set_vision", "key": "m", "on": true}),
        "an absent file is an absent key"
    );

    let chosen: ProductAction = serde_json::from_value(
        json!({"action": "set_vision", "key": "m", "on": true, "file": "/models/mmproj.gguf"}),
    )
    .expect("the action with a file");
    assert!(matches!(
        &chosen,
        ProductAction::SetVision { file: Some(file), .. } if file.ends_with("mmproj.gguf")
    ));
}

#[test]
fn the_offer_is_written_in_the_words_a_window_reads() {
    let offer = VisionOffer {
        switch: VisionSwitchWord::Projector,
        can: Some(true),
        reader: Some(VisionReader {
            bytes: Some(907_543_520),
            here: false,
            on_demand: true,
            on_processor: false,
        }),
    };
    assert_eq!(
        serde_json::to_value(&offer).expect("serialises"),
        json!({
            "switch": "projector",
            "can": true,
            "reader": {
                "bytes": 907_543_520_u64,
                "here": false,
                "on_demand": true,
                "on_processor": false,
            },
        })
    );
    let unknown = VisionOffer {
        switch: VisionSwitchWord::Own,
        can: None,
        reader: None,
    };
    assert_eq!(
        serde_json::to_value(&unknown).expect("serialises"),
        json!({"switch": "own", "can": null}),
        "a reader nobody knows is an absent key; an unknown ability is a null"
    );
}

#[test]
fn a_service_that_says_nothing_of_on_demand_reads_as_a_reader_that_stands_on_the_card() {
    let reader: VisionReader =
        serde_json::from_value(json!({"bytes": 6, "here": true})).expect("an older answer");
    assert!(!reader.on_demand);
}

#[test]
fn a_service_that_says_nothing_of_the_processor_reads_as_a_reader_that_is_not_on_it() {
    let reader: VisionReader =
        serde_json::from_value(json!({"bytes": 6, "here": true, "on_demand": true}))
            .expect("an answer of a build before the field");
    assert!(!reader.on_processor);
    assert!(reader.on_demand, "the field beside it is read as it was");
    let none: VisionReader = serde_json::from_value(json!({"bytes": null, "here": false}))
        .expect("an answer that says nothing of either");
    assert_eq!((none.on_demand, none.on_processor), (false, false));
}

#[test]
fn a_reader_on_the_processor_is_written_and_read_back() {
    let reader = VisionReader {
        bytes: Some(907_543_008),
        here: false,
        on_demand: false,
        on_processor: true,
    };
    let wire = serde_json::to_value(reader).expect("serialises");
    assert_eq!(
        wire,
        json!({
            "bytes": 907_543_008_u64,
            "here": false,
            "on_demand": false,
            "on_processor": true,
        })
    );
    assert_eq!(
        serde_json::from_value::<VisionReader>(wire).expect("reads back"),
        reader
    );
}

#[test]
fn the_reader_named_in_a_launch_template_is_the_projector_word() {
    use crate::backend_kind::edge0::EDGE0_READER;
    use crate::backend_kind::vision::VisionSwitch;
    assert_eq!(
        VisionSwitchWord::from(VisionSwitch::ProjectorInTemplate(&EDGE0_READER)),
        VisionSwitchWord::Projector
    );
}

#[test]
fn every_engine_has_one_of_the_four_words() {
    let words: Vec<(&str, Value)> = BackendKind::ALL
        .into_iter()
        .map(|kind| {
            let word = VisionSwitchWord::from(kind.capabilities().vision);
            (kind.as_str(), serde_json::to_value(word).expect("a word"))
        })
        .collect();
    assert_eq!(
        words,
        [
            ("llama-cpp", json!("projector")),
            ("vllm", json!("own")),
            ("ninfer", json!("flag")),
            ("freetoken", json!("own")),
            ("strata", json!("projector")),
            ("polystrata", json!("none")),
            ("edge0", json!("projector")),
            ("basalt", json!("flag")),
        ]
    );
}

#[test]
fn a_summary_without_an_offer_has_no_vision_key_and_reads_back_without_one() {
    let summary: ModelSummary = serde_json::from_value(json!({
        "key": "m",
        "display_name": "M",
        "backend": "llama-cpp",
        "runtime_id": "llama-cpp",
        "artifact": "m.gguf",
        "model_ref": null,
        "context": 4096,
        "available": true,
        "fields": {},
    }))
    .expect("a summary of a build without the offer");
    assert!(summary.vision.is_none());
    assert!(
        serde_json::to_value(&summary)
            .expect("serialises")
            .get("vision")
            .is_none()
    );
}
