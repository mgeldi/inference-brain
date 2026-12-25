//! The llama.cpp release feed: GitHub's answers parsed, the host rule judged, the build text
//! checked, and the offer a document on disk makes. Nothing here asks GitHub: the HTTP of a check
//! runs against a loopback server the test stands, the production host rule is judged as the pure
//! function it is, and the offer is read from a synthetic document written by hand.

use super::FeedError;
use super::ReleaseFeed;
use super::github::{GitHubApi, Target};
use super::llama::{
    CachedLlamaFeed, FeedAsset, FeedDocument, check, document_path, parse_build, parse_build_text,
    parse_latest, read_document,
};
use crate::backend_kind::BackendKind;
use crate::clock;
use crate::product::recipes;
use crate::product::types::{ProductPlatform, RuntimeOwnership, RuntimeRegistration};
use crate::product::{InstallSource, ProductPaths, storage};
use crate::testkit::{TempDir, http_ok, serve_once};
use std::path::PathBuf;

/// A digest of the shape GitHub publishes: `sha256:` and 64 hex characters.
fn digest(fill: char) -> String {
    format!("sha256:{}", hex64(fill))
}

/// 64 hex characters, all `fill`.
fn hex64(fill: char) -> String {
    fill.to_string().repeat(64)
}

/// One asset of a release as the API's JSON writes it: `digest` is the whole `sha256:<hex>` text,
/// and `None` is the field GitHub leaves out.
fn asset_json(name: &str, digest: Option<&str>, size: u64) -> String {
    let digest = digest.map_or_else(|| "null".to_owned(), |value| format!("\"{value}\""));
    format!(
        "{{\"id\": 1, \"name\": \"{name}\", \"digest\": {digest}, \"size\": {size}, \
         \"browser_download_url\": \"https://github.com/ggml-org/llama.cpp/releases/download/b99000/{name}\"}}"
    )
}

/// One asset of a release with **no** `size` field, at an address of `url`'s own.
fn asset_without_size(name: &str, url: &str) -> String {
    format!(
        "{{\"id\": 1, \"name\": \"{name}\", \"digest\": \"{}\", \"browser_download_url\": \"{url}\"}}",
        digest('a')
    )
}

/// The `/releases/latest` answer of the stable release `v0.9.0`, whose only asset is the tag file
/// at `tag_url`.
fn latest_json(tag_url: &str) -> String {
    format!(
        "{{\"tag_name\": \"v0.9.0\", \"name\": \"v0.9.0\", \"draft\": false, \"prerelease\": false, \
         \"assets\": [{{\"id\": 1, \"name\": \"nightly-tag.txt\", \"digest\": \"{}\", \"size\": 7, \
         \"browser_download_url\": \"{tag_url}\"}}]}}",
        digest('f')
    )
}

/// The `/releases/tags/b99000` answer carrying `assets`. A nightly build **is** a prerelease, and
/// the build answer is not judged on that.
fn build_json(assets: &[String]) -> String {
    format!(
        "{{\"tag_name\": \"b99000\", \"draft\": false, \"prerelease\": true, \"assets\": [{}]}}",
        assets.join(", ")
    )
}

/// A `302` to `location`, with no body.
fn redirect(location: &str) -> Vec<u8> {
    format!(
        "HTTP/1.1 302 Found\r\nLocation: {location}\r\nContent-Length: 0\r\n\
         Connection: close\r\n\r\n"
    )
    .into_bytes()
}

/// An answer with `status` and no body.
fn status_answer(code: u16, text: &str) -> Vec<u8> {
    format!("HTTP/1.1 {code} {text}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").into_bytes()
}

/// The request lines the server `server` was sent, one per request, in order.
fn request_lines(server: &crate::testkit::LocalServer) -> Vec<String> {
    server
        .requests()
        .iter()
        .map(|request| {
            String::from_utf8_lossy(request)
                .lines()
                .next()
                .unwrap_or_default()
                .to_owned()
        })
        .collect()
}

/// The whole head of every request, lowercased, so a header reads the way the client sends it.
fn heads(server: &crate::testkit::LocalServer) -> String {
    server
        .requests()
        .iter()
        .map(|request| String::from_utf8_lossy(request).to_lowercase())
        .collect::<Vec<_>>()
        .join("\n")
}

/// The URL of `text`, as the client parses it before the rule judges it.
fn url_of(text: &str) -> reqwest::Url {
    GitHubApi::absolute(text).expect("a URL the rule can judge")
}

// --- the parse of the two API answers ----------------------------------------------------------------

#[test]
fn a_stable_release_is_read_with_the_tag_file_it_points_at() {
    let url = "https://github.com/ggml-org/llama.cpp/releases/download/v0.9.0/nightly-tag.txt";
    let release = parse_latest(latest_json(url).as_bytes()).expect("a stable release");
    assert_eq!(release.version, "v0.9.0");
    assert_eq!(release.tag_url, url);
}

