//! A newer version of Inference Brain itself: whether one is published, which file of it belongs on
//! this PC, and how it takes the place of the running one.
//!
//! The question is one request a day to the web address of the newest release, whose redirect names
//! the version (no API, so no hourly share is used up). The file comes from the same release over
//! HTTPS and is kept only when its SHA-256 is the one the release lists in `SHA256SUMS.txt`.
//!
//! Three kinds of install ([`UpdateWay`]): the Windows setup and the Linux package of one person are
//! replaced by their own installer; every other copy (portable, a system package, a source build)
//! belongs to whoever put it there, and only hears that a newer version exists. The state between
//! two starts is one small file ([`Kept`]). The service's doors are `service::app_update`.

use super::engine_facts::{FeedError, GitHubApi, Target};
use super::types::ProductPlatform;
use serde::{Deserialize, Serialize};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

/// The repository the releases are published in.
const REPOSITORY: &str = "mgeldi/inference-brain";
/// The list of digests a release carries: `<sha256>  <file name>` per line.
const DIGESTS: &str = "SHA256SUMS.txt";
/// The most bytes that list may have.
const MAX_DIGESTS_BYTES: u64 = 64 * 1024;
/// How long the installer of the Linux package may take to copy its files.
const PACKAGE_DEADLINE: Duration = Duration::from_secs(120);
/// What the Windows setup is asked: a progress window without questions, the app started again at
/// the end, and nothing said about an earlier install.
const SETUP_ARGS: [&str; 3] = ["/P", "/R", "/UPDATE"];
/// Starts `$2` once the process `$1` is gone: two windows do not run at once.
const RESTART: &str = r#"while kill -0 "$1" 2>/dev/null; do sleep 0.2; done; exec "$2""#;

/// How a newer version gets onto this PC.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateWay {
    /// The Windows setup installed this copy, and the setup of the newer version replaces it.
    Setup,
    /// `install.sh --user` of the Linux package did, and does it again.
    Package,
    /// This copy is not the app's to replace.
    Manual,
}

/// What the window shows of updates of the app.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppUpdate {
    /// The version that runs.
    pub current: String,
    /// The newest published version, when it is newer than the running one.
    pub newer: Option<String>,
    pub way: UpdateWay,
    /// The file of `newer` is here and its digest was right: it can be installed.
    pub ready: bool,
    /// Whether the app looks for a newer version by itself, once a day.
    pub automatic: bool,
    /// When a look last got an answer, in Unix milliseconds.
    pub checked_ms: Option<u64>,
}

/// Why there is no update to install.
#[derive(Debug, thiserror::Error)]
pub(crate) enum AppUpdateError {
    #[error("the release page names no version this app can read: {tag}")]
    Tag { tag: String },
    #[error("the release lists no SHA-256 for {file}, so it is not installed")]
    NoDigest { file: String },
    #[error("there is no newer version to install")]
    NothingNewer,
    #[error(
        "this copy of Inference Brain was not installed by its own installer; update it the way it was installed"
    )]
    NotOurs,
    #[error("the update was not downloaded yet, or its file is gone")]
    NotReady,
    #[error("the downloaded update is not the file that was checked, so it was not started")]
    Changed,
    #[error("the installer of the package failed: {detail}")]
    Package { detail: String },
}

/// `major.minor.patch`, compared by its numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct Version([u64; 3]);

impl Version {
    /// The version of this build.
    pub(super) fn running() -> Option<Self> {
        Self::parse(env!("CARGO_PKG_VERSION"))
    }

    /// Three whole numbers and nothing else: a preview (`0.10.0-rc1`) is not a version to offer.
    pub(super) fn parse(text: &str) -> Option<Self> {
        let mut parts = text.split('.');
        let mut number = || {
            let part = parts.next()?;
            let plain = !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit());
            plain.then(|| part.parse::<u64>().ok())?
        };
        let version = Self([number()?, number()?, number()?]);
        parts.next().is_none().then_some(version)
    }
}

impl std::fmt::Display for Version {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let [major, minor, patch] = self.0;
        write!(formatter, "{major}.{minor}.{patch}")
    }
}

