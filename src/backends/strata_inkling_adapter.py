"""Inkling-specific arguments and native configuration for the shared Strata server launcher.

The embedded entrypoint defines the common server lifecycle from strata_adapter.py first.
Running the original Qwen adapter separately keeps its launch and cache identity unchanged.
"""
def parser():
    ap = argparse.ArgumentParser(allow_abbrev=False)
    for name in ("runtime-dir", "server-script", "engine-exe", "model", "tokenizer", "served-model-name", "host"):
        ap.add_argument("--" + name, required=True)
    for name in ("port", "max-context"):
        ap.add_argument("--" + name, required=True, type=int)
    ap.add_argument("--batch", "--slots", dest="batch", type=batch_slots)
    ap.add_argument("--default-max-tokens", type=int)
    ap.add_argument("--top-k", type=int)
    ap.add_argument("--top-p", type=float)
    ap.add_argument("--temperature", type=float)
    ap.add_argument("--reasoning-effort", choices=("none", "low", "medium", "high", "xhigh"))
    ap.add_argument("--slot-save-path")
    ap.add_argument("--slot-save-stage-path")
    return ap


def expert_placement(a):
    # The same per-device budget and rounding the released setup uses. Query the card selected
    # by this launch and current free RAM, since a placement from model registration can be stale.
    root = str(Path(a.runtime_dir).resolve())
    sys.path.insert(0, root)
    try:
        spec = importlib.util.spec_from_file_location("inference_strata_setup", Path(root) / "setup.py")
        setup = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(setup)
        gpu = setup.gpu_info(0)
        if gpu is None:
            raise ValueError("Strata Inkling requires an NVIDIA GPU")
        build = next((key for key, info in setup.inkling_fit.BUILDS.items()
                      if info["file"].lower() == Path(a.model).name.lower()), None)
        if build is None:
            raise ValueError("the installed Strata planner does not recognize this Inkling 2 Mini file")
        vram, ram, unified, _, _ = setup.inkling_pc(gpu, setup.ram_gb())
        extra = setup.inkling_plan_extra(gpu)
        placed = setup.inkling_fit.place(build, vram, ram, unified, a.max_context,
                                         vision=False, parallel=max(1, a.batch or 1), dspark=False,
                                         backend="cuda", **extra)
        flags = setup.inkling_expert_flags(placed, ram_free_gib=extra.get("ram_free_gib"), backend="cuda")
        return flags + (["--ssd-experts"] if placed["ssd_gb"] > 0.05 else [])
    finally:
        sys.path.remove(root)


def configuration(a):
    component = str(Path(a.engine_exe).parent)
    cfg = {"exe": a.engine_exe, "cwd": a.runtime_dir, "arch": "inkling2_loop",
           "args": ["--native", engine_path(a.model), "--max-context", str(a.max_context), "--draft", "off"],
           "tokenizer": a.tokenizer, "model_name": a.served_model_name, "host": a.host, "port": a.port,
           "gpu": 0, "gpus_asked": True, "parallel": max(1, a.batch or 1), "drafting": "off",
           "lib_dirs": [component], "fit_max_tokens": False}
    cfg["args"].extend(expert_placement(a))
    if a.slot_save_path:
        cfg["slot_save_path"] = str(Path(a.slot_save_path).absolute())
    sampling = {key: getattr(a, key) for key in ("temperature", "top_k", "top_p") if getattr(a, key) is not None}
    if sampling:
        cfg["sampling"] = sampling
    shared = {}
    if a.default_max_tokens is not None:
        shared["max_tokens"] = a.default_max_tokens
    if a.reasoning_effort is not None:
        shared["reasoning_effort"] = a.reasoning_effort
    return cfg, shared


if __name__ == "inference_strata_inkling":
    sys.exit(main())
