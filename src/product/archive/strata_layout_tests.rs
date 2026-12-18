//! A synthetic copy of the layout of Strata's two release archives for the tests of a multi-part
//! install: the names, modes, sizes of order and the symbolic links of the real Control bundle and
//! CUDA 13 engine package of the stable feed, with tiny contents and no real bytes. Test
//! builds only.
//!
//! What is faithful: no top folder in either archive (`strip` 0), no directory entries, regular
//! files and relative symbolic links only (of the three hundred `../x/name` links that the old
//! extractor refused, a few dozen of the same shape and as many sibling links), the interpreter
//! stub `python/bin/python3` that `exec`s `python3.12` beside it, the engine's ten files, and the
//! owner-execute bit where the real archive has it. What is not: the interpreter is a script that
//! answers `-I -c "import a, b"` by looking for the packages in the bundle's `site-packages`, so
//! removing a package from the tree makes the import check fail, and the engine is a script that
//! prints `strata 0.1.84` for `--version`.

use super::archive_tests::{TarMember, file, gzip, symlink, tar_of};
use crate::backend_kind::artifacts::STRATA_RUNTIME_FILES;
use crate::product::types::{
    ArchiveFormat, ArchivePart, InstallPlan, InstallSource, ProductPlatform, SystemRequirement,
    ValidationCheck,
};
use sha2::{Digest, Sha256};
use std::path::PathBuf;

/// The import line the real validation uses: the third-party layer of the bundle.
pub(in crate::product) const IMPORT_LINE: &str =
    "import numpy, jinja2, regex, yaml, psutil, requests, PIL";

/// The packages of that line, each a package directory of the bundle's `site-packages`.
const PACKAGES: [&str; 7] = [
    "numpy", "jinja2", "regex", "yaml", "psutil", "requests", "PIL",
];

/// What the interpreter stub does: hand over to the interpreter beside it.
const PYTHON_STUB: &str = "#!/bin/sh\nexec \"$(dirname \"$0\")/python3.12\" \"$@\"\n";

/// The stand-in for the interpreter itself.
const PYTHON_BINARY: &str = r#"#!/bin/sh
here=$(cd "$(dirname "$0")" && pwd)
if [ "$1" = "-I" ] && [ "$2" = "-c" ]; then
  for module in $(printf '%s' "$3" | sed 's/^import //; s/,/ /g'); do
    [ -f "$here/../lib/python3.12/site-packages/$module/__init__.py" ] || {
      echo "No module named $module" >&2
      exit 1
    }
  done
  exit 0
fi
echo "Python 3.12.15"
"#;

/// An engine that answers `--version` with its version, as the real one does without loading
/// anything.
pub(in crate::product) const ENGINE_OK: &str =
    "#!/bin/sh\n[ \"$1\" = \"--version\" ] && echo \"strata 0.1.84\"\nexit 0\n";

/// An engine that cannot start, as one linked against a newer C++ runtime than the host has.
pub(in crate::product) const ENGINE_BROKEN: &str =
    "#!/bin/sh\necho \"version GLIBCXX_3.4.30 not found\" >&2\nexit 1\n";

const BUILD_JSON: &str = r#"{"version": "0.1.84", "source": "tools/packaging/build_cuda_linux.sh", "archs": "75;86;89;120", "cuda": "13.0", "portable": true, "vision_archs": "75;86;89;120"}"#;

const SYSTEM_LIBS: &str = "libc.so.6\nlibdl.so.2\nlibgcc_s.so.1\nlibm.so.6\nlibpthread.so.0\nlibrt.so.1\nlibstdc++.so.6\n";

/// The members of an archive, as the builders of these tests make them.
pub(in crate::product) type Members = Vec<TarMember>;

/// One more file, so that two releases of the same layout have different bytes and digests.
pub(in crate::product) fn note(tag: &str) -> TarMember {
    file("NOTE.txt", 0o644, tag.as_bytes())
}

/// The CLI wrapper of the synthetic Control bundle.
pub(in crate::product) const CONTROL_STRATA: &[u8] =
    b"#!/bin/sh\n[ \"$1\" = \"--version\" ] && echo \"strata 0.2.34 (build 0.1.84)\"\nexit 0\n";

