//! The release feed of the engines that publish archives: the releases read, the versions
//! compared, the offer a document on disk makes, and the round trip of a check against a loopback
//! server the test stands. Nothing here asks GitHub.

use super::ReleaseFeed;
use super::github::{AssetJson, GitHubApi, ReleaseJson};
use super::releases::{
    CachedReleasesFeed, EngineRelease, ReleaseBuild, ReleasesDocument, basalt, check,
    document_path, newer, ninfer, read_document, sources_for, strata,
};
use crate::backend_kind::BackendKind;
use crate::product::types::{
    InstallSource, ProductPlatform, ReleaseFile, RuntimeOwnership, RuntimeRegistration,
};
use crate::product::{ProductPaths, storage};
use crate::testkit::{TempDir, http_ok, serve_once};
use std::collections::BTreeMap;
use std::path::PathBuf;

/// A digest of the shape GitHub publishes: `sha256:` and 64 hex characters.
fn digest(fill: char) -> String {
    format!("sha256:{}", fill.to_string().repeat(64))
}

/// 64 hex characters, all `fill`.
fn hex64(fill: char) -> String {
    fill.to_string().repeat(64)
}

/// One asset of a release, as the API writes it.
fn asset(name: &str, digest: Option<&str>, size: u64) -> AssetJson {
    AssetJson {
        name: name.to_owned(),
        digest: digest.map(str::to_owned),
        size: Some(size),
        browser_download_url: format!("https://github.com/x/y/releases/download/v1/{name}"),
    }
}

/// One release, as the API writes it.
fn release(tag: &str, assets: Vec<AssetJson>) -> ReleaseJson {
    ReleaseJson {
        tag_name: tag.to_owned(),
        draft: false,
        prerelease: false,
        assets,
    }
}

/// The release of Basalt that carries the archive of `version` for Windows.
fn basalt_release(version: &str) -> ReleaseJson {
    release(
        &format!("v{version}"),
        vec![asset(
            &format!("basalt-v{version}-windows-x64.zip"),
            Some(&digest('a')),
            80_145_993,
        )],
    )
}

/// The registration of a managed build of `backend`: its folder names the version and the build,
/// which is what tells the feed which file to offer.
fn managed(temp: &TempDir, backend: &str, version: &str, folder: &str) -> RuntimeRegistration {
    let rel = format!("runtimes/{backend}/{folder}");
    temp.write(format!("{rel}/engine"), b"not an engine\n");
    RuntimeRegistration {
        id: backend.to_owned(),
        backend: backend.to_owned(),
        label: format!("{backend} {version}"),
        version: version.to_owned(),
        program: temp.join(&rel).join("engine"),
        runtime_dir: Some(temp.join(&rel)),
        ownership: RuntimeOwnership::Managed,
        source: None,
        integrity: None,
        previous: Vec::new(),
    }
}

/// What the document of a check holds for one engine: its release, its build and the file of it.
fn engine_release(version: &str, name: &str, tag: &str) -> EngineRelease {
    EngineRelease {
        tag: tag.to_owned(),
        engines: BTreeMap::from([(
            String::new(),
            ReleaseBuild {
                version: version.to_owned(),
                file: ReleaseFile {
                    name: name.to_owned(),
                    tag: tag.to_owned(),
                    sha256: hex64('a'),
                    bytes: Some(80_145_993),
                },
                extras: Vec::new(),
            },
        )]),
        control: None,
        control_version: None,
    }
}

/// The document of a check that found `release` for Basalt.
fn document(release: EngineRelease) -> ReleasesDocument {
    ReleasesDocument {
        checked_ms: 1_762_000_000_000,
        engines: BTreeMap::from([("basalt".to_owned(), release)]),
        refused: None,
    }
}

/// The feed of `temp`'s data root, on `platform`.
fn feed(temp: &TempDir, platform: ProductPlatform) -> (CachedReleasesFeed, ProductPaths) {
    let paths = ProductPaths::from_root(temp.join("app"));
    let feed = CachedReleasesFeed::new(paths.clone(), platform);
    (feed, paths)
}