#[test]
fn a_draft_or_a_prerelease_is_never_a_stable_release() {
    let base = latest_json("https://github.com/x/nightly-tag.txt");
    for flags in [
        "\"draft\": true, \"prerelease\": false",
        "\"draft\": false, \"prerelease\": true",
    ] {
        let text = base.replace("\"draft\": false, \"prerelease\": false", flags);
        assert!(
            matches!(
                parse_latest(text.as_bytes()),
                Err(FeedError::NotStable { .. })
            ),
            "{flags}"
        );
    }
}

#[test]
fn a_tag_that_names_no_stable_version_is_refused() {
    let text = latest_json("https://github.com/x/nightly-tag.txt")
        .replace("\"tag_name\": \"v0.9.0\"", "\"tag_name\": \"b99000\"");
    assert!(
        matches!(
            parse_latest(text.as_bytes()),
            Err(FeedError::NotStable { .. })
        ),
        "{text}"
    );
}

#[test]
fn a_stable_release_without_the_tag_file_is_refused() {
    let text = latest_json("https://github.com/x/nightly-tag.txt")
        .replace("nightly-tag.txt", "source.zip");
    assert!(
        matches!(
            parse_latest(text.as_bytes()),
            Err(FeedError::Malformed { detail }) if detail.contains("nightly-tag.txt")
        ),
        "{text}"
    );
}

#[test]
fn a_tag_file_that_names_no_url_is_refused() {
    let text =
        latest_json("https://github.com/x/nightly-tag.txt").replace("browser_download_url", "url");
    assert!(matches!(
        parse_latest(text.as_bytes()),
        Err(FeedError::Malformed { .. })
    ));
}

#[test]
fn an_answer_that_is_not_json_is_malformed() {
    assert!(matches!(
        parse_latest(b"<html>nope</html>"),
        Err(FeedError::Malformed { .. })
    ));
    assert!(matches!(
        parse_build(b"", "b99000"),
        Err(FeedError::Malformed { .. })
    ));
}

#[test]
fn the_tag_file_holds_one_build_number_and_nothing_else() {
    for good in ["b99000", " b99000\r\n", "b1", "b1234567"] {
        assert!(
            parse_build_text(good.as_bytes()).is_ok(),
            "accepted: {good:?}"
        );
    }
    // The text is trimmed, so the build the file names is what the feed states.
    assert_eq!(
        parse_build_text(b"  b99000\n").expect("a build number"),
        "b99000"
    );
}

#[test]
fn a_build_text_that_is_not_one_build_number_is_refused() {
    let long = "b99000".to_owned() + &" ".repeat(70);
    for bad in [
        "",
        "   ",
        "12100",
        "b",
        "b12345678",
        "v0.9.0",
        "b99000 extra",
        long.as_str(),
        "x".repeat(65).as_str(),
    ] {
        assert!(
            matches!(
                parse_build_text(bad.as_bytes()),
                Err(FeedError::Malformed { .. })
            ),
            "refused: {bad:?}"
        );
    }
}

#[test]
fn an_asset_is_kept_only_when_it_carries_a_sha256_digest() {
    let assets = [
        asset_json(
            "llama-b99000-bin-ubuntu-cuda-13.5-x64.tar.gz",
            Some(&digest('a')),
            163_957_335,
        ),
        asset_json(
            "llama-b99000-bin-ubuntu-x64.tar.gz",
            Some(&digest('b')),
            22_686_210,
        ),
        // No digest at all, a digest of another algorithm, and a short one: none pins the file.
        asset_json(
            "llama-b99000-bin-ubuntu-vulkan-x64.tar.gz",
            None,
            35_474_467,
        ),
        asset_json(
            "llama-b99000-bin-ubuntu-rocm-10.0-x64.tar.gz",
            Some(&format!("sha512:{}", hex64('c'))),
            251_572_351,
        ),
        asset_json(
            "llama-b99000-bin-win-cpu-x64.zip",
            Some("sha256:deadbeef"),
            24_407_745,
        ),
    ];
    let kept = parse_build(build_json(&assets).as_bytes(), "b99000").expect("the build");
    assert_eq!(kept.build, "b99000");
    let names: Vec<&str> = kept
        .assets
        .iter()
        .map(|asset| asset.name.as_str())
        .collect();
    assert_eq!(
        names,
        [
            "llama-b99000-bin-ubuntu-cuda-13.5-x64.tar.gz",
            "llama-b99000-bin-ubuntu-x64.tar.gz"
        ]
    );
    let cuda = &kept.assets[0];
    assert_eq!(cuda.sha256, hex64('a'));
    assert_eq!(cuda.size, Some(163_957_335));
    assert_eq!(
        cuda.url,
        "https://github.com/ggml-org/llama.cpp/releases/download/b99000/llama-b99000-bin-ubuntu-cuda-13.5-x64.tar.gz"
    );
}

