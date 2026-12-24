//! The readers of PolyStrata, Edge0, vLLM and FreeToken on synthetic releases, and the plans their
//! offers make.

use super::super::super::github::{AssetJson, GitHubApi, ReleaseJson};
use super::super::{ReleasesDocument, offer};
use super::{edge0, newest_build, polystrata, vllm, wheel};
use crate::backend_kind::BackendKind;
use crate::product::archive::validate_plan;
use crate::product::types::{
    InstallPlan, InstallSource, ProductPlatform, ReleaseFile, RuntimeOwnership, RuntimeRegistration,
};
use std::collections::BTreeMap;

const WINDOWS: ProductPlatform = ProductPlatform::Windows;

fn release(tag: &str, files: &[&str]) -> ReleaseJson {
    let asset = |name: &&str| AssetJson {
        name: (*name).to_owned(),
        digest: Some(format!("sha256:{}", "a".repeat(64))),
        size: Some(9),
        browser_download_url: String::new(),
    };
    ReleaseJson {
        tag_name: tag.into(),
        draft: false,
        prerelease: false,
        assets: files.iter().map(asset).collect(),
    }
}

fn installed(backend: &str, version: &str) -> RuntimeRegistration {
    RuntimeRegistration {
        id: backend.into(),
        backend: backend.into(),
        label: backend.into(),
        version: version.into(),
        program: "engine".into(),
        runtime_dir: Some(format!("/runtimes/{backend}/{version}").into()),
        ownership: RuntimeOwnership::Managed,
        source: None,
        integrity: None,
        previous: Vec::new(),
    }
}

/// The plan offered for `kind` at version `have` when a check found `found`.
fn offered(kind: BackendKind, have: &str, found: super::EngineRelease) -> Option<InstallPlan> {
    let document = ReleasesDocument {
        checked_ms: 1,
        engines: BTreeMap::from([(kind.as_str().to_owned(), found)]),
        refused: None,
    };
    let plan = offer(&WINDOWS, kind, &document, &installed(kind.as_str(), have))?.plan;
    validate_plan(&plan).expect("a plan the installer takes");
    Some(plan)
}

#[test]
fn a_release_without_a_windows_build_does_not_hide_the_one_before() {
    let releases = [
        release("v0.9.1", &["edge0-chat-0.9.1-macos-arm64.zip"]),
        release("v0.9.0", &["edge0-chat-0.9.0-windows-x64.zip"]),
        release("v0.8.0", &["edge0-chat-0.8.0-windows-x64.zip"]),
    ];
    let found = edge0(&GitHubApi::loopback(1), &WINDOWS, &releases);
    let found = found.expect("read").expect("a build");
    let plan = offered(BackendKind::Edge0, "0.3.1", found).expect("newer");
    assert_eq!(plan.version, "0.9.0");
    let InstallSource::Archives { parts, .. } = plan.source else {
        panic!("archives");
    };
    assert_eq!(
        parts[0].url,
        "https://github.com/Edge0-AI/Edge0/releases/download/v0.9.0/edge0-chat-0.9.0-windows-x64.zip"
    );
}

#[test]
fn a_polystrata_release_is_its_engine_and_the_source_of_its_tag() {
    let file = "strata-poly-windows-x64-0123.zip";
    let releases = [release("v0.2.20-poly.17", &[file])];
    let found = polystrata(&GitHubApi::loopback(1), &WINDOWS, &releases);
    let mut found = found
        .expect("the tested version asks for no source")
        .expect("a build");
    // The dash of its version is no build name.
    assert!(offered(BackendKind::PolyStrata, "0.2.20-poly.16", found.clone()).is_none());
    let build = found.engines.get_mut("").expect("the one build");
    build.version = "0.2.20-poly.18".into();
    build.extras.push(ReleaseFile {
        name: "source.zip".into(),
        tag: "v0.2.20-poly.18".into(),
        sha256: "b".repeat(64),
        bytes: Some(5),
    });
    let plan = offered(BackendKind::PolyStrata, "0.2.20-poly.16", found).expect("newer");
    let InstallSource::Archives { parts, .. } = plan.source else {
        panic!("archives");
    };
    assert_eq!(parts[1].sha256, "b".repeat(64));
    assert!(parts[1].url.ends_with("/zip/refs/tags/v0.2.20-poly.18"));
    assert!(parts[1].include.contains(&"terminal/serve".into()));
    assert!(parts[2].url.ends_with(file));
}

#[test]
fn a_newer_vllm_is_its_wheels_over_the_tested_packages() {
    let python314 = "vllm-0.99.0-cp314-cp314-win_amd64.whl";
    let releases = [
        release(
            "v0.99.1-win-cu140-py315",
            &["vllm-0.99.1-cp315-cp315-win_amd64.whl"],
        ),
        release(
            "v0.99.0-win-cu132-py314",
            &[python314, "helper-0.1.0-py3-none-any.whl", "some.patch"],
        ),
    ];
    let found = vllm(&GitHubApi::loopback(1), &WINDOWS, &releases);
    let found = found
        .expect("read")
        .expect("a wheel for the recipe's Python");
    let plan = offered(BackendKind::Vllm, "0.34.0", found).expect("newer");
    assert_eq!(plan.version, "0.99.0");
    let InstallSource::PythonEnvironment { packages, .. } = plan.source else {
        panic!("a Python environment");
    };
    assert_eq!(packages.len(), 3);
    assert_eq!(
        packages[1],
        format!(
            "vllm @ https://github.com/aivrar/vllm-windows-build/releases/download/v0.99.0-win-cu132-py314/{python314}#sha256={}",
            "a".repeat(64)
        )
    );
    assert_eq!(
        crate::product::recipes::windows_python::torch_index(&packages).as_deref(),
        Some("https://download.pytorch.org/whl/cu132")
    );
}

#[test]
fn another_commit_of_freetokens_version_is_an_update() {
    let file = "freetoken-0.2.5+gfeed-cp312-cp312-win_amd64.whl";
    let found = newest_build(&[release("beta", &[file])], |release| {
        wheel(
            release,
            "freetoken-",
            crate::product::recipes::FREETOKEN_WHEEL,
        )
    })
    .expect("a build");
    let plan = offered(BackendKind::FreeToken, "0.2.5+g8a920adc1", found.clone()).expect("newer");
    assert_eq!(plan.version, "0.2.5+gfeed");
    assert!(offered(BackendKind::FreeToken, "0.2.5+gfeed", found).is_none());
}