// --- the versions -------------------------------------------------------------------------------------

#[test]
fn a_version_is_compared_part_by_part_and_not_as_text() {
    assert!(newer("0.7.10", "0.7.9"), "ten is more than nine");
    assert!(!newer("0.7.9", "0.7.10"));
    assert!(!newer("0.7.2", "0.7.2"), "the same version is not newer");
    assert!(newer("0.8.0", "0.7.99"));
    assert!(!newer("0.7.2", "0.8.0"));
    assert!(newer("0.2.20-poly.13", "0.2.20-poly.9"));
    assert!(!newer("0.1.73", "not a version"));
}

// --- the readers -------------------------------------------------------------------------------------

#[test]
fn the_newest_release_is_the_newest_version_and_not_the_newest_day() {
    let releases = vec![
        basalt_release("0.7.9"),
        basalt_release("0.7.10"),
        basalt_release("0.7.2"),
    ];
    let found = basalt(
        &GitHubApi::loopback(1),
        &ProductPlatform::Windows,
        &releases,
    )
    .expect("the releases")
    .expect("the newest release");
    let build = found.engines.get("").expect("the one build");
    assert_eq!(build.version, "0.7.10");
    assert_eq!(build.file.name, "basalt-v0.7.10-windows-x64.zip");
    assert_eq!(build.file.sha256, hex64('a'));
}

#[test]
fn a_file_without_a_digest_pins_nothing_and_is_no_release() {
    let releases = vec![release(
        "v0.7.3",
        vec![asset("basalt-v0.7.3-windows-x64.zip", None, 80_145_993)],
    )];
    let found = basalt(
        &GitHubApi::loopback(1),
        &ProductPlatform::Windows,
        &releases,
    )
    .expect("the releases");
    assert!(
        found.is_none(),
        "nothing pins the file, so nothing installs it"
    );
}

#[test]
fn a_release_without_the_file_of_this_platform_is_no_release() {
    let releases = vec![release(
        "v0.7.3",
        vec![asset(
            "basalt-v0.7.3-linux-x64.tar.gz",
            Some(&digest('a')),
            83_105_208,
        )],
    )];
    let found = basalt(
        &GitHubApi::loopback(1),
        &ProductPlatform::Windows,
        &releases,
    )
    .expect("the releases");
    assert!(found.is_none(), "the Windows build is not in that release");
}

#[test]
fn ninfer_publishes_the_windows_build_only() {
    let releases = vec![release(
        "v0.9.2",
        vec![asset(
            "ninfer-windows-0.9.2-win64-cuda131.zip",
            Some(&digest('b')),
            450_215_373,
        )],
    )];
    let windows = ninfer(
        &GitHubApi::loopback(1),
        &ProductPlatform::Windows,
        &releases,
    )
    .expect("the releases")
    .expect("the newest release");
    assert_eq!(
        windows.engines.get("").expect("the one build").version,
        "0.9.2"
    );
    let linux =
        ninfer(&GitHubApi::loopback(1), &ProductPlatform::Linux, &releases).expect("the releases");
    assert!(linux.is_none(), "the repository publishes no Linux build");
}

#[test]
fn the_feed_covers_the_engines_whose_releases_it_reads() {
    assert_eq!(
        sources_for(&ProductPlatform::Windows),
        vec![
            BackendKind::Basalt,
            BackendKind::NInfer,
            BackendKind::Strata,
            BackendKind::PolyStrata,
            BackendKind::Edge0,
            BackendKind::Vllm,
            BackendKind::FreeToken
        ]
    );
    assert_eq!(
        sources_for(&ProductPlatform::Linux),
        vec![
            BackendKind::Basalt,
            BackendKind::Strata,
            BackendKind::PolyStrata
        ]
    );
    assert!(sources_for(&ProductPlatform::Other).is_empty());
}

// --- the offer ---------------------------------------------------------------------------------------