#[test]
fn a_file_that_states_no_size_is_kept_as_one_of_unknown_size() {
    // GitHub's answer carries a size; a document that does not must leave the plan's download
    // unstated, and the dialog says so — it must not call an unstated size zero bytes.
    let assets = [asset_without_size(
        "llama-b99000-bin-ubuntu-cuda-13.5-x64.tar.gz",
        "https://github.com/ggml-org/llama.cpp/releases/download/b99000/llama-b99000-bin-ubuntu-cuda-13.5-x64.tar.gz",
    )];
    let kept = parse_build(build_json(&assets).as_bytes(), "b99000").expect("the build");
    assert_eq!(kept.assets.len(), 1);
    assert_eq!(kept.assets[0].size, None);
}

#[test]
fn a_build_answer_that_names_another_build_is_refused() {
    let text = build_json(&[asset_json(
        "llama-b99000-bin-ubuntu-cuda-13.5-x64.tar.gz",
        Some(&digest('a')),
        1,
    )])
    .replace("\"tag_name\": \"b99000\"", "\"tag_name\": \"b99999\"");
    assert!(
        matches!(
            parse_build(text.as_bytes(), "b99000"),
            Err(FeedError::Malformed { detail }) if detail.contains("b99999")
        ),
        "{text}"
    );
}

// --- the production host rule, judged as the pure function it is ---------------------------------------

#[test]
fn the_production_rule_answers_to_the_four_hosts_and_to_nothing_else() {
    let client = GitHubApi::guarded("https://api.github.com");
    let allowed = [
        (
            "https://api.github.com/repos/ggml-org/llama.cpp/releases/latest",
            Target::Api,
        ),
        (
            "https://api.github.com:443/repos/ggml-org/llama.cpp/releases/latest",
            Target::Api,
        ),
        ("https://API.GitHub.com./repos/x", Target::Api),
        (
            "https://github.com/ggml-org/llama.cpp/releases/download/v0.9.0/nightly-tag.txt",
            Target::Release,
        ),
        (
            "https://release-assets.githubusercontent.com/asset/nightly-tag.txt",
            Target::ReleaseHop,
        ),
        (
            "https://objects.githubusercontent.com/asset/nightly-tag.txt",
            Target::ReleaseHop,
        ),
    ];
    for (text, target) in allowed {
        assert!(
            client.allows(&url_of(text), target),
            "{text} as {target:?} is the feed's own host"
        );
    }
    let refused = [
        ("http://api.github.com/repos/x", Target::Api),
        ("https://api.github.com:8443/repos/x", Target::Api),
        ("https://evilgithub.com/x", Target::Release),
        ("https://github.com.evil.example/x", Target::Release),
        ("https://api.github.com.evil.example/x", Target::Api),
        (
            "https://objects.githubusercontent.com/nightly-tag.txt",
            Target::Release,
        ),
        ("https://github.com/asset", Target::ReleaseHop),
        ("https://140.82.121.10/x", Target::Api),
        ("ftp://github.com/x", Target::Release),
        ("https://github.com/x", Target::ReleaseHop),
    ];
    for (text, target) in refused {
        assert!(
            !client.allows(&url_of(text), target),
            "{text} as {target:?} is not a host the feed asks"
        );
    }
    // A user info part is refused on the feed's own hosts. The `@` is assembled at runtime so the
    // repository's privacy gate does not read these fixtures as an e-mail address.
    for (host, target) in [
        ("github.com", Target::Release),
        ("api.github.com", Target::Api),
    ] {
        let with_user = format!("https://user:secret{at}{host}/x", at = '@');
        assert!(
            !client.allows(&url_of(&with_user), target),
            "{with_user} carries a user info part"
        );
    }
}

#[test]
fn the_loopback_rule_answers_the_loopback_only() {
    let client = GitHubApi::loopback(8080);
    assert!(client.allows(
        &url_of("http://127.0.0.1:8080/releases/latest"),
        Target::Api
    ));
    assert!(client.allows(&url_of("http://localhost:8080/x"), Target::Release));
    for text in [
        "http://127.0.0.1/releases/latest",
        "https://127.0.0.1:8080/x",
        "http://api.github.com/repos/x",
        "http://127.0.0.1.evil.example/x",
    ] {
        assert!(!client.allows(&url_of(text), Target::Api), "{text}");
    }
}

// --- what a document on disk offers -------------------------------------------------------------------

/// The paths of a data root of this test's own.
fn paths(temp: &TempDir) -> ProductPaths {
    ProductPaths::from_root(temp.join("app"))
}

/// The feed of `temp`'s data root, on Linux, as `Sources::system` builds it.
fn feed(temp: &TempDir) -> CachedLlamaFeed {
    CachedLlamaFeed::new(paths(temp), ProductPlatform::Linux)
}

/// The registration of a build the product installed in the folder `folder`, whose backend library
/// is `library`: the way `engine_facts::compute` knows which build it is.
fn managed(temp: &TempDir, version: &str, folder: &str, library: &str) -> RuntimeRegistration {
    let rel = format!("runtimes/llama-cpp/{folder}");
    temp.write(format!("{rel}/{library}"), b"not a library\n");
    let program = temp.write(
        format!("{rel}/llama-server"),
        b"usage: llama-server --ctx-size N\n",
    );
    RuntimeRegistration {
        id: "llama-cpp".to_owned(),
        backend: BackendKind::LlamaCpp.as_str().to_owned(),
        label: format!("llama.cpp ({version})"),
        version: version.to_owned(),
        program,
        runtime_dir: Some(temp.join(rel)),
        ownership: RuntimeOwnership::Managed,
        source: None,
        integrity: None,
        previous: Vec::new(),
    }
}

