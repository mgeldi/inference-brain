//! The real install of the Python engines, through the product service's own install action:
//! the plan is looked up with `find_install_plan`, installed with `install_runtime` from the real
//! package index into a data root of the caller's choosing, and checked by the plan's import. It
//! loads no model and uses no GPU. Ignored: it needs the network, several gigabytes of disk and
//! minutes, so it is outside the gate (docs/development.md, "Ignored tests").
//!
//! ```text
//! IB_LIVE_ROOT=/tmp/ibt/live IB_LIVE_PYTHON=/usr/bin/python3.12 \
//!   cargo test --locked --lib product::service::python_live_tests -- --ignored --nocapture
//! ```
//!
//! `a_dead_package_index_is_worded_as_an_interrupted_download` runs the same install with
//! `HTTPS_PROXY=http://127.0.0.1:9` (a closed port) in the environment, so that the real pip cannot
//! reach the index: the job must fail with the words and the `error_code` of an interrupted download.
//!
//! `IB_LIVE_ROOT` is an empty or missing directory; `IB_LIVE_PYTHON` the interpreter (optional:
//! without it the recipe searches `PATH`); `IB_LIVE_ENGINES` a comma-separated list, `freetoken,vllm`
//! by default. The test prints the time, the size of the environment, and the end of the job log.

use super::*;
use crate::backends::freetoken::PYTHON_ENTRYPOINT;
use crate::platform::process::spawn_owned;
use crate::product::{InstallPlan, JobStatus, ProductAction};
use crate::testkit::wait_for;
use std::sync::Arc;
use std::time::{Duration, Instant};

pub(super) struct AcceptAll;

impl CatalogValidator for AcceptAll {
    fn validate(&self, _candidate: &Path) -> Result<(), Cause> {
        Ok(())
    }
}

/// The job `id`, once it has ended, printing its stage every ten seconds meanwhile.
pub(super) fn ended(
    service: &ProductService,
    id: &str,
    limit: Duration,
) -> crate::product::JobSnapshot {
    let started = Instant::now();
    let mut said = Instant::now();
    wait_for("the job to end", limit, || {
        let job = service
            .snapshot()
            .jobs
            .into_iter()
            .find(|job| job.id == id)
            .expect("the job is in the store");
        if !matches!(job.status, JobStatus::Queued | JobStatus::Running) {
            return Some(job);
        }
        if said.elapsed() > Duration::from_secs(10) {
            println!(
                "  {:>5}s  {:?}: {}",
                started.elapsed().as_secs(),
                job.stage,
                job.message
            );
            said = Instant::now();
        }
        None
    })
}

/// The bytes of every file below `root`, links not followed.
pub(super) fn bytes_below(root: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(root) else {
        return 0;
    };
    entries
        .flatten()
        .map(|entry| match entry.file_type() {
            Ok(kind) if kind.is_dir() => bytes_below(&entry.path()),
            Ok(kind) if kind.is_file() => entry.metadata().map_or(0, |meta| meta.len()),
            _ => 0,
        })
        .sum()
}

fn install_live(
    service: &ProductService,
    paths: &ProductPaths,
    engine: &str,
    python: Option<String>,
) {
    let found = service
        .dispatch(ProductAction::FindInstallPlan {
            backend: engine.into(),
            variant: python,
        })
        .unwrap();
    let found = ended(service, &found, Duration::from_secs(60));
    assert_eq!(found.status, JobStatus::Succeeded, "{:?}", found.error);
    let plan: InstallPlan = serde_json::from_value(found.result.unwrap()).unwrap();
    println!("{engine}: installing {} ({})", plan.label, plan.version);

    let started = Instant::now();
    let id = service
        .dispatch(ProductAction::InstallRuntime {
            plan: plan.clone(),
            runtime: None,
        })
        .unwrap();
    let job = ended(service, &id, Duration::from_secs(2 * 3600));
    let took = started.elapsed();
    let log = std::fs::read_to_string(&job.log_path).unwrap_or_default();
    let tail: Vec<&str> = log.lines().rev().take(8).collect();
    println!("{engine}: {:?} in {}s", job.status, took.as_secs());
    println!(
        "{engine}: environment {} MiB",
        bytes_below(&paths.runtimes.join(&plan.id)) / (1024 * 1024)
    );
    println!("{engine}: log {} bytes, last lines:", log.len());
    for line in tail.iter().rev() {
        println!("    {line}");
    }
    assert_eq!(
        job.status,
        JobStatus::Succeeded,
        "{:?} / {:?}",
        job.error,
        job.result
    );
    launch_registered(service, engine);
}

