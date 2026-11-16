"""The offline half of scripts/measure-candidates.py: every helper, driven by fixture strings.

The script measures the shipped candidates on a real card, which the gate has no: it needs a GPU,
the network and a llama.cpp build. Its parsers, its naming and the TOML it writes are plain
functions, so this test feeds them the text those sources produce — a `llama-bench` JSONL, a
`--version` output, an `nvidia-smi` query line, a `/proc/meminfo` excerpt — and reads back the file
the script writes. No network, no GPU, no process: the script's `Commands` and `Files` are the
seams, and the test puts its own in them. What it cannot prove is that `llama-bench` still answers
in this shape on a real card: running the script is how a contributor finds that out.
"""
import contextlib
import hashlib
import importlib.util
import io
import json
import tempfile
import tomllib
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SCRIPT = ROOT / "scripts" / "measure-candidates.py"
# The files this script writes (`<id>-<card>-llama-<build>-<flavour>.toml`): the Strata and Edge0
# recipes of the same directory are measured by hand and have other knobs and methods.
SHIPPED = sorted((ROOT / "pairs" / "measured").glob("*-llama-*.toml"))

VERSION_TEXT = "version: 0.8.0-dev (build 11960, commit 8642541b2)\nbuilt with cc on Ubuntu 24.04\n"
GPU_LINE = "NVIDIA GeForce RTX 5090, 32607"
GPU_TWO_LINES = "NVIDIA GeForce RTX 5090, 32607\nNVIDIA GeForce RTX 5090, 32607\n"
MEMINFO = "MemTotal:       95420416 kB\nMemFree:         1000000 kB\nMemAvailable:   50000000 kB\n"

# The rows `llama-bench -p 512 -n 128 -r 3 -o jsonl` prints for one candidate: the prefill row and
# the three rows that generated 128 tokens. The decode rate of a row is `avg_ts`.
BENCH_ROWS = "\n".join(
    [
        '{"model": "Qwen3-4B-Q4_K_M.gguf", "n_prompt": 512, "n_gen": 0, "n_gpu_layers": 99,'
        ' "n_batch": 512, "n_threads": 8, "flash_attn": "on", "n_runs": 1,'
        ' "avg_ns": 0.21, "avg_s": 0.21, "avg_p": 2438.1, "avg_t": 0.0, "avg_ts": 0.0}',
        '{"model": "Qwen3-4B-Q4_K_M.gguf", "n_prompt": 512, "n_gen": 128, "n_gpu_layers": 99,'
        ' "n_batch": 512, "n_threads": 8, "flash_attn": "on", "n_runs": 1,'
        ' "avg_ns": 0.21, "avg_s": 1.41, "avg_p": 2438.1, "avg_t": 1.2, "avg_ts": 100.0}',
        '{"model": "Qwen3-4B-Q4_K_M.gguf", "n_prompt": 512, "n_gen": 128, "n_gpu_layers": 99,'
        ' "n_batch": 512, "n_threads": 8, "flash_attn": "on", "n_runs": 1,'
        ' "avg_ns": 0.21, "avg_s": 1.33, "avg_p": 2438.1, "avg_t": 1.12, "avg_ts": 114.4}',
        '{"model": "Qwen3-4B-Q4_K_M.gguf", "n_prompt": 512, "n_gen": 128, "n_gpu_layers": 99,'
        ' "n_batch": 512, "n_threads": 8, "flash_attn": "on", "n_runs": 1,'
        ' "avg_ns": 0.21, "avg_s": 1.24, "avg_p": 2438.1, "avg_t": 1.03, "avg_ts": 124.3}',
    ]
) + "\n"


def load_script():
    spec = importlib.util.spec_from_file_location("measure_candidates", SCRIPT)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def candidate(**over):
    """One candidate in the shape `pairs/candidates.toml` states, with the shipped 4B's figures."""
    data = {
        "id": "qwen3-4b",
        "label": "Qwen3 4B",
        "backend": "llama-cpp",
        "model": {
            "repo": "Qwen/Qwen3-4B-GGUF",
            "file": "Qwen3-4B-Q4_K_M.gguf",
            "quant": "Q4_K_M",
            "size_bytes": 2497280256,
            "sha256": "7485fe6f11af29433bc51cab58009521f205840f5b4ae3a32fa7f92e8534fdf5",
        },
    }
    data.update(over)
    return data