/// The registration of an engine the feed has no files for.
fn vllm(temp: &TempDir) -> RuntimeRegistration {
    let program = temp.write("bin/vllm", b"#!/bin/sh\n");
    RuntimeRegistration {
        id: "vllm".to_owned(),
        backend: BackendKind::Vllm.as_str().to_owned(),
        label: "vLLM".to_owned(),
        version: "0.30.0".to_owned(),
        program,
        runtime_dir: None,
        ownership: RuntimeOwnership::Managed,
        source: None,
        integrity: None,
        previous: Vec::new(),
    }
}

/// The file `name` of a build, pinned by a synthetic digest and sized as the release states, served
/// from `host`.
fn asset(name: &str, fill: char, size: u64, host: &str) -> FeedAsset {
    FeedAsset {
        name: name.to_owned(),
        sha256: hex64(fill),
        size: Some(size),
        url: format!("https://{host}/ggml-org/llama.cpp/releases/download/b99000/{name}"),
    }
}

/// The document of the stable release `v0.9.0` standing for `build`, carrying `assets`.
fn write_document(root: &ProductPaths, build: &str, assets: Vec<FeedAsset>) {
    storage::write_json_atomic(
        &document_path(root),
        &FeedDocument {
            checked_ms: 1,
            stable_version: "v0.9.0".to_owned(),
            build: build.to_owned(),
            assets,
        },
    )
    .expect("the feed document");
}

/// The release file of the CUDA 13.5 build of `b99000`, as the recipe names it.
const CUDA_13_5: &str = "llama-b99000-bin-ubuntu-cuda-13.5-x64.tar.gz";
/// The release file of the processor build of `b99000`.
const CPU: &str = "llama-b99000-bin-ubuntu-x64.tar.gz";
/// Where the recipe says a release file is, for this build and name.
fn recipe_url(name: &str) -> String {
    format!("https://github.com/ggml-org/llama.cpp/releases/download/b99000/{name}")
}

#[test]
fn a_managed_cuda_build_is_offered_the_newest_stable_build_of_its_variant() {
    let temp = TempDir::new("llama-feed-cuda-offer");
    let root = paths(&temp);
    // The folder an install of the former pin made: its key `cuda-13.4` still reads as the CUDA 13
    // build, which is offered the file the release names for it now.
    let installed = managed(&temp, "b11960", "b11960-cuda-13.4", "libggml-cuda.so");
    write_document(
        &root,
        "b99000",
        vec![
            asset(CPU, 'b', 22_686_210, "github.com"),
            asset(CUDA_13_5, 'a', 163_957_335, "github.com"),
        ],
    );
    let feed = feed(&temp);
    let reads = feed.reads();
    let offer = reads
        .newer(BackendKind::LlamaCpp, &installed)
        .expect("the offer of b99000");
    assert_eq!(offer.version, "b99000");
    assert_eq!(
        offer.plan.id, "llama-cpp",
        "the plan files over the registration"
    );
    assert_eq!(offer.plan.backend, "llama-cpp");
    assert_eq!(
        offer.plan.version, "b99000",
        "the version the document names"
    );
    assert_eq!(offer.plan.variant.as_deref(), Some("cuda-13.5"));
    assert_eq!(offer.plan.folder(), "b99000-cuda-13.5");
    assert_eq!(offer.plan.platform, ProductPlatform::Linux);
    assert_eq!(offer.plan.architecture, std::env::consts::ARCH);
    // I6: the label is the recipe's own shape. That the build is not tried is said by the
    // verification of the facts, and worded by the window — never baked into a stored name.
    assert_eq!(offer.plan.label, "llama.cpp cuda-13.5 (b99000)");
    assert!(
        !offer.plan.label.contains("not tested"),
        "{}",
        offer.plan.label
    );
    let InstallSource::Archive {
        url,
        sha256,
        executable,
        strip_components,
        ..
    } = offer.plan.source
    else {
        panic!("an archive plan: {:?}", offer.plan.source);
    };
    assert_eq!(url, recipe_url(CUDA_13_5), "the recipe's own address");
    assert_eq!(sha256, hex64('a'), "the digest is the document's");
    assert_eq!(executable, PathBuf::from("llama-server"));
    assert_eq!(strip_components, 1, "the Linux layout of the recipe");
    assert_eq!(offer.plan.known_download_bytes, Some(163_957_335));
}

