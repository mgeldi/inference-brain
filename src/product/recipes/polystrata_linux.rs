//! Linux x64 PolyStrata: the release engine, its matching Python server, and Strata's interpreter.

use super::windows_optional::{
    POLY_VERSION, Zip, poly_server_part, require_card, supported_cap, total_bytes,
};
use super::{PcFacts, RecipeError, notes, strata};
use crate::product::DriverVersion;
use crate::product::types::{
    InstallPlan, InstallSource, ProductPlatform, SystemRequirement, ValidationCheck,
};
use std::path::PathBuf;

const ENGINE: Zip = Zip {
    url: "https://github.com/simplexai-labs/PolyStrata/releases/download/v0.2.20-poly.13/strata-poly-linux-x64-cuda13-3a6089fcbb7c60ba.tar.gz",
    sha256: "11a4de913ee0361530b47d54a403eca5bb79a3a7d8cc5181f1d6d4151279a6f3",
    bytes: 116_601_731,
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
    let parts = vec![
        strata::linux_python_part(""),
        poly_server_part(),
        ENGINE.tar_gz_part("engine-poly", 0, &[]),
    ];
    Ok(InstallPlan {
        id: "polystrata".into(),
        backend: "polystrata".into(),
        label: format!("PolyStrata {POLY_VERSION} (CUDA 13)"),
        version: POLY_VERSION.into(),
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
    })
}