/// What the app remembers of its updates between two starts.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Kept {
    /// The person switched the daily look off.
    pub(super) off: bool,
    pub(super) latest: Option<String>,
    pub(super) checked_ms: Option<u64>,
    /// The version the person was already told of.
    pub(super) told: Option<String>,
    pub(super) ready: Option<Ready>,
}

/// A downloaded update whose digest was right.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Ready {
    pub(super) version: String,
    /// The setup, or the folder the package was unpacked into.
    pub(super) path: PathBuf,
    pub(super) sha256: String,
}

impl Kept {
    /// The newest version, when it is newer than `running`.
    pub(super) fn newer(&self, running: Option<Version>) -> Option<Version> {
        let latest = Version::parse(self.latest.as_deref()?)?;
        (latest > running?).then_some(latest)
    }

    /// The downloaded file of `version`, while it is there.
    pub(super) fn ready_for(&self, version: Version) -> Option<&Ready> {
        (self.ready.as_ref())
            .filter(|ready| ready.version == version.to_string() && ready.path.exists())
    }
}

/// The version of the newest release: the last part of the address its page redirects to.
pub(super) fn newest(site: &GitHubApi) -> Result<Version, super::ProductError> {
    let page = site.release_url(&format!("/{REPOSITORY}/releases/latest"))?;
    let target = site.redirect_of(&page)?;
    let tag = target.path().rsplit('/').next().unwrap_or_default();
    tag.strip_prefix('v')
        .and_then(Version::parse)
        .ok_or_else(|| AppUpdateError::Tag { tag: tag.into() }.into())
}

/// One file of a release: where it is, and the digest the release lists for it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ReleaseFile {
    pub(super) url: String,
    pub(super) sha256: String,
}

/// The file of `version` that `way` installs.
pub(super) fn file_of(
    site: &GitHubApi,
    version: Version,
    way: UpdateWay,
) -> Result<ReleaseFile, super::ProductError> {
    let suffix = match way {
        UpdateWay::Setup => "windows-setup.exe",
        UpdateWay::Package => "linux.tar.gz",
        UpdateWay::Manual => return Err(AppUpdateError::NotOurs.into()),
    };
    let file = format!("inference-brain-{version}-x86_64-{suffix}");
    let release = format!("/{REPOSITORY}/releases/download/v{version}");
    let list = site.release_url(&format!("{release}/{DIGESTS}"))?;
    let list = site.get(
        &list,
        Target::Release,
        Target::ReleaseHop,
        MAX_DIGESTS_BYTES,
    )?;
    let sha256 = digest_in(&String::from_utf8_lossy(&list), &file)
        .ok_or_else(|| AppUpdateError::NoDigest { file: file.clone() })?;
    let url = site.release_url(&format!("{release}/{file}"))?.to_string();
    Ok(ReleaseFile { url, sha256 })
}

/// The digest a list in the format of `sha256sum` states for `file`.
fn digest_in(list: &str, file: &str) -> Option<String> {
    list.lines().find_map(|line| {
        let (digest, name) = line.split_once(char::is_whitespace)?;
        let named = name.trim().trim_start_matches('*') == file;
        let whole = digest.len() == 64 && digest.bytes().all(|byte| byte.is_ascii_hexdigit());
        (named && whole).then(|| digest.to_ascii_lowercase())
    })
}

/// How the copy whose programs are in `dir` can be updated.
pub(super) fn way_of(dir: &Path, platform: &ProductPlatform) -> UpdateWay {
    if !cfg!(target_arch = "x86_64") {
        return UpdateWay::Manual;
    }
    match platform {
        // The setup leaves its uninstaller beside the programs; the portable copy has none.
        ProductPlatform::Windows if dir.join("uninstall.exe").is_file() => UpdateWay::Setup,
        ProductPlatform::Linux => {
            let manifest = package_manifest(|name| std::env::var_os(name))
                .and_then(|path| std::fs::read_to_string(path).ok())
                .unwrap_or_default();
            if lists(&manifest, &dir.join("ib")) {
                UpdateWay::Package
            } else {
                UpdateWay::Manual
            }
        }
        _ => UpdateWay::Manual,
    }
}