class FakeCommands:
    """The processes the script starts, answered from a table: nothing runs."""

    def __init__(self, version=VERSION_TEXT, gpu=GPU_LINE, bench=BENCH_ROWS):
        self.version, self.gpu, self.bench = version, gpu, bench
        self.started = []

    def output(self, argv, cwd=None, env=None, timeout=None):
        program = Path(argv[0]).name
        self.started.append((program, list(argv), cwd, env))
        if program == "llama-server":
            return self.version
        if program == "nvidia-smi":
            return self.gpu
        if program == "llama-bench":
            return self.bench
        raise AssertionError(f"unexpected command {program}")

    def said(self, argv, cwd=None, env=None, timeout=None):
        # `llama-server --version` prints on standard error; the fake answers both streams as one.
        return self.output(argv, cwd=cwd, env=env, timeout=timeout)


class FakeFiles:
    """The downloads: answers with bytes it is given, and records what it was asked for."""

    def __init__(self, payload=b"weights"):
        self.payload = payload
        self.urls = []
        self.written = []

    def download(self, url, target):
        self.urls.append(url)
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(self.payload)
        self.written.append(url)

    def remove(self, path):
        path.unlink(missing_ok=True)


@contextlib.contextmanager
def quiet():
    """Sends the script's own printing away, so a test reads it from one buffer."""
    out, err = io.StringIO(), io.StringIO()
    with contextlib.redirect_stdout(out), contextlib.redirect_stderr(err):
        yield out, err


class ParserTests(unittest.TestCase):
    def setUp(self):
        self.script = load_script()

    def test_the_decode_rate_is_the_mean_of_the_generated_rows(self):
        self.assertAlmostEqual(self.script.bench_rate(BENCH_ROWS), (100.0 + 114.4 + 124.3) / 3)

    def test_the_rate_is_rounded_to_a_tenth(self):
        self.assertEqual(self.script.rate_text(self.script.bench_rate(BENCH_ROWS)), "112.9")

    def test_one_generated_row_is_its_own_mean(self):
        row = BENCH_ROWS.splitlines()[1]
        self.assertAlmostEqual(self.script.bench_rate(row + "\n"), 100.0)

    def test_a_line_that_is_not_a_row_is_passed_over(self):
        self.assertAlmostEqual(self.script.bench_rate("load: 42%\n" + BENCH_ROWS), 112.9)

    def test_a_row_that_does_not_parse_is_refused(self):
        with self.assertRaises(self.script.Refused):
            self.script.bench_rate('{"n_gen": 128,\n')

    def test_a_prefill_row_states_no_decode_rate(self):
        row = BENCH_ROWS.splitlines()[0]
        with self.assertRaises(self.script.Refused):
            self.script.bench_rate(row + "\n")

    def test_a_row_without_a_decode_rate_is_refused(self):
        row = '{"model": "x.gguf", "n_prompt": 512, "n_gen": 128, "avg_t": 1.0}'
        with self.assertRaises(self.script.Refused):
            self.script.bench_rate(row + "\n")

    def test_the_build_of_the_version_text(self):
        self.assertEqual(self.script.build_of(VERSION_TEXT), "b11960")

    def test_a_version_text_without_a_build_is_refused(self):
        with self.assertRaises(self.script.Refused):
            self.script.build_of("llama-server: unknown\n")

    def test_the_card_of_the_nvidia_smi_answer(self):
        name, mib, count = self.script.gpu_of(GPU_LINE + "\n")
        self.assertEqual((name, mib, count), ("NVIDIA GeForce RTX 5090", 32607, 1))

    def test_two_lines_are_two_cards(self):
        name, mib, count = self.script.gpu_of(GPU_TWO_LINES)
        self.assertEqual((name, mib, count), ("NVIDIA GeForce RTX 5090", 32607, 2))

    def test_an_empty_nvidia_smi_answer_is_refused(self):
        with self.assertRaises(self.script.Refused):
            self.script.gpu_of("\n")

    def test_the_system_memory_of_meminfo(self):
        self.assertEqual(self.script.ram_mib_of(MEMINFO), 93184)

    def test_meminfo_without_a_total_is_refused(self):
        with self.assertRaises(self.script.Refused):
            self.script.ram_mib_of("MemFree: 1 kB\n")

    def test_the_rig_of_the_three_answers(self):
        rig = self.script.rig(GPU_TWO_LINES, MEMINFO)
        self.assertEqual(rig.name, "NVIDIA GeForce RTX 5090")
        self.assertEqual(rig.slug, "rtx5090")
        self.assertEqual(rig.vram_mib, 32607)
        self.assertEqual(rig.gpu_count, 2)
        self.assertEqual(rig.ram_mib, 93184)
        self.assertEqual(rig.card_gb, 32)


