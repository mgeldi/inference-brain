#!/usr/bin/env python3
"""Check the figures of pairs/candidates.toml against the Hugging Face hub and the GGUF headers.

    python3 -B scripts/check-pair-candidates.py [--file pairs/candidates.toml]

Needs the network and Python 3.11 (`tomllib`); stdlib only. It is NOT a step of scripts/check.sh,
because the gate runs offline: a curator runs it when a candidate is added or changed, and before a
release. For each candidate it checks

1. the hub's model info: the repository is not gated, and its licence is the one the file states;
2. the hub's file listing: the size and the SHA-256 (the LFS object id) of the file;
3. the GGUF header, read with a ranged request so that no weights are downloaded: the context
   length, the layers, the heads, the head sizes, the sliding window, the latent rank, the experts,
   and `dense_bytes`, the bytes of the tensors that are not routed experts (their names do not
   contain `_exps`) and not a table, and `table_bytes`, the bytes of a per-layer embedding table.
   A model in shards (`model` the first, the others in `[[candidate.extra]]`) is checked file by
   file, and the two byte figures are summed over the shards. A Basalt v2 pack (`.basalt`) has its
   own header: the section directory points at a JSON `meta` section that states the same
   `gguf_kv`, and the check reads its `<arch>.context_length` by two ranged requests;
4. the picture reader of a candidate that states `[candidate.projector]`: its file is in the hub's
   listing of the projector's repository (the model's own unless `repo` names another, which must not
   be gated either), with the stated size and SHA-256.

A model folder (a `.safetensors` model for vLLM or FreeToken, its other files in `extra`) has no GGUF
header: its figures are its `config.json` (`max_position_embeddings`, `num_hidden_layers`, the heads
and `head_dim`), and `dense_bytes` is the sum of its `.safetensors` files. A small file the hub keeps
in git has no LFS SHA-256: it is downloaded (at most 64 MiB) and hashed.

On a mismatch it prints `id: field stated X, hub/header says Y` and exits 1. It never writes the
file: the curator edits it. Exit 2 means the check itself could not run (network, a header that
does not parse).
"""

import argparse
import hashlib
import json
import struct
import sys
import tomllib
import urllib.error
import urllib.parse
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
HUB = "https://huggingface.co"
FIRST_RANGE = 8 * 1024 * 1024
MAX_RANGE = 256 * 1024 * 1024
DEFAULT_ALIGNMENT = 32
TIMEOUT_SECONDS = 60
# The Basalt v2 pack header: magic and version, the section count, then 128-byte section records with
# the name at 0, the offset at 64 and the size at 72. The meta section is bounded by the reader
# (model_file/basalt.rs).
BASALT_HEADER = 64
BASALT_SECTION = 128
BASALT_MAX_SECTIONS = 511
BASALT_ALIGNMENT = 2 * 1024 * 1024
BASALT_MAX_META = 32 * 1024 * 1024

# GGUF value types: name -> (struct format, size) for the fixed-size ones.
FIXED = {0: ("<B", 1), 1: ("<b", 1), 2: ("<H", 2), 3: ("<h", 2), 4: ("<I", 4), 5: ("<i", 4),
         6: ("<f", 4), 7: ("<?", 1), 10: ("<Q", 8), 11: ("<q", 8), 12: ("<d", 8)}
STRING, ARRAY = 8, 9

# The tensor names that make a table (a per-layer embedding table), and the figures that add up
# over the shards of a model.
TABLE_MARK = "per_layer_token_embd"
SUMMED = ("dense_bytes", "table_bytes")
# The most bytes of a folder's small file the check downloads to hash it.
MAX_SMALL_FILE = 64 * 1024 * 1024
# A folder's `config.json` keys, by the header field each one is.
CONFIG_KEYS = {
    "max_position_embeddings": "context_length",
    "num_hidden_layers": "block_count",
    "num_attention_heads": "head_count",
    "num_key_value_heads": "head_count_kv",
    "head_dim": "key_length",
}

# The header keys that carry the figures of a candidate, after `<arch>.`, and the key of the file's
# `[candidate.header]` table each one is compared with.
HEADER_KEYS = {
    "context_length": "context_length",
    "block_count": "block_count",
    "attention.head_count": "head_count",
    "attention.head_count_kv": "head_count_kv",
    "attention.key_length": "key_length",
    "attention.value_length": "value_length",
    "attention.sliding_window": "sliding_window",
    "attention.kv_lora_rank": "kv_lora_rank",
    "full_attention_interval": "full_attention_interval",
    "ssm.conv_kernel": "ssm_conv_kernel",
    "ssm.state_size": "ssm_state_size",
    "ssm.group_count": "ssm_group_count",
    "ssm.inner_size": "ssm_inner_size",
    "expert_count": "expert_count",
    "expert_used_count": "expert_used_count",
}


