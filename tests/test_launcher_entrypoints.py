import os
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path


ROOT = Path(__file__).resolve().parents[1]


@unittest.skipIf(os.name == "nt", "the Unix shell launcher has POSIX working-directory semantics")
class LauncherEntrypointTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory(prefix="inference-launcher-entrypoints-")
        self.directory = Path(self.temp.name)
        self.script = self.directory / "start-inference-brain.sh"
        shutil.copy2(ROOT / self.script.name, self.script)

    def tearDown(self):
        self.temp.cleanup()

    def executable(self, relative, marker):
        path = self.directory / relative
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text(f"#!/bin/sh\nprintf '%s\\n' '{marker}' \"$@\"\n")
        path.chmod(0o755)
        return path

    def run_launcher(self, *args, override=None, cwd=None, config=None, extra_env=None):
        env = {key: value for key, value in os.environ.items() if not key.startswith("INFERENCE_BRAIN_")}
        if extra_env:
            env.update(extra_env)
        if override:
            env["INFERENCE_BRAIN_CONTROL_BIN"] = str(override)
        if config:
            env["INFERENCE_BRAIN_CONFIG"] = config
        result = subprocess.run(
            ["bash", str(self.script), *args], env=env, cwd=cwd, text=True, capture_output=True, check=True
        )
        return result.stdout.splitlines()

    def recording_executable(self, relative):
        """A stand-in for `ib` that writes its working directory and arguments into that directory."""
        path = self.directory / relative
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text("#!/bin/sh\nprintf '%s\\n' \"$PWD\" \"$@\" > \"$PWD/ran.txt\"\n")
        path.chmod(0o755)
        return path

    def test_release_binary_is_preferred_when_both_builds_exist(self):
        self.executable("target/debug/ib", "debug")
        self.executable("target/release/ib", "release")
        self.assertEqual(self.run_launcher("--list")[0], "release")

    def test_debug_build_remains_available_for_development(self):
        self.executable("target/debug/ib", "debug")
        self.assertEqual(self.run_launcher("--list")[0], "debug")

    def test_explicit_binary_override_wins(self):
        self.executable("target/release/ib", "release")
        selected = self.executable("custom/inference", "custom")
        self.assertEqual(self.run_launcher("--list", override=selected)[0], "custom")

    def test_doctor_forwards_inventory_and_model_arguments(self):
        self.executable("target/debug/ib", "debug")
        self.assertEqual(self.run_launcher("--doctor", "--inventory", "example")[-3:], ["doctor", "--inventory", "example"])

    def test_migrate_runs_where_the_caller_is_so_its_paths_are_the_callers(self):
        binary = self.recording_executable("target/debug/ib")
        caller = self.directory / "caller"
        caller.mkdir()

        self.run_launcher("migrate", "--out", "new.toml", "--overlay", "machine.toml", cwd=caller)

        recorded = (caller / "ran.txt").read_text().splitlines()
        self.assertEqual(recorded[0], str(caller.resolve()))
        self.assertEqual(
            recorded[1:],
            ["--config", str(self.directory / "inference-brain.models.toml"), "migrate",
             "--out", "new.toml", "--overlay", "machine.toml"],
        )
        self.assertFalse((self.directory / "ran.txt").exists(), "nothing ran in the checkout")
        self.assertTrue(binary.exists())

    def test_import_history_runs_where_the_caller_is_and_writes_where_the_launchers_daemon_keeps_its_logs(self):
        path = self.directory / "target/debug/ib"
        path.parent.mkdir(parents=True)
        path.write_text(
            "#!/bin/sh\nprintf '%s\\n' \"$PWD\" \"$INFERENCE_BRAIN_LOG_DIR\" \"$@\" > \"$PWD/ran.txt\"\n"
        )
        path.chmod(0o755)
        caller = self.directory / "caller"
        caller.mkdir()
        state = self.directory / "state"

        self.run_launcher(
            "import-history", "--dry-run", "old.json", cwd=caller, extra_env={"INFERENCE_BRAIN_STATE_DIR": str(state)}
        )

        recorded = (caller / "ran.txt").read_text().splitlines()
        self.assertEqual(recorded[0], str(caller.resolve()))
        self.assertEqual(recorded[1], f"{state}/logs")
        self.assertEqual(
            recorded[2:],
            ["--config", str(self.directory / "inference-brain.models.toml"), "import-history", "--dry-run", "old.json"],
        )

    def test_the_other_commands_still_run_in_the_checkout(self):
        self.recording_executable("target/debug/ib")
        caller = self.directory / "caller"
        caller.mkdir()

        self.run_launcher("--list", cwd=caller)

        self.assertEqual((self.directory / "ran.txt").read_text().splitlines()[0], str(self.directory.resolve()))
        self.assertFalse((caller / "ran.txt").exists())

    def test_a_relative_config_is_read_from_the_checkout_whatever_the_callers_directory(self):
        self.recording_executable("target/debug/ib")
        caller = self.directory / "caller"
        caller.mkdir()

        self.run_launcher("migrate", "--in-place", cwd=caller, config="catalogs/mine.toml")

        recorded = (caller / "ran.txt").read_text().splitlines()
        self.assertEqual(recorded[1:3], ["--config", str(self.directory / "catalogs" / "mine.toml")])

    def test_an_absolute_config_is_used_as_it_is(self):
        self.recording_executable("target/debug/ib")
        caller = self.directory / "caller"
        caller.mkdir()

        self.run_launcher("migrate", "--in-place", cwd=caller, config="/etc/somewhere/catalog.toml")

        recorded = (caller / "ran.txt").read_text().splitlines()
        self.assertEqual(recorded[1:3], ["--config", "/etc/somewhere/catalog.toml"])


if __name__ == "__main__":
    unittest.main()
