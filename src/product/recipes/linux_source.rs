//! The Linux recipes of Edge0, PolyStrata and NInfer: a pinned source tree, compiled on this PC.
//!
//! None of the three makers publishes a Linux binary, so each plan is an `InstallSource::SourceBuild`:
//! the source archive and, for the Strata family, the ggml source and the Python of Strata's Linux
//! Control bundle are fetched (every one pinned by its SHA-256), unpacked into a build folder of the
//! job's staging, and compiled by runs of the PC's own `cmake` with the PC's own CUDA Toolkit, Ninja
//! and C++ compiler. The product installs none of those and never asks for administrator rights; the
//! install judges them before a byte is downloaded (`archive::toolchain`). No step runs pip, uv or
//! git, and the build is told where ggml is (`-DSTRATA_GGML_DIR`) so that CMake fetches nothing.
//!
//! - **Edge0 0.3.0** (commit `bc2dc409`, the Windows pin too): `edge0-strata` is configured for the
//!   compute capability of every card of the PC the recipe supports (`86;120`, as for PolyStrata:
//!   its `CMakeLists.txt` walks `CMAKE_CUDA_ARCHITECTURES` as a list of numbers and `setup.py`
//!   passes one the same way; `native` would compile for every visible card, also a GTX 1080 that
//!   CUDA 13 cannot target), and only its `strata` target is built. `edge0-infer` is built from its
//!   `cpu` preset and only its `edge0-infer` target (the default `all` fails on GCC 16, in a test
//!   file). The tree published is that of upstream's own Windows package: `edge0-infer` beside
//!   `edge0-strata/{.venv,build,edge0,serve,strata_cli,strata_control,tools}`, with the Python of the
//!   Control bundle as `.venv`, so the adapter needs no change. Measured by hand
//!   with these steps on a 16-thread PC with an RTX 5090 (the list is `120` there, CUDA Toolkit 13.5,
//!   GCC 16): configure 2 s, `strata` 163 s, `edge0-infer` 22 s (0.2.0: 4, 160 and 21 s). The picture reader is the one thing of the tree that is neither built nor
//!   upstream's source: no Edge0 package ships it, and Strata's release (`v0.2.13`) does, as a CPU
//!   program of 7.6 MB that needs only the C++ library the build's own compiler brings. A fourth
//!   part unpacks it (`edge0::READER_LINUX`) and the outputs publish it as
//!   `edge0-strata/build/strata-vision`; building it from Edge0's `tools/vision` would compile
//!   llama.cpp's `mtmd` with the PC's compiler, which nobody has run.
//! - **PolyStrata 0.1.45-poly.9** (commit `83a7a33`, the Windows source pin): `strata-poly` is built
//!   for the compute capability of every card the recipe supports (`86;120`; CMake walks the list as
//!   numbers, so `native` is not used). Measured: configure 2 s, build 105 s. No vision encoder is built,
//!   because the product never starts one for PolyStrata.
//! - **NInfer `64d10fb`**: the commit that runs on the owner's PC, not upstream's `master`, whose
//!   server renamed the two options the adapter writes (`--kv-capacity`, `--log-stats-interval-ms`).
//!   The build is for the RTX 5090 only (`sm_120a`) and needs the development packages of FFmpeg,
//!   hwloc, liburing and libcurl. Measured: configure 1 s, `ninfer-serve` 235 s, program 300 MB.
//!
//! A build is made for the cards of this PC, so the folder of the install carries no variant: after a
//! card swap, "Reinstall" builds again. The built engine loads the CUDA libraries of the toolkit it
//! was built with, so the toolkit has to stay installed. The compiler of CUDA 13.2.0 to 13.2.85 makes
//! faulty code for `sm_120` (PolyStrata's installer, issues 892 and 968), so a PC with such a card
//! asks the install to refuse it (`BuildNeeds::cuda_refused`).
//!
//! Start at [`edge0`], [`polystrata`] and [`ninfer`]. Pure: each reads the inventory it is given,
//! nothing else; the tools of the PC are judged at install time.