#[test]
fn a_newer_release_is_offered_with_the_plan_of_the_engine_own_recipe() {
    let temp = TempDir::new("feed-release-offer");
    let (feed, paths) = feed(&temp, ProductPlatform::Windows);
    let found = document(engine_release(
        "0.11.1",
        "basalt-v0.11.1-windows-x64.zip",
        "v0.11.1",
    ));
    storage::write_json_atomic(&document_path(&paths), &found).expect("the document");
    let installed = managed(&temp, "basalt", "0.11.0", "0.11.0");
    let offer = feed
        .reads()
        .newer(BackendKind::Basalt, &installed)
        .expect("the offer");
    assert_eq!(offer.version, "0.11.1");
    assert_eq!(offer.plan.id, "basalt");
    assert_eq!(offer.plan.version, "0.11.1");
    assert_eq!(offer.plan.label, "Basalt 0.11.1 (CUDA 13)");
    let InstallSource::Archives { parts, .. } = &offer.plan.source else {
        panic!("a plan of archives");
    };
    assert_eq!(
        parts[0].url,
        "https://github.com/jesdga95/basalt/releases/download/v0.11.1/basalt-v0.11.1-windows-x64.zip",
        "the address is the recipe's, built from the release and the file"
    );
    assert_eq!(parts[0].sha256, hex64('a'));
}

#[test]
fn a_release_that_is_not_newer_than_the_installed_one_or_the_pin_is_no_offer() {
    let temp = TempDir::new("feed-release-no-offer");
    let (feed, paths) = feed(&temp, ProductPlatform::Windows);
    let installed = managed(&temp, "basalt", "0.11.0", "0.11.0");
    for version in ["0.11.0", "0.9.0", "0.8.0"] {
        let found = document(engine_release(
            version,
            &format!("basalt-v{version}-windows-x64.zip"),
            &format!("v{version}"),
        ));
        storage::write_json_atomic(&document_path(&paths), &found).expect("the document");
        assert!(
            feed.reads()
                .newer(BackendKind::Basalt, &installed)
                .is_none(),
            "{version} is not newer than the pin 0.11.0"
        );
    }
}

#[test]
fn the_offer_of_strata_keeps_the_build_of_the_installed_runtime() {
    let temp = TempDir::new("feed-release-strata");
    let (feed, paths) = feed(&temp, ProductPlatform::Windows);
    let control = ReleaseFile {
        name: "strata-control-0.1.79-windows-x86_64.zip".to_owned(),
        tag: "v0.3.0".to_owned(),
        sha256: hex64('b'),
        bytes: Some(63_667_055),
    };
    let mut engines = BTreeMap::new();
    for build in ["cuda12", "cuda13"] {
        engines.insert(
            build.to_owned(),
            ReleaseBuild {
                version: "0.1.94".to_owned(),
                file: ReleaseFile {
                    name: format!("strata-engine-0.1.94-windows-x86_64-cuda-{build}.tar.gz"),
                    tag: "v0.3.0".to_owned(),
                    sha256: hex64('c'),
                    bytes: Some(513_439_435),
                },
                extras: Vec::new(),
            },
        );
    }
    let found = ReleasesDocument {
        checked_ms: 1_762_000_000_000,
        engines: BTreeMap::from([(
            "strata".to_owned(),
            EngineRelease {
                tag: "v0.3.0".to_owned(),
                engines,
                control: Some(control),
                control_version: None,
            },
        )]),
        refused: None,
    };
    storage::write_json_atomic(&document_path(&paths), &found).expect("the document");
    let installed = managed(&temp, "strata", "0.1.93", "0.1.93-cuda13");
    let offer = feed
        .reads()
        .newer(BackendKind::Strata, &installed)
        .expect("the offer");
    assert_eq!(offer.version, "0.1.94");
    assert_eq!(offer.plan.variant.as_deref(), Some("cuda13"));
    let InstallSource::Archives { parts, .. } = &offer.plan.source else {
        panic!("a plan of archives");
    };
    assert_eq!(parts.len(), 2, "the Control bundle and the engine package");
    assert!(
        parts[1]
            .url
            .ends_with("strata-engine-0.1.94-windows-x86_64-cuda-cuda13.tar.gz"),
        "{}",
        parts[1].url
    );
}

