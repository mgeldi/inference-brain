"""Muse Glimmer arguments and native configuration for the shared Strata server launcher.

`strata-glimmer` reads the GGUF itself and places it by its own plan (`--kv auto`), so the adapter
names files and lets the engine decide the rest, as the released setup does. The embedded
entrypoint defines the common server lifecycle from strata_adapter.py first.
"""
def parser():
    ap = argparse.ArgumentParser(allow_abbrev=False)
    for name in ("runtime-dir", "server-script", "engine-exe", "model", "tokenizer", "served-model-name", "host"):
        ap.add_argument("--" + name, required=True)
    for name in ("port", "max-context"):
        ap.add_argument("--" + name, required=True, type=int)
    ap.add_argument("--batch", "--slots", dest="batch", type=batch_slots)
    for name in ("default-max-tokens", "top-k", "image-max-tokens", "vram-reserve-mib"):
        ap.add_argument("--" + name, type=int)
    for name in ("top-p", "temperature"):
        ap.add_argument("--" + name, type=float)
    ap.add_argument("--reasoning-effort", choices=("none", "low", "medium", "high", "xhigh"))
    ap.add_argument("--vision", action="store_true")
    for name in ("mmproj", "draft", "slot-save-stage-path"):
        ap.add_argument("--" + name)
    return ap


def configuration(a):
    sys.path.insert(0, a.runtime_dir)
    from strata_control import glimmer_family as family
    parallel = max(1, a.batch or 1)
    args = ["--model", engine_path(a.model), "--ctx", str(a.max_context),
            "--parallel", str(parallel), "--kv", family.DEFAULT_KV]
    cfg = {"exe": a.engine_exe, "cwd": a.runtime_dir, "arch": family.ARCH, "args": args,
           "tokenizer": a.tokenizer, "model_name": a.served_model_name, "host": a.host, "port": a.port,
           "gpu": 0, "gpus_asked": True, "drafting": "off", "fit_max_tokens": False,
           "lib_dirs": [str(Path(a.engine_exe).parent)],
           "sampling": dict(family.SAMPLING_DEFAULTS)}
    if a.draft:
        args += ["--draft", engine_path(a.draft)]
        cfg[family.DRAFT_CONFIG_KEY] = a.draft
    if a.vision:
        if not a.mmproj:
            raise ValueError("vision requires its projector")
        # The engine holds the reader itself and picks the card or the processor for it, and it
        # keeps its own memory reserve: the two sizes of the row are the other Strata engines'.
        args += ["--mmproj", engine_path(a.mmproj), "--vision-mode", "auto"]
        cfg[family.VISION_CONFIG_KEY] = a.mmproj
    for key in ("temperature", "top_p", "top_k"):
        if getattr(a, key) is not None:
            cfg["sampling"][key] = getattr(a, key)
    if a.reasoning_effort is not None:
        cfg["reasoning_effort"] = family.reasoning_level(a.reasoning_effort)
    return cfg, {} if a.default_max_tokens is None else {"max_tokens": a.default_max_tokens}


if __name__ == "inference_strata_glimmer":
    sys.exit(main())