use super::edge0::SERVER_IMPORTS;
use super::strata::linux_python_part;
use super::windows_optional::{
    POLY_SOURCE, POLY_VERSION, Zip, ninfer_card, nvidia_cards, require_card, supported_cap,
    total_bytes,
};
use super::{PcFacts, RecipeError, edge0, notes};
use crate::backend_kind::BackendKind;
use crate::product::types::{
    ArchivePart, BuildLibrary, BuildNeeds, BuildOutput, BuildStep, CudaSpan, GpuDevice,
    InstallPlan, InstallSource, ProductPlatform, ValidationCheck,
};
use crate::product::{ComputeCap, DriverVersion};
use std::collections::BTreeSet;
use std::path::PathBuf;

/// The NInfer commit the recipe builds, as the seven characters an adopted checkout reads as
/// (`engine_version::files`), so an adopted and a managed NInfer name the same line.
pub(super) const NINFER_VERSION: &str = "64d10fb";

/// The oldest driver of a CUDA 13 build, the floor of Strata's CUDA 13 engine. That an engine built
/// with a newer 13.x toolkit runs on it rests on CUDA's minor-version compatibility.
const DRIVER_FLOOR: DriverVersion = DriverVersion::new(580, 65);

/// The seconds a configure step may take (measured: 1 to 4).
const CONFIGURE_SECONDS: u64 = 600;
/// The seconds a small build may take (`edge0-infer`: 21 measured).
const SMALL_BUILD_SECONDS: u64 = 1_800;
/// The seconds one of the large builds (`strata`: 160 measured, `strata-poly`: 105) may take: the
/// measured PC has 16 threads, and a PC with four needs a few times as long.
const BUILD_SECONDS: u64 = 3_600;
/// The seconds `ninfer-serve` may take (235 measured on 16 threads).
const NINFER_BUILD_SECONDS: u64 = 7_200;

/// The ggml source (llama.cpp `3cf03257`), the commit the product already pins for `gguf-py` and the
/// one PolyStrata's installer names. Both Strata engines are compiled against it.
const GGML: Zip = Zip {
    url: "https://codeload.github.com/ggml-org/llama.cpp/tar.gz/3cf03257f219afbe7334045ff7c6a06ac68c627d",
    sha256: "c076d7534afa0e5d0ec2a0d425b11e791c16f3de0d727221aea071cef156a280",
    bytes: 37_513_049,
};
/// Edge0 `v0.3.0`: commit `bc2dc409`, the commit of the Windows release.
const EDGE0_SOURCE: Zip = Zip {
    url: "https://codeload.github.com/Edge0-AI/Edge0/tar.gz/bc2dc409d420097b4e864d511901180d7c2c6bac",
    sha256: "08ca69fd12db7ae7eae62a696a71167cbc9167380a7e21837c9570e3fd4c93d7",
    bytes: 38_455_402,
};
/// NInfer at the commit named by [`NINFER_VERSION`].
const NINFER_SOURCE: Zip = Zip {
    url: "https://codeload.github.com/Neroued/ninfer/tar.gz/64d10fbf9f8e6bfc79ab0570b94674c5b9997929",
    sha256: "48123f26643ff3dd4d04666cc810a1e8bfdd2f8b2529b560e28c1211e86f1daf",
    bytes: 11_275_102,
};

/// Where the Python of the Control bundle is unpacked in the build folder of both Strata engines.
const PYTHON_DIR: &str = "strata-python";
/// Where the CPU picture reader of Strata 0.1.59 is unpacked in the build folder of Edge0
/// (`edge0::READER_LINUX`): nothing is compiled for it, and the output step moves it into place.
const READER_DIR: &str = "strata-reader";

/// PolyStrata's check: its server imports with the bundled interpreter (three parents above it is the
/// runtime root) and the engine answers `--help` with its usage and status 2. The Linux form of the
/// Windows script (`windows_optional::POLY_HELP`): no `creationflags`, no `.exe`.
const POLY_HELP: &str = r#"
import subprocess, sys
from pathlib import Path

root = Path(sys.executable).parent.parent.parent
sys.path.insert(0, str(root))
import serve.server

result = subprocess.run([str(root / 'engine-poly' / 'strata-poly'), '--help'],
                        stdout=subprocess.PIPE, stderr=subprocess.STDOUT, timeout=25)
