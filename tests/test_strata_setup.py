"""The driver that hands a model to Strata's own setup: what it does when the setup overlooks the file."""

import importlib.util
import pathlib
import unittest
from unittest import mock

SOURCE = pathlib.Path(__file__).resolve().parents[1] / "src/product/service/strata_setup.py"
SPEC = importlib.util.spec_from_file_location("strata_setup", SOURCE)
driver = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(driver)

FILE = pathlib.Path("models") / "MXFP4" / "Renamed-00001-of-00002.gguf"
ARGS = ["setup.py", "--gguf-dir", str(FILE), "--yes", "--custom-label", "Renamed"]


class PrepareTests(unittest.TestCase):
    def prepare(self, *outcomes):
        with mock.patch.object(driver, "run", side_effect=outcomes) as run:
            try:
                return driver.prepare(ARGS, FILE), run
            except SystemExit as refusal:
                return str(refusal), run

    def test_an_overlooked_file_is_handed_over_by_itself(self):
        said, run = self.prepare(SystemExit(f"no model file was found in {FILE.parent}"), "run.json")
        self.assertEqual(said, "run.json")
        self.assertEqual(run.call_args.args[0], ARGS[:4])

    def test_the_second_refusal_is_the_reason(self):
        said, _ = self.prepare(SystemExit(f"no model file was found in {FILE.parent}"), SystemExit("GGUF files are not supported"))
        self.assertEqual(said, "GGUF files are not supported")

    def test_any_other_refusal_stands(self):
        for words in ("the download failed", f"{FILE} is damaged"):
            said, run = self.prepare(SystemExit(words))
            self.assertEqual((said, run.call_count), (words, 1))


if __name__ == "__main__":
    unittest.main()