#[test]
fn a_windows_cuda_update_needs_the_build_and_its_dll_archive_from_the_release() {
    let temp = TempDir::new("llama-feed-windows-cuda");
    let root = paths(&temp);
    let installed = managed(&temp, "b11960", "b11960-cuda-13.4", "ggml-cuda.dll");
    let engine = asset(
        "llama-b99000-bin-win-cuda-13.5-x64.zip",
        'a',
        100,
        "github.com",
    );
    let dlls = asset(
        "cudart-llama-bin-win-cuda-13.5-x64.zip",
        'b',
        200,
        "github.com",
    );
    let feed = CachedLlamaFeed::new(root.clone(), ProductPlatform::Windows);
    write_document(&root, "b99000", vec![engine.clone()]);
    assert!(
        feed.reads()
            .newer(BackendKind::LlamaCpp, &installed)
            .is_none()
    );

    write_document(&root, "b99000", vec![engine, dlls.clone()]);
    let offer = feed
        .reads()
        .newer(BackendKind::LlamaCpp, &installed)
        .unwrap();
    assert_eq!(offer.plan.known_download_bytes, Some(300));
    let InstallSource::Archives { parts, .. } = offer.plan.source else {
        panic!("both release archives are required");
    };
    assert_eq!(parts[1].url, recipe_url(&dlls.name));
    assert_eq!(parts[1].sha256, dlls.sha256);
}

#[test]
fn a_release_with_another_cuda_minor_is_offered_and_another_major_is_not() {
    let temp = TempDir::new("llama-feed-cuda-minor");
    let root = paths(&temp);
    let installed = managed(&temp, "b11960", "b11960-cuda-13.4", "ggml-cuda.dll");
    let feed = CachedLlamaFeed::new(root.clone(), ProductPlatform::Windows);
    let release = |cuda: &str| {
        let build = format!("llama-b99000-bin-win-cuda-{cuda}-x64.zip");
        let dlls = format!("cudart-llama-bin-win-cuda-{cuda}-x64.zip");
        vec![
            asset(&build, 'a', 100, "github.com"),
            asset(&dlls, 'b', 200, "github.com"),
        ]
    };
    write_document(&root, "b99000", release("14.0"));
    assert!(
        feed.reads()
            .newer(BackendKind::LlamaCpp, &installed)
            .is_none()
    );

    write_document(&root, "b99000", release("13.9"));
    let offer = feed
        .reads()
        .newer(BackendKind::LlamaCpp, &installed)
        .expect("the same toolkit at a newer minor version");
    let InstallSource::Archives { parts, .. } = offer.plan.source else {
        panic!("both release archives are required");
    };
    let urls = parts.iter().map(|part| part.url.as_str());
    assert!(
        urls.eq(release("13.9")
            .iter()
            .map(|asset| recipe_url(&asset.name))
            .collect::<Vec<_>>())
    );
}

#[test]
fn a_cpu_build_is_offered_the_cpu_file_and_its_folder_is_the_build_alone() {
    let temp = TempDir::new("llama-feed-cpu-offer");
    let root = paths(&temp);
    let installed = managed(&temp, "b11960", "b11960", "llama-server-only");
    write_document(
        &root,
        "b99000",
        vec![asset(CPU, 'b', 22_686_210, "github.com")],
    );
    let feed = feed(&temp);
    let offer = feed
        .reads()
        .newer(BackendKind::LlamaCpp, &installed)
        .expect("the offer of the processor build");
    assert_eq!(offer.plan.variant.as_deref(), Some("cpu"));
    assert_eq!(offer.plan.folder(), "b99000", "as the recipe's folder rule");
    assert_eq!(offer.plan.label, "llama.cpp cpu (b99000)");
    let InstallSource::Archive { url, sha256, .. } = offer.plan.source else {
        panic!("an archive plan");
    };
    assert_eq!(url, recipe_url(CPU));
    assert_eq!(sha256, hex64('b'));
}

#[test]
fn a_file_that_states_no_size_offers_a_plan_that_states_no_size() {
    // The dialog says how big a download is from the plan's own `known_download_bytes`. A document
    // that names no size must leave it unstated — never a 0 the window would word as an empty file.
    let temp = TempDir::new("llama-feed-size-none");
    let root = paths(&temp);
    let installed = managed(&temp, "b11960", "b11960-cuda-13.4", "libggml-cuda.so");
    let mut unstated = asset(CUDA_13_5, 'a', 1, "github.com");
    unstated.size = None;
    write_document(&root, "b99000", vec![unstated]);
    let feed = feed(&temp);
    let offer = feed
        .reads()
        .newer(BackendKind::LlamaCpp, &installed)
        .expect("the size of a file does not decide whether it is offered");
    assert_eq!(
        offer.plan.known_download_bytes, None,
        "the plan states nothing"
    );
}