/// The members of the Control bundle (archive root = runtime root).
pub(in crate::product) fn control_members() -> Members {
    let mut members = vec![
        file(".gitignore", 0o644, b"python/\n"),
        file("BUNDLE.json", 0o644, b"{\"archive\": {}}"),
        file(
            "COMMIT",
            0o644,
            b"0000000000000000000000000000000000000000\n",
        ),
        file("README.txt", 0o644, b"synthetic\n"),
        file("VERSION", 0o644, b"0.2.19\n"),
        file("requirements.txt", 0o644, b"numpy==2.5.3\n"),
        file("requirements-monitor.txt", 0o644, b"psutil==7.2.2\n"),
        file("setup.py", 0o644, b"# synthetic\n"),
        file("strata.py", 0o755, b"# synthetic\n"),
        file("bin/strata", 0o755, CONTROL_STRATA),
        file("data/draft_vocab.bin", 0o644, b"vocab"),
        file("data/expert-profile.bin", 0o644, b"profile"),
        file("data/gguf_fingerprints.json", 0o644, b"{}"),
        file("data/dsv41/profile-2.00.bin", 0o644, b"profile"),
        file("docs/MANAGEMENT_PROTOCOL.md", 0o644, b"# synthetic\n"),
        file("ref/load.py", 0o644, b"# synthetic\n"),
        file("bench/prompts/standard-v1/MANIFEST.sha256", 0o644, b"\n"),
        file("strata_cli/__init__.py", 0o644, b"# synthetic\n"),
        file("strata_cli/cli.py", 0o644, b"# synthetic\n"),
        file("strata_control/__init__.py", 0o644, b"# synthetic\n"),
        file("tools/iq_pack.py", 0o644, b"# synthetic\n"),
        file("tools/mtp_fetch.py", 0o644, b"# synthetic\n"),
        file("tools/mtp_pack.py", 0o644, b"# synthetic\n"),
        file("tools/mtp_rt.py", 0o644, b"# synthetic\n"),
    ];
    for member in STRATA_RUNTIME_FILES {
        members.push(file(member, 0o644, b"# synthetic\n"));
    }
    members.extend(python_members());
    members
}

/// The interpreter, its packages, its links and the terminfo database of the bundle.
fn python_members() -> Vec<TarMember> {
    let mut members = vec![
        file("python/bin/python3", 0o755, PYTHON_STUB.as_bytes()),
        file("python/bin/python", 0o755, PYTHON_STUB.as_bytes()),
        file("python/bin/python3.12", 0o755, PYTHON_BINARY.as_bytes()),
        file("python/bin/pydoc3.12", 0o755, b"#!/bin/sh\n"),
        symlink("python/bin/pydoc3", "pydoc3.12"),
        file("python/lib/libpython3.12.so.1.0", 0o755, b"elf"),
        symlink("python/lib/libpython3.12.so", "libpython3.12.so.1.0"),
        file(
            "python/lib/pkgconfig/python-3.12.pc",
            0o644,
            b"Name: Python\n",
        ),
        symlink("python/lib/pkgconfig/python3.pc", "python-3.12.pc"),
        file("python/share/man/man1/python3.12.1", 0o644, b".TH PYTHON\n"),
        symlink("python/share/man/man1/python3.1", "python3.12.1"),
        file(
            "python/lib/python3.12/lib-dynload/_ctypes.cpython-312-x86_64-linux-gnu.so",
            0o755,
            b"elf",
        ),
        file(
            "python/include/python3.12/Python.h",
            0o644,
            b"/* synthetic */\n",
        ),
        file(
            "python/lib/python3.12/site-packages/pillow-12.3.0.dist-info/METADATA",
            0o644,
            b"Name: pillow\n",
        ),
    ];
    for package in PACKAGES {
        members.push(file(
            &format!("python/lib/python3.12/site-packages/{package}/__init__.py"),
            0o644,
            b"# synthetic\n",
        ));
    }
    members.extend(terminfo_members());
    members
}

