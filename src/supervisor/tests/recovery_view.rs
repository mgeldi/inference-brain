//! The `recovery` key of `/status`: every recovery the supervisor records, shown as the document
//! it has always been on the wire. The bytes are the ones the wire type serialized while the
//! supervisor still held that type (this test ran against that code first, green); the state's own
//! record, converted in `views`, has to produce exactly them, and a supervisor that recorded it
//! has to publish exactly them.

use super::recovery::{RecoveryAction, RecoveryCause, RecoveryRecord};
use super::views::recovery_dto;
use super::*;
use crate::protocol::status::{
    RecoveryAction as WireRecoveryAction, RecoveryCause as WireRecoveryCause, RecoveryDto,
};
use crate::protocol::to_json;

/// The four combinations of the two causes and the two actions a supervisor records: the record,
/// the document it has to convert to, and the bytes that document has always serialized to.
fn cases() -> Vec<(RecoveryRecord, RecoveryDto, &'static str)> {
    let records = [
        RecoveryRecord {
            failed_model: "dense-test".to_string(),
            cause: RecoveryCause::StartFailure,
            action: RecoveryAction::Fallback,
            fallback_model: Some("vision-test".to_string()),
        },
        RecoveryRecord {
            failed_model: "dense-test".to_string(),
            cause: RecoveryCause::StartFailure,
            action: RecoveryAction::StayedStopped,
            fallback_model: None,
        },
        RecoveryRecord {
            failed_model: "moe-test".to_string(),
            cause: RecoveryCause::UnexpectedExit,
            action: RecoveryAction::Fallback,
            fallback_model: Some("vision-test".to_string()),
        },
        RecoveryRecord {
            failed_model: "moe-test".to_string(),
            cause: RecoveryCause::UnexpectedExit,
            action: RecoveryAction::StayedStopped,
            fallback_model: None,
        },
    ];
    let documents = [
        RecoveryDto {
            failed_model: "dense-test".to_string(),
            cause: WireRecoveryCause::StartFailure,
            action: WireRecoveryAction::Fallback,
            fallback_model: Some("vision-test".to_string()),
        },
        RecoveryDto {
            failed_model: "dense-test".to_string(),
            cause: WireRecoveryCause::StartFailure,
            action: WireRecoveryAction::StayedStopped,
            fallback_model: None,
        },
        RecoveryDto {
            failed_model: "moe-test".to_string(),
            cause: WireRecoveryCause::UnexpectedExit,
            action: WireRecoveryAction::Fallback,
            fallback_model: Some("vision-test".to_string()),
        },
        RecoveryDto {
            failed_model: "moe-test".to_string(),
            cause: WireRecoveryCause::UnexpectedExit,
            action: WireRecoveryAction::StayedStopped,
            fallback_model: None,
        },
    ];
    let bytes = [
        r#"{"failed_model":"dense-test","cause":"start_failure","action":"fallback","fallback_model":"vision-test"}"#,
        r#"{"failed_model":"dense-test","cause":"start_failure","action":"stayed_stopped","fallback_model":null}"#,
        r#"{"failed_model":"moe-test","cause":"unexpected_exit","action":"fallback","fallback_model":"vision-test"}"#,
        r#"{"failed_model":"moe-test","cause":"unexpected_exit","action":"stayed_stopped","fallback_model":null}"#,
    ];
    records
        .into_iter()
        .zip(documents)
        .zip(bytes)
        .map(|((record, document), bytes)| (record, document, bytes))
        .collect()
}

#[test]
fn every_recovery_record_is_the_recovery_document_it_always_was() {
    // The conversion, for every cause and action, and the document and bytes it maps to.
    for (record, document, bytes) in cases() {
        let dto = recovery_dto(Some(record.clone())).expect("a record converts");
        assert_eq!(dto, document, "{record:?}");
        assert_eq!(&to_json(&dto), bytes, "{record:?}");
    }
    assert_eq!(recovery_dto(None), None, "nothing recorded is no key");

    // The same bytes through one supervisor's `/status`, and `null` once the record is gone.
    for (record, _, bytes) in cases() {
        let mut supervisor = Supervisor::new(test_config(), None);
        supervisor.recovery.set_record(record.clone());
        let status = serde_json::from_str::<serde_json::Value>(&supervisor.status_json())
            .expect("the status is valid JSON");
        assert_eq!(&to_json(&status["recovery"]), bytes, "{record:?}");
        supervisor.recovery.clear_record();
        let status = serde_json::from_str::<serde_json::Value>(&supervisor.status_json())
            .expect("the status is valid JSON");
        assert_eq!(&to_json(&status["recovery"]), "null", "{record:?}");
    }
}
