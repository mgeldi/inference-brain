//! The version this release has tried per engine and system, and the guided route where there is no
//! installer: both are read from the same pins `find` installs, so a pin cannot move in one place.
use super::*;

#[test]
fn the_tested_version_is_the_pin_the_recipe_installs() {
    let linux = ProductPlatform::Linux;
    assert_eq!(
        tested_version(BackendKind::LlamaCpp, &linux),
        Some(LLAMA_RELEASE)
    );
    assert_eq!(
        tested_version(BackendKind::LlamaCpp, &ProductPlatform::Windows),
        Some(LLAMA_RELEASE)
    );
    assert_eq!(
        tested_version(BackendKind::FreeToken, &linux),
        python_lock::pinned_version("freetoken")
    );
    assert_eq!(
        tested_version(BackendKind::Vllm, &linux),
        python_lock::pinned_version("vllm")
    );
    // Strata's pin is the version of its Control bundle and its engine package, the one
    // `engine/BUILD.json` states; the app release that carries them is another number.
    assert_eq!(tested_version(BackendKind::Strata, &linux), Some("0.1.57"));
    // The recipes install the pins they are named by: the package strings carry them.
    #[cfg(unix)]
    {
        use crate::product::InstallSource;
        use crate::testkit::TempDir;
        let tmp = TempDir::new("product-recipes-tested");
        let interpreter = tmp.write("python3", b"x");
        for (backend, kind) in [
            ("freetoken", BackendKind::FreeToken),
            ("vllm", BackendKind::Vllm),
        ] {
            let plan = find(
                backend,
                interpreter.to_str(),
                &llama_build::TestPc::default().facts(),
            )
            .expect("a recipe");
            assert_eq!(Some(plan.version.as_str()), tested_version(kind, &linux));
            let InstallSource::PythonEnvironment { packages, .. } = plan.source else {
                panic!("{backend}: a Python environment")
            };
            assert!(packages[0].ends_with(&plan.version), "{packages:?}");
        }
    }
}

#[test]
fn an_engine_without_a_recipe_or_a_route_has_no_tested_version() {
    for kind in [BackendKind::NInfer, BackendKind::PolyStrata] {
        for platform in [ProductPlatform::Linux, ProductPlatform::Windows] {
            assert_eq!(tested_version(kind, &platform), None, "{}", kind.as_str());
        }
    }
    // Strata has a recipe on Linux only.
    assert_eq!(
        tested_version(BackendKind::Strata, &ProductPlatform::Windows),
        None
    );
    assert_eq!(
        tested_version(BackendKind::FreeToken, &ProductPlatform::Windows),
        None,
        "the FreeToken installer is Linux-only"
    );
    assert_eq!(
        tested_version(BackendKind::LlamaCpp, &ProductPlatform::Other),
        None
    );
}

#[test]
fn only_vllm_on_windows_has_a_guided_route_and_it_names_the_tested_version() {
    let route = guided_route(BackendKind::Vllm, &ProductPlatform::Windows).expect("a route");
    assert_eq!(route.layer, "WSL2");
    assert_eq!(
        route.command,
        format!(
            "pip install vllm=={}",
            python_lock::pinned_version("vllm").unwrap()
        )
    );
    assert_eq!(
        tested_version(BackendKind::Vllm, &ProductPlatform::Windows),
        python_lock::pinned_version("vllm"),
        "the route installs the version that is called tested"
    );
    for kind in BackendKind::ALL {
        for platform in [
            ProductPlatform::Linux,
            ProductPlatform::Windows,
            ProductPlatform::Other,
        ] {
            let expected = kind == BackendKind::Vllm && platform == ProductPlatform::Windows;
            assert_eq!(
                guided_route(kind, &platform).is_some(),
                expected,
                "{} on {platform:?}",
                kind.as_str()
            );
        }
    }
}
