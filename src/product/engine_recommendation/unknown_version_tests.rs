//! A registered build whose version nobody could read (an engine of the catalog, no file states
//! it) is a build the ranking cannot measure: the figures of the version Inference Brain tested
//! are not put in its place.

use super::rank::recommend;
use super::synthetic::{figure, machine};
use super::types::Reason;
use crate::backend_kind::{BackendKind, GpuVendor};
use crate::product::ProductPlatform;
use crate::product::recipes::{support_matrix_for, tested_version};

#[test]
fn the_tested_builds_figure_is_not_the_figure_of_a_build_with_no_known_version() {
    let tested = tested_version(BackendKind::LlamaCpp, &ProductPlatform::Linux)
        .expect("llama.cpp has a pin on Linux");
    let evidence = [
        figure(BackendKind::Strata, "0.1.43", 100.0),
        figure(BackendKind::LlamaCpp, tested, 130.0),
        figure(BackendKind::LlamaCpp, "b99999", 40.0),
    ];
    let support = support_matrix_for(&ProductPlatform::Linux);
    let card = machine(Some(GpuVendor::Nvidia), 24_576, 64);
    let first = |registered: &[(BackendKind, String)]| {
        recommend(&card, &support, registered, &evidence)
            .engines
            .into_iter()
            .find(|engine| engine.backend == BackendKind::LlamaCpp)
            .and_then(|engine| engine.reasons.into_iter().next())
    };

    let none_registered = first(&[]);
    let unknown = first(&[(BackendKind::LlamaCpp, String::new())]);
    let known = first(&[(BackendKind::LlamaCpp, tested.to_owned())]);

    assert_eq!(
        none_registered, known,
        "the build the person gets is the tested one"
    );
    assert!(
        matches!(
            &none_registered,
            Some(Reason::MeasuredFastest { build, build_differs: false, .. }) if build == tested
        ),
        "{none_registered:?}"
    );
    assert_ne!(unknown, known, "an unknown build is not the tested one");
    assert!(
        !matches!(
            &unknown,
            Some(Reason::MeasuredFastest { build, build_differs: false, .. }) if build == tested
        ),
        "{unknown:?}"
    );
}