/// The release of Strata the document holds when the engine package is the one already installed
/// and only the Control beside it moved.
fn strata_release(control_version: &str, engine_version: &str) -> EngineRelease {
    let mut engines = BTreeMap::new();
    for build in ["cuda12", "cuda13"] {
        engines.insert(
            build.to_owned(),
            ReleaseBuild {
                version: engine_version.to_owned(),
                file: ReleaseFile {
                    name: format!(
                        "strata-engine-{engine_version}-windows-x86_64-cuda-{build}.tar.gz"
                    ),
                    tag: "v0.3.0".to_owned(),
                    sha256: hex64('c'),
                    bytes: Some(513_439_435),
                },
                extras: Vec::new(),
            },
        );
    }
    EngineRelease {
        tag: "v0.3.0".to_owned(),
        engines,
        control: Some(ReleaseFile {
            name: format!("strata-control-{control_version}-windows-x86_64.zip"),
            tag: "v0.3.0".to_owned(),
            sha256: hex64('b'),
            bytes: Some(63_667_055),
        }),
        control_version: Some(control_version.to_owned()),
    }
}

/// The document of one Strata release.
fn strata_document(control_version: &str, engine_version: &str) -> ReleasesDocument {
    ReleasesDocument {
        checked_ms: 1_762_000_000_000,
        engines: BTreeMap::from([(
            "strata".to_owned(),
            strata_release(control_version, engine_version),
        )]),
        refused: None,
    }
}

/// The record a Control bundle carries, written where an install unpacked it.
fn write_bundle(temp: &TempDir, folder: &str, version: &str) {
    temp.write(
        format!("runtimes/strata/{folder}/BUNDLE.json"),
        format!(
            r#"{{"schema_version": 1, "component": "strata-control", "version": "{version}"}}"#
        )
        .as_bytes(),
    );
}

#[test]
fn a_newer_control_beside_the_engine_that_did_not_move_is_offered() {
    let temp = TempDir::new("feed-release-control");
    let (feed, paths) = feed(&temp, ProductPlatform::Windows);
    // The engine is the one installed and the one this release pins; only the Control moved.
    let found = strata_document("0.1.94", "0.1.93");
    storage::write_json_atomic(&document_path(&paths), &found).expect("the document");
    let installed = managed(&temp, "strata", "0.1.93", "0.1.93-cuda13");
    write_bundle(&temp, "0.1.93-cuda13", "0.1.93");
    let offer = feed
        .reads()
        .newer(BackendKind::Strata, &installed)
        .expect("the offer of the newer Control");
    assert_eq!(offer.version, "Control 0.1.94");
    assert_eq!(
        offer.plan.version, "0.1.93",
        "the engine of the plan is the one installed"
    );
    let InstallSource::Archives { parts, .. } = &offer.plan.source else {
        panic!("a plan of archives");
    };
    assert!(
        parts[0]
            .url
            .ends_with("strata-control-0.1.94-windows-x86_64.zip"),
        "{}",
        parts[0].url
    );
    assert!(
        parts[1]
            .url
            .ends_with("strata-engine-0.1.93-windows-x86_64-cuda-cuda13.tar.gz"),
        "{}",
        parts[1].url
    );
}