class NeedMore(Exception):
    """The bytes read so far end inside the header: ask for more."""


class Unreadable(Exception):
    """The bytes are not a GGUF header."""


class Reader:
    def __init__(self, data):
        self.data = data
        self.at = 0

    def take(self, count):
        end = self.at + count
        if end > len(self.data):
            raise NeedMore()
        chunk = self.data[self.at:end]
        self.at = end
        return chunk

    def unpack(self, fmt, size):
        return struct.unpack(fmt, self.take(size))[0]

    def string(self):
        return self.take(self.unpack("<Q", 8)).decode("utf-8", errors="replace")

    def skip(self, count):
        self.take(count)


def read_value(reader, kind):
    if kind in FIXED:
        fmt, size = FIXED[kind]
        return reader.unpack(fmt, size)
    if kind == STRING:
        return reader.string()
    if kind == ARRAY:
        item = reader.unpack("<I", 4)
        count = reader.unpack("<Q", 8)
        if item in FIXED:
            fmt, size = FIXED[item]
            raw = reader.take(size * count)
            return list(struct.unpack(f"<{count}{fmt[1]}", raw)) if count <= 4096 else []
        values = [read_value(reader, item) for _ in range(count)]
        return values if count <= 4096 else []
    raise Unreadable(f"unknown value type {kind}")


