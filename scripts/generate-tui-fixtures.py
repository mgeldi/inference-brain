#!/usr/bin/env python3
"""Generate deterministic synthetic dashboard fixtures, never measured telemetry.

Run `python scripts/generate-tui-fixtures.py` to refresh the checked-in JSON, or
add `--check` to verify reproducibility without writes. No backend, daemon,
GPU, clock, random input or existing fixture data is consulted. The invented
clock is 2030-01-01 12:00 UTC; the trace alternates prefill, decode and idle,
with explicit delayed-utilization and missing-power samples for UI coverage.
"""

import argparse
from copy import deepcopy
import json
from math import ceil, floor
from pathlib import Path

NOW_MS = 1_893_499_200_000
MODEL = "example-27b-awq"
PID = 4242
# The process start time the daemon reads from the system, in the system's own ticks.
PID_START_TIME = 98_765_432
GENERATION = 3
ROOT = Path(__file__).resolve().parents[1]
# Static catalog metadata exercises different backend/availability states.
MODEL_CONFIG = json.loads(r'''
[
  {
    "key": "example-27b-awq",
    "display_name": "Example 27B AWQ · 262k",
    "file": "Example-27B-AWQ/example-27b-awq.gguf",
    "model_ref": null,
    "alias": "example-27b-awq,example-27b",
    "purpose": "long-context",
    "context": 262144,
    "quant": "AWQ",
    "kv": "K=q8_0,V=q8_0,draft K=q8_0,V=q8_0",
    "backend": "raw llama.cpp checkpoints draft-dflash2",
    "backend_kind": "llama-cpp",
    "backend_runtime": "llama-cpp-checkpoints",
    "backend_program": "/opt/inference/llama-cpp-checkpoints/bin/llama-server",
    "hint": "Synthetic model configuration for dashboard regression tests.",
    "traits": [
      "high-throughput",
      "long-context"
    ],
    "capabilities": [
      "coding",
      "reasoning",
      "vision"
    ],
    "routing_status": "qualified",
    "preferred_roles": [
      "implementer"
    ],
    "task_horizons": [
      "medium",
      "long"
    ],
    "architecture": "dense",
    "active_parameters_b": 27,
    "speed_tier": "very-fast",
    "availability": "available",
    "available": true,
    "artifact_available": true,
    "backend_executable": true,
    "local_path": "/models/Example-27B-AWQ/example-27b-awq.gguf"
  },
  {
    "key": "example-27b-mtp",
    "display_name": "Example 27B MTP5 · 200k",
    "file": "Example-27B-MTP/example-27b-mtp5-q5.gguf",
    "model_ref": null,
    "alias": "example-27b-mtp",
    "purpose": "speed-mtp5",
    "context": 200000,
    "quant": "Q5_K+MTP",
    "kv": "K=q8_0,V=turbo3,draft K=q8_0,V=turbo3",
    "backend": "raw llama.cpp native draft-mtp",
    "backend_kind": "llama-cpp",
    "backend_runtime": "llama-cpp",
    "backend_program": "/opt/inference/llama-cpp/bin/llama-server",
    "hint": "Synthetic model configuration for dashboard regression tests.",
    "traits": [
      "high-throughput"
    ],
    "capabilities": [
      "coding",
      "reasoning"
    ],
    "routing_status": "qualified",
    "preferred_roles": [
      "implementer"
    ],
    "task_horizons": [
      "medium",
      "long"
    ],
    "architecture": "dense",
    "active_parameters_b": 27,
    "speed_tier": "fast",
    "availability": "available",
    "available": true,
    "artifact_available": true,
    "backend_executable": true,
    "local_path": "/models/Example-27B-MTP/example-27b-mtp5-q5.gguf"
  },
  {
    "key": "example-flash-262k",
    "display_name": "Example Flash · IQ4 · 262k · Vision",
    "file": "Example-Flash-IQ4/example-flash-iq4-xs.gguf",
    "model_ref": null,
    "alias": "example-flash-262k,example-flash",
    "purpose": "flash-full-context",
    "context": 262144,
    "quant": "IQ4_XS",
    "kv": "K=q8_0,V=q8_0",
    "backend": "raw llama.cpp checkpoints",
    "backend_kind": "llama-cpp",
    "backend_runtime": "llama-cpp-checkpoints",
    "backend_program": "/opt/inference/llama-cpp-checkpoints/bin/llama-server",
    "hint": "Synthetic model configuration for dashboard regression tests.",
    "traits": [
      "high-throughput",
      "long-context"
    ],
    "capabilities": [
      "coding",
      "reasoning",
      "vision"
    ],
    "routing_status": "experimental",
    "preferred_roles": [
      "implementer"
    ],
    "task_horizons": [
      "medium",
      "long"
    ],
    "architecture": "moe",
    "active_parameters_b": 6,
    "speed_tier": "very-fast",
    "availability": "available",
    "available": true,
    "artifact_available": true,
    "backend_executable": true,
    "local_path": "/models/Example-Flash-IQ4/example-flash-iq4-xs.gguf"
  },
  {
    "key": "example-35b-a3b",
    "display_name": "Example 35B-A3B · APEX-MTP · 128k",
    "file": "Example-35B-A3B/example-35b-a3b-apex-mtp.gguf",
    "model_ref": null,
    "alias": "example-35b-a3b,example-fallback",
    "purpose": "35b-fallback-default",
    "context": 131072,
    "quant": "APEX-MTP",
    "kv": "K=q8_0,V=q8_0,draft K=q8_0,V=q8_0",
    "backend": "raw llama.cpp checkpoints moe draft-mtp",
    "backend_kind": "llama-cpp",
    "backend_runtime": "llama-cpp-checkpoints",
    "backend_program": "/opt/inference/llama-cpp-checkpoints/bin/llama-server",
    "hint": "Synthetic model configuration for dashboard regression tests.",
    "traits": [
      "high-throughput"
    ],
    "capabilities": [
      "coding",
      "reasoning",
      "vision"
    ],
    "routing_status": "qualified",
    "preferred_roles": [
      "scout",
      "implementer"
    ],
    "task_horizons": [
      "short",
      "medium"
    ],
    "architecture": "moe",
    "active_parameters_b": 3,
    "speed_tier": "very-fast",
    "availability": "available",
    "available": true,
    "artifact_available": true,
    "backend_executable": true,
    "local_path": "/models/Example-35B-A3B/example-35b-a3b-apex-mtp.gguf"
  },
  {
    "key": "example-27b-vllm",
    "display_name": "Example 27B · AWQ · vLLM · 128k",
    "file": "example-27b-awq-vllm",
    "model_ref": "example-org/example-27b-awq",
    "alias": "example-27b-vllm",
    "purpose": "vllm-remote-quality",
    "context": 131072,
    "quant": "AWQ",
    "kv": "fp8",
    "backend": "vLLM AWQ",
    "backend_kind": "vllm",
    "backend_runtime": "vllm",
    "backend_program": "/opt/inference/vllm/bin/vllm",
    "hint": "Synthetic model configuration for dashboard regression tests.",
    "traits": [],
    "capabilities": [
      "coding",
      "reasoning"
    ],
    "routing_status": "experimental",
    "preferred_roles": [
      "implementer"
    ],
    "task_horizons": [
      "medium"
    ],
    "architecture": "dense",
    "active_parameters_b": 27,
    "speed_tier": "medium",
    "availability": "remote",
    "available": true,
    "artifact_available": true,
    "backend_executable": true,
    "local_path": null
  },
  {
    "key": "example-27b-nvfp4-mtp",
    "display_name": "Example 27B NVFP4 · MTP · 262k",
    "file": "Example-27B-NVFP4-MTP/example-27b-nvfp4-mtp.gguf",
    "model_ref": null,
    "alias": "example-27b-nvfp4-mtp",
    "purpose": "native-nvfp4-mtp-speed",
    "context": 262144,
    "quant": "NVFP4+MTP",
    "kv": "K=q8_0,V=turbo3,draft K=q8_0,V=turbo3",
    "backend": "raw llama.cpp native nvfp4 draft-mtp",
    "backend_kind": "llama-cpp",
    "backend_runtime": "llama-cpp",
    "backend_program": "/opt/inference/llama-cpp/bin/llama-server",
    "hint": "Synthetic model configuration for dashboard regression tests.",
    "traits": [
      "high-throughput"
    ],
    "capabilities": [
      "coding",
      "reasoning",
      "vision"
    ],
    "routing_status": "qualified",
    "preferred_roles": [
      "implementer"
    ],
    "task_horizons": [
      "medium",
      "long"
    ],
    "architecture": "dense",
    "active_parameters_b": 27,
    "speed_tier": "fast",
    "availability": "missing",
    "available": false,
    "artifact_available": false,
    "backend_executable": true,
    "local_path": "/models/Example-27B-NVFP4-MTP/example-27b-nvfp4-mtp.gguf"
  },
  {
    "key": "example-40b-iq4",
    "display_name": "Example 40B · IQ4_NL · 192k",
    "file": "Example-40B-IQ4/example-40b-iq4-nl.gguf",
    "model_ref": null,
    "alias": "example-40b-iq4",
    "purpose": "long-context",
    "context": 196608,
    "quant": "IQ4_NL",
    "kv": "K=q8_0,V=turbo3",
    "backend": "raw llama.cpp native",
    "backend_kind": "llama-cpp",
    "backend_runtime": "llama-cpp",
    "backend_program": "/opt/inference/llama-cpp/bin/llama-server",
    "hint": "Synthetic model configuration for dashboard regression tests.",
    "traits": [
      "long-context"
    ],
    "capabilities": [
      "coding",
      "reasoning"
    ],
    "routing_status": "experimental",
    "preferred_roles": [
      "implementer"
    ],
    "task_horizons": [
      "long"
    ],
    "architecture": "dense",
    "active_parameters_b": 40,
    "speed_tier": "slow",
    "availability": "missing",
    "available": false,
    "artifact_available": false,
    "backend_executable": true,
    "local_path": "/models/Example-40B-IQ4/example-40b-iq4-nl.gguf"
  },
  {
    "key": "example-flash-128k-turbo",
    "display_name": "Example Flash · 128k · TurboQuant",
    "file": "Example-Flash-IQ4/example-flash-iq4-xs.gguf",
    "model_ref": null,
    "alias": "example-flash-128k-turbo",
    "purpose": "flash-128k",
    "context": 131072,
    "quant": "IQ4_XS",
    "kv": "K=q8_0,V=turbo4",
    "backend": "raw llama.cpp turboquant",
    "backend_kind": "llama-cpp",
    "backend_runtime": "llama-cpp",
    "backend_program": "/opt/inference/llama-cpp/bin/llama-server",
    "hint": "Synthetic model configuration for dashboard regression tests.",
    "traits": [
      "high-throughput"
    ],
    "capabilities": [
      "coding",
      "reasoning"
    ],
    "routing_status": "experimental",
    "preferred_roles": [
      "scout"
    ],
    "task_horizons": [
      "short"
    ],
    "architecture": "moe",
    "active_parameters_b": 6,
    "speed_tier": "very-fast",
    "availability": "missing",
    "available": false,
    "artifact_available": false,
    "backend_executable": true,
    "local_path": "/models/Example-Flash-IQ4/example-flash-iq4-xs.gguf"
  }
]
''')


