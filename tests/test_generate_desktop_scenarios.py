"""The desktop app's fixture scenarios are what scripts/generate-desktop-scenarios.py writes."""
import contextlib
import importlib.util
import io
import re
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest import mock

ROOT = Path(__file__).resolve().parents[1]
SCRIPT = ROOT / "scripts" / "generate-desktop-scenarios.py"
SCENARIOS = ROOT / "desktop" / "ui" / "src" / "api" / "scenarios"
NAMES = {
    "ready", "loading", "restoring", "sleeping", "lease", "failed", "notel", "empty", "daemon-gone",
    "stopped-by-user", "many-models", "strata", "resident", "archived", "borrower",
    "windows",
}


def generator():
    spec = importlib.util.spec_from_file_location("generate_desktop_scenarios", SCRIPT)
    assert spec and spec.loader
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def run(module, *argv):
    """`main` with `argv`; returns (exit status, stderr)."""
    errors = io.StringIO()
    with mock.patch.object(sys, "argv", ["generate-desktop-scenarios.py", *argv]), \
            contextlib.redirect_stderr(errors), contextlib.redirect_stdout(io.StringIO()):
        try:
            module.main()
        except SystemExit as stop:
            return stop.code, errors.getvalue()
    return 0, errors.getvalue()


class ScenarioGeneratorTest(unittest.TestCase):
    def test_the_committed_files_are_what_the_generator_writes(self):
        result = subprocess.run([sys.executable, "-B", str(SCRIPT), "--check"], capture_output=True, text=True,
                                check=False)
        self.assertEqual(result.returncode, 0, result.stderr)

    def test_it_writes_exactly_the_eleven_scenarios_and_is_deterministic(self):
        module = generator()
        first = {name: module.render(document) for name, document in module.build().items()}
        second = {name: module.render(document) for name, document in module.build().items()}
        self.assertEqual(set(first), NAMES)
        self.assertEqual(first, second)
        self.assertEqual({path.stem for path in SCENARIOS.glob("*.json")}, NAMES)

    def test_check_fails_on_a_changed_a_missing_and_an_extra_file(self):
        module = generator()
        with tempfile.TemporaryDirectory() as directory, mock.patch.object(module, "OUT", Path(directory)):
            self.assertEqual(run(module)[0], 0)
            self.assertEqual(run(module, "--check")[0], 0)
            (Path(directory) / "ready.json").write_text("{}\n", encoding="utf-8")
            (Path(directory) / "lease.json").unlink()
            (Path(directory) / "extra.json").write_text("{}\n", encoding="utf-8")
            status, errors = run(module, "--check")
        self.assertEqual(status, 1)
        self.assertIn("ready.json differs", errors)
        self.assertIn("lease.json differs", errors)
        self.assertIn("extra.json is not written", errors)

    def test_a_freetoken_row_is_judged_by_the_daemons_stream_rule(self):
        # `fit/stream.rs`: a row that states no knob that moves weights is a resident launch on the
        # first card, `--gpu` or not, with the calibration's cache; a row that moves weights is
        # placed by no rule.
        rows = {row["key"]: row for row in generator().build()["ready"]["dashboard"]["models"]["models"]}
        resident = rows["halo-e4b"]
        self.assertEqual(resident["fit"]["verdict"], "gpu")
        self.assertEqual(resident["fit"]["split"]["kv_mib"], resident["context"] // 64)
        self.assertFalse(resident["offloads_weights"])
        self.assertIsNotNone(resident["vram_estimate_mib"])
        self.assertEqual(rows["borealis-27b"]["fit"], {"verdict": "unknown", "split": None})

    def test_the_data_is_invented(self):
        # The same shapes the privacy gate looks for, and the ones a fixture must never carry.
        patterns = [r"/home/", r"/Users/", r"@[A-Za-z0-9-]+\.", r"https?://", r"\bsk-[A-Za-z0-9]", r"\bghp_", r"ib_(live|test)_"]
        for path in sorted(SCENARIOS.glob("*.json")):
            text = path.read_text(encoding="utf-8")
            for pattern in patterns:
                with self.subTest(path.name, pattern=pattern):
                    self.assertIsNone(re.search(pattern, text))


if __name__ == "__main__":
    unittest.main()