#[test]
fn a_document_naming_another_hosts_url_still_offers_the_recipes_address() {
    // The address a release named is a record; a plan is built from the recipe's own, so a
    // document that names another host cannot point an install at it.
    let temp = TempDir::new("llama-feed-foreign-url");
    let root = paths(&temp);
    let installed = managed(&temp, "b11960", "b11960-cuda-13.4", "libggml-cuda.so");
    write_document(
        &root,
        "b99000",
        vec![asset(CUDA_13_5, 'a', 1, "cdn.evil.example.org")],
    );
    let feed = feed(&temp);
    let offer = feed
        .reads()
        .newer(BackendKind::LlamaCpp, &installed)
        .expect("the offer stands on the name and the digest");
    let InstallSource::Archive { url, sha256, .. } = offer.plan.source else {
        panic!("an archive plan");
    };
    assert_eq!(
        url,
        recipe_url(CUDA_13_5),
        "the plan never reads the document's URL"
    );
    assert_eq!(sha256, hex64('a'), "and the bytes are pinned all the same");
    assert_eq!(
        read_document(&document_path(&root))
            .expect("the document")
            .assets[0]
            .url,
        "https://cdn.evil.example.org/ggml-org/llama.cpp/releases/download/b99000/llama-b99000-bin-ubuntu-cuda-13.5-x64.tar.gz",
        "the record of the answer stays as the answer wrote it"
    );
}

#[test]
fn an_asset_whose_digest_is_not_hex_is_read_as_no_file() {
    let temp = TempDir::new("llama-feed-bad-digest");
    let root = paths(&temp);
    let installed = managed(&temp, "b11960", "b11960-cuda-13.4", "libggml-cuda.so");
    let mut pinned = asset(CUDA_13_5, 'a', 1, "github.com");
    pinned.sha256 = "z".repeat(64);
    write_document(
        &root,
        "b99000",
        vec![pinned, asset(CPU, 'b', 1, "github.com")],
    );
    let kept = read_document(&document_path(&root))
        .expect("the document reads")
        .assets;
    assert_eq!(
        kept.iter()
            .map(|asset| asset.name.as_str())
            .collect::<Vec<_>>(),
        [CPU],
        "a digest that is not 64 hex characters is no digest, and that file is gone"
    );
    let feed = feed(&temp);
    assert!(
        feed.reads()
            .newer(BackendKind::LlamaCpp, &installed)
            .is_none(),
        "and no offer is made from it"
    );
}

#[test]
fn a_document_whose_build_is_not_a_build_number_reads_as_nothing() {
    let temp = TempDir::new("llama-feed-bad-build");
    let root = paths(&temp);
    write_document(&root, "nightly", vec![asset(CPU, 'b', 1, "github.com")]);
    assert!(read_document(&document_path(&root)).is_none());
}

#[test]
fn a_stable_release_below_the_nightly_pin_is_not_offered() {
    let temp = TempDir::new("llama-feed-pin");
    let root = paths(&temp);
    let installed = managed(&temp, "b13677", "b13677-cuda-13.5", "libggml-cuda.so");
    let feed = feed(&temp);
    // Today's real state: the newest stable release v1.2.0 stands for b13368, below the b13677
    // nightly the recipe pins for Mistral 5 Nano Preview.
    write_document(
        &root,
        "b13368",
        vec![asset(CUDA_13_5, 'a', 1, "github.com")],
    );
    assert!(
        feed.reads()
            .newer(BackendKind::LlamaCpp, &installed)
            .is_none(),
        "a stable release below the pin is not newer than anything tried"
    );
    // An older build than the pin is never an offer either.
    write_document(
        &root,
        "b11000",
        vec![asset(CUDA_13_5, 'a', 1, "github.com")],
    );
    assert!(
        feed.reads()
            .newer(BackendKind::LlamaCpp, &installed)
            .is_none()
    );
    // Nor is the stable release below the pin offered over an installed build older than the pin.
    let older = managed(&temp, "b11000", "b11000-cuda-13.4", "libggml-cuda.so");
    write_document(
        &root,
        "b13368",
        vec![asset(CUDA_13_5, 'a', 1, "github.com")],
    );
    assert!(feed.reads().newer(BackendKind::LlamaCpp, &older).is_none());
}

#[test]
fn a_build_at_the_pin_is_not_offered_over_an_older_installed_one() {
    let temp = TempDir::new("llama-feed-below-pin");
    let root = paths(&temp);
    // An installed build older than the pin: the pin itself is not "newer than anything tried".
    let installed = managed(&temp, "b11000", "b11000-cuda-13.4", "libggml-cuda.so");
    write_document(
        &root,
        "b13677",
        vec![asset(CUDA_13_5, 'a', 1, "github.com")],
    );
    assert!(
        feed(&temp)
            .reads()
            .newer(BackendKind::LlamaCpp, &installed)
            .is_none()
    );
}

#[test]
fn no_offer_when_the_installed_build_is_already_the_newest() {
    let temp = TempDir::new("llama-feed-latest");
    let root = paths(&temp);
    let installed = managed(&temp, "b99000", "b99000-cuda-13.5", "libggml-cuda.so");
    write_document(
        &root,
        "b99000",
        vec![asset(CUDA_13_5, 'a', 1, "github.com")],
    );
    assert!(
        feed(&temp)
            .reads()
            .newer(BackendKind::LlamaCpp, &installed)
            .is_none()
    );
}

