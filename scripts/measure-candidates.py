#!/usr/bin/env python3
"""Measure the shipped candidates on this machine's card and write the files of pairs/measured/.

    python3 -B scripts/measure-candidates.py --llama-dir DIR --models-dir DIR --hardware TEXT
        [--out pairs/measured] [--only ID ...] [--dry-run]

Needs a card, a llama.cpp build that holds `llama-bench`, the network (the first run downloads the
weights) and Python 3.11 (`tomllib`); standard library only. It is NOT a step of scripts/check.sh:
the gate runs offline, without a GPU. For every candidate of `pairs/candidates.toml` whose file fits
this card it

1. makes sure the GGUF sits in `--models-dir` with the SHA-256 the candidate states: a missing file
   is downloaded from huggingface.co over HTTPS (no token), and a file that verifies as no match is
   deleted, with the run stopping on it;
2. runs `llama-bench -ngl 99 -fa on -p 512 -n 128 -r 3 -o jsonl` in the build directory with
   `LD_LIBRARY_PATH` set to it, because the release archives ship their libraries beside the
   programs, and takes the mean `avg_ts` of the rows that generated 128 tokens;
3. writes one tuning recipe `<id>-<card>-llama-<build>-<flavour>.toml` into `--out` with that rate
   and the provenance of this PC, in the exact shape of the files already in `pairs/measured/`.

`--hardware` is what a person would write about their machine ("one 24 GB GPU (GeForce RTX 4090),
…"): never a host name, never a path. A contribution is the generated files plus those words. An
existing file is never overwritten. Exit 0: every candidate measured. Exit 1: a candidate failed.
Exit 2: the run stopped (a build without a card backend, a digest that does not match, arguments
that name a machine).
"""

import argparse
import hashlib
import json
import os
import re
import subprocess
import sys
import tomllib
import urllib.parse
import urllib.request
from dataclasses import dataclass
from datetime import datetime, timezone
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
HUB = "https://huggingface.co"
CANDIDATES = ROOT / "pairs" / "candidates.toml"
OUT_DEFAULT = ROOT / "pairs" / "measured"
MEMINFO = Path("/proc/meminfo")
BACKEND = "llama-cpp"

# The method, in the words the shipped files use, and the flags it is run with.
BENCH_FLAGS = ["-ngl", "99", "-fa", "on", "-p", "512", "-n", "128", "-r", "3", "-o", "jsonl"]
N_GEN = 128
CONTEXT, PARALLEL, BATCH, THREADS = 4096, 1, 512, 8
METHOD = (
    "llama-bench -ngl 99 -fa on -p 512 -n 128 -r 3: the mean of three runs of 128 generated "
    "tokens on an empty context."
)
HEADER = "# Measured, not a guarantee: one machine, one day, the method below."

GPU_QUERY = ["--query-gpu", "name,memory.total", "--format", "csv,noheader,nounits"]
GPU_TIMEOUT, VERSION_TIMEOUT, DOWNLOAD_TIMEOUT = 30, 30, 60
CHUNK = 1024 * 1024
# The room left on the card: a candidate whose file is at or over the card minus this is left out.
HEADROOM_MIB = 1536
MIB = 1024 * 1024

REPO = re.compile(r"[A-Za-z0-9._-]+/[A-Za-z0-9._-]+\Z")
BARE = re.compile(r"[A-Za-z0-9._-]+\Z")
CUDA_VERSION = re.compile(r"cuda[-_ ]?(\d+\.\d+)", re.I)
ARCHIVE = re.compile(r"-bin-(.+)\Z")
# The shapes a private place takes: the format of a tuning recipe refuses them, so the script does.
PRIVATE = ("@", "://", "www.", ".local", ".internal", ".corp", ".lan", "localhost")
PATHS = ("/home/", "/mnt/", "/media/", "/opt/", "/root/", "/srv/", "/tmp/", "/var/", "/users/",
         "/private/")
DRIVE = re.compile(r"[a-z]:[\\/]")


class Refused(Exception):
    """A reason to stop, said in one line that names the candidate or the argument at fault."""


@dataclass(frozen=True)
class Rig:
    """The PC the measurement is taken on: its card, its cards, its system memory."""

    name: str
    slug: str
    vram_mib: int
    gpu_count: int
    ram_mib: int
    card_gb: int


@dataclass(frozen=True)
class Engine:
    """The llama.cpp build that ran: its build number, its flavour, its archive variant."""

    build: str
    flavour: str
    variant: str


