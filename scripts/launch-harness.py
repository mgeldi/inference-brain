#!/usr/bin/env python3
"""Pin the launch command `ib dry-run` builds, before and after a change to the launch code.

    scripts/launch-harness.py snapshot --ib BIN --catalog F --overlay F --cases F --out F
    scripts/launch-harness.py compare A B [--level 1|2]
    scripts/launch-harness.py cases --catalog F --out F

`snapshot` runs `BIN --config CATALOG dry-run [--preset P] [--port N] MODEL [ARGS...]` once per
case of the cases file, with the overlay as the only configuration besides the catalog (every
`INFERENCE_BRAIN_*` variable of the caller is dropped), and writes one entry per case:

    {"id": ..., "env": ["K=V", ...], "program": "<program>", "args": [...]}

The line `ib dry-run` prints is split with `shlex`: the leading `K=V` words are the environment,
the next word is the program, the rest are the arguments. The program path is masked to
`<program>`, as it differs between machines. A Strata or PolyStrata launch carries its whole
Python adapter source as `args[1]` (after `-c`); a source longer than 200 characters is replaced
by `<script:` and the first 16 hex digits of its SHA-256 digest `>`, so editing an adapter
source changes the digest and the snapshot is generated again with that change.

`compare` reads two snapshots and exits 0 when they are equal at the level asked, 1 when they
differ, and 2 when a file cannot be read. Level 1 (the default) is byte-identical: same cases,
same environment and arguments in the same order. Level 2 is the same multiset of environment
words and of argument tokens, in any order. The third level, equal `identity::performance_args`
(so the same speed-history profile id and prompt-cache fingerprint), is asserted in Rust.

`cases` writes the cases of a catalog for a run on a real one: every model with its default
`balanced` preset, plus every llama.cpp model with the presets `fast` and `low-vram` that the
catalog declares.

A cases file is a JSON array of objects: `id` and `model` are required; `preset` (a preset
name), `port` and `extra_args` (the arguments after the model, as a launch request carries
them) are optional. Python 3.11 or newer.
"""
import argparse
import hashlib
import json
import os
import re
import shlex
import subprocess
import sys
import tomllib
from collections import Counter
from pathlib import Path

PROGRAM_MASK = "<program>"
SCRIPT_LENGTH = 200
SCRIPT_DIGEST_HEX = 16
DRY_RUN_DEADLINE_SECONDS = 120
OWN_ENVIRONMENT_PREFIX = "INFERENCE_BRAIN_"
LOCAL_CONFIG_VARIABLE = "INFERENCE_BRAIN_LOCAL_CONFIG"
CONFIG_HOME_VARIABLE = "XDG_CONFIG_HOME"
NO_USER_CATALOG_DIRECTORY = "no-user-config-for-the-harness"
ENVIRONMENT_WORD = re.compile(r"[A-Za-z_][A-Za-z0-9_]*=")
LLAMA_CPP = "llama-cpp"
LLAMA_PRESETS = ("fast", "low-vram")
CASE_KEYS = {"id", "model", "preset", "port", "extra_args"}


def split_command(line):
    """(environment words, program, arguments) of the command line `ib dry-run` printed."""
    words = shlex.split(line)
    program_at = 0
    while program_at < len(words) and ENVIRONMENT_WORD.match(words[program_at]):
        program_at += 1
    if program_at == len(words):
        raise ValueError(f"no program in the command line {line!r}")
    return words[:program_at], words[program_at], words[program_at + 1 :]


def mask_script(args):
    """`args`, with an embedded adapter source (`-c SOURCE`) replaced by its digest."""
    if len(args) >= 2 and args[0] == "-c" and len(args[1]) > SCRIPT_LENGTH:
        digest = hashlib.sha256(args[1].encode("utf-8")).hexdigest()[:SCRIPT_DIGEST_HEX]
        return [args[0], f"<script:{digest}>", *args[2:]]
    return list(args)


