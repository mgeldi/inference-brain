"""Inference Brain-owned Strata HTTP launch adapter, embedded in the Rust binary.

Only the qualified native policy is accepted. The installed server owns the
encoder and engine using that runtime's containment safeguards; this adapter
never starts another session or enables independent unload/load hooks.
"""
import argparse
import copy
import importlib.util
import json
import math
import os
from pathlib import Path
import signal
import stat
import time
import sys
import tempfile
import threading


def rope_scale(value):
    factor = float(value)
    if not math.isfinite(factor) or factor < 1:
        raise argparse.ArgumentTypeError("RoPE scale must be finite and at least 1")
    return factor


def yarn_orig_ctx(value):
    context = int(value)
    if not 0 < context <= 0xffffffff:
        raise argparse.ArgumentTypeError("YaRN original context must be a positive uint32")
    return context


def session_min_free_mib(value):
    size = int(value)
    if not 0 <= size <= ((1 << 63) - 1) // (1024 * 1024):
        raise argparse.ArgumentTypeError("session disk reserve must be a nonnegative MiB value within int64 range")
    return size


def batch_slots(value):
    count = int(value)
    if not 0 <= count <= 8:
        raise argparse.ArgumentTypeError("batch slots must be a whole number from 0 to 8")
    return count


def parser():
    ap = argparse.ArgumentParser(allow_abbrev=False)
    for name in ("runtime-dir", "server-script", "engine-exe", "expert-profile", "model",
                 "tokenizer", "served-model-name", "host", "pack"):
        ap.add_argument("--" + name, required=True)
    for name in ("vision-exe", "mmproj", "expert-cache", "prefill", "kv", "ple-file", "embd-file",
                 "ple-shard", "mtp"):
        ap.add_argument("--" + name)
    ap.add_argument("--ple-io", choices=("direct", "mmap", "ram"))
    ap.add_argument("--rope-scaling", choices=("none", "linear", "yarn"))
    ap.add_argument("--rope-scale", type=rope_scale)
    ap.add_argument("--yarn-orig-ctx", type=yarn_orig_ctx)
    ap.add_argument("--slot-save-path")
    ap.add_argument("--slot-save-stage-path")
    ap.add_argument("--expert-profile-save")
    ap.add_argument("--expert-profile-kind", choices=("standard", "coder"), default="standard")
    ap.add_argument("--session-min-free-mib", type=session_min_free_mib)
    ap.add_argument("--batch", "--slots", dest="batch", type=batch_slots)
    for name in ("port", "max-context"):
        ap.add_argument("--" + name, type=int, required=True)
    for name in ("spec", "kv-resident", "vram-reserve-mib", "image-max-tokens", "top-k",
                 "default-max-tokens"):
        ap.add_argument("--" + name, type=int)
    for name in ("spec-min-p", "temperature", "top-p"):
        ap.add_argument("--" + name, type=float)
    ap.add_argument("--reasoning-effort", choices=("none", "low", "medium", "high", "xhigh"))
    ap.add_argument("--vision", action="store_true")
    for name in ("mmap-experts", "resident-experts"):
        ap.add_argument("--" + name, action="store_true")
    return ap