class NamingTests(unittest.TestCase):
    def setUp(self):
        self.script = load_script()

    def test_the_slug_of_a_card(self):
        self.assertEqual(self.script.card_slug("NVIDIA GeForce RTX 5090"), "rtx5090")
        self.assertEqual(self.script.card_slug("NVIDIA GeForce RTX 4090"), "rtx4090")
        self.assertEqual(self.script.card_slug("NVIDIA GeForce GTX 1660 SUPER"), "gtx1660super")

    def test_the_words_of_a_card_size(self):
        self.assertEqual(self.script.card_gb_of(32607), 32)
        self.assertEqual(self.script.card_gb_of(24576), 24)
        self.assertEqual(self.script.card_gb_of(12288), 12)

    def test_the_build_and_the_flavour_of_a_cuda_archive(self):
        names = ["llama-bench", "llama-server", "libggml-cuda.so", "libcublas.so.13"]
        self.assertEqual(self.script.flavour_of(names, "llama-b11960-bin-ubuntu-cuda-13.4-x64"), "cuda-13.4")

    def test_a_cuda_build_without_a_version_in_its_name(self):
        self.assertEqual(self.script.flavour_of(["libggml-cuda.so"], "b11960-cuda"), "cuda")

    def test_a_vulkan_build(self):
        self.assertEqual(self.script.flavour_of(["llama-bench", "libggml-vulkan.so"], "b11960"), "vulkan")

    def test_a_build_without_a_card_backend_is_cpu(self):
        self.assertEqual(self.script.flavour_of(["llama-bench", "libggml.so"], "b11960"), "cpu")

    def test_a_cpu_build_is_refused(self):
        with self.assertRaises(self.script.Refused):
            self.script.require_card_flavour("cpu")

    def test_a_card_flavour_is_kept(self):
        self.assertEqual(self.script.require_card_flavour("cuda-13.4"), "cuda-13.4")

    def test_the_archive_variant_of_the_directory_name(self):
        self.assertEqual(
            self.script.archive_variant("llama-b11960-bin-ubuntu-cuda-13.4-x64"),
            "ubuntu-cuda-13.4-x64",
        )
        self.assertEqual(self.script.archive_variant("b11960-cuda-13.4"), "")

    def test_the_backend_revision_with_and_without_a_variant(self):
        self.assertEqual(
            self.script.backend_revision("b11960", "ubuntu-cuda-13.4-x64"),
            "llama.cpp b11960 ubuntu-cuda-13.4-x64",
        )
        self.assertEqual(self.script.backend_revision("b11960", ""), "llama.cpp b11960")

    def test_the_words_of_a_model_label(self):
        self.assertEqual(self.script.model_words("gpt-oss 20B"), "gpt-oss 20B")
        self.assertEqual(
            self.script.model_words("Qwen3 30B-A3B Instruct 2507"), "Qwen3 30B A3B Instruct 2507"
        )

    def test_the_file_name_of_a_measurement(self):
        self.assertEqual(
            self.script.recipe_file("qwen3-4b", "rtx5090", "b11960", "cuda-13.4"),
            "qwen3-4b-rtx5090-llama-b11960-cuda13.4.toml",
        )
        self.assertEqual(
            self.script.recipe_file("gpt-oss-20b", "rtx4090", "b12100", "vulkan"),
            "gpt-oss-20b-rtx4090-llama-b12100-vulkan.toml",
        )

    def test_the_id_of_a_measurement(self):
        self.assertEqual(
            self.script.recipe_id("qwen3-4b", "rtx5090", "b11960"), "measured-qwen3-4b-rtx5090-b11960"
        )


