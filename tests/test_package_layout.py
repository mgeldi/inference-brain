"""The Linux release package, read from its plan: the layout, the installers, the AUR recipe.

Nothing here builds, installs or packs. `scripts/package-linux.sh --dry-run` prints every step it
would take as a line starting with `+ `, and one `+ layout <path>` line per file the tarball would
hold, so these tests read that plan: the named layout under `inference-brain-<version>-x86_64-linux/`,
the reproducible tar flags, and the build sequence the package shares with `scripts/install-app.sh`.
The two scripts the tarball carries (`packaging/linux/install.sh` and `uninstall.sh`) are checked
with `bash -n`, and with `shellcheck` where it is installed. The AUR recipe is checked with
`makepkg --printsrcinfo` where makepkg is installed: the committed `.SRCINFO` must be what the
`PKGBUILD` generates. No test touches a home directory, a running daemon, port 8081 or Docker.

Run alone: `python3 -B -m unittest tests.test_package_layout`.
"""

import shutil
import os
import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SCRIPT = ROOT / "scripts" / "package-linux.sh"
INSTALL_SH = ROOT / "packaging" / "linux" / "install.sh"
UNINSTALL_SH = ROOT / "packaging" / "linux" / "uninstall.sh"
PACKAGE_README = ROOT / "packaging" / "linux" / "README.md"
TEST_SCRIPT = ROOT / "scripts" / "test-package-linux.sh"
AUR_DIR = ROOT / "packaging" / "aur"
# The programs the script calls by itself (its build and pack steps are printed, not run).
TOOLS = ("awk", "basename", "cat", "dirname", "git", "ls", "mkdir", "readlink", "sed", "sha256sum")
SIZES = ("16", "22", "24", "32", "48", "64")
ROOT_DIR = "inference-brain-{}-x86_64-linux"


def package_version() -> str:
    """The version of the root package in `Cargo.toml`: what the package is named for."""
    for line in (ROOT / "Cargo.toml").read_text(encoding="utf-8").splitlines():
        if line.startswith("version = "):
            return line.split('"')[1]
    raise AssertionError("Cargo.toml has no package version")


def expected_layout(version: str) -> list[str]:
    """Every file the tarball holds, below the root directory named for the version."""
    root = ROOT_DIR.format(version)
    entries = [
        f"{root}/bin/ib",
        f"{root}/bin/inference-brain",
        f"{root}/install.sh",
        f"{root}/uninstall.sh",
        f"{root}/README.md",
        f"{root}/LICENSE-APACHE",
        f"{root}/LICENSE-MIT",
        f"{root}/THIRD-PARTY-NOTICES.txt",
        f"{root}/share/applications/inference-brain.desktop.in",
        f"{root}/share/applications/io.github.mgeldi.inference-brain.desktop.in",
        f"{root}/share/icons/hicolor/scalable/apps/inference-brain.svg",
    ]
    entries += [
        f"{root}/share/icons/hicolor/{size}x{size}/apps/inference-brain.png" for size in SIZES
    ]
    return sorted(entries)


