//! What the facts read: a path a registration names may be a FIFO that has no writer, a link to a
//! device that never ends, or a library beside the program that is one of those, and the read
//! still returns, with that build unknown. A rule that needs a process reads as unknown and starts
//! none. Each read runs on a thread of its own (`finishes`), so that a regression fails the test
//! instead of hanging it. Unix only: the subject is a FIFO, a device and a script.

use super::tests::{ListedWsl, pin};
use super::*;
use crate::backend_kind::engine::EngineSpec;
use crate::backend_kind::features::{Detect, Feature, FeatureDecl};
use crate::testkit::{TempDir, finishes};
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::PathBuf;

fn registered(id: &str, program: PathBuf) -> RuntimeRegistration {
    RuntimeRegistration {
        id: id.to_owned(),
        backend: BackendKind::LlamaCpp.as_str().to_owned(),
        label: id.to_owned(),
        // The build the product installed: the pin of the recipe, so the facts call it tested.
        version: pin().to_owned(),
        program,
        runtime_dir: None,
        ownership: RuntimeOwnership::Managed,
        source: None,
        integrity: None,
        previous: Vec::new(),
    }
}

fn executable(path: &Path) {
    let mut permissions = std::fs::metadata(path).expect("the file").permissions();
    permissions.set_mode(0o755);
    std::fs::set_permissions(path, permissions).expect("make it executable");
}

fn read(runtimes: Vec<RuntimeRegistration>) -> EngineFacts {
    finishes("the engine facts", move || {
        Sources::with(
            ProductPlatform::Linux,
            Box::new(NoFeed),
            Box::new(ListedWsl(Ok(Vec::new()))),
        )
        .facts(&runtimes, &HardwareInventory::default(), false)
    })
}

fn named<'a>(facts: &'a EngineFacts, id: &str) -> &'a EngineBuildFact {
    facts
        .builds
        .iter()
        .find(|build| build.runtime_id == id)
        .unwrap_or_else(|| panic!("no fact for {id}"))
}

#[test]
fn a_fifo_or_a_link_to_a_device_as_the_program_leaves_that_build_unknown_and_the_read_returns() {
    let temp = TempDir::new("reads-hostile-program");
    let fifo = temp.join("runtimes/pipe/llama-server");
    std::fs::create_dir_all(fifo.parent().expect("a directory")).expect("the directory");
    crate::testkit::make_fifo(&fifo);
    let device = temp.join("runtimes/device/llama-server");
    std::fs::create_dir_all(device.parent().expect("a directory")).expect("the directory");
    symlink("/dev/zero", &device).expect("link the device in");
    // A good build beside them, so that the read goes on past the hostile ones.
    let good = temp.write(
        "runtimes/good/llama-server",
        b"usage: llama-server --ctx-size N\n",
    );
    executable(&good);

    let facts = read(vec![
        registered("pipe", fifo),
        registered("device", device),
        registered("good", good),
    ]);

    for id in ["pipe", "device"] {
        let build = named(&facts, id);
        assert_eq!(build.verification, Verification::Unverified, "{id}");
        assert!(
            matches!(build.health, BuildHealth::Broken { .. }),
            "{id}: neither is a program that runs: {:?}",
            build.health
        );
    }
    assert_eq!(named(&facts, "good").verification, Verification::Tested);
}

#[test]
fn a_fifo_beside_the_program_where_its_libraries_would_be_leaves_the_build_unknown() {
    let temp = TempDir::new("reads-hostile-library");
    let program = temp.write(
        "runtimes/shared/llama-server",
        b"usage: llama-server --ctx-size N\n",
    );
    executable(&program);
    crate::testkit::make_fifo(&temp.join("runtimes/shared/libggml-base.so"));

    let facts = read(vec![registered("shared", program)]);

    let build = named(&facts, "shared");
    assert_eq!(
        build.verification,
        Verification::Unverified,
        "a library that cannot be read keeps the build from being read in full"
    );
    assert_eq!(build.health, BuildHealth::Ok, "the program itself runs");
}

#[test]
fn a_rule_that_needs_a_process_reads_as_unknown_and_starts_none() {
    let temp = TempDir::new("reads-no-programs");
    let marker = temp.join("started");
    // If the build were read with a host that runs programs, this script would print a version that
    // satisfies the rule below, and leave the marker.
    let program = temp.write(
        "runtimes/probe/llama-server",
        format!(
            "#!/bin/sh\ntouch '{}'\necho 'llama-server 9.0'\n",
            marker.display()
        ),
    );
    executable(&program);
    let mut spec = *BackendKind::LlamaCpp.spec();
    spec.features = Box::leak(Box::new([FeatureDecl {
        feature: Feature("serves"),
        detect: Detect::VersionOutput {
            args: &["--version"],
            at_least: "1.0",
        },
    }]));
    let spec: &'static EngineSpec = Box::leak(Box::new(spec));

    let facts = finishes("the engine facts", move || {
        Sources::over(
            ProductPlatform::Linux,
            Box::new(NoFeed),
            Box::new(ListedWsl(Ok(Vec::new()))),
            move |_| spec,
        )
        .facts(
            &[registered("probe", program)],
            &HardwareInventory::default(),
            false,
        )
    });

    assert_eq!(
        named(&facts, "probe").verification,
        Verification::Unverified,
        "a rule nobody could run says nothing about the build"
    );
    assert!(!marker.exists(), "the program was started");
}