#[test]
fn no_offer_when_the_build_has_no_file_for_the_installed_variant() {
    let temp = TempDir::new("llama-feed-no-asset");
    let root = paths(&temp);
    let installed = managed(&temp, "b11960", "b11960-cuda-13.4", "libggml-cuda.so");
    write_document(&root, "b99000", vec![asset(CPU, 'b', 1, "github.com")]);
    assert!(
        feed(&temp)
            .reads()
            .newer(BackendKind::LlamaCpp, &installed)
            .is_none()
    );
}

#[test]
fn no_offer_for_an_engine_the_feed_has_no_files_for() {
    let temp = TempDir::new("llama-feed-other-engine");
    let root = paths(&temp);
    write_document(
        &root,
        "b99000",
        vec![asset(CUDA_13_5, 'a', 1, "github.com")],
    );
    let feed = feed(&temp);
    let reads = feed.reads();
    assert!(reads.available, "the feed is there for llama.cpp");
    assert!(reads.newer(BackendKind::Vllm, &vllm(&temp)).is_none());
}

#[test]
fn a_registration_that_states_no_build_number_is_not_offered() {
    let temp = TempDir::new("llama-feed-odd-version");
    let root = paths(&temp);
    let installed = managed(&temp, "0.3.2", "b99000-cuda-13.5", "libggml-cuda.so");
    write_document(
        &root,
        "b99000",
        vec![asset(CUDA_13_5, 'a', 1, "github.com")],
    );
    assert!(
        feed(&temp)
            .reads()
            .newer(BackendKind::LlamaCpp, &installed)
            .is_none()
    );
}

// --- what the switch can offer: the product's rule, not a check that answered --------------------------

#[test]
fn the_feed_is_available_where_the_recipes_install_llama() {
    // The install recipes write llama.cpp release files for these systems, on this architecture.
    let x86 = std::env::consts::ARCH;
    assert!(recipes::llama_installable(
        &ProductPlatform::Linux,
        "x86_64"
    ));
    assert!(recipes::llama_installable(
        &ProductPlatform::Windows,
        "x86_64"
    ));
    assert!(!recipes::llama_installable(
        &ProductPlatform::Linux,
        "aarch64"
    ));
    assert!(!recipes::llama_installable(
        &ProductPlatform::Other,
        "x86_64"
    ));
    // A fresh data root, no document: the switch has a feed behind it, so the window can offer it.
    let temp = TempDir::new("llama-feed-available");
    let feed = feed(&temp);
    assert_eq!(
        feed.reads().available,
        recipes::llama_installable(&ProductPlatform::Linux, x86),
        "availability is the recipes' rule on this host's architecture"
    );
}

#[test]
fn no_document_offers_nothing_though_the_feed_is_available() {
    let temp = TempDir::new("llama-feed-absent");
    let installed = managed(&temp, "b11960", "b11960-cuda-13.4", "libggml-cuda.so");
    let feed = feed(&temp);
    let reads = feed.reads();
    assert!(
        reads.available,
        "the product installs llama.cpp here, switch on or off"
    );
    assert!(
        reads.newer(BackendKind::LlamaCpp, &installed).is_none(),
        "and there is no offer before the first check"
    );
    assert!(read_document(&document_path(&paths(&temp))).is_none());
}

#[test]
fn a_document_that_is_huge_or_broken_offers_nothing() {
    let temp = TempDir::new("llama-feed-bounded");
    let installed = managed(&temp, "b11960", "b11960-cuda-13.4", "libggml-cuda.so");
    temp.write("app/feeds/llama-cpp.json", vec![b'x'; 2 * 1024 * 1024]);
    let feed = feed(&temp);
    let reads = feed.reads();
    assert!(
        reads.available,
        "a document that cannot be read is not the feed's absence"
    );
    assert!(
        reads.newer(BackendKind::LlamaCpp, &installed).is_none(),
        "past the bound it is not read"
    );
    temp.write("app/feeds/llama-cpp.json", b"{\"tag_name\": 3");
    assert!(
        feed.reads()
            .newer(BackendKind::LlamaCpp, &installed)
            .is_none(),
        "one that does not parse is not the feed"
    );
}

#[test]
fn a_document_stamp_is_read_back_for_the_age_the_service_judges() {
    let temp = TempDir::new("llama-feed-stamp");
    let root = paths(&temp);
    let path = document_path(&root);
    write_document(
        &root,
        "b99000",
        vec![asset(CUDA_13_5, 'a', 1, "github.com")],
    );
    assert_eq!(
        read_document(&path).expect("the document").checked_ms,
        1,
        "the moment the check ended is the document's own"
    );
}

// --- the three requests of a check, against a loopback server -----------------------------------------

