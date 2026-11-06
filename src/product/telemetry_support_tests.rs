//! The declaration of the product snapshot is the one `GET /status` publishes: for every backend
//! kind, `BackendSupport::request_telemetry` names the source or the reason the kind declares, and
//! the status document built from the same kind says the same words.
use super::RequestTelemetrySupport;
use super::recipes::support_matrix;
use crate::backend_kind::BackendKind;
use crate::protocol::request_telemetry::{GatewayRequestsDto, RequestTelemetryDto};

#[test]
fn a_declaration_names_a_source_or_a_reason_and_never_both_nor_neither() {
    for kind in BackendKind::ALL {
        let declared = RequestTelemetrySupport::from(kind.capabilities().telemetry);
        assert!(
            declared.source.is_some() != declared.gap.is_some(),
            "{kind:?}: {declared:?}"
        );
        if let Some(gap) = declared.gap {
            assert!(!gap.code.is_empty() && !gap.reason.is_empty(), "{kind:?}");
        }
    }
}

#[test]
fn every_kind_of_the_snapshot_states_its_declaration() {
    let matrix = support_matrix();
    assert_eq!(matrix.len(), BackendKind::ALL.len());
    for kind in BackendKind::ALL {
        let entry = matrix
            .iter()
            .find(|entry| entry.backend == kind.as_str())
            .unwrap_or_else(|| panic!("{kind:?} has no entry in the support matrix"));
        assert_eq!(
            entry.request_telemetry,
            Some(RequestTelemetrySupport::from(kind.capabilities().telemetry)),
            "{kind:?}"
        );
    }
}

#[test]
fn the_snapshot_and_the_status_document_say_the_same_words() {
    for kind in BackendKind::ALL {
        let strategy = kind.capabilities().telemetry;
        let status =
            RequestTelemetryDto::of("model".to_owned(), strategy, GatewayRequestsDto::default());
        let declared = RequestTelemetrySupport::from(strategy);
        assert_eq!(declared.source, status.source, "{kind:?}");
        assert_eq!(
            declared.gap.map(|gap| (gap.code, gap.reason)),
            status.gap.map(|gap| (gap.code, gap.reason)),
            "{kind:?}"
        );
    }
}

#[test]
fn an_older_snapshot_without_the_key_reads_as_not_stated() {
    let mut entry = serde_json::to_value(
        support_matrix()
            .into_iter()
            .next()
            .expect("the matrix lists every kind"),
    )
    .expect("a support entry serialises");
    entry
        .as_object_mut()
        .expect("an object")
        .remove("request_telemetry");
    let read: super::BackendSupport = serde_json::from_value(entry).expect("an older entry");
    assert_eq!(read.request_telemetry, None);
}
