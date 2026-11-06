//! One check against the REAL systemd user manager, outside the gate: it makes a real transient
//! scope in the running user session, moves a harmless child into it, and removes both.
//!
//! The test is `#[ignore]`d, so no gate step and no plain `cargo test` runs it, and it refuses to
//! run unless `INFERENCE_BRAIN_REAL_SCOPE_PROBE=1` is set, so `--include-ignored` does not either.
//! By hand, from a terminal of the session to check:
//!
//! ```text
//! INFERENCE_BRAIN_REAL_SCOPE_PROBE=1 cargo test --locked --lib platform::scope::probe_tests \
//!     -- --ignored --nocapture --test-threads=1
//! ```
//!
//! It spawns `sleep 20` the way a backend is spawned (`spawn_owned`: its own process group,
//! dying with its owner), moves it with the code path of the product (the manager's private
//! socket, `StartTransientUnit`, `PIDs`, the check in `/proc/<pid>/cgroup`) into
//! `inference-brain-probe-<pid>.scope`, shows the properties the manager holds for the unit
//! (`systemctl --user show`) and what `oomctl` says of it, kills the child, and waits until
//! `systemctl --user` no longer lists the unit. It prints what it saw. It touches no session bus
//! and no keyring.

use super::{SystemManager, TransientScope, UserManager, place_scope};
use crate::platform::process::spawn_owned;
use crate::testkit::{PATIENCE, wait_until};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::Duration;

const PROBE_VARIABLE: &str = "INFERENCE_BRAIN_REAL_SCOPE_PROBE";

/// What `program args` prints on its standard output; empty when it cannot be run.
fn printed_by(program: &str, args: &[&str]) -> String {
    let mut command = Command::new(program);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    spawn_owned(&mut command)
        .and_then(|process| process.output_within(&[], Duration::from_secs(10)))
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
        .unwrap_or_default()
}

/// The properties the user manager holds for `unit`, one `Name=value` per line.
fn shown(unit: &str) -> String {
    printed_by(
        "systemctl",
        &[
            "--user",
            "show",
            unit,
            "-p",
            "OOMPolicy",
            "-p",
            "ManagedOOMSwap",
            "-p",
            "ManagedOOMMemoryPressure",
            "-p",
            "MemoryHigh",
            "-p",
            "CollectMode",
            "-p",
            "ActiveState",
            "-p",
            "Description",
        ],
    )
}

/// The lines of `oomctl` that name the unit: it lists the cgroups oomd watches.
fn oomctl_lines_naming(unit: &str) -> String {
    printed_by("oomctl", &[])
        .lines()
        .filter(|line| line.contains(unit))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The units `systemctl --user` lists for the probe, one per line, `--all` so that a unit that
/// has stopped but is not collected yet still counts.
fn listed_probe_units() -> String {
    let mut command = Command::new("systemctl");
    command
        .args(["--user", "list-units", "--all", "--no-legend", "--plain"])
        .arg("inference-brain-probe-*")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let output = spawn_owned(&mut command)
        .expect("systemctl starts")
        .output_within(&[], Duration::from_secs(10))
        .expect("systemctl answers");
    String::from_utf8_lossy(&output.stdout).trim().to_owned()
}

#[test]
#[ignore = "makes a real transient scope in the running user session; see the header of this file"]
fn the_real_user_manager_moves_a_child_into_a_scope_of_its_own() {
    assert_eq!(
        std::env::var(PROBE_VARIABLE).as_deref(),
        Ok("1"),
        "this test touches the real user manager: set {PROBE_VARIABLE}=1 to run it"
    );
    let runtime_dir = PathBuf::from(std::env::var_os("XDG_RUNTIME_DIR").expect("a user session"));
    let manager = SystemManager {
        socket: runtime_dir.join("systemd").join("private"),
    };
    assert_eq!(
        listed_probe_units(),
        "",
        "a probe unit exists already; remove it first"
    );

    let mut command = Command::new("sleep");
    command
        .arg("20")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    let mut child = spawn_owned(&mut command).expect("sleep starts");
    let pid = child.id();
    let before = manager.cgroup_of(pid);
    let scope = TransientScope {
        unit: format!("inference-brain-probe-{pid}.scope"),
        description: format!("Inference Brain scope probe (pid {pid})"),
        pid,
        memory_high_bytes: None,
    };

    let placed = place_scope(&manager, &scope, Duration::from_secs(5));
    let after = manager.cgroup_of(pid);
    let listed_while_alive = listed_probe_units();
    let properties = shown(&scope.unit);
    let watched_by_oomd = oomctl_lines_naming(&scope.unit);
    // the child goes before anything is asserted, so a failure leaves nothing running
    child.kill_and_reap();
    // The scope goes with its last process. The cgroup directory is the cheap thing to watch (a
    // look at `systemctl` is a process); the listing is asked once it is gone, and settles at once.
    let directory = std::path::Path::new("/sys/fs/cgroup").join(
        after
            .as_deref()
            .expect("the child's cgroup")
            .trim_start_matches('/'),
    );
    wait_until("the probe scope's cgroup is removed", PATIENCE, || {
        !directory.exists()
    });
    wait_until("the probe scope is collected", PATIENCE, || {
        listed_probe_units().is_empty()
    });

    println!("probe: before  {before:?}");
    println!("probe: placed  {placed:?}");
    println!("probe: after   {after:?}");
    println!("probe: listed  {listed_while_alive:?}");
    println!("probe: systemctl --user show\n{properties}");
    println!("probe: oomctl lines naming the unit: {watched_by_oomd:?}");
    println!(
        "probe: after the child was killed, systemctl lists {:?}",
        listed_probe_units()
    );
    let placement = placed.expect("the real manager accepted the scope and the process arrived");
    assert_eq!(placement.unit, scope.unit);
    assert!(
        after.expect("the child's cgroup").ends_with(&scope.unit),
        "the child is in its scope"
    );
    assert!(
        listed_while_alive.contains(&scope.unit),
        "{listed_while_alive}"
    );
    assert!(
        properties.lines().any(|line| line == "OOMPolicy=continue"),
        "a kernel OOM kill of one process must not stop the scope: {properties}"
    );
}