def configuration(a):
    if bool(a.ple_file) != bool(a.embd_file):
        raise ValueError("a ready-made pack needs both --ple-file and --embd-file")
    if a.ple_shard and a.ple_file:
        raise ValueError("--ple-shard cannot be combined with separate PLE and embedding files")
    model = engine_path(a.model)
    if a.ple_file:
        # Ready-made NVFP4 pack: the experts are the pack's experts.bin and --model is
        # only the dense GGUF, which the engine reads for both of its roles. The n-gram
        # table and the BF16 token embedding are separate files, as Strata's setup writes.
        engine_args = ["--pack", a.pack, "--native", model, "--native-dense-gguf", model,
                       "--ple-gguf", engine_path(a.ple_file), "--embd-gguf", engine_path(a.embd_file)]
    else:
        engine_args = ["--pack", a.pack, "--native", model]
        if a.ple_shard or a.expert_profile_kind != "coder":
            engine_args += ["--ple-gguf", engine_path(a.ple_shard) if a.ple_shard else model]
    # The native --native split loader discovers Coder's PLE table in shard 2
    # when no explicit PLE override is present. Swift retains its shard-1 path.
    engine_args += ["--expert-profile", a.expert_profile]
    if a.mtp:
        engine_args += ["--mtp", a.mtp]
    else:
        # Without the draft layer upstream drops its confidence threshold; --spec stays.
        a.spec_min_p = None
    engine_args += ["--max-context", str(a.max_context)]
    for name in ("expert-cache", "prefill", "spec", "spec-min-p", "kv", "kv-resident",
                 "vram-reserve-mib", "ple-io", "rope-scaling", "rope-scale", "yarn-orig-ctx",
                 "session-min-free-mib"):
        value = getattr(a, name.replace("-", "_"))
        if value is not None:
            engine_args += ["--" + name, str(value)]
    for name in ("mmap-experts", "resident-experts"):
        if getattr(a, name.replace("-", "_")):
            engine_args.append("--" + name)
    if a.batch is not None and a.batch >= 2:
        # Requests the engine decodes together, each with the full context. Zero and one are one
        # at a time, and the engine turns `--batch 1` off with a warning, so neither is passed.
        # The server's own --parallel is never passed: it conflicts with an explicit batch.
        engine_args += ["--batch", str(a.batch)]
    cfg = {"exe": a.engine_exe, "args": engine_args, "cwd": a.runtime_dir,
           "tokenizer": a.tokenizer, "model_name": a.served_model_name,
           "gpu": 0, "gpus_asked": True, "host": a.host, "port": a.port,
           "fit_max_tokens": False,
           "lib_dirs": [p for p in os.environ.get("LD_LIBRARY_PATH", "").split(os.pathsep) if p]}
    if a.slot_save_path is not None:
        # Inference Brain resolves relative cache paths from its launch directory, whereas
        # the native server resolves config paths against cfg.cwd (the runtime).
        cfg["slot_save_path"] = str(Path(a.slot_save_path).absolute())
    if a.expert_profile_save is not None:
        cfg["expert_profile_save"] = str(Path(a.expert_profile_save).absolute())
    sampling = {name: getattr(a, name) for name in ("temperature", "top_p", "top_k")
                if getattr(a, name) is not None}
    if sampling:
        cfg["sampling"] = sampling
    if a.vision:
        if not a.vision_exe or not a.mmproj or not a.image_max_tokens:
            raise ValueError("vision requires its encoder, projector and positive image token cap")
        cfg["args"].append("--vision")
        cfg["vision"] = {"exe": a.vision_exe, "mmproj": a.mmproj, "model": a.model,
                         "gpu": True, "max_tokens": a.image_max_tokens}
    shared = {}
    if a.reasoning_effort is not None:
        # Strata's shared-settings vocabulary calls the native xhigh profile high.
        shared["reasoning_effort"] = "high" if a.reasoning_effort == "xhigh" else a.reasoning_effort
    if a.default_max_tokens is not None:
        shared["max_tokens"] = a.default_max_tokens
    return cfg, shared


def engine_path(path):
    # Strata compares discovered and explicit shard paths when removing duplicates.
    return path.replace("/", "\\") if os.name == "nt" else path


def prepare_expert_profile(cfg):
    destination = cfg.get("expert_profile_save")
    if destination is None:
        return
    try:
        path = Path(destination)
        if path.parent.is_symlink() or path.is_symlink() or (path.exists() and not path.is_file()):
            raise ValueError("learned expert profile must be a private directory and regular file")
        # Native saves replace the profile atomically through a .tmp file. The
        # inherited umask keeps both new files private, including periodic saves.
        os.umask(0o077)
        path.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
        path.parent.chmod(0o700)
        if path.exists():
            path.chmod(0o600)
    except (OSError, ValueError) as error:
        cfg.pop("expert_profile_save", None)
        print(f"[inference-brain] Learned expert profile unavailable: {error}; using base profile",
              file=sys.stderr, flush=True)


