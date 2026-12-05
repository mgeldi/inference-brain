"""Inference Brain-owned PolyStrata HTTP launch adapter, embedded in the Rust binary.

PolyStrata is a Strata derivative whose `strata-poly` engine runs GGUF MoE models.
Its server is Strata's server, started from a run config instead of a pack.
Only the qualified, output-preserving policy is accepted: the Rust launcher validates every
option, and this adapter writes the private run config and hands control to the installed
server, which owns the engine and its containment.
"""
import argparse
import importlib.util
import json
import os
from pathlib import Path
import shutil
import signal
import sys
import tempfile
import threading


def parser():
    ap = argparse.ArgumentParser(allow_abbrev=False)
    for name in ("runtime-dir", "server-script", "engine-exe", "expert-profile", "model",
                 "tokenizer", "served-model-name", "host"):
        ap.add_argument("--" + name, required=True)
    ap.add_argument("--expert-profile-seed")
    for name in ("port", "max-context"):
        ap.add_argument("--" + name, type=int, required=True)
    for name in ("top-k", "default-max-tokens"):
        ap.add_argument("--" + name, type=int)
    for name in ("temperature", "top-p", "min-p"):
        ap.add_argument("--" + name, type=float)
    ap.add_argument("--reasoning-effort", choices=("none", "low", "medium", "high", "xhigh"))
    return ap


def uses_qwen4_tokenizer(folder):
    # The pre-tokenizer identifies Qwen4 even when the file or served name was changed.
    # Older tokenizer folders may omit this metadata.
    try:
        metadata = json.loads((Path(folder) / "tokenizer.json").read_text(encoding="utf-8"))
    except FileNotFoundError:
        return False
    return isinstance(metadata, dict) and metadata.get("pre") == "qwen4"


def configuration(a, engine_options):
    args = ["--model", a.model, "--max-context", str(a.max_context),
            "--expert-profile", a.expert_profile] + engine_options
    cfg = {"exe": a.engine_exe, "args": args, "cwd": a.runtime_dir,
           "tokenizer": a.tokenizer, "model_name": a.served_model_name,
           "gpu": 0, "gpus_asked": True, "host": a.host, "port": a.port,
           "lib_dirs": [p for p in os.environ.get("LD_LIBRARY_PATH", "").split(os.pathsep) if p]}
    qwen4 = uses_qwen4_tokenizer(a.tokenizer)
    if qwen4:
        cfg["arch"] = "qwen4exp"
    sampling = {name: getattr(a, name) for name in ("temperature", "top_p", "top_k", "min_p")
                if getattr(a, name) is not None}
    if sampling:
        cfg["sampling"] = sampling
    shared = {}
    if qwen4 and a.reasoning_effort is not None:
        cfg["reasoning_effort"] = a.reasoning_effort
    elif a.reasoning_effort is not None:
        # The legacy shared-settings vocabulary calls the engine's xhigh profile high.
        shared["reasoning_effort"] = "high" if a.reasoning_effort == "xhigh" else a.reasoning_effort
    if a.default_max_tokens is not None:
        shared["max_tokens"] = a.default_max_tokens
    return cfg, shared


def prepare_learned_profile(a):
    # The engine counts which experts it uses and writes the counts back when it stops, so the
    # profile it is given must be a file of Inference Brain's own: the repository's shipped
    # counts stay untouched in the checkout and seed the first start.
    path = Path(a.expert_profile)
    try:
        if path.parent.is_symlink() or path.is_symlink() or (path.exists() and not path.is_file()):
            raise ValueError("learned expert profile must be a private directory and regular file")
        os.umask(0o077)
        path.parent.mkdir(mode=0o700, parents=True, exist_ok=True)
        path.parent.chmod(0o700)
        if path.exists():
            path.chmod(0o600)
        elif a.expert_profile_seed and Path(a.expert_profile_seed).is_file():
            temporary = path.with_name(path.name + ".seed.tmp")
            shutil.copyfile(a.expert_profile_seed, temporary)
            temporary.chmod(0o600)
            temporary.replace(path)
    except (OSError, ValueError) as error:
        print(f"[inference-brain] Learned expert profile unavailable: {error}; engine starts without counts",
              file=sys.stderr, flush=True)
        a.expert_profile = str(Path(tempfile.mkdtemp(prefix="inference-polystrata-profile-")) / "experts")


def default_log_dir(environ=None, windows=None):
    # The supervisor passes its own log directory. Standalone, fall back to the platform's
    # per-user state directory, the one the Rust side uses: %LOCALAPPDATA%\InferenceBrain\logs
    # on Windows, $XDG_STATE_HOME or ~/.local/state elsewhere.
    environ = os.environ if environ is None else environ
    windows = os.name == "nt" if windows is None else windows
    configured = environ.get("INFERENCE_BRAIN_LOG_DIR")
    if configured:
        return Path(configured)
    if windows:
        base = environ.get("LOCALAPPDATA")
        base = Path(base) if base else Path.home() / "AppData" / "Local"
        return base / "InferenceBrain" / "logs"
    state = environ.get("XDG_STATE_HOME")
    state = Path(state) if state else Path.home() / ".local" / "state"
    return state / "inference-brain" / "logs"


def prepare_native_log():
    # The server otherwise discards native stderr, including CUDA errors and the assertion
    # preceding SIGABRT. Keep a private, unique launch log and mirror it into the supervisor's
    # existing stderr collector.
    directory = default_log_dir().absolute() / "polystrata"
    prefix = f"inference-polystrata-native-{os.getpid()}-"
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
    print(f"[inference-brain] PolyStrata native diagnostics: {path}", file=sys.stderr, flush=True)
    return path


def forward_native_log(path, stopped):
    with open(path, encoding="utf-8", errors="replace") as stream:
        while True:
            line = stream.readline()
            if line:
                print("[polystrata native] " + line.rstrip("\r\n"), file=sys.stderr, flush=True)
            elif stopped.wait(0.1):
                return


def load_server(script, runtime):
    # Import before engine construction. CUDA subprocesses are never forked here.
    runtime = Path(runtime)
    sys.path[:0] = [str(runtime), str(runtime / "serve"), str(runtime / "tools")]
    spec = importlib.util.spec_from_file_location("inference_owned_polystrata_server", script)
    if spec is None or spec.loader is None:
        raise ImportError(f"cannot load server script {script}")
    module = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    return module


def main():
    a, engine_options = parser().parse_known_args()
    # A saved tuning preset must never overlay the policy Inference Brain owns.
    os.environ["STRATA_NO_PRESET"] = "1"
    prepare_learned_profile(a)
    cfg, shared = configuration(a, engine_options)
    native_log = prepare_native_log()
    if native_log is not None:
        cfg["log"] = native_log

    # During startup the installed server has not installed its own TERM handler.
    # Raising here ensures the private configuration is removed on early stops.
    def stop(signum, frame):
        raise KeyboardInterrupt
    signal.signal(signal.SIGTERM, stop)
    with tempfile.TemporaryDirectory(prefix="inference-polystrata-") as temporary:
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
            entrypoint = getattr(module, "main", None)
            if entrypoint is not None:
                return entrypoint()
        finally:
            stopped.set()
            if follower is not None:
                follower.join(timeout=1)


if __name__ == "__main__":
    sys.exit(main())
