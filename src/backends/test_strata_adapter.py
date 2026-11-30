"""CPU-only contract tests for the embedded Strata adapter."""
import contextlib
import importlib.util
import io
import json
import os
from pathlib import Path
import shutil
from types import SimpleNamespace
import signal
import subprocess
import sys
import tempfile
import threading
import time
import unittest
from unittest import mock

SOURCE = Path(__file__).with_name("strata_adapter.py")
spec = importlib.util.spec_from_file_location("strata_adapter", SOURCE)
adapter = importlib.util.module_from_spec(spec)
spec.loader.exec_module(adapter)


def arguments(root):
    out = []
    for name, value in {
        "runtime-dir": root, "server-script": root / "server.py", "engine-exe": root / "engine",
        "expert-profile": root / "profile.bin", "model": root / "model.gguf",
        "tokenizer": root / "pack/tokenizer", "served-model-name": "inference-brain",
        "host": "127.0.0.1", "port": 18082, "max-context": 262144,
        "pack": root / "pack", "mtp": root / "mtp", "expert-cache": "auto", "prefill": "auto",
        "spec": 4, "spec-min-p": 0.5, "kv": "int8", "kv-resident": 32768,
        "vram-reserve-mib": 700, "image-max-tokens": 1024,
        "vision-exe": root / "vision", "mmproj": root / "mmproj.gguf",
        "temperature": 1, "top-p": 0.95, "top-k": 20, "reasoning-effort": "xhigh",
        "default-max-tokens": 100000,
    }.items():
        out += ["--" + name, str(value)]
    return out + ["--vision"]


SYNTHETIC_RUNTIME = Path(__file__).with_name("fixtures") / "synthetic-strata"


class InklingConfigTest(unittest.TestCase):
    def test_shape_engine_uses_the_native_file_without_qwen_pack_options(self):
        namespace = {"__name__": "inkling_test"}
        exec(SOURCE.read_text(), namespace)
        exec(SOURCE.with_name("strata_inkling_adapter.py").read_text(), namespace)
        args = namespace["parser"]().parse_args([
            "--runtime-dir", "/runtime", "--server-script", "/runtime/serve/server.py",
            "--engine-exe", "/runtime/inkling/strata-inkling", "--model", "/models/inkling.strata",
            "--tokenizer", "/runtime/inkling/tokenizer", "--served-model-name", "Inkling",
            "--host", "127.0.0.1", "--port", "18082", "--max-context", "8192",
        ])
        with mock.patch.dict(namespace, {"expert_placement": lambda _: ["--vram-experts-gb", "8.00"]}):
            cfg, _ = namespace["configuration"](args)
        self.assertEqual(cfg["arch"], "inkling2_loop")
        self.assertEqual(cfg["args"], ["--native", adapter.engine_path(args.model), "--max-context", "8192", "--draft", "off", "--vram-experts-gb", "8.00"])
        self.assertEqual(cfg["parallel"], 1)
        self.assertEqual(cfg["tokenizer"], args.tokenizer)


def native(path):
    return str(Path(path))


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


def installed_server(test):
    """The Strata server module the adapter launches, loaded through the adapter's own loader.

    By default it is the synthetic stand-in in fixtures/synthetic-strata, copied into a
    temporary runtime tree (serve/server.py, tools/strata_control.py) that is removed after the
    test: no Strata checkout, engine or GPU is involved. Set INFERENCE_BRAIN_STRATA_TEST_RUNTIME
    to a prepared runtime to run the same tests against its real server instead; the test is
    skipped when that path holds no server. The synthetic server only models the contracts the
    adapter relies on, so only the real one can show that the installed server still keeps them.
    """
    external = os.environ.get("INFERENCE_BRAIN_STRATA_TEST_RUNTIME")
    if external:
        runtime = Path(external)
        if not (runtime / "serve/server.py").exists():
            test.skipTest("qualified Strata server fixture not installed")
    else:
        runtime = Path(test.enterContext(tempfile.TemporaryDirectory(prefix="inference-strata-runtime-"))) / "runtime"
        shutil.copytree(SYNTHETIC_RUNTIME, runtime)
    # load_server puts the runtime on sys.path and registers the server module; undo both.
    test.enterContext(mock.patch.object(sys, "path", list(sys.path)))
    for name in ("inference_owned_strata_server", "strata_control"):
        test.addCleanup(sys.modules.pop, name, None)
    return adapter.load_server(runtime / "serve/server.py", runtime)


