"""The launch harness: its masking and comparison, and the fixtures and snapshot it pins."""
import contextlib
import hashlib
import importlib.util
import io
import json
import os
import shlex
import stat
import subprocess
import tempfile
import tomllib
import unittest
import unittest.mock
from collections import Counter
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SCRIPT = ROOT / "scripts" / "launch-harness.py"
FIXTURES = ROOT / "tests" / "fixtures" / "harness"
IB = ROOT / "target" / "debug" / ("ib.exe" if os.name == "nt" else "ib")


def load_harness():
    spec = importlib.util.spec_from_file_location("launch_harness", SCRIPT)
    assert spec is not None and spec.loader is not None, SCRIPT
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


harness = load_harness()


def run_harness(*argv):
    """(status, stdout, stderr) of one run of the script's `main`."""
    out, err = io.StringIO(), io.StringIO()
    with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
        status = harness.main(list(argv))
    return status, out.getvalue(), err.getvalue()


def write_json(path, value):
    Path(path).write_text(json.dumps(value), encoding="utf-8")


def entry(case_id, env=(), args=()):
    return {"id": case_id, "env": list(env), "program": "<program>", "args": list(args)}


def catalog_fixture():
    return tomllib.loads((FIXTURES / "catalog.toml").read_text(encoding="utf-8"))


def cases_fixture():
    return json.loads((FIXTURES / "cases.json").read_text(encoding="utf-8"))


class MaskingTests(unittest.TestCase):
    def test_masking_replaces_the_program_and_hashes_the_script(self):
        script = "import sys\nprint('it is a long adapter source')\n" * 8
        self.assertGreater(len(script), 200)
        line = shlex.join(["/opt/some machine/python", "-c", script, "--port", "8081"])
        line = "A=1 B='two words' " + line

        result = harness.snapshot_entry("strata", line)

        digest = hashlib.sha256(script.encode("utf-8")).hexdigest()[:16]
        self.assertEqual(
            result,
            {
                "id": "strata",
                "env": ["A=1", "B=two words"],
                "program": "<program>",
                "args": ["-c", f"<script:{digest}>", "--port", "8081"],
            },
        )
        self.assertNotIn("some machine", json.dumps(result))

    def test_a_script_is_hashed_only_after_dash_c_and_beyond_200_characters(self):
        at_limit, past_limit = "x" * 200, "x" * 201

        kept = harness.snapshot_entry("a", shlex.join(["/bin/python", "-c", at_limit]))
        hashed = harness.snapshot_entry("b", shlex.join(["/bin/python", "-c", past_limit]))
        not_a_script = harness.snapshot_entry(
            "c", shlex.join(["/bin/server", "--chat-template-kwargs", past_limit])
        )

        self.assertEqual(kept["args"], ["-c", at_limit])
        self.assertRegex(hashed["args"][1], r"^<script:[0-9a-f]{16}>$")
        self.assertEqual(not_a_script["args"], ["--chat-template-kwargs", past_limit])

    def test_a_command_line_without_a_program_is_refused(self):
        with self.assertRaises(ValueError):
            harness.snapshot_entry("none", "A=1 B=2")


class CompareTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)

    def snapshot(self, name, *entries):
        path = Path(self.temp.name) / name
        write_json(path, list(entries))
        return str(path)

    def test_level_1_is_byte_identical_and_level_2_ignores_order(self):
        base = entry("a", ["X=1", "Y=2"], ["-m", "model", "--temp", "0.8", "-c", "4096"])
        same = entry("a", ["X=1", "Y=2"], ["-m", "model", "--temp", "0.8", "-c", "4096"])
        reordered = entry("a", ["Y=2", "X=1"], ["-c", "4096", "--temp", "0.8", "-m", "model"])
        changed = entry("a", ["X=1", "Y=2"], ["-m", "model", "--temp", "0.80", "-c", "4096"])
        a = self.snapshot("a.json", base)

        self.assertEqual(run_harness("compare", a, self.snapshot("same.json", same))[0], 0)

        status, out, _ = run_harness("compare", a, self.snapshot("order.json", reordered))
        self.assertEqual(status, 1)
        self.assertIn("the same tokens in a different order", out)
        self.assertEqual(
            run_harness("compare", a, self.snapshot("order.json", reordered), "--level", "2")[0], 0
        )

        for level in ("1", "2"):
            status, out, _ = run_harness(
                "compare", a, self.snapshot("changed.json", changed), "--level", level
            )
            self.assertEqual(status, 1, f"a changed value differs at level {level}")
            self.assertIn("args: - '0.8'", out)
            self.assertIn("args: + '0.80'", out)

    def test_a_repeated_token_is_not_the_same_as_a_single_one_at_level_2(self):
        once = self.snapshot("once.json", entry("a", args=["--temp", "0.8"]))
        twice = self.snapshot("twice.json", entry("a", args=["--temp", "0.8", "--temp", "0.8"]))

        status, out, _ = run_harness("compare", once, twice, "--level", "2")

        self.assertEqual(status, 1)
        self.assertIn("args: + '--temp'", out)

    def test_a_case_in_only_one_snapshot_is_a_difference_at_every_level(self):
        both = self.snapshot("both.json", entry("a"), entry("b"))
        one = self.snapshot("one.json", entry("a"))

        for level in ("1", "2"):
            status, out, _ = run_harness("compare", both, one, "--level", level)
            self.assertEqual(status, 1)
            self.assertIn("b: only in the first snapshot", out)

    def test_a_file_that_is_not_a_snapshot_is_a_tool_failure(self):
        good = self.snapshot("good.json", entry("a"))
        broken = Path(self.temp.name) / "broken.json"
        broken.write_text("{\"id\": 1}", encoding="utf-8")

        status, _, err = run_harness("compare", good, str(broken))

        self.assertEqual(status, 2)
        self.assertIn("not a snapshot", err)


class SnapshotCommandTests(unittest.TestCase):
    """`snapshot` against a stand-in for `ib`, so that no built binary is needed."""

    FAKE_IB = (
        "#!/bin/sh\n"
        'case "$*" in *fail-me*) echo "no such preset" >&2; exit 3 ;; esac\n'
        'set -- "$@"\n'
        'printf "FROM_OVERLAY=%s " "$INFERENCE_BRAIN_LOCAL_CONFIG"\n'
        'printf "LEAKED=%s " "${INFERENCE_BRAIN_MODEL_DIR-unset}"\n'
        'printf "%s\\n" "/somewhere/server $*"\n'
    )

    def setUp(self):
        if os.name != "posix":
            self.skipTest("the stand-in for ib is a shell script")
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.dir = Path(self.temp.name)
        self.ib = self.dir / "fake-ib"
        self.ib.write_text(self.FAKE_IB, encoding="utf-8")
        self.ib.chmod(self.ib.stat().st_mode | stat.S_IXUSR)
        (self.dir / "catalog.toml").write_text("", encoding="utf-8")
        (self.dir / "overlay.toml").write_text("", encoding="utf-8")

    def snapshot(self, cases):
        write_json(self.dir / "cases.json", cases)
        return run_harness(
            "snapshot",
            "--ib", str(self.ib),
            "--catalog", str(self.dir / "catalog.toml"),
            "--overlay", str(self.dir / "overlay.toml"),
            "--cases", str(self.dir / "cases.json"),
            "--out", str(self.dir / "out.json"),
        )

    def test_a_case_becomes_one_dry_run_with_the_overlay_as_its_only_configuration(self):
        os.environ["INFERENCE_BRAIN_MODEL_DIR"] = "/caller/models"
        self.addCleanup(os.environ.pop, "INFERENCE_BRAIN_MODEL_DIR", None)

        status, _, err = self.snapshot(
            [
                {"id": "plain", "model": "m1"},
                {
                    "id": "full",
                    "model": "m2",
                    "preset": "fast",
                    "port": 9100,
                    "extra_args": ["-c", "4096"],
                },
            ]
        )

        self.assertEqual((status, err), (0, ""))
        written = json.loads((self.dir / "out.json").read_text(encoding="utf-8"))
        overlay = f"FROM_OVERLAY={(self.dir / 'overlay.toml').resolve()}"
        self.assertEqual([item["id"] for item in written], ["plain", "full"])
        self.assertEqual(written[0]["env"], [overlay, "LEAKED=unset"])
        self.assertEqual(
            written[0]["args"],
            ["--config", str(self.dir / "catalog.toml"), "dry-run", "m1"],
        )
        self.assertEqual(
            written[1]["args"][2:],
            ["dry-run", "--preset", "fast", "--port", "9100", "m2", "-c", "4096"],
        )

    def test_the_callers_user_catalog_never_reaches_a_snapshot(self):
        config_home = self.dir / "caller-config"
        (config_home / "inference-brain").mkdir(parents=True)
        (config_home / "inference-brain" / "catalog.toml").write_text("[roles]\n", encoding="utf-8")
        for name, value in [("XDG_CONFIG_HOME", str(config_home)), ("APPDATA", "D:\\caller-roaming")]:
            self.enterContext(unittest.mock.patch.dict(os.environ, {name: value}))

        env = harness.dry_run_environment(self.dir / "overlay.toml")

        hidden = Path(env["XDG_CONFIG_HOME"])
        self.assertTrue(hidden.is_absolute())
        self.assertNotEqual(hidden, config_home)
        self.assertFalse((hidden / "inference-brain" / "catalog.toml").exists())
        self.assertNotIn("APPDATA", env)
        # What a snapshot records does not change: only the environment the dry runs get does.
        self.assertEqual(env["INFERENCE_BRAIN_LOCAL_CONFIG"], str((self.dir / "overlay.toml").resolve()))

    def test_a_failing_dry_run_names_its_case_and_writes_nothing(self):
        status, _, err = self.snapshot(
            [{"id": "fine", "model": "m1"}, {"id": "broken-case", "model": "fail-me"}]
        )

        self.assertEqual(status, 2)
        self.assertIn("case broken-case", err)
        self.assertIn("status 3", err)
        self.assertIn("no such preset", err)
        self.assertFalse((self.dir / "out.json").exists())

    def test_cases_with_a_repeated_id_or_an_unknown_key_are_refused(self):
        repeated, _, err = self.snapshot([{"id": "a", "model": "m"}, {"id": "a", "model": "m"}])
        self.assertEqual(repeated, 2)
        self.assertIn("used twice", err)

        unknown, _, err = self.snapshot([{"id": "a", "model": "m", "args": ["-c"]}])
        self.assertEqual(unknown, 2)
        self.assertIn("unknown keys", err)