def prepare_native_log():
    # Strata otherwise discards native stderr, including CUDA errors and the
    # assertion immediately preceding SIGABRT. Keep a private, unique launch
    # log and mirror it into the supervisor's existing stderr collector.
    state = Path(os.environ.get("XDG_STATE_HOME") or Path.home() / ".local/state")
    root = Path(os.environ.get("INFERENCE_BRAIN_LOG_DIR") or state / "inference-brain/logs")
    directory = root.absolute() / "strata"
    prefix = f"inference-strata-native-{os.getpid()}-"
    try:
        directory.mkdir(mode=0o700, parents=True, exist_ok=True)
        fd, path = tempfile.mkstemp(prefix=prefix, suffix=".log", dir=directory)
    except OSError as error:
        print(f"[inference-brain] Native log directory unavailable: {error}; trying temporary storage",
              file=sys.stderr, flush=True)
        try:
            fd, path = tempfile.mkstemp(prefix=prefix, suffix=".log")
        except OSError as fallback_error:
            print(f"[inference-brain] Native diagnostics unavailable: {fallback_error}",
                  file=sys.stderr, flush=True)
            return None
    os.close(fd)
    print(f"[inference-brain] Strata native diagnostics: {path}", file=sys.stderr, flush=True)
    return path


def forward_native_log(path, stopped):
    with open(path, encoding="utf-8", errors="replace") as stream:
        while True:
            line = stream.readline()
            if line:
                print("[strata native] " + line.rstrip("\r\n"), file=sys.stderr, flush=True)
            elif stopped.wait(0.1):
                return


STAGED_FILENAME = "inference-writeback.state"


def load_server(script, runtime):
    # Import before engine construction. CUDA subprocesses are never forked here.
    runtime = Path(runtime)
    sys.path[:0] = [str(runtime), str(runtime / "serve"), str(runtime / "tools")]
    spec = importlib.util.spec_from_file_location("inference_owned_strata_server", script)
    if spec is None or spec.loader is None:
        raise ImportError(f"cannot load server script {script}")
    module = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    return module


def install_save_staging(service_class, directory):
    directory = Path(directory)
    info = directory.lstat()
    if (not directory.is_absolute() or not stat.S_ISDIR(info.st_mode)
            or info.st_uid != os.getuid() or stat.S_IMODE(info.st_mode) != 0o700):
        raise ValueError("SAVE staging requires an owned absolute private 0700 directory")
    original = service_class.slot_action

    def slot_action(self, slot, action, filename):
        if action != "save" or filename != STAGED_FILENAME:
            code, body = original(self, slot, action, filename)
            if action == "save" and code == 200:
                body["staged"] = False
            return code, body
        # Stock slot, filename, loaded, batch and FIFO validation stays intact.
        proxy = copy.copy(self)
        proxy.slot_save_path = str(directory)
        self.last_request_at = time.time()
        try:
            code, body = original(proxy, slot, action, filename)
            if code == 200:
                body["staged"] = True
            return code, body
        finally:
            self.last_request_at = time.time()

    service_class.slot_action = slot_action
    return original


def main():
    a = parser().parse_args()
    # Beta applies saved tuning in main(), even with an explicit configuration.
    # Inference Brain owns the effective policy, so a user preset must never overlay it.
    os.environ["STRATA_NO_PRESET"] = "1"
    cfg, shared = configuration(a)
    prepare_expert_profile(cfg)
    native_log = prepare_native_log()
    if native_log is not None:
        cfg["log"] = native_log
    # During startup the installed server has not installed its own TERM handler.
    # Raising here ensures the private configuration is removed on early stops.
    def stop(signum, frame):
        raise KeyboardInterrupt
    signal.signal(signal.SIGTERM, stop)
    with tempfile.TemporaryDirectory(prefix="inference-strata-") as temporary:
        path = Path(temporary) / "launch.json"
        path.write_text(json.dumps(cfg), encoding="utf-8")
        path.with_suffix("").with_name("launch.shared-settings.json").write_text(
            json.dumps(shared), encoding="utf-8")
        os.chdir(a.runtime_dir)
        sys.path.insert(0, a.runtime_dir)
        sys.argv = [a.server_script, "--engine", "strata", "--config", str(path),
                    "--host", a.host, "--port", str(a.port)]
        stopped = threading.Event()
        follower = None
        if native_log is not None:
            follower = threading.Thread(target=forward_native_log, args=(native_log, stopped),
                                        daemon=True)
            follower.start()
        try:
            module = load_server(a.server_script, a.runtime_dir)
            if a.slot_save_stage_path is not None:
                install_save_staging(module.Service, a.slot_save_stage_path)
            entrypoint = getattr(module, "main", None)
            if entrypoint is not None:
                return entrypoint()
        finally:
            stopped.set()
            if follower is not None:
                follower.join(timeout=1)


if __name__ == "__main__":
    sys.exit(main())
