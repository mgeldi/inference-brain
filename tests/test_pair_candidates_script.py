"""The offline half of scripts/check-pair-candidates.py: the GGUF header reader and the comparison.

The script itself needs the network and is not a gate step. Its parser and its comparison are
plain functions, so this test drives them with a synthetic header and a hub that answers from a
table: no network, no model file. What it cannot prove is that the hub still says what
pairs/candidates.toml states; running the script is how a curator finds that out.
"""
import contextlib
import hashlib
import importlib.util
import io
import struct
import tempfile
import tomllib
import unittest
import urllib.request
from pathlib import Path
from unittest import mock

ROOT = Path(__file__).resolve().parents[1]
SCRIPT = ROOT / "scripts" / "check-pair-candidates.py"


def load_script():
    spec = importlib.util.spec_from_file_location("check_pair_candidates", SCRIPT)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def gguf_string(text):
    raw = text.encode("utf-8")
    return struct.pack("<Q", len(raw)) + raw


def gguf_kv(key, kind, payload):
    return gguf_string(key) + struct.pack("<I", kind) + payload


def synthetic_model():
    """(file bytes, size, expected figures): a tiny mixture-of-experts GGUF with a vocabulary array.

    Three tensors of 64, 128 and 64 bytes: the experts' tensor is the middle one."""
    u32 = lambda value: struct.pack("<I", value)
    vocabulary = u32(8) + struct.pack("<Q", 3) + b"".join(gguf_string(w) for w in ("a", "bb", "ccc"))
    metadata = [
        gguf_kv("general.architecture", 8, gguf_string("example")),
        gguf_kv("general.alignment", 4, u32(32)),
        gguf_kv("example.context_length", 4, u32(4096)),
        gguf_kv("example.block_count", 4, u32(2)),
        gguf_kv("example.attention.head_count", 4, u32(8)),
        gguf_kv("example.attention.head_count_kv", 4, u32(2)),
        gguf_kv("example.attention.key_length", 4, u32(16)),
        gguf_kv("example.attention.value_length", 4, u32(16)),
        gguf_kv("example.expert_count", 4, u32(4)),
        gguf_kv("example.expert_used_count", 4, u32(1)),
        gguf_kv("example.full_attention_interval", 4, u32(2)),
        gguf_kv("example.ssm.conv_kernel", 4, u32(4)),
        gguf_kv("example.ssm.state_size", 4, u32(8)),
        gguf_kv("example.ssm.group_count", 4, u32(2)),
        gguf_kv("example.ssm.inner_size", 4, u32(32)),
        gguf_kv("tokenizer.ggml.tokens", 9, vocabulary),
    ]
    tensors = [("blk.0.attn_q.weight", 0), ("blk.0.ffn_gate_exps.weight", 64), ("output.weight", 192)]
    header = b"GGUF" + u32(3) + struct.pack("<QQ", len(tensors), len(metadata)) + b"".join(metadata)
    for name, offset in tensors:
        header += gguf_string(name) + u32(1) + struct.pack("<Q", 8) + u32(0) + struct.pack("<Q", offset)
    start = -(-len(header) // 32) * 32
    data = header + b"\0" * (start - len(header)) + b"\0" * 256
    figures = {
        "context_length": 4096, "block_count": 2, "head_count": 8, "head_count_kv": 2,
        "key_length": 16, "value_length": 16, "expert_count": 4, "expert_used_count": 1,
        "full_attention_interval": 2, "ssm_conv_kernel": 4, "ssm_state_size": 8,
        "ssm_group_count": 2, "ssm_inner_size": 32, "dense_bytes": 128,
    }
    return data, len(data), figures


def synthetic_shard():
    """(file bytes, size): the second file of a model, without the model's keys: a dense tensor of
    64 bytes and a table of 192."""
    u32 = lambda value: struct.pack("<I", value)
    metadata = [gguf_kv("general.alignment", 4, u32(32))]
    tensors = [("blk.1.attn_q.weight", 0), ("per_layer_token_embd.weight", 64)]
    header = b"GGUF" + u32(3) + struct.pack("<QQ", len(tensors), len(metadata)) + b"".join(metadata)
    for name, offset in tensors:
        header += gguf_string(name) + u32(1) + struct.pack("<Q", 8) + u32(0) + struct.pack("<Q", offset)
    start = -(-len(header) // 32) * 32
    data = header + b"\0" * (start - len(header)) + b"\0" * 256
    return data, len(data)


class FakeHub:
    """Answers the requests of the check from a table; `head` honours the byte count asked for."""

    def __init__(self, info, tree, data):
        self.info, self.entries, self.data = info, tree, data
        self.asked = []

    def json(self, url):
        return self.info

    def tree(self, repo):
        return self.entries

    def head(self, repo, file, count):
        self.asked.append(count)
        return self.data[:count]


def candidate_for(data, size):
    return {
        "id": "example",
        "model": {"repo": "example-org/Example-GGUF", "file": "Example.gguf", "licence": "apache-2.0",
                  "size_bytes": size, "sha256": "ab" * 32},
        "header": {"context_length": 4096, "block_count": 2, "head_count": 8, "head_count_kv": 2,
                   "key_length": 16, "value_length": 16, "expert_count": 4, "expert_used_count": 1,
                   "full_attention_interval": 2, "ssm_conv_kernel": 4, "ssm_state_size": 8,
                   "ssm_group_count": 2, "ssm_inner_size": 32, "dense_bytes": 128},
    }


def hub_for(data, size):
    return FakeHub(
        {"gated": False, "cardData": {"license": "apache-2.0"}},
        [{"path": "Example.gguf", "size": size, "lfs": {"oid": "ab" * 32}}, {"path": "README.md", "size": 5}],
        data,
    )


class HeaderReaderTests(unittest.TestCase):
    def setUp(self):
        self.script = load_script()

    def test_the_figures_of_a_header_and_the_dense_bytes_are_read(self):
        data, size, expected = synthetic_model()
        metadata, tensors, start = self.script.parse_gguf(data)
        self.assertEqual(self.script.header_figures(metadata, tensors, start, size), expected)

    def test_a_header_that_is_cut_off_asks_for_more(self):
        data, _, _ = synthetic_model()
        for cut in (3, 20, 150, len(data) - 300):
            with self.assertRaises(self.script.NeedMore, msg=f"cut at {cut}"):
                self.script.parse_gguf(data[:cut])

    def test_something_that_is_not_gguf_is_refused(self):
        with self.assertRaises(self.script.Unreadable):
            self.script.parse_gguf(b"NOPE" + b"\0" * 64)

    def test_the_range_doubles_until_the_header_parses(self):
        data, size, expected = synthetic_model()
        self.script.FIRST_RANGE = 128
        hub = hub_for(data, size)
        found = self.script.read_header(hub, "example-org/Example-GGUF", "Example.gguf", size)
        self.assertEqual(found, expected)
        self.assertEqual(hub.asked[0], 128)
        self.assertEqual(hub.asked, sorted(hub.asked))
        self.assertGreater(len(hub.asked), 1)

    def test_a_server_that_ignores_the_range_is_not_read_past_it(self):
        class Response:
            """A 200 answer of a model of a million bytes, which records how much was asked for."""

            headers = {}
            asked = []

            def __enter__(self):
                return self

            def __exit__(self, *exc):
                return False

            def read(self, limit=None):
                self.asked.append(limit)
                return b"\0" * (1_000_000 if limit is None else limit)

        response = Response()
        with mock.patch.object(urllib.request, "urlopen", return_value=response):
            body = self.script.Hub().head("example-org/Example-GGUF", "Example.gguf", 4096)
        self.assertEqual(len(body), 4096)
        self.assertEqual(response.asked, [4096])

    def test_the_next_page_of_a_listing_is_found_in_the_link_header(self):
        link = '<https://example.org/page2>; rel="next", <https://example.org/page1>; rel="prev"'
        self.assertEqual(self.script.next_page(link), "https://example.org/page2")
        self.assertIsNone(self.script.next_page(""))


class ComparisonTests(unittest.TestCase):
    def setUp(self):
        self.script = load_script()
        self.script.FIRST_RANGE = 1 << 20
        self.data, self.size, _ = synthetic_model()

    def problems(self, candidate=None, hub=None):
        candidate = candidate or candidate_for(self.data, self.size)
        return self.script.check_candidate(hub or hub_for(self.data, self.size), candidate)

    def test_a_candidate_that_matches_the_hub_has_no_problem(self):
        self.assertEqual(self.problems(), [])

    def test_every_mismatch_is_reported_with_the_stated_and_the_found_value(self):
        candidate = candidate_for(self.data, self.size)
        candidate["model"]["sha256"] = "cd" * 32
        candidate["model"]["licence"] = "mit"
        candidate["model"]["size_bytes"] = self.size + 1
        candidate["header"]["block_count"] = 3
        del candidate["header"]["key_length"]
        found = {field: (stated, says) for field, stated, says in self.problems(candidate)}
        self.assertEqual(found["model.sha256"], ("cd" * 32, "ab" * 32))
        self.assertEqual(found["model.licence"], ("mit", "apache-2.0"))
        self.assertEqual(found["model.size_bytes"], (self.size + 1, self.size))
        self.assertEqual(found["header.block_count"], (3, 2))
        self.assertEqual(found["header.key_length"], (None, 16))

    def test_a_gated_repository_or_a_missing_file_is_a_problem(self):
        hub = hub_for(self.data, self.size)
        hub.info = {"gated": "auto", "cardData": {"license": "apache-2.0"}}
        self.assertEqual(self.problems(hub=hub), [("gated", False, "auto")])
        hub = hub_for(self.data, self.size)
        hub.entries = []
        self.assertEqual(self.problems(hub=hub), [("model.file", "Example.gguf", None)])

    def test_the_shards_of_a_model_are_summed_and_its_table_is_left_out_of_the_dense_bytes(self):
        shard, shard_size = synthetic_shard()
        candidate = candidate_for(self.data, self.size)
        candidate["extra"] = [{"file": "Example-2.gguf", "size_bytes": shard_size, "sha256": "cd" * 32}]
        candidate["header"].update({"dense_bytes": 128 + 64, "table_bytes": 192})
        hub = hub_for(self.data, self.size)
        hub.entries.append({"path": "Example-2.gguf", "size": shard_size, "lfs": {"oid": "cd" * 32}})
        hub.head = lambda repo, file, count: (shard if file == "Example-2.gguf" else self.data)[:count]
        self.assertEqual(self.problems(candidate, hub), [])
        # The first shard's figures alone are a wrong sum, and the digest of a shard is compared too.
        candidate["header"].update({"dense_bytes": 128, "table_bytes": 0})
        candidate["extra"][0]["sha256"] = "ef" * 32
        found = {field: (stated, says) for field, stated, says in self.problems(candidate, hub)}
        self.assertEqual(found["header.dense_bytes"], (128, 192))
        self.assertEqual(found["header.table_bytes"], (0, 192))
        self.assertEqual(found["extra.sha256"], ("ef" * 32, "cd" * 32))

    def test_a_model_folder_is_checked_by_its_config_its_weights_and_the_hash_of_its_small_files(self):
        config = (b'{"max_position_embeddings": 4096, "num_hidden_layers": 2, "num_attention_heads": 8, '
                  b'"num_key_value_heads": 2, "head_dim": 16}')
        candidate = {
            "id": "example-folder",
            "model": {"repo": "example-org/Example", "file": "model.safetensors", "licence": "apache-2.0",
                      "size_bytes": 300, "sha256": "ab" * 32},
            "extra": [{"file": "config.json", "size_bytes": len(config),
                       "sha256": hashlib.sha256(config).hexdigest()}],
            "header": {"context_length": 4096, "block_count": 2, "head_count": 8, "head_count_kv": 2,
                       "key_length": 16, "value_length": 16, "dense_bytes": 300},
        }
        hub = FakeHub(
            {"gated": False, "cardData": {"license": "apache-2.0"}},
            [{"path": "model.safetensors", "size": 300, "lfs": {"oid": "ab" * 32}},
             {"path": "config.json", "size": len(config)}],
            b"",
        )
        hub.whole = lambda repo, file: config
        self.assertEqual(self.script.check_candidate(hub, candidate), [])
        candidate["extra"][0]["sha256"] = "ef" * 32
        candidate["header"]["block_count"] = 3
        found = {field: (stated, says) for field, stated, says in self.script.check_candidate(hub, candidate)}
        self.assertEqual(found["extra.sha256"], ("ef" * 32, hashlib.sha256(config).hexdigest()))
        self.assertEqual(found["header.block_count"], (3, 2))

    def test_a_picture_reader_is_compared_with_the_hub_like_the_model_and_a_gated_repository_is_refused(self):
        candidate = candidate_for(self.data, self.size)
        reader = {"file": "mmproj-F16.gguf", "size_bytes": 900, "sha256": "cd" * 32}
        candidate["projector"] = dict(reader)
        hub = hub_for(self.data, self.size)
        hub.entries.append({"path": "mmproj-F16.gguf", "size": 900, "lfs": {"oid": "cd" * 32}})
        self.assertEqual(self.problems(candidate, hub), [])
        candidate["projector"].update({"size_bytes": 901, "sha256": "ef" * 32})
        found = {field: (stated, says) for field, stated, says in self.problems(candidate, hub)}
        self.assertEqual(found["projector.size_bytes"], (901, 900))
        self.assertEqual(found["projector.sha256"], ("ef" * 32, "cd" * 32))
        candidate["projector"] = {**reader, "file": "mmproj-BF16.gguf"}
        self.assertEqual(self.problems(candidate, hub), [("projector.file", "mmproj-BF16.gguf", None)])
        # A reader in another repository is listed there, and that repository is not gated either.
        other = {**reader, "repo": "other-org/Other-GGUF"}
        candidate["projector"] = other
        hub.tree = lambda repo: hub.entries if repo == "example-org/Example-GGUF" else [
            {"path": "mmproj-F16.gguf", "size": 900, "lfs": {"oid": "cd" * 32}}
        ]
        hub.json = lambda url: {"gated": False, "cardData": {"license": "apache-2.0"}}
        self.assertEqual(self.problems(candidate, hub), [])
        hub.json = lambda url: (
            {"gated": "auto", "cardData": {"license": "apache-2.0"}} if "other-org" in url
            else {"gated": False, "cardData": {"license": "apache-2.0"}}
        )
        self.assertEqual(self.problems(candidate, hub), [("projector.gated", False, "auto")])

    def test_the_report_names_the_candidate_and_the_exit_code_says_it_failed(self):
        with tempfile.TemporaryDirectory() as directory:
            path = Path(directory) / "candidates.toml"
            path.write_text(
                'schema = 1\n[[candidate]]\nid = "example"\n[candidate.model]\n'
                'repo = "example-org/Example-GGUF"\nfile = "Example.gguf"\nlicence = "mit"\n'
                f'size_bytes = {self.size}\nsha256 = "{"ab" * 32}"\n[candidate.header]\n'
                "context_length = 4096\nblock_count = 2\nhead_count = 8\nhead_count_kv = 2\n"
                "key_length = 16\nvalue_length = 16\nexpert_count = 4\nexpert_used_count = 1\n"
                "full_attention_interval = 2\nssm_conv_kernel = 4\nssm_state_size = 8\n"
                "ssm_group_count = 2\nssm_inner_size = 32\ndense_bytes = 128\n",
                encoding="utf-8",
            )
            out = io.StringIO()
            with contextlib.redirect_stdout(out):
                code = self.script.run(path, hub_for(self.data, self.size))
        self.assertEqual(code, 1)
        self.assertEqual(out.getvalue().strip(), "example: model.licence stated mit, hub/header says apache-2.0")


class ShippedFileMatchesTheScriptTests(unittest.TestCase):
    def test_every_header_key_of_the_file_is_one_the_script_compares(self):
        script = load_script()
        compared = set(script.HEADER_KEYS.values()) | set(script.SUMMED)
        data = tomllib.loads((ROOT / "pairs" / "candidates.toml").read_text(encoding="utf-8"))
        for candidate in data["candidate"]:
            extra = set(candidate["header"]) - compared
            self.assertEqual(extra, set(), f"{candidate['id']}: the script does not check {extra}")


if __name__ == "__main__":
    unittest.main()
