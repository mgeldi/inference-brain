//! The real install of Basalt, through the product service's own install action: the plan is
//! looked up with `find_install_plan` for the PC the test runs on (its real inventory, so the card
//! rule is the one a person's install meets), installed with `install_runtime` from the real
//! release on GitHub into a data root of the caller's choosing, and then asked what a start needs:
//! the registered program is there, the staged interpreter imports the packages the server
//! imports, and the engine prints its help, which it can only do once the loader has found the
//! CUDA 13 runtime libraries. It loads no model and uses no GPU. Ignored: it needs the network and
//! a Blackwell card, so it is outside the gate (docs/development.md, "Ignored tests").
//!
//! ```text
//! IB_LIVE_ROOT=/path/to/sandbox TMPDIR=/path/to/sandbox/tmp \
//!   cargo test --locked --lib product::service::basalt_live_tests -- --ignored --nocapture
//! ```
//!
//! `IB_LIVE_ROOT` is an empty or missing directory on a disk with room for the install. The test
//! prints the plan, the time of the install, the size of the runtime and the folder it is in.

use super::python_live_tests::{AcceptAll, bytes_below, ended};
use super::*;
use crate::platform::process::spawn_owned;
use crate::product::{InstallPlan, JobStatus, ProductAction};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Runs `program` with `args` without a card and with a home of its own; it must exit 0.
fn ask(program: &Path, args: &[&str], home: &Path) {
    let mut command = std::process::Command::new(program);
    command
        .args(args)
        .env("CUDA_VISIBLE_DEVICES", "")
        .env("HOME", home)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    let output = spawn_owned(&mut command)
        .unwrap()
        .output_within(&[], Duration::from_secs(120))
        .unwrap();
    println!(
        "{} {} -> {}",
        program.display(),
        args.join(" "),
        output.status
    );
    assert!(
        output.status.success(),
        "{} {args:?}: {}",
        program.display(),
        String::from_utf8_lossy(&output.stderr)
    );
}

#[test]
#[ignore = "installs Basalt from the real release on GitHub; needs the network and a Blackwell card"]
fn basalt_installs_from_the_pinned_release() {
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
            backend: "basalt".into(),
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
            plan,
            runtime: None,
        })
        .unwrap();
    let job = ended(&service, &id, Duration::from_secs(3600));
    let log = std::fs::read_to_string(&job.log_path).unwrap_or_default();
    println!(
        "install: {:?} in {:.1}s",
        job.status,
        started.elapsed().as_secs_f32()
    );
    for line in log.lines().rev().take(8).collect::<Vec<_>>().iter().rev() {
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
        .find(|runtime| runtime.id == "basalt")
        .expect("the install registered the runtime");
    let version_root = runtime.runtime_dir.clone().expect("a runtime folder");
    println!(
        "runtime: {} MiB in {}, program {}",
        bytes_below(&version_root) / (1024 * 1024),
        version_root.display(),
        runtime.program.display()
    );

    let home = root.join("home");
    std::fs::create_dir_all(&home).unwrap();
    let python = version_root.join(crate::backends::basalt::interpreter());
    ask(
        &python,
        &["-I", "-c", "import numpy, jinja2, regex, yaml, psutil, PIL"],
        &home,
    );
    ask(&python, &["-I", "-c", "import pypdf"], &home);
    ask(&runtime.program, &["--help"], &home);
}
