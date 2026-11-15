"""A synthetic stand-in for the installed Strata server, for the adapter's CPU-only tests.

It is not Strata's code. It models the four behaviours Inference Brain's launch adapter
relies on, so a test can check the adapter's side of each contract without a Strata checkout,
an engine or a GPU: strict context overflow unless the configuration asks for fitting, a saved
tuning preset that never overlays an explicit configuration under STRATA_NO_PRESET, the
slot save and restore action with its stock validation, FIFO and idle clock, and (Strata 0.1.58)
a call of an undeclared tool kept as text unless the configuration or the environment asks for
it as a call. The tests copy
this tree into a temporary directory and load `serve/server.py` through the adapter's own
`load_server`, as the adapter loads the real one.
"""
import os
from pathlib import Path
import time


def apply_saved_tuning(cfg):
    """The saved preset overlays the configuration unless the launcher opted out."""
    if os.environ.get("STRATA_NO_PRESET") == "1":
        return cfg
    import strata_control  # found through the runtime's tools/ directory

    return strata_control.presets.overlay(cfg)


def undeclared_tool_calls_setting(cfg):
    """`text` (the default) or `call`: the configuration's word, else the environment's."""
    mode = cfg.get("undeclared_tool_calls")
    if mode is None:
        mode = os.environ.get("STRATA_UNDECLARED_TOOL_CALLS") or "text"
    if mode not in ("text", "call"):
        raise SystemExit(f"undeclared_tool_calls must be text or call, not {mode!r}")
    return mode


class Service:
    """The parts of the server's request path the adapter's policy reaches."""

    fit_max_tokens = False

    def prepare(self, messages, tools, params, max_new=None):
        """(prompt tokens, params, completion budget); a request that cannot fit is refused.

        With `fit_max_tokens` false the completion budget is never clamped: a prompt or a
        prompt plus completion beyond the context is a ValueError, and an unset budget is
        what remains of the context.
        """
        ids = self.encode_prompt(messages, tools, params)
        context = self.engine.max_context
        room = context - len(ids)
        if room < 0 or (max_new is None and room == 0):
            raise ValueError(f"the prompt of {len(ids)} tokens exceeds the context of {context}")
        budget = room if max_new is None else max_new
        if budget > room:
            if not self.fit_max_tokens:
                raise ValueError(
                    f"the prompt of {len(ids)} tokens plus {budget} new tokens exceeds the context of {context}")
            budget = room
        return ids, params, budget

    def slot_action(self, slot, action, filename):
        """Save or restore slot 0 in `slot_save_path`: (HTTP status, JSON body)."""
        if slot != "0":
            return 400, {"error": "invalid slot"}
        if not filename or Path(filename).name != filename or filename in (".", ".."):
            return 400, {"error": "invalid filename"}
        if not self.loaded():
            return 409, {"error": "no model loaded"}
        path = Path(self.slot_save_path) / filename
        if action == "restore" and not path.is_file():
            return 404, {"error": "no such state file"}
        with self.status_lock:
            self.status["queued"] += 1
        with self.fifo:
            with self.status_lock:
                self.status["queued"] -= 1
                self.status["busy"] = True
            try:
                info = self.engine.session_file(action, path)
            finally:
                with self.status_lock:
                    self.status["busy"] = False
                self.last_request_at = time.time()
        if action == "save":
            return 200, {"n_saved": info["tokens"], "n_written": info["bytes"]}
        return 200, {"n_restored": info["tokens"], "n_read": info["bytes"]}
