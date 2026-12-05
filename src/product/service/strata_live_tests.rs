//! The real install of Strata, through the product service's own install action: the plan is
//! looked up with `find_install_plan` for the PC the test runs on (its real inventory, so the
//! build of the engine is the one `strata_variant` chooses for its card), installed with
//! `install_runtime` from the real release on GitHub into a data root of the caller's choosing,
//! and then asked what the install itself asked: the registered interpreter imports the packages
//! the server needs, the Control program and the engine print their versions. It loads no model
//! and uses no GPU (`CUDA_VISIBLE_DEVICES` is empty for every child). Ignored: it needs the
//! network, about 0.75 GB of download (1 GB for the CUDA 12 engine) and 1.4 GB of disk, so it is
//! outside the gate (docs/development.md, "Ignored tests").
//!
//! ```text
//! IB_LIVE_ROOT=/path/to/sandbox TMPDIR=/path/to/sandbox/tmp \
//!   cargo test --locked --lib product::service::strata_live_tests -- --ignored --nocapture
//! ```
//!
//! `IB_LIVE_ROOT` is an empty or missing directory on a disk with room for the install. The test
//! prints the plan, the time of the install, the size of the runtime, and the answer of each ask.

use super::python_live_tests::{AcceptAll, bytes_below, ended};
use super::*;
use crate::platform::process::spawn_owned;
use crate::product::{InstallPlan, JobStatus, ProductAction};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Runs `program` with `args` the way a start would, without a card and with a home of its own,
/// and returns its first line of output; it must exit 0.
fn ask(program: &Path, args: &[&str], home: &Path) -> String {
    let mut command = std::process::Command::new(program);
    command
        .args(args)
        .env("CUDA_VISIBLE_DEVICES", "")
        .env("STRATA_NO_ACQUIRE", "1")
        .env("HOME", home)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let started = Instant::now();
    let output = spawn_owned(&mut command)
        .unwrap()
        .output_within(&[], Duration::from_secs(120))
        .unwrap();
    let said = String::from_utf8_lossy(&output.stdout);
    let first = said.lines().next().unwrap_or_default().to_owned();
    println!(
        "{} {} -> {} in {:.2}s: {first}",
        program.display(),
        args.join(" "),
        output.status,
        started.elapsed().as_secs_f32()
    );
    assert!(
        output.status.success(),
        "{} {args:?}: {}",
        program.display(),
        String::from_utf8_lossy(&output.stderr)
    );
    first
}

#[test]
#[ignore = "installs Strata from the real release on GitHub; needs the network, about 1 GB and a card the recipe knows"]
fn strata_installs_from_the_pinned_release() {
    let root =
        PathBuf::from(std::env::var("IB_LIVE_ROOT").expect("IB_LIVE_ROOT names the sandbox"));
    let paths = ProductPaths::from_root(root.join("data"));
    let service = ProductService::open_with_validator(
        paths,
        "unused-control-binary".into(),
        Arc::new(AcceptAll),
    )
    .unwrap();
    let found = service
        .dispatch(ProductAction::FindInstallPlan {
            backend: "strata".into(),
            variant: None,
        })
        .unwrap();
    let found = ended(&service, &found, Duration::from_secs(60));
    assert_eq!(found.status, JobStatus::Succeeded, "{:?}", found.error);
    let plan: InstallPlan = serde_json::from_value(found.result.unwrap()).unwrap();
    println!(
        "plan: {} ({}), {} bytes to download, folder {}",
        plan.label,
        plan.version,
        plan.known_download_bytes.unwrap_or(0),
        plan.folder()
    );

    let started = Instant::now();
    let id = service
        .dispatch(ProductAction::InstallRuntime {
            plan: plan.clone(),
            runtime: None,
        })
        .unwrap();
    let job = ended(&service, &id, Duration::from_secs(3600));
    let took = started.elapsed();
    let log = std::fs::read_to_string(&job.log_path).unwrap_or_default();
    println!("install: {:?} in {:.1}s", job.status, took.as_secs_f32());
    for line in log.lines().rev().take(6).collect::<Vec<_>>().iter().rev() {
        println!("    {line}");
    }
    assert_eq!(
        job.status,
        JobStatus::Succeeded,
        "{:?} / {:?}",
        job.error,
        job.result
    );
    let runtime = service
        .snapshot()
        .runtimes
        .into_iter()
        .find(|runtime| runtime.id == "strata")
        .expect("the install registered the runtime");
    let version_root = runtime.runtime_dir.clone().expect("a runtime folder");
    println!(
        "runtime: {} MiB ({} bytes) in {}",
        bytes_below(&version_root) / (1024 * 1024),
        bytes_below(&version_root),
        version_root.display()
    );

    let home = root.join("home");
    std::fs::create_dir_all(&home).unwrap();
    let engine = ask(&version_root.join("engine/strata"), &["--version"], &home);
    assert_eq!(engine, format!("strata {}", plan.version));
    let control = ask(&version_root.join("bin/strata"), &["--version"], &home);
    assert!(
        control.contains(&format!("build {}", plan.version)),
        "{control}"
    );
    ask(
        &runtime.program,
        &[
            "-I",
            "-c",
            "import numpy, jinja2, regex, yaml, psutil, requests, PIL",
        ],
        &home,
    );
}