def bench_rate(text, n_gen=N_GEN):
    """The mean of `avg_ts` over the `llama-bench` rows that generated `n_gen` tokens.

    With `-r 3` the rows are the runs; one row is its own mean. The row that generated nothing
    (the prefill row) carries no decode rate and is not read, and a line that is not a row — a
    progress line of the program — is passed over.
    """
    rates = []
    for line in text.splitlines():
        line = line.strip()
        if not line.startswith("{"):
            continue
        try:
            row = json.loads(line)
        except json.JSONDecodeError as error:
            raise Refused(f"llama-bench answered a row that does not parse: {line[:60]}") from error
        if row.get("n_gen") != n_gen:
            continue
        rate = row.get("avg_ts")
        if not isinstance(rate, (int, float)) or rate <= 0:
            raise Refused(f"the row that generated {n_gen} tokens states no decode rate")
        rates.append(rate)
    if not rates:
        raise Refused(f"llama-bench answered no row that generated {n_gen} tokens")
    return sum(rates) / len(rates)


def rate_text(rate):
    """The rate as the shipped files write it: one decimal."""
    return f"{float(rate):.1f}"


def build_of(text):
    """The build of a `llama-server --version` output, as the engine names it (`b11960`)."""
    match = re.search(r"\bbuild (\d+)\b", text) or re.search(r"\bb(\d+)\b", text)
    if match is None:
        raise Refused("the version text states no build")
    return f"b{match.group(1)}"


def gpu_of(text):
    """(name, MiB, card count) from `nvidia-smi --query-gpu=name,memory.total` output."""
    cards = []
    for line in text.splitlines():
        if not line.strip():
            continue
        name, _, memory = line.partition(",")
        try:
            cards.append((name.strip(), int(memory.strip())))
        except ValueError as error:
            raise Refused(f"the nvidia-smi line {line.strip()!r} states no memory") from error
    if not cards:
        raise Refused("nvidia-smi named no card")
    name, vram_mib = cards[0]
    return name, vram_mib, len(cards)


def ram_mib_of(text):
    """The system memory in MiB, from the `MemTotal` line of `/proc/meminfo`."""
    for line in text.splitlines():
        if line.startswith("MemTotal:"):
            try:
                return int(line.split()[1]) // 1024
            except (IndexError, ValueError) as error:
                raise Refused("the MemTotal line states no size") from error
    raise Refused("the memory text states no MemTotal")


def card_slug(name):
    """The card's name as a file-name word: lower case, no `nvidia geforce`, no spaces."""
    words = re.sub(r"(?i)nvidia geforce\b", " ", name).strip().lower()
    return re.sub(r"\s+", "", words)


def card_gb_of(vram_mib):
    """The card as the words a person writes size it: 32607 MiB is a 32 GB card."""
    return int(vram_mib / 1024 + 0.5)


def rig(gpu_text, meminfo_text):
    """The PC, from the two texts read without root: the `nvidia-smi` answer and the meminfo."""
    name, vram_mib, gpu_count = gpu_of(gpu_text)
    ram_mib = ram_mib_of(meminfo_text)
    return Rig(name, card_slug(name), vram_mib, gpu_count, ram_mib, card_gb_of(vram_mib))


def flavour_of(names, dir_name):
    """The flavour of a build directory: what card backend its libraries hold, and which version.

    `names` is the file names of the directory, `dir_name` its own name: the CUDA version of an
    archive's directory names itself (`llama-b11960-bin-ubuntu-cuda-13.4-x64`).
    """
    if "libggml-cuda.so" in names:
        version = CUDA_VERSION.search(dir_name)
        return f"cuda-{version.group(1)}" if version else "cuda"
    if "libggml-vulkan.so" in names:
        return "vulkan"
    return "cpu"


def require_card_flavour(flavour):
    """The flavour, when it is a card's: a cpu build measures nothing of what the files state."""
    if flavour == "cpu":
        raise Refused("this llama.cpp build has no card backend (cpu): the shipped files are "
                      "card figures")
    return flavour


def archive_variant(dir_name):
    """The archive variant a build directory's name carries, as the shipped files name it."""
    match = ARCHIVE.search(dir_name)
    return match.group(1) if match else ""


def backend_revision(build, variant):
    """The engine as the provenance names it: `llama.cpp b11960 ubuntu-cuda-13.4-x64`."""
    return f"llama.cpp {build} {variant}".strip()


