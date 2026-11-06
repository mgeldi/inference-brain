//! The library's public API is what the binaries and the integration tests need, and nothing
//! else. `unreachable_pub` (denied crate-wide) keeps every other item `pub(crate)`; this test pins
//! the paths that must stay reachable from outside the crate, so removing one fails here.
use std::any::type_name;
use std::process::ExitCode;

#[test]
fn api_surface_compiles() {
    let _: fn() -> ExitCode = inference_brain::cli::main;
    assert!(type_name::<inference_brain::product::ProductService>().ends_with("ProductService"));
    assert!(type_name::<inference_brain::backend_kind::BackendKind>().ends_with("BackendKind"));
    // The errors of the product services: what every `ProductService` method returns, and the
    // parts it wraps, which a caller may match on.
    assert!(type_name::<inference_brain::product::ProductError>().ends_with("ProductError"));
    assert!(type_name::<inference_brain::product::StorageError>().ends_with("StorageError"));
    assert!(type_name::<inference_brain::product::CatalogError>().ends_with("CatalogError"));
    assert!(type_name::<inference_brain::product::ArchiveError>().ends_with("ArchiveError"));
    assert!(type_name::<inference_brain::product::RecipeError>().ends_with("RecipeError"));
    assert!(type_name::<inference_brain::product::IdentError>().ends_with("IdentError"));
    assert!(type_name::<inference_brain::product::Cancelled>().ends_with("Cancelled"));
    assert!(type_name::<inference_brain::product::Cause>().ends_with("Cause"));
}