def model_rows(native=False):
    rows = deepcopy(MODEL_CONFIG)
    for i, row in enumerate(rows):
        kind = "ninfer" if native and i < 2 else row["backend_kind"]
        row["backend_kind"] = kind
        # The engine the kind runs; PolyStrata keeps its kind and is the strata family.
        row["engine_family"] = "strata" if kind == "polystrata" else kind
        # Keys the daemon always serves. None and False are what an older fixture meant by their absence.
        row.update(parallel_slots=None, slot_context=None, artifact_bytes=None, offloads_weights=False,
                   vram_estimate_mib=None, effective_slots=None, slot_policy=None,
                   prompt_cache_enabled=False)
        # Whether the default launch reads images: no row of the fixtures names a projector or a flag
        # for it, so an engine that can be told to says `False`, and one that decides by the model `None`.
        row["vision"] = None if kind in ("vllm", "freetoken") else False
        # The `fit` the control plane writes per row (T-09G): these rows publish no weights and no
        # estimate, so the verdict is `unknown` with no parts. The card the verdicts were judged
        # against stands once in the list (`fit_machine`, written with the roles below). Keys the
        # daemon's type writes, values a fixture invents.
        row["fit"] = dict(verdict="unknown", split=None)
        # The mode table of a row that has runtime modes. The words are a model family's names, which
        # a fixture never carries (fixtures_name_no_real_model_path_or_person), so every row has none.
        row["runtime_mode_profile"] = None
        if native and i < 2:
            row["backend"] = "NInfer synthetic draft"
            row["backend_runtime"] = "ninfer"
            row["backend_program"] = "/opt/inference/ninfer/ninfer-serve"
        status = "measured" if i < 4 else "unavailable" if i == 4 else "profile-changed" if i == 6 else "unmeasured"
        history = None
        if status == "measured":
            prompt, decode = (2048, 1536, 1024, 4096)[i], (128, 96, 80, 112)[i]
            history = dict(prompt_tps=prompt, decode_tps=decode, prompt_tokens=prompt * 100,
                           decode_tokens=decode * 100, prompt_seconds=100.0, decode_seconds=100.0,
                           sessions=1 + i, last_used_ms=NOW_MS - i * 60_000)
        row["performance_history"] = dict(
            model=row["key"], status=status,
            profile=dict(id=f"{i + 1:032x}", label=f"{kind} · ctx {row['context']} · synthetic profile {i + 1}",
                         source="active" if i == 0 else "configured-default"),
            history=history, peak_vram_mib=((16384, 32768, 14336, 12288, 24576)[i] if i < 5 else None),
            electricity=None,
            other_profiles=(1 if i == 0 else 2 if i == 6 else 0),
            error=(dict(code="telemetry_unsupported_backend", message="This backend does not expose supported speed measurements.") if i == 4 else None))
    return {"default_model": "example-35b-a3b", "models": rows,
            "history_persistence": dict(status="writable",path="/var/log/inference-brain/logs/telemetry/model-speeds.json",
                                        last_saved_ms=NOW_MS-5000,dirty=False,error=None),
            # The catalog's `[roles]` table (BC-09): one role that asks a mode of its model, one
            # that names a model alone. Synthetic names, as every other value of these fixtures.
            "roles": {"coder": dict(model="example-35b-a3b", mode="thinking"),
                      "chat": dict(model="example-27b-awq", mode=None)},
            # The card the rows' verdicts were judged against (T-09G), stated once for the list. The
            # rows publish no weights, so no card is named: every figure is `null`, as the daemon
            # writes a figure its host did not report.
            "fit_machine": no_card()}