def model_words(label):
    """The label in the words the shipped files use: a hyphen inside a size is read as a space."""
    return " ".join(word.replace("-", " ") if word[:1].isdigit() else word for word in label.split())


def flavour_word(flavour):
    """The flavour as a file-name word: the shipped files write `cuda13.4` for `cuda-13.4`."""
    return re.sub(r"-(?=\d)", "", flavour)


def recipe_file(candidate_id, slug, build, flavour):
    """The file name of one measurement: candidate, card, engine, build, flavour."""
    return f"{candidate_id}-{slug}-llama-{build}-{flavour_word(flavour)}.toml"


def recipe_id(candidate_id, slug, build):
    """The id of one measurement, in the words of its status."""
    return f"measured-{candidate_id}-{slug}-{build}"


def fits_card(size_bytes, vram_mib):
    """Whether a file sits on the card with the 1.5 GiB of room the run needs."""
    return int(size_bytes) < (int(vram_mib) - HEADROOM_MIB) * MIB


def choose(candidates, only, vram_mib):
    """The candidates to measure: the names asked for, else the llama.cpp ones that fit the card."""
    by_id = {candidate["id"]: candidate for candidate in candidates}
    if only:
        missing = [name for name in only if name not in by_id]
        if missing:
            raise Refused(f"pairs/candidates.toml lists no candidate {' and no '.join(missing)}")
        return [by_id[name] for name in only]
    return [
        candidate
        for candidate in candidates
        if candidate.get("backend") == BACKEND and fits_card(candidate["model"]["size_bytes"], vram_mib)
    ]


def download_url(candidate):
    """The HTTPS address of a candidate's file, from its repository and its bare name."""
    model = candidate["model"]
    ident = candidate["id"]
    if not REPO.match(model["repo"]):
        raise Refused(f"{ident}: the repository {model['repo']!r} is not `owner/name`")
    if not BARE.match(model["file"]):
        raise Refused(f"{ident}: the file {model['file']!r} is not a bare name")
    return f"{HUB}/{model['repo']}/resolve/main/{urllib.parse.quote(model['file'])}"


def check_hardware(text):
    """The hardware words, when they are words about a machine and not one machine's name."""
    lowered = str(text).lower()
    if not lowered.strip():
        raise Refused("--hardware states nothing")
    if len(lowered) > 240:
        raise Refused("--hardware is longer than 240 characters")
    for needle in PRIVATE + PATHS:
        if needle in lowered:
            raise Refused(f"--hardware names a place ({needle}): write the machine in words")
    if DRIVE.search(lowered) or "/" in lowered or "\\" in lowered or lowered[0] in ("~", "."):
        raise Refused("--hardware names a path: write the machine in words")
    return text


def digest_of(path):
    """The SHA-256 of a file, read in blocks: a weights file is never held in memory."""
    done = hashlib.sha256()
    with Path(path).open("rb") as handle:
        for block in iter(lambda: handle.read(CHUNK), b""):
            done.update(block)
    return done.hexdigest()


def today():
    """The day of the measurement, in UTC, as the provenance writes it."""
    return datetime.now(timezone.utc).date().isoformat()


def recipe_text(candidate, machine, engine, rate, hardware, measured_on):
    """The tuning recipe of one candidate on this PC, in the exact shape of the shipped files."""
    model, ident = candidate["model"], candidate["id"]
    words = model_words(candidate["label"])
    card = machine.card_gb
    quant, size = model["quant"], int(model["size_bytes"])
    return "\n".join(
        [
            HEADER,
            f'id = "{recipe_id(ident, machine.slug, engine.build)}"',
            f'label = "{words} on a {card} GB card"',
            f'summary = "Measured: {words} {quant} with every layer on one {card} GB card."',
            f'summary_de = "Gemessen: {words} {quant} mit allen Schichten auf einer {card}-GB-Karte."',
            'status = "measured"',
            "",
            "[model]",
            f'repo = "{model["repo"]}"',
            f'file = "{model["file"]}"',
            f'quant = "{quant}"',
            f"size_bytes = {size}",
            "",
            "[engine]",
            f'backend = "{BACKEND}"',
            f'build = "{engine.build}"',
            f'flavour = "{engine.flavour}"',
            "",
            "[knobs]",
            f"context = {CONTEXT}",
            'gpu_layers = "all"',
            f"parallel = {PARALLEL}",
            f"batch = {BATCH}",
            f"threads = {THREADS}",
            "",
            "[throughput]",
            f"decode_tokens_per_second = {rate_text(rate)}",
            "",
            "[provenance]",
            f'measured_on = "{measured_on}"',
            f'hardware = "{hardware}"',
            f"vram_mib = {machine.vram_mib}",
            f"gpu_count = {machine.gpu_count}",
            f"ram_mib = {machine.ram_mib}",
            f'backend_revision = "{backend_revision(engine.build, engine.variant)}"',
            f'method = "{METHOD}"',
        ]
    ) + "\n"


