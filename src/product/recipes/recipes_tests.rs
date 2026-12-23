//! The pinned install recipes and the support matrix. `llama` is called with both platforms
//! so the Windows table is checked on a Linux host; `find` is checked for the host it runs on.

use super::{LLAMA_RELEASE, llama, support_matrix};
use crate::backend_kind::BackendKind;
use crate::product::types::{ArchiveFormat, InstallSource, ProductPlatform};

const ARCH: &str = "x86_64";

fn archive_of(platform: ProductPlatform, variant: &str) -> (super::InstallPlan, Archive) {
    let plan = llama(platform, ARCH.into(), variant).unwrap();
    let InstallSource::Archive {
        url,
        sha256,
        format,
        executable,
        required_files,
        strip_components,
    } = plan.source.clone()
    else {
        panic!("a llama.cpp recipe is a release archive");
    };
    let archive = Archive {
        url,
        sha256,
        format,
        executable,
        required_files,
        strip_components,
    };
    (plan, archive)
}

struct Archive {
    url: String,
    sha256: String,
    format: ArchiveFormat,
    executable: std::path::PathBuf,
    required_files: Vec<std::path::PathBuf>,
    strip_components: usize,
}

#[test]
fn llama_cpp_recipe_pins_version_and_checksums() {
    let mut digests = Vec::new();
    for (platform, variant) in [
        (ProductPlatform::Linux, "cpu"),
        (ProductPlatform::Linux, "vulkan"),
        (ProductPlatform::Linux, "cuda-12.8"),
        (ProductPlatform::Linux, "cuda-13.5"),
        (ProductPlatform::Linux, "rocm-10.0"),
        (ProductPlatform::Windows, "cpu"),
        (ProductPlatform::Windows, "vulkan"),
    ] {
        let what = format!("{platform:?} {variant}");
        let (plan, archive) = archive_of(platform.clone(), variant);

        // Upstream publishes no newer ROCm file for Linux.
        let pin = match variant {
            "rocm-10.0" => "b13468",
            _ => LLAMA_RELEASE,
        };
        assert_eq!(plan.version, pin, "{what}");
        assert!(
            plan.label.contains(pin) && plan.label.contains(variant),
            "{what}"
        );
        assert_eq!(
            (plan.id.as_str(), plan.backend.as_str()),
            ("llama-cpp", "llama-cpp")
        );
        assert_eq!(
            (plan.platform.clone(), plan.architecture.as_str()),
            (platform.clone(), ARCH)
        );
        assert_eq!(plan.validation_args, ["--version"], "{what}");
        assert!(
            plan.known_download_bytes
                .is_some_and(|bytes| bytes > 1_000_000),
            "{what}"
        );

        let release = format!(
            "https://github.com/ggml-org/llama.cpp/releases/download/{pin}/llama-{pin}-bin-"
        );
        assert!(archive.url.starts_with(&release), "{what}: {}", archive.url);
        assert_eq!(
            archive.url.contains("vulkan"),
            variant == "vulkan",
            "{what}: {}",
            archive.url
        );
        assert_eq!(archive.sha256.len(), 64, "{what}");
        assert!(
            archive
                .sha256
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte)),
            "{what}: the digest must be lowercase hex: {}",
            archive.sha256
        );
        digests.push(archive.sha256.clone());

        match platform {
            ProductPlatform::Linux => {
                assert!(matches!(archive.format, ArchiveFormat::TarGz), "{what}");
                assert!(archive.url.ends_with(".tar.gz") && archive.url.contains("ubuntu"));
                assert_eq!(
                    archive.strip_components, 1,
                    "the release has one top directory"
                );
                assert_eq!(archive.executable, std::path::Path::new("llama-server"));
                assert_eq!(
                    archive.required_files,
                    [std::path::PathBuf::from("libllama-server-impl.so")]
                );
            }
            _ => {
                assert!(matches!(archive.format, ArchiveFormat::Zip), "{what}");
                assert!(archive.url.ends_with(".zip") && archive.url.contains("-win-"));
                assert_eq!(archive.strip_components, 0, "the zip has no top directory");
                assert_eq!(archive.executable, std::path::Path::new("llama-server.exe"));
                assert_eq!(
                    archive.required_files,
                    [std::path::PathBuf::from("llama-server-impl.dll")]
                );
            }
        }
    }
    digests.sort();
    digests.dedup();
    assert_eq!(digests.len(), 7, "every asset has its own pinned digest");
}

