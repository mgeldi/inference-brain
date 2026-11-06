use crate::cli::client::mode_request_from_args;
use crate::cli::error::CliError;
use crate::protocol::to_json;

#[test]
fn mode_body_from_args_builds_preset_and_manual_requests() {
    assert_eq!(
        to_json(&mode_request_from_args(vec!["coding".to_string()]).unwrap()),
        r#"{"mode":"coding"}"#
    );
    assert_eq!(
        to_json(
            &mode_request_from_args(vec![
                "deep".to_string(),
                "--preserve-thinking".to_string(),
                "false".to_string(),
            ])
            .unwrap()
        ),
        r#"{"mode":"deep","preserve_thinking":false}"#
    );
    assert_eq!(
        to_json(
            &mode_request_from_args(vec![
                "manual".to_string(),
                "--temp".to_string(),
                "0.55".to_string(),
                "--top-p".to_string(),
                "0.92".to_string(),
                "--reasoning".to_string(),
                "off".to_string(),
                "--preserve-thinking".to_string(),
                "false".to_string(),
                "--reasoning-effort".to_string(),
                "xhigh".to_string(),
            ])
            .unwrap()
        ),
        r#"{"mode":"manual","params":{"temperature":0.55,"top_p":0.92,"reasoning":"off","preserve_thinking":false,"reasoning_effort":"xhigh"}}"#
    );
}

#[test]
fn mode_body_rejects_unsupported_reasoning_effort() {
    let error = mode_request_from_args(vec![
        "manual".to_string(),
        "--reasoning-effort".to_string(),
        "high".to_string(),
    ])
    .unwrap_err();

    assert!(matches!(error, CliError::ReasoningEffortValue), "{error:?}");
    assert!(error.to_string().contains("low, medium, or xhigh"));
}
