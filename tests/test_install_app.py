"""The installer of the tray app and its desktop window, run as `--dry-run` in a home of its own.

A dry run prints every command and file it would write as a line starting with `+ ` and changes
nothing, so these tests read the plan: what is built (the release profile the repository uses for
the desktop: `desktop-release` with the `custom-protocol` feature, after the front end), where it is
installed (beside `ib`), and the launcher entry named by the application identifier of the window.
No test builds or installs anything; none touches the real home, `~/.local/bin` or a running tray.
"""

import json
import os
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SCRIPT = ROOT / "scripts" / "install-app.sh"
ENTRY_TEMPLATE = ROOT / "assets" / "io.github.mgeldi.inference-brain.desktop.in"
# the commands the script itself needs before it builds anything
TOOLS = ("dirname", "sed", "readlink", "cat", "mkdir", "ls")


@unittest.skipIf(os.name == "nt", "the Unix launcher installer uses Unix paths and symlinks; Windows uses NSIS")
class InstallAppTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory(prefix="inference-install-app-")
        self.addCleanup(self.temp.cleanup)
        self.home = Path(self.temp.name) / "home"
        self.home.mkdir()
        self.tools = Path(self.temp.name) / "tools"
        self.tools.mkdir()
        for name in TOOLS:
            found = shutil.which(name)
            self.assertIsNotNone(found, f"{name} is needed by the test")
            (self.tools / name).symlink_to(found)

    def stub(self, *names):
        """Programs that exist and do nothing: the checks of the installer look for them, nothing runs."""
        for name in names:
            path = self.tools / name
            path.write_text("#!/bin/sh\nexit 0\n")
            path.chmod(0o755)

    def run_script(self, *args, extra_env=None):
        env = {
            "PATH": str(self.tools),
            "HOME": str(self.home),
            "XDG_DATA_HOME": str(self.home / ".local/share"),
            "XDG_CONFIG_HOME": str(self.home / ".config"),
            "XDG_STATE_HOME": str(self.home / ".local/state"),
            "XDG_CACHE_HOME": str(self.home / ".cache"),
            "CARGO_TARGET_DIR": str(Path(self.temp.name) / "target"),
        }
        env.update(extra_env or {})
        return subprocess.run(
            [shutil.which("bash"), str(SCRIPT), *args], env=env, text=True, capture_output=True, check=False
        )

    def plan(self, *args, extra_env=None):
        """The commands of a dry run that succeeded, in order, without their `+ ` marker."""
        result = self.run_script("--dry-run", *args, extra_env=extra_env)
        self.assertEqual(result.returncode, 0, result.stderr)
        return [line[2:] for line in result.stdout.splitlines() if line.startswith("+ ")]

    def the_window_tools(self):
        self.stub("node", "pnpm", "pkg-config")

    def test_a_dry_run_builds_the_window_with_the_desktop_profile_after_the_front_end(self):
        self.the_window_tools()
        steps = self.plan()
        manifest = f"--manifest-path {ROOT}/Cargo.toml"
        ui = f"{ROOT}/desktop/ui"
        store = f"{self.home}/.local/share/pnpm/store"
        expected = [
            f"cargo build --release --locked {manifest}",
            f"install -Dm755 {self.temp.name}/target/release/ib {self.home}/.local/bin/ib",
            f"pnpm --dir {ui} install --frozen-lockfile --store-dir {store}",
            f"pnpm --dir {ui} run build",
            f"cargo build --locked {manifest} -p inference-brain-desktop --profile desktop-release --features custom-protocol",
            f"install -Dm755 {self.temp.name}/target/desktop-release/inference-brain "
            f"{self.home}/.local/bin/inference-brain",
        ]
        positions = [steps.index(line) for line in expected]
        self.assertEqual(positions, sorted(positions), "the front end is built before it is embedded")

    def test_the_window_is_installed_beside_ib_and_has_its_launcher_entry(self):
        self.the_window_tools()
        steps = self.plan()
        applications = f"{self.home}/.local/share/applications"
        self.assertIn(f"write {applications}/inference-brain.desktop", steps, "the tray app's entry stays")
        self.assertIn(f"write {applications}/io.github.mgeldi.inference-brain.desktop", steps)

    def test_the_stale_window_name_from_before_the_rename_is_removed(self):
        # The window was installed as `inference-brain-desktop` before task T23 renamed the bin;
        # an existing install's file at that name is a second app, so the install removes it.
        self.the_window_tools()
        stale = self.home / ".local/bin/inference-brain-desktop"
        stale.parent.mkdir(parents=True)
        stale.write_text("#!/bin/sh\nexit 0\n")
        result = self.run_script("--dry-run")
        self.assertEqual(result.returncode, 0, result.stderr)
        steps = [line[2:] for line in result.stdout.splitlines() if line.startswith("+ ")]
        self.assertIn(f"rm -f -- {stale}", steps, "the stale file is taken away")
        self.assertIn(str(stale), result.stdout, "the install says it removes it")
        self.assertTrue(stale.exists(), "a dry run removes nothing")

    def test_a_dry_run_changes_nothing(self):
        self.the_window_tools()
        self.plan()
        self.assertEqual(list(self.home.iterdir()), [], "a dry run writes nothing below the home")
        self.assertFalse((Path(self.temp.name) / "target").exists())

    def test_without_the_window_the_tray_app_is_installed_alone(self):
        # no node, no pnpm, no WebKitGTK: `--no-desktop` needs none of them
        steps = self.plan("--no-desktop")
        joined = "\n".join(steps)
        self.assertIn("cargo build --release --locked", joined)
        self.assertIn(f"{self.home}/.local/bin/ib", joined)
        self.assertNotIn("pnpm", joined)
        self.assertNotIn("desktop-release", joined)
        self.assertNotIn("io.github.mgeldi.inference-brain.desktop", joined)

    def test_a_missing_tool_stops_the_install_before_anything_is_built(self):
        self.stub("node")
        result = self.run_script("--dry-run")
        self.assertEqual(result.returncode, 1)
        self.assertIn("the desktop window needs pnpm, pkg-config webkit2gtk-4.1", result.stderr)
        self.assertIn("--no-desktop", result.stderr, "the way out is named")
        self.assertNotIn("cargo build", result.stdout, "nothing was built, so nothing is half-installed")

    def test_a_pnpm_store_inside_the_repository_is_refused(self):
        self.the_window_tools()
        result = self.run_script("--dry-run", extra_env={"PNPM_STORE_DIR": str(ROOT / ".pnpm-store")})
        self.assertEqual(result.returncode, 1)
        self.assertIn("is inside the repository", result.stderr)

    def test_the_usage_text_names_both_options(self):
        result = self.run_script("--help")
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertIn("scripts/install-app.sh [--dry-run] [--no-desktop]", result.stdout)
        self.assertIn("--dry-run", result.stdout)
        self.assertIn("--no-desktop", result.stdout)
        self.assertNotIn("BEGIN usage", result.stdout)

    def test_an_unknown_option_is_refused_with_the_usage(self):
        result = self.run_script("--frobnicate")
        self.assertEqual(result.returncode, 2)
        self.assertIn("unknown option --frobnicate", result.stderr)
        self.assertIn("--no-desktop", result.stderr)

    def test_the_entry_template_is_named_by_the_application_identifier_of_the_window(self):
        config = json.loads((ROOT / "desktop/src-tauri/tauri.conf.json").read_text())
        identifier = config["identifier"]
        self.assertEqual(identifier, "io.github.mgeldi.inference-brain")
        self.assertEqual(ENTRY_TEMPLATE.name, f"{identifier}.desktop.in")
        self.assertTrue(config["app"]["enableGTKAppId"], "the window reports the identifier as its app id")
        keys = dict(
            line.split("=", 1)
            for line in ENTRY_TEMPLATE.read_text().splitlines()
            if "=" in line and not line.startswith("[")
        )
        self.assertEqual(keys["Name"], "Inference Brain")
        self.assertEqual(keys["Exec"], "@EXEC@")
        self.assertEqual(keys["Icon"], "inference-brain", "the icon the installer puts in the theme")
        self.assertEqual(keys["StartupWMClass"], identifier)


if __name__ == "__main__":
    unittest.main()