class CasesCommandTests(unittest.TestCase):
    CATALOG = """
[settings]
default_model = "a"

[presets.balanced]
args = []
[presets.fast]
args = ["-b", "4096"]
[presets.low-vram]
args = ["-ngl", "20"]

[[models]]
key = "llama-a"
backend = "llama.cpp"
backend_kind = "llama-cpp"
[[models]]
key = "llama-by-label"
backend = "turboquant llama.cpp"
[[models]]
key = "vllm-by-label"
backend = "vLLM"
[[models]]
key = "strata-a"
backend = "Strata"
backend_kind = "strata"
"""

    def test_cases_are_every_key_with_balanced_and_every_llama_key_with_the_two_presets(self):
        cases = harness.catalog_cases(tomllib.loads(self.CATALOG))

        self.assertEqual(
            [(case["model"], case["preset"]) for case in cases],
            [
                ("llama-a", "balanced"), ("llama-a", "fast"), ("llama-a", "low-vram"),
                ("llama-by-label", "balanced"), ("llama-by-label", "fast"),
                ("llama-by-label", "low-vram"),
                ("vllm-by-label", "balanced"),
                ("strata-a", "balanced"),
            ],
        )
        self.assertEqual(len({case["id"] for case in cases}), len(cases))

    def test_a_preset_the_catalog_does_not_declare_is_left_out(self):
        catalog = tomllib.loads(self.CATALOG.replace("[presets.low-vram]", "[presets.other]"))

        presets = {case["preset"] for case in harness.catalog_cases(catalog)}

        self.assertEqual(presets, {"balanced", "fast"})

    def test_the_cases_file_it_writes_is_one_the_snapshot_reads(self):
        with tempfile.TemporaryDirectory() as temp:
            catalog, out = Path(temp) / "catalog.toml", Path(temp) / "cases.json"
            catalog.write_text(self.CATALOG, encoding="utf-8")

            status, stdout, _ = run_harness("cases", "--catalog", str(catalog), "--out", str(out))

            self.assertEqual(status, 0)
            self.assertIn("wrote 8 cases", stdout)
            self.assertEqual(len(harness.read_cases(out)), 8)


def pairs_of(args):
    return [list(pair) for pair in zip(args, args[1:], strict=False)]


