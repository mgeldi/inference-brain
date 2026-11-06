//! The default control socket is computed twice: by `ib` (`platform::paths`) and by
//! `start-inference-brain.sh`. (`scripts/install-app.sh` computes nothing: it writes a `socket`
//! into `app.toml` only when `INFERENCE_BRAIN_SOCKET` names one.) The two must agree for every
//! state of `XDG_RUNTIME_DIR`, so this runs the shell function the launcher carries and the built
//! `ib` (`print-env` prints its `SOCKET=`) in the same environment and compares both with what
//! the rule says: `$XDG_RUNTIME_DIR`, else `/run/user/<uid>`, else `/tmp/inference-brain-<uid>`.
//! The old shared default `/tmp/inference-brain/control.sock` is read as the default by both.
//! Nothing is created below the real `/tmp`.
#![allow(clippy::unwrap_used, clippy::expect_used)] // a failed unwrap is the test failing
#![cfg(unix)]

use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::path::{Path, PathBuf};
use std::process::Command;

mod common;

use common::tempdir::TempDir;

const BEGIN: &str = "# BEGIN default-control-socket\n";
const END: &str = "# END default-control-socket";
const APP_TOML_BEGIN: &str = "# BEGIN app-toml\n";
const APP_TOML_END: &str = "# END app-toml";
const LEGACY_SOCKET: &str = "/tmp/inference-brain/control.sock";
const CATALOG: &str = concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/tests/fixtures/supervisor-catalog.toml"
);

/// The text of the shell function between the markers of `script`.
fn shell_block(script: &str) -> &str {
    block_between(script, BEGIN, END)
}

fn block_between<'a>(script: &str, begin: &str, end: &str) -> &'a str {
    let text = fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(script)).unwrap();
    let start = text
        .find(begin)
        .unwrap_or_else(|| panic!("{script} lost its marker"))
        + begin.len();
    let end = text[start..]
        .find(end)
        .unwrap_or_else(|| panic!("{script} lost its end marker"));
    // The block outlives this function: leak the few lines instead of threading a lifetime.
    Box::leak(text[start..start + end].to_owned().into_boxed_str())
}

/// What the shell function prints with `xdg` as `XDG_RUNTIME_DIR` (unset when `None`).
fn shell_default(block: &str, xdg: Option<&Path>) -> String {
    shell_socket(block, "default_control_socket", xdg, None)
}

/// What the shell function `function` prints with `xdg` as `XDG_RUNTIME_DIR` and `setting` as
/// `INFERENCE_BRAIN_SOCKET` (each unset when `None`).
fn shell_socket(block: &str, function: &str, xdg: Option<&Path>, setting: Option<&str>) -> String {
    let mut command = Command::new("bash");
    command
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .arg("-c")
        .arg(format!("{block}\n{function}"));
    if let Some(xdg) = xdg {
        command.env("XDG_RUNTIME_DIR", xdg);
    }
    if let Some(setting) = setting {
        command.env("INFERENCE_BRAIN_SOCKET", setting);
    }
    let output = command.output().unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout)
        .unwrap()
        .trim_end()
        .to_owned()
}

/// What `ib` reports as `SOCKET=` with the same `XDG_RUNTIME_DIR`.
fn binary_default(xdg: Option<&Path>) -> String {
    binary_socket(xdg, None)
}

/// What `ib` reports as `SOCKET=` with `xdg` as `XDG_RUNTIME_DIR` and `setting` as
/// `INFERENCE_BRAIN_SOCKET` (each unset when `None`).
fn binary_socket(xdg: Option<&Path>, setting: Option<&str>) -> String {
    let mut command = Command::new(env!("CARGO_BIN_EXE_ib"));
    command
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .args(["--config", CATALOG, "print-env"]);
    if let Some(xdg) = xdg {
        command.env("XDG_RUNTIME_DIR", xdg);
    }
    if let Some(setting) = setting {
        command.env("INFERENCE_BRAIN_SOCKET", setting);
    }
    let output = command.output().unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .find_map(|line| line.strip_prefix("SOCKET="))
        .expect("print-env names the socket")
        .to_owned()
}

fn directory(path: &Path, mode: u32) -> PathBuf {
    fs::create_dir_all(path).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(mode)).unwrap();
    path.to_path_buf()
}

