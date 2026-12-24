"""Starts the run configuration the installed Strata's own setup wrote for a model.

The setup decided the engine program, the placement and the companions; this adapter only sets what
Inference Brain owns: the runtime folder, the address, the served name, the context and the
sampling of the row. The embedded entrypoint defines the common server lifecycle from
strata_adapter.py first.
"""
#: The options the engine programs of Strata name their context with.
CONTEXT_OPTIONS = ("--max-context", "--ctx", "--ctx-size", "--context")


def parser():
    ap = argparse.ArgumentParser(allow_abbrev=False)
    for name in ("runtime-dir", "server-script", "setup-result", "components", "served-model-name", "host"):
        ap.add_argument("--" + name, required=True)
    # The setup's configuration names the weights; the supervisor reads this one from the command.
    ap.add_argument("--model", required=True)
    for name in ("port", "max-context"):
        ap.add_argument("--" + name, required=True, type=int)
    for name in ("default-max-tokens", "top-k"):
        ap.add_argument("--" + name, type=int)
    for name in ("top-p", "temperature"):
        ap.add_argument("--" + name, type=float)
    ap.add_argument("--reasoning-effort", choices=("none", "low", "medium", "high", "xhigh"))
    ap.add_argument("--vision", action="store_true")
    ap.add_argument("--slot-save-stage-path")
    return ap


def with_context(args, context):
    args = list(args)
    for i, word in enumerate(args[:-1]):
        if word in CONTEXT_OPTIONS:
            args[i + 1] = str(context)
    return args


def configuration(a):
    os.environ["STRATA_COMPONENTS_DIR"] = a.components
    cfg = json.loads(Path(a.setup_result).read_text(encoding="utf-8"))["config"]
    cfg.pop("log", None)
    cfg.update(cwd=a.runtime_dir, model_name=a.served_model_name, host=a.host, port=a.port,
               args=with_context(cfg["args"], a.max_context), open_browser=False, fit_max_tokens=False)
    sampling = dict(cfg.get("sampling") or {})
    for key in ("temperature", "top_p", "top_k"):
        if getattr(a, key) is not None:
            sampling[key] = getattr(a, key)
    cfg["sampling"] = sampling
    if a.reasoning_effort is not None:
        cfg["reasoning_effort"] = a.reasoning_effort
    return cfg, {} if a.default_max_tokens is None else {"max_tokens": a.default_max_tokens}


if __name__ == "inference_strata_setup":
    sys.exit(main())
