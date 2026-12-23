"""Runs the Qwen4 conversion script against a stand-in for Strata's own setup modules."""

import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

SCRIPT = Path(__file__).resolve().parents[1] / "src/product/service/strata_qwen4_main.py"
SETUP = """
from contextlib import nullcontext as qwen4_move_no_network
def qwen4_tokenizer_raw(model, out, own=False):
    return {"tokenizer.json": out}
def qwen4_main_prepare(paths, pack, table, tokenizer, draft, vision, *, build):
    return {"ok": True, "message": f"{build} {draft.name if draft else None}"}
"""
FAMILY = """
TOKENIZER_DIR = "tokenizer"
MTP_FILE = "draft.strata"
def main_paths(folder, build):
    return {"dir": folder / "main" / build}
"""


class StrataConversionScript(unittest.TestCase):
    def convert(self, draft: bool) -> dict:
        with tempfile.TemporaryDirectory() as temp:
            root = Path(temp)
            (root / "strata_control").mkdir()
            (root / "setup.py").write_text(SETUP, encoding="utf-8")
            (root / "strata_control/qwen4_family.py").write_text(FAMILY, encoding="utf-8")
            if draft:
                (root / "draft.strata").touch()
            result = root / "result.json"
            words = [root, root / "compact.strata", root / "table.gguf", root, "Compact", result, root / "own"]
            subprocess.run(
                [sys.executable, "-I", "-B", "-c", SCRIPT.read_text(encoding="utf-8"), *map(str, words)],
                check=True,
                timeout=60,
            )
            return json.loads(result.read_text(encoding="utf-8"))

    def test_the_draft_layer_beside_the_pack_is_converted_with_it(self) -> None:
        self.assertEqual(self.convert(draft=True), {"ok": True, "reason": None, "message": "Compact draft.strata"})

    def test_a_pack_without_a_draft_layer_converts(self) -> None:
        self.assertEqual(self.convert(draft=False), {"ok": True, "reason": None, "message": "Compact None"})


if __name__ == "__main__":
    unittest.main()