/// Terminfo entries of the two shapes of link the real bundle has: `<c>/<name> -> ../<d>/<other>`
/// (the shape the old extractor refused) and a sibling `<name> -> <other>`.
fn terminfo_members() -> Vec<TarMember> {
    let mut members = Vec::new();
    for letter in 'a'..='l' {
        let base = format!("{letter}term");
        members.push(file(
            &format!("python/share/terminfo/{letter}/{base}"),
            0o644,
            b"terminfo",
        ));
        members.push(symlink(
            &format!("python/share/terminfo/{letter}/{base}-256color"),
            &base,
        ));
    }
    for (index, letter) in ('a'..='l').enumerate() {
        members.push(symlink(
            &format!("python/share/terminfo/{index}/{index}{index}"),
            &format!("../{letter}/{letter}term"),
        ));
    }
    members
}

/// The members of the engine package (archive root = the `engine` folder of the runtime).
pub(in crate::product) fn engine_members(strata: &str) -> Members {
    vec![
        file("BUILD.json", 0o644, BUILD_JSON.as_bytes()),
        file("engine-component.json", 0o644, b"{\"schema_version\": 2}"),
        file("libcublas.so.13", 0o755, b"elf"),
        file("libcublasLt.so.13", 0o755, b"elf"),
        file("libcudart.so.13", 0o755, b"elf"),
        file("strata-split-2-sm120", 0o755, b"elf"),
        file("strata-split-2-sm86", 0o755, b"elf"),
        file("strata", 0o755, strata.as_bytes()),
        file("strata-vision", 0o755, b"#!/bin/sh\nexit 0\n"),
        file("SYSTEM-LIBS.txt", 0o644, SYSTEM_LIBS.as_bytes()),
    ]
}

/// `members` as a gzip-compressed tar archive, the way the releases are shipped.
pub(in crate::product) fn archive_of(members: Members) -> Vec<u8> {
    gzip(&tar_of(members))
}

/// The SHA-256 of `bytes`, as the hex digits a plan pins.
pub(in crate::product) fn digest(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

/// A plan for the two archives served at `control_url` and `engine_url` with the pinned digests:
/// the Control bundle at the root, the engine package below `engine`, and the two checks of a
/// Strata install (the import line with the bundled interpreter, the engine's `--version`).
pub(in crate::product) fn plan(
    version: &str,
    urls: [String; 2],
    digests: [String; 2],
) -> InstallPlan {
    let [control_url, engine_url] = urls;
    let [control_sha, engine_sha] = digests;
    let part = |url: String, sha256: String, dest: &str| ArchivePart {
        url,
        sha256,
        bytes: None,
        format: ArchiveFormat::TarGz,
        dest: PathBuf::from(dest),
        strip_components: 0,
        include: Vec::new(),
        exclude: Vec::new(),
    };
    InstallPlan {
        id: "strata".into(),
        backend: "strata".into(),
        label: "Strata".into(),
        version: version.into(),
        platform: ProductPlatform::current(),
        architecture: std::env::consts::ARCH.into(),
        source: InstallSource::Archives {
            parts: vec![
                part(control_url, control_sha, ""),
                part(engine_url, engine_sha, "engine"),
            ],
            executable: PathBuf::from("python/bin/python3"),
            required_files: ["bin/strata", "serve/server.py", "engine/strata"]
                .map(PathBuf::from)
                .to_vec(),
            checks: vec![
                ValidationCheck {
                    label: "the bundled Python packages".into(),
                    program: PathBuf::from("python/bin/python3"),
                    args: vec!["-I".into(), "-c".into(), IMPORT_LINE.into()],
                },
                ValidationCheck {
                    label: "the engine".into(),
                    program: PathBuf::from("engine/strata"),
                    args: vec!["--version".into()],
                },
            ],
            system_requirements: Vec::<SystemRequirement>::new(),
        },
        validation_args: Vec::new(),
        known_download_bytes: None,
        requirements: Vec::new(),
        build: None,
        variant: None,
    }
}
