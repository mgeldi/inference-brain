//! What `engine_facts` puts on the wire, written once by the Rust types and read by the window's own
//! schema.
//!
//! The window reads the document with the tolerant schema of `api/engines.ts`, and a tolerant reader
//! would hide a key the Rust side renamed. So the document is written here from the real types —
//! a Linux machine with a feed of releases and the offers on, the same without a feed, and a Windows
//! machine with WSL2 and a card, with nothing, and with a listing that failed — into
//! `desktop/ui/src/api/wire/engines.json`, compared with that file, and parsed by `enginesWire.test.ts`
//! (`desktop/ui/src/api/__tests__`). A Rust type that changes fails here until the file is
//! regenerated (`cargo test --locked regenerate_engines_wire -- --ignored`), and the file then fails
//! the schema until they agree.

use super::guided::Distribution;
use super::tests::{ListedWsl, pin};
use super::*;
use crate::product::types::{BuildChoice, BuildKind, BuildWhy, GpuDevice, RuntimeOwnership};
use crate::testkit::TempDir;
use serde_json::{Value, json};
use std::path::PathBuf;

fn wire_path() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("desktop/ui/src/api/wire/engines.json")
}

/// A feed that names `b11600` for llama.cpp, and covers the engines the product's own feeds
/// cover on this platform: llama.cpp's stable releases and the release archives of Basalt and Strata.
struct OneOffer;

impl ReleaseFeed for OneOffer {
    fn reads(&self) -> FeedReads<'_> {
        FeedReads::new(
            true,
            &[
                BackendKind::LlamaCpp,
                BackendKind::Basalt,
                BackendKind::Strata,
            ],
            offer,
        )
    }
}

/// The one llama.cpp offer of the fixture, and `None` for every other engine.
fn offer(kind: BackendKind, installed: &RuntimeRegistration) -> Option<NewerVersion> {
    (kind == BackendKind::LlamaCpp).then(|| NewerVersion {
        version: "b11600".to_owned(),
        plan: InstallPlan {
            id: installed.id.clone(),
            backend: "llama-cpp".to_owned(),
            label: "llama.cpp cpu (b11600)".to_owned(),
            version: "b11600".to_owned(),
            platform: ProductPlatform::Linux,
            architecture: "x86_64".to_owned(),
            source: crate::product::InstallSource::Archive {
                url: "https://downloads.example.org/llama-b11600.tar.gz".to_owned(),
                sha256: "0".repeat(64),
                format: crate::product::ArchiveFormat::TarGz,
                executable: PathBuf::from("llama-server"),
                required_files: Vec::new(),
                strip_components: 1,
            },
            validation_args: vec!["--version".to_owned()],
            known_download_bytes: Some(31_457_280),
            requirements: vec!["CPU inference is available.".to_owned()],
            build: Some(BuildChoice {
                kind: BuildKind::Cpu,
                why: BuildWhy::NoCard,
            }),
            variant: None,
        },
    })
}

fn registration(
    id: &str,
    kind: BackendKind,
    version: &str,
    ownership: RuntimeOwnership,
    program: PathBuf,
) -> RuntimeRegistration {
    RuntimeRegistration {
        id: id.to_owned(),
        backend: kind.as_str().to_owned(),
        label: id.to_owned(),
        version: version.to_owned(),
        program,
        runtime_dir: None,
        ownership,
        source: None,
        integrity: None,
        previous: Vec::new(),
    }
}

fn card() -> HardwareInventory {
    HardwareInventory {
        gpu: vec![GpuDevice {
            name: "NVIDIA GeForce RTX 5090".to_owned(),
            memory_mib: Some(32_768),
            driver: Some("581.42".to_owned()),
            compute_cap: None,
        }],
        ..HardwareInventory::default()
    }
}

fn as_json(facts: &EngineFacts) -> Value {
    serde_json::to_value(facts).expect("the facts are JSON")
}

struct UbuntuWithGpu;

impl WslReader for UbuntuWithGpu {
    fn distributions(&self) -> Result<Vec<Distribution>, guided::WslError> {
        Ok(vec![Distribution {
            name: "Ubuntu-24.04".to_owned(),
            version: 2,
        }])
    }

    fn gpu(&self, _: &Distribution) -> Option<String> {
        Some("NVIDIA GeForce RTX 5090, driver 581.42".to_owned())
    }
}

