"""THIRD-PARTY-NOTICES.txt is built the way scripts/generate-third-party-notices.py says.

Synthetic packages only: the real notices file is compared with the generator by the desktop gate
(scripts/check-desktop.sh), which has the installed npm packages it needs.
"""
import importlib.util
import json
import shutil
import tempfile
import unittest
from pathlib import Path
from unittest import mock

ROOT = Path(__file__).resolve().parents[1]
SCRIPT = ROOT / "scripts" / "generate-third-party-notices.py"
APACHE = (ROOT / "LICENSE-APACHE").read_text(encoding="utf-8")


def generator():
    spec = importlib.util.spec_from_file_location("generate_third_party_notices", SCRIPT)
    assert spec and spec.loader
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def record(name, licence, texts, ecosystem="Rust crate"):
    return {"ecosystem": ecosystem, "name": name, "version": "1.0.0", "licence": licence, "texts": texts}


class NoticesTests(unittest.TestCase):
    def setUp(self):
        self.gen = generator()
        self.apache = self.gen.normalized(APACHE)
        self.temp = Path(tempfile.mkdtemp(prefix="inference-notices-"))
        self.addCleanup(shutil.rmtree, self.temp, True)

    def test_a_rewrapped_apache_text_keeps_only_what_the_package_adds(self):
        rewrapped = "Copyright 2030 Example Authors\n\n" + "\n".join(
            "    " + line.strip() for line in self.apache.split("\n")
        )
        short = self.gen.shortened(self.gen.normalized(rewrapped), self.gen.apache_canonical(self.apache))
        self.assertEqual(short, "Copyright 2030 Example Authors\n\n" + self.gen.APACHE_REFERENCE)

    def test_a_changed_apache_text_is_kept_whole(self):
        changed = self.apache.replace("perpetual", "temporary", 1)
        self.assertEqual(self.gen.shortened(changed, self.gen.apache_canonical(self.apache)), changed)

    def test_licence_files_are_found_by_name_with_lf_line_ends(self):
        (self.temp / "LICENSE-MIT").write_bytes(b"MIT\r\nCopyright Example\r\n\r\n")
        (self.temp / "copying.txt").write_bytes(b"Text  \n")
        (self.temp / "README.md").write_bytes(b"not a licence")
        found = self.gen.licence_files(self.temp)
        self.assertEqual(found, [("copying.txt", "Text"), ("LICENSE-MIT", "MIT\nCopyright Example")])

    def test_one_text_is_printed_once_for_every_package_that_ships_it(self):
        mit = "MIT License\n\nCopyright Example"
        records = [
            record("beta", "MIT", [("LICENSE", mit)]),
            record("alpha", "MIT", [("LICENSE", mit.replace("\n\n", "\n"))]),
            record("gamma", "MPL-2.0", []),
        ]
        text = self.gen.render(records, self.apache)
        self.assertEqual(text.count("Copyright Example"), 1)
        self.assertIn("LICENCE TEXT 1 of 1, used by:\n  alpha 1.0.0 (LICENSE)\n  beta 1.0.0 (LICENSE)", text)
        self.assertIn("https://crates.io/crates/gamma/1.0.0", text)
        self.assertNotIn("\r", text)
        self.assertEqual(text, self.gen.render(list(reversed(records)), self.apache))

    def write_package(self, directory, name, deps):
        directory.mkdir(parents=True)
        manifest = {"name": name, "version": "1.0.0", "license": "MIT", "dependencies": deps}
        (directory / "package.json").write_text(json.dumps(manifest), encoding="utf-8")
        (directory / "LICENSE").write_text(f"{name} licence", encoding="utf-8")

    def test_npm_dependencies_resolve_the_way_node_resolves_them(self):
        ui = self.temp / "ui"
        self.write_package(ui / "node_modules/app-dep", "app-dep", {"nested": "1", "hoisted": "1"})
        self.write_package(ui / "node_modules/app-dep/node_modules/nested", "nested", {})
        self.write_package(ui / "node_modules/hoisted", "hoisted", {})
        self.write_package(ui / "node_modules/dev-only", "dev-only", {})
        manifest = {"dependencies": {"app-dep": "1"}, "devDependencies": {"dev-only": "1"}}
        (ui / "package.json").write_text(json.dumps(manifest), encoding="utf-8")
        with mock.patch.object(self.gen, "UI", ui):
            names = sorted(r["name"] for r in self.gen.npm_packages())
        self.assertEqual(names, ["app-dep", "hoisted", "nested"])

    def test_a_pnpm_package_finds_its_dependencies_beside_it_in_the_store(self):
        ui = self.temp / "ui"
        store = ui / "node_modules/.pnpm/app-dep@1.0.0/node_modules"
        self.write_package(store / "app-dep", "app-dep", {"inner": "1"})
        self.write_package(store / "inner", "inner", {})
        with mock.patch.object(self.gen, "UI", ui):
            found = self.gen.resolve_npm("inner", (store / "app-dep").resolve())
        self.assertEqual(found, (store / "inner").resolve())

if __name__ == "__main__":
    unittest.main()