def no_card():
    """The `fit_machine` object of a daemon whose host reported no card figure (T-09G): every
    figure `null`. It stands in the model list and, since T-09G2, beside `gpu` in the dashboard."""
    return dict(gpu_budget_mib=None, gpu_total_mib=None, gpu_held_by_model_mib=None)


def history():
    samples=[]
    prompt_s, decode_s, generated, energy_mj = 0.0, 2.0, 256, 0
    for i in range(720):
        phase=(i + 3) % 12
        prefill=phase in (0, 1)
        decode=phase in (2, 3, 4, 5)
        power=120.0 if prefill else 180.0 if decode else 30.0
        if i:
            prompt_s += 5.0 if prefill else 0.0
            decode_s += 5.0 if decode else 0.0
            generated += 640 if decode else 0
            energy_mj += int(power * 5000)
        samples.append(dict(t_ms=NOW_MS - (719 - i) * 5000,
                            prompt_tps=2048.0 if prefill else 0.0,
                            decode_tps=128.0 if decode else 0.0,
                            prompt_s=prompt_s, decode_s=decode_s,
                            gpu_util=(0 if phase == 4 else 96 if phase == 11 else 80 if prefill or decode else 0),
                            power_w=None if i in (30, 300, 600) else power,
                            energy_mj=energy_mj, generated=generated))
    return dict(interval_ms=5000, generation=GENERATION, samples=samples)


# The prompt is read at 5,200 tokens per second: `prompt_ms` is the engine's own time of reading
# the new part of the prompt, which is what a prefill speed divides those tokens by.
PREFILL_TPS = 5_200.0