/// The socket the rule gives when `XDG_RUNTIME_DIR` is no use on this host: `/run/user/<uid>`
/// when that is a real directory of the user that nobody else can write to, else the per-user
/// temporary root.
fn host_fallback(uid: u32) -> String {
    let run_user = format!("/run/user/{uid}");
    let usable = fs::symlink_metadata(&run_user)
        .is_ok_and(|found| found.is_dir() && found.uid() == uid && found.mode() & 0o022 == 0);
    let socket = format!("{run_user}/inference-brain/control.sock");
    if usable && socket.len() < 108 {
        socket
    } else {
        format!("/tmp/inference-brain-{uid}/control.sock")
    }
}

/// One state of `XDG_RUNTIME_DIR` and the socket the rule gives for it.
struct Case {
    name: &'static str,
    xdg: Option<PathBuf>,
    expected: String,
}

fn cases(temp: &TempDir) -> Vec<Case> {
    let uid = fs::metadata(temp.path()).unwrap().uid();
    let fallback = host_fallback(uid);
    let in_dir = |dir: &Path| format!("{}/inference-brain/control.sock", dir.display());
    let mut cases = Vec::new();
    let mut case = |name, xdg: Option<PathBuf>, expected: String| {
        cases.push(Case {
            name,
            xdg,
            expected,
        });
    };

    case("unset", None, fallback.clone());
    case("empty", Some(PathBuf::new()), fallback.clone());
    case("relative", Some("run/user/1000".into()), fallback.clone());
    case("missing", Some(temp.join("missing")), fallback.clone());
    let private = directory(&temp.join("private"), 0o700);
    case("private", Some(private.clone()), in_dir(&private));
    let readable = directory(&temp.join("readable"), 0o755);
    case(
        "readable by others",
        Some(readable.clone()),
        in_dir(&readable),
    );
    case(
        "group writable",
        Some(directory(&temp.join("group"), 0o775)),
        fallback.clone(),
    );
    case(
        "other writable",
        Some(directory(&temp.join("other"), 0o757)),
        fallback.clone(),
    );
    let link = temp.join("link");
    symlink(&private, &link).unwrap();
    case("symbolic link", Some(link.clone()), fallback.clone());
    // `lstat("link/")` follows the link: a trailing separator must not hide it.
    for (name, suffix) in [
        ("symbolic link and a slash", "/"),
        ("symbolic link and two slashes", "//"),
    ] {
        let value = PathBuf::from(format!("{}{suffix}", link.display()));
        case(name, Some(value), fallback.clone());
    }
    let file = temp.join("file");
    fs::write(&file, b"x").unwrap();
    case("file", Some(file), fallback.clone());
    // One trailing slash is dropped by neither side: `join` and `${runtime%/}` agree.
    let slash = PathBuf::from(format!("{}/", private.display()));
    case("trailing slash", Some(slash), in_dir(&private));
    // Two or more: `join` keeps the doubled separator and the shell drops them all, so `ib`
    // trims the value the way the shell does before it appends the leaf.
    for (name, suffix) in [
        ("two trailing slashes", "//"),
        ("three trailing slashes", "///"),
    ] {
        let doubled = PathBuf::from(format!("{}{suffix}", private.display()));
        case(name, Some(doubled), in_dir(&private));
    }
    // `/` is root's and 0755: only the owner check refuses it (skipped when root runs this).
    if fs::metadata("/").unwrap().uid() != uid {
        case("owned by another user", Some("/".into()), fallback);
    }
    cases
}

/// A runtime directory whose socket path is exactly `length` bytes, if the temporary directory
/// leaves room for one.
fn directory_for_socket_length(temp: &TempDir, length: usize) -> Option<PathBuf> {
    let suffix = "/inference-brain/control.sock".len();
    let base = temp.path().as_os_str().len() + 1;
    let name = length.checked_sub(suffix + base).filter(|name| *name > 0)?;
    Some(directory(&temp.join("x".repeat(name)), 0o700))
}

#[test]
fn the_installer_carries_no_default_of_its_own() {
    let text =
        fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("scripts/install-app.sh"))
            .unwrap();
    assert!(
        !text.contains(BEGIN) && !text.contains("default_control_socket"),
        "install-app.sh must not freeze a default socket into app.toml"
    );
}

/// What `app_toml_text` of the installer prints for a user whose `INFERENCE_BRAIN_SOCKET` is
/// `setting`.
fn installed_app_toml(setting: Option<&str>) -> String {
    let block = block_between("scripts/install-app.sh", APP_TOML_BEGIN, APP_TOML_END);
    let mut command = Command::new("bash");
    command
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .arg("-c")
        .arg(format!(
            "home_repo=/srv/ib state=/srv/state/inference-brain \
             cache=/srv/cache/inference-brain prepend=() terminal='[\"xterm\", \"-e\"]'\n\
             {block}\napp_toml_text"
        ));
    if let Some(setting) = setting {
        command.env("INFERENCE_BRAIN_SOCKET", setting);
    }
    let output = command.output().unwrap();
    assert!(output.status.success(), "{output:?}");
    String::from_utf8(output.stdout).unwrap()
}

