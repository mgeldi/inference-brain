//! Linux x64 PolyStrata: the release engine, its matching Python server, and Strata's interpreter.

use super::windows_optional::{
    POLY_VERSION, PolyBuild, Zip, poly_server_part, require_card, supported_cap, total_bytes,
};
use super::{PcFacts, RecipeError, notes, strata};
use crate::product::DriverVersion;
use crate::product::types::{
    InstallPlan, InstallSource, ProductPlatform, SystemRequirement, ValidationCheck,
};
use std::path::PathBuf;

const ENGINE: Zip = Zip {
    url: "https://github.com/simplexai-labs/PolyStrata/releases/download/v0.2.20-poly.17/strata-poly-linux-x64-cuda13-09460b8a0ef23008.tar.gz",
    sha256: "3aaaa182fbf10d58b6f9e47f4b82ad76d02dee357c56adf4057199bda328d0cc",
    bytes: 123_345_768,
};

const PYTHON: &str = "python/bin/python3";
const CHECK: &str = r#"
import subprocess, sys
from pathlib import Path

root = Path(sys.executable).parent.parent.parent
sys.path.insert(0, str(root / 'terminal'))
import serve.server

result = subprocess.run([str(root / 'engine-poly' / 'strata-poly'), '--help'],
                        stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=25)
if result.returncode != 2 or b'usage: strata-poly --model' not in result.stdout:
    sys.exit('PolyStrata help did not run: ' + result.stdout.decode(errors='replace'))
"#;

pub(super) fn plan(facts: &PcFacts<'_>) -> Result<InstallPlan, RecipeError> {
    // The binary was built with CUDA 13.0. Every detected CUDA 13 runtime qualifies, including
    // those older than the 13.5 minor version the llama.cpp build needs.
    let has_runtime = facts
        .stack
        .cuda_runtimes
        .iter()
        .any(|(major, _)| *major == 13);
    require_card(facts, "PolyStrata", notes::POLY_LINUX, |gpu| {
        has_runtime
            && gpu.compute_cap.is_some_and(supported_cap)
            && gpu
                .driver_version()
                .is_some_and(|driver| driver >= DriverVersion::new(580, 65))
    })?;
    Ok(plan_of(PolyBuild {
        version: POLY_VERSION.into(),
        engine: ENGINE.tar_gz_part("engine-poly", 0, &[]),
        server: poly_server_part(),
    }))
}

/// The plan of one PolyStrata build on Linux.
pub(super) fn plan_of(build: PolyBuild) -> InstallPlan {
    let parts = vec![strata::linux_python_part(""), build.server, build.engine];
    InstallPlan {
        id: "polystrata".into(),
        backend: "polystrata".into(),
        label: format!("PolyStrata {} (CUDA 13)", build.version),
        version: build.version,
        platform: ProductPlatform::Linux,
        architecture: "x86_64".into(),
        known_download_bytes: total_bytes(&parts),
        source: InstallSource::Archives {
            parts,
            executable: PYTHON.into(),
            required_files: [
                "terminal/serve/server.py",
                "LICENSE",
                "engine-poly/strata-poly",
                "engine-poly/BUILD.json",
            ]
            .map(PathBuf::from)
            .to_vec(),
            checks: vec![ValidationCheck {
                label: "the PolyStrata server import and engine help".into(),
                program: PYTHON.into(),
                args: ["-B", "-I", "-c", CHECK].map(String::from).to_vec(),
            }],
            system_requirements: vec![SystemRequirement::Glibcxx {
                minimum: "3.4.30".into(),
            }],
        },
        validation_args: Vec::new(),
        requirements: vec![notes::POLY_LINUX.into()],
        build: None,
        variant: None,
    }
}