#[test]
fn a_control_that_is_not_newer_or_that_the_install_does_not_state_is_no_offer() {
    let temp = TempDir::new("feed-release-control-none");
    let (feed, paths) = feed(&temp, ProductPlatform::Windows);
    let installed = managed(&temp, "strata", "0.1.93", "0.1.93-cuda13");
    // The Control of the pin, which is what the install states: nothing newer is there.
    let same = strata_document("0.1.93", "0.1.93");
    storage::write_json_atomic(&document_path(&paths), &same).expect("the document");
    write_bundle(&temp, "0.1.93-cuda13", "0.1.93");
    assert!(
        feed.reads()
            .newer(BackendKind::Strata, &installed)
            .is_none(),
        "the Control of the pin is not newer than the pin"
    );
    // A newer Control, and an install that states none: nothing is claimed of a version nobody read.
    let newer_control = strata_document("0.1.94", "0.1.93");
    storage::write_json_atomic(&document_path(&paths), &newer_control).expect("the document");
    std::fs::remove_file(temp.join("runtimes/strata/0.1.93-cuda13/BUNDLE.json"))
        .expect("the record is gone");
    assert!(
        feed.reads()
            .newer(BackendKind::Strata, &installed)
            .is_none(),
        "without the record of the installed Control nothing is offered"
    );
    // A Control the install already has is none either.
    write_bundle(&temp, "0.1.93-cuda13", "0.1.95");
    assert!(
        feed.reads()
            .newer(BackendKind::Strata, &installed)
            .is_none(),
        "a Control older than the installed one is no offer"
    );
}

#[test]
fn a_check_that_finds_the_same_newest_releases_reads_the_lists_and_nothing_else() {
    // No answer but the lists: the engines whose newest release is the one the
    // document was read from are not read again, which is what lets a click ask for a check.
    let api_server = serve_once(vec![
        http_ok(&format!(
            r#"[{{"tag_name": "v0.7.3", "draft": false, "prerelease": false, "assets": [
  {{"id": 1, "name": "basalt-v0.7.3-windows-x64.zip", "digest": "sha256:{basalt}", "size": 80145993,
    "browser_download_url": "https://github.com/jesdga95/basalt/releases/download/v0.7.3/basalt-v0.7.3-windows-x64.zip"}}
]}}]"#,
            basalt = hex64('a'),
        )),
        http_ok("[]"),
        http_ok(r#"[{"tag_name": "v0.3.0", "draft": false, "prerelease": false, "assets": []}]"#),
    ]);
    let client = GitHubApi::loopback(api_server.port);
    let previous = ReleasesDocument {
        checked_ms: 1,
        engines: BTreeMap::from([
            (
                "basalt".to_owned(),
                engine_release("0.7.3", "basalt-v0.7.3-windows-x64.zip", "v0.7.3"),
            ),
            ("strata".to_owned(), strata_release("0.1.79", "0.1.74")),
        ]),
        refused: None,
    };
    let found = check(
        &client,
        &ProductPlatform::Windows,
        |_| true,
        Some(&previous),
    )
    .expect("the document");
    assert_eq!(
        found.engines, previous.engines,
        "what the last check read is what this one answers"
    );
    assert!(
        found.checked_ms > previous.checked_ms,
        "and it is a new check"
    );
}

#[test]
fn a_document_whose_digest_is_no_digest_pins_nothing() {
    let temp = TempDir::new("feed-release-document");
    let paths = ProductPaths::from_root(temp.join("app"));
    let mut release = engine_release("0.7.3", "basalt-v0.7.3-windows-x64.zip", "v0.7.3");
    if let Some(build) = release.engines.get_mut("") {
        build.file.sha256 = "not a digest".to_owned();
    }
    let found = document(release);
    storage::write_json_atomic(&document_path(&paths), &found).expect("the document");
    let read = read_document(&document_path(&paths)).expect("the document");
    assert!(
        read.engines.is_empty(),
        "a file that no digest pins is no file"
    );
}

// --- the round trip -----------------------------------------------------------------------------------

