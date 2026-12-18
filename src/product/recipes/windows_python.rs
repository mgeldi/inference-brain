//! Portable CPython and hash-locked native Windows wheels for FreeToken and vLLM.

use super::python_lock::PythonLock;
use super::{PcFacts, RecipeError, notes, windows_optional};
use crate::backend_kind::BackendKind;
use crate::product::DriverVersion;
use crate::product::types::{
    ArchiveFormat, ArchivePart, InstallPlan, InstallSource, ProductPlatform,
};

pub(crate) const PLATFORM: &str = "windows-x86_64";
pub(crate) use crate::backends::program::WINDOWS_PYTHON as PYTHON;

pub(super) use super::python_lock_data::WINDOWS_LOCKS as LOCKS;

pub(super) fn lock_for(engine: &str) -> Option<&'static PythonLock> {
    LOCKS.iter().find(|lock| lock.engine == engine)
}

pub(super) fn requirement(kind: BackendKind) -> &'static str {
    if kind == BackendKind::Vllm {
        notes::VLLM_WINDOWS_CUDA
    } else {
        notes::FREETOKEN_WINDOWS_CUDA
    }
}

pub(super) fn plan(kind: BackendKind, facts: &PcFacts<'_>) -> Result<InstallPlan, RecipeError> {
    let (name, driver, check) = if kind == BackendKind::Vllm {
        (
            "vLLM",
            DriverVersion::new(595, 58),
            "import torch; import vllm._C_stable_libtorch; from vllm.entrypoints.cli.main import main",
        )
    } else {
        (
            "FreeToken",
            DriverVersion::new(580, 88),
            "import torch; from freetoken.cli import main",
        )
    };
    let requirement = requirement(kind);
    windows_optional::require_card(facts, name, requirement, |gpu| {
        gpu.compute_cap.is_some_and(windows_optional::supported_cap)
            && gpu.driver_version().is_some_and(|found| found >= driver)
    })?;
    let engine = kind.as_str();
    let lock = lock_for(engine).ok_or(RecipeError::NoLock { engine })?;
    Ok(InstallPlan {
        id: engine.into(),
        backend: engine.into(),
        label: format!("{name} {} (Windows CUDA)", lock.version),
        version: lock.version.into(),
        platform: ProductPlatform::Windows,
        architecture: "x86_64".into(),
        source: InstallSource::PythonEnvironment {
            python: PYTHON.into(),
            packages: vec![lock.requirement.into()],
            executable: PYTHON.into(),
            lock: lock.reference(),
        },
        validation_args: vec!["-c".into(), check.into()],
        known_download_bytes: None,
        requirements: vec![requirement.into(), notes::WINDOWS_PYTHON_BUNDLED.into()],
        build: None,
        variant: None,
    })
}

pub(crate) fn bootstrap(lock: &PythonLock) -> Option<ArchivePart> {
    if lock.platform != PLATFORM {
        return None;
    }
    let (file, digest, bytes) = if lock.engine == "vllm" {
        (
            "20261124/cpython-3.14.10%2B20261124-x86_64-pc-windows-msvc-install_only_stripped.tar.gz",
            "72d45d2d16c509293999550c684003b0411ab9ec6e473675d1df2af5be050790",
            23_700_552,
        )
    } else {
        (
            "20261124/cpython-3.12.16%2B20261124-x86_64-pc-windows-msvc-install_only_stripped.tar.gz",
            "96694b50dcfde13d56e40346ddaa552a9cd650290e9b933cecf83c1d82226960",
            22_388_338,
        )
    };
    Some(ArchivePart {
        url: format!(
            "https://github.com/astral-sh/python-build-standalone/releases/download/{file}"
        ),
        sha256: digest.into(),
        bytes: Some(bytes),
        format: ArchiveFormat::TarGz,
        dest: "".into(),
        strip_components: 0,
        include: Vec::new(),
        exclude: Vec::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::product::recipes::{TestPc, find_on, python_lock, support_matrix_for};
    use crate::product::{ComputeCap, GpuDevice};

    #[test]
    fn the_vllm_row_says_its_port_was_not_tested_on_an_rtx_50_card() {
        // The port reports a real-model run on an RTX 3090 for v0.34.0-win-cu132-py314.
        let row = |platform| {
            support_matrix_for(&platform)
                .into_iter()
                .find(|row| row.backend == "vllm")
                .unwrap()
        };
        let windows = row(ProductPlatform::Windows);
        assert_eq!(windows.requirements, [notes::VLLM_WINDOWS_CUDA]);
        assert_eq!(
            windows.limitations,
            [notes::UNTESTED, notes::VLLM_NOT_RUN_ON_RTX50]
        );
        let linux = row(ProductPlatform::Linux);
        assert!(
            !linux
                .limitations
                .iter()
                .any(|line| line == notes::VLLM_NOT_RUN_ON_RTX50)
        );
        // The pin, the package and the import check of the plan.
        let lock = lock_for("vllm").unwrap();
        assert_eq!((lock.version, lock.requirement), ("0.34.0", "vllm==0.34.0"));
        assert!(lock.text.contains("vllm-0.34.0-cp314-cp314-win_amd64.whl"));
        assert!(
            lock.text
                .contains("torch-2.14.0%2Bcu132-cp314-cp314-win_amd64.whl")
        );
    }

    #[test]
    fn all_six_windows_recipes_resolve_for_a_5090_without_system_python() {
        let mut pc = TestPc::default();
        pc.hardware.gpu.push(GpuDevice {
            name: "NVIDIA GeForce RTX 5090".into(),
            driver: Some("621.01".into()),
            compute_cap: Some(ComputeCap::new(12, 0)),
            memory_mib: Some(32_768),
        });
        for row in support_matrix_for(&ProductPlatform::Windows) {
            assert!(row.install_available, "{}", row.backend);
            let plan = find_on(
                ProductPlatform::Windows,
                "x86_64",
                &row.backend,
                None,
                &pc.facts(),
            )
            .unwrap();
            if let InstallSource::PythonEnvironment {
                python,
                executable,
                lock,
                ..
            } = plan.source
            {
                assert_eq!(python, std::path::Path::new(PYTHON));
                assert_eq!(executable, python);
                let lock = python_lock::by_reference(&lock).unwrap();
                assert_eq!(lock.engine, row.backend);
                assert!(bootstrap(lock).is_some());
                assert!(lock.text.contains("--require-hashes"));
                assert!(lock.package_count() > 60);
            }
        }
    }
}
