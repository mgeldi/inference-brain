"""CPU-only contract tests for the Strata adapter's `--batch`/`--slots` (T-029).

The slot count reaches the native engine as its own `--batch N` and never as the server's
`--parallel`, which the installed server refuses next to an explicit engine batch.
"""
import contextlib
import importlib.util
import io
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile
import unittest
from unittest import mock

SOURCE = Path(__file__).with_name("strata_adapter.py")
spec = importlib.util.spec_from_file_location("strata_adapter_batch", SOURCE)
adapter = importlib.util.module_from_spec(spec)
spec.loader.exec_module(adapter)

ROOT = Path("/runtime")


_ENVIRONMENT = None
_LOGS = None


def setUpModule():
    # Every launch the tests run writes its native-diagnostics file under INFERENCE_BRAIN_LOG_DIR,
    # or under the real state directory without it: keep it in a directory of the test.
    global _ENVIRONMENT, _LOGS
    _LOGS = tempfile.TemporaryDirectory(prefix="inference-strata-logs-")
    _ENVIRONMENT = mock.patch.dict(os.environ, {"INFERENCE_BRAIN_LOG_DIR": _LOGS.name})
    _ENVIRONMENT.start()


def tearDownModule():
    _ENVIRONMENT.stop()
    _LOGS.cleanup()


def arguments(root, *extra):
    out = []
    for name, value in {
        "runtime-dir": root, "server-script": root / "server.py", "engine-exe": root / "engine",
        "expert-profile": root / "profile.bin", "model": root / "model.gguf",
        "tokenizer": root / "pack/tokenizer", "served-model-name": "inference-brain",
        "host": "127.0.0.1", "port": 18082, "max-context": 262144,
        "pack": root / "pack", "mtp": root / "mtp",
    }.items():
        out += ["--" + name, str(value)]
    return out + list(extra)


def engine_args(*extra):
    cfg, _ = adapter.configuration(adapter.parser().parse_args(arguments(ROOT, *extra)))
    return cfg, cfg["args"]


class BatchTests(unittest.TestCase):
    def refused(self, *extra):
        with contextlib.redirect_stderr(io.StringIO()), self.assertRaises(SystemExit):
            adapter.parser().parse_args(arguments(ROOT, *extra))

    def test_batch_reaches_the_engine_configuration_and_not_the_server_parallel(self):
        _, baseline = engine_args()
        self.assertNotIn("--batch", baseline)
        for flag in ("--batch", "--slots"):
            for slots in range(2, 9):
                with self.subTest(flag=flag, slots=slots):
                    cfg, args = engine_args(flag, str(slots))
                    # The engine reads `--batch`; `--slots` is only the spelling Inference Brain took.
                    self.assertEqual(args, baseline + ["--batch", str(slots)])
                    self.assertNotIn("--slots", args)
                    self.assertNotIn("--parallel", args)
                    # The server's own `parallel` key conflicts with an explicit engine batch.
                    self.assertNotIn("parallel", cfg)

    def test_the_server_command_line_never_carries_parallel(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "server.py").write_text('''import json, sys
from pathlib import Path
p = Path(sys.argv[sys.argv.index("--config") + 1])
print(json.dumps({"argv": sys.argv, "cfg": json.loads(p.read_text())}), flush=True)
''')
            done = subprocess.run(
                [sys.executable, "-c", SOURCE.read_text()] + arguments(root, "--batch", "4"),
                text=True, capture_output=True, timeout=10, check=True)
            result = json.loads(done.stdout)
            self.assertNotIn("--parallel", result["argv"])
            self.assertNotIn("parallel", result["cfg"])
            args = result["cfg"]["args"]
            self.assertEqual(args[args.index("--batch") + 1], "4")

    def test_zero_and_one_are_one_request_at_a_time(self):
        # The engine turns `--batch 1` off with a warning and `--batch 0` is its default, so the
        # adapter leaves both out and the engine runs as it did before the option existed.
        _, baseline = engine_args()
        for slots in ("0", "1"):
            with self.subTest(slots=slots):
                self.assertEqual(engine_args("--batch", slots)[1], baseline)
                self.assertEqual(engine_args("--slots", slots)[1], baseline)

    def test_the_last_statement_counts(self):
        _, baseline = engine_args()
        self.assertEqual(engine_args("--batch", "3", "--slots", "5")[1], baseline + ["--batch", "5"])
        self.assertEqual(engine_args("--slots", "5", "--batch=2")[1], baseline + ["--batch", "2"])
        self.assertEqual(engine_args("--batch", "5", "--slots", "1")[1], baseline)

    def test_a_count_outside_zero_to_eight_is_refused(self):
        for value in ("0", "8"):
            for flag in ("--batch", "--slots"):
                self.assertEqual(adapter.parser().parse_args(arguments(ROOT, flag, value)).batch, int(value))
        for value in ("9", "-1", "1.5", "many", "", "100"):
            with self.subTest(value=value):
                self.refused("--batch", value)
                self.refused("--slots", value)

    def test_the_other_options_keep_their_places(self):
        # The batch is added after the options that were there; nothing moves.
        with_vision = arguments(ROOT, "--vision-exe", "/runtime/vision", "--mmproj", "/runtime/mm.gguf",
                                "--image-max-tokens", "1024", "--vision")
        plain, _ = adapter.configuration(adapter.parser().parse_args(with_vision))
        batched, _ = adapter.configuration(adapter.parser().parse_args(with_vision + ["--batch", "4"]))
        self.assertEqual(batched["args"][-3:], ["--batch", "4", "--vision"])
        self.assertEqual(batched["args"][:-3] + batched["args"][-1:], plain["args"])


if __name__ == "__main__":
    unittest.main()