def snapshot_entry(case_id, line):
    """The snapshot entry of one case from the line `ib dry-run` printed for it."""
    env, _program, args = split_command(line)
    return {"id": case_id, "env": env, "program": PROGRAM_MASK, "args": mask_script(args)}


def read_cases(path):
    cases = json.loads(Path(path).read_text(encoding="utf-8"))
    if not isinstance(cases, list):
        raise ValueError(f"{path}: the cases file is not a JSON array")
    seen = set()
    for case in cases:
        problem = case_problem(case)
        if problem:
            raise ValueError(f"{path}: {problem}")
        if case["id"] in seen:
            raise ValueError(f"{path}: case id {case['id']!r} is used twice")
        seen.add(case["id"])
    return cases


def case_problem(case):
    if not isinstance(case, dict) or not {"id", "model"} <= case.keys():
        return f"a case needs an id and a model: {case!r}"
    if not set(case) <= CASE_KEYS:
        return f"case {case['id']!r} has unknown keys {sorted(set(case) - CASE_KEYS)}"
    extra = case.get("extra_args", [])
    if not isinstance(extra, list) or not all(isinstance(word, str) for word in extra):
        return f"case {case['id']!r}: extra_args is not a list of strings"
    return None


def dry_run_command(ib, catalog, case):
    command = [str(ib), "--config", str(catalog), "dry-run"]
    if "preset" in case:
        command += ["--preset", case["preset"]]
    if "port" in case:
        command += ["--port", str(case["port"])]
    return command + [case["model"], *case.get("extra_args", [])]


def dry_run_environment(overlay):
    """The caller's environment without any `INFERENCE_BRAIN_*` variable, naming the overlay.

    The user catalog is not part of a snapshot either: its configuration directory is an absolute
    path that does not exist (beside the overlay), and `APPDATA` is dropped."""
    env = {k: v for k, v in os.environ.items() if not k.startswith(OWN_ENVIRONMENT_PREFIX)}
    overlay = Path(overlay).resolve()
    env[LOCAL_CONFIG_VARIABLE] = str(overlay)
    env[CONFIG_HOME_VARIABLE] = str(overlay.parent / NO_USER_CATALOG_DIRECTORY)
    env.pop("APPDATA", None)
    return env


def run_case(ib, catalog, env, case):
    command = dry_run_command(ib, catalog, case)
    try:
        result = subprocess.run(
            command,
            env=env,
            stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
            text=True,
            timeout=DRY_RUN_DEADLINE_SECONDS,
        )
    except subprocess.TimeoutExpired as error:
        raise RuntimeError(f"case {case['id']}: ib dry-run did not finish: {error}") from error
    if result.returncode != 0:
        tail = "\n".join(result.stderr.splitlines()[-5:])
        raise RuntimeError(
            f"case {case['id']}: ib dry-run failed with status {result.returncode}:\n{tail}"
        )
    return snapshot_entry(case["id"], result.stdout)


def write_lines(path, items):
    """A JSON array with one item per line, so that a diff names the case that changed."""
    body = ",\n".join("  " + json.dumps(item, ensure_ascii=False) for item in items)
    Path(path).write_text(f"[\n{body}\n]\n" if items else "[]\n", encoding="utf-8")


def read_snapshot(path):
    entries = json.loads(Path(path).read_text(encoding="utf-8"))
    if not isinstance(entries, list) or not all(isinstance(e, dict) and "id" in e for e in entries):
        raise ValueError(f"{path}: not a snapshot (a JSON array of entries with an id)")
    ids = [entry["id"] for entry in entries]
    if len(set(ids)) != len(ids):
        raise ValueError(f"{path}: a case id appears twice")
    return {entry["id"]: entry for entry in entries}


def entry_difference(old, new, level):
    """A line per difference between two entries of one case at `level`; empty when equal."""
    lines = []
    if old.get("program") != new.get("program"):
        lines.append(f"  program: {old.get('program')!r} -> {new.get('program')!r}")
    for part in ("env", "args"):
        before, after = old.get(part, []), new.get(part, [])
        if before == after or (level == 2 and Counter(before) == Counter(after)):
            continue
        lines += token_difference(part, before, after)
    return lines