if result.returncode != 2 or b'usage: strata-poly --model' not in result.stdout:
    sys.exit('PolyStrata help did not run: ' + result.stdout.decode(errors='replace'))
"#;

/// What a Linux row of the support matrix and a Linux plan say about an engine built on this PC.
pub(super) struct Sentences {
    /// What the PC needs.
    pub(super) requirements: &'static [&'static str],
    /// What the install leaves undone or costs.
    pub(super) limitations: &'static [&'static str],
}

const EDGE0_SENTENCES: Sentences = Sentences {
    requirements: &[notes::LINUX_RTX_CUDA13, notes::LINUX_BUILD_TOOLS],
    limitations: &[notes::EDGE0_LINUX_RUNTIME_ONLY, notes::LINUX_BUILT_HERE],
};
const POLY_SENTENCES: Sentences = Sentences {
    requirements: &[notes::LINUX_RTX_CUDA13, notes::LINUX_BUILD_TOOLS],
    limitations: &[notes::LINUX_BUILT_HERE],
};
const NINFER_SENTENCES: Sentences = Sentences {
    requirements: &[notes::NINFER_LINUX_REQUIREMENT, notes::NINFER_LINUX_TOOLS],
    limitations: &[notes::NINFER_LINUX_MODEL, notes::LINUX_BUILT_HERE],
};

/// The Linux sentences of `kind`, or `None` for an engine that is not built here.
pub(super) fn sentences(kind: BackendKind) -> Option<&'static Sentences> {
    match kind {
        BackendKind::Edge0 => Some(&EDGE0_SENTENCES),
        BackendKind::PolyStrata => Some(&POLY_SENTENCES),
        BackendKind::NInfer => Some(&NINFER_SENTENCES),
        _ => None,
    }
}

/// One engine's plan before it is a plan: everything a `SourceBuild` states, and the words.
struct Recipe {
    id: &'static str,
    label: String,
    version: &'static str,
    sentences: &'static Sentences,
    parts: Vec<ArchivePart>,
    needs: BuildNeeds,
    steps: Vec<BuildStep>,
    outputs: Vec<BuildOutput>,
    executable: &'static str,
    required_files: &'static [&'static str],
    checks: Vec<ValidationCheck>,
}

impl Recipe {
    fn into_plan(self) -> InstallPlan {
        let requirements = (self.sentences.requirements.iter())
            .chain(self.sentences.limitations)
            .map(|line| (*line).to_owned())
            .collect();
        InstallPlan {
            id: self.id.into(),
            backend: self.id.into(),
            label: self.label,
            version: self.version.into(),
            platform: ProductPlatform::Linux,
            architecture: "x86_64".into(),
            known_download_bytes: total_bytes(&self.parts),
            source: InstallSource::SourceBuild {
                parts: self.parts,
                needs: Box::new(self.needs),
                steps: self.steps,
                outputs: self.outputs,
                executable: PathBuf::from(self.executable),
                required_files: self.required_files.iter().map(PathBuf::from).collect(),
                checks: self.checks,
            },
            validation_args: Vec::new(),
            requirements,
            build: None,
            variant: None,
        }
    }
}

/// The install plan of Edge0 on Linux x86-64: refused with words when no card of the PC suits the
/// CUDA 13 build.
pub(super) fn edge0(facts: &PcFacts<'_>) -> Result<InstallPlan, RecipeError> {
    let caps = strata_caps(facts, "Edge0")?;
    Ok(Recipe {
        id: "edge0",
        label: format!("Edge0 {} (CUDA 13)", edge0::VERSION),
        version: edge0::VERSION,
        sentences: &EDGE0_SENTENCES,
        parts: vec![
            EDGE0_SOURCE.tar_gz_part("", 1, &["edge0-infer", "edge0-strata", "LICENSE", "NOTICE"]),
            GGML.tar_gz_part("edge0-strata/third_party/llama.cpp", 1, &[]),
            linux_python_part(PYTHON_DIR),
            edge0::READER_LINUX.tar_gz_part(READER_DIR, 0, &["strata-vision"]),
        ],
        needs: strata_needs(&caps),
        steps: edge0_steps(&architectures(&caps)),
        outputs: edge0_outputs(),
        executable: "edge0-infer",
        required_files: &[
            "edge0-strata/build/strata",
            "edge0-strata/build/libstrata_kq.so",
            "edge0-strata/build/strata-vision",
            "edge0-strata/edge0/CONTRACT",
            "edge0-strata/edge0/models/edge0-145b.json",
            "edge0-strata/serve/server.py",
            "edge0-strata/.venv/bin/python",
        ],
        checks: edge0_checks(),
    }
    .into_plan())
}