fn wire() -> Value {
    let temp = TempDir::new("engine-facts-wire");
    temp.write("llama-server", b"usage: llama-server --ctx-size N\n");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let path = temp.join("llama-server");
        let mut permissions = std::fs::metadata(&path).expect("the program").permissions();
        permissions.set_mode(0o755);
        std::fs::set_permissions(&path, permissions).expect("make it executable");
    }
    let present = temp.join("llama-server");
    let gone = PathBuf::from("/nonexistent/inference-brain/llama-server");
    // The product's own builds, as the folders of an install hold them: the processor build, and a
    // CUDA build whose check found no card (`device_check`).
    let cpu_folder = temp.join(pin());
    std::fs::create_dir_all(&cpu_folder).expect("the folder of the processor build");
    let cuda_folder = temp.join(format!("{}-cuda-13.5", pin()));
    std::fs::create_dir_all(&cuda_folder).expect("the folder of the CUDA build");
    std::fs::write(cuda_folder.join("libggml-cuda.so"), b"x").expect("its backend library");
    crate::product::device_check::write(
        &cuda_folder,
        &crate::product::device_check::DeviceCheck {
            gpu: false,
            devices: Vec::new(),
        },
    )
    .expect("its check");
    let in_folder = |id: &str, folder: &PathBuf| RuntimeRegistration {
        runtime_dir: Some(folder.clone()),
        ..registration(
            id,
            BackendKind::LlamaCpp,
            pin(),
            RuntimeOwnership::Managed,
            present.clone(),
        )
    };
    // The processor build again after a roll back: the CUDA build is the revision it kept.
    let rolled_back = RuntimeRegistration {
        previous: vec![crate::product::RuntimeRevision {
            version: pin().to_owned(),
            program: present.clone(),
            runtime_dir: Some(cuda_folder.clone()),
            source: None,
            integrity: None,
            label: None,
        }],
        ..in_folder("llama-cpp-back", &cpu_folder)
    };
    let runtimes = [
        in_folder("llama-cpp-cpu", &cpu_folder),
        in_folder("llama-cpp-cuda", &cuda_folder),
        rolled_back,
        registration(
            "llama-cpp",
            BackendKind::LlamaCpp,
            pin(),
            RuntimeOwnership::Managed,
            present.clone(),
        ),
        registration(
            "llama-cpp-old",
            BackendKind::LlamaCpp,
            "b11000",
            RuntimeOwnership::Managed,
            present.clone(),
        ),
        registration(
            "llama-cpp-own",
            BackendKind::LlamaCpp,
            "own",
            RuntimeOwnership::Adopted,
            present.clone(),
        ),
        registration(
            "llama-cpp-adopted",
            BackendKind::LlamaCpp,
            pin(),
            RuntimeOwnership::Adopted,
            present,
        ),
        registration(
            "llama-cpp-lost",
            BackendKind::LlamaCpp,
            pin(),
            RuntimeOwnership::Managed,
            gone.clone(),
        ),
        registration(
            "ninfer-0.7.0",
            BackendKind::NInfer,
            "0.7.0",
            RuntimeOwnership::Adopted,
            gone,
        ),
    ];
    let none = HardwareInventory::default();
    let ubuntu = || Box::new(UbuntuWithGpu) as Box<dyn WslReader>;
    let facts = |platform,
                 feed: Box<dyn ReleaseFeed>,
                 wsl: Box<dyn WslReader>,
                 hardware: &HardwareInventory,
                 offers| {
        // The libraries of a PC where CUDA 13 and Vulkan both work, so no test reads this machine's.
        let stack = crate::product::recipes::GpuStack {
            vulkan_loader: true,
            vulkan_drivers: vec![crate::backend_kind::GpuVendor::Nvidia],
            cuda_runtimes: vec![(13, crate::product::recipes::CudaRuntime::Fits)],
        };
        as_json(
            &Sources::with(platform, feed, wsl)
                .with_gpu_stack(stack)
                .facts(&runtimes, hardware, offers),
        )
    };
    json!({
        "linux_offers_on": facts(ProductPlatform::Linux, Box::new(OneOffer), ubuntu(), &card(), true),
        "linux_offers_off": facts(ProductPlatform::Linux, Box::new(OneOffer), ubuntu(), &card(), false),
        "linux_no_feed": facts(ProductPlatform::Linux, Box::new(NoFeed), ubuntu(), &card(), true),
        "windows_ready": facts(ProductPlatform::Windows, Box::new(NoFeed), ubuntu(), &card(), false),
        "windows_nothing": facts(ProductPlatform::Windows, Box::new(NoFeed), Box::new(ListedWsl(Ok(Vec::new()))), &none, false),
        "windows_wsl_failed": facts(ProductPlatform::Windows, Box::new(NoFeed), Box::new(ListedWsl(Err(()))), &card(), false),
    })
}

#[test]
fn the_engines_wire_file_is_what_the_rust_types_write() {
    let text = std::fs::read_to_string(wire_path()).expect("the engines wire file is there");
    let written: Value = serde_json::from_str(&text).expect("the engines wire file is JSON");
    assert_eq!(
        written,
        wire(),
        "desktop/ui/src/api/wire/engines.json is not what the Rust types write: run \
         `cargo test --locked regenerate_engines_wire -- --ignored`, read the diff, and make the \
         front end's schema agree"
    );
}