class FixtureTests(unittest.TestCase):
    ORDER_ROWS = ("harness-llama-order-a", "harness-llama-order-b", "harness-llama-order-c")
    MODES = ("fast", "coding", "thinking", "deep", "instruct")
    PROFILES = ("qwen", "qwen38", "qwen40b")

    def rows(self):
        return {row["key"]: row for row in catalog_fixture()["models"]}

    def test_cases_cover_every_hard_case_shape(self):
        ids = {case["id"] for case in cases_fixture()}

        singles = [
            "d1-sampling-only-preset", "inline-form", "repeated-flag", "ngl-all", "spec-none",
            "vllm", "strata", "polystrata", "request-context",
        ]
        self.assertEqual([i for i in singles if i not in ids], [])
        # A mode family is one case per mode: `mode-qwen-fast`, `mode-qwen-coding`, ...
        for profile in self.PROFILES:
            family = {f"mode-{profile}-{mode}" for mode in self.MODES}
            self.assertEqual(sorted(family - ids), [], f"mode-{profile}")
            self.assertTrue(
                any(i.startswith(f"mode-{profile}-") for i in ids), f"the family mode-{profile}"
            )

    def test_every_case_names_a_row_and_a_preset_of_the_catalog(self):
        catalog = catalog_fixture()
        keys = {row["key"] for row in catalog["models"]}
        presets = set(catalog["presets"])

        for case in cases_fixture():
            self.assertIn(case["model"], keys, case["id"])
            self.assertIn(case.get("preset", "balanced"), presets, case["id"])
        self.assertLessEqual(len(cases_fixture()), 60, "the harness is sized by cases")

    def test_every_row_is_synthetic_and_every_adapter_has_one(self):
        rows = self.rows()

        self.assertTrue(all(key.startswith("harness-") for key in rows))
        kinds = {row["backend_kind"] for row in rows.values()}
        self.assertEqual(
            kinds, {"llama-cpp", "vllm", "ninfer", "freetoken", "strata", "polystrata"}
        )

    def test_the_catalog_carries_every_hard_case_shape(self):
        rows = self.rows()
        args = {key: row["args"] for key, row in rows.items()}

        orders = [args[key] for key in self.ORDER_ROWS]
        self.assertEqual(len({tuple(order) for order in orders}), 3, "three different orders")
        self.assertEqual(
            [sorted(order) for order in orders[1:]], [sorted(orders[0])] * 2, "the same tokens"
        )
        repeat = args["harness-llama-repeat"]
        self.assertGreater(repeat.count("-ot"), 1)
        self.assertGreater(repeat.count("--temp"), 1)
        self.assertTrue(any(a.startswith("--") and "=" in a for a in args["harness-llama-inline"]))
        spelling = args["harness-llama-spelling"]
        self.assertIn("0.80", spelling)
        self.assertIn("0.8", spelling)
        self.assertEqual(args["harness-llama-ngl-all"][:2], ["-ngl", "all"])
        self.assertEqual(args["harness-llama-ngl-99"][:2], ["-ngl", "99"])
        self.assertIn(["--spec-type", "none"], pairs_of(args["harness-llama-spec-none"]))
        self.assertIn("-md", args["harness-llama-draft"])
        self.assertTrue(any("${model_dir}/" in a for a in args["harness-llama-draft"]))
        for profile in self.PROFILES:
            self.assertEqual(rows[f"harness-llama-{profile}"]["runtime_mode_profile"], profile)

    def test_the_presets_carry_the_d1_and_d6_shapes(self):
        presets = catalog_fixture()["presets"]

        self.assertEqual(presets["balanced"]["args"], [])
        self.assertEqual(presets["sampling-only"]["args"], ["--temp", "0.5"])
        self.assertEqual(presets["ctx-bogus"]["args"][0], "-c")
        self.assertFalse(presets["ctx-bogus"]["args"][1].isdigit())
        self.assertTrue({"fast", "low-vram"} <= presets.keys())

    def test_the_overlay_only_sets_machine_paths_the_catalog_declares(self):
        catalog, overlay = catalog_fixture(), tomllib.loads(
            (FIXTURES / "overlay.toml").read_text(encoding="utf-8")
        )

        self.assertLessEqual(overlay["backends"].keys(), catalog["backends"].keys())
        self.assertTrue(overlay["settings"]["model_dir"].startswith("/srv/harness/"))
        for runtime in catalog["backends"].values():
            program = Path(runtime["program"])
            self.assertFalse(program.is_absolute(), "a machine path in the catalog")