class ChoiceTests(unittest.TestCase):
    def setUp(self):
        self.script = load_script()

    def test_a_file_that_fits_the_card_with_its_headroom_is_measured(self):
        self.assertTrue(self.script.fits_card(2497280256, 32607))
        self.assertTrue(self.script.fits_card(12109566624, 32607))

    def test_a_file_of_the_headroom_line_and_above_is_left_out(self):
        self.assertFalse(self.script.fits_card(31071 * 1024 * 1024, 32607))
        self.assertFalse(self.script.fits_card(63387346208, 32607))

    def test_the_1_5_GiB_headroom_of_a_24_GB_card(self):
        self.assertTrue(self.script.fits_card(22 * 1024 * 1024 * 1024, 24576))
        self.assertFalse(self.script.fits_card(24_500_000_000, 24576))

    def test_the_candidates_of_one_card_are_the_llama_cpp_ones_that_fit(self):
        candidates = [
            candidate(),
            candidate(id="gpt-oss-120b", model=dict(candidate()["model"],
                                                    size_bytes=63387346208)),
            candidate(id="strata-model", backend="strata"),
        ]
        chosen = [item["id"] for item in self.script.choose(candidates, [], 32607)]
        self.assertEqual(chosen, ["qwen3-4b"])

    def test_only_names_the_candidates_asked_for_in_their_order(self):
        candidates = [candidate(id="a"), candidate(id="b"), candidate(id="c")]
        self.assertEqual([c["id"] for c in self.script.choose(candidates, ["c", "a"], 32607)],
                         ["c", "a"])

    def test_an_unknown_name_is_refused(self):
        with self.assertRaises(self.script.Refused):
            self.script.choose([candidate()], ["qwen3-99b"], 32607)

    def test_the_download_address_of_a_candidate_file(self):
        self.assertEqual(
            self.script.download_url(candidate()),
            "https://huggingface.co/Qwen/Qwen3-4B-GGUF/resolve/main/Qwen3-4B-Q4_K_M.gguf",
        )

    def test_a_name_that_is_not_bare_is_refused(self):
        away = candidate(model=dict(candidate()["model"], file="../../etc/passwd"))
        with self.assertRaises(self.script.Refused):
            self.script.download_url(away)
        host = candidate(model=dict(candidate()["model"], repo="https://evil.example.org/x/y"))
        with self.assertRaises(self.script.Refused):
            self.script.download_url(host)