def parse_gguf(data):
    """(metadata, tensors, data_start) of a GGUF header in `data`; NeedMore when it is cut off.

    `tensors` is a list of (name, offset) in file order; sizes come from the offsets.
    """
    reader = Reader(data)
    if reader.take(4) != b"GGUF":
        raise Unreadable("not a GGUF file")
    version = reader.unpack("<I", 4)
    if version < 2:
        raise Unreadable(f"GGUF version {version} is not read")
    tensor_count = reader.unpack("<Q", 8)
    kv_count = reader.unpack("<Q", 8)
    metadata = {}
    for _ in range(kv_count):
        key = reader.string()
        kind = reader.unpack("<I", 4)
        metadata[key] = read_value(reader, kind)
    tensors = []
    for _ in range(tensor_count):
        name = reader.string()
        dims = reader.unpack("<I", 4)
        reader.skip(8 * dims)
        reader.skip(4)  # the tensor type
        tensors.append((name, reader.unpack("<Q", 8)))
    alignment = int(metadata.get("general.alignment", DEFAULT_ALIGNMENT)) or DEFAULT_ALIGNMENT
    data_start = -(-reader.at // alignment) * alignment
    return metadata, tensors, data_start


def tensor_bytes(tensors, data_end):
    """[(name, bytes)]: a tensor runs to the next offset, the last one to `data_end`."""
    ordered = sorted(tensors, key=lambda tensor: tensor[1])
    ends = [offset for _, offset in ordered[1:]] + [data_end]
    return [(name, end - offset) for (name, offset), end in zip(ordered, ends)]


def header_figures(metadata, tensors, data_start, size_bytes):
    """The figures of a candidate's `[candidate.header]` that the header states."""
    arch = metadata.get("general.architecture", "")
    interval = metadata.get(f"{arch}.full_attention_interval")
    figures = {}
    for key, name in HEADER_KEYS.items():
        # The SSM figures size the recurrent state of a hybrid model beside the interval that says
        # which layers hold it; a model without one keeps no state this product sizes.
        if key.startswith("ssm.") and interval is None:
            continue
        value = metadata.get(f"{arch}.{key}")
        if value is not None:
            figures[name] = value
    sizes = tensor_bytes(tensors, size_bytes - data_start)
    tables = sum(size for name, size in sizes if TABLE_MARK in name)
    figures["dense_bytes"] = sum(size for name, size in sizes if "_exps" not in name) - tables
    if tables:
        figures["table_bytes"] = tables
    return figures


class Hub:
    """The few requests the check makes. A test puts its own in this place."""

    def get(self, url, headers=None, limit=None):
        """(body, headers). With a `limit`, at most that many bytes are read, whatever the server
        sends: a mirror that ignores `Range` and answers 200 must not stream a whole model."""
        request = urllib.request.Request(url, headers=headers or {})
        with urllib.request.urlopen(request, timeout=TIMEOUT_SECONDS) as response:
            return response.read(limit), dict(response.headers)

    def json(self, url):
        body, _ = self.get(url)
        return json.loads(body)

    def tree(self, repo):
        """Every file entry of the repository's main branch, following the listing's pages."""
        entries, url = [], f"{HUB}/api/models/{repo}/tree/main?recursive=true"
        while url:
            body, headers = self.get(url)
            entries.extend(json.loads(body))
            url = next_page(headers.get("Link", ""))
        return entries

    def head(self, repo, file, count):
        url = f"{HUB}/{repo}/resolve/main/{urllib.parse.quote(file)}"
        body, _ = self.get(url, {"Range": f"bytes=0-{count - 1}"}, limit=count)
        return body

    def range(self, repo, file, start, end):
        """The bytes `start` to `end` inclusive of a file, read past no further than that."""
        url = f"{HUB}/{repo}/resolve/main/{urllib.parse.quote(file)}"
        count = end - start + 1
        body, _ = self.get(url, {"Range": f"bytes={start}-{end}"}, limit=count)
        return body

    def whole(self, repo, file):
        """A small file of a folder, whole (at most MAX_SMALL_FILE bytes)."""
        url = f"{HUB}/{repo}/resolve/main/{urllib.parse.quote(file)}"
        body, _ = self.get(url, limit=MAX_SMALL_FILE)
        return body


def next_page(link):
    """The URL of rel="next" in a Link header, or None."""
    for part in link.split(","):
        pieces = part.split(";")
        if len(pieces) > 1 and 'rel="next"' in pieces[1]:
            return pieces[0].strip().strip("<>")
    return None


def read_header(hub, repo, file, size_bytes):
    """The parsed header, asking for twice as many bytes each time it is cut off."""
    count = FIRST_RANGE
    while True:
        data = hub.head(repo, file, count)
        try:
            return header_figures(*parse_gguf(data), size_bytes)
        except NeedMore:
            if count >= MAX_RANGE or len(data) < count:
                raise Unreadable(f"the header of {file} is longer than {MAX_RANGE} bytes")
            count *= 2


def read_basalt_meta(hub, repo, file, size_bytes):
    """The native context length from the `meta` section of a Basalt v2 pack.

    The pack's `[candidate.header]` states only its native length; the product does not size a
    launch from a pack's head shapes. Two ranged requests read the section directory and the JSON
    meta; no tensor section is touched."""
    header = hub.range(repo, file, 0, BASALT_HEADER - 1)
    if len(header) < BASALT_HEADER or header[:8] != b"BASALTMF":
        raise Unreadable(f"{file} is not a Basalt pack")
    version = struct.unpack_from("<I", header, 8)[0]
    if version != 2:
        raise Unreadable(f"{file} is Basalt pack version {version}, not 2")
    count = struct.unpack_from("<I", header, 12)[0]
    if count > BASALT_MAX_SECTIONS or size_bytes < 65_536:
        raise Unreadable(f"{file} has no readable section directory")
    end = BASALT_HEADER + count * BASALT_SECTION - 1
    directory = hub.range(repo, file, BASALT_HEADER, end)
    if len(directory) < count * BASALT_SECTION:
        raise Unreadable(f"{file} ends inside its section directory")
    for index in range(count):
        section = directory[index * BASALT_SECTION:(index + 1) * BASALT_SECTION]
        if section[:5] != b"meta\0":
            continue
        offset, length = struct.unpack_from("<QQ", section, 64)
        valid = (
            offset >= 65_536
            and offset % BASALT_ALIGNMENT == 0
            and length <= BASALT_MAX_META
            and offset + length <= size_bytes
        )
        if not valid or length < 2:
            raise Unreadable(f"{file} has an invalid meta section")
        body = hub.range(repo, file, offset, offset + length - 1)
        try:
            meta = json.loads(body)
        except ValueError as error:
            raise Unreadable(f"{file} has no JSON meta section: {error}") from error
        kv = meta.get("gguf_kv") or {}
        arch = kv.get("general.architecture", "")
        context = kv.get(f"{arch}.context_length")
        if context is None:
            raise Unreadable(f"{file} states no context length in its meta section")
        return {"context_length": context}
    raise Unreadable(f"{file} has no meta section")


def figures_of(hub, repo, file, size):
    """The header figures one file of a model states: a GGUF's header, a Basalt pack's meta, a
    folder's `config.json`, a folder's `.safetensors` weights as dense bytes, and nothing for its
    other files."""
    if file.endswith(".gguf"):
        return read_header(hub, repo, file, size)
    if file.endswith(".basalt"):
        return read_basalt_meta(hub, repo, file, size)
    if file.endswith(".safetensors"):
        return {"dense_bytes": size}
    if file.rsplit("/", 1)[-1] != "config.json":
        return {}
    config = json.loads(hub.whole(repo, file))
    figures = {name: config[key] for key, name in CONFIG_KEYS.items() if key in config}
    if "key_length" in figures:
        figures["value_length"] = figures["key_length"]
    return figures


def check_candidate(hub, candidate):
    """[(field, stated, found)] for one candidate: every mismatch, in the order of the file."""
    model, header = candidate["model"], candidate.get("header", {})
    problems = []
    info = hub.json(f"{HUB}/api/models/{model['repo']}")
    if info.get("gated"):
        problems.append(("gated", False, info.get("gated")))
    licence = (info.get("cardData") or {}).get("license")
    if licence != model["licence"]:
        problems.append(("model.licence", model["licence"], licence))
    tree = hub.tree(model["repo"])
    # Strata v0.2.27 qwen4_fit.MAX_CONTEXT_STRATA is the native host limit.
    found = {"context_length": 524288} if model["file"].endswith(".strata") else {}
    for prefix, part in [("model", model)] + [("extra", e) for e in candidate.get("extra", [])]:
        entry = next((e for e in tree if e.get("path") == part["file"]), None)
        if entry is None:
            return problems + [(f"{prefix}.file", part["file"], None)]
        if entry.get("size") != part.get("size_bytes"):
            problems.append((f"{prefix}.size_bytes", part.get("size_bytes"), entry.get("size")))
        digest = (entry.get("lfs") or {}).get("oid")
        if digest is None and not part["file"].endswith(".gguf"):
            digest = hashlib.sha256(hub.whole(model["repo"], part["file"])).hexdigest()
        if digest != part.get("sha256"):
            problems.append((f"{prefix}.sha256", part.get("sha256"), digest))
        if model["file"].endswith(".strata"):
            continue  # Companion PLE tables are not the native pack's model header.
        shard = figures_of(hub, model["repo"], part["file"], entry.get("size") or 0)
        for field, value in shard.items():
            found[field] = found.get(field, 0) + value if field in SUMMED else found.get(field, value)
    for field, value in found.items():
        if header.get(field) != value:
            problems.append((f"header.{field}", header.get(field), value))
    for field in sorted(header.keys() - found.keys()):
        problems.append((f"header.{field}", header[field], None))
    if "projector" in candidate:
        problems += check_projector(hub, model, candidate["projector"], tree)
    return problems


def check_projector(hub, model, projector, model_tree):
    """[(field, stated, found)] for a candidate's picture reader: its repository (the model's own,
    whose listing is `model_tree`, unless the projector names another) is not gated, and its file is
    there with the stated size and SHA-256."""
    repo = projector.get("repo", model["repo"])
    problems, tree = [], model_tree
    if repo != model["repo"]:
        info = hub.json(f"{HUB}/api/models/{repo}")
        if info.get("gated"):
            problems.append(("projector.gated", False, info.get("gated")))
        tree = hub.tree(repo)
    entry = next((e for e in tree if e.get("path") == projector["file"]), None)
    if entry is None:
        return problems + [("projector.file", projector["file"], None)]
    if entry.get("size") != projector.get("size_bytes"):
        problems.append(("projector.size_bytes", projector.get("size_bytes"), entry.get("size")))
    digest = (entry.get("lfs") or {}).get("oid")
    if digest != projector.get("sha256"):
        problems.append(("projector.sha256", projector.get("sha256"), digest))
    return problems


def run(path, hub):
    candidates = tomllib.loads(Path(path).read_text(encoding="utf-8")).get("candidate", [])
    failed = False
    for candidate in candidates:
        problems = check_candidate(hub, candidate)
        for field, stated, found in problems:
            print(f"{candidate['id']}: {field} stated {stated}, hub/header says {found}")
        failed = failed or bool(problems)
        if not problems:
            print(f"{candidate['id']}: ok")
    return 1 if failed else 0


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument("--file", default=str(ROOT / "pairs" / "candidates.toml"))
    arguments = parser.parse_args(argv)
    try:
        return run(arguments.file, Hub())
    except (urllib.error.URLError, OSError, Unreadable) as error:
        print(f"check-pair-candidates: could not check: {error}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main())