class ServerLoadTests(unittest.TestCase):
    def test_a_server_script_python_cannot_load_is_refused_by_name(self):
        with tempfile.TemporaryDirectory() as directory:
            # No `.py` suffix: importlib finds no loader and returns no spec.
            script = Path(directory) / "server.txt"
            script.write_text("raise SystemExit('must not run')")
            with mock.patch.object(sys, "path", list(sys.path)):
                with self.assertRaisesRegex(ImportError, "cannot load server script .*server.txt"):
                    adapter.load_server(script, Path(directory))


class AdapterTests(unittest.TestCase):
    def test_completion_overflow_policy_remains_strict_on_both_servers(self):
        cfg, _ = adapter.configuration(adapter.parser().parse_args(arguments(Path("/runtime"))))
        self.assertIs(cfg.get("fit_max_tokens"), False)

    def test_installed_server_rejects_completion_and_prompt_overflow_with_adapter_policy(self):
        module = installed_server(self)
        cfg, _ = adapter.configuration(adapter.parser().parse_args(arguments(Path("/runtime"))))
        svc = object.__new__(module.Service)
        svc.fit_max_tokens = cfg["fit_max_tokens"]
        svc.family = None  # as the real Service.__init__ sets it before set_family
        svc.engine = SimpleNamespace(max_context=1024)
        svc.embeddings = SimpleNamespace(path=None, keys=None)
        svc._note_unreadable_tool_images = lambda *args: {}
        svc.forget_prompt = lambda ids: None
        for prompt_tokens, max_new in ((900, 200), (1025, 1), (1025, None)):
            with self.subTest(prompt_tokens=prompt_tokens, max_new=max_new):
                svc.encode_prompt = lambda *args: [1] * prompt_tokens
                with self.assertRaisesRegex(ValueError, "exceeds the context"):
                    svc.prepare([], None, {}, max_new=max_new)
        svc.encode_prompt = lambda *args: [1] * 10
        self.assertEqual(svc.prepare([], None, {}, max_new=20)[2], 20)

    def test_installed_beta_saved_tuning_cannot_overlay_supervised_configuration(self):
        # With the synthetic server this checks the opt-out contract the adapter relies on (the
        # server honours STRATA_NO_PRESET), not the real server; the adapter's own side, that it
        # sets the variable over an ambient value, is test_launch_ignores_ambient_preset_....
        module = installed_server(self)
        if not hasattr(module, "apply_saved_tuning"):
            self.skipTest("old server has no saved-preset overlay")
        cfg, _ = adapter.configuration(adapter.parser().parse_args(arguments(Path("/runtime"))))
        import strata_control
        preset = SimpleNamespace(overlay=mock.Mock(side_effect=AssertionError("preset applied")))
        with mock.patch.object(strata_control, "presets", preset, create=True), \
                mock.patch.dict(os.environ, {"STRATA_NO_PRESET": "1"}):
            self.assertIs(module.apply_saved_tuning(cfg), cfg)
        preset.overlay.assert_not_called()

    def test_installed_server_keeps_the_names_the_adapter_reaches(self):
        # The adapter imports the server, calls its main, patches Service.slot_action and reads the
        # service's slot_save_path and last_request_at. Pointed at a real runtime
        # (INFERENCE_BRAIN_STRATA_TEST_RUNTIME) this holds the release to those names; the
        # synthetic stand-in has no main.
        import inspect
        module = installed_server(self)
        self.assertTrue(callable(getattr(module, "apply_saved_tuning", None)))
        parameters = list(inspect.signature(module.Service.slot_action).parameters)
        self.assertEqual(parameters, ["self", "slot", "action", "filename"])
        entrypoint = getattr(module, "main", None)
        if entrypoint is not None:
            inspect.signature(entrypoint).bind()
            source = inspect.getsource(module.Service.__init__)
            for name in ("self.slot_save_path =", "self.last_request_at ="):
                self.assertIn(name, source)

    def test_undeclared_tool_calls_stay_text_under_the_adapter_configuration(self):
        # Strata 0.1.58 (#4622) reads "undeclared_tool_calls" from the configuration, else from
        # STRATA_UNDECLARED_TOOL_CALLS, else "text": a call of a tool the request did not declare
        # comes back as the model's text with strata_rejected_tool_calls. The adapter states none.
        cfg, shared = adapter.configuration(adapter.parser().parse_args(arguments(Path("/runtime"))))
        self.assertNotIn("undeclared_tool_calls", cfg)
        self.assertNotIn("undeclared_tool_calls", shared)
        module = installed_server(self)
        setting = getattr(module, "undeclared_tool_calls_setting", None)
        if setting is None:
            self.skipTest("server older than 0.1.58 has no undeclared_tool_calls setting")
        with mock.patch.dict(os.environ):
            os.environ.pop("STRATA_UNDECLARED_TOOL_CALLS", None)
            self.assertEqual(setting(cfg), "text")

    def test_launch_ignores_ambient_preset_and_unqualified_performance_defaults(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "server.py").write_text('''import os, json
def main():
    print(json.dumps({k: os.environ.get(k) for k in
                     ("STRATA_NO_PRESET", "STRATA_SM120_PERF", "STRATA_PF_FUSED")}))
''')
            env = dict(os.environ, STRATA_NO_PRESET="0", STRATA_SM120_PERF="0", STRATA_PF_FUSED="0")
            done = subprocess.run([sys.executable, "-c", SOURCE.read_text()] + arguments(root),
                                  env=env, capture_output=True, text=True, timeout=10, check=True)
            self.assertEqual(json.loads(done.stdout), {"STRATA_NO_PRESET": "1",
                                                      "STRATA_SM120_PERF": "0", "STRATA_PF_FUSED": "0"})

    def test_imported_server_main_exit_status_is_preserved(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "server.py").write_text("def main():\n    return 7\n")
            result = subprocess.run([sys.executable, "-c", SOURCE.read_text()] + arguments(root),
                                    capture_output=True, text=True, timeout=10)
            self.assertEqual(result.returncode, 7)

    @unittest.skipUnless(os.name == "posix", "SAVE staging belongs to the Unix-only prompt-cache write-back and checks the owner")
    def test_save_staging_preserves_stock_restore_and_shares_fifo_status_and_idle_clock(self):
        self.assertTrue(callable(getattr(adapter, "load_server", None)), "staging loader missing")
        module = installed_server(self)
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            stage, durable = root / "stage", root / "durable"
            stage.mkdir(mode=0o700)
            durable.mkdir()
            class Engine:
                batch = 0
                def loaded(self):
                    return True
                def session_file(self, action, path):
                    self.path = Path(path)
                    if action == "save":
                        self.path.write_bytes(b"native snapshot")
                    return {"tokens": 42, "bytes": 15, "ms": 1}
            svc = object.__new__(module.Service)
            svc.engine = Engine()
            svc.slot_save_path = str(durable)
            svc.status_lock = threading.Lock()
            svc.fifo = threading.Lock()
            svc.status = {"queued": 0, "busy": False}
            svc.last_request_at = 0
            svc.loaded = lambda: True
            original = adapter.install_save_staging(module.Service, stage)
            try:
                started = time.time()
                code, body = svc.slot_action("0", "save", adapter.STAGED_FILENAME)
                self.assertEqual(code, 200)
                self.assertTrue(body["staged"])
                self.assertEqual(body["n_saved"], 42)
                self.assertEqual(svc.engine.path.parent, stage)
                self.assertEqual(svc.slot_save_path, str(durable))
                self.assertGreaterEqual(svc.last_request_at, started)
                self.assertEqual(svc.status["queued"], 0)
                self.assertFalse(svc.status["busy"])
                (durable / "parent.state").write_bytes(b"old snapshot")
                self.assertEqual(svc.slot_action("0", "restore", "parent.state")[0], 200)
                self.assertEqual(svc.engine.path.parent, durable)
                self.assertEqual(svc.slot_action("0", "save", "parent.state")[0], 200)
                self.assertEqual(svc.engine.path.parent, durable)
                for slot, filename in (("1", adapter.STAGED_FILENAME), ("0", "../escape")):
                    self.assertEqual(svc.slot_action(slot, "save", filename)[0], 400)
            finally:
                module.Service.slot_action = original

    @unittest.skipUnless(os.name == "posix", "SAVE staging belongs to the Unix-only prompt-cache write-back and checks the owner")
    def test_save_staging_refuses_nonprivate_or_symlink_directory(self):
        self.assertTrue(callable(getattr(adapter, "install_save_staging", None)), "SAVE staging missing")
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            class Service:
                def slot_action(self, slot, action, filename):
                    return 200, {}
            root.chmod(0o755)
            with self.assertRaises(ValueError):
                adapter.install_save_staging(Service, root)
            root.chmod(0o700)
            link = root / "link"
            link.symlink_to(root)
            with self.assertRaises(ValueError):
                adapter.install_save_staging(Service, link)

    def test_disk_checkpoint_config_reaches_server_without_enabling_ram_conversation_cache(self):
        for directory in ("/nvme/inference-slot-cache", "relative-slot-cache"):
            with self.subTest(directory=directory):
                cfg, _ = adapter.configuration(adapter.parser().parse_args(
                    arguments(Path("/runtime")) + ["--slot-save-path", directory,
                                                   "--session-min-free-mib", "4096"]))
                self.assertEqual(cfg["slot_save_path"], str(Path(directory).absolute()))
                self.assertNotIn("--slot-save-path", cfg["args"])
                self.assertEqual(cfg["args"][cfg["args"].index("--session-min-free-mib") + 1], "4096")
                self.assertNotIn("--conversation-cache-mib", cfg["args"])

    def test_disk_checkpoint_is_disabled_and_native_disk_reserve_unchanged_by_default(self):
        cfg, _ = adapter.configuration(adapter.parser().parse_args(arguments(Path("/runtime"))))
        self.assertNotIn("slot_save_path", cfg)
        self.assertNotIn("--session-min-free-mib", cfg["args"])
        self.assertNotIn("expert_profile_save", cfg)

    def test_learned_expert_configuration_is_pure_and_keeps_native_interval_and_base_profile(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            learned = root / "slot-cache/expert-profiles/parent.experts"
            cfg, _ = adapter.configuration(adapter.parser().parse_args(
                arguments(root) + ["--expert-profile-save", str(learned)]))
            self.assertEqual(cfg["expert_profile_save"], str(learned))
            self.assertEqual(cfg["args"][cfg["args"].index("--expert-profile") + 1], str(root / "profile.bin"))
            self.assertNotIn("--expert-profile-save", cfg["args"])
            self.assertNotIn("expert_profile_save_every", cfg)
            self.assertFalse(learned.parent.exists())

    @unittest.skipUnless(os.name == "posix", "private native file modes require POSIX")
    def test_adapter_launch_keeps_learned_expert_files_private_and_base_profile_immutable(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            learned = root / "slot-cache/expert-profiles/parent.experts"
            (root / "profile.bin").write_bytes(b"immutable prior")
            (root / "server.py").write_text('''import json, sys
from pathlib import Path
cfg = json.loads(Path(sys.argv[sys.argv.index("--config") + 1]).read_text())
p = Path(cfg["expert_profile_save"])
tmp = p.with_suffix(p.suffix + ".tmp")
tmp.write_bytes(b"learned ranking")
tmp.replace(p)
print(json.dumps({"file": p.stat().st_mode & 0o777, "directory": p.parent.stat().st_mode & 0o777}), flush=True)
''')
            done = subprocess.run([sys.executable, "-c", SOURCE.read_text()] + arguments(root) +
                                  ["--expert-profile-save", str(learned)],
                                  text=True, capture_output=True, timeout=10, check=True)
            self.assertEqual(json.loads(done.stdout), {"file": 0o600, "directory": 0o700})
            self.assertEqual(learned.read_bytes(), b"learned ranking")
            self.assertEqual((root / "profile.bin").read_bytes(), b"immutable prior")

    @unittest.skipUnless(os.name == "posix", "nonregular file modes require POSIX")
    def test_unusable_learned_profile_keeps_cache_and_server_startup_with_immutable_fallback(self):
        for kind in ("parent-file", "directory", "fifo", "symlink"):
            with self.subTest(kind=kind), tempfile.TemporaryDirectory() as directory:
                root = Path(directory)
                cache = root / "slot-cache"
                cache.mkdir()
                learned = cache / "expert-profiles/parent.experts"
                if kind == "parent-file":
                    learned.parent.write_bytes(b"not a directory")
                    protected = learned.parent
                else:
                    learned.parent.mkdir()
                    protected = learned
                    if kind == "directory":
                        learned.mkdir()
                    elif kind == "fifo":
                        os.mkfifo(learned, mode=0o644)
                    else:
                        protected = root / "external-profile"
                        protected.write_bytes(b"untouched")
                        learned.symlink_to(protected)
                before = protected.stat().st_mode & 0o777
                (root / "profile.bin").write_bytes(b"immutable prior")
                (root / "server.py").write_text('''import json, sys
from pathlib import Path
print(Path(sys.argv[sys.argv.index("--config") + 1]).read_text(), flush=True)
''')
                done = subprocess.run([sys.executable, "-c", SOURCE.read_text()] + arguments(root) +
                                      ["--slot-save-path", str(cache), "--expert-profile-save", str(learned)],
                                      text=True, capture_output=True, timeout=10, check=True)
                cfg = json.loads(done.stdout)
                self.assertNotIn("expert_profile_save", cfg)
                self.assertEqual(cfg["slot_save_path"], str(cache))
                self.assertEqual(cfg["args"][cfg["args"].index("--expert-profile") + 1], str(root / "profile.bin"))
                self.assertIn("Learned expert profile unavailable", done.stderr)
                self.assertEqual(protected.stat().st_mode & 0o777, before)
                self.assertEqual((root / "profile.bin").read_bytes(), b"immutable prior")

    def test_learned_profile_chmod_failure_is_best_effort(self):
        with tempfile.TemporaryDirectory() as directory:
            cfg = {"expert_profile_save": str(Path(directory) / "experts/parent.experts"),
                   "slot_save_path": directory, "args": ["--expert-profile", "/runtime/profile.bin"]}
            previous = os.umask(0o022)
            try:
                with mock.patch.object(Path, "chmod", side_effect=PermissionError("read-only filesystem")), \
                        contextlib.redirect_stderr(io.StringIO()) as error:
                    adapter.prepare_expert_profile(cfg)
            finally:
                os.umask(previous)
            self.assertNotIn("expert_profile_save", cfg)
            self.assertEqual(cfg["slot_save_path"], directory)
            self.assertEqual(cfg["args"], ["--expert-profile", "/runtime/profile.bin"])
            self.assertIn("using base profile", error.getvalue())

    def test_session_disk_reserve_rejects_invalid_values(self):
        for value in ("-1", "1.5", "oops", "8796093022208"):
            with self.subTest(value=value):
                with contextlib.redirect_stderr(io.StringIO()), self.assertRaises(SystemExit):
                    adapter.parser().parse_args(arguments(Path("/runtime")) + [
                        "--session-min-free-mib=" + value])

    def test_native_and_vision_configuration(self):
        cfg, shared = adapter.configuration(adapter.parser().parse_args(arguments(Path("/runtime"))))
        self.assertEqual(cfg["model_name"], "inference-brain")
        self.assertEqual(cfg["cwd"], native("/runtime"))
        self.assertEqual(cfg["gpu"], 0)
        self.assertTrue(cfg["gpus_asked"])
        self.assertEqual(cfg["sampling"], {"temperature": 1.0, "top_p": 0.95, "top_k": 20})
        self.assertEqual(shared, {"reasoning_effort": "high", "max_tokens": 100000})
        self.assertIn("--native", cfg["args"])
        self.assertIn("--ple-gguf", cfg["args"])
        self.assertIn("--vision", cfg["args"])
        self.assertEqual(cfg["args"][cfg["args"].index("--max-context") + 1], "262144")
        self.assertEqual(cfg["vision"], {"exe": native("/runtime/vision"), "model": native("/runtime/model.gguf"),
                                        "mmproj": native("/runtime/mmproj.gguf"), "gpu": True, "max_tokens": 1024})
        self.assertIs(cfg["fit_max_tokens"], False)
        for forbidden in ("before_load", "idle_unload_s", "mcp_servers",
                          "reasoning_budget_tokens", "experimental_speed_projection"):
            self.assertNotIn(forbidden, cfg)
            self.assertNotIn(forbidden, shared)

    def test_ready_made_pack_reads_dense_gguf_twice_and_names_table_and_embedding(self):
        root = Path("/runtime")
        extra = ["--ple-file", "/models/ple-fp8.gguf", "--embd-file", "/models/token-embd-bf16.gguf"]
        cfg, _ = adapter.configuration(adapter.parser().parse_args(arguments(root) + extra))
        args = cfg["args"]
        self.assertEqual(args[:10], [
            "--pack", native("/runtime/pack"), "--native", native("/runtime/model.gguf"),
            "--native-dense-gguf", native("/runtime/model.gguf"),
            "--ple-gguf", native("/models/ple-fp8.gguf"),
            "--embd-gguf", native("/models/token-embd-bf16.gguf")])
        self.assertEqual(args.count("--ple-gguf"), 1)
        self.assertEqual(cfg["vision"]["model"], native("/runtime/model.gguf"))
        plain, _ = adapter.configuration(adapter.parser().parse_args(arguments(root)))
        self.assertNotIn("--native-dense-gguf", plain["args"])
        self.assertNotIn("--embd-gguf", plain["args"])
        self.assertEqual(plain["args"][:4], ["--pack", native("/runtime/pack"), "--native", native("/runtime/model.gguf")])
        self.assertEqual(plain["args"][4:6], ["--ple-gguf", native("/runtime/model.gguf")])

    def test_ready_made_pack_options_come_as_a_pair(self):
        for extra in (["--ple-file", "/models/ple-fp8.gguf"], ["--embd-file", "/models/token-embd-bf16.gguf"]):
            with self.subTest(extra=extra), self.assertRaises(ValueError):
                adapter.configuration(adapter.parser().parse_args(arguments(Path("/runtime")) + extra))

    def test_explicit_ple_shard_keeps_the_first_shard_as_the_native_model(self):
        root = Path("/runtime")
        shard = str(Path("/models/shard-two.gguf"))
        args = arguments(root) + ["--ple-shard", "/models/shard-two.gguf"]
        cfg, _ = adapter.configuration(adapter.parser().parse_args(args))
        self.assertEqual(cfg["args"][:6], [
            "--pack", str(root / "pack"), "--native", str(root / "model.gguf"),
            "--ple-gguf", shard])

    def test_default_native_args_keep_the_existing_fixture_without_expert_memory_flags(self):
        cfg, _ = adapter.configuration(adapter.parser().parse_args(arguments(Path("/runtime"))))
        self.assertEqual(cfg["args"], [
            "--pack", native("/runtime/pack"), "--native", native("/runtime/model.gguf"), "--ple-gguf",
            native("/runtime/model.gguf"), "--expert-profile", native("/runtime/profile.bin"), "--mtp",
            native("/runtime/mtp"), "--max-context", "262144", "--expert-cache", "auto", "--prefill",
            "auto", "--spec", "4", "--spec-min-p", "0.5", "--kv", "int8", "--kv-resident",
            "32768", "--vram-reserve-mib", "700", "--vision",
        ])

    def test_without_mtp_the_engine_gets_no_draft_layer_option_and_keeps_spec(self):
        # Upstream (strata_control/draft_layer.py) drops --mtp and --spec-min-p, keeps --spec.
        args = arguments(Path("/runtime"))
        del args[args.index("--mtp"):args.index("--mtp") + 2]
        cfg, _ = adapter.configuration(adapter.parser().parse_args(args))
        full, _ = adapter.configuration(adapter.parser().parse_args(arguments(Path("/runtime"))))
        expected = list(full["args"])
        for option in ("--mtp", "--spec-min-p"):
            del expected[expected.index(option):expected.index(option) + 2]
        self.assertEqual(cfg["args"], expected)
        self.assertIn("--spec", cfg["args"])

    def test_coder_leaves_ple_shard_discovery_to_native_split_model_loader(self):
        root = Path("/runtime")
        parsed = adapter.parser().parse_args(arguments(root))
        parsed.expert_profile_kind = "coder"
        parsed.model = str(root / "Example-Coder-IQ1_M-00001-of-00002.gguf")
        parsed.expert_profile = str(root / "data/expert-profile-coder.bin")
        cfg, _ = adapter.configuration(parsed)
        self.assertNotIn("--ple-gguf", cfg["args"],
                         "Coder's PLE table is in shard 2; forcing shard 1 disables native discovery")
        self.assertEqual(cfg["args"][cfg["args"].index("--native") + 1], parsed.model)
        self.assertEqual(cfg["args"][cfg["args"].index("--expert-profile") + 1], parsed.expert_profile)
        self.assertNotIn("--expert-profile-kind", cfg["args"])

    def test_owned_profile_kind_is_parsed_without_changing_standard_native_arguments(self):
        root = Path("/runtime")
        baseline, _ = adapter.configuration(adapter.parser().parse_args(arguments(root)))
        standard, _ = adapter.configuration(adapter.parser().parse_args(
            arguments(root) + ["--expert-profile-kind=standard"]))
        self.assertEqual(standard, baseline)
        for option in (["--expert-profile-kind=coder"], ["--expert-profile-kind", "coder"]):
            with self.subTest(option=option):
                cfg, _ = adapter.configuration(adapter.parser().parse_args(arguments(root) + option))
                self.assertEqual(cfg["args"], [arg for index, arg in enumerate(baseline["args"])
                                               if index not in (4, 5)])

    def test_expert_memory_flags_reach_native_engine_without_invented_restrictions(self):
        baseline, _ = adapter.configuration(adapter.parser().parse_args(arguments(Path("/runtime"))))
        for flags in (["--mmap-experts"], ["--resident-experts"],
                      ["--mmap-experts", "--resident-experts"]):
            with self.subTest(flags=flags):
                with contextlib.redirect_stderr(io.StringIO()):
                    try:
                        parsed = adapter.parser().parse_args(arguments(Path("/runtime")) + flags)
                    except SystemExit:
                        self.fail(f"native expert memory flags should be accepted: {flags}")
                cfg, _ = adapter.configuration(parsed)
                self.assertEqual(cfg["args"], baseline["args"][:-1] + flags + ["--vision"])

    def test_expert_memory_flags_reject_values_and_profile_choice_rejects_unknown_kinds(self):
        for flag in ("--mmap-experts=true", "--resident-experts=1", "--expert-profile-kind=unknown",
                     "--expert-profile-kind=/tmp/profile"):
            with self.subTest(flag=flag), contextlib.redirect_stderr(io.StringIO()), self.assertRaises(SystemExit):
                adapter.parser().parse_args(arguments(Path("/runtime")) + [flag])

    def test_yarn_policy_reaches_native_engine_for_extended_contexts(self):
        for context, factor in ((524288, 2), (1048576, 4)):
            with self.subTest(context=context):
                args = arguments(Path("/runtime")) + [
                    "--max-context", str(context), "--rope-scaling", "yarn",
                    "--rope-scale", str(factor), "--yarn-orig-ctx", "262144",
                ]
                cfg, shared = adapter.configuration(adapter.parser().parse_args(args))
                for name, expected in (("max-context", str(context)), ("rope-scaling", "yarn"),
                                       ("rope-scale", str(float(factor))), ("yarn-orig-ctx", "262144")):
                    self.assertEqual(cfg["args"][cfg["args"].index("--" + name) + 1], expected)
                self.assertEqual(cfg["sampling"], {"temperature": 1.0, "top_p": 0.95, "top_k": 20})
                self.assertEqual(shared, {"reasoning_effort": "high", "max_tokens": 100000})

    def test_rope_policy_preserves_native_defaults_and_accepts_modes(self):
        cfg, _ = adapter.configuration(adapter.parser().parse_args(arguments(Path("/runtime"))))
        for option in ("--rope-scaling", "--rope-scale", "--yarn-orig-ctx"):
            self.assertNotIn(option, cfg["args"])
        for mode in ("none", "linear", "yarn"):
            with self.subTest(mode=mode):
                cfg, _ = adapter.configuration(adapter.parser().parse_args(
                    arguments(Path("/runtime")) + ["--rope-scaling", mode, "--rope-scale", "1"]))
                self.assertEqual(cfg["args"][cfg["args"].index("--rope-scaling") + 1], mode)
                self.assertNotIn("--yarn-orig-ctx", cfg["args"])

    def test_rope_policy_rejects_invalid_values(self):
        for name, invalid in (("rope-scaling", "dynamic"), ("rope-scale", "0.5"),
                              ("rope-scale", "0"), ("rope-scale", "-1"),
                              ("rope-scale", "nan"), ("rope-scale", "inf"),
                              ("rope-scale", "-inf"), ("rope-scale", "oops"),
                              ("yarn-orig-ctx", "0"), ("yarn-orig-ctx", "-1"),
                              ("yarn-orig-ctx", "oops")):
            with self.subTest(option=name, value=invalid):
                with contextlib.redirect_stderr(io.StringIO()), self.assertRaises(SystemExit):
                    adapter.parser().parse_args(arguments(Path("/runtime")) + [f"--{name}={invalid}"])

    def test_no_abbreviated_or_hook_options(self):
        for extra in (["--max-cont", "32"], ["--before-load", "command"], ["--fit-max-tokens"]):
            with contextlib.redirect_stderr(io.StringIO()), self.assertRaises(SystemExit):
                adapter.parser().parse_args(arguments(Path("/runtime")) + extra)

    def test_configuration_is_private_and_removed_after_normal_exit(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "server.py").write_text('''import json, os, sys
from pathlib import Path
p = Path(sys.argv[sys.argv.index("--config") + 1])
print(json.dumps({"path": str(p), "cfg": json.loads(p.read_text()),
                  "shared": json.loads(p.with_suffix("").with_name("launch.shared-settings.json").read_text()),
                  "cwd": os.getcwd(), "mode": p.parent.stat().st_mode & 0o777}), flush=True)
''')
            done = subprocess.run([sys.executable, "-c", SOURCE.read_text()] + arguments(root),
                                  text=True, capture_output=True, timeout=10, check=True)
            result = json.loads(done.stdout)
            if os.name == "posix":
                self.assertEqual(result["mode"], 0o700)
            self.assertEqual(result["cwd"], str(root))
            self.assertEqual(result["shared"]["max_tokens"], 100000)
            self.assertFalse(Path(result["path"]).parent.exists())

    @unittest.skipUnless(os.name == "posix", "process groups require POSIX")
    def test_same_process_group_and_early_term_configuration_cleanup(self):
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            (root / "server.py").write_text('''import json, os, subprocess, sys, time
from pathlib import Path
p = Path(sys.argv[sys.argv.index("--config") + 1])
child = subprocess.Popen([sys.executable, "-c", "import time; time.sleep(60)"])
print(json.dumps({"path": str(p), "group": os.getpgrp(), "child_group": os.getpgid(child.pid)}), flush=True)
time.sleep(60)
''')
            proc = subprocess.Popen([sys.executable, "-c", SOURCE.read_text()] + arguments(root),
                                    text=True, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                                    start_new_session=True)
            try:
                result = json.loads(proc.stdout.readline())
                self.assertEqual(result["group"], proc.pid)
                self.assertEqual(result["child_group"], proc.pid)
                os.killpg(proc.pid, signal.SIGTERM)
                proc.communicate(timeout=10)
                self.assertFalse(Path(result["path"]).parent.exists())
            finally:
                try:
                    os.killpg(proc.pid, signal.SIGKILL)
                except ProcessLookupError:
                    pass
                proc.communicate(timeout=10)


if __name__ == "__main__":
    unittest.main()