class Commands:
    """The processes the script starts, in the build directory. A test puts its own in this place."""

    def output(self, argv, cwd=None, env=None, timeout=None):
        """The standard output of one run; a program that fails is a reason to stop, with its words."""
        done = subprocess.run(
            argv, cwd=cwd, env=env, capture_output=True, text=True, timeout=timeout
        )
        if done.returncode != 0:
            said = (done.stderr or done.stdout).strip().splitlines()
            raise Refused(f"{Path(argv[0]).name} exited {done.returncode}: {said[-1] if said else ''}")
        return done.stdout

    def said(self, argv, cwd=None, env=None, timeout=None):
        """Everything one run printed, standard output and standard error: `llama-server --version`
        prints its version on standard error."""
        done = subprocess.run(
            argv, cwd=cwd, env=env, capture_output=True, text=True, timeout=timeout
        )
        if done.returncode != 0:
            said = (done.stderr or done.stdout).strip().splitlines()
            raise Refused(f"{Path(argv[0]).name} exited {done.returncode}: {said[-1] if said else ''}")
        return done.stdout + done.stderr


class Files:
    """The downloads, over HTTPS and with no token. A test puts its own in this place."""

    def download(self, url, target):
        """The bytes of `url` into `target`, written beside it first so a half file is never read."""
        target = Path(target)
        target.parent.mkdir(parents=True, exist_ok=True)
        staging = target.with_name(target.name + ".part")
        with urllib.request.urlopen(url, timeout=DOWNLOAD_TIMEOUT) as answer:
            with staging.open("wb") as handle:
                for block in iter(lambda: answer.read(CHUNK), b""):
                    handle.write(block)
        staging.replace(target)

    def remove(self, path):
        Path(path).unlink(missing_ok=True)


def load_candidates(path):
    """The candidates of one file, in the file's order."""
    return tomllib.loads(Path(path).read_text(encoding="utf-8")).get("candidate", [])


def programs(llama_dir):
    """The two programs the run needs of a build directory, checked before anything starts."""
    missing = [name for name in ("llama-bench", "llama-server") if not (llama_dir / name).exists()]
    if missing:
        raise Refused(f"{llama_dir} holds no {' and no '.join(missing)}: point --llama-dir at a "
                      "llama.cpp build directory (the release archives ship both)")


def read_engine(commands, llama_dir):
    """The build, its flavour and its archive variant, read from the directory and its programs."""
    programs(llama_dir)
    text = commands.said([str(llama_dir / "llama-server"), "--version"], timeout=VERSION_TIMEOUT)
    names = sorted(path.name for path in llama_dir.iterdir())
    flavour = require_card_flavour(flavour_of(names, llama_dir.name))
    return Engine(build_of(text), flavour, archive_variant(llama_dir.name))


def read_rig(commands, meminfo):
    """The PC: its card from `nvidia-smi`, its system memory from `/proc/meminfo`, no root needed."""
    answer = commands.output(["nvidia-smi"] + GPU_QUERY, timeout=GPU_TIMEOUT)
    return rig(answer, Path(meminfo).read_text(encoding="utf-8"))


def ensure_model(files, models_dir, candidate):
    """The path of a candidate's file in the cache, downloaded and verified when it is not there."""
    target = Path(models_dir) / candidate["model"]["file"]
    want = candidate["model"]["sha256"]
    if target.exists() and digest_of(target) == want:
        return target
    files.download(download_url(candidate), target)
    found = digest_of(target)
    if found != want:
        files.remove(target)
        raise Refused(f"{candidate['id']}: the file's SHA-256 is {found}, the candidate states "
                      f"{want}: the file is deleted and the run stops")
    return target


def measure(commands, llama_dir, model_path):
    """The decode rate of one file: the method's run, in the build directory, with its libraries."""
    argv = [str(llama_dir / "llama-bench"), "-m", str(model_path)] + BENCH_FLAGS
    env = {**os.environ, "LD_LIBRARY_PATH": str(llama_dir)}
    return bench_rate(commands.output(argv, cwd=str(llama_dir), env=env))