/// Upstream's own build (`EDGE0.md`, "Build (Linux, NVIDIA)", and `edge0-infer`'s getting-started),
/// as runs of `cmake`, for the cards `architectures` names. Only the `strata` and `edge0-infer`
/// targets are built: the default target of `edge0-infer` fails on GCC 16.
fn edge0_steps(architectures: &str) -> Vec<BuildStep> {
    let architectures = format!("-DCMAKE_CUDA_ARCHITECTURES={architectures}");
    vec![
        step(
            "Configuring the Edge0 engine",
            CONFIGURE_SECONDS,
            &[
                "-S",
                "{work}/edge0-strata",
                "-B",
                "{work}/edge0-strata/build",
                "-G",
                "Ninja",
                "-DCMAKE_BUILD_TYPE=Release",
                "-DCMAKE_CUDA_COMPILER={nvcc}",
                &architectures,
                "-DSTRATA_ENABLE_CUDA=ON",
                "-DSTRATA_GGML_DIR={work}/edge0-strata/third_party/llama.cpp",
            ],
        ),
        step(
            "Building the Edge0 engine",
            BUILD_SECONDS,
            &["--build", "{work}/edge0-strata/build", "--target", "strata"],
        ),
        step(
            "Configuring edge0-infer",
            CONFIGURE_SECONDS,
            &[
                "-S",
                "{work}/edge0-infer",
                "--preset",
                "cpu",
                "-DMOE_BUILD_TESTS=OFF",
                "-DMOE_BUILD_EXAMPLES=OFF",
            ],
        ),
        step(
            "Building edge0-infer",
            SMALL_BUILD_SECONDS,
            &[
                "--build",
                "{work}/edge0-infer/build/cpu",
                "--target",
                "edge0-infer",
            ],
        ),
    ]
}

/// What is run against the staged Edge0 tree: the interpreter with the packages `serve/server.py`
/// needs, the launcher, and the engine (which loads the CUDA libraries of the toolkit).
fn edge0_checks() -> Vec<ValidationCheck> {
    vec![
        check(
            "the edge0-strata server packages",
            "edge0-strata/.venv/bin/python",
            &["-B", "-I", "-c", SERVER_IMPORTS],
        ),
        // `edge0-infer --help` exits 2 (usage); `serve --help` exits 0 (checked on the 0.3.0 build).
        check(
            "the edge0-infer serve help",
            "edge0-infer",
            &["serve", "--help"],
        ),
        check(
            "the edge0-strata engine",
            "edge0-strata/build/strata",
            &["--version"],
        ),
    ]
}

/// What of the Edge0 build folder is published: upstream's own Windows package, as the adapter and
/// `edge0-infer` (which finds an `edge0-strata/` beside an ancestor of itself) expect it.
fn edge0_outputs() -> Vec<BuildOutput> {
    let mut outputs = vec![output(
        "edge0-infer/build/cpu/bin/edge0-infer",
        "edge0-infer",
    )];
    outputs.extend(same(&[
        "edge0-strata/build/strata",
        "edge0-strata/build/libstrata_kq.so",
        "edge0-strata/edge0",
        "edge0-strata/serve",
        "edge0-strata/strata_cli",
        "edge0-strata/strata_control",
        "edge0-strata/tools",
        "edge0-strata/LICENSE",
        "LICENSE",
        "NOTICE",
    ]));
    outputs.push(output("strata-python/python", "edge0-strata/.venv"));
    // The picture reader is unpacked, not built: it goes beside the engine, where the launch
    // template the launcher writes names it (`launcher::reader_template`).
    outputs.push(output(
        "strata-reader/strata-vision",
        "edge0-strata/build/strata-vision",
    ));
    outputs
}

