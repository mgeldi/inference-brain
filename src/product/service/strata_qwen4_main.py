"""Convert a Qwen4 `.strata` tier for the main Strata engine with the installed Control's converter.

The engine of the Qwen4 component reads that conversion and no longer the `.strata` file: this
runs the Control's own one-time preparation (the dense GGUF, the engine pack with its tokenizer,
the expert profile and the draft layer's runtime directory) in the folder it is given, with every
download and package install of its setup refused. The outcome is written as JSON for the caller, so a
refusal or a failure comes back as one plain reason.
"""
import json
import sys
import traceback
from pathlib import Path

root, pack, table, component, build, result, folder = sys.argv[1:8]
sys.path[:0] = [root, str(Path(root) / "tools")]
import setup
from strata_control import qwen4_family as family

pack, table, component, result, folder = map(Path, (pack, table, component, result, folder))


def outcome(ok, reason=None, message=None):
    result.write_text(json.dumps({"ok": bool(ok), "reason": reason, "message": message}), encoding="utf-8")


try:
    tokenizer = setup.qwen4_tokenizer_raw(pack, component / family.TOKENIZER_DIR, own=True)
    if tokenizer is None:
        raise SystemExit("Put the four released Qwen4 tokenizer files in tokenizer/ beside the pack.")
    draft = pack.with_file_name(family.MTP_FILE)
    folder.mkdir(exist_ok=True)
    paths = family.main_paths(folder, build)
    with setup.qwen4_move_no_network():
        done = setup.qwen4_main_prepare(paths, pack, table, tokenizer, draft if draft.is_file() else None,
                                        None, build=build)
    outcome(done.get("ok"), done.get("reason"), done.get("message"))
except SystemExit as stop:
    reason = stop.code if isinstance(stop.code, str) and stop.code else None
    outcome(False, "failed", reason or "Strata stopped at a conversion step; what it printed is in the job log")
except Exception as error:  # noqa: BLE001 - the caller reads the typed reason, the log keeps the trace
    traceback.print_exc()
    outcome(False, "failed", str(error) or type(error).__name__)