def requests(native=False, count=32):
    """The launch's finished requests, newest first: `count` of them, 15 seconds apart. The first
    32 are the ring the daemon publishes with every poll; the rest is the ledger of the last hour
    (`src/request_history.rs`), which a speed figure of a longer range reads."""
    rows=[]
    for i in range(count):
        # The ring's 32 requests are the fixture's own spread; the ledger of the hour cycles it, so
        # a range over the hour reads the same depth and the same new parts, not a growing prompt.
        prompt=2048 + 128 * (i % 32)
        output=0 if i == 9 else 64 + 16 * (i % 4)
        ttft=100 + 20 * (i % 5) if output else None
        rate=128.0 if output else None
        duration=ceil((ttft or 200) + output / (rate or 1) * 1000) + 100
        if not native and output and i in (4, 17, 23):
            ttft=None
        row = dict(ended_ms=NOW_MS - 60_000 - i * 15_000, prompt_tokens=prompt,
                   cached_tokens=prompt * 3 // 4, output_tokens=output, ttft_ms=ttft,
                   decode_tps=rate, duration_ms=duration, approximate=not native)
        if native:
            # The engine times the reading of each request's prompt; an engine whose requests the
            # plane infers from its slots has no such figure and leaves the key away.
            row["prompt_ms"] = round(prompt // 4 / PREFILL_TPS * 1000, 1)
        rows.append(row)
    return rows


def recent_requests(native=False):
    return requests(native, 32)


def request_log(native=False, count=240):
    """The body of `GET /telemetry/requests`: the launch's finished requests, newest first,
    and how many the daemon keeps of them."""
    rows = requests(native, count)
    return dict(generation=GENERATION, kept=len(rows), requests=rows)


def request_history(native=False):
    return requests(native, 240)


def electricity(generated, gpu_j, cpu_j):
    return dict(gpu=dict(energy_j=gpu_j, output_tokens=generated, requests=32, approximate_requests=0),
                system=dict(energy_j=gpu_j + cpu_j, output_tokens=generated, requests=32, approximate_requests=0),
                reported_output_tokens=generated, observed_requests=32)


# The tariff of the running fixtures: the daemon's `energy.tariff` and the price the rates below
# are worked out at. Invented, like every figure here.
PRICE = dict(per_kwh=0.32, currency="EUR")


def electricity_rate(totals):
    """What `energy::rate::rate_of` makes of a model's evidence at `PRICE` (the daemon's figures)."""
    gpu_only = totals["system"]["output_tokens"] == 0
    measured = totals["gpu"] if gpu_only else totals["system"]
    if measured["output_tokens"] == 0:
        return None
    wh = measured["energy_j"] / 3600 / measured["output_tokens"] * 1e6
    rate = dict(basis="gpu" if gpu_only else "cpu_and_gpu", wh_per_million_output=round(wh, 4),
                cost_per_million_output=round(wh / 1000 * PRICE["per_kwh"], 6), currency=PRICE["currency"])
    if measured["output_tokens"] < totals["reported_output_tokens"] or measured["requests"] < totals["observed_requests"]:
        share = min(measured["output_tokens"] / max(totals["reported_output_tokens"], 1),
                    measured["requests"] / max(totals["observed_requests"], 1))
        rate["measured_pct"] = min(floor(share * 100), 99)
    rate.update(approximate=measured["approximate_requests"] > 0, requests=measured["requests"],
                output_tokens=measured["output_tokens"],
                few=measured["requests"] < 5 or measured["output_tokens"] < 5000)
    return rate


def priced(t):
    """Adds the keys the daemon prices into a launch's telemetry: `electricity_rate` and `energy_cost_since_load`."""
    evidence = t.get("electricity_history") or t.get("electricity_session")
    rate = electricity_rate(evidence) if evidence else None
    t.pop("electricity_rate", None)
    t.pop("energy_cost_since_load", None)
    if rate:
        t["electricity_rate"] = rate
    if "energy_since_load_j" in t:
        gpu_j, cpu_j = t["energy_since_load_j"], t.get("cpu_energy_since_load_j")
        cost = lambda joules: round(joules / 3_600_000 * PRICE["per_kwh"], 6)
        t["energy_cost_since_load"] = dict(total=cost(gpu_j + (cpu_j or 0.0)), gpu=cost(gpu_j),
                                           **({"cpu": cost(cpu_j)} if cpu_j is not None else {}),
                                           currency=PRICE["currency"], basis="cpu_and_gpu" if cpu_j is not None else "gpu")
    return t


def telemetry(trace, native=False):
    first,last=trace["samples"][0],trace["samples"][-1]
    seconds=(last["t_ms"]-first["t_ms"])/1000
    prefill=last["prompt_s"]-first["prompt_s"]
    decode=last["decode_s"]-first["decode_s"]
    generated=last["generated"] - (64 if native else 0)
    evaluated=int(last["prompt_s"] * 2048)
    active_j=prefill * 120 + decode * 180
    cpu_active_j=(prefill + decode)*20
    decode_seconds=last["decode_s"] - (0.5 if native else 0)
    return priced(dict(available=True, stale=False, source="ninfer-request-log" if native else "llama-cpp-metrics",
                model=MODEL, pid=PID, lifecycle_generation=GENERATION, uptime_ms=3_600_000,
                current=dict(phase="decode" if native else "processing", processing_requests=1, queued_requests=0,
                             prompt_tps=None, decode_tps=128.0 if native else None),
                totals=dict(evaluated_prompt_tokens=evaluated, cached_prompt_tokens=evaluated*3,
                            generated_tokens=generated, decode_work_tokens=generated-(32 if native else 0),
                            prompt_seconds=last["prompt_s"], decode_seconds=decode_seconds,
                            context_peak_tokens=8192, drafted_tokens=generated*2, accepted_draft_tokens=generated,
                            draft_backend="dflash2" if native else None),
                averages=dict(prompt_tps=2048.0, decode_tps=128.0, cache_reuse_ratio=0.75, mtp_acceptance_ratio=0.5),
                recent_requests=recent_requests(native),
                window_1h=dict(seconds=seconds, prefill_pct=round(prefill*100/seconds, 3),
                               decode_pct=round(decode*100/seconds,3), idle_pct=round(100-(prefill+decode)*100/seconds,3),
                               energy_j=last["energy_mj"]/1000, generated=last["generated"]-first["generated"]),
                energy_since_load_j=last["energy_mj"]/1000, cpu_energy_since_load_j=72_000.0,
                electricity_history=electricity(generated,active_j,cpu_active_j),
                electricity_session=electricity(generated,active_j,cpu_active_j),
                active_energy_since_load_j=active_j, cpu_active_energy_since_load_j=cpu_active_j,
                active_seconds_since_load=prefill+decode, error=None))


def gpu(energy_mj=0, model_mib=16384, active=True, rss_mib=2048):
    others=[dict(pid=100+i, name=name, used_mib=mib, is_model=False)
            for i,(name,mib) in enumerate((("compositor",512),("browser-gpu",256),("shell",256)))]
    processes=([dict(pid=PID, name="model-server", used_mib=model_mib, is_model=True)] if model_mib is not None else []) + others
    used=(model_mib or 0)+1024
    return dict(available=True,cached=True,index=0,name="Synthetic test GPU",gpu_utilization_pct=80 if active else 0,
                memory_utilization_pct=50 if active else 0,memory_total_mib=32768,memory_used_mib=used,
                memory_free_mib=32768-used,temperature_c=50 if active else 35,power_draw_w=180.0 if active else 30.0,
                power_limit_w=200.0,model_pid=PID if model_mib is not None else None,model_memory_mib=model_mib,
                model_rss_mib=rss_mib if model_mib is not None else None,
                # Task AA4: the two figures of the model's mapped files, read of the kernel's `smaps`
                # for the model's own directory. A synthetic fixture has no model file to map, so the
                # daemon's honest answer for it is `null` — and the key stands in the document.
                model_mapped_mib=None,model_disk_only_mib=None,
                approval_pid=None,approval_memory_mib=None,graphics_clock_mhz=1500,memory_clock_mhz=8000,
                throttle=["power_cap"] if active else ["idle"],energy_mj=energy_mj,processes=processes)


NOT_READ_REASON=("Inference Brain does not read this engine's request figures yet; "
                 "only the public port's own request counts exist.")


def request_telemetry(model=MODEL, source="llama-cpp-metrics", gap=None, **counts):
    """The status key of what the engine's kind declares and the public port counted."""
    gateway=dict(started=0,finished=0,failed=0,in_flight=0,usage_answers=0,prompt_tokens=0,
                 completion_tokens=0,started_1m=0,started_10m=0,started_1h=0)
    gateway.update(counts)
    return dict(model=model,source=source,gap=gap,gateway=gateway)


def event(i, at, kind, message, model=None, pid=None, severity="info", duration=None):
    return dict(id=i,timestamp_ms=at,kind=kind,severity=severity,message=message,
                model=model,pid=pid,duration_ms=duration)


def base(trace,native=False):
    # The catalog files the daemon runs on (T-09D): `GET /status` names them, so a client that
    # attached to a daemon it did not start edits that daemon's catalog. Synthetic paths only.
    config=dict(generation=2,last_error=None,pending=False,
                catalog_path="/etc/inference-brain/inference-brain.models.toml",
                local_config_path="/etc/inference-brain/inference-brain.local.toml",
                user_catalog_path="/etc/xdg/inference-brain/catalog.toml")
    transition=dict(generation=GENERATION,phase="ready",requested_model=MODEL,active_model=MODEL,
                    error=None,state="idle",action=MODEL)
    backend="NInfer synthetic draft" if native else "raw llama.cpp checkpoints draft-dflash2"
    startup=dict(state="ready",elapsed_ms=8000,main_loop_ms=None if native else 6000,
                 slots_idle_ms=None if native else 8000,ready_ms=8000,
                 last_marker="ninfer /health ready" if native else "srv  update_slots: all slots are idle",
                 last_error=None,deadline_exceeded=False,
                 prompt_cache=None if native else dict(state="restored",bytes=1048576,duration_ms=100,detail=None))
    hibernation=dict(policy=dict(enabled=False,idle_minutes=10,max_contexts=4,max_cache_bytes=64*1024**3,
                                 unsupported_backend="unload"),
                     state="disabled",remembered_model=None,public_port=None,restore_mode="none",
                     queued_requests=0,running_requests=0,admitted_requests=0,idle_ms=0,
                     cache_usage=dict(contexts=0,bytes=0),blocked_reason=None)
    status=dict(state="running",model=MODEL,preset="balanced",port=8081,backend_port=8081,hibernation=hibernation,
                backend=backend,pid=PID,pid_start_time=PID_START_TIME,process_generation=GENERATION,
                approval=dict(state="disabled",model=None,port=None,backend=None,pid=None,startup=None),
                fallback_model="example-35b-a3b",recovery=None,lease=dict(holders=[],resume=None),
                last_event="switched",log_dir="/var/log/inference-brain/logs",last_crash_log_dir=None,
                startup=startup,
                request_telemetry=request_telemetry(
                    source="ninfer-request-log" if native else "llama-cpp-metrics",
                    started=5 if native else 3,finished=5 if native else 2,in_flight=0 if native else 1,
                    usage_answers=5 if native else 2,prompt_tokens=40_960 if native else 16_384,
                    completion_tokens=640 if native else 130,started_1m=0 if native else 1,
                    started_10m=2 if native else 3,started_1h=5 if native else 3),
                configuration=deepcopy(config),transition=deepcopy(transition),degraded=None)
    primary=dict(state="running",model=MODEL,preset="balanced",mode=None if native else "deep",backend=backend,
                 pid=PID,port=8081,program="/opt/inference/ninfer/ninfer-serve" if native else "/opt/inference/llama-cpp-checkpoints/bin/llama-server",
                 args=["--ctx-size","262144","--parallel","1","--reasoning","on"],
                 launch_params=dict(context="262144",parallel="1",reasoning="on",temperature="1.0",top_k="20",top_p="0.95",min_p="0.0",
                                    repeat_penalty="1.0",presence_penalty="0.0",frequency_penalty="0.0",dry_multiplier="0.0",mirostat="0",
                                    chat_template_kwargs='{"preserve_thinking":true,"reasoning_effort":"xhigh"}'))
    if native:
        primary["launch_params"]={"context":"262144"}
        primary["args"]=["--max-context","262144"]
    else:
        primary["args"]=["-m","/models/Example-27B-AWQ/example-27b-awq.gguf","--host","127.0.0.1","--port","8081",
                         "--ctx-size","262144","--parallel","1","--reasoning","on","--reasoning-preserve",
                         "--chat-template-kwargs",primary["launch_params"]["chat_template_kwargs"],
                         "--temp","1.0","--top-k","20","--top-p","0.95","--min-p","0.0","--repeat-penalty","1.0",
                         "--presence-penalty","0.0","--frequency-penalty","0.0","--dry-multiplier","0.0","--mirostat","0"]
    slot=dict(id=0,n_ctx=262144,speculative=True,is_processing=True,id_task=42,n_prompt_tokens=8192,
              n_prompt_tokens_processed=2048,n_prompt_tokens_cache=6144,params=dict(max_tokens=8192),
              next_token=[dict(n_remain=8128,n_decoded=64)])
    approval=dict(state="stopped",model=None,preset="balanced",mode=None,backend=None,pid=None,port=8091,program=None,args=[],launch_params={})
    events=[event(1,NOW_MS-7_200_000,"daemon_started_idle","daemon started without a model"),
            event(2,NOW_MS-7_000_000,"switched","started synthetic previous model","example-27b-mtp",4000),
            event(3,NOW_MS-3_660_000,"model_stopped","stopped synthetic previous model","example-27b-mtp",4000,duration=3_340_000),
            event(4,NOW_MS-3_600_000,"switched",f"started model={MODEL} preset=balanced port=8081 pid={PID}",MODEL,PID)]
    return dict(status=status,models=model_rows(native),models_revision=1,
                runtime=dict(primary=primary,approval=approval,slots=[] if native else [slot],slots_error=None),
                events=dict(events=events),telemetry=telemetry(trace,native),gpu=gpu(trace["samples"][-1]["energy_mj"]),
                fit_machine=no_card(),
                context_probe=dict(active=None,last_estimate=None,last_result=None,output_root="/var/log/inference-brain/logs/context-probes"),
                host=dict(cpu_power_w=20.0,cpu_source="hwmon"),
                energy=dict(tariff=dict(per_kwh=PRICE["per_kwh"],currency=PRICE["currency"],since_ms=0),
                            sources=dict(cpu="hwmon",gpu="counter"),
                            persistence=dict(status="writable",error=None),recorded_since_ms=NOW_MS-86_400_000),
                generation=GENERATION,revision=10,sampled_at_ms=NOW_MS,
                configuration=config,transition=transition)


def unavailable_telemetry(dashboard,stopped=False):
    return dict(available=False,stale=False,source="stopped" if stopped else "llama-cpp-metrics",
                model=None if stopped else MODEL,pid=None if stopped else PID,
                lifecycle_generation=None if stopped else GENERATION,uptime_ms=None if stopped else dashboard["status"]["startup"]["elapsed_ms"],
                current={k:None for k in ("phase","processing_requests","queued_requests","prompt_tps","decode_tps")},
                totals={k:None for k in dashboard["telemetry"]["totals"]},
                averages={k:None for k in dashboard["telemetry"]["averages"]},
                error=dict(code="model_not_running" if stopped else "telemetry_not_observed",
                           message="model is not running" if stopped else "model telemetry has not been observed yet"))


def unsupported_telemetry(dashboard):
    """The telemetry document of an engine whose kind declares a gap: nothing is read."""
    return dict(available=False,stale=False,source="unsupported",model=MODEL,pid=PID,
                lifecycle_generation=GENERATION,uptime_ms=dashboard["status"]["startup"]["elapsed_ms"],
                current={k:None for k in ("phase","processing_requests","queued_requests","prompt_tps","decode_tps")},
                totals={k:None for k in dashboard["telemetry"]["totals"]},
                averages={k:None for k in dashboard["telemetry"]["averages"]},
                error=dict(code="telemetry_unsupported_backend",
                           message="backend `vllm` has no qualified telemetry strategy"))


def gateway_only(running):
    """A model whose engine gives no request figures, busy serving: only the gateway counts."""
    d=deepcopy(running)
    d["status"]["backend"]="vLLM synthetic server"
    d["status"]["request_telemetry"]=request_telemetry(
        source=None,gap=dict(code="not_read",reason=NOT_READ_REASON),
        started=7,finished=5,in_flight=2,usage_answers=5,prompt_tokens=4096,completion_tokens=640,
        started_1m=2,started_10m=7,started_1h=7)
    d["runtime"]["primary"].update(backend="vLLM synthetic server",program="/opt/inference/vllm/bin/vllm")
    d["runtime"].update(slots=[],slots_error="this backend has no slots endpoint")
    d["telemetry"]=unsupported_telemetry(d)
    return d


def dashboards():
    trace=history()
    running=base(trace)
    result={"running":running,"running-ninfer":base(trace,True)}
    ready=deepcopy(running)
    ready["sampled_at_ms"]+=1200
    ready["revision"]+=1
    ready["telemetry"]["uptime_ms"]+=1200
    ready["telemetry"]["current"].update(phase="idle",processing_requests=0)
    slot=ready["runtime"]["slots"][0]
    slot["is_processing"]=False
    slot["next_token"][0]=dict(n_remain=8127,n_decoded=65)
    completed=dict(ended_ms=NOW_MS+200,prompt_tokens=8192,cached_tokens=6144,output_tokens=65,
                   ttft_ms=1000,decode_tps=128.0,duration_ms=2100,approximate=True)
    ready["telemetry"]["recent_requests"]=[completed]+ready["telemetry"]["recent_requests"][:31]
    ready["status"]["request_telemetry"]["gateway"].update(finished=3,in_flight=0,usage_answers=3,prompt_tokens=24_576,completion_tokens=195)
    ready["telemetry"]["totals"]["generated_tokens"]+=1
    ready["telemetry"]["totals"]["decode_work_tokens"]+=1
    ready["gpu"]=gpu(trace["samples"][-1]["energy_mj"]+36_000,active=False)
    for key in ("electricity_history","electricity_session"):
        ready["telemetry"][key]=electricity(ready["telemetry"]["totals"]["generated_tokens"],287136.0,35924.0)
    priced(ready["telemetry"])
    result["running-ready"]=ready
    fresh=deepcopy(ready)
    fresh["generation"]=4
    fresh["status"]["process_generation"]=4
    fresh["transition"]["generation"]=4
    fresh["status"]["transition"]["generation"]=4
    fresh["telemetry"]=telemetry(trace)
    t=fresh["telemetry"]
    t.update(lifecycle_generation=4,uptime_ms=300_000,current=dict(phase="idle",processing_requests=0,queued_requests=0,prompt_tps=None,decode_tps=None),recent_requests=[],energy_since_load_j=9000.0,cpu_energy_since_load_j=6000.0,active_energy_since_load_j=600.0,cpu_active_energy_since_load_j=100.0,active_seconds_since_load=5.0)
    t["totals"].update(evaluated_prompt_tokens=32,cached_prompt_tokens=16,generated_tokens=16,decode_work_tokens=16,prompt_seconds=1.0,decode_seconds=0.125,context_peak_tokens=32,drafted_tokens=8,accepted_draft_tokens=4)
    t["averages"].update(prompt_tps=32.0,decode_tps=128.0,cache_reuse_ratio=1/3,mtp_acceptance_ratio=0.5)
    t["window_1h"]=dict(seconds=300.0,prefill_pct=1.0,decode_pct=1.0,idle_pct=98.0,energy_j=9000.0,generated=16)
    for key in ("electricity_history","electricity_session"):
        t[key]=electricity(16,600.0,100.0)
        t[key]["observed_requests"]=3
        for scope in ("gpu","system"): t[key][scope]["requests"]=3
    priced(t)
    fresh["events"]["events"]=[event(1,NOW_MS-600_000,"daemon_started_idle","daemon started without a model"),event(2,NOW_MS-300_000,"switched",f"started model={MODEL} preset=balanced port=8081 pid={PID}",MODEL,PID)]
    result["running-fresh"]=fresh
    for name,elapsed,vram,read_bytes in [("loading",8000,8192,4*1024**3),("loading-nopeak",4000,4096,2*1024**3),("loading-noprogress",1000,None,None)]:
        d=deepcopy(running)
        d["status"]["startup"].update(state="starting",elapsed_ms=elapsed,main_loop_ms=None,slots_idle_ms=None,ready_ms=None,last_marker=None,prompt_cache=None)
        if vram is not None:
            progress=dict(vram_mib=vram,read_bytes=read_bytes)
            if name=="loading": progress.update(expected_mib=16384,read_bytes_per_s=1024**3)
            d["status"]["startup"]["progress"]=progress
        if name=="loading-nopeak":
            d["models"]["models"][0]["performance_history"].update(status="unmeasured",history=None,peak_vram_mib=None)
        d["status"]["request_telemetry"]=request_telemetry()
        d["status"]["hibernation"]["state"]="waking"
        for tr in (d["transition"],d["status"]["transition"]): tr.update(phase="loading",state="running")
        d["runtime"].update(slots=[],slots_error="model is still loading")
        d["telemetry"]=unavailable_telemetry(d)
        d["gpu"]=gpu(model_mib=vram,active=False)
        d["events"]["events"]=[event(1,NOW_MS-600_000,"daemon_started_idle","daemon started without a model"),event(2,NOW_MS-elapsed,"switched",f"started model={MODEL} preset=balanced port=8081 pid={PID}",MODEL,PID)]
        d["host"]={}
        result[name]=d
    for name in ("idle","lent","crashed"):
        d=deepcopy(running)
        for key in ("model","preset","port","backend_port","backend","pid","pid_start_time","process_generation","startup"): d["status"][key]=None
        d["status"].update(state="stopped",last_event="model_stopped",
                           request_telemetry=request_telemetry(model=None,source=None))
        d["status"]["hibernation"]["state"]="leased" if name=="lent" else "stopped"
        for tr in (d["transition"],d["status"]["transition"]): tr.update(phase="idle")
        d["runtime"]["primary"]={k: ("stopped" if k=="state" else [] if k=="args" else {} if k=="launch_params" else None) for k in d["runtime"]["primary"]}
        d["runtime"].update(slots=[],slots_error="model is not running")
        d["telemetry"]=unavailable_telemetry(d,True)
        d["gpu"]=gpu(model_mib=None,active=False)
        d["generation"]=None
        d["events"]["events"]=d["events"]["events"][:1]+[event(2,NOW_MS-3_600_000,"switched",f"started model={MODEL} preset=balanced port=8081 pid={PID}",MODEL,PID),event(3,NOW_MS-600_000,"model_stopped","stopped synthetic model",MODEL,PID,duration=3_000_000)]
        if name=="lent":
            d["status"]["lease"]["holders"]=[dict(id="l1",holder="render-job",pid=5000,reason="synthetic render",since_ms=NOW_MS-600_000)]
            d["gpu"]["processes"].insert(0,dict(pid=5000,name="render-job",used_mib=8192,is_model=False))
            d["gpu"].update(memory_used_mib=9216,memory_free_mib=23552)
            d["status"]["last_event"]="gpu_lease_acquired"
            d["events"]["events"].append(event(4,NOW_MS-600_000,"gpu_lease_acquired","GPU lent to synthetic render-job",pid=5000))
        if name=="crashed":
            d["status"].update(last_event="model_stayed_stopped_after_unexpected_exit",recovery=dict(failed_model=MODEL,cause="unexpected_exit",action="stayed_stopped",fallback_model=None),last_crash_log_dir="/var/log/inference-brain/logs/crashes/synthetic-crash")
            d["events"]["events"][-1]=event(3,NOW_MS-60_000,"model_exited_unexpected","unexpected exit source=watchdog status=signal: 9 (SIGKILL)",MODEL,PID,"error",3_000_000)
            d["events"]["events"]+=[event(4,NOW_MS-59_990,"crash_log_written","synthetic crash log written",MODEL,PID),event(5,NOW_MS-59_980,"model_stayed_stopped_after_unexpected_exit","synthetic model stays stopped after unexpected exit",MODEL,severity="warn")]
        d["host"]={}
        d["models_revision"]=2
        result[name]=d
    result["running-gateway-only"]=gateway_only(running)
    old=deepcopy(running)
    old.pop("models_revision")
    old.pop("host")
    old.pop("energy")
    for key in ("backend_port","hibernation","pid_start_time","process_generation","request_telemetry"): old["status"].pop(key)
    for key in ("graphics_clock_mhz","memory_clock_mhz","throttle","energy_mj","processes"): old["gpu"].pop(key)
    # A daemon from before Task AA4 names no mapping figures: the board of the model that runs had
    # no answer to "how much of it stands on the disk".
    for key in ("model_mapped_mib","model_disk_only_mib"): old["gpu"].pop(key)
    for key in ("recent_requests","window_1h","energy_since_load_j","cpu_energy_since_load_j","electricity_history","electricity_session","active_energy_since_load_j","cpu_active_energy_since_load_j","active_seconds_since_load","electricity_rate","energy_cost_since_load"): old["telemetry"].pop(key)
    old["models"].pop("roles")
    old["models"].pop("fit_machine")
    old.pop("fit_machine")
    # A daemon from before T-09D names no catalog file: the three keys are not in its `configuration`.
    for key in ("catalog_path","local_config_path","user_catalog_path"): old["configuration"].pop(key); old["status"]["configuration"].pop(key)
    for row in old["models"]["models"]:
        row["performance_history"].pop("peak_vram_mib")
        row["performance_history"].pop("electricity")
        for key in ("parallel_slots","slot_context","effective_slots","slot_policy","engine_family","artifact_bytes","offloads_weights","vram_estimate_mib","runtime_mode_profile","fit","prompt_cache_enabled","vision"): row.pop(key)
    result["old-daemon"]=old
    return {**{name+".json":data for name,data in result.items()},"telemetry-history.json":trace}


def main():
    parser=argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check",action="store_true",help="compare generated contents without changing files")
    args=parser.parse_args()
    fixtures=dashboards()
    changed=[]
    for name,data in fixtures.items():
        path=ROOT/"tests"/"fixtures"/"tui"/name
        content=json.dumps(data,indent=2,ensure_ascii=False)+"\n"
        if args.check:
            if not path.exists() or path.read_text(encoding="utf-8")!=content: changed.append(name)
        else: path.write_text(content,encoding="utf-8",newline="\n")
    if changed:
        parser.exit(1,"Fixtures differ from deterministic generation: "+", ".join(changed)+"\n")
    print(f"{'Verified' if args.check else 'Generated'} {len(fixtures)} synthetic fixtures (720 history samples)")


if __name__=="__main__":
    main()
