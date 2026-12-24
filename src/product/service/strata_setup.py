"""Let the installed Strata prepare a model file with its own setup (embedded in the Rust binary).

Everything about the model comes from the installed release: its scan names the file, its family
tables name the architecture, its setup fetches the engine program of the family through its signed
feed and writes the run configuration. Nothing here knows a model, so a newer Strata brings its new
models with it. The last line printed is the reason when the setup refuses.
"""
import argparse
import json
import os
from pathlib import Path
import re
import subprocess
import sys


def options():
    ap = argparse.ArgumentParser(allow_abbrev=False)
    for name in ("runtime-dir", "model", "home", "shared", "label", "result"):
        ap.add_argument("--" + name, required=True)
    ap.add_argument("--context", type=int, required=True)
    ap.add_argument("--vram-reserve-mib", type=int)
    return ap.parse_args()


def families(setup):
    """Every family table of this release's setup: {family: entry}."""
    found = {}
    for name, table in vars(setup).items():
        if name.endswith("FAMILIES") and isinstance(table, dict):
            found.update({key: entry for key, entry in table.items() if isinstance(entry, dict)})
    return found


def plain(text):
    return re.sub(r"[^a-z0-9]", "", str(text).lower())


def candidates(tables, identity, name):
    """The families the file's own header can belong to, the best named first."""
    arch, stated = identity.get("arch"), identity.get("family")
    fits = [key for key, entry in tables.items()
            if key == stated or (arch and (arch == key or f"{entry.get('arch')}_".startswith(f"{arch}_")))]
    title = plain(name) + plain(identity.get("name") or "")
    return sorted(fits, key=lambda key: plain(tables[key].get("name") or key) not in title)


def closest_size(registry, tables, family, size):
    """The published size the file is run as: the one nearest to its bytes."""
    sizes = {}
    for build in registry.sets:
        if build["family"] == family:
            sizes[build["model"]] = sum(slot["pins"][0].get("size") or 0 for slot in build["slots"]
                                        if slot["pins"] and not slot["optional"])
    known = {model: total for model, total in sizes.items() if total}
    if known:
        return min(known, key=lambda model: abs(known[model] - size))
    return next(iter(tables[family].get("models") or {}), None)


def weight(path):
    shard = re.match(r"(.+)-\d{5}-of-(\d{5})\.gguf\Z", path.name, re.I)
    files = path.parent.glob(f"{shard[1]}-*-of-{shard[2]}.gguf") if shard else [path]
    return sum(file.stat().st_size for file in files)


def recognise(path):
    """(family, size, whether it is a published build), or the reason in Strata's words."""
    from strata_control import model_scan
    setup = model_scan._load_setup()
    seen = model_scan.scan(path)
    builds = [build for build in seen["builds"] if build.get("family") and build.get("model")]
    if builds:
        best = max(builds, key=lambda build: bool(build.get("can_start")))
        return best["family"], best["model"], not best.get("custom")
    tables, identity = families(setup), model_scan.identity(path)
    registry = model_scan.Registry(setup)
    for family in candidates(tables, identity, path.name):
        model = closest_size(registry, tables, family, weight(path))
        if model:
            return family, model, False
    said = " ".join(seen["problems"]) or "Strata does not know this model."
    raise SystemExit(f"{said} (architecture: {identity.get('arch') or 'not stated'})")


def command(a, path, family, model, published):
    from strata_control import custom_models
    args = [sys.executable, "-B", str(Path(a.runtime_dir) / "setup.py"), "--family", family,
            "--model", model, "--gguf-dir", str(path), "--context", str(a.context),
            "--data-dir", str(Path(a.home) / "data"), "--models-dir", a.shared, "--vision", "yes", "--yes", "--no-start", "--no-browser", "--output", "jsonl"]
    if a.vram_reserve_mib is not None:
        args += ["--vram-reserve-mib", str(a.vram_reserve_mib)]
    if not published and family in getattr(custom_models, "SUPPORTED_FAMILIES", ()):
        args += ["--custom-label", a.label]
    return args


def run(args):
    """Run the setup: its lines pass through, its events say how it ended."""
    config, refused = None, None
    child = subprocess.Popen(args, stdin=subprocess.DEVNULL, stdout=subprocess.PIPE, encoding="utf-8",
                             errors="replace")
    with child:
        for line in child.stdout:
            try:
                event = json.loads(line)
            except ValueError:
                print(line.rstrip(), flush=True)
                continue
            if event.get("event") == "done":
                config = event.get("run_config")
            elif event.get("event") == "error":
                refused = " ".join(filter(None, (event.get("message"), event.get("hint"))))
    if child.returncode or not config:
        raise SystemExit(refused or f"Strata's setup ended with code {child.returncode} and wrote no start configuration")
    return config


def overlooked(refusal, path):
    """Whether the setup looked for a published name in the file's folder and never at the file itself."""
    return str(path.parent) in refusal and path.name not in refusal


def prepare(args, path):
    """Run the setup. Under a label some families search the folder for a published name and miss a file
    named otherwise: that file is handed over once more by itself, so that Strata runs it or says why not."""
    try:
        return run(args)
    except SystemExit as refusal:
        if "--custom-label" not in args or not overlooked(str(refusal), path):
            raise
    at = args.index("--custom-label")
    return run(args[:at] + args[at + 2:])


def pictures(cfg):
    """Whether the setup turned the picture reader on: its families name it in keys of their own."""
    return any(("vision" in key or "mmproj" in key) and value and value not in ("off", "none")
               for key, value in cfg.items())


def main():
    a = options()
    path = Path(a.model).absolute()
    for folder in (a.home, a.shared, os.environ["STRATA_COMPONENTS_DIR"]):
        Path(folder).mkdir(parents=True, exist_ok=True)
    sys.path.insert(0, a.runtime_dir)
    family, model, published = recognise(path)
    print(f"Strata runs this file as {family} {model}", flush=True)
    config = prepare(command(a, path, family, model, published), path)
    cfg = json.loads(Path(config).read_text(encoding="utf-8-sig"))
    result = Path(a.result)
    part = result.with_name(result.name + ".part")
    part.write_text(json.dumps({"family": family, "model": model, "vision": pictures(cfg), "config": cfg},
                               indent=1), encoding="utf-8")
    os.replace(part, result)


if __name__ == "__main__":
    main()