/// The install plan of PolyStrata on Linux x86-64, built for the compute capability of every card of
/// the PC the recipe supports.
pub(super) fn polystrata(facts: &PcFacts<'_>) -> Result<InstallPlan, RecipeError> {
    let caps = strata_caps(facts, "PolyStrata")?;
    let mut outputs = vec![output("build-poly/strata-poly", "engine-poly/strata-poly")];
    outputs.extend(same(&["serve", "tools", "data", "LICENSE"]));
    outputs.push(output("strata-python/python", "python"));
    Ok(Recipe {
        id: "polystrata",
        label: format!("PolyStrata {POLY_VERSION} (CUDA 13)"),
        version: POLY_VERSION,
        sentences: &POLY_SENTENCES,
        parts: vec![
            POLY_SOURCE.part("", 1, &[]),
            GGML.tar_gz_part("third_party/llama.cpp", 1, &[]),
            linux_python_part(PYTHON_DIR),
        ],
        needs: strata_needs(&caps),
        steps: polystrata_steps(&architectures(&caps)),
        outputs,
        executable: "python/bin/python3",
        required_files: &["serve/server.py", "engine-poly/strata-poly", "LICENSE"],
        checks: vec![check(
            "the PolyStrata server import and engine help",
            "python/bin/python3",
            &["-B", "-I", "-c", POLY_HELP],
        )],
    }
    .into_plan())
}

/// The two runs of `build_engine_poly` in PolyStrata's `setup.py`, for the cards `architectures`
/// names. ggml is given, or CMake would fetch it.
fn polystrata_steps(architectures: &str) -> Vec<BuildStep> {
    let architectures = format!("-DCMAKE_CUDA_ARCHITECTURES={architectures}");
    vec![
        step(
            "Configuring the PolyStrata engine",
            CONFIGURE_SECONDS,
            &[
                "-S",
                "{work}",
                "-B",
                "{work}/build-poly",
                "-G",
                "Ninja",
                "-DCMAKE_BUILD_TYPE=Release",
                "-DSTRATA_ENABLE_CUDA=ON",
                "-DSTRATA_BUILD_TESTS=OFF",
                &architectures,
                "-DCMAKE_CUDA_COMPILER={nvcc}",
                "-DSTRATA_GGML_DIR={work}/third_party/llama.cpp",
            ],
        ),
        step(
            "Building the PolyStrata engine",
            BUILD_SECONDS,
            &["--build", "{work}/build-poly", "--target", "strata-poly"],
        ),
    ]
}

/// The install plan of NInfer on Linux x86-64: an RTX 5090 (compute capability 12.0) with a CUDA 13
/// driver, as on Windows.
pub(super) fn ninfer(facts: &PcFacts<'_>) -> Result<InstallPlan, RecipeError> {
    require_card(facts, "NInfer", notes::NINFER_LINUX_REQUIREMENT, |gpu| {
        ninfer_card(&gpu.name)
            && gpu.compute_cap == Some(ComputeCap::new(12, 0))
            && gpu
                .driver_version()
                .is_some_and(|driver| driver >= DRIVER_FLOOR)
    })?;
    Ok(Recipe {
        id: "ninfer",
        label: format!("NInfer {NINFER_VERSION} (CUDA 13)"),
        version: NINFER_VERSION,
        sentences: &NINFER_SENTENCES,
        parts: vec![NINFER_SOURCE.tar_gz_part("", 1, &[])],
        needs: ninfer_needs(),
        steps: ninfer_steps(),
        outputs: vec![
            output("build/apps/ninfer-serve", "bin/ninfer-serve"),
            output("LICENSE", "LICENSE"),
        ],
        executable: "bin/ninfer-serve",
        required_files: &["LICENSE"],
        checks: vec![check(
            "the NInfer server help",
            "bin/ninfer-serve",
            &["--help"],
        )],
    }
    .into_plan())
}

/// The two runs of upstream's Dockerfile at the pin: only the server is built.
fn ninfer_steps() -> Vec<BuildStep> {
    vec![
        step(
            "Configuring NInfer",
            CONFIGURE_SECONDS,
            &[
                "-S",
                "{work}",
                "-B",
                "{work}/build",
                "-G",
                "Ninja",
                "-DCMAKE_BUILD_TYPE=Release",
                "-DNINFER_BUILD_APPS=ON",
                "-DBUILD_TESTING=OFF",
                "-DNINFER_BUILD_BENCHMARKS=OFF",
                "-DCMAKE_CUDA_COMPILER={nvcc}",
            ],
        ),
        step(
            "Building NInfer",
            NINFER_BUILD_SECONDS,
            &["--build", "{work}/build", "--target", "ninfer-serve"],
        ),
    ]
}

