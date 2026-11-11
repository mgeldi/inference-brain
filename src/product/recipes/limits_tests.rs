//! The pinned llama.cpp release files: one per platform and variant, none for any other pair.
use super::*;

#[test]
fn each_platform_and_variant_has_its_own_release_file() {
    let cases = [
        (ProductPlatform::Linux, Variant::Cpu, "ubuntu-x64.tar.gz"),
        (
            ProductPlatform::Linux,
            Variant::Vulkan,
            "ubuntu-vulkan-x64.tar.gz",
        ),
        (
            ProductPlatform::Linux,
            Variant::Cuda12,
            "ubuntu-cuda-12.8-x64.tar.gz",
        ),
        (
            ProductPlatform::Linux,
            Variant::Cuda13,
            "ubuntu-cuda-13.4-x64.tar.gz",
        ),
        (
            ProductPlatform::Linux,
            Variant::Rocm,
            "ubuntu-rocm-10.0-x64.tar.gz",
        ),
        (ProductPlatform::Windows, Variant::Cpu, "win-cpu-x64.zip"),
        (
            ProductPlatform::Windows,
            Variant::Cuda13,
            "win-cuda-13.4-x64.zip",
        ),
        (
            ProductPlatform::Windows,
            Variant::Vulkan,
            "win-vulkan-x64.zip",
        ),
    ];
    for (platform, variant, ends_with) in cases {
        let key = variant.key();
        let asset = llama_asset(&platform, variant).expect("a release file");
        assert!(asset.name.ends_with(ends_with), "{key}: {}", asset.name);
        assert_eq!(asset.sha256.len(), 64, "{key}");
        assert!(asset.bytes > 0, "{key}");
        let archive_is_zip = matches!(asset.format, ArchiveFormat::Zip);
        assert_eq!(
            archive_is_zip,
            platform == ProductPlatform::Windows,
            "{key}"
        );
    }
}

#[test]
fn a_variant_without_a_release_file_has_none() {
    for variant in [Variant::Cuda12, Variant::Rocm] {
        assert!(
            llama_asset(&ProductPlatform::Windows, variant).is_none(),
            "{}",
            variant.key()
        );
    }
    // A name that is none of the variants is no variant at all; `cuda` alone does not say which.
    for key in ["cuda", "rocm", "", "CPU", "vulkan "] {
        assert!(Variant::from_key(key).is_none(), "{key:?}");
    }
}
