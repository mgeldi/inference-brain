import os
import subprocess
import tempfile
import unittest
from pathlib import Path


ROOT = Path(__file__).resolve().parents[1]
SOURCE_SUFFIXES = {".rs", ".py", ".sh"}
OWNER_HOME = str(Path.home()).encode()


def active_source_files() -> list[Path]:
    files = [
        ROOT / "inference-brain.models.toml",
        ROOT / "inference-brain.local.toml.example",
        ROOT / "start-inference-brain.sh",
    ]
    for source_root in (ROOT / "src", ROOT / "scripts", ROOT / "tests"):
        files.extend(
            path
            for path in source_root.rglob("*")
            if path.is_file() and path.suffix in SOURCE_SUFFIXES
        )
    return sorted(set(files))


class PathPortabilityTest(unittest.TestCase):
    def test_active_sources_do_not_embed_owner_home_path(self):
        offenders = [
            str(path.relative_to(ROOT))
            for path in active_source_files()
            if OWNER_HOME in path.read_bytes()
        ]

        self.assertEqual(offenders, [])


@unittest.skipIf(os.name == "nt", "the Unix shell wrapper is not a Windows entry point")
class WrapperControlRoutingTest(unittest.TestCase):
    def test_telemetry_is_documented_as_supervisor_control(self):
        result = subprocess.run(
            [str(ROOT / "start-inference-brain.sh"), "--help"],
            check=True,
            capture_output=True,
            text=True,
        )

        self.assertIn("start-inference-brain.sh telemetry", result.stdout)
        self.assertIn("start-inference-brain.sh stats", result.stdout)

    def test_telemetry_routes_directly_to_control_binary(self):
        self.assert_control_dispatch("telemetry")

    def test_stats_routes_directly_to_control_binary(self):
        self.assert_control_dispatch("stats")

    def assert_control_dispatch(self, command):
        with tempfile.TemporaryDirectory() as temp_dir:
            control_bin = Path(temp_dir) / "fake-control"
            control_bin.write_text(
                "#!/usr/bin/env bash\nprintf '%s\\n' \"$@\"\n",
                encoding="utf-8",
            )
            control_bin.chmod(0o755)
            config_path = Path(temp_dir) / "config.toml"
            environment = os.environ.copy()
            environment["INFERENCE_BRAIN_CONTROL_BIN"] = str(control_bin)
            environment["INFERENCE_BRAIN_CONFIG"] = str(config_path)
            environment["INFERENCE_BRAIN_LAST_MODEL_FILE"] = str(
                Path(temp_dir) / "last-model"
            )

            result = subprocess.run(
                [str(ROOT / "start-inference-brain.sh"), command],
                check=False,
                capture_output=True,
                text=True,
                env=environment,
            )

        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(
            result.stdout.splitlines(),
            ["--config", str(config_path), command],
        )


if __name__ == "__main__":
    unittest.main()
