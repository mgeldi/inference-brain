//! The words of the refusals that belong to Edge0's picture reader (`launcher::reader_template`),
//! pinned as `error_text_is_unchanged` pins the others: each names what is missing and the way
//! out, and the ones that wrap a cause show it.

use super::LaunchError;
use std::path::PathBuf;

fn text(value: &str) -> String {
    value.to_owned()
}

#[test]
fn the_reader_refusals_name_what_is_missing_and_the_way_out() {
    let program = LaunchError::ReaderProgramMissing {
        model: text("m"),
        engine: "Edge0",
        program: PathBuf::from("/rt/edge0-strata/build/strata-vision"),
    };
    assert_eq!(
        program.to_string(),
        "model `m`: this Edge0 install has no picture reader program (/rt/edge0-strata/build/strata-vision); reinstall Edge0 under Engines (\"Reinstall the tested version\"), or switch images off for the model"
    );
    assert_eq!(
        program.path().as_deref(),
        Some("/rt/edge0-strata/build/strata-vision")
    );

    let file = LaunchError::ReaderFileMissing {
        model: text("m"),
        file: PathBuf::from("/models/Edge0/mmproj-BF16.gguf"),
    };
    assert_eq!(
        file.to_string(),
        "model `m`: its picture reader file /models/Edge0/mmproj-BF16.gguf is missing; switch images on again on the model page to fetch it, or switch images off"
    );
    assert_eq!(
        file.path().as_deref(),
        Some("/models/Edge0/mmproj-BF16.gguf")
    );

    let projector = LaunchError::VisionWithoutProjector {
        engine: "Edge0",
        model: text("m"),
    };
    assert_eq!(
        projector.to_string(),
        "Edge0 model `m` enables vision but has no mmproj"
    );
}

#[test]
fn the_template_refusals_show_their_cause() {
    let path = PathBuf::from("/rt/edge0-strata/edge0/models/edge0-145b.json");
    let read = LaunchError::ReaderTemplateRead {
        model: text("m"),
        path: path.clone(),
        source: std::io::Error::other("denied"),
    };
    assert_eq!(
        read.to_string(),
        "model `m`: cannot read the engine's launch template /rt/edge0-strata/edge0/models/edge0-145b.json: denied"
    );
    let write = LaunchError::ReaderTemplateWrite {
        model: text("m"),
        path: path.clone(),
        source: std::io::Error::other("full"),
    };
    assert_eq!(
        write.to_string(),
        "model `m`: cannot write the engine's launch template /rt/edge0-strata/edge0/models/edge0-145b.json: full"
    );
    let cause =
        serde_json::from_str::<serde_json::Map<String, serde_json::Value>>("[]").unwrap_err();
    let shown = cause.to_string();
    let parse = LaunchError::ReaderTemplateParse {
        model: text("m"),
        path,
        source: cause,
    };
    assert_eq!(
        parse.to_string(),
        format!(
            "model `m`: the engine's launch template /rt/edge0-strata/edge0/models/edge0-145b.json is not a JSON object: {shown}"
        )
    );
    assert_eq!(
        parse.path().as_deref(),
        Some("/rt/edge0-strata/edge0/models/edge0-145b.json")
    );
}
