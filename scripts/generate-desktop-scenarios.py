#!/usr/bin/env python3
"""Write the desktop app's fixture scenarios to desktop/ui/src/api/scenarios/.

    python3 scripts/generate-desktop-scenarios.py            # write the files
    python3 scripts/generate-desktop-scenarios.py --check    # fail when a file differs from what this writes

One JSON file per scenario, named for the state of the window it shows. A scenario is everything the
front end's `IbApi` returns without a daemon: the `GET /dashboard` document, `GET /gateway`,
`GET /telemetry/history`, the product snapshot, and the connection state. The dashboards start from
the synthetic payloads in tests/fixtures/tui/ (themselves generated and checked against the daemon's
shapes), so a scenario carries the same keys a daemon serves. What this script adds is the model
catalog (eight rows that cover the states a model card shows, 150 for `many-models`, and seventeen for
`archived` — the model card archive: archived cards, two cards of one file, and cards whose file is
missing), the product snapshot, and the per-scenario changes.

The data is invented: model names, repositories, paths, sizes and rates are artificial, and the clock
is the TUI fixtures' (2030-01-01 12:00 UTC). The fixture API moves every epoch-millisecond field so
that the document's `sampled_at_ms` is the moment of the call. `src/api/__tests__/contract.test.ts`
parses every file with the front end's schemas, and `desktop::fixture_contract_tests` reads them
into the daemon's own types. The script reads no clock, random source, live daemon or hardware.

Every model row carries the `fit` the daemon judges for it (T-09G, T-09G3): the engine's own rule
applied to the row's figures (`fit_of`). A rule reads the row's resolved plan, which `/models` does
not serve, so the fixture states its flags beside the row and writes them out nowhere.
"""
import argparse
import copy
import hashlib
import json
import math
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TUI = ROOT / "tests/fixtures/tui"
OUT = ROOT / "desktop/ui/src/api/scenarios"

GPU_MIB = 32768
RAM_BYTES = 92 * 1024**3
# The demo PC of `ready`, which is what the app pictures: the machine of the native run (one
# RTX 5090 with 32607 MiB, driver 621.14, 95862 MiB of system memory, a Ryzen 7 9800X3D with 16 threads)
# and the pair the library recommends for it, Swift 1.5 IQ3_S on Strata 0.1.57 (`api/fixturePairs.ts`).
# The other scenarios keep the machine's sizes above; they share its names.
GPU_NAME = "NVIDIA GeForce RTX 5090"
CPU_NAME = "AMD Ryzen 7 9800X3D"
DRIVER = "621.14"
DEMO_GPU_MIB = 32607
DEMO_RAM_MIB = 95862
DEMO_KEY = "strata-swift-1-5-iq3-s"
DEMO_REPO = "ukisai/Swift-1.5-Qwen3.8-Flash-Next-GSQ-RCO-GGUF"
DEMO_FILE = "Swift-Qwen3.8-Flash-Next-GSQ-RCO-IQ3_S-00001-of-00002.gguf"
DEMO_ENGINE = "0.1.57"
# What the machine's own programs hold in system memory — the desktop, the browser, the services —
# beside the model's `model_rss_mib`: the mockups' 55.1 GB of a 92 GB machine.
HOST_OTHER_MIB = round(55.1 * 1024)
GIB = 1024**3
STORE = "~/.local/share/inference-brain"
WIRE_ENGINES = ROOT / "desktop/ui/src/api/wire/engines.json"

# The model keys the TUI fixtures use, and the ones this catalog uses in their place.
RENAMES = {
    "example-27b-awq": "aster-35b-a3b",
    "example-27b-mtp": "borealis-27b",
    "example-35b-a3b": "gale-code-24b",
}

ENGINES = {
    # engine_family: (backend_kind, backend_runtime, label)
    "llama-cpp": ("llama-cpp", "llama-cpp", "llama.cpp"),
    "vllm": ("vllm", "vllm", "vLLM"),
    "freetoken": ("freetoken", "freetoken", "FreeToken"),
    "strata": ("polystrata", "polystrata", "PolyStrata"),
    # Strata itself (a prepared pack, the demo's model): its engine family is `strata` too.
    "strata-pack": ("strata", "strata", "Strata"),
}


def load(name):
    return json.loads((TUI / f"{name}.json").read_text(encoding="utf-8"))


def renamed(document):
    """`document` with the TUI fixtures' model keys replaced by this catalog's."""
    text = json.dumps(document)
    for old, new in RENAMES.items():
        text = text.replace(old, new)
    return json.loads(text)


def slug(text):
    return "".join(c if c.isalnum() else "-" for c in text.lower()).strip("-").replace("--", "-")


def digest_of(seed):
    """The digest-shaped string the fixture's hub publishes for `seed` (`digestOf` of
    `desktop/ui/src/api/fixtureHuggingFace.ts`): the same FNV-1a rounds and the same seed text, so an
    archived card that records an origin records the digest the fixture's download checks against.
    It stands for nothing, as every figure of the fixtures does."""
    state, digits, round_ = 2166136261, "", 0
    while len(digits) < 64:
        for character in f"{seed}:{round_}":
            state = ((state ^ ord(character)) * 16777619) & 0xFFFFFFFF
        digits += format(state, "08x")
        round_ += 1
    return digits[:64]


class Rows:
    """Model rows of the catalog, built from one row of the TUI fixtures as the template."""

    def __init__(self, template, unmeasured):
        self.template = template
        self.unmeasured = unmeasured

    @staticmethod
    def flags(*, dense_gib=None, expert_gib=None, reserve_mib=None, expert_cache=None,
              kv_resident=None, gpu_utilization=None, cpu_offload_gib=None, moves_weights=False):
        """The flags of a row's launch, in the MiB the daemon's rules read them in. Only the stated
        ones are kept: a flag a row states nothing for is a plan that says nothing, and a rule that
        needs it answers `unknown`. `dense_gib` and `expert_gib` are the two parts of the weights
        a Strata or PolyStrata pack splits the model into, `reserve_mib` the `--vram-reserve-mib`
        the engine leaves free, `expert_cache` its `--expert-cache` word, `kv_resident` the tokens
        of its `--kv-resident`, `gpu_utilization` vLLM's `--gpu-memory-utilization` as the row
        spells it, `cpu_offload_gib` its `--cpu-offload-gb` and `moves_weights` a FreeToken knob
        that moves weights off the card (`--moe-strategy`, `--moe-cache-size`, `--memory-ratio`,
        `--ple-backend`)."""
        def mib(gib):
            return round(gib * GIB) // MIB
        stated = {}
        if dense_gib is not None:
            stated["dense_mib"] = mib(dense_gib)
        if expert_gib is not None:
            stated["expert_mib"] = mib(expert_gib)
        if reserve_mib is not None:
            stated["reserve_mib"] = reserve_mib
        if expert_cache is not None:
            stated["expert_cache"] = expert_cache
        if kv_resident is not None:
            stated["kv_resident_mib"] = kv_resident // TOKENS_PER_KV_MIB
        if gpu_utilization is not None:
            stated["permille"] = permille_of(gpu_utilization)
        if cpu_offload_gib is not None:
            stated["offload_mib"] = mib(cpu_offload_gib)
        if moves_weights:
            stated["moves_weights"] = True
        return stated

    def row(self, key, display, repo, *, family, quant, context, size_gib, availability="available",
            offloads=False, vram_mib=None, active_b=None, total_b=None, capabilities=(), measured=False, speed="fast",
            kv="K=q8_0,V=q8_0", on_disk=True, mode_profile=None, dense_gib=None, expert_gib=None,
            reserve_mib=None, expert_cache=None, kv_resident=None, gpu_utilization=None,
            cpu_offload_gib=None, moves_weights=False, file=None, hint=None, path=None,
            archived_at=None, freed_bytes=None, source=None):
        backend_kind, runtime, _label = ENGINES[family]
        row = copy.deepcopy(self.template if measured else self.unmeasured)
        executable = availability != "backend-missing"
        named = file if file is not None else f"{slug(display)}/{key}.gguf"
        row.update({
            "key": key,
            "display_name": display,
            "file": named,
            "model_ref": repo,
            "alias": key,
            "purpose": "general",
            "context": context,
            "quant": quant,
            "kv": kv,
            # The catalog's `backend` as the daemon serves it: the kind's id a row the setup or the
            # window writes states, never a display name (the window names the engine itself).
            "backend": backend_kind,
            "backend_kind": backend_kind,
            "engine_family": "strata" if family == "strata-pack" else family,
            "backend_runtime": runtime,
            "backend_program": f"{STORE}/runtimes/{runtime}/bin/server" if executable else None,
            "hint": hint if hint is not None else "Synthetic model for the desktop fixtures.",
            "traits": ["moe"] if active_b else [],
            "capabilities": list(capabilities),
            # Whether the default launch reads images, as the daemon reads it off the launch's plan: the
            # fixture rows name no projector or flag, so an engine that can be told to says `False`, and
            # one that decides by the model (vLLM, FreeToken) says nothing.
            "vision": None if backend_kind in ("vllm", "freetoken") else False,
            "routing_status": "manual",
            "preferred_roles": [],
            "task_horizons": [],
            "architecture": "moe" if active_b else "dense",
            "active_parameters_b": active_b,
            "speed_tier": speed,
            "availability": availability,
            "available": availability == "available",
            "artifact_available": on_disk,
            "backend_executable": executable,
            "local_path": path if path is not None else (
                f"~/models/{slug(display)}/{key}.gguf" if on_disk else None),
            "artifact_bytes": round(size_gib * GIB) if on_disk else None,
            "offloads_weights": offloads,
            "vram_estimate_mib": vram_mib,
            "effective_slots": 1,
            "slot_policy": "split_evenly",
            "runtime_mode_profile": mode_profile,
        })
        # The total parameters the daemon read of the model file's header (`total_parameters_b`): only
        # for a GGUF that is on this PC, and absent — not `null` — otherwise, as the daemon's type
        # writes it. A float, as the daemon's type writes one.
        if total_b is not None and on_disk:
            row["total_parameters_b"] = float(total_b)
        # An archived card: the state is `[models.archive]`, and the daemon's row says it. Its file is
        # not on this PC any more (`on_disk=False`), and `freed_bytes` is what the archive deleted.
        if availability == "archived":
            row["archived_at"] = archived_at
            row["freed_bytes"] = freed_bytes
        if source is not None:
            # `[models.source]`, in the exact shape of the daemon's `SourceDto`.
            row["source"] = {"repo": source[0], "revision": source[1], "files": [source[2]],
                             "sha256": [digest_of(f"{source[0]}/{source[2]}")]}
        stated = self.flags(dense_gib=dense_gib, expert_gib=expert_gib, reserve_mib=reserve_mib,
                            expert_cache=expert_cache, kv_resident=kv_resident,
                            gpu_utilization=gpu_utilization, cpu_offload_gib=cpu_offload_gib,
                            moves_weights=moves_weights)
        if stated:
            row[LAUNCH_PLAN] = stated  # `served_of` strips this key: the plan is not a wire field
        row["performance_history"]["model"] = key
        return row