/// The feed of Strata as its release publishes it: the Control bundle of the platform and the
/// engine package of the CUDA builds, the engine one living in an older release.
fn strata_feed_json() -> String {
    format!(
        r#"{{
  "control": {{"version": "0.1.79", "packages": [
    {{"platform": "windows-x86_64", "url": "strata-control-0.1.79-windows-x86_64.zip",
      "sha256": "{control}", "size": 63667055}}
  ]}},
  "engine": {{"packages": [
    {{"version": "0.1.74", "platform": "windows-x86_64", "backend": "cuda", "variant": "cuda13",
      "url": "https://github.com/Niko1221/Strata/releases/download/v0.2.9/strata-engine-0.1.74-windows-x86_64-cuda-cuda13.tar.gz",
      "sha256": "{engine}", "size": 513439435}}
  ]}}
}}"#,
        control = hex64('b'),
        engine = hex64('c'),
    )
}

/// The release that carries the engine package of Strata, with the digest the feed states.
fn strata_engine_release_json() -> String {
    format!(
        r#"{{"tag_name": "v0.2.9", "draft": false, "prerelease": false, "assets": [
  {{"id": 1, "name": "strata-engine-0.1.74-windows-x86_64-cuda-cuda13.tar.gz",
    "digest": "sha256:{engine}", "size": 513439435,
    "browser_download_url": "https://github.com/Niko1221/Strata/releases/download/v0.2.9/strata-engine-0.1.74-windows-x86_64-cuda-cuda13.tar.gz"}}
]}}"#,
        engine = hex64('c'),
    )
}

#[test]
fn the_check_reads_the_releases_of_every_engine_and_the_feed_of_strata() {
    // The feed of Strata answers on its own port, so its address is in the answer of the API
    // before it is served.
    let feed_server = serve_once(vec![http_ok(&strata_feed_json())]);
    let api_server = serve_once(vec![
        // the releases of Basalt
        http_ok(&format!(
            r#"[{{"tag_name": "v0.7.3", "draft": false, "prerelease": false, "assets": [
  {{"id": 1, "name": "basalt-v0.7.3-windows-x64.zip", "digest": "sha256:{basalt}", "size": 80145993,
    "browser_download_url": "https://github.com/jesdga95/basalt/releases/download/v0.7.3/basalt-v0.7.3-windows-x64.zip"}}
]}}]"#,
            basalt = hex64('a'),
        )),
        // the releases of NInfer
        http_ok("[]"),
        // the releases of Strata, whose newest release carries the feed of the release and
        // the Control bundle the feed names
        http_ok(&format!(
            r#"[{{"tag_name": "v0.3.0", "draft": false, "prerelease": false, "assets": [
  {{"id": 1, "name": "strata-feed.json", "digest": "sha256:{feed}", "size": 4096,
    "browser_download_url": "http://127.0.0.1:{port}/strata-feed.json"}},
  {{"id": 2, "name": "strata-control-0.1.79-windows-x86_64.zip", "digest": "sha256:{control}", "size": 63667055,
    "browser_download_url": "https://github.com/Niko1221/Strata/releases/download/v0.3.0/strata-control-0.1.79-windows-x86_64.zip"}}
]}}]"#,
            feed = hex64('d'),
            control = hex64('b'),
            port = feed_server.port,
        )),
        // the release that carries the engine package
        http_ok(&strata_engine_release_json()),
    ]);
    let client = GitHubApi::loopback(api_server.port);
    let found = check(&client, &ProductPlatform::Windows, |_| true, None).expect("the document");
    let basalt = found.engines.get("basalt").expect("the release of Basalt");
    assert_eq!(
        basalt.engines.get("").expect("the one build").version,
        "0.7.3"
    );
    let strata = found.engines.get("strata").expect("the release of Strata");
    let engine = strata.engines.get("cuda13").expect("the CUDA 13 build");
    assert_eq!(engine.version, "0.1.74");
    assert_eq!(engine.file.tag, "v0.2.9");
    assert_eq!(engine.file.sha256, hex64('c'));
    let control = strata.control.as_ref().expect("the Control bundle");
    assert_eq!(control.name, "strata-control-0.1.79-windows-x86_64.zip");
    assert_eq!(control.sha256, hex64('b'));
    assert!(
        !found.engines.contains_key("ninfer"),
        "the repository of NInfer published no release with a file of its own"
    );
}