class TextTests(unittest.TestCase):
    def setUp(self):
        self.script = load_script()
        self.rig = self.script.rig(GPU_LINE, MEMINFO)
        self.engine = self.script.Engine("b11960", "cuda-13.4", "ubuntu-cuda-13.4-x64")
        self.hardware = (
            "one 32 GB GPU (GeForce RTX 5090), an 8-core desktop processor and 91 GiB of system memory"
        )
        self.text = self.script.recipe_text(
            candidate(), self.rig, self.engine, 420.77, self.hardware, "2026-11-03"
        )
        self.data = tomllib.loads(self.text)

    def shipped(self):
        return tomllib.loads(SHIPPED[0].read_text(encoding="utf-8"))

    def keys_of(self, data):
        """The shape of a parsed file: every key, with the keys of each table under it."""
        shape = {}
        for key, value in data.items():
            shape[key] = self.keys_of(value) if isinstance(value, dict) else "*"
        return shape

    def test_the_file_ships(self):
        self.assertTrue(SHIPPED, "pairs/measured/ holds the shipped files")

    def test_the_written_file_has_exactly_the_keys_of_a_shipped_one(self):
        self.assertEqual(self.keys_of(self.data), self.keys_of(self.shipped()))

    def test_the_first_line_of_the_file(self):
        self.assertEqual(self.text.splitlines()[0], SHIPPED[0].read_text(encoding="utf-8").splitlines()[0])

    def test_the_values_that_come_from_the_candidate(self):
        model = self.data["model"]
        self.assertEqual(model["repo"], "Qwen/Qwen3-4B-GGUF")
        self.assertEqual(model["file"], "Qwen3-4B-Q4_K_M.gguf")
        self.assertEqual(model["quant"], "Q4_K_M")
        self.assertEqual(model["size_bytes"], 2497280256)
        self.assertNotIn("sha256", model)

    def test_the_values_that_come_from_the_engine(self):
        self.assertEqual(self.data["engine"],
                         {"backend": "llama-cpp", "build": "b11960", "flavour": "cuda-13.4"})

    def test_the_knobs_are_the_method(self):
        self.assertEqual(self.data["knobs"], {"context": 4096, "gpu_layers": "all", "parallel": 1,
                                              "batch": 512, "threads": 8})

    def test_the_rate_is_rounded_to_a_tenth(self):
        self.assertEqual(self.data["throughput"], {"decode_tokens_per_second": 420.8})

    def test_the_provenance_names_the_pc_the_day_and_the_method(self):
        provenance = self.data["provenance"]
        self.assertEqual(provenance["measured_on"], "2026-11-03")
        self.assertEqual(provenance["hardware"], self.hardware)
        self.assertEqual(provenance["vram_mib"], 32607)
        self.assertEqual(provenance["gpu_count"], 1)
        self.assertEqual(provenance["ram_mib"], 93184)
        self.assertEqual(provenance["backend_revision"], "llama.cpp b11960 ubuntu-cuda-13.4-x64")
        self.assertEqual(provenance["method"], self.shipped()["provenance"]["method"])

    def test_the_words_are_the_shipped_ones_with_the_card_size(self):
        self.assertEqual(self.data["id"], "measured-qwen3-4b-rtx5090-b11960")
        self.assertEqual(self.data["status"], "measured")
        self.assertEqual(self.data["label"], "Qwen3 4B on a 32 GB card")
        self.assertEqual(
            self.data["summary"],
            "Measured: Qwen3 4B Q4_K_M with every layer on one 32 GB card.",
        )
        self.assertEqual(
            self.data["summary_de"],
            "Gemessen: Qwen3 4B Q4_K_M mit allen Schichten auf einer 32-GB-Karte.",
        )

    def test_the_text_names_no_path_host_or_account(self):
        needles = ("@", "://", "www.", ".local", ".internal", ".corp", ".lan", "localhost",
                   "/home/", "/mnt/", "/media/", "/opt/", "/root/", "/srv/", "/tmp/", "/var/")
        for value in self.leaves(self.data):
            lowered = value.lower()
            for needle in needles:
                self.assertNotIn(needle, lowered, f"{needle} in {value!r}")

    def leaves(self, data):
        for value in data.values():
            if isinstance(value, dict):
                yield from self.leaves(value)
            elif isinstance(value, str):
                yield value

    def test_a_hardware_word_that_names_a_place_is_refused(self):
        for words in ("/home/user/one machine", "mail@example.org", "http://rig", "localhost"):
            with self.assertRaises(self.script.Refused):
                self.script.check_hardware(words)

    def test_the_words_of_a_person_pass(self):
        self.script.check_hardware(self.hardware)


def candidates_text(*items):
    """The candidates as a file of the shipped shape."""
    lines = ["schema = 1", ""]
    for item in items:
        lines.append("[[candidate]]")
        for key in ("id", "label", "backend"):
            lines.append(f'{key} = "{item[key]}"')
        lines.append("[candidate.model]")
        for key, value in item["model"].items():
            lines.append(f"{key} = {json.dumps(value)}")
        lines.append("")
    return "\n".join(lines) + "\n"