#[test]
#[ignore = "rewrites desktop/ui/src/api/wire/engines.json from the Rust types"]
fn regenerate_engines_wire() {
    let mut text = serde_json::to_string_pretty(&wire()).expect("the wire document");
    text.push('\n');
    std::fs::write(wire_path(), text).expect("write the wire file");
}

#[test]
fn the_document_covers_what_the_window_must_read() {
    let wire = wire();
    let builds = |key: &str| wire[key]["builds"].as_array().expect("builds").clone();
    let by_id = |key: &str, id: &str| {
        builds(key)
            .into_iter()
            .find(|build| build["runtime_id"] == id)
            .unwrap_or_else(|| panic!("{key}: no build {id}"))
    };
    // Where a build the product installed runs (`compute`): the processor build on a PC that could
    // use its card, a CUDA build that listed none with nothing better to offer, a PC with no card,
    // and no statement at all for an adopted build or another engine.
    assert_eq!(
        by_id("linux_offers_on", "llama-cpp-cpu")["compute"],
        json!({"on": "processor", "why": "cpu_build", "switch": {"kind": "cuda", "variant": "cuda-13.5"}})
    );
    assert_eq!(
        by_id("linux_offers_on", "llama-cpp-back")["compute"],
        json!({"on": "processor", "why": "cpu_build", "switch": {"kind": "cuda", "variant": "cuda-13.5", "kept": true}})
    );
    assert_eq!(
        by_id("linux_offers_on", "llama-cpp-cuda")["compute"],
        json!({"on": "processor", "why": "backend_not_loaded"})
    );
    assert_eq!(
        by_id("windows_ready", "llama-cpp-cpu")["compute"]["switch"],
        json!({"kind": "vulkan", "variant": "vulkan"})
    );
    assert_eq!(
        by_id("windows_nothing", "llama-cpp-cpu")["compute"],
        json!({"on": "processor"})
    );
    for id in [
        "llama-cpp-adopted",
        "llama-cpp-own",
        "ninfer-0.7.0",
        "llama-cpp",
    ] {
        assert!(
            by_id("linux_offers_on", id).get("compute").is_none(),
            "{id}"
        );
    }
    assert_eq!(
        by_id("linux_offers_on", "llama-cpp")["verification"],
        "tested"
    );
    assert_eq!(
        by_id("linux_offers_on", "llama-cpp")["newer"]["version"],
        "b11600"
    );
    assert_eq!(
        by_id("linux_offers_on", "llama-cpp-old")["verification"],
        "untested"
    );
    assert_eq!(
        by_id("linux_offers_on", "llama-cpp-own")["verification"],
        "untested"
    );
    assert_eq!(
        by_id("linux_offers_on", "llama-cpp-adopted")["verification"],
        "unverified"
    );
    assert_eq!(
        by_id("linux_offers_on", "llama-cpp-lost")["health"]["state"],
        "broken"
    );
    assert_eq!(
        by_id("linux_offers_on", "llama-cpp")["health"],
        json!({ "state": "ok" })
    );
    assert!(by_id("linux_offers_off", "llama-cpp")["newer"].is_null());
    assert_eq!(wire["linux_no_feed"]["offers_enabled"], true);
    assert_eq!(wire["linux_no_feed"]["offers_available"], false);
    let vllm = |key: &str| {
        wire[key]["backends"]
            .as_array()
            .expect("backends")
            .iter()
            .find(|backend| backend["backend"] == "vllm")
            .expect("vllm")
            .clone()
    };
    // The feed covers llama.cpp only; every other engine states that nothing is looked up for it,
    // so the window does not claim of it that a check found nothing newer.
    let source_of = |key: &str, backend: &str| {
        wire[key]["backends"]
            .as_array()
            .expect("backends")
            .iter()
            .find(|entry| entry["backend"] == backend)
            .expect("the engine")["newer_source"]
            .as_bool()
            .expect("a flag")
    };
    assert!(source_of("linux_offers_on", "llama-cpp"));
    assert!(!source_of("linux_offers_on", "vllm"));
    assert!(!source_of("linux_no_feed", "llama-cpp"));
    assert!(vllm("linux_offers_on")["guided"].is_null());
    assert_eq!(vllm("windows_ready")["guided"]["steps"][0]["done"], true);
    assert_eq!(vllm("windows_ready")["guided"]["steps"][1]["done"], true);
    assert_eq!(vllm("windows_nothing")["guided"]["steps"][0]["done"], false);
    assert_eq!(
        vllm("windows_wsl_failed")["guided"]["steps"][0]["done"],
        false
    );
    assert_eq!(
        vllm("windows_wsl_failed")["guided"]["steps"][1]["done"],
        false
    );
    assert_eq!(vllm("windows_ready")["runs_on"], json!(["CUDA 13.2"]));
}