/// The releases of Strata whose newest one carries its feed, its Control and its engine package.
fn strata_own_releases_json(port: u16, engine_digest: &str) -> String {
    format!(
        r#"[{{"tag_name": "v0.3.1", "draft": false, "prerelease": false, "assets": [
  {{"id": 1, "name": "strata-feed.json", "digest": "sha256:{feed}", "size": 4096,
    "browser_download_url": "http://127.0.0.1:{port}/strata-feed.json"}},
  {{"id": 2, "name": "strata-control-0.1.79-windows-x86_64.zip", "digest": "sha256:{control}", "size": 63667055,
    "browser_download_url": "https://github.com/Niko1221/Strata/releases/download/v0.3.1/strata-control-0.1.79-windows-x86_64.zip"}},
  {{"id": 3, "name": "strata-engine-0.1.74-windows-x86_64-cuda-cuda13.tar.gz", "digest": "sha256:{engine_digest}", "size": 513439435,
    "browser_download_url": "https://github.com/Niko1221/Strata/releases/download/v0.3.1/strata-engine-0.1.74-windows-x86_64-cuda-cuda13.tar.gz"}}
]}}]"#,
        feed = hex64('d'),
        control = hex64('b'),
    )
}

/// The feed of Strata that names the engine package by its file alone (v0.2.41 does).
fn strata_own_feed_json() -> String {
    strata_feed_json().replace(
        "https://github.com/Niko1221/Strata/releases/download/v0.2.9/",
        "",
    )
}

fn basalt_releases_json() -> String {
    format!(
        r#"[{{"tag_name": "v0.7.3", "draft": false, "prerelease": false, "assets": [
  {{"id": 1, "name": "basalt-v0.7.3-windows-x64.zip", "digest": "sha256:{basalt}", "size": 80145993,
    "browser_download_url": "https://github.com/jesdga95/basalt/releases/download/v0.7.3/basalt-v0.7.3-windows-x64.zip"}}
]}}]"#,
        basalt = hex64('a'),
    )
}