/// Where `install.sh --user` writes the list of the files it installed.
fn package_manifest(environment: impl Fn(&str) -> Option<OsString>) -> Option<PathBuf> {
    let set = |name: &str| environment(name).filter(|value| !value.is_empty());
    let state = set("XDG_STATE_HOME")
        .map(PathBuf::from)
        .or_else(|| set("HOME").map(|home| PathBuf::from(home).join(".local/state")))?;
    Some(state.join("inference-brain").join("install.manifest"))
}

/// Whether `manifest` (`digest  path` per line) lists `program`.
fn lists(manifest: &str, program: &Path) -> bool {
    manifest
        .lines()
        .filter_map(|line| line.split_once("  "))
        .any(|(_, path)| Path::new(path) == program)
}

/// The program that takes over once this process has ended its daemon: the setup, or the newly
/// installed window.
#[derive(Debug)]
pub(crate) struct AppRestart(Command);

impl AppRestart {
    /// The setup of the newer version, which replaces the app and starts it again.
    pub(super) fn setup(setup: &Path) -> Self {
        let mut command = Command::new(setup);
        command.args(SETUP_ARGS);
        // Not the folder of the app: the setup replaces that one.
        if let Some(folder) = setup.parent() {
            command.current_dir(folder);
        }
        Self(command)
    }

    /// Installs the unpacked package over the copy in `dir`, and starts the window of it.
    pub(super) fn package(package: &Path, dir: &Path) -> Result<Self, AppUpdateError> {
        let failed = |detail: String| AppUpdateError::Package { detail };
        let mut install = Command::new("bash");
        install.arg(package.join("install.sh")).arg("--user");
        install
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        let ended = crate::platform::process::spawn_owned(&mut install)
            .and_then(|process| process.output_within(&[], PACKAGE_DEADLINE))
            .map_err(|error| failed(error.to_string()))?;
        if !ended.status.success() {
            let said = String::from_utf8_lossy(&ended.stderr).trim().to_owned();
            return Err(failed(format!("{said} ({})", ended.status)));
        }
        let mut command = Command::new("sh");
        command
            .args(["-c", RESTART, "sh"])
            .arg(std::process::id().to_string())
            .arg(dir.join("inference-brain"));
        Ok(Self(command))
    }

    /// Starts it, on its own.
    ///
    /// # Errors
    ///
    /// When the operating system does not start the program.
    pub(crate) fn start(mut self) -> std::io::Result<()> {
        crate::platform::process::spawn_detached(&mut self.0)
    }
}

impl From<AppUpdateError> for super::ProductError {
    fn from(error: AppUpdateError) -> Self {
        Self::AppUpdate(super::Cause::new(error))
    }
}

