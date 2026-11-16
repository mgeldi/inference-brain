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
    assert_eq!(tested_version(BackendKind::Strata, &linux), Some("0.1.59"));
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
fn the_three_engines_built_from_source_on_linux_have_the_tested_version_of_their_pin() {
    let linux = ProductPlatform::Linux;
    // One constant per engine across both systems where upstream has a version: Edge0 and PolyStrata
    // build the commit their Windows release names; NInfer's Linux pin is a commit, not a release.
    assert_eq!(
        tested_version(BackendKind::Edge0, &linux),
        tested_version(BackendKind::Edge0, &ProductPlatform::Windows)
    );
    assert_eq!(
        tested_version(BackendKind::PolyStrata, &linux),
        tested_version(BackendKind::PolyStrata, &ProductPlatform::Windows)
    );
    assert_eq!(tested_version(BackendKind::Edge0, &linux), Some("0.2.0"));
    assert_eq!(
        tested_version(BackendKind::PolyStrata, &linux),
        Some("0.1.45-poly.9")
    );
    assert_eq!(tested_version(BackendKind::NInfer, &linux), Some("64d10fb"));
    assert_eq!(
        tested_version(BackendKind::NInfer, &ProductPlatform::Windows),
        Some("0.9.1")
    );
    for kind in BackendKind::ALL {
        assert!(tested_version(kind, &linux).is_some(), "{}", kind.as_str());
    }
}

#[test]
fn an_unknown_system_and_windows_strata_have_their_tested_versions() {
    assert_eq!(
        tested_version(BackendKind::Strata, &ProductPlatform::Windows),
        Some(strata::VERSION)
    );
    assert_eq!(
        tested_version(BackendKind::FreeToken, &ProductPlatform::Windows),
        Some("0.2.2+g9866a699f"),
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
    // The route installs vLLM's Linux build in WSL2, so it names the Linux pin as its tested
    // version; the native Windows install has its own pin, which may be another version.
    assert_eq!(
        Some(route.version),
        tested_version(BackendKind::Vllm, &ProductPlatform::Linux),
        "the route installs the version that is called tested"
    );
    assert_eq!(
        tested_version(BackendKind::Vllm, &ProductPlatform::Windows),
        Some("0.33.0")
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
