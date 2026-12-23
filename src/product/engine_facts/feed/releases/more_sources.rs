//! The releases of the engines whose newest build is found by its file, not by the newest tag:
//! PolyStrata, Edge0, and the Windows builds of vLLM and FreeToken.
//!
//! Their makers publish releases without a build for this system, tags that carry more than a
//! version, or one rolling release whose files are replaced. So each reader looks for the files it
//! can install and takes the newest version among them. Every file is pinned by the digest the
//! release publishes. PolyStrata's server is the source of its tag, for which GitHub publishes no
//! digest: it is read once for each new version ([`source_of`]), over HTTPS, and the install must
//! meet that digest.

use super::super::FeedError;
use super::super::github::{AssetJson, GitHubApi, ReleaseJson, Target};
use super::{EngineRelease, ReleaseBuild, newer, pinned, tag_version};
use crate::product::recipes;
use crate::product::types::{ProductPlatform, ReleaseFile};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

/// The release whose files FreeToken replaces with every build.
pub(super) const FREETOKEN_TAG: &str = "beta";
/// The repository of FreeToken's Windows builds.
pub(super) const FREETOKEN_REPOSITORY: &str = "FlashML-org/FreeToken-Web";
/// The most bytes of PolyStrata's source archive a check reads (68 MB in 0.2.20-poly.17).
const MAX_SOURCE_BYTES: u64 = 256 * 1024 * 1024;

/// The newest version among `releases` that `pick` finds an installable build in.
fn newest_build(
    releases: &[ReleaseJson],
    pick: impl Fn(&ReleaseJson) -> Option<ReleaseBuild>,
) -> Option<EngineRelease> {
    let mut best: Option<(String, ReleaseBuild)> = None;
    for release in releases {
        let Some(build) = pick(release) else { continue };
        if (best.as_ref()).is_none_or(|(_, found)| newer(&build.version, &found.version)) {
            best = Some((release.tag_name.clone(), build));
        }
    }
    best.map(|(tag, build)| EngineRelease {
        tag,
        engines: BTreeMap::from([(String::new(), build)]),
        control: None,
        control_version: None,
    })
}

/// The file of `release` whose name starts and ends as given, with its digest.
fn file_like(release: &ReleaseJson, start: &str, end: &str) -> Option<ReleaseFile> {
    let named = |asset: &&AssetJson| asset.name.starts_with(start) && asset.name.ends_with(end);
    let asset = release.assets.iter().find(named)?;
    pinned(&release.assets, &asset.name, &release.tag_name)
}

pub(super) fn edge0(
    _client: &GitHubApi,
    _platform: &ProductPlatform,
    releases: &[ReleaseJson],
) -> Result<Option<EngineRelease>, FeedError> {
    Ok(newest_build(releases, |release| {
        let version = tag_version(&release.tag_name)?;
        let name = format!("edge0-chat-{version}-windows-x64.zip");
        let file = pinned(&release.assets, &name, &release.tag_name)?;
        Some(ReleaseBuild {
            version,
            file,
            extras: Vec::new(),
        })
    }))
}

pub(super) fn polystrata(
    client: &GitHubApi,
    platform: &ProductPlatform,
    releases: &[ReleaseJson],
) -> Result<Option<EngineRelease>, FeedError> {
    let (start, end) = match platform {
        ProductPlatform::Windows => ("strata-poly-windows-x64-", ".zip"),
        ProductPlatform::Linux => ("strata-poly-linux-x64-cuda13-", ".tar.gz"),
        ProductPlatform::Other => return Ok(None),
    };
    let found = newest_build(releases, |release| {
        Some(ReleaseBuild {
            version: tag_version(&release.tag_name)?,
            file: file_like(release, start, end)?,
            extras: Vec::new(),
        })
    });
    let Some(mut found) = found else {
        return Ok(None);
    };
    let tag = found.tag.clone();
    for build in found.engines.values_mut() {
        if newer(&build.version, recipes::POLY_VERSION) {
            build.extras.push(source_of(client, &tag)?);
        }
    }
    Ok(Some(found))
}

/// The source archive of PolyStrata's `tag`, with the digest of the bytes GitHub serves for it.
fn source_of(client: &GitHubApi, tag: &str) -> Result<ReleaseFile, FeedError> {
    let url = GitHubApi::absolute(&recipes::polystrata_source_url(tag))?;
    let bytes = client.get(&url, Target::Source, Target::Source, MAX_SOURCE_BYTES)?;
    Ok(ReleaseFile {
        name: "source.zip".into(),
        tag: tag.to_owned(),
        sha256: hex::encode(Sha256::digest(&bytes)),
        bytes: u64::try_from(bytes.len()).ok(),
    })
}

/// The newest Windows wheel of vLLM for the Python its recipe brings, with the pure wheels that are
/// published beside it.
pub(super) fn vllm(
    _client: &GitHubApi,
    _platform: &ProductPlatform,
    releases: &[ReleaseJson],
) -> Result<Option<EngineRelease>, FeedError> {
    Ok(newest_build(releases, |release| {
        let mut build = wheel(release, "vllm-", recipes::VLLM_WHEEL)?;
        let extras = (release.assets.iter())
            .filter(|asset| asset.name.ends_with("-none-any.whl"))
            .filter_map(|asset| pinned(&release.assets, &asset.name, &release.tag_name));
        build.extras.extend(extras);
        Some(build)
    }))
}

/// FreeToken's newest Windows build, from the rolling release.
pub(super) fn freetoken(
    client: &GitHubApi,
    _platform: &ProductPlatform,
    releases: &[ReleaseJson],
) -> Result<Option<EngineRelease>, FeedError> {
    let listed = releases
        .iter()
        .find(|release| release.tag_name == FREETOKEN_TAG);
    let release = match listed {
        Some(release) => release.clone(),
        None => client.release_by_tag(FREETOKEN_REPOSITORY, FREETOKEN_TAG)?,
    };
    Ok(newest_build(&[release], |release| {
        let mut build = wheel(release, "freetoken-", recipes::FREETOKEN_WHEEL)?;
        // The kernels are built with the engine: the wheel of the same commit.
        let commit = build.version.split_once("+g")?.1.to_owned();
        let kernels = file_like(
            release,
            "freetoken_kernel_cache-",
            &format!(".g{commit}-py3-none-win_amd64.whl"),
        )?;
        build.extras.push(kernels);
        Some(build)
    }))
}

/// The wheel `<name><version><end>` of a release, as a build of that version.
fn wheel(release: &ReleaseJson, name: &str, end: &str) -> Option<ReleaseBuild> {
    let file = file_like(release, name, end)?;
    let version = file.name.strip_prefix(name)?.strip_suffix(end)?.to_owned();
    Some(ReleaseBuild {
        version,
        file,
        extras: Vec::new(),
    })
}

#[cfg(test)]
#[path = "more_sources_tests.rs"]
mod tests;
