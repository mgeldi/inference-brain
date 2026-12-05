"""CPU-only contract tests for the embedded PolyStrata adapter."""
import contextlib
import importlib.util
import io
import os
from pathlib import Path
import shutil
import stat
import sys
import tempfile
import unittest
from unittest import mock

SOURCE = Path(__file__).with_name("polystrata_adapter.py")
spec = importlib.util.spec_from_file_location("polystrata_adapter", SOURCE)
adapter = importlib.util.module_from_spec(spec)
spec.loader.exec_module(adapter)


def native(path):
    return str(Path(path))


def arguments(root, *extra):
    out = []
    for name, value in {
        "runtime-dir": root, "server-script": root / "server.py", "engine-exe": root / "engine",
        "expert-profile": root / "profile/experts", "model": root / "model.gguf",
        "tokenizer": root / "tokenizer", "served-model-name": "polystrata-test",
        "host": "127.0.0.1", "port": 18083, "max-context": 131072,
    }.items():
        out += ["--" + name, str(value)]
    return out + list(extra)


class ConfigurationTests(unittest.TestCase):
    def parse(self, *extra):
        return adapter.parser().parse_known_args(arguments(Path("/runtime"), *extra))

    def test_engine_options_pass_through_after_the_adapter_owned_ones(self):
        a, engine_options = self.parse("--threads", "8", "--no-draft")
        cfg, shared = adapter.configuration(a, engine_options)
        self.assertEqual(
            cfg["args"],
            ["--model", native("/runtime/model.gguf"), "--max-context", "131072",
             "--expert-profile", native("/runtime/profile/experts"), "--threads", "8", "--no-draft"])
        self.assertEqual(cfg["exe"], native("/runtime/engine"))
        self.assertEqual(cfg["model_name"], "polystrata-test")
        self.assertEqual(shared, {})
        self.assertNotIn("sampling", cfg)

    def test_qwen4_extracted_tokenizer_selects_model_card_sampling_and_native_effort(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "tokenizer").mkdir()
            (root / "tokenizer/tokenizer.json").write_text('{"pre": "qwen4"}', encoding="utf-8")
            for effort in ("none", "low", "high", "xhigh"):
                a, options = adapter.parser().parse_known_args(arguments(root, "--reasoning-effort", effort))
                cfg, shared = adapter.configuration(a, options)
                self.assertEqual(cfg["arch"], "qwen4exp")
                self.assertEqual(cfg["reasoning_effort"], effort)
                self.assertNotIn("sampling", cfg)
                self.assertNotIn("reasoning_effort", shared)
            (root / "tokenizer/tokenizer.json").write_text('{"pre": "qwen35"}', encoding="utf-8")
            self.assertNotIn("arch", adapter.configuration(a, options)[0])

    def test_sampling_and_shared_settings_are_written_and_xhigh_maps_to_high(self):
        a, engine_options = self.parse(
            "--temperature", "0.7", "--top-k", "20", "--reasoning-effort", "xhigh",
            "--default-max-tokens", "4096")
        cfg, shared = adapter.configuration(a, engine_options)
        self.assertEqual(cfg["sampling"], {"temperature": 0.7, "top_k": 20})
        self.assertEqual(shared, {"reasoning_effort": "high", "max_tokens": 4096})
        a, engine_options = self.parse("--reasoning-effort", "low")
        self.assertEqual(adapter.configuration(a, engine_options)[1], {"reasoning_effort": "low"})