def plan_rows(machine, engine, listed, chosen, out, only=()):
    """What the run does, in words: the PC, the engine, and every candidate with its outcome."""
    wanted = {candidate["id"] for candidate in chosen}
    cards = "cards" if machine.gpu_count > 1 else "card"
    variant = f" {engine.variant}" if engine.variant else ""
    lines = [
        f"engine: llama.cpp {engine.build} {engine.flavour}{variant}",
        f"card: {machine.name} ({machine.vram_mib} MiB, {machine.gpu_count} {cards}), "
        f"the files are named for {machine.slug}",
        f"system memory: {machine.ram_mib} MiB",
        f"the card's room: a file at or over {machine.vram_mib - HEADROOM_MIB} MiB is left out",
    ]
    for candidate in listed:
        ident, size = candidate["id"], int(candidate["model"]["size_bytes"])
        if ident in wanted:
            name = recipe_file(ident, machine.slug, engine.build, engine.flavour)
            lines.append(f"  {ident}: {size} bytes -> {Path(out) / name}")
        elif only:
            lines.append(f"  {ident}: not asked for")
        elif candidate.get("backend") != BACKEND:
            lines.append(f"  {ident}: a {candidate.get('backend')} candidate, not measured")
        else:
            lines.append(f"  {ident}: {size} bytes, over the card's room: left out")
    return lines


def run(arguments, commands, files, meminfo, candidates):
    """The whole run: the facts, the choice, then every candidate in turn. The exit code."""
    hardware = check_hardware(arguments.hardware)
    llama_dir = Path(arguments.llama_dir)
    models_dir = Path(arguments.models_dir)
    out = Path(arguments.out)
    engine = read_engine(commands, llama_dir)
    machine = read_rig(commands, meminfo)
    listed = load_candidates(candidates)
    chosen = choose(listed, arguments.only, machine.vram_mib)
    targets = {
        candidate["id"]: out / recipe_file(
            candidate["id"], machine.slug, engine.build, engine.flavour
        )
        for candidate in chosen
    }
    there = [str(path) for path in targets.values() if path.exists()]
    if there:
        raise Refused("; ".join(f"{path} exists and is never overwritten" for path in there))
    print("\n".join(plan_rows(machine, engine, listed, chosen, out, arguments.only)))
    if arguments.dry_run:
        print("dry run: nothing downloaded, nothing measured, nothing written")
        return 0
    out.mkdir(parents=True, exist_ok=True)
    models_dir.mkdir(parents=True, exist_ok=True)
    failed = []
    for candidate in chosen:
        ident = candidate["id"]
        try:
            model_path = ensure_model(files, models_dir, candidate)
            rate = measure(commands, llama_dir, model_path)
        except (Refused, OSError) as error:
            print(f"measure-candidates: {ident}: {error}", file=sys.stderr)
            failed.append(ident)
            continue
        text = recipe_text(candidate, machine, engine, rate, hardware, today())
        target = targets[ident]
        if target.exists():
            print(f"measure-candidates: {ident}: {target} exists and is not overwritten",
                  file=sys.stderr)
            failed.append(ident)
            continue
        target.write_text(text, encoding="utf-8")
        print(f"wrote {target} ({rate_text(rate)} tokens a second)")
    return 1 if failed else 0


def main(argv=None, commands=None, files=None, meminfo=MEMINFO, candidates=CANDIDATES):
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--llama-dir", required=True,
                        help="a llama.cpp build directory holding llama-bench and llama-server")
    parser.add_argument("--models-dir", required=True, help="the download cache for the model files")
    parser.add_argument("--out", default=str(OUT_DEFAULT), help="where the files go (pairs/measured)")
    parser.add_argument("--only", nargs="+", default=[], metavar="ID",
                        help="measure only these candidates")
    parser.add_argument("--hardware", required=True,
                        help="the machine in words, as the provenance states it (never a host, a path)")
    parser.add_argument("--dry-run", action="store_true",
                        help="print the plan: download and run nothing")
    arguments = parser.parse_args(argv)
    try:
        return run(arguments, commands or Commands(), files or Files(), Path(meminfo),
                   Path(candidates))
    except (Refused, OSError, urllib.error.URLError) as error:
        print(f"measure-candidates: {error}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main())