#[test]
fn a_check_asks_the_three_questions_and_answers_with_the_document() {
    // The tag file answers on its own port, so its URL is in the first answer before it is served.
    let tag_server = serve_once(vec![
        redirect("/download/nightly-tag.txt"),
        http_ok("b99000\n"),
    ]);
    let api_server = serve_once(vec![
        http_ok(&latest_json(&format!(
            "http://127.0.0.1:{}/nightly-tag.txt",
            tag_server.port
        ))),
        http_ok(&build_json(&[
            asset_json(CUDA_13_5, Some(&digest('a')), 163_957_335),
            asset_json("llama-b99000-bin-ubuntu-vulkan-x64.tar.gz", None, 1),
        ])),
    ]);
    let document = check(&GitHubApi::loopback(api_server.port), None).expect("the document");
    assert_eq!(document.stable_version, "v0.9.0");
    assert_eq!(document.build, "b99000");
    let names: Vec<&str> = document
        .assets
        .iter()
        .map(|asset| asset.name.as_str())
        .collect();
    assert_eq!(
        names,
        [CUDA_13_5],
        "only the pinned file of the build stays"
    );
    assert_eq!(document.assets[0].sha256, hex64('a'));
    assert_eq!(document.assets[0].size, Some(163_957_335));
    let now = clock::unix_ms();
    assert!(
        document.checked_ms >= now.saturating_sub(60_000) && document.checked_ms <= now,
        "the check stamps the moment it ended: {}",
        document.checked_ms
    );
    assert_eq!(
        request_lines(&api_server),
        [
            "GET /repos/ggml-org/llama.cpp/releases/latest HTTP/1.1",
            "GET /repos/ggml-org/llama.cpp/releases/tags/b99000 HTTP/1.1"
        ]
    );
    assert_eq!(
        request_lines(&tag_server),
        [
            "GET /nightly-tag.txt HTTP/1.1",
            "GET /download/nightly-tag.txt HTTP/1.1"
        ],
        "the one hop was followed"
    );
    let head = heads(&api_server);
    assert!(
        head.contains("accept: application/vnd.github+json"),
        "{head}"
    );
    assert!(
        head.contains(&format!(
            "user-agent: inference-brain/{}",
            env!("CARGO_PKG_VERSION")
        )),
        "{head}"
    );
    assert!(
        !head.contains("authorization") && !head.contains("cookie"),
        "no credential and no cookie travels: {head}"
    );
}

#[test]
fn a_hop_to_a_host_the_feed_does_not_speak_to_is_refused_and_never_asked() {
    let tag_server = serve_once(vec![redirect("http://example.com/nightly-tag.txt")]);
    let api_server = serve_once(vec![http_ok(&latest_json(&format!(
        "http://127.0.0.1:{}/nightly-tag.txt",
        tag_server.port
    )))]);
    let error = check(&GitHubApi::loopback(api_server.port), None).expect_err("the hop is refused");
    assert!(
        matches!(error, FeedError::RedirectOffEndpoint { .. }),
        "{error}"
    );
    // negative assertion: bounded observation window
    std::thread::sleep(std::time::Duration::from_millis(200));
    assert_eq!(
        request_lines(&tag_server),
        ["GET /nightly-tag.txt HTTP/1.1"],
        "nothing was asked of the host of the hop"
    );
}

#[test]
fn a_redirect_chain_past_three_hops_is_refused() {
    let tag_server = serve_once(vec![
        redirect("/h1"),
        redirect("/h2"),
        redirect("/h3"),
        redirect("/h4"),
    ]);
    let api_server = serve_once(vec![http_ok(&latest_json(&format!(
        "http://127.0.0.1:{}/nightly-tag.txt",
        tag_server.port
    )))]);
    let error =
        check(&GitHubApi::loopback(api_server.port), None).expect_err("four hops is one too many");
    assert!(
        matches!(error, FeedError::TooManyHops { limit } if limit == 3),
        "{error}"
    );
    assert_eq!(
        request_lines(&tag_server).len(),
        4,
        "the chain is followed to its fourth hop and no further"
    );
}

#[test]
fn the_production_rule_refuses_a_plain_http_endpoint_before_a_request() {
    let server = serve_once(vec![http_ok("{}")]);
    let base = format!("http://127.0.0.1:{}", server.port);
    let error = check(&GitHubApi::guarded(&base), None).expect_err("the scheme is refused");
    assert!(matches!(error, FeedError::OffEndpoint { .. }), "{error}");
    // negative assertion: bounded observation window
    std::thread::sleep(std::time::Duration::from_millis(200));
    assert!(
        server.requests().is_empty(),
        "the guard answers before a byte is sent"
    );
}

#[test]
fn an_answer_past_the_cap_is_refused_and_a_status_is_the_refusal_that_names_it() {
    let padded = latest_json("https://github.com/x/nightly-tag.txt").replace(
        "\"tag_name\"",
        &format!("\"pad\": \"{}\", \"tag_name\"", "x".repeat(4 * 1024 * 1024)),
    );
    let large = serve_once(vec![http_ok(&padded)]);
    let error = check(&GitHubApi::loopback(large.port), None).expect_err("the cap stands");
    assert!(
        matches!(
            error,
            FeedError::AnswerTooLarge { limit, .. } if limit == 4 * 1024 * 1024
        ),
        "{error}"
    );
    let gone = serve_once(vec![status_answer(404, "Not Found")]);
    let error = check(&GitHubApi::loopback(gone.port), None).expect_err("a 404 is a refusal");
    assert!(
        matches!(error, FeedError::Status { status, .. } if status == 404),
        "{error}"
    );
}