#[test]
fn a_package_named_by_its_file_alone_is_in_the_release_of_the_feed() {
    let feed_server = serve_once(vec![http_ok(&strata_own_feed_json())]);
    let api_server = serve_once(vec![
        http_ok(&basalt_releases_json()),
        http_ok("[]"),
        http_ok(&strata_own_releases_json(feed_server.port, &hex64('c'))),
        // PolyStrata, Edge0, vLLM, and FreeToken with its rolling release.
        http_ok("[]"),
        http_ok("[]"),
        http_ok("[]"),
        http_ok("[]"),
        http_ok(r#"{"tag_name": "beta", "assets": []}"#),
    ]);
    let client = GitHubApi::loopback(api_server.port);
    let found = check(&client, &ProductPlatform::Windows, |_| true, None).expect("the document");
    assert_eq!(found.refused, None);
    let engine = &found.engines["strata"].engines["cuda13"];
    assert_eq!(engine.file.tag, "v0.3.1");
    assert_eq!(
        engine.file.name,
        "strata-engine-0.1.74-windows-x86_64-cuda-cuda13.tar.gz"
    );
}

#[test]
fn an_engine_whose_release_cannot_be_read_hides_no_other_and_keeps_its_last_answer() {
    let feed_server = serve_once(vec![http_ok(&strata_own_feed_json())]);
    let api_server = serve_once(vec![
        http_ok(&basalt_releases_json()),
        http_ok("[]"),
        // The feed states another digest than this release publishes.
        http_ok(&strata_own_releases_json(feed_server.port, &hex64('e'))),
    ]);
    let client = GitHubApi::loopback(api_server.port);
    let previous = strata_document("0.1.78", "0.1.73");
    let found = check(
        &client,
        &ProductPlatform::Windows,
        |_| true,
        Some(&previous),
    )
    .expect("the document");
    assert!(found.engines.contains_key("basalt"), "Basalt is answered");
    assert_eq!(found.engines["strata"], previous.engines["strata"]);
    let words = found.refused.expect("the words of the refusal");
    assert!(words.starts_with("strata: "), "{words}");
}

#[test]
fn a_check_that_reaches_nobody_is_refused_and_writes_no_document() {
    let previous = strata_document("0.1.78", "0.1.73");
    let nobody = GitHubApi::loopback(1);
    check(
        &nobody,
        &ProductPlatform::Windows,
        |_| true,
        Some(&previous),
    )
    .expect_err("nothing was looked up");
    // Where no engine is installed nobody is asked, and what is known stays.
    let kept = check(
        &nobody,
        &ProductPlatform::Windows,
        |_| false,
        Some(&previous),
    );
    assert_eq!(kept.expect("the document").engines, previous.engines);
}

#[test]
fn a_feed_of_strata_that_names_another_digest_than_the_release_is_refused() {
    let feed_server = serve_once(vec![http_ok(&strata_feed_json())]);
    let api_server = serve_once(vec![http_ok(
        &strata_engine_release_json().replace(&hex64('c'), &hex64('e')),
    )]);
    let client = GitHubApi::loopback(api_server.port);
    let releases = vec![release(
        "v0.3.0",
        vec![AssetJson {
            name: "strata-feed.json".to_owned(),
            digest: Some(digest('d')),
            size: Some(4096),
            browser_download_url: format!("http://127.0.0.1:{}/strata-feed.json", feed_server.port),
        }],
    )];
    let error = strata(&client, &ProductPlatform::Windows, &releases).expect_err("the refusal");
    assert!(
        matches!(error, super::FeedError::Malformed { .. }),
        "{error}"
    );
}

#[test]
fn a_document_that_names_no_version_or_carries_a_path_is_left_out() {
    let temp = TempDir::new("feed-release-document-names");
    let paths = ProductPaths::from_root(temp.join("app"));
    for (version, name, tag) in [
        ("not a version", "basalt-v0.7.3-windows-x64.zip", "v0.7.3"),
        ("0.7.3", "../other/basalt.zip", "v0.7.3"),
        ("0.7.3", "basalt-v0.7.3-windows-x64.zip", "../../other"),
    ] {
        let mut release = engine_release(version, name, tag);
        if let Some(build) = release.engines.get_mut("") {
            build.file.name = name.to_owned();
            build.file.tag = tag.to_owned();
        }
        let found = document(release);
        storage::write_json_atomic(&document_path(&paths), &found).expect("the document");
        let read = read_document(&document_path(&paths)).expect("the document");
        assert!(
            read.engines.is_empty(),
            "{version} {name} {tag} names no release of this product"
        );
    }
}

/// The check against the real GitHub: what the product finds today, asked for by name. It is
/// outside the gate: it asks the network, and the gate must not.
#[test]
#[ignore = "asks GitHub"]
fn the_check_reads_the_real_releases() {
    let client = GitHubApi::github().expect("the client");
    let found = check(&client, &ProductPlatform::Windows, |_| true, None).expect("the document");
    for (kind, release) in &found.engines {
        println!("{kind}: {} ({})", release.tag, release.engines.len());
        for (build, engine) in &release.engines {
            println!(
                "  {build}: {} {} ({} bytes)",
                engine.version,
                engine.file.name,
                engine.file.bytes.unwrap_or_default()
            );
        }
        if let Some(control) = &release.control {
            println!(
                "  control: {} ({} bytes)",
                control.name,
                control.bytes.unwrap_or_default()
            );
        }
    }
    assert!(
        found.engines.contains_key("basalt"),
        "the releases of Basalt are read"
    );
}

/// The path of the document a check writes, as the service writes it.
#[test]
fn the_document_lives_below_the_feeds_folder_of_the_data_root() {
    let paths = ProductPaths::from_root(PathBuf::from("app"));
    assert_eq!(
        document_path(&paths),
        paths.feeds.join("releases.json"),
        "the document of the release archives"
    );
}