#[test]
fn llama_cpp_recipe_rejects_unknown_variants_and_unsupported_platforms() {
    for (platform, variant) in [
        (ProductPlatform::Linux, "cuda"),
        (ProductPlatform::Linux, ""),
        (ProductPlatform::Windows, "CPU"),
        (ProductPlatform::Other, "cpu"),
    ] {
        let error = llama(platform.clone(), ARCH.into(), variant)
            .unwrap_err()
            .to_string();
        assert_eq!(
            error,
            format!("unsupported llama.cpp variant `{variant}` for {platform:?}")
        );
    }
}

#[test]
fn unknown_backend_name_is_rejected() {
    for name in ["nope", "", "LLAMA-CPP", "llama-cpp ", "llama.cpp", "vllm\n"] {
        let error = name.parse::<BackendKind>().unwrap_err().to_string();
        assert_eq!(error, format!("unknown backend `{name}`"));
    }
    for kind in BackendKind::ALL {
        assert_eq!(kind.as_str().parse::<BackendKind>(), Ok(kind));
    }
}

#[test]
fn every_backend_kind_has_a_support_matrix_row() {
    let matrix = support_matrix();

    let rows: Vec<&str> = matrix.iter().map(|row| row.backend.as_str()).collect();
    let kinds: Vec<&str> = BackendKind::ALL
        .into_iter()
        .map(BackendKind::as_str)
        .collect();
    assert_eq!(
        rows, kinds,
        "one row per backend, in the order of BackendKind::ALL"
    );
    for row in &matrix {
        assert_eq!(row.platform, ProductPlatform::current(), "{}", row.backend);
        assert!(
            !row.limitations.is_empty(),
            "{}: the qualification caveat is always listed",
            row.backend
        );
        assert!(
            !row.locally_qualified,
            "{}: availability is not qualification",
            row.backend
        );
        assert!(
            !row.install_available || row.native_supported,
            "{}: installable but unsupported",
            row.backend
        );
    }
}

#[cfg(all(target_arch = "x86_64", target_os = "linux"))]
mod host_recipes {
    use super::*;
    use crate::product::recipes::llama_build::TestPc;
    use crate::product::recipes::{GpuStack, InstallPlan, RecipeError, notes};
    use crate::testkit::TempDir;

    /// `find` for a PC without a card or a library, as the first tests of this module ask.
    fn find(backend: &str, variant: Option<&str>) -> Result<InstallPlan, RecipeError> {
        crate::product::recipes::find(backend, variant, &TestPc::default().facts())
    }

    /// `find` for a PC with one NVIDIA card of the machine this recipe was written on (an RTX 5090,
    /// driver 615.78, compute capability 12.0): the card Strata's recipe needs to choose a build.
    fn find_with_card(backend: &str, variant: Option<&str>) -> Result<InstallPlan, RecipeError> {
        let pc = TestPc {
            hardware: crate::product::HardwareInventory {
                gpu: vec![crate::product::GpuDevice {
                    name: "NVIDIA GeForce RTX 5090".into(),
                    memory_mib: Some(32_768),
                    driver: Some("615.78.08".into()),
                    compute_cap: Some(crate::product::ComputeCap::new(12, 0)),
                }],
                ..Default::default()
            },
            stack: GpuStack {
                cuda_runtimes: vec![(13, crate::product::recipes::CudaRuntime::Fits)],
                ..GpuStack::default()
            },
        };
        crate::product::recipes::find(backend, variant, &pc.facts())
    }