def maker(base):
    """The row builder, templated on a measured and an unmeasured row of the TUI fixtures."""
    candidates = base["models"]["models"]
    unmeasured = next(r for r in candidates if r["performance_history"]["status"] == "unmeasured")
    return Rows(candidates[0], unmeasured)


def catalog_rows(base):
    rows = maker(base)
    org = "acme-labs"
    return [
        rows.row("aster-35b-a3b", "Aster 35B-A3B", f"{org}/Aster-35B-A3B-GGUF", family="llama-cpp",
                 quant="Q4_K_XL", context=262144, size_gib=21.4, vram_mib=23552, active_b=3, total_b=35,
                 capabilities=("vision", "reasoning"), measured=True, speed="very-fast", mode_profile="qwen38"),
        rows.row("borealis-27b", "Borealis 27B", f"{org}/borealis-27b-it-GGUF", family="freetoken",
                 quant="Q4_K_M", context=131072, size_gib=16.5, vram_mib=18432, capabilities=("vision",),
                 moves_weights=True),  # `--gpu 0` beside an offloading `--moe-strategy`: no source says what stays on the card
        rows.row("cinder-27b-awq", "Cinder 27B", f"{org}/Cinder-27B-AWQ", family="vllm", quant="AWQ 4-bit",
                 context=131072, size_gib=17.2, availability="backend-missing", vram_mib=19456,
                 gpu_utilization="0.90"),  # the row's `--gpu-memory-utilization 0.90`: 900 of the card's permille
        rows.row("dune-scout-17b", "Dune Scout 17B-16E", f"{org}/Dune-Scout-17B-16E-Instruct-GGUF",
                 family="llama-cpp", quant="Q4_K_M", context=65536, size_gib=65.4, offloads=True,
                 active_b=17, total_b=109, speed="medium"),
        rows.row("ember-flash", "Ember Flash", f"{org}/Ember-Flash-GGUF", family="strata", quant="IQ2_S",
                 context=65536, size_gib=100.0, offloads=True, active_b=12, total_b=235, speed="medium",
                 dense_gib=12.0, expert_gib=88.0,  # the model file's two parts: the dense part on the card, the routed experts
                 reserve_mib=4096),  # in the engine's cache and the file cache; the `--vram-reserve-mib 4096` PolyStrata leaves free
        rows.row("fjord-120b", "Fjord 120B", f"{org}/fjord-120b", family="vllm", quant="MXFP4",
                 context=65536, size_gib=63.4, availability="backend-missing", vram_mib=64921, active_b=5,
                 gpu_utilization="0.85"),  # the row's `--gpu-memory-utilization=0.85`, the other spelling of the flag
        rows.row("gale-code-24b", "Gale Code 24B", f"{org}/Gale-Code-24B-GGUF", family="llama-cpp",
                 quant="Q5_K_M", context=131072, size_gib=16.8, availability="missing", vram_mib=18944,
                 on_disk=False, mode_profile="qwen38"),
        rows.row("halo-e4b", "Halo E4B", f"{org}/halo-e4b-it-GGUF", family="freetoken", quant="Q8_0",
                 context=32768, size_gib=4.1, vram_mib=6912,
                 speed="fast"),  # states no `--gpu` and no knob: a CUDA engine on the first card, a resident launch
    ]


def demo_row(base):
    """Swift 1.5 IQ3_S, the pair the library recommends on the demo PC (`pairs/candidates.toml`): a prepared
    pack of two files on Strata, the dense part on the card and the experts in system memory and the
    engine's cache (4425 MiB dense, 47962 MiB experts, `--vram-reserve-mib 2037`), measured at 117.6
    tokens per second on this PC (the native run: `pairs/measured/`)."""
    row = maker(base).row(
        DEMO_KEY, "Swift 1.5 IQ3_S", DEMO_REPO, family="strata-pack", quant="IQ3_S", context=32768,
        size_gib=83743737120 / GIB, offloads=True, total_b=176.9, capabilities=("reasoning",), measured=True,
        speed="fast", kv="int8", mode_profile="qwen38", dense_gib=4425 / 1024, expert_gib=47962 / 1024,
        reserve_mib=2037, expert_cache="auto", kv_resident=32768, hint="", file=f"{DEMO_REPO}/{DEMO_FILE}",
        path=f"~/models/{DEMO_REPO}/{DEMO_FILE}")
    row["traits"] = ["moe"]
    row["architecture"] = "moe"
    history = row["performance_history"]
    history["profile"] = {"id": "00000000000000000000000000000002", "label": "strata · ctx 32768 · spec 4",
                          "source": "active"}
    history["history"].update({"prompt_tps": 226.4, "decode_tps": 117.6, "prompt_tokens": 329, "decode_tokens": 627,
                               "prompt_seconds": 1.45, "decode_seconds": 5.33})
    history["peak_vram_mib"] = 9545
    history["other_profiles"] = 0
    return row


def registered_row(base):
    """A small GGUF registered from a file the person chose, as the window's `register_model` writes
    it: named after the file (`nameFrom`), no repository, the quant read from the header. The file is
    the library's Qwen3.5 2B where a download of its repository puts it."""
    repo, file = "unsloth/Qwen3.5-2B-GGUF", "Qwen3.5-2B-Q4_K_M.gguf"
    row = maker(base).row(
        "qwen3-5-2b-q4-k-m", "Qwen3.5-2B-Q4_K_M", None, family="llama-cpp", quant="Q4_K_M", context=4096,
        size_gib=1280835840 / GIB, vram_mib=3394, total_b=2.0, hint="", file=f"{repo}/{file}",
        path=f"~/models/{repo}/{file}")
    return row


def demo_dashboard(dashboard):
    """`dashboard` with the demo's model as the one that runs, the default and the one the roles use: the
    lines that speak of the running model move (the catalog and its other rows stay as they are), and
    the process is Strata's, started with the memory the pair states (32K)."""
    models = dashboard["models"]
    rest = {name: part for name, part in dashboard.items() if name != "models"}
    text = json.dumps(rest).replace("aster-35b-a3b", DEMO_KEY).replace("raw llama.cpp checkpoints draft-dflash2", "Strata")
    moved = json.loads(text)
    models["default_model"] = DEMO_KEY
    for role in ("orchestrator", "worker"):
        models["roles"][role]["model"] = DEMO_KEY
    moved["models"] = models
    primary = moved["runtime"]["primary"]
    primary.update({
        "program": f"{STORE}/runtimes/strata-{DEMO_ENGINE}/bin/server",
        "args": ["--pack", f"{STORE}/work/swift-1-5-iq3-s/pack", "--expert-cache", "auto", "--prefill", "auto",
                 "--spec", "4", "--kv", "int8", "--vram-reserve-mib", "2037", "--max-context", "32768",
                 "--host", "127.0.0.1", "--port", "8081"],
        "launch_params": {"context": "32768", "parallel": "1", "reasoning": "on"}})
    for slot in moved["runtime"]["slots"]:
        slot["n_ctx"] = 32768
    source = TELEMETRY["strata"]["source"]
    moved["status"]["request_telemetry"]["source"] = source
    moved["telemetry"]["source"] = source
    return moved


def archived_rows(base):
    """The catalog of the `archived` scenario: the model card archive, as the window shows it (AR2).

    The eight rows of the ordinary catalog come first in a deliberate order — the two whose file is
    missing and the one whose engine is missing lead, because the strict check names the first three
    rows of the catalog — beside the archive's own:

    * `iron-9b`: archived **with** a recorded origin, so its card offers "Download again" and the
      fixture's hub answers it (the repository, the file and the digest are the hub's own,
      `fixtureHuggingFace.ts`).
    * `jade-7b`: archived **without** an origin and with its file already gone, so it freed nothing
      and only "Choose file…" brings it back.
    * `slate-12b`: archived, its file kept because a live card shares it, so it freed nothing.
    * `lake-7b-a` and `lake-7b-b`: two live cards of one file, the shared case the dialog names.
    * `quay-4b`: its file outside the model folder, which no archive ever deletes.
    * `isle-13b`: a live card whose `hint` names a Hugging Face repository, the origin the dialog
      proposes and the person confirms.
    * `onyx-9b`: a live card whose file is missing, the second row of the diagnostics' bulk archive.
    """
    catalog = catalog_rows(base)
    by = {row["key"]: row for row in catalog}
    rows = maker(base)
    org = "acme-labs"
    shared = "lake-7b/lake-7b.gguf"
    # A row whose file is missing keeps the path the catalog names it at, so the diagnostics row has
    # a path to show; the fixture's marker says the file is not there (`fixtureDoctor.ts`).
    by["gale-code-24b"][PRODUCT_FIELDS] = {"artifact_available": False}
    by["cinder-27b-awq"][PRODUCT_FIELDS] = {"backend_executable": False}
    by["gale-code-24b"]["local_path"] = "~/models/gale-code-24b/gale-code-24b.gguf"
    onyx = rows.row("onyx-9b", "Onyx 9B", f"{org}/Onyx-9B-GGUF", family="llama-cpp", quant="Q4_K_M",
                    context=131072, size_gib=9.6, availability="missing", vram_mib=10240, on_disk=False,
                    path="~/models/onyx-9b/onyx-9b.gguf")
    onyx[PRODUCT_FIELDS] = {"artifact_available": False}
    return [
        by["gale-code-24b"], onyx, by["cinder-27b-awq"],
        by["aster-35b-a3b"], by["borealis-27b"],
        rows.row("kelp-9b", "Kelp 9B", f"{org}/Kelp-9B-GGUF", family="llama-cpp", quant="Q4_K_M",
                 context=131072, size_gib=9.2, vram_mib=10240),
        rows.row("lake-7b-a", "Lake 7B A", f"{org}/Lake-7B-GGUF", family="llama-cpp", quant="Q4_K_M",
                 context=131072, size_gib=7.4, vram_mib=8192, file=shared),
        rows.row("lake-7b-b", "Lake 7B B", f"{org}/Lake-7B-GGUF", family="llama-cpp", quant="Q4_K_M",
                 context=131072, size_gib=7.4, vram_mib=8192, file=shared),
        rows.row("quay-4b", "Quay 4B", f"{org}/Quay-4B-GGUF", family="llama-cpp", quant="Q4_K_M",
                 context=65536, size_gib=4.1, vram_mib=5120, file="/mnt/other/quay-4b.gguf",
                 path="/mnt/other/quay-4b.gguf"),
        rows.row("isle-13b", "Isle 13B", f"{org}/Isle-13B-GGUF", family="llama-cpp", quant="Q5_K_M",
                 context=131072, size_gib=13.2, vram_mib=14336,
                 hint="weights from acme-labs/Isle-13B-GGUF (Q5_K_M), kept for reference"),
        by["dune-scout-17b"], by["ember-flash"], by["fjord-120b"], by["halo-e4b"],
        rows.row("iron-9b", "Iron 9B", f"{org}/Iron-9B-GGUF", family="llama-cpp", quant="Q4_K_M",
                 context=131072, size_gib=12.8, availability="archived", on_disk=False,
                 archived_at="2026-11-02T18:05:00Z", freed_bytes=round(12.8 * GIB),
                 source=("acme-labs/Iron-9B-GGUF", "main", "iron-9b.gguf")),
        rows.row("jade-7b", "Jade 7B", f"{org}/Jade-7B-GGUF", family="llama-cpp", quant="Q4_K_M",
                 context=65536, size_gib=7.1, availability="archived", on_disk=False,
                 archived_at="2026-11-03T07:41:12Z", freed_bytes=0),
        rows.row("slate-12b", "Slate 12B", f"{org}/Slate-12B-GGUF", family="llama-cpp", quant="Q4_K_M",
                 context=131072, size_gib=12.0, availability="archived", on_disk=False, file=shared,
                 archived_at="2026-11-04T09:12:31Z", freed_bytes=0),
    ]