def token_difference(part, before, after):
    gone, added = Counter(before) - Counter(after), Counter(after) - Counter(before)
    lines = [f"  {part}: - {token!r}" for token in gone.elements()]
    lines += [f"  {part}: + {token!r}" for token in added.elements()]
    return lines or [f"  {part}: the same tokens in a different order"]


def compare_snapshots(old, new, level):
    """Lines that describe where two snapshots differ at `level`; empty when they do not."""
    lines = []
    for case_id in sorted(old.keys() | new.keys()):
        if case_id not in new:
            lines.append(f"{case_id}: only in the first snapshot")
        elif case_id not in old:
            lines.append(f"{case_id}: only in the second snapshot")
        else:
            difference = entry_difference(old[case_id], new[case_id], level)
            if difference:
                lines += [f"{case_id}: differs", *difference]
    return lines


def run_snapshot(args):
    cases = read_cases(args.cases)
    env = dry_run_environment(args.overlay)
    entries = [run_case(args.ib, args.catalog, env, case) for case in cases]
    write_lines(args.out, entries)
    print(f"wrote {len(entries)} entries to {args.out}")
    return 0


def run_compare(args):
    lines = compare_snapshots(read_snapshot(args.old), read_snapshot(args.new), args.level)
    if not lines:
        print(f"snapshots equal at level {args.level}")
        return 0
    print("\n".join(lines))
    print(f"snapshots differ at level {args.level}")
    return 1


def backend_kind(model):
    """The adapter of a catalog row: its `backend_kind`, else the label rule of the catalog."""
    if "backend_kind" in model:
        return model["backend_kind"]
    return "vllm" if "vllm" in model.get("backend", "").lower() else LLAMA_CPP


def catalog_cases(catalog):
    """Every model with `balanced`, every llama.cpp model also with the presets it declares."""
    presets = catalog.get("presets", {})
    cases = []
    for model in catalog.get("models", []):
        key = model.get("key")
        if not key:
            raise ValueError("a catalog row has no key")
        cases.append({"id": f"{key}:balanced", "model": key, "preset": "balanced"})
        if backend_kind(model) != LLAMA_CPP:
            continue
        for preset in LLAMA_PRESETS:
            if preset in presets:
                cases.append({"id": f"{key}:{preset}", "model": key, "preset": preset})
    return cases


def run_cases(args):
    catalog = tomllib.loads(Path(args.catalog).read_text(encoding="utf-8"))
    cases = catalog_cases(catalog)
    write_lines(args.out, cases)
    print(f"wrote {len(cases)} cases to {args.out}")
    return 0


def build_parser():
    parser = argparse.ArgumentParser(description=(__doc__ or "").split("\n\n")[0])
    commands = parser.add_subparsers(dest="command", required=True)
    snapshot = commands.add_parser("snapshot", help="run every case and write the snapshot")
    snapshot.add_argument("--ib", required=True, metavar="BIN")
    snapshot.add_argument("--catalog", required=True, metavar="F")
    snapshot.add_argument("--overlay", required=True, metavar="F")
    snapshot.add_argument("--cases", required=True, metavar="F")
    snapshot.add_argument("--out", required=True, metavar="F")
    snapshot.set_defaults(run=run_snapshot)
    compare = commands.add_parser("compare", help="exit 1 if two snapshots differ")
    compare.add_argument("old", metavar="A")
    compare.add_argument("new", metavar="B")
    compare.add_argument("--level", type=int, choices=(1, 2), default=1)
    compare.set_defaults(run=run_compare)
    cases = commands.add_parser("cases", help="write the cases of a catalog")
    cases.add_argument("--catalog", required=True, metavar="F")
    cases.add_argument("--out", required=True, metavar="F")
    cases.set_defaults(run=run_cases)
    return parser


def main(argv=None):
    args = build_parser().parse_args(argv)
    try:
        return args.run(args)
    except (OSError, RuntimeError, ValueError, tomllib.TOMLDecodeError) as error:
        print(f"launch-harness: {error}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main())