    #[test]
    fn cuda_engines_are_refused_in_words_on_a_pc_without_a_suitable_card() {
        // The wording of every refusal is pinned with the error type (`recipes::error::tests`); the
        // following engines offer an install on Linux and
        // judge the card before anything is downloaded.
        let matrix = support_matrix();
        for (kind, requirement) in [
            (BackendKind::NInfer, notes::NINFER_LINUX_REQUIREMENT),
            (BackendKind::PolyStrata, notes::POLY_LINUX),
            (BackendKind::Edge0, notes::LINUX_RTX_CUDA13),
        ] {
            let name = kind.as_str();
            for variant in [None, Some("/usr/bin/python3")] {
                let error = find(name, variant).unwrap_err();
                assert!(
                    matches!(error, RecipeError::CudaEngine { requirement: said, .. } if said == requirement),
                    "{name} with variant {variant:?}: {error}"
                );
            }
            let row = matrix.iter().find(|row| row.backend == name).unwrap();
            assert!(row.native_supported && row.install_available, "{name}");
        }
    }

    #[test]
    fn the_matrix_offers_an_install_exactly_where_find_can_resolve_a_recipe() {
        let tmp = TempDir::new("product-recipes-python");
        let interpreter = tmp.write("python3", b"not run: only checked for existence");
        for row in support_matrix() {
            // The variant is a Python interpreter for the Python backends, a build name for
            // llama.cpp and ignored by the rest.
            let variant = matches!(row.backend.as_str(), "freetoken" | "vllm")
                .then(|| interpreter.to_str().unwrap());
            // A PC with an NVIDIA card: Strata's recipe is chosen from the card, and a PC with none
            // is refused in words of its own (`strata_tests`).
            let found = find_with_card(&row.backend, variant);
            assert_eq!(
                found.is_ok(),
                row.install_available,
                "{}: {:?}",
                row.backend,
                found.err()
            );
        }
    }

    #[test]
    fn python_backends_pin_an_exact_package_version_in_an_isolated_environment() {
        let tmp = TempDir::new("product-recipes-pins");
        let interpreter = tmp.write("python3", b"x");
        for (backend, package, program) in [
            ("freetoken", "freetoken[accel]==0.2.5", "bin/python"),
            ("vllm", "vllm==0.35.0", "bin/vllm"),
        ] {
            let plan = find(backend, interpreter.to_str()).unwrap();

            let InstallSource::PythonEnvironment {
                python,
                packages,
                executable,
                lock: _,
            } = plan.source
            else {
                panic!("{backend}: a Python backend installs into an environment");
            };
            assert_eq!(python, interpreter);
            assert_eq!(packages, [package]);
            assert_eq!(executable, std::path::Path::new(program));
            assert_eq!(plan.platform, ProductPlatform::Linux);
            assert_eq!(
                plan.validation_args[0], "-c",
                "the check imports the package"
            );
        }
    }

    #[test]
    fn a_python_backend_needs_an_interpreter_that_exists() {
        let error = find("vllm", Some("/no/such/dir/python3"))
            .unwrap_err()
            .to_string();
        assert_eq!(
            error,
            "Python interpreter /no/such/dir/python3 does not exist"
        );
    }

    #[test]
    fn find_for_a_pc_without_a_card_selects_the_cpu_build_and_vulkan_is_a_variant() {
        let cpu = find("llama-cpp", None).unwrap();
        let (_, expected) = archive_of(ProductPlatform::Linux, "cpu");
        let InstallSource::Archive { url, .. } = cpu.source else {
            panic!("an archive recipe")
        };
        assert_eq!(url, expected.url);

        let vulkan = find("llama-cpp", Some("vulkan")).unwrap();
        assert!(vulkan.label.contains("vulkan"));
        assert!(
            find("llama-cpp", Some("cuda"))
                .unwrap_err()
                .to_string()
                .contains("unsupported llama.cpp variant")
        );
    }

    #[test]
    fn find_names_the_backend_it_does_not_know() {
        assert_eq!(
            find("nope", None).unwrap_err().to_string(),
            "unknown backend `nope`"
        );
    }
}