@unittest.skipIf(os.name == "nt", "the Linux tarball plan uses Unix paths and symlinks; Windows uses NSIS")
class PackagePlanTests(unittest.TestCase):
    """What `--dry-run` promises: the plan of a package, and nothing executed."""

    def setUp(self):
        self.temp = Path(tempfile.mkdtemp(prefix="inference-package-"))
        self.addCleanup(shutil.rmtree, self.temp, True)
        self.tools = self.temp / "tools"
        self.tools.mkdir()
        for name in TOOLS:
            found = shutil.which(name)
            self.assertIsNotNone(found, f"{name} is needed by the test")
            (self.tools / name).symlink_to(found)
        self.out = self.temp / "out"
        # The window build needs node, pnpm and the WebKitGTK development files: the plan check is
        # about the plan, so they are present as no-ops. A dry run executes none of them.
        for name in ("node", "pnpm", "pkg-config"):
            stub = self.tools / name
            stub.write_text("#!/bin/sh\nexit 0\n")
            stub.chmod(0o755)

    def plan(self, *args, extra_env=None):
        """The steps of a dry run that succeeded, in order, without their `+ ` marker."""
        env = {
            "PATH": str(self.tools),
            "HOME": str(self.temp / "home"),
            "CARGO_TARGET_DIR": str(self.temp / "target"),
            "PNPM_STORE_DIR": str(self.temp / "pnpm-store"),
        }
        env.update(extra_env or {})
        result = subprocess.run(
            [shutil.which("bash"), str(SCRIPT), "--dry-run", "--out", str(self.out), *args],
            env=env,
            text=True,
            capture_output=True,
            check=False,
        )
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        return [line[2:] for line in result.stdout.splitlines() if line.startswith("+ ")], result

    def layout(self, *args):
        steps, _ = self.plan(*args)
        return sorted(line.split(" ", 1)[1] for line in steps if line.startswith("layout "))

    def test_the_plan_lays_out_the_files_the_package_names(self):
        self.assertEqual(self.layout(), expected_layout(package_version()))

    def test_the_tarball_is_named_for_the_version_and_packed_reproducibly(self):
        version = package_version()
        steps, _ = self.plan()
        tars = [line for line in steps if line.startswith("tar ")]
        self.assertEqual(len(tars), 1, "one tarball")
        tar = tars[0]
        for flag in (
            "--sort=name",
            "--owner=0",
            "--group=0",
            "--numeric-owner",
            "-czf",
            f"{self.out}/{ROOT_DIR.format(version)}.tar.gz",
        ):
            self.assertIn(flag, tar, f"{tar}: the reproducible pack needs {flag}")
        self.assertRegex(tar, r"--mtime=@\d+", "the mtime is a fixed seconds-since-epoch")

    def test_the_plan_writes_the_checksums_of_the_tarball(self):
        version = package_version()
        steps, _ = self.plan()
        sums = [line for line in steps if "SHA256SUMS" in line]
        self.assertEqual(len(sums), 1)
        self.assertIn(f"{ROOT_DIR.format(version)}.tar.gz", sums[0])

    def test_the_package_builds_the_two_binaries_the_way_the_installer_does(self):
        steps, _ = self.plan()
        manifest = f"--manifest-path {ROOT}/Cargo.toml"
        ui = f"{ROOT}/desktop/ui"
        store = f"{self.temp}/pnpm-store"
        expected = [
            f"cargo build --release --locked {manifest}",
            f"pnpm --dir {ui} install --frozen-lockfile --store-dir {store}",
            f"pnpm --dir {ui} run build",
            f"cargo build --locked {manifest} -p inference-brain-desktop "
            "--profile desktop-release --features custom-protocol",
        ]
        for line in expected:
            self.assertIn(line, steps, f"the build is the one install-app.sh runs: {line}")
        positions = [steps.index(line) for line in expected]
        self.assertEqual(positions, sorted(positions), "the front end is built before it is embedded")

    def test_the_package_binaries_are_built_without_the_build_machines_paths(self):
        # A shipped binary must not carry the home path of the machine that built it: the
        # privacy gate runs over the unpacked tarball, and a panic location is a string.
        steps, _ = self.plan()
        remaps = [line for line in steps if "--remap-path-prefix=" in line]
        self.assertTrue(remaps, "the build is run with the path prefixes remapped")
        joined = " ".join(remaps)
        self.assertIn(f"--remap-path-prefix={ROOT}=", joined)

    def test_a_dry_run_creates_nothing(self):
        self.plan()
        self.assertFalse(self.out.exists(), "the out directory of a dry run stays absent")
        self.assertFalse(
            (self.temp / "target").exists(), "a dry run builds nothing, so no target directory"
        )

    def test_the_usage_names_the_options_it_takes(self):
        _, result = self.plan("--help")
        self.assertIn("scripts/package-linux.sh [--out DIR] [--dry-run]", result.stdout)
        self.assertIn("--out DIR", result.stdout)
        self.assertIn("--dry-run", result.stdout)


class PackageScriptsTests(unittest.TestCase):
    """The two scripts the tarball carries: they parse, they pass shellcheck where it exists, and
    they are installers only — no build, no network, no sudo, nothing outside what they name."""

    def scripts(self):
        return [SCRIPT, INSTALL_SH, UNINSTALL_SH, TEST_SCRIPT, PACKAGE_README]

    def test_the_package_scripts_exist(self):
        for path in self.scripts():
            self.assertTrue(path.is_file(), f"{path.relative_to(ROOT)} is missing")

    def test_every_shell_of_the_package_parses(self):
        for path in [SCRIPT, INSTALL_SH, UNINSTALL_SH, TEST_SCRIPT, *sorted((ROOT / "scripts" / "lib").glob("*.sh"))]:
            with self.subTest(path.name):
                result = subprocess.run(
                    [shutil.which("bash"), "-n", str(path)], text=True, capture_output=True, check=False
                )
                self.assertEqual(result.returncode, 0, result.stderr)

    @unittest.skipUnless(shutil.which("shellcheck"), "shellcheck is not installed")
    def test_every_shell_of_the_package_passes_shellcheck(self):
        shells = [SCRIPT, INSTALL_SH, UNINSTALL_SH, TEST_SCRIPT]
        shells += sorted((ROOT / "scripts" / "lib").glob("*.sh"))
        result = subprocess.run(
            [shutil.which("shellcheck"), "--shell=bash", "--severity=warning", *[str(p) for p in shells]],
            text=True,
            capture_output=True,
            check=False,
        )
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)

    def test_the_installers_are_installers_only(self):
        # No build, no network, no privilege escalation: a release install copies files. The word
        # `sudo` may appear in what the script says about the rights it needs, never as a command.
        for path in (INSTALL_SH, UNINSTALL_SH):
            text = path.read_text(encoding="utf-8")
            for forbidden in ("curl", "wget", "apt", "pacman", "cargo", "pnpm", "npm"):
                self.assertNotIn(forbidden, text, f"{path.name}: {forbidden} does not belong in a release install")
            for line in text.splitlines():
                self.assertNotIn("sudo", line.split("#", 1)[0], f"{path.name}: {line.strip()}")

    def test_install_sh_names_both_targets_and_the_manifest(self):
        text = INSTALL_SH.read_text(encoding="utf-8")
        for name in ("--user", "--prefix", "install.manifest", "@EXEC@"):
            self.assertIn(name, text, f"install.sh must name {name}")

    def test_uninstall_sh_removes_the_manifest_install_sh_wrote(self):
        # The pair is joined by the manifest file: install writes it, uninstall reads and follows it.
        self.assertIn("install.manifest", UNINSTALL_SH.read_text(encoding="utf-8"))

    def test_uninstall_sh_says_what_it_leaves_alone(self):
        text = UNINSTALL_SH.read_text(encoding="utf-8")
        self.assertIn("catalog", text, "it says the catalog, the data and the models stay")
        self.assertIn("config/inference-brain", text, "the user's settings directory is named as kept")

    def test_the_package_readme_is_short_and_names_both_scripts(self):
        text = PACKAGE_README.read_text(encoding="utf-8")
        for name in ("./install.sh", "./uninstall.sh", "--user", "--prefix"):
            self.assertIn(name, text, f"the package README must name {name}")
        self.assertLess(len(text.splitlines()), 80, "the package README stays short")


