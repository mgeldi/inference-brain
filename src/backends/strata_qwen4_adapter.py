"""Configure the native Qwen4 host using the pinned Control's own engine argument builder."""
def parser():
    ap = argparse.ArgumentParser(allow_abbrev=False)
    for name in ("runtime-dir", "server-script", "engine-exe", "model", "tokenizer", "ple-gguf", "host", "served-model-name"):
        ap.add_argument("--" + name, required=True)
    for name in ("max-context", "port"):
        ap.add_argument("--" + name, type=int, required=True)
    ap.add_argument("--batch", "--slots", choices=(0, 1), type=int)
    ap.add_argument("--temperature", type=float)
    ap.add_argument("--top-p", type=float)
    ap.add_argument("--top-k", type=int)
    ap.add_argument("--default-max-tokens", type=int)
    ap.add_argument("--reasoning-effort", choices=("none", "low", "high", "xhigh"))
    ap.add_argument("--slot-save-stage-path")
    for name in ("qwen4-mtp", "qwen4-trunk", "pack", "expert-profile", "slot-save-path"):
        ap.add_argument("--" + name)
    return ap


def configuration(a):
    sys.path.insert(0, a.runtime_dir)
    from strata_control import qwen4_family as family
    effort = "off" if a.reasoning_effort == "none" else a.reasoning_effort or family.DEFAULT_EFFORT
    if a.qwen4_trunk:
        args = family.gguf_engine_args(engine_path(a.qwen4_trunk), engine_path(a.ple_gguf),
                                       pack=a.pack, profile=a.expert_profile, ctx=a.max_context, backend="cuda")
    else:
        args = family.engine_args(engine_path(a.model), ple=engine_path(a.ple_gguf), ctx=a.max_context, backend="cuda")
    cfg = {"exe": a.engine_exe, "args": args, "cwd": a.runtime_dir, "arch": family.ARCH,
           "tokenizer": a.tokenizer, "model_name": a.served_model_name, "host": a.host, "port": a.port,
           "gpu": 0, "gpus_asked": True, "lib_dirs": [str(Path(a.engine_exe).parent)],
           "drafting": "off", "fit_max_tokens": False, "effort": effort, "thinking": "off" if effort == "off" else "on"}
    if a.slot_save_path and a.qwen4_trunk:
        cfg["slot_save_path"] = str(Path(a.slot_save_path).absolute())
    if a.qwen4_mtp:
        cfg[family.MTP_CONFIG_KEY] = engine_path(a.qwen4_mtp)
        cfg[family.MTP_MODE_KEY] = family.DEFAULT_MTP_MODE
    sampling = {key: getattr(a, key) for key in ("temperature", "top_p", "top_k") if getattr(a, key) is not None}
    if sampling:
        cfg["sampling"] = sampling
    return cfg, {} if a.default_max_tokens is None else {"max_tokens": a.default_max_tokens}


if __name__ == "inference_strata_qwen4":
    sys.exit(main())
