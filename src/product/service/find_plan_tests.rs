//! The service's `FindInstallPlan`: the build of llama.cpp it looks up follows the hardware
//! inventory the service holds, and the plan that goes to the window says which build it is. The
//! libraries of the PC are handed in, so no test depends on what the machine has installed.
#![cfg(all(target_os = "linux", target_arch = "x86_64"))]

use super::*;
use crate::backend_kind::GpuVendor;
use crate::product::recipes::{CudaRuntime, GpuStack};
use crate::product::{GpuDevice, ProductPaths};
use crate::testkit::TempDir;
use serde_json::json;

struct AcceptAll;

impl CatalogValidator for AcceptAll {
    fn validate(&self, _candidate: &Path) -> Result<(), Cause> {
        Ok(())
    }
}

fn service(tmp: &TempDir) -> ProductService {
    let paths = ProductPaths::from_root(tmp.join("app"));
    ProductService::open_with_validator(paths, "unused-control-binary".into(), Arc::new(AcceptAll))
        .unwrap()
}

fn with_card(service: &ProductService) {
    service.inner.snapshot.lock_recover().hardware.gpu = vec![GpuDevice {
        name: "NVIDIA GeForce RTX 5090".into(),
        memory_mib: Some(32_607),
        driver: Some("615.78.08".into()),
        compute_cap: None,
    }];
}

fn stack(cuda: &[u32]) -> GpuStack {
    GpuStack {
        vulkan_loader: true,
        vulkan_drivers: vec![GpuVendor::Nvidia],
        cuda_runtimes: cuda
            .iter()
            .map(|&major| (major, CudaRuntime::Fits))
            .collect(),
    }
}

#[test]
fn the_plan_follows_the_inventory_the_service_holds() {
    let tmp = TempDir::new("product-find-plan");
    let service = service(&tmp);
    // The service reads the inventory of the machine the test runs on when it opens.
    service.inner.snapshot.lock_recover().hardware.gpu.clear();
    let lookup = |stack: &GpuStack, variant: Option<&str>| {
        let (plan, _) = service
            .find_install_plan_with("llama-cpp", variant, stack)
            .unwrap();
        plan
    };

    let bare = lookup(&stack(&[13]), None);
    assert_eq!(bare["build"], json!({"kind": "cpu", "why": "no_card"}));
    assert!(bare["label"].as_str().unwrap().contains("cpu"));

    with_card(&service);
    let cuda = lookup(&stack(&[13]), None);
    assert_eq!(cuda["build"], json!({"kind": "cuda", "why": "nvidia_cuda"}));
    assert_eq!(cuda["known_download_bytes"], 233_670_050);
    let vulkan = lookup(&stack(&[]), None);
    assert_eq!(
        vulkan["build"],
        json!({"kind": "vulkan", "why": "nvidia_no_cuda"})
    );

    // A build the caller names is installed as named, on the same PC.
    let named = lookup(&stack(&[13]), Some("cpu"));
    assert_eq!(named["build"], json!({"kind": "cpu", "why": "requested"}));
}

#[test]
fn a_backend_that_comes_in_one_build_carries_no_choice() {
    let tmp = TempDir::new("product-find-plan-python");
    let service = service(&tmp);
    let python = tmp.write("python3", b"not run");
    let (plan, _) = service
        .find_install_plan_with("vllm", python.to_str(), &stack(&[]))
        .unwrap();
    assert!(plan.get("build").is_none(), "{plan}");
}

#[test]
fn only_recipes_using_host_libraries_scan_the_pc() {
    let scans = std::cell::Cell::new(0_u32);
    let scan = || {
        scans.set(scans.get() + 1);
        stack(&[13])
    };
    assert_eq!(super::actions::stack_for("llama-cpp", scan), stack(&[13]));
    assert_eq!(scans.get(), 1, "llama.cpp's build follows the libraries");
    for other in [
        "strata",
        "vllm",
        "freetoken",
        "ninfer",
        "no-such-engine",
        "",
    ] {
        let stack = super::actions::stack_for(other, scan);
        assert_eq!(stack, GpuStack::default(), "{other}");
    }
    assert_eq!(scans.get(), 1, "those recipes do not use host libraries");
    let poly = super::actions::stack_for("polystrata", scan);
    assert_eq!(
        poly,
        if cfg!(target_os = "linux") {
            stack(&[13])
        } else {
            GpuStack::default()
        }
    );
}