impl From<FeedError> for super::ProductError {
    fn from(error: FeedError) -> Self {
        Self::AppUpdate(super::Cause::new(error))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::{http_ok, serve_once};

    fn version(text: &str) -> Version {
        Version::parse(text).expect("a version")
    }

    #[test]
    fn versions_compare_by_number_and_a_preview_is_none() {
        assert!(version("0.10.0") > version("0.9.12"));
        assert_eq!(version("1.2.3").to_string(), "1.2.3");
        for text in [
            "",
            "1.2",
            "1.2.3.4",
            "1.2.3-rc1",
            "v1.2.3",
            "1..3",
            "1.+2.3",
        ] {
            assert_eq!(Version::parse(text), None, "{text}");
        }
        assert!(Version::running().is_some(), "this build has a version");
    }

    #[test]
    fn only_a_newer_version_is_news() {
        let kept = |latest: &str| Kept {
            latest: Some(latest.to_owned()),
            ..Kept::default()
        };
        let running = Some(version("0.10.0"));
        assert_eq!(kept("0.10.1").newer(running), Some(version("0.10.1")));
        assert_eq!(kept("0.10.0").newer(running), None);
        assert_eq!(kept("0.9.0").newer(running), None);
        assert_eq!(kept("nonsense").newer(running), None);
        assert_eq!(Kept::default().newer(running), None);
    }

    #[test]
    fn a_digest_is_read_for_the_exact_name_only() {
        let digest = "AB".repeat(32);
        let list = format!("{digest}  app-1.exe\r\n{digest} *app-2.exe\nshort  app-3.exe\n");
        let lower = digest.to_ascii_lowercase();
        assert_eq!(digest_in(&list, "app-1.exe"), Some(lower.clone()));
        assert_eq!(digest_in(&list, "app-2.exe"), Some(lower));
        assert_eq!(digest_in(&list, "app-3.exe"), None);
        assert_eq!(digest_in(&list, "1.exe"), None);
    }

    /// The newest version as an answer of the release page says it.
    fn newest_of(location: &str) -> Result<Version, String> {
        let answer = format!(
            "HTTP/1.1 302 Found\r\nLocation: {location}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        );
        let server = serve_once(vec![answer.into_bytes()]);
        newest(&GitHubApi::loopback(server.port)).map_err(|error| error.to_string())
    }

    #[test]
    fn the_newest_version_is_the_tag_the_release_page_redirects_to() {
        assert_eq!(
            newest_of("/mgeldi/inference-brain/releases/tag/v0.11.0"),
            Ok(version("0.11.0"))
        );
        let odd = newest_of("/mgeldi/inference-brain/releases").expect_err("no version");
        assert!(odd.contains("names no version"), "{odd}");
        let away = newest_of("https://example.com/releases/tag/v9.9.9").expect_err("another host");
        assert!(away.contains("refused the hop"), "{away}");
    }

    #[test]
    fn a_file_is_taken_only_with_the_digest_its_release_lists() {
        let digest = "ab".repeat(32);
        let setup = "inference-brain-0.11.0-x86_64-windows-setup.exe";
        let server = serve_once(vec![http_ok(&format!("{digest}  {setup}\n"))]);
        let site = GitHubApi::loopback(server.port);
        let file = file_of(&site, version("0.11.0"), UpdateWay::Setup).expect("the file");
        assert_eq!(file.sha256, digest);
        assert!(
            file.url
                .ends_with(&format!("/releases/download/v0.11.0/{setup}")),
            "{}",
            file.url
        );

        let server = serve_once(vec![http_ok(&format!("{digest}  another.exe\n"))]);
        let site = GitHubApi::loopback(server.port);
        let error = file_of(&site, version("0.11.0"), UpdateWay::Setup).expect_err("no digest");
        assert!(error.to_string().contains("lists no SHA-256"), "{error}");
        let error = file_of(&site, version("0.11.0"), UpdateWay::Manual).expect_err("not ours");
        assert!(error.to_string().contains("not installed by"), "{error}");
    }

    #[test]
    fn a_copy_with_the_uninstaller_beside_it_is_the_setups() {
        let dir = tempfile::tempdir().expect("a folder");
        assert_eq!(
            way_of(dir.path(), &ProductPlatform::Windows),
            UpdateWay::Manual
        );
        std::fs::write(dir.path().join("uninstall.exe"), "x").expect("a file");
        assert_eq!(
            way_of(dir.path(), &ProductPlatform::Windows),
            UpdateWay::Setup
        );
        assert_eq!(
            way_of(dir.path(), &ProductPlatform::Other),
            UpdateWay::Manual
        );
    }

    #[test]
    fn the_package_is_known_by_its_own_list_of_files() {
        let manifest = "# a comment\nabc  /home/user/.local/bin/ib\ndef  /home/user/x y\n";
        assert!(lists(manifest, Path::new("/home/user/.local/bin/ib")));
        assert!(!lists(manifest, Path::new("/usr/bin/ib")));
        let home = |name: &str| (name == "HOME").then(|| OsString::from("/home/user"));
        assert_eq!(
            package_manifest(home),
            Some(PathBuf::from(
                "/home/user/.local/state/inference-brain/install.manifest"
            ))
        );
        assert_eq!(package_manifest(|_| None), None);
    }

    #[test]
    fn the_setup_runs_without_questions_and_starts_the_app_again() {
        let AppRestart(command) = AppRestart::setup(Path::new("updates/setup.exe"));
        let args: Vec<_> = command.get_args().collect();
        assert_eq!(args, ["/P", "/R", "/UPDATE"]);
        assert_eq!(command.get_current_dir(), Some(Path::new("updates")));
    }
}