class LearnedProfileTests(unittest.TestCase):
    def setUp(self):
        # prepare_learned_profile sets the process umask on purpose: the engine it starts next
        # inherits it. A test runs in the shared unittest process, so it puts the umask back.
        self.addCleanup(os.umask, os.umask(0o022))

    def test_first_start_copies_the_seed_privately_and_later_starts_keep_the_learned_file(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            seed = root / "seed.txt"
            seed.write_bytes(b"counts 1 2 3\n")
            a, _ = adapter.parser().parse_known_args(
                arguments(root, "--expert-profile-seed", str(seed)))
            adapter.prepare_learned_profile(a)
            learned = Path(a.expert_profile)
            self.assertEqual(learned, root / "profile/experts")
            self.assertEqual(learned.read_bytes(), b"counts 1 2 3\n")
            if os.name != "nt":
                self.assertEqual(stat.S_IMODE(learned.stat().st_mode), 0o600)
                self.assertEqual(stat.S_IMODE(learned.parent.stat().st_mode), 0o700)
            self.assertEqual(seed.read_bytes(), b"counts 1 2 3\n")
            learned.write_bytes(b"learned 9\n")
            adapter.prepare_learned_profile(a)
            self.assertEqual(learned.read_bytes(), b"learned 9\n")

    @unittest.skipIf(os.name == "nt", "symlinks need privileges on Windows")
    def test_a_symlinked_profile_is_replaced_by_a_temporary_one(self):
        with tempfile.TemporaryDirectory() as temporary:
            root = Path(temporary)
            (root / "elsewhere").mkdir()
            (root / "profile").symlink_to(root / "elsewhere")
            a, _ = adapter.parser().parse_known_args(arguments(root))
            with contextlib.redirect_stderr(io.StringIO()) as stderr:
                adapter.prepare_learned_profile(a)
            self.assertIn("Learned expert profile unavailable", stderr.getvalue())
            replacement = Path(a.expert_profile)
            # The fallback directory is created in the system temp directory, outside `root`.
            self.addCleanup(shutil.rmtree, replacement.parent, ignore_errors=True)
            self.assertNotEqual(replacement.parent, root / "profile")
            self.assertTrue(replacement.parent.is_dir())
            self.assertTrue(replacement.parent.name.startswith("inference-polystrata-profile-"))
            self.assertEqual(list((root / "elsewhere").iterdir()), [])


class ServerLoadTests(unittest.TestCase):
    def test_a_server_script_python_cannot_load_is_refused_by_name(self):
        with tempfile.TemporaryDirectory() as directory:
            # No `.py` suffix: importlib finds no loader and returns no spec.
            script = Path(directory) / "server.txt"
            script.write_text("raise SystemExit('must not run')")
            with mock.patch.object(sys, "path", list(sys.path)):
                with self.assertRaisesRegex(ImportError, "cannot load server script .*server.txt"):
                    adapter.load_server(script, Path(directory))


class LogDirectoryTests(unittest.TestCase):
    HOME = Path("/home/someone")

    def resolve(self, environ, windows):
        with mock.patch.object(Path, "home", return_value=self.HOME):
            return adapter.default_log_dir(environ, windows)

    def test_the_supervisors_log_directory_wins_on_every_platform(self):
        environ = {"INFERENCE_BRAIN_LOG_DIR": "/var/log/ib", "XDG_STATE_HOME": "/x",
                   "LOCALAPPDATA": "/y"}
        for windows in (False, True):
            self.assertEqual(self.resolve(environ, windows), Path("/var/log/ib"))

    def test_unix_uses_the_xdg_state_directory_or_its_default(self):
        self.assertEqual(
            self.resolve({"XDG_STATE_HOME": "/state"}, False),
            Path("/state/inference-brain/logs"))
        for environ in ({}, {"XDG_STATE_HOME": ""}):
            self.assertEqual(
                self.resolve(environ, False),
                self.HOME / ".local/state/inference-brain/logs")

    def test_windows_uses_local_app_data_not_xdg(self):
        self.assertEqual(
            self.resolve({"LOCALAPPDATA": "/appdata", "XDG_STATE_HOME": "/state"}, True),
            Path("/appdata") / "InferenceBrain" / "logs")
        self.assertEqual(
            self.resolve({"XDG_STATE_HOME": "/state"}, True),
            self.HOME / "AppData" / "Local" / "InferenceBrain" / "logs")

    def test_an_empty_environment_gives_each_platforms_default(self):
        self.assertEqual(
            self.resolve({}, False), self.HOME / ".local/state/inference-brain/logs")
        self.assertEqual(
            self.resolve({}, True), self.HOME / "AppData" / "Local" / "InferenceBrain" / "logs")

    def test_empty_variables_count_as_unset(self):
        empty = {"INFERENCE_BRAIN_LOG_DIR": "", "XDG_STATE_HOME": "", "LOCALAPPDATA": ""}
        self.assertEqual(
            self.resolve(empty, False), self.HOME / ".local/state/inference-brain/logs")
        self.assertEqual(
            self.resolve(empty, True), self.HOME / "AppData" / "Local" / "InferenceBrain" / "logs")
        # An empty supervisor setting does not hide the platform's own directory.
        self.assertEqual(
            self.resolve({**empty, "XDG_STATE_HOME": "/state"}, False),
            Path("/state/inference-brain/logs"))
        self.assertEqual(
            self.resolve({**empty, "LOCALAPPDATA": "/appdata"}, True),
            Path("/appdata") / "InferenceBrain" / "logs")

    def test_a_given_environment_is_never_mixed_with_the_process_environment(self):
        process = {"INFERENCE_BRAIN_LOG_DIR": "/process/logs", "XDG_STATE_HOME": "/process/state",
                   "LOCALAPPDATA": "/process/appdata"}
        with mock.patch.dict(os.environ, process):
            for windows in (False, True):
                self.assertNotIn("process", str(self.resolve({}, windows)))
            # Without an argument the process environment is what counts, on the host's platform.
            with mock.patch.object(Path, "home", return_value=self.HOME):
                self.assertEqual(adapter.default_log_dir(), Path("/process/logs"))

    def test_the_native_log_is_a_private_unique_file_under_the_log_directory(self):
        with tempfile.TemporaryDirectory() as temporary:
            with mock.patch.dict(os.environ, {"INFERENCE_BRAIN_LOG_DIR": temporary}):
                with contextlib.redirect_stderr(io.StringIO()) as stderr:
                    first = Path(adapter.prepare_native_log())
                    second = Path(adapter.prepare_native_log())
            self.assertNotEqual(first, second)
            self.assertEqual(first.parent, Path(temporary).absolute() / "polystrata")
            self.assertTrue(first.name.startswith("inference-polystrata-native-"))
            self.assertIn("PolyStrata native diagnostics", stderr.getvalue())
            if os.name != "nt":
                self.assertEqual(stat.S_IMODE(first.parent.stat().st_mode), 0o700)


if __name__ == "__main__":
    unittest.main()