class AurRecipeTests(unittest.TestCase):
    """`packaging/aur/`: an `inference-brain-bin` package of the release tarball."""

    def pkgbuild(self):
        return (AUR_DIR / "PKGBUILD").read_text(encoding="utf-8")

    def srcinfo(self):
        return (AUR_DIR / ".SRCINFO").read_text(encoding="utf-8")

    def test_the_recipe_names_the_bin_package_and_its_version(self):
        text = self.pkgbuild()
        version = package_version()
        self.assertIn("pkgname=inference-brain-bin", text)
        self.assertIn(f"pkgver={version.replace('-', '_')}", text, "makepkg spells a pre-release with `_`")
        self.assertIn("pkgdesc=", text)

    def test_the_source_is_a_placeholder_and_the_digest_is_one(self):
        text = self.pkgbuild()
        self.assertRegex(text, r'source=\("\$\{?_?[A-Za-z_]*source', "the source URL is a variable to set")
        self.assertRegex(text, r"sha256sums=\(\s*['\"]?[0-9a-f]{64}", "the digest is the built tarball's")

    def test_the_recipe_lists_the_runtime_libraries_and_the_engine_optdepends(self):
        text = self.pkgbuild()
        self.assertRegex(text, r"depends=\([^)]*\)", "the runtime libraries the binaries need")
        self.assertRegex(text, r"optdepends=\([^)]*\)", "the engines are optional")
        self.assertIn("webkit2gtk-4.1", text, "the window links the WebKitGTK 4.1 library")
        self.assertIn("libayatana-appindicator", text, "the tray's StatusNotifier host library")
        self.assertIn("license=(", text)

    @unittest.skipUnless(shutil.which("makepkg"), "makepkg is not installed")
    def test_the_srcinfo_is_what_the_pkgbuild_generates(self):
        # makepkg reads the recipe from its own directory only (`-p` of another path is refused),
        # so the check runs where the PKGBUILD lives.
        generated = subprocess.run(
            [shutil.which("makepkg"), "--printsrcinfo", "-p", "PKGBUILD"],
            cwd=AUR_DIR,
            text=True,
            capture_output=True,
            check=False,
        )
        self.assertEqual(generated.returncode, 0, generated.stdout + generated.stderr)
        self.assertEqual(
            generated.stdout.splitlines(),
            self.srcinfo().splitlines(),
            ".SRCINFO: regenerate it with `makepkg --printsrcinfo -p packaging/aur/PKGBUILD > packaging/aur/.SRCINFO`",
        )


class PackageDocsTests(unittest.TestCase):
    """The task's docs: a person finds the tarball install, a packager finds how it is built."""

    def test_operation_documents_the_tarball_install_and_the_uninstall(self):
        text = (ROOT / "docs" / "operation.md").read_text(encoding="utf-8")
        self.assertIn("install.sh --user", text, "the default install of the tarball")
        self.assertIn("install.sh --prefix", text, "the system-wide install of the tarball")
        self.assertIn("uninstall.sh", text, "the way off again")

    def test_development_documents_the_package_build(self):
        text = (ROOT / "docs" / "development.md").read_text(encoding="utf-8")
        self.assertIn("scripts/package-linux.sh", text, "how to build a release package")
        self.assertIn("scripts/test-package-linux.sh", text, "the container test of the package, a release step")

    def test_readme_has_a_short_install_section(self):
        text = (ROOT / "README.md").read_text(encoding="utf-8")
        self.assertIn("x86_64-linux.tar.gz", text, "the file a person downloads")
        self.assertIn("SHA256SUMS", text, "and how to check it")


if __name__ == "__main__":
    unittest.main()
