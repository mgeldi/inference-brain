//! The hardware inventory asks the `nvidia-smi` it located and reports no card, not an error,
//! when that program cannot run, and the inventory of a Linux host reads the AMD and Intel cards of
//! the kernel's `sysfs` behind the rows of `nvidia-smi`.
use super::*;
use crate::testkit::TempDir;
use crate::testkit::backend::write_fake_server;

struct AcceptAll;

impl CatalogValidator for AcceptAll {
    fn validate(&self, _candidate: &Path) -> Result<(), Cause> {
        Ok(())
    }
}

#[test]
fn the_cards_are_the_rows_the_located_nvidia_smi_prints() {
    let temp = TempDir::new("product-hardware");
    let program = temp.join("nvidia-smi");
    write_fake_server(
        &program,
        "#!/usr/bin/env bash\necho 'NVIDIA RTX, 32768, 570.1'\necho 'Second card'\n",
    );

    let gpus = query_gpus(&program);

    assert_eq!(gpus.len(), 2);
    assert_eq!(gpus[0].name, "NVIDIA RTX");
    assert_eq!(gpus[0].memory_mib, Some(32_768));
    assert_eq!(gpus[1].name, "Second card");
}

#[test]
fn a_located_nvidia_smi_that_fails_or_is_gone_lists_no_cards() {
    let temp = TempDir::new("product-hardware");
    let failing = temp.join("nvidia-smi");
    write_fake_server(
        &failing,
        "#!/usr/bin/env bash\necho 'NVIDIA-SMI has failed because it could not talk to the driver'\nexit 9\n",
    );

    assert!(query_gpus(&failing).is_empty());
    assert!(query_gpus(&temp.join("missing")).is_empty());
}

/// The `sysfs` of a PC of the test's own: a discrete AMD card (`744c`, `gpu_metrics` format
/// revision 1, 24 GiB, `amdgpu`) and the Radeon graphics of the processor beside it (`13c0`,
/// revision 2), which the inventory leaves out. The DRM root and the PCI id database are answered,
/// so the test names them to the service and reads nothing of the system's own `sysfs`.
fn sysfs_roots(temp: &TempDir) -> SysfsRoots {
    let root = temp.join("sys");
    for (number, address, device_id, revision) in [
        ("card1", "0000:03:00.0", "0x744c", 1),
        ("card0", "0000:00:08.0", "0x13c0", 2),
    ] {
        let device = root.join("pci").join(address);
        std::fs::create_dir_all(&device).unwrap();
        for (name, text) in [
            ("vendor", "0x1002"),
            ("device", device_id),
            ("class", "0x030200"),
            ("mem_info_vram_total", "25769803776"),
        ] {
            std::fs::write(device.join(name), format!("{text}\n")).unwrap();
        }
        // The format revision that tells a discrete card from the graphics of the processor.
        std::fs::write(device.join("gpu_metrics"), [120, 0, revision, 0]).unwrap();
        std::fs::create_dir_all(root.join("drivers/amdgpu")).unwrap();
        std::os::unix::fs::symlink("../../drivers/amdgpu", device.join("driver")).unwrap();
        let card = root.join("drm").join(number);
        std::fs::create_dir_all(&card).unwrap();
        std::os::unix::fs::symlink(format!("../../pci/{address}"), card.join("device")).unwrap();
    }
    let ids = root.join("pci.ids");
    std::fs::write(
        &ids,
        "1002  Advanced Micro Devices, Inc. [AMD/ATI]\n\
         \t744c  Navi 31 [Radeon RX 7900 XT/7900 XTX/7900 GRE/7900M]\n\
         \t13c0  Granite Ridge [Radeon 610M]\n",
    )
    .unwrap();
    SysfsRoots {
        drm: root.join("drm"),
        pci_ids: vec![ids],
    }
}

/// A `nvidia-smi` of the test's own, printing the one row of a GeForce.
fn nvidia_smi(temp: &TempDir) -> PathBuf {
    let bin = temp.join("bin");
    write_fake_server(
        &bin.join("nvidia-smi"),
        "#!/usr/bin/env bash\necho 'NVIDIA RTX, 32768, 570.1, 12.0'\n",
    );
    bin
}

#[test]
fn the_inventory_lists_the_rows_of_nvidia_smi_and_then_the_discrete_amd_card_of_sysfs() {
    let temp = TempDir::new("product-hardware");
    let bin = nvidia_smi(&temp);
    let paths = ProductPaths::from_root(temp.join("app"));
    let service = ProductService::open_with_hardware(
        paths,
        "unused-control-binary".into(),
        Arc::new(AcceptAll),
        bin.as_os_str(),
        sysfs_roots(&temp),
    )
    .unwrap();

    let cards = service.snapshot().hardware.gpu;
    let names: Vec<&str> = cards.iter().map(|card| card.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "NVIDIA RTX",
            "AMD Radeon RX 7900 XT/7900 XTX/7900 GRE/7900M"
        ]
    );
    assert_eq!(cards[0].memory_mib, Some(32_768));
    assert_eq!(cards[0].driver.as_deref(), Some("570.1"));
    assert_eq!(cards[1].memory_mib, Some(24_576));
    assert_eq!(cards[1].driver.as_deref(), Some("amdgpu"));
    assert_eq!(cards[1].compute_cap, None);
}

#[test]
fn a_host_whose_sysfs_holds_only_the_processor_graphics_lists_its_nvidia_cards_alone() {
    let temp = TempDir::new("product-hardware");
    let bin = nvidia_smi(&temp);
    let roots = sysfs_roots(&temp);
    // The discrete card is gone: what is left is the graphics of the processor, at `0000:00:08.0`.
    std::fs::remove_dir_all(temp.join("sys/pci/0000:03:00.0")).unwrap();
    std::fs::remove_dir_all(temp.join("sys/drm/card1")).unwrap();
    let paths = ProductPaths::from_root(temp.join("app"));
    let service = ProductService::open_with_hardware(
        paths,
        "unused-control-binary".into(),
        Arc::new(AcceptAll),
        bin.as_os_str(),
        roots,
    )
    .unwrap();

    let hardware = service.snapshot().hardware;
    let names: Vec<&str> = hardware.gpu.iter().map(|card| card.name.as_str()).collect();
    assert_eq!(names, ["NVIDIA RTX"]);
}