class RunTests(unittest.TestCase):
    """The whole script over a temp tree, with the processes and the downloads faked."""

    GPU = "NVIDIA GeForce RTX 4090, 24576"
    HARDWARE = "one 24 GB GPU (GeForce RTX 4090), a 16-core desktop processor and 64 GiB of system memory"
    PAYLOAD = b"not really weights"

    def setUp(self):
        self.script = load_script()
        root = tempfile.TemporaryDirectory()
        self.addCleanup(root.cleanup)
        base = Path(root.name)
        # A directory named as an extracted archive names itself: the flavour and the variant
        # of the build are read out of it.
        self.llama = base / "llama-b11960-bin-ubuntu-cuda-13.4-x64"
        self.llama.mkdir()
        for name in ("llama-bench", "llama-server", "libggml-cuda.so"):
            (self.llama / name).write_bytes(b"")
        self.models, self.out = base / "models", base / "out"
        self.models.mkdir()
        self.out.mkdir()
        digest = hashlib.sha256(self.PAYLOAD).hexdigest()
        self.small = candidate(model=dict(candidate()["model"], sha256=digest))
        self.big = candidate(id="gpt-oss-120b", label="gpt-oss 120B",
                             model=dict(self.small["model"], file="gpt-oss-120b-MXFP4.gguf",
                                        quant="MXFP4", size_bytes=63387346208))
        self.candidates = base / "candidates.toml"
        self.candidates.write_text(candidates_text(self.small, self.big), encoding="utf-8")
        self.meminfo = base / "meminfo"
        self.meminfo.write_text(MEMINFO, encoding="utf-8")
        self.commands = FakeCommands(gpu=self.GPU)
        self.files = FakeFiles(self.PAYLOAD)

    def arguments(self, *extra):
        return [
            "--llama-dir", str(self.llama),
            "--models-dir", str(self.models),
            "--out", str(self.out),
            "--hardware", self.HARDWARE,
            *extra,
        ]

    def run_main(self, *extra):
        with quiet() as (out, err):
            code = self.script.main(self.arguments(*extra), commands=self.commands,
                                    files=self.files, meminfo=self.meminfo,
                                    candidates=self.candidates)
        return code, out.getvalue() + err.getvalue()

    def test_a_dry_run_downloads_and_runs_and_writes_nothing(self):
        code, plan = self.run_main("--dry-run")
        self.assertEqual(code, 0)
        self.assertEqual(self.files.urls, [])
        self.assertEqual([item[0] for item in self.commands.started], ["llama-server", "nvidia-smi"])
        self.assertEqual(list(self.out.iterdir()), [])
        self.assertEqual(list(self.models.iterdir()), [])
        self.assertIn("qwen3-4b", plan)
        self.assertIn("qwen3-4b-rtx4090-llama-b11960-cuda13.4.toml", plan)
        self.assertIn("gpt-oss-120b", plan)

    def test_a_run_writes_one_file_per_candidate_that_fits(self):
        code, said = self.run_main()
        self.assertEqual(code, 0)
        written = sorted(path.name for path in self.out.iterdir())
        self.assertEqual(written, ["qwen3-4b-rtx4090-llama-b11960-cuda13.4.toml"])
        self.assertIn("qwen3-4b-rtx4090-llama-b11960-cuda13.4.toml", said)
        data = tomllib.loads((self.out / written[0]).read_text(encoding="utf-8"))
        self.assertEqual(data["id"], "measured-qwen3-4b-rtx4090-b11960")
        self.assertEqual(data["label"], "Qwen3 4B on a 24 GB card")
        self.assertEqual(data["provenance"]["hardware"], self.HARDWARE)
        self.assertEqual(data["provenance"]["vram_mib"], 24576)
        self.assertEqual(data["provenance"]["ram_mib"], 93184)
        self.assertEqual(data["provenance"]["measured_on"], self.script.today())
        self.assertAlmostEqual(data["throughput"]["decode_tokens_per_second"], 112.9)

    def test_the_bench_runs_the_method_in_the_build_directory(self):
        self.run_main()
        _, argv, cwd, env = next(item for item in self.commands.started if item[0] == "llama-bench")
        self.assertEqual(cwd, str(self.llama))
        self.assertEqual(env["LD_LIBRARY_PATH"], str(self.llama))
        for flag in ("-ngl", "99", "-fa", "on", "-p", "512", "-n", "128", "-r", "3", "-o", "jsonl"):
            self.assertIn(flag, argv)
        self.assertEqual(argv[argv.index("-m") + 1], str(self.models / "Qwen3-4B-Q4_K_M.gguf"))

    def test_a_file_that_is_already_them_with_the_right_digest_is_not_downloaded(self):
        (self.models / "Qwen3-4B-Q4_K_M.gguf").write_bytes(self.PAYLOAD)
        code, _ = self.run_main()
        self.assertEqual(code, 0)
        self.assertEqual(self.files.urls, [])

    def test_a_downloaded_file_of_the_wrong_digest_is_deleted_and_the_run_stops(self):
        self.files.payload = b"other bytes"
        code, said = self.run_main()
        self.assertNotEqual(code, 0)
        self.assertFalse((self.models / "Qwen3-4B-Q4_K_M.gguf").exists())
        self.assertIn("SHA-256", said)
        self.assertEqual(list(self.out.iterdir()), [])

    def test_a_file_of_the_wrong_digest_is_replaced(self):
        (self.models / "Qwen3-4B-Q4_K_M.gguf").write_bytes(b"stale")
        code, _ = self.run_main()
        self.assertEqual(code, 0)
        self.assertEqual(len(self.files.urls), 1)
        self.assertEqual((self.models / "Qwen3-4B-Q4_K_M.gguf").read_bytes(), self.PAYLOAD)

    def test_a_file_it_would_overwrite_is_left_alone(self):
        target = self.out / "qwen3-4b-rtx4090-llama-b11960-cuda13.4.toml"
        target.write_text("keep me\n", encoding="utf-8")
        code, said = self.run_main()
        self.assertNotEqual(code, 0)
        self.assertEqual(target.read_text(encoding="utf-8"), "keep me\n")
        self.assertIn("exists", said)
        self.assertEqual([item[0] for item in self.commands.started], ["llama-server", "nvidia-smi"])

    def test_only_measures_the_named_candidate(self):
        code, _ = self.run_main("--only", "gpt-oss-120b")
        self.assertEqual(code, 0)
        self.assertEqual([path.name for path in self.out.iterdir()],
                         ["gpt-oss-120b-rtx4090-llama-b11960-cuda13.4.toml"])

    def test_an_unknown_name_stops_the_run(self):
        code, said = self.run_main("--only", "qwen3-99b")
        self.assertNotEqual(code, 0)
        self.assertIn("qwen3-99b", said)

    def test_a_directory_without_llama_bench_refuses_cleanly(self):
        empty = self.llama.parent / "empty"
        empty.mkdir()
        code, said = self.run_main("--llama-dir", str(empty))
        self.assertNotEqual(code, 0)
        self.assertIn("llama-bench", said)
        self.assertEqual(list(self.out.iterdir()), [])

    def test_a_cpu_build_refuses(self):
        cpu = self.llama.parent / "llama-b11960-bin-ubuntu-x64"
        cpu.mkdir()
        for name in ("llama-bench", "llama-server", "libggml.so"):
            (cpu / name).write_bytes(b"")
        code, said = self.run_main("--llama-dir", str(cpu))
        self.assertNotEqual(code, 0)
        self.assertIn("cpu", said)
        self.assertEqual(list(self.out.iterdir()), [])

    def test_a_hardware_word_that_names_a_place_refuses(self):
        code, said = self.run_main("--hardware", "/home/user/box")
        self.assertNotEqual(code, 0)
        self.assertEqual(list(self.out.iterdir()), [])

    def test_the_plan_says_what_the_pc_is(self):
        _, plan = self.run_main("--dry-run")
        self.assertIn("rtx4090", plan)
        self.assertIn("24576", plan)
        self.assertIn("b11960", plan)