/// Starts the program the install registered the way the engine's adapter starts it, asking for its
/// help and its version: vLLM's `vllm --help`, FreeToken's `python -c <entry point> --help`. No
/// model is named and no card is visible to the child (`CUDA_VISIBLE_DEVICES` is empty), so
/// nothing is loaded; every one must exit 0.
fn launch_registered(service: &ProductService, engine: &str) {
    let program = service
        .snapshot()
        .runtimes
        .into_iter()
        .find(|runtime| runtime.id == engine)
        .expect("the install registered the runtime")
        .program;
    let asks: Vec<Vec<&str>> = match engine {
        "vllm" => vec![vec!["--help"], vec!["--version"]],
        _ => vec![
            vec!["-c", PYTHON_ENTRYPOINT, "--help"],
            vec!["-c", PYTHON_ENTRYPOINT, "serve", "--help"],
            vec!["-c", PYTHON_ENTRYPOINT, "--version"],
        ],
    };
    for args in asks {
        let mut command = std::process::Command::new(&program);
        command
            .args(&args)
            .env("CUDA_VISIBLE_DEVICES", "")
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped());
        let started = Instant::now();
        let output = spawn_owned(&mut command)
            .unwrap()
            .output_within(&[], Duration::from_secs(300))
            .unwrap();
        let said = String::from_utf8_lossy(&output.stdout);
        let shown: Vec<&str> = args
            .iter()
            .map(|arg| if arg.len() > 20 { "<entry point>" } else { arg })
            .collect();
        println!(
            "{engine}: {} {} -> {} in {}s: {}",
            program.display(),
            shown.join(" "),
            output.status,
            started.elapsed().as_secs(),
            said.lines().next().unwrap_or_default()
        );
        assert!(
            output.status.success(),
            "{engine} {args:?}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[test]
#[ignore = "installs the Python engines from the real package index; needs the network, gigabytes and minutes"]
fn the_python_engines_install_from_their_locks() {
    let root =
        PathBuf::from(std::env::var("IB_LIVE_ROOT").expect("IB_LIVE_ROOT names the sandbox"));
    let python = std::env::var("IB_LIVE_PYTHON").ok();
    let engines = std::env::var("IB_LIVE_ENGINES").unwrap_or_else(|_| "freetoken,vllm".into());
    let paths = ProductPaths::from_root(root.join("data"));
    let service = ProductService::open_with_validator(
        paths.clone(),
        "unused-control-binary".into(),
        Arc::new(AcceptAll),
    )
    .unwrap();
    for engine in engines.split(',') {
        install_live(&service, &paths, engine, python.clone());
    }
}

#[test]
#[ignore = "needs HTTPS_PROXY=http://127.0.0.1:9 in the environment, so that the real pip cannot reach the index"]
fn a_dead_package_index_is_worded_as_an_interrupted_download() {
    let proxy = std::env::var("HTTPS_PROXY").expect("HTTPS_PROXY names a closed port");
    let root =
        PathBuf::from(std::env::var("IB_LIVE_ROOT").expect("IB_LIVE_ROOT names the sandbox"));
    let python = std::env::var("IB_LIVE_PYTHON").ok();
    let paths = ProductPaths::from_root(root.join("data"));
    let service = ProductService::open_with_validator(
        paths,
        "unused-control-binary".into(),
        Arc::new(AcceptAll),
    )
    .unwrap();
    let found = service
        .dispatch(ProductAction::FindInstallPlan {
            backend: "freetoken".into(),
            variant: python,
        })
        .unwrap();
    let found = ended(&service, &found, Duration::from_secs(60));
    let plan: InstallPlan = serde_json::from_value(found.result.unwrap()).unwrap();

    let started = Instant::now();
    let id = service
        .dispatch(ProductAction::InstallRuntime {
            plan,
            runtime: None,
        })
        .unwrap();
    let job = ended(&service, &id, Duration::from_secs(600));

    println!(
        "proxy {proxy}: {:?} after {}s",
        job.status,
        started.elapsed().as_secs()
    );
    println!("error: {:?}", job.error);
    println!("result: {:?}", job.result);
    let log = std::fs::read_to_string(&job.log_path).unwrap_or_default();
    for line in log.lines().rev().take(4).collect::<Vec<_>>().iter().rev() {
        println!("    {line}");
    }
    assert_eq!(job.status, JobStatus::Failed);
    assert_eq!(
        job.error.as_deref(),
        Some("Installing the packages failed: the download was interrupted")
    );
    assert_eq!(
        job.result,
        Some(serde_json::json!({"error_code": "download_interrupted"}))
    );
}
