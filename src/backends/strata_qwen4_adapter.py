"""Configure a Qwen4 host using the pinned Control's own engine argument builder.

A `.strata` tier runs on the main engine from the conversion made beside its pack
(`main/<tier>/`): the adapter hands the folder and the tier to the Control's own path and
argument builders, which also name the tokenizer and the draft layer's runtime directory. The
custom GGUF route keeps its own prepared folder.
"""
def parser():
    ap = argparse.ArgumentParser(allow_abbrev=False)
    for name in ("runtime-dir", "server-script", "engine-exe", "ple-gguf", "host", "served-model-name"):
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
    ap.add_argument("--vision", action="store_true")
    ap.add_argument("--image-max-tokens", type=int)
    ap.add_argument("--vram-reserve-mib", type=int)
    for name in ("vision-exe", "mmproj"):
        ap.add_argument("--" + name)
    for name in ("model", "tokenizer", "models-folder", "build", "qwen4-trunk", "pack", "expert-profile",
                 "slot-save-path"):
        ap.add_argument("--" + name)
    return ap


def configuration(a):
    sys.path.insert(0, a.runtime_dir)
    from strata_control import qwen4_family as family
    effort = "off" if a.reasoning_effort == "none" else a.reasoning_effort or family.DEFAULT_EFFORT
    cfg = {"exe": a.engine_exe, "args": [], "cwd": a.runtime_dir, "arch": family.ARCH,
           "model_name": a.served_model_name, "host": a.host, "port": a.port,
           "gpu": 0, "gpus_asked": True, "lib_dirs": [str(Path(a.engine_exe).parent)],
           "drafting": "off", "fit_max_tokens": False, "effort": effort, "thinking": "off" if effort == "off" else "on"}
    if a.qwen4_trunk:
        if not a.tokenizer:
            raise ValueError("the Qwen4 GGUF route needs --tokenizer")
        text_model = engine_path(a.qwen4_trunk)
        cfg["args"] = family.gguf_engine_args(engine_path(a.qwen4_trunk), engine_path(a.ple_gguf),
                                              pack=a.pack, profile=a.expert_profile, ctx=a.max_context, backend="cuda")
        cfg["tokenizer"] = a.tokenizer
        if a.slot_save_path:
            cfg["slot_save_path"] = str(Path(a.slot_save_path).absolute())
    else:
        if not (a.models_folder and a.build):
            raise ValueError("the Qwen4 native route needs --models-folder and --build")
        paths = family.main_paths(a.models_folder, a.build)
        text_model = str(paths["gguf"])
        cfg["args"] = family.main_engine_args(paths, engine_path(a.ple_gguf), ctx=a.max_context, build=a.build, backend="cuda")
        cfg["tokenizer"] = str(paths["pack"] / "tokenizer")
        # The main route's own marks: what tells the server this is a converted tier.
        cfg["backend"] = "cuda"
        cfg["env"] = dict(family.MAIN_ENV)
        draft = paths["mtp_rt"]
        if all((draft / name).is_file() for name in ("dense.bin", "dense.txt", "experts.txt")):
            cfg[family.MTP_CONFIG_KEY] = str(draft)
            cfg[family.MTP_MODE_KEY] = family.DEFAULT_MTP_MODE
    if a.vision:
        # The picture reader is the program beside the engine: `--vision` is a bare flag of the
        # engine, and the section names the reader, its projector and the text model.
        if not a.vision_exe or not a.mmproj or not a.image_max_tokens:
            raise ValueError("vision requires its encoder, projector and positive image token cap")
        cfg["args"].append("--vision")
        cfg["vision"] = {"exe": a.vision_exe, "mmproj": a.mmproj, "model": text_model,
                         "gpu": True, "max_tokens": a.image_max_tokens}
    if a.vram_reserve_mib is not None:
        # The GGUF route states a reserve of its own; the row's replaces it.
        args = cfg["args"]
        if "--vram-reserve-mib" in args:
            at = args.index("--vram-reserve-mib")
            del args[at:at + 2]
        args += ["--vram-reserve-mib", str(a.vram_reserve_mib)]
    sampling = {key: getattr(a, key) for key in ("temperature", "top_p", "top_k") if getattr(a, key) is not None}
    if sampling:
        cfg["sampling"] = sampling
    return cfg, {} if a.default_max_tokens is None else {"max_tokens": a.default_max_tokens}


if __name__ == "inference_strata_qwen4":
    sys.exit(main())