class CommittedSnapshotTests(unittest.TestCase):
    def snapshot_text(self):
        return (FIXTURES / "snapshot.json").read_text(encoding="utf-8")

    def test_the_snapshot_holds_one_entry_per_case_and_only_invented_paths(self):
        text = self.snapshot_text()
        entries = json.loads(text)

        self.assertEqual([e["id"] for e in entries], [c["id"] for c in cases_fixture()])
        self.assertTrue(all(e["program"] == "<program>" for e in entries))
        paths = [t for e in entries for t in e["args"] if t.startswith("/")]
        self.assertEqual([p for p in paths if not p.startswith("/srv/harness/")], [])
        self.assertNotIn(str(ROOT), text)
        scripts = [e["args"][1] for e in entries if e["args"][:1] == ["-c"]]
        self.assertTrue(all(len(s) <= 200 for s in scripts), "an unmasked adapter source")

    def test_the_three_option_orders_launch_the_same_tokens_in_different_orders(self):
        by_id = {e["id"]: e["args"] for e in json.loads(self.snapshot_text())}

        def without_alias(args):
            at = args.index("--alias")
            return args[:at] + args[at + 2 :]

        a, b, c = (without_alias(by_id[f"order-{name}"]) for name in "abc")
        self.assertNotEqual(a, b)
        self.assertNotEqual(a, c)
        self.assertEqual(Counter(a), Counter(b))
        self.assertEqual(Counter(a), Counter(c))

    def test_committed_snapshot_matches_the_current_binary(self):
        if os.name != "posix":
            self.skipTest("the committed snapshot holds POSIX paths")
        if not IB.is_file():
            self.skipTest("target/debug/ib is not built; run `cargo build --locked --bin ib`")
        with tempfile.TemporaryDirectory() as temp:
            out = Path(temp) / "now.json"

            status, _, err = run_harness(
                "snapshot",
                "--ib", str(IB),
                "--catalog", str(FIXTURES / "catalog.toml"),
                "--overlay", str(FIXTURES / "overlay.toml"),
                "--cases", str(FIXTURES / "cases.json"),
                "--out", str(out),
            )
            self.assertEqual((status, err), (0, ""))
            status, differences, _ = run_harness(
                "compare", str(FIXTURES / "snapshot.json"), str(out), "--level", "1"
            )

        self.assertEqual(status, 0, differences)

    def test_a_migrated_catalog_builds_every_final_argv_identically(self):
        """`ib migrate` changes no row: the snapshot of the schema 2 catalog is the committed one."""
        if os.name != "posix":
            self.skipTest("the committed snapshot holds POSIX paths")
        # Built here, so that the test never runs a binary older than the source or skips: a
        # missing cargo or a build error is a failure.
        subprocess.run(["cargo", "build", "--locked", "--bin", "ib"], cwd=ROOT, check=True, capture_output=True)
        with tempfile.TemporaryDirectory() as temp:
            migrated = Path(temp) / "catalog.toml"
            result = subprocess.run(
                [str(IB), "--config", str(FIXTURES / "catalog.toml"), "migrate", "--out", str(migrated)],
                env={"PATH": os.environ.get("PATH", "")},
                capture_output=True,
                text=True,
            )
            self.assertEqual(result.returncode, 0, result.stderr)
            # Another directory: the command notes what the catalog now resolves there. The
            # snapshot below still matches because the overlay it uses is named by an absolute
            # path in the environment and sets every relative path the notes list.
            notes = result.stderr.splitlines()
            self.assertTrue(notes and all(line.startswith("note: ") for line in notes), result.stderr)
            self.assertIn("resolves these relative to", notes[-1])
            self.assertTrue(migrated.read_text(encoding="utf-8").startswith("schema = 2\n"))
            out = Path(temp) / "migrated.json"

            status, _, err = run_harness(
                "snapshot",
                "--ib", str(IB),
                "--catalog", str(migrated),
                "--overlay", str(FIXTURES / "overlay.toml"),
                "--cases", str(FIXTURES / "cases.json"),
                "--out", str(out),
            )
            self.assertEqual((status, err), (0, ""))
            status, differences, _ = run_harness(
                "compare", str(FIXTURES / "snapshot.json"), str(out), "--level", "1"
            )

        self.assertEqual(status, 0, differences)


if __name__ == "__main__":
    unittest.main()