/// The compute capabilities of the PC's NVIDIA cards this build is made for: the cards the Strata
/// family supports (RTX 20, 30, 40 and 50 series) with a driver of CUDA 13. The PC is refused when
/// there is none.
fn strata_caps(
    facts: &PcFacts<'_>,
    backend: &'static str,
) -> Result<BTreeSet<ComputeCap>, RecipeError> {
    let usable = |gpu: &GpuDevice| {
        gpu.compute_cap.is_some_and(supported_cap)
            && gpu
                .driver_version()
                .is_some_and(|driver| driver >= DRIVER_FLOOR)
    };
    require_card(facts, backend, notes::LINUX_RTX_CUDA13, usable)?;
    Ok(nvidia_cards(facts.hardware)
        .into_iter()
        .filter(|gpu| usable(gpu))
        .filter_map(|gpu| gpu.compute_cap)
        .collect())
}

/// `CMAKE_CUDA_ARCHITECTURES` as PolyStrata's installer writes it: each capability without its dot,
/// ascending, joined by `;` (`86;120`).
fn architectures(caps: &BTreeSet<ComputeCap>) -> String {
    let codes: Vec<String> = caps
        .iter()
        .map(|cap| format!("{}{}", cap.major, cap.minor))
        .collect();
    codes.join(";")
}

/// What a PC needs for the Strata engines: CMake 3.24 and a CUDA 13 `nvcc`, which is not one of the
/// 13.2 builds that miscompile for a card of compute capability 12.0 or newer.
fn strata_needs(caps: &BTreeSet<ComputeCap>) -> BuildNeeds {
    let blackwell = caps.iter().any(|cap| *cap >= ComputeCap::new(12, 0));
    BuildNeeds {
        cmake: "3.24".into(),
        cuda: "13.0".into(),
        cuda_refused: blackwell.then(refused_compilers),
        libraries: Vec::new(),
    }
}

/// What a PC needs for NInfer: CMake 3.28, CUDA 13.1, a compiler that is sound for its RTX 5090, and
/// the libraries `cmake/Dependencies.cmake` asks `pkg-config` for.
fn ninfer_needs() -> BuildNeeds {
    let module = |module: &str, minimum: Option<&str>| BuildLibrary {
        module: module.into(),
        minimum: minimum.map(String::from),
    };
    BuildNeeds {
        cmake: "3.28".into(),
        cuda: "13.1".into(),
        cuda_refused: Some(refused_compilers()),
        libraries: vec![
            module("hwloc", Some("2.5")),
            module("liburing", Some("2.5")),
            module("libavformat", None),
            module("libavcodec", None),
            module("libavutil", None),
            module("libswscale", None),
            module("libcurl", Some("7.85")),
        ],
    }
}

/// The CUDA 13.2 compilers before build 13.2.86 produce wrong answers for `sm_120` (PolyStrata's
/// installer, `CUDA_SM120_SUSPECT`).
fn refused_compilers() -> CudaSpan {
    CudaSpan {
        from: "13.2.0".into(),
        below: "13.2.86".into(),
    }
}

fn step(label: &str, seconds: u64, args: &[&str]) -> BuildStep {
    BuildStep {
        label: label.into(),
        args: args.iter().map(ToString::to_string).collect(),
        seconds,
    }
}

fn check(label: &str, program: &str, args: &[&str]) -> ValidationCheck {
    ValidationCheck {
        label: label.into(),
        program: PathBuf::from(program),
        args: args.iter().map(ToString::to_string).collect(),
    }
}

fn output(from: &str, to: &str) -> BuildOutput {
    BuildOutput {
        from: PathBuf::from(from),
        to: PathBuf::from(to),
    }
}

/// Outputs that keep their path.
fn same(paths: &[&str]) -> Vec<BuildOutput> {
    paths.iter().map(|path| output(path, path)).collect()
}