#[test]
fn the_installer_writes_a_socket_only_when_the_user_named_one() {
    let unset = installed_app_toml(None);
    assert!(
        !unset.lines().any(|line| line.starts_with("socket")),
        "{unset}"
    );
    assert!(unset.contains("autostart = true"), "{unset}");

    let named = installed_app_toml(Some("/srv/ib/control.sock"));
    assert!(
        named.contains("socket = \"/srv/ib/control.sock\"\n"),
        "{named}"
    );
}

#[test]
fn an_app_toml_without_a_socket_follows_the_session_it_runs_in() {
    // Not frozen at install time: the same file gives the socket of whatever the environment
    // says when the app runs.
    let temp = TempDir::new("runtime-defaults-app-toml");
    let path = temp.join("app.toml");
    // The installed text, with the catalog of the fixture instead of the installing checkout's.
    let text = installed_app_toml(None)
        .lines()
        .map(|line| {
            if line.starts_with("config = ") {
                format!("config = \"{CATALOG}\"")
            } else {
                line.to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    fs::write(&path, text).unwrap();
    let first = directory(&temp.join("first"), 0o700);
    let second = directory(&temp.join("second"), 0o700);

    let socket_with = |xdg: &Path| {
        let output = Command::new(env!("CARGO_BIN_EXE_ib"))
            .env_clear()
            .env("PATH", "/usr/bin:/bin")
            .env("XDG_RUNTIME_DIR", xdg)
            .args(["app", "--app-config"])
            .arg(&path)
            .arg("--check-config")
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        String::from_utf8(output.stdout).unwrap()
    };

    assert!(
        socket_with(&first).contains(&format!("{}/inference-brain/control.sock", first.display()))
    );
    assert!(socket_with(&second).contains(&format!(
        "{}/inference-brain/control.sock",
        second.display()
    )));
}

#[test]
fn the_old_shared_default_is_read_as_the_default_by_the_launcher_and_by_ib() {
    let temp = TempDir::new("runtime-defaults-legacy");
    let xdg = directory(&temp.join("runtime"), 0o700);
    let expected = format!("{}/inference-brain/control.sock", xdg.display());
    let block = shell_block("start-inference-brain.sh");

    assert_eq!(
        shell_socket(block, "control_socket", Some(&xdg), Some(LEGACY_SOCKET)),
        expected
    );
    assert_eq!(binary_socket(Some(&xdg), Some(LEGACY_SOCKET)), expected);
    // Any other value is the operator's.
    for other in ["/srv/ib/control.sock", "/tmp/inference-brain/other.sock"] {
        assert_eq!(
            shell_socket(block, "control_socket", Some(&xdg), Some(other)),
            other
        );
        assert_eq!(binary_socket(Some(&xdg), Some(other)), other);
    }
}

#[test]
fn the_shell_default_and_ib_agree_with_the_rule_for_every_runtime_directory() {
    let temp = TempDir::new("runtime-defaults");
    let block = shell_block("start-inference-brain.sh");
    for case in cases(&temp) {
        let xdg = case.xdg.as_deref();
        assert_eq!(
            shell_default(block, xdg),
            case.expected,
            "shell: {}",
            case.name
        );
        assert_eq!(binary_default(xdg), case.expected, "ib: {}", case.name);
    }
}

#[test]
fn a_socket_path_that_does_not_fit_sun_path_falls_back_in_both() {
    let temp = TempDir::new("runtime-defaults-length");
    let block = shell_block("start-inference-brain.sh");
    let uid = fs::metadata(temp.path()).unwrap().uid();
    let fallback = host_fallback(uid);
    let (Some(fits), Some(too_long)) = (
        directory_for_socket_length(&temp, 107),
        directory_for_socket_length(&temp, 108),
    ) else {
        eprintln!("skipped: the temporary directory is too long to build a boundary below it");
        return;
    };

    for (dir, expected) in [
        (
            &fits,
            format!("{}/inference-brain/control.sock", fits.display()),
        ),
        (&too_long, fallback),
    ] {
        assert_eq!(shell_default(block, Some(dir)), expected);
        assert_eq!(binary_default(Some(dir)), expected);
    }
}