FAMILIES = ["Aster", "Borealis", "Cinder", "Dune", "Ember", "Fjord", "Gale", "Halo", "Isle", "Juniper",
            "Kestrel", "Lumen", "Marlin", "Nimbus", "Onyx"]
SIZES = [(7, 4.4), (14, 8.9), (27, 16.5), (32, 19.6), (70, 42.5)]
QUANTS = [("Q4_K_M", 1.0), ("Q5_K_M", 1.2), ("Q6_K", 1.4), ("Q8_0", 1.8), ("IQ4_XS", 0.9)]
AVAILABILITY = ["available", "available", "missing", "available", "backend-missing"]


def many_rows(base, count):
    """`count` rows: the eight of the catalog, then generated ones in a fixed order."""
    rows = catalog_rows(base)
    builder = maker(base)
    taken = {row["key"] for row in rows}
    index = 0
    while len(rows) < count:
        family = FAMILIES[index % len(FAMILIES)]
        size_b, base_gib = SIZES[(index // len(FAMILIES)) % len(SIZES)]
        quant, factor = QUANTS[(index // (len(FAMILIES) * len(SIZES))) % len(QUANTS)]
        index += 1
        key = f"{family.lower()}-{size_b}b-{slug(quant)}"
        if key in taken:
            continue
        taken.add(key)
        availability = AVAILABILITY[len(rows) % len(AVAILABILITY)]
        size_gib = round(base_gib * factor, 1)
        rows.append(builder.row(
            key, f"{family} {size_b}B", f"acme-labs/{family}-{size_b}B-GGUF",
            family="vllm" if availability == "backend-missing" else "llama-cpp", quant=quant,
            context=32768 * (1 + len(rows) % 4), size_gib=size_gib, availability=availability,
            offloads=size_gib > 30, vram_mib=None if size_gib > 30 else round(size_gib * 1024 * 1.1),
            total_b=size_b if availability != "backend-missing" else None,  # a GGUF's header; a vLLM directory has none
            on_disk=availability != "missing"))
    return rows


def spread_board(board, used_mib, model_mib, rss_mib):
    """`board` with the model holding `model_mib` on the card and `rss_mib` in system memory: the
    three places a launch stands, stated as the daemon states them. The other apps keep their
    processes; only the model's row and the card's totals move."""
    board["model_memory_mib"] = model_mib
    board["model_rss_mib"] = rss_mib
    board["memory_used_mib"] = used_mib
    board["memory_free_mib"] = board["memory_total_mib"] - used_mib
    board["processes"] = ([{"pid": board["model_pid"], "name": "model-server",
                            "used_mib": model_mib, "is_model": True}]
                           + [row for row in board["processes"] if not row["is_model"]])
    return board


def mapped_board(board, mapped_mib, disk_only_mib):
    """`board` with the two figures of Task AA4 beside the model's resident memory: what of its own
    files the engine has mapped, and how much of that is not in RAM now. Read of the kernel's
    `smaps`; every other scenario of the fixture leaves both keys `null`, which is what a host that
    cannot read them answers, and a client then falls back to the arithmetic of the file's size."""
    board["model_mapped_mib"] = mapped_mib
    board["model_disk_only_mib"] = disk_only_mib
    return board


def borrowed(dashboard):
    """`dashboard` with the card lent to a coordinator that holds no device memory itself (LB1): its
    engine, started through a launcher, and its speech process hold the card, and the daemon marks both
    with the holder (`lease_holder`) because they descend from the process the lease was taken under.
    The model asked for last is still the daemon's transition, though none is loaded: a client must not
    read it as what stands on the card."""
    holder = "voice-agent"
    # The lease began with nothing of the daemon's loaded, so it names nothing to restore.
    dashboard["status"]["lease"].pop("restores", None)
    dashboard["status"]["lease"]["holders"][0].update(
        {"holder": holder, "pid": 5000, "reason": "synthetic voice session"})
    board = dashboard["gpu"]
    others = [row for row in board["processes"] if row["pid"] != 5000]
    board["processes"] = [
        {"pid": 5003, "name": "llm-engine", "used_mib": 21268, "is_model": False, "lease_holder": holder},
        {"pid": 5002, "name": "speech-synth", "used_mib": 5686, "is_model": False, "lease_holder": holder},
    ] + others
    used = sum(row["used_mib"] for row in board["processes"])
    board["memory_used_mib"] = used
    board["memory_free_mib"] = board["memory_total_mib"] - used
    return dashboard


def machine_of(board):
    """The `fit_machine` object of the model list (T-09G): the card the verdicts were judged
    against, stated once for the list and not on every row. The budget is what the board has free,
    plus what the model that runs now holds on it, capped at the card. `None` is what the daemon
    writes for a figure its host did not report. A board that names the model's process and lists
    no memory for it (`nvidia-smi` under WDDM, every Windows board) counts the card's use less the
    screen reserve as the model's, the most it can hold (`launcher::fit::board_holding`), and names
    no holding."""
    card = board.get("memory_total_mib")
    free = board.get("memory_free_mib")
    held = board.get("model_memory_mib")
    bound = held if held is not None else board.get("model_share_mib")
    if bound is None and board.get("model_pid") is not None and None not in (card, free):
        bound = max(0, card - free - max(1024, card // 16))
    budget = None if free is None else min(free + (bound or 0), card)
    return {"gpu_budget_mib": budget, "gpu_total_mib": card, "gpu_held_by_model_mib": held}


# The flags of a row's launch, stated by the fixture beside the row and written out nowhere: the
# daemon reads its per-engine rules from the **resolved plan** (`LaunchPlan::command_states` and the
# built command's arguments, `src/launch/plan.rs`), and `/models` serves no plan. `served_of` strips
# this key, so a served row keeps exactly the fields of the daemon's `ModelRowDto`
# (`desktop::fixture_contract_tests` reads every scenario back into that type and asks for the same
# JSON). A figure a row states here is a flag its launch states; a figure it does not state is a
# plan that says nothing, and its rule answers `unknown`.
LAUNCH_PLAN = "launch_plan"

# The fixture's word on what a **product** row's file and engine are, kept out of the served model row
# the same way `LAUNCH_PLAN` is: the product snapshot's `ModelSummary.fields` is a free object, and the
# window's diagnostics read a missing file and a missing engine from there (`fixtureDoctor.ts`). A
# scenario that states neither keeps its rows exactly as they were.
PRODUCT_FIELDS = "product_fields"

# The Share rule's default (`ShareRule` of `src/backend_kind/fit_rules.rs`): the permille of the
# card vLLM takes when the row names no `--gpu-memory-utilization` — the engine's own default, 0.9.
VLLM_DEFAULT_PERMILLE = 900

# The Pack rule's data (`PackRule` of `src/backend_kind/fit_rules.rs`): which of the rule's flags
# each engine names. Strata names `--expert-cache` (a GPU expert cache sized by the engine) and
# `--kv-resident` (the window of the cache that stays on the card). PolyStrata names neither: its
# experts stand in system memory and the whole cache of the context stands on the card. The
# generator's `strata` family is a PolyStrata row (`ENGINES`).
PACK_NAMES = {"strata": ("expert_cache", "kv_resident"), "polystrata": ()}


def plan_of(row):
    """The flags of `row`'s launch as the fixture states them; `{}` for a row that states none."""
    return row.get(LAUNCH_PLAN, {})


def permille_of(value):
    """vLLM's `--gpu-memory-utilization` float as the permille of the card it states (`0.90` → 900),
    read as the argv reader reads the flag in both of its spellings, `--gpu-memory-utilization 0.90`
    and `--gpu-memory-utilization=0.90`."""
    return int(round(float(value) * 1000))


def fit_of(row, board):
    """The `fit` object the daemon judges for a row of the model list (T-09G, T-09G3), written here
    as the fixture's own data: the parts of the row's weights and context, placed on the card or in
    system memory, and the verdict those parts make against the board's budget.

    The rules are the daemon's per-engine rules: `launcher::fit` asks the engine's own rule
    (`BackendCapabilities.fit`) and each of them reads its figures from the row's resolved plan —
    never from a guess. The **Resident** rule of `fit/resident.rs` judges an engine whose weights
    sit on the card (llama.cpp, NInfer); **Pack** (`fit/pack.rs`) judges Strata and PolyStrata;
    **Share** (`fit/share.rs`) judges vLLM; **Stream** (`fit/stream.rs`) judges FreeToken. The plan
    is not a field of `/models`, so the fixture states a row's flags beside it (`LAUNCH_PLAN`) and
    strips them from the document. The card, its budget, the host's memory, the row's size on disk
    and the cache of its context are the parts the fixture supplies from its own board and its
    invented sizes, and the allowance of 2048 MiB and the calibration division are the fixture's,
    not the daemon's. A row that names no figure its rule reads is `unknown`, with no split: that
    is the daemon's rule for a plan that says nothing, and it is what keeps a row honest. The
    fixture's numbers are invented, so the verdicts are the ones those numbers give.

    The rules, as the daemon words them:
    * **Resident** (llama.cpp, NInfer): weights past the card and the host memory together fit
      nowhere; otherwise what the card must hold (the weights on it, the KV cache, the projector
      and the engine's allowance) is judged against the budget, and a launch that offloads its
      weights puts the cache, the projector and the allowance on the card and the weights in system
      memory, and is `system_memory` within the budget.
    * **Pack** (PolyStrata here; Strata has the same shape plus the arena): the dense part, the
      resident window of the cache, the reserve the engine leaves free, the projector, the draft
      head and the allowance are the least the card must hold (`card_min`); the engine's own
      cache holds as many routed experts as the card has left, and the launch is `gpu` when that
      is all of them, `system_memory` when the rest is read through the file cache (PolyStrata
      has no RAM gate), `does_not_fit` when `card_min` is past the budget. The parts are placed
      as the verdict places them: `weights_gpu_mib` is the dense part plus the experts the cache
      holds, `weights_ram_mib` the others. A row whose reserve is unstated, or a Strata row whose
      `--expert-cache` is unstated or a count of experts, is `unknown`.
    * **Share** (vLLM): `--gpu-memory-utilization` of the card (0.90, the engine's own default,
      when the row names none) is the share the launch takes. A vLLM directory states no model
      dimensions, so the cache is unstated (`kv_mib: null`) and the rule says what is certain
      without it: a share past what the card will have, or weights, the allowance and the
      projector alone past the share, are `does_not_fit`; everything else is `unknown`. A row with
      no weights on disk (a remote `model_ref`) has nothing to place.
    * **Stream** (FreeToken): `--gpu` is a device index, and a row that states none runs on the
      first card. A row that states no knob that moves weights off the card is a resident launch,
      judged by the Resident rule with the calibration's cache (a directory states no dimensions).
      A row that moves weights is `unknown`, with no parts.

    A row's `vram_estimate_mib` in these scenarios is a round invented size, not the arithmetic;
    the parts are the arithmetic, the same one this script's `preview_of` works out for the
    scenario's rail, so a card and the rail of one fixture agree. In a served row the parts of a
    resident launch add up to `vram_estimate_mib`. The daemon publishes no estimate for a launch
    whose weights do not stand on the card, so a Pack or Share row's parts are its rule's figures
    and not that round size.

    The fixture's rows are sized by the calibration (16 KiB a token at f16, one measured model's
    cache) and name no projector, so their cache term is the plain division and their
    `projector_mib` is 0. A served row's cache term is the same figure only for a model file that
    states too little to size a cache from and a launch that states no cache type; it is sized
    from the file's layers, heads and head sizes otherwise, and grows by the size of a projector
    its card holds.
    """
    family = row["engine_family"]
    if family in ("llama-cpp", "ninfer"):
        return resident_fit_of(row, board)
    if family in ("strata", "polystrata"):
        return pack_fit_of(row, board)
    if family == "vllm":
        return share_fit_of(row, board)
    if family == "freetoken":
        return stream_fit_of(row, board)
    return {"verdict": "unknown", "split": None}


def resident_fit_of(row, board):
    """The **Resident** rule (`fit/resident.rs`), unchanged by T-09G3: an engine whose weights sit
    on the card is judged by a file size and a context, and a model with nothing on disk is not
    judged at all."""
    budget = machine_of(board)["gpu_budget_mib"]
    card = board.get("memory_total_mib")
    weights_mib = None if not row["artifact_bytes"] else row["artifact_bytes"] // MIB
    if weights_mib is None or weights_mib < 1:
        return {"verdict": "unknown", "split": None}
    kv = row["context"] // TOKENS_PER_KV_MIB
    offloads = row["offloads_weights"]
    # An offload's weights are placed across the card and the host memory together: the file's size
    # is what memory must hold, and the share the engine moves onto the card is no figure.
    projector = 0  # the fixture's rows name no projector file
    split = {"weights_gpu_mib": None if offloads else weights_mib,
             "weights_ram_mib": weights_mib if offloads else 0, "kv_mib": kv,
             "projector_mib": projector, "overhead_mib": ENGINE_ALLOWANCE_MIB}
    needed = (0 if offloads else weights_mib) + kv + projector + ENGINE_ALLOWANCE_MIB
    if card is not None and weights_mib > card + RAM_BYTES // MIB:
        verdict = "does_not_fit"
    elif budget is None:
        verdict = "unknown"
    elif needed > budget:
        verdict = "does_not_fit"
    else:
        verdict = "system_memory" if offloads else "gpu"
    return {"verdict": verdict, "split": split}


def pack_fit_of(row, board):
    """The **Pack** rule (`fit/pack.rs`) of a Strata or PolyStrata row: the dense part of the model
    file, the resident window of the cache, the `--vram-reserve-mib` the engine leaves free, the
    projector, the draft head and the allowance are `card_min`, the least the card must hold; the
    engine's own cache holds as many routed experts as the card has left. The parts of the model
    are the GGUF's tensor bytes split by the expert names; a plan that names no split, no
    reserve, or no cache window where the engine names one, and a Strata `--expert-cache` that is
    unstated or states a count of experts, are all `unknown`. The fixture's only Pack family is
    PolyStrata, which reads the experts its cache misses through the file cache (no RAM gate)."""
    flags = plan_of(row)
    named = PACK_NAMES.get(row["backend_kind"], ())
    dense = flags.get("dense_mib")
    expert = flags.get("expert_mib")
    reserve = flags.get("reserve_mib")
    if dense is None or expert is None or reserve is None:
        return {"verdict": "unknown", "split": None}  # the plan says nothing about this launch
    if "expert_cache" in named and flags.get("expert_cache") != "auto":
        return {"verdict": "unknown", "split": None}  # unstated, or a count of experts, not bytes
    if "kv_resident" in named and "kv_resident_mib" not in flags:
        return {"verdict": "unknown", "split": None}  # no `--kv-resident`: no window to place
    # The cache that stands on the card: the window of `--kv-resident`, and for an engine that
    # names no window the whole cache of the context.
    kv = flags.get("kv_resident_mib", row["context"] // TOKENS_PER_KV_MIB)
    projector = 0  # the fixture's rows name no projector file
    draft = 0  # PolyStrata names no MTP directory: its draft block is a tensor of the model file
    card_min = dense + kv + reserve + projector + draft + ENGINE_ALLOWANCE_MIB
    overhead = ENGINE_ALLOWANCE_MIB + reserve + draft
    unplaced = {"weights_gpu_mib": dense, "weights_ram_mib": expert, "kv_mib": kv,
                "projector_mib": projector, "overhead_mib": overhead}
    budget = machine_of(board)["gpu_budget_mib"]
    if budget is None:
        return {"verdict": "unknown", "split": unplaced}
    if card_min > budget:
        return {"verdict": "does_not_fit", "split": unplaced}
    # The engine's cache holds what the card has left of the experts; the rest is the file
    # cache's, and the parts are placed where the verdict places them.
    on_card = min(expert, budget - card_min)
    split = dict(unplaced, weights_gpu_mib=dense + on_card, weights_ram_mib=expert - on_card)
    return {"verdict": "gpu" if on_card == expert else "system_memory", "split": split}


def share_fit_of(row, board):
    """The **Share** rule (`fit/share.rs`) of a vLLM row: `--gpu-memory-utilization` of the card is
    what the launch takes — 0.90, the engine's own default, when the row names none. A vLLM
    directory states no model dimensions, so its cache is unstated (`kv_mib: null`) and the rule
    says what is certain without it: a share past what the card will have, or weights, the
    allowance and the projector alone past the share (the cache only adds), are `does_not_fit`;
    everything else is `unknown`. `--cpu-offload-gb` (vLLM offloads nothing by default) moves
    weights into system memory. A row with no weights on disk — a remote `model_ref` — has nothing
    to place and is `unknown`."""
    flags = plan_of(row)
    weights_mib = None if not row["artifact_bytes"] else row["artifact_bytes"] // MIB
    if weights_mib is None:
        return {"verdict": "unknown", "split": None}  # nothing on disk to place
    # An offload of more than the file holds moves the whole file to system memory and leaves the
    # card with nothing: the daemon's weights are `u64`, its subtraction saturates.
    offload = min(flags.get("offload_mib", 0), weights_mib)
    projector = 0  # the fixture's rows name no projector file
    floor = weights_mib - offload + projector + ENGINE_ALLOWANCE_MIB
    split = {"weights_gpu_mib": weights_mib - offload, "weights_ram_mib": offload, "kv_mib": None,
             "projector_mib": projector, "overhead_mib": ENGINE_ALLOWANCE_MIB}
    machine = machine_of(board)
    budget = machine["gpu_budget_mib"]
    card = machine["gpu_total_mib"]
    if budget is None or card is None:
        return {"verdict": "unknown", "split": split}
    share = card * flags.get("permille", VLLM_DEFAULT_PERMILLE) // 1000
    verdict = "does_not_fit" if share > budget or floor > share else "unknown"
    return {"verdict": verdict, "split": split}


def stream_fit_of(row, board):
    """The **Stream** rule (`fit/stream.rs`) of a FreeToken row: `--gpu` is a device index, and a
    row that states none runs on the first card. A row that states no knob that moves weights off
    the card is a resident launch, judged by the Resident rule; its cache is the calibration's,
    as a directory states no model dimensions. A row that moves weights (`--moe-strategy` and its
    kin) is placed by no rule and is `unknown`, with no parts."""
    if plan_of(row).get("moves_weights"):
        return {"verdict": "unknown", "split": None}
    return resident_fit_of(row, board)


# The roles of the catalog: one of each way a request to a role can go (it is served as it is, the model
# restarts in another mode, the model is not loaded, the model is still downloading, the approval
# sidecar has its own port). `orchestrator` and `worker` share a model and ask it in different modes.
ROLES = {
    "approval": {"model": "halo-e4b", "mode": None},
    "coder": {"model": "gale-code-24b", "mode": "thinking"},
    "orchestrator": {"model": "aster-35b-a3b", "mode": "deep"},
    "swarm": {"model": "borealis-27b", "mode": None},
    "worker": {"model": "aster-35b-a3b", "mode": "instruct"},
}


def served_of(row, board):
    """`row` as the model list serves it: with the `fit` that board's budget gives it, and with
    none of the fixture's launch flags (the resolved plan is no field of a served row)."""
    served = {key: value for key, value in row.items() if key not in (LAUNCH_PLAN, PRODUCT_FIELDS)}
    served["fit"] = fit_of(row, board)
    return served


def with_models(dashboard, rows, roles=True):
    models = dashboard["models"]
    board = dashboard.get("gpu") or {}
    # The rows are shared between the scenarios and every scenario publishes its own board, so each
    # document gets its own rows with the fit of that board.
    models["models"] = [served_of(row, board) for row in rows]
    models["default_model"] = rows[0]["key"] if rows else ""
    models["roles"] = copy.deepcopy(ROLES) if roles else {}
    # The card stands twice, as the daemon serves it: inside the list as of the list, and (T-09G2)
    # beside `gpu` as of the poll, which a held list does not hold back.
    models["fit_machine"] = machine_of(board)
    dashboard["fit_machine"] = machine_of(board)
    return dashboard


def with_sidecar_on_cpu(dashboard):
    """The approval sidecar runs a small model from system memory: the GPU shows no process of its."""
    approval = {"state": "running", "model": "halo-e4b", "port": 8091, "backend": "FreeToken", "pid": 4343,
                "startup": None}
    dashboard["status"]["approval"] = approval
    runtime = dashboard["runtime"]["approval"]
    runtime.update({"state": "running", "model": "halo-e4b", "backend": "FreeToken", "pid": 4343,
                    "program": f"{STORE}/runtimes/freetoken/bin/server",
                    "args": ["--model", "halo-e4b", "--device", "cpu"], "launch_params": {"device": "cpu"}})
    return dashboard


# The last samples of a lively history: a run-up to the figure the hero shows (128 tokens per second).
LIVELY_TAIL = (104.2, 111.6, 118.3, 123.9, 128.0)


def lively(document):
    """Decode speed that wanders like a real model's (about 116 tokens per second) instead of a flat
    128: a dip in the last five minutes, a stretch of idle samples in the older part of the hour, and
    a prompt speed on every sixth sample. Deterministic: a sum of sines over the sample index."""
    samples = document["samples"]
    count = len(samples)
    for index, sample in enumerate(samples):
        age = count - 1 - index
        if age >= 60 and index % 144 in range(52, 60):
            sample.update({"decode_tps": 0.0, "prompt_tps": 0.0})
            continue
        speed = 116 + 14 * math.sin(index / 9.0) + 6 * math.sin(index / 3.1) + 3 * math.sin(index / 1.7)
        if 0 <= age - 14 <= 9:
            speed -= 22 * math.sin((age - 14) / 9 * math.pi)
        sample["decode_tps"] = round(speed, 1)
        sample["prompt_tps"] = 2840.0 if index % 6 == 0 else 0.0
    for sample, speed in zip(samples[-len(LIVELY_TAIL):], LIVELY_TAIL):
        sample["decode_tps"] = speed
    return document


def lively_power(document, busy_at=None):
    """Power that follows the work the way a card's does: about 30 W while nothing is decoded, a few
    hundred watts that swell and ebb while it is, and `energy_mj` as the running total of it (the
    card's own counter, in millijoules). `busy_at(index)` says when the card works for an engine whose
    speed is not reported; by default it is when a decode speed is. Deterministic: a sum of sines
    over the sample index."""
    interval_s = document["interval_ms"] / 1000
    energy = 0
    for index, sample in enumerate(document["samples"]):
        busy = busy_at(index) if busy_at is not None else (sample["decode_tps"] or 0) > 0
        power = 285 + 190 * math.sin(index / 11.0) * math.sin(index / 23.0) + 22 * math.sin(index / 2.9) if busy else 30.0
        sample["power_w"] = round(power, 1)
        sample["gpu_util"] = 80 if busy else 0
        energy += round(sample["power_w"] * interval_s * 1000)
        sample["energy_mj"] = energy
    return document


def history(base, *, silent=False, wander=False):
    document = copy.deepcopy(base)
    if wander:
        lively(document)
        lively_power(document)
    if silent:
        for sample in document["samples"]:
            sample.update({"prompt_tps": None, "decode_tps": None, "prompt_s": 0.0, "decode_s": 0.0,
                           "generated": 0})
        # The engine reports no speed, but the card still works for it and the driver still reports power.
        lively_power(document, busy_at=lambda index: index % 150 < 120)
    return document


def empty_history(base):
    return {"interval_ms": base["interval_ms"], "generation": base["generation"], "samples": []}


def gateway(*, listening=True):
    return {"listening": listening, "address": "127.0.0.1" if listening else "", "port": 8081 if listening else 0,
            "auth": "token", "lan_exposed": False}


def catalog_toml(rows):
    lines = ["# Synthetic catalog for the desktop fixtures.", "[settings]",
             f'default_model = "{rows[0]["key"]}"' if rows else 'default_model = ""',
             'default_preset = "balanced"', "default_port = 8081", 'gateway_routing = "route"', 'model_dir = "~/models"', ""]
    for row in rows[:3]:
        lines += ["[[models]]", f'key = "{row["key"]}"', f'display_name = "{row["display_name"]}"',
                  f'file = "{row["file"]}"', f'backend = "{row["engine_family"]}"', f'context = {row["context"]}', ""]
    return "\n".join(lines)


def pinned_versions():
    """The version each recipe pins, read from `wire/engines.json` (what the Rust types write for the engine
    facts, and `product::engine_facts::wire_tests` regenerates it). A new release changes the Rust pin and that
    file; the scenarios follow from here and nowhere else."""
    facts = json.loads(WIRE_ENGINES.read_text(encoding="utf-8"))["linux_offers_on"]["backends"]
    return {row["backend"]: row["pinned_version"] for row in facts}


PINS = pinned_versions()
LLAMA_PIN = PINS["llama-cpp"]
VLLM_PIN = PINS["vllm"]

# The registered runtime each backend kind of the catalog runs on (the `runtime_id` of its models).
RUNTIME_IDS = {"llama-cpp": f"llama-cpp-{LLAMA_PIN}", "freetoken": "freetoken-0.4.1", "vllm": f"vllm-{VLLM_PIN}",
               "polystrata": "polystrata-0.9.2", "strata": f"strata-{DEMO_ENGINE}"}


def runtimes(*, present=True, vllm=False, demo=False):
    """The engines of a set-up machine: llama.cpp (a tested release with a revision to go back to, a
    second managed build, an own build that was adopted, a turboquant fork the catalog defines
    itself, and an adopted build whose program is gone — UI8's engine select lists all four beside
    the tested one), Strata and PolyStrata, two NInfer builds and FreeToken. vLLM is not installed
    unless `vllm` (the scenario where it runs)."""
    if not present:
        return []

    def runtime(backend, label, version, ownership, previous=()):
        rid = f"{backend}-{version}"
        owned = ownership in ("adopted", "configured")
        return {"id": rid, "backend": backend, "label": label, "version": version,
                "program": f"{STORE}/runtimes/{rid}/bin/server",
                "runtime_dir": f"{STORE}/runtimes/{rid}", "ownership": ownership,
                "source": None if owned else f"archive:{backend}/{version}",
                "integrity": None if owned else "0" * 64,
                "previous": [{"version": old, "program": f"{STORE}/runtimes/{backend}-{old}/bin/server",
                              "runtime_dir": f"{STORE}/runtimes/{backend}-{old}", "source": f"archive:{backend}/{old}",
                              "integrity": "0" * 64} for old in previous]}
    found = [runtime("llama-cpp", f"llama.cpp ({LLAMA_PIN})", LLAMA_PIN, "managed", previous=("b6702",)),
             runtime("llama-cpp", "llama.cpp turboquant (tq-0.3.1)", "tq-0.3.1", "managed"),
             runtime("llama-cpp", "llama.cpp turboquant fork", "turboquant", "configured"),
             runtime("llama-cpp", "llama.cpp (b11574)", "b11574", "adopted"),
             runtime("llama-cpp", "Own build", "mtp-fix", "adopted"),
             runtime("strata", "Strata", DEMO_ENGINE, "managed") if demo else runtime("strata", "Strata", "0.9.2", "adopted"),
             runtime("polystrata", "PolyStrata", "0.9.2", "adopted"),
             runtime("ninfer", "NInfer (0.7.0)", "0.7.0", "adopted"),
             runtime("ninfer", "GSQ-RCO", "0.7.0-gsq", "adopted"),
             runtime("freetoken", "FreeToken", "0.4.1", "managed")]
    if vllm:
        found.append(runtime("vllm", "vLLM", VLLM_PIN, "managed"))
    return found


# What each backend kind declares about its request telemetry (`capabilities().telemetry` of
# src/backend_kind/telemetry.rs, T-094): the source its figures come from, or the reason it gives
# none (`not_read`: only the public port's own counts exist). `product::telemetry_support_tests`
# pins `support_matrix()` to the library and `desktop::telemetry_fixture_tests` pins this table to
# `support_matrix()`, so a kind that gains or loses a source fails the gate before a window shows it.
NOT_READ = {"code": "not_read",
            "reason": "Inference Brain does not read this engine's request figures yet; only the public "
                      "port's own request counts exist."}
TELEMETRY = {
    "llama-cpp": {"source": "llama-cpp-metrics", "gap": None},
    "strata": {"source": "strata-metrics", "gap": None},
    "polystrata": {"source": "strata-metrics", "gap": None},
    "ninfer": {"source": "ninfer-request-log", "gap": None},
    "vllm": {"source": None, "gap": NOT_READ},
    "freetoken": {"source": "freetoken-stats", "gap": None},
    "edge0": {"source": "strata-metrics", "gap": None},
    "basalt": {"source": "basalt-metrics", "gap": None},
}


# `formats()` of src/product/recipes.rs: what each backend reads, as the codes of `ModelFormat` (the window
# words them: `engines.format.<code>`). `engine_recommendation::wire_tests` holds the scenarios to the
# support matrix.
FORMATS = {
    "llama-cpp": ["gguf"],
    "vllm": ["hf_directory"],
    "ninfer": ["ninfer_artifact"],
    "freetoken": ["ftw_directory", "hf_directory", "gguf"],
    "strata": ["gguf_pack", "strata_pack"],
    "polystrata": ["gguf_single"],
    "edge0": ["edge0_folder"],
    "basalt": ["basalt_pack"],
}



# What Linux says of the three engines it builds from pinned source (`recipes/notes.rs`, assembled by
# `recipes.rs::runtime_notes` from `recipes/linux_source.rs`): what the PC must be, what must be installed
# on it before the build, and what the install costs and leaves undone. The window words each sentence by its
# exact text (`screens/engines/words.ts`).
LINUX_RTX_CUDA13 = "Linux on a 64-bit PC and an NVIDIA RTX 20, 30, 40 or 50 series card with driver 580.65 or newer."
NINFER_LINUX_REQUIREMENT = "Linux on a 64-bit PC and an NVIDIA GeForce RTX 5090 with driver 580.65 or newer."
LINUX_BUILD_TOOLS = ("The CUDA Toolkit 13 (nvcc), CMake 3.24 or newer, Ninja and a C++ compiler must be installed on "
                     "this PC. Inference Brain installs none of them.")
NINFER_LINUX_TOOLS = ("The CUDA Toolkit 13.1 or newer (nvcc), CMake 3.28 or newer, Ninja, a C++20 compiler, pkg-config "
                      "and the development packages of FFmpeg, hwloc, liburing, libjpeg and libcurl must be installed on this "
                      "PC. Inference Brain installs none of them.")
LINUX_BUILT_HERE = ("Inference Brain downloads the engine\u2019s source and builds it on this PC. That takes several "
                    "minutes and keeps every processor core busy. The engine then uses the CUDA libraries of that "
                    "toolkit, so the toolkit has to stay installed.")
EDGE0_LINUX_RUNTIME_ONLY = ("Inference Brain builds edge0-infer and its edge0-strata engine, but installs no model. "
                            "The Edge0 model folder is a separate download of about 98 GB.")
NINFER_LINUX_MODEL = "This build requires a version 3 .ninfer model artifact."

# What Basalt needs of the PC and what its plan brings (`recipes/notes.rs`): one card architecture and
# a driver of the R580 branch; the CUDA 13 runtime libraries the release archive does not hold come with
# the install.
BASELINE_BLACKWELL_ONLY = ("Basalt runs on an NVIDIA Blackwell card (compute capability 12.0) only, and says so when "
                           "it is started on anything else.")
BASELINE_LINUX = ("Linux on a 64-bit PC and an NVIDIA Blackwell card (compute capability 12.0) with driver 580.95.05 "
                  "or newer. Inference Brain installs the CUDA 13.5 runtime libraries alongside Basalt.")
BASELINE_PYTHON = ("The install brings the Python that Basalt\u2019s server runs under. No CUDA toolkit, compiler or "
                   "administrator rights are needed, and no model is downloaded or started.")


def support():
    """What each backend can do on this system, as `support_matrix()` words it for Linux: every engine has a
    recipe, the three that no maker publishes a Linux binary for are built from pinned source on the PC."""
    def entry(backend, *, install=True, requirements=(), limitations=()):
        return {"backend": backend, "platform": "linux", "adapter_present": True, "native_supported": True,
                "install_available": install, "locally_qualified": True, "model_formats": FORMATS[backend],
                "requirements": list(requirements), "limitations": list(limitations),
                "request_telemetry": copy.deepcopy(TELEMETRY[backend]), "project_url": None}  # a scenario file carries no address (the generator's test looks for one); the window's fixture adds the engines' own, `fixtureEngines.ts`
    return [entry("llama-cpp"),
            entry("strata",
                  requirements=["Linux on a 64-bit PC and an NVIDIA graphics card with driver 575.51 or newer."],
                  limitations=["Inference Brain installs Strata and its engine, but no model. A model still has to be prepared for Strata before it can run."]),
            entry("polystrata",
                  requirements=[LINUX_RTX_CUDA13, LINUX_BUILD_TOOLS],
                  limitations=[LINUX_BUILT_HERE]),
            entry("ninfer",
                  requirements=[NINFER_LINUX_REQUIREMENT, NINFER_LINUX_TOOLS],
                  limitations=[NINFER_LINUX_MODEL, LINUX_BUILT_HERE]),
            entry("vllm",
                  requirements=["Linux on a 64-bit PC and an NVIDIA graphics card with driver 580 or newer."],
                  limitations=["vLLM has no Windows version of its own; on Windows it runs inside WSL2."]),
            entry("freetoken", requirements=["Linux on a 64-bit PC and an NVIDIA graphics card with driver 580 or newer."]),
            entry("edge0",
                  requirements=[LINUX_RTX_CUDA13, LINUX_BUILD_TOOLS],
                  limitations=[EDGE0_LINUX_RUNTIME_ONLY, LINUX_BUILT_HERE]),
            entry("basalt",
                  requirements=[BASELINE_LINUX],
                  limitations=[BASELINE_BLACKWELL_ONLY, BASELINE_PYTHON])]


def ranking():
    """The recommendation of the library for this machine: Linux, one NVIDIA card with 32 GiB, 92 GiB of
    system memory, and no measurements (`product::engine_recommendation`, R2-1). Strata and PolyStrata
    declare the strength this machine can use, and Edge0 too for its own model folders, NInfer is built for one card, llama.cpp and vLLM are the
    general baseline, FreeToken is frugal. A reason is a strength, a caution is a caveat.
    `engine_recommendation::wire_tests` pins this table to the library."""
    def engine(place, backend, route, reasons, cautions=()):
        return {"backend": backend, "place": place, "recommended": place == 1, "route": {"kind": route},
                "reasons": [{"code": code} for code in reasons], "cautions": [{"code": code} for code in cautions]}
    return {"basis": "declared", "engines": [
        engine(1, "strata", "automatic", ["moe_offload"], ["prepared_models"]),
        engine(2, "polystrata", "automatic", ["moe_offload"], ["prepared_models"]),
        engine(3, "edge0", "automatic", ["moe_offload"], ["own_model_format"]),
        engine(4, "basalt", "automatic", ["moe_offload"], ["own_model_format"]),
        engine(5, "ninfer", "automatic", ["single_card"], ["own_model_format"]),
        engine(6, "llama-cpp", "automatic", ["reads_most_models"]),
        engine(7, "vllm", "automatic", ["many_requests"], ["own_model_format"]),
        engine(8, "freetoken", "automatic", ["frugal"], [])]}


def pairs():
    """The pair recommendation of a producer that does not say: an empty one (`product::pairs`, T-09Z3),
    the same as `ProductSnapshot::pairs` is before `ranked_snapshot` fills it. The wizard's own
    recommendations are the window's fixture (`api/fixturePairs.ts`) and `api/wire/pairs.json`."""
    return {"basis": "estimated", "machine": None, "lists": []}


def download_job(rows):
    total = round(16.8 * GIB)
    return {"id": "job-0001", "label": "Download Gale Code 24B", "stage": "downloading", "status": "running",
            "progress": 0.38, "downloaded_bytes": round(total * 0.38), "total_bytes": total,
            "message": "6.4 of 16.8 GB", "log_path": f"{STORE}/logs/jobs/job-0001.log", "error": None,
            "result": None}


# The day a model file came to this PC, for the "newest / oldest" sort: the first file the fixture
# has on disk is 2025-01-06, each further one 47 days later; a model without its file has none.
ADDED_FIRST_MS = 1_736_121_600_000
ADDED_STEP_MS = 47 * 86_400_000


def added_ms(rows):
    """The modified time of each row's file, in the rows' order: None where the file is not there."""
    out, seen = [], 0
    for r in rows:
        if r["available"]:
            out.append(ADDED_FIRST_MS + seen * ADDED_STEP_MS)
            seen += 1
        else:
            out.append(None)
    return out


def product(rows, dashboard, *, configured=True, jobs=(), error=None, vllm=False, settings=None, demo=False):
    summaries = [{"key": r["key"], "display_name": r["display_name"], "backend": r["backend_kind"],
                  "runtime_id": RUNTIME_IDS[r["backend_kind"]],
                  "artifact": r["local_path"] or "", "model_ref": r["model_ref"], "context": r["context"],
                  "available": r["available"],
                  "fields": {"quant": r["quant"], "kv": r["kv"], **r.get(PRODUCT_FIELDS, {})},
                  "artifact_modified_ms": added}
                 for r, added in zip(rows, added_ms(rows))]
    saved = {"default_port": 8081, "gateway_auth": "token", "gateway_routing": "route"} if configured else {}
    if settings is not None:
        saved.update(settings)
    catalog_path = f"{STORE}/inference-brain.models.toml"
    return {
        "paths": {"root": STORE, "catalog": catalog_path,
                  "state": f"{STORE}/product-state.json", "credentials": f"{STORE}/credentials.json",
                  "runtimes": f"{STORE}/runtimes", "models": f"{STORE}/models", "staging": f"{STORE}/staging",
                  "downloads": f"{STORE}/downloads",
                  "logs": f"{STORE}/logs", "feeds": f"{STORE}/feeds",
                  "socket": "$XDG_RUNTIME_DIR/inference-brain/control.sock"},
        "catalog": {"toml": catalog_toml(sorted(rows, key=lambda r: r["key"] != DEMO_KEY) if demo else rows) if configured else "",
                    "settings": saved,
                    "models": summaries if configured else [], "configured": configured},
        "runtimes": runtimes(present=configured, vllm=vllm, demo=demo),
        "hardware": {"os": "linux", "architecture": "x86_64", "cpu_threads": 16, "cpu_name": CPU_NAME,
                     "memory_bytes": DEMO_RAM_MIB * MIB if demo else RAM_BYTES,
                     "gpu": [{"name": GPU_NAME, "memory_mib": DEMO_GPU_MIB if demo else GPU_MIB, "driver": DRIVER,
                              "compute_cap": "12.0"}],
                     "tools": [{"name": "git", "path": "/usr/bin/git"}, {"name": "python3", "path": "/usr/bin/python3"}],
                     "notes": []},
        "support": support(),
        "jobs": list(jobs),
        "status": dashboard["status"] if dashboard else None,
        "doctor": {"valid": configured, "checks": [{"name": "catalog", "passed": configured,
                                                    "detail": "catalog loaded" if configured else "no catalog yet"}],
                   "output": "", "issues": []} if dashboard else None,
        "last_error": error,
        "owns_supervisor": False,
        "attached_lifecycle_allowed": True,
        "autostart_enabled": False,
        "autostart_issue": None,
        "autostart_manual": None,
        # a set-up run has its catalog file; the run that is not set up has none, and the service makes none
        "catalog_state": {"state": "present"} if configured else {"state": "missing", "path": catalog_path},
        "engine_ranking": ranking(),
        "pairs": pairs(),
    }


MIB = 1024 * 1024
TOKENS_PER_KV_MIB = 64  # 16 KiB of KV cache a context token, as `launch::estimate` counts it
ENGINE_ALLOWANCE_MIB = 2048  # the CUDA context and the compute buffers, the estimate's fixed part

# The fixture's knob states: one control of every shape a screen draws — an editable number, an
# editable count, a knob a raw argument holds, one the lift refuses with its reason, and a sampling
# value that changes neither identity. The library computes the real list from the engine's table.
KNOBS = (
    ("context_per_slot", "slots", ["context"], "a whole number of at least 1 and below the context",
     {"state": "editable"}, "row"),
    ("slots", "slots", ["count"], "a whole number of at least 1", {"state": "editable"}, "row"),
    ("placement.gpu_layers", "placement", ["gpu_layers"], "a whole number, `auto` or `all`",
     {"state": "set_by_raw", "arg": "-ngl"}, "raw"),
    ("placement.offload_rules", "placement", ["tensor_overrides"], "any text",
     {"state": "locked",
      "reason": "`tensor_overrides` cannot be written in the order its options have in `args` "
                "(the first rule that matches a tensor decides): edit `args`",
      "code": "order_not_representable", "field": "tensor_overrides",
      "link": "raw-args"}, "row"),
    ("sampling.temperature", "sampling", ["temperature"], "a decimal number from 0 to 2",
     {"state": "editable"}, None),
)


def preview_of(rows, dashboard, ram_mib=RAM_BYTES // MIB):
    """The fixture's `profile_preview` of the row the scenario is about, `None` with no catalog.

    The estimate is the arithmetic the daemon publishes for a row that has never run
    (`launch::estimate`): the weights on disk, the fixed engine allowance, and 16 KiB of KV cache
    per context token at the precision the launch caches at. The fixture's rows state no cache
    type and no projector, so their cache is the f16 figure and their projector 0; a served row
    that caches at q8_0 is about half that, and one that loads a projector onto the card is
    larger by that file's size. The verdict compares the total with the synthetic card: over the
    whole card is `nofit` with the shortfall, over what is free is `tight`, else `fits`. What the
    model that runs holds counts as free, because saving an edit restarts the model and the
    restart frees it.

    `max_context` is the row's model's own ceiling, which the library reads from the GGUF
    metadata of the file the launch names. A fixture has no files, so the answer is `null`: the
    window keeps the ladder it shows when a daemon says nothing about the ceiling.

    The knob states, the command and the ladder are the SHAPES the screens draw, not a reading of a
    catalog: only the library (`desktop::preview`) computes those from a row's typed profile, its
    raw arguments and the engine's knob table. A fixture page shows every state; the truth of a real
    row comes from the command.
    """
    if not rows:
        return None
    running = (dashboard or {}).get("status", {}).get("model")
    row = next((item for item in rows if item["key"] == running), rows[0])
    held = (row.get("vram_estimate_mib") if row["key"] == running else None) or 0
    free = max(GPU_MIB - held, 0)
    card = GPU_MIB
    board = (dashboard or {}).get("gpu") or {}
    if row["key"] == running and "model_memory_mib" in board and board["model_memory_mib"] is None:
        # A board that names the model and none of its memory (`nvidia-smi` under WDDM): the library
        # reads the card as it is and counts its use less the screen reserve as the model's holding,
        # a bound (`launcher::fit::board_holding`), since a switch unloads the model.
        card, free = board["memory_total_mib"], board["memory_free_mib"]
        held = board.get("model_share_mib")
        if held is None:
            held = max(0, card - free - max(1024, card // 16))
    available = min(free + (held or 0), card)
    context = row["context"]
    kv = context // TOKENS_PER_KV_MIB
    weights = None if row["offloads_weights"] or not row["artifact_bytes"] else row["artifact_bytes"] // MIB
    engine = 0 if weights is None else ENGINE_ALLOWANCE_MIB
    projector = 0  # the fixture's rows name no projector file
    total = None if weights is None else weights + engine + kv + projector
    if total is None:
        verdict = {"state": "unknown"}
    elif total > card:
        verdict = {"state": "nofit", "shortfall_mib": total - card}
    elif total > available:
        verdict = {"state": "tight", "free_mib": available}
    else:
        verdict = {"state": "fits", "free_mib": available}
    return {
        "model": row["key"],
        # The name of the catalog text the preview was made from: a SHA-256 in hex, as
        # `profile_edit::catalog_revision` makes it. A fixture has no file, so it names the row.
        "catalog_revision": hashlib.sha256(f"fixture catalog of {row['key']}".encode()).hexdigest(),
        "engine": row["backend_kind"],
        "estimate": {"weights_mib": weights, "kv_mib": kv, "projector_mib": projector,
                     "engine_mib": engine, "other_mib": 0, "total_mib": total},
        "max_context": None,
        "gpu": {"total_mib": card, "free_mib": free, "held_by_model_mib": held},
        # The reserve every judgement of system memory keeps free (`launcher::fit::ram_margin`): 4 GiB,
        # or a twentieth of the memory where that is more.
        "ram": {"total_mib": ram_mib, "free_mib": ram_mib - 8192, "reserve_mib": max(4096, ram_mib // 20)},
        "verdict": verdict,
        "knobs": knobs_of(row, context),
        "effective_args": command_of(row),
        "precedence": [
            {"knob": "slots", "field": "context", "value": str(context), "source": "row",
             "counts": True, "note": None},
            {"knob": "placement", "field": "tensor_overrides", "value": "", "source": "raw",
             "counts": False, "note": "the row's raw arguments state a placement option that its "
                                      "typed profile states too: the raw one comes later in the command"},
        ],
        "warnings": [],
        "lift_required": None,
        "identity_change": None,
    }


def knobs_of(row, context):
    """The five fixture knobs, with the values of the row they belong to."""
    values = {"context_per_slot": str(context), "slots": str(row["effective_slots"] or 1),
              "placement.gpu_layers": "all", "sampling.temperature": None,
              "placement.offload_rules": None}
    return [{"name": name, "knob": knob, "fields": fields, "value": values[name], "source": source,
             "takes": takes, "gate": gate}
            for name, knob, fields, takes, gate, source in KNOBS]


def command_of(row):
    """The effective command, in the spans the window draws: an option with its value is one span."""
    return [
        {"text": "-m", "source": "row", "struck": False, "added": True},
        {"text": row["local_path"] or row["file"], "source": "row", "struck": False, "added": True},
        {"text": f'-c {row["context"]}', "source": "row", "struck": False, "added": True},
        {"text": "-ngl 99", "source": "raw", "struck": False, "added": False},
        {"text": "--jinja", "source": "raw", "struck": False, "added": False},
    ]


def with_host_memory(dashboard, total_mib=RAM_BYTES // MIB):
    """The `host` component beside the CPU's power: the machine's installed memory and what stands
    in use of it, as the daemon reads both from the kernel (`memory_total_mib` is `MemTotal`,
    `memory_used_mib` the total less `MemAvailable`). The model's part of the use is the board's
    `model_rss_mib`; the rest is every other program of the machine — the desktop, the browser and
    the services, the mockups' 55.1 GB. A dashboard with no board has no model in memory, so the
    machine alone is in use; a dashboard there is none of (`daemon-gone`). Where a model's resident
    part is bigger than the machine has beside those programs — the `strata` pack, 48 GiB of a 92 GB
    machine — the use is the machine full, never past it."""
    if dashboard is None:
        return dashboard
    host = dashboard.setdefault("host", {})
    board = dashboard.get("gpu") or {}
    model = board.get("model_rss_mib") if board.get("available") else None
    if board.get("name") is not None:
        board["name"] = GPU_NAME
    host["memory_total_mib"] = total_mib
    host["memory_used_mib"] = min(total_mib, HOST_OTHER_MIB + (model if model is not None else 0))
    return dashboard


def request_log_of(dashboard):
    """The `GET /telemetry/requests` body of one scenario's dashboard: the requests its telemetry
    published, newest first, with the number the daemon keeps. A scenario with no dashboard — the
    daemon that does not answer — has no read to answer with."""
    if dashboard is None:
        return None
    telemetry = dashboard.get("telemetry") or {}
    records = telemetry.get("recent_requests") or []
    return {"generation": telemetry.get("lifecycle_generation"), "kept": len(records), "requests": records}


def scenario(name, summary, dashboard, rows, *, connection="connected", hist, gate, jobs=(), error=None,
             configured=True, vllm=False, settings=None, demo=False, preview_of_row=None):
    return {
        "scenario": name,
        "summary": summary,
        "connection": connection,
        "dashboard": with_host_memory(dashboard, DEMO_RAM_MIB if demo else RAM_BYTES // MIB),
        "gateway": gate,
        "telemetry_history": hist,
        # The body of `GET /telemetry/requests`: this launch's finished requests, newest first, and
        # how many the daemon keeps of them. A fixture's launch is eight minutes old, so its ledger
        # is as long as the ring it published — the point of the read is the shape, not more hours.
        "request_history": request_log_of(dashboard),
        "product": product(rows, dashboard, configured=configured, jobs=jobs, error=error, vllm=vllm,
                           settings=settings, demo=demo),
        "preview": preview_of(rows, preview_of_row if preview_of_row is not None else dashboard,
                              DEMO_RAM_MIB if demo else RAM_BYTES // MIB),
    }


# Where the Linux fixtures' places are on the Windows PC (`product::paths`, `platform::paths`): the
# data root below %LOCALAPPDATA%, the user catalog below %APPDATA%, and the control socket below
# %ProgramData% under the hash of the user's SID. `user` is the placeholder the privacy gate allows.
WINDOWS_HOME = r"C:\Users\user"
WINDOWS_STORE = WINDOWS_HOME + r"\AppData\Local\InferenceBrain"
WINDOWS_PLACES = (
    (STORE, WINDOWS_STORE),
    ("/etc/inference-brain", WINDOWS_STORE),
    ("/var/log/inference-brain/logs", WINDOWS_STORE + r"\logs"),
    ("/etc/xdg/inference-brain", WINDOWS_HOME + r"\AppData\Roaming\inference-brain"),
    ("~", WINDOWS_HOME),
)
WINDOWS_SOCKET = r"C:\ProgramData\IB-3f2a9c1e5b7d40a8c6e2f914\control.sock"
WINDOWS_TOOLS = [{"name": "git", "path": r"C:\Program Files\Git\cmd\git.exe"},
                 {"name": "python", "path": WINDOWS_HOME + r"\AppData\Local\Programs\Python\Python311\python.exe"}]


def windows_path(text):
    """`text` with a Linux fixture place at its start as the Windows PC names it (a program gets
    its `.exe`); any other text as it is."""
    for linux, windows in WINDOWS_PLACES:
        if text == linux or text.startswith(linux + "/"):
            rest = text[len(linux):].replace("/", "\\")
            return windows + rest + (".exe" if rest.endswith(r"\bin\server") else "")
    return text


def windows_paths(value):
    if isinstance(value, dict):
        return {key: windows_paths(child) for key, child in value.items()}
    if isinstance(value, list):
        return [windows_paths(child) for child in value]
    return windows_path(value) if isinstance(value, str) else value


def gpu_only_energy(dashboard):
    """`dashboard` as a daemon without a CPU meter publishes it: the meter reads sysfs only
    (`host_power`), so on Windows `host` has the memory figures alone, the ledger names no CPU
    source, no request has a CPU-package reading and the rate and the cost rest on the GPU."""
    for key in ("cpu_power_w", "cpu_source"):
        dashboard["host"].pop(key, None)
    dashboard["energy"]["sources"]["cpu"] = None
    telemetry = dashboard["telemetry"]
    for key in ("cpu_energy_since_load_j", "cpu_active_energy_since_load_j"):
        telemetry.pop(key, None)
    for totals in (telemetry["electricity_history"], telemetry["electricity_session"]):
        totals["system"] = {"energy_j": 0.0, "output_tokens": 0, "requests": 0, "approximate_requests": 0}
    per_kwh = dashboard["energy"]["tariff"]["per_kwh"]
    gpu = telemetry["electricity_history"]["gpu"]
    wh = gpu["energy_j"] / 3600 / gpu["output_tokens"] * 1e6
    telemetry["electricity_rate"].update({"basis": "gpu", "wh_per_million_output": round(wh, 4),
                                          "cost_per_million_output": round(wh / 1000 * per_kwh, 6)})
    cost = telemetry["energy_cost_since_load"]
    cost.pop("cpu", None)
    cost.update({"total": cost["gpu"], "basis": "gpu"})
    return dashboard


def on_windows(document):
    """A scenario as the installed daemon on Windows serves it: the PC says Windows, its tools and
    places are Windows paths, the control socket is the per-user one below %ProgramData%, and the
    CPU's power is not measured."""
    document = windows_paths(document)
    document["dashboard"] = gpu_only_energy(document["dashboard"])
    product = document["product"]
    product["paths"]["socket"] = WINDOWS_SOCKET
    product["hardware"].update({"os": "windows", "tools": WINDOWS_TOOLS})
    return document


def build():
    running = renamed(load("running"))
    base_history = load("telemetry-history")
    rows = catalog_rows(running)
    first = rows[0]["key"]
    out = {}

    # `ready` is the demo PC: the model that runs is the pair the library recommends there, and it comes
    # behind the eight rows the model page tests (its preview stays the one of the first of them).
    demo_rows = rows + [demo_row(running)]
    plain = with_models(copy.deepcopy(running), rows)
    ready = with_sidecar_on_cpu(demo_dashboard(with_models(copy.deepcopy(running), demo_rows)))
    out["ready"] = scenario("ready", "The model runs; nine models in the catalog, one downloading.", ready, demo_rows,
                            hist=history(base_history, wander=True), gate=gateway(), jobs=[download_job(rows)],
                            demo=True, preview_of_row=plain)

    loading = with_models(renamed(load("loading")), rows)
    out["loading"] = scenario("loading", "A model is being loaded; the engine reports how far.", loading, rows,
                              hist=empty_history(base_history), gate=gateway())

    restoring = with_models(renamed(load("loading")), rows)
    restoring["status"]["startup"].update({"state": "restoring_cache", "main_loop_ms": 6000})
    restoring["status"]["startup"]["prompt_cache"] = {"state": "restoring", "bytes": 1048576, "duration_ms": 0,
                                                       "detail": None}
    restoring["status"]["transition"]["phase"] = "restoring_cache"
    restoring["transition"]["phase"] = "restoring_cache"
    out["restoring"] = scenario("restoring", "The model is up and its conversation memory is being restored.",
                                restoring, rows, hist=empty_history(base_history), gate=gateway())

    sleeping = with_models(renamed(load("idle")), rows)
    sleeping["status"]["hibernation"].update({
        "policy": {"enabled": True, "idle_minutes": 10, "max_contexts": 4, "max_cache_bytes": 68719476736,
                   "unsupported_backend": "unload"},
        "state": "sleeping", "remembered_model": first, "public_port": 8081, "restore_mode": "native_cache",
        "conversation_kept": True, "idle_ms": 600000, "cache_usage": {"contexts": 2, "bytes": 2147483648, "error": None,
                                           "enforcement": "enforced"}})
    out["sleeping"] = scenario("sleeping", "The model is asleep to free the GPU; its memory is saved.", sleeping,
                               rows, hist=empty_history(base_history), gate=gateway())

    lease = with_models(renamed(load("lent")), rows)
    # The daemon marks the processes that belong to a lease holder (`gpu.processes[].lease_holder`);
    # here the holder's own process holds the memory.
    for process in lease["gpu"]["processes"]:
        if process["pid"] == lease["status"]["lease"]["holders"][0]["pid"]:
            process["lease_holder"] = lease["status"]["lease"]["holders"][0]["holder"]
    # The lease began with a model loaded: the daemon names the model the end of the last lease brings
    # back (`status.lease.restores`). The borrower scenario began with none loaded and names none.
    lease["status"]["lease"]["restores"] = lease["status"].get("model") or first
    out["lease"] = scenario("lease", "The GPU is lent to another program.", lease, rows,
                            hist=empty_history(base_history), gate=gateway())

    out["borrower"] = scenario(
        "borrower",
        "The GPU is lent to a coordinator whose children hold the memory; the last model asked for is not loaded.",
        borrowed(with_models(renamed(load("lent")), rows)), rows, hist=empty_history(base_history), gate=gateway())

    failed = with_models(renamed(load("crashed")), rows)
    out["failed"] = scenario("failed", "The model stopped unexpectedly and stayed stopped.", failed, rows,
                             hist=empty_history(base_history), gate=gateway())

    notel_rows = copy.deepcopy(rows)
    notel_rows[2].update({"availability": "available", "available": True, "backend_executable": True,
                          "backend_program": f"{STORE}/runtimes/vllm/bin/server"})
    notel = json.loads(json.dumps(renamed(load("running-gateway-only"))).replace(first, notel_rows[2]["key"]))
    notel = with_models(notel, notel_rows)
    notel["status"]["backend"] = "vLLM"
    notel["runtime"]["primary"]["backend"] = "vLLM"
    out["notel"] = scenario("notel", "An engine that reports no request figures; only the public port counts.",
                            notel, notel_rows, hist=history(base_history, silent=True), gate=gateway(), vllm=True)

    empty = with_models(renamed(load("idle")), [], roles=False)
    empty["events"] = {"events": []}
    for part in (empty["status"]["transition"], empty["transition"]):
        part.update({"requested_model": None, "active_model": None, "action": None})
    empty["status"]["fallback_model"] = ""
    out["empty"] = scenario("empty", "Not set up: no catalog, no engine, no model.", empty, [],
                            hist=empty_history(base_history), gate=gateway(), configured=False)

    gone = None
    out["daemon-gone"] = scenario("daemon-gone", "The daemon does not answer.", gone, rows, connection="gone",
                                  hist=None, gate=None, error="The control socket does not answer.")

    stopped = with_models(renamed(load("idle")), rows)
    out["stopped-by-user"] = scenario("stopped-by-user", "The model was stopped on purpose; the daemon runs.",
                                      stopped, rows, hist=empty_history(base_history), gate=gateway())

    # UI7, owner feedback F7: where a model's weights really stand. `strata` runs a pack that keeps
    # 29 GiB on the card, holds 48 GiB resident in system memory, and streams the last 8 GiB of its
    # 85 GiB file from the disk when the engine asks for it. `resident` runs a GGUF whole on the
    # card: nothing is streamed, so a client that draws the disk row leaves it out.
    #
    # Task AA4: the same strata board answers the kernel's own two figures beside that — 46 GiB of
    # the pack mapped, 12.4 GiB of it not in RAM now — which is what the memory card's disk row
    # draws when the daemon can read them. `resident` keeps both keys `null`: its row is drawn from
    # the arithmetic of the file's size, and for a model whole on the card that is nothing.
    spread_rows = copy.deepcopy(rows)
    pack = next(row for row in spread_rows if row["engine_family"] == "strata")
    pack["artifact_bytes"] = round(85.0 * GIB)
    pack[LAUNCH_PLAN].update({"dense_mib": round(12.0 * GIB) // MIB, "expert_mib": round(73.0 * GIB) // MIB})
    strata = json.loads(json.dumps(renamed(load("running"))).replace(first, pack["key"]))
    strata["gpu"] = spread_board(strata["gpu"], 30_720, 29_696, 49_152)
    strata["gpu"] = mapped_board(strata["gpu"], round(46.0 * GIB / MIB), round(12.4 * GIB / MIB))
    strata["status"]["backend"] = pack["backend"]
    strata["runtime"]["primary"]["backend"] = pack["backend"]
    # The figures of the model that runs come from the engine that runs it (T-094).
    strata["status"]["request_telemetry"]["source"] = TELEMETRY[pack["backend_kind"]]["source"]
    out["strata"] = scenario(
        "strata",
        "A Strata pack runs: part on the card, most in system memory, the rest streamed from the disk.",
        with_models(strata, spread_rows), spread_rows, hist=history(base_history), gate=gateway())

    # The owner's Windows PC after "Set up and start", as the installed daemon serves it there: the
    # pair the setup wrote (Swift 1.5 IQ3_S on Strata) runs, beside a small GGUF registered from a
    # file the person chose, which the window names after its file and states no repository for.
    # `nvidia-smi` under WDDM names the engine's pid and no memory of it, no process list and nothing
    # of the model's system memory, while the engine fills the card with its expert cache on purpose
    # (30.1 of 31.8 GB), and no role is assigned. The fixtures used to judge only boards that
    # attribute the model's memory, and the installed app showed every row "not rated" and the
    # sidebar "tight" on this board.
    windows_rows = [demo_row(running), registered_row(running)]
    wddm = copy.deepcopy(running)
    board = wddm["gpu"]
    board.update({"memory_total_mib": DEMO_GPU_MIB, "memory_used_mib": 30_822,
                  "memory_free_mib": DEMO_GPU_MIB - 30_822, "model_memory_mib": None, "model_rss_mib": None,
                  # The daemon attributes the share the launch's load took (`gpu::model_share`).
                  "model_share_mib": 28_500, "model_share_source": "load_rise",
                  "model_ram_share_mib": 25_000, "model_ram_share_source": "load_rise"})
    board.pop("processes", None)
    wddm = demo_dashboard(with_models(wddm, windows_rows))
    wddm["models"]["roles"] = {}
    for part in (wddm["status"], wddm["runtime"]["primary"]):
        part["backend"] = "strata"
    out["windows"] = on_windows(scenario(
        "windows",
        "Windows after the setup: the pair runs, the board names the engine and attributes no memory to it.",
        wddm, windows_rows, hist=history(base_history), gate=gateway(), demo=True))
    # The native run's page file has a fixed size and is too small for the pack (the pair's caution in
    # `api/fixturePairs.ts`), so the daemon marks the pair's row (`launcher::fit::pack::commit_tight`):
    # the need is more than Windows can still grant. A GGUF row, and a row on a PC whose page file
    # Windows manages, never carries it.
    for row in out["windows"]["dashboard"]["models"]["models"]:
        if row["key"] == DEMO_KEY:
            row["fit"]["commit_tight"] = {"needs_mib": 78592, "free_mib": 75776}

    whole = copy.deepcopy(running)
    whole["gpu"] = spread_board(whole["gpu"], 23_552, 22_528, 2_048)
    out["resident"] = scenario(
        "resident",
        "A GGUF model stands whole on the card: the model is not in system memory and nothing streams from the disk.",
        with_models(whole, rows), rows, hist=history(base_history), gate=gateway())

    many = with_models(copy.deepcopy(running), many_rows(running, 150))
    out["many-models"] = scenario("many-models", "A catalog of 150 models.", many, many["models"]["models"],
                                  hist=history(base_history), gate=gateway())

    # AR2: the model card archive. The machine of `ready` — a model runs, the approval sidecar runs a
    # small one — and the archive beside it: three archived cards (one with a recorded origin, one
    # with none, one whose file a live card shares), two live cards of one file, a card whose file
    # lies outside the model folder, a card whose hint names a Hugging Face repository, and two cards
    # whose file is missing, the rows the strict check names and the diagnostics archives at once.
    archive_rows = archived_rows(running)
    archived = with_sidecar_on_cpu(with_models(copy.deepcopy(running), archive_rows))
    # The default model of this catalog is a row that **has** its file: the two rows whose file is
    # missing are the ones the diagnostics archives, and the archive refuses a row the catalog starts.
    archived["models"]["default_model"] = "aster-35b-a3b"
    archived["status"]["fallback_model"] = "borealis-27b"
    out["archived"] = scenario(
        "archived",
        "The model runs; the catalog holds archived cards, shared files and missing files.",
        archived, archive_rows, hist=history(base_history, wander=True), gate=gateway(),
        settings={"model_dir": "~/models", "default_model": "aster-35b-a3b", "fallback_model": "borealis-27b"})
    return out


def render(document):
    return json.dumps(document, indent=1, ensure_ascii=False) + "\n"


def shown(path):
    """`path` relative to the repository when it is inside it."""
    try:
        return path.relative_to(ROOT)
    except ValueError:
        return path


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[0])
    parser.add_argument("--check", action="store_true", help="fail when a file differs, is missing or extra")
    args = parser.parse_args()
    wanted = {f"{name}.json": render(document) for name, document in build().items()}
    problems = []
    for filename, text in wanted.items():
        path = OUT / filename
        if args.check:
            if not path.is_file() or path.read_text(encoding="utf-8") != text:
                problems.append(f"{shown(path)} differs from the generator")
        else:
            OUT.mkdir(parents=True, exist_ok=True)
            path.write_text(text, encoding="utf-8")
    if args.check:
        extra = sorted(p.name for p in OUT.glob("*.json") if p.name not in wanted) if OUT.is_dir() else []
        problems += [f"{shown(OUT)}/{name} is not written by the generator" for name in extra]
        for problem in problems:
            print(problem, file=sys.stderr)
        if problems:
            print("run: python3 scripts/generate-desktop-scenarios.py", file=sys.stderr)
            sys.exit(1)
        print(f"{len(wanted)} scenarios match the generator")


if __name__ == "__main__":
    main()
