"""`scripts/generate-python-locks.py --check` on the committed locks, and what it refuses.

The check is offline: it reads python-locks/ and the Rust module the script writes, and fails when a
file differs from the spec, a requirement lacks a hash or a pin, the engine is not at the spec's
version, uv.lock and requirements.txt disagree, or a locked package has no wheel. Each refusal is
tried on a copy of the real files with one thing changed, so the real files are never touched and
nothing here needs uv or the network.
"""
import importlib.util
import re
import shutil
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SCRIPT = ROOT / "scripts" / "generate-python-locks.py"


def load_script():
    spec = importlib.util.spec_from_file_location("generate_python_locks", SCRIPT)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


class RealLocksTests(unittest.TestCase):
    def test_native_windows_wheels_have_reviewed_inputs_and_complete_hash_locks(self):
        script = load_script()
        entries = script.load_windows_spec()
        self.assertEqual({engine.id for engine, _ in entries}, {"freetoken", "vllm"})
        for engine, metadata in entries:
            self.assertEqual(script.check_windows_pair(engine, metadata), [])

    def test_direct_wheels_must_match_their_distribution_and_declared_hash(self):
        script = load_script()
        digest = "a" * 64
        good = f"engine @ https://example.invalid/engine-1.2.3%2Bcuda-py3-none-any.whl#sha256={digest} --hash=sha256:{digest}"
        self.assertEqual(script.parse_requirements(good, "fixture")["engine"][0][0], "1.2.3+cuda")
        for bad in [good.replace("engine @", "other @"), good.replace("#sha256=" + digest, "#sha256=" + "b" * 64), good.replace("https://", "http://")]:
            with self.subTest(bad=bad), self.assertRaises(script.LockError):
                script.parse_requirements(bad, "fixture")
    def test_the_committed_locks_pass_the_offline_check(self):
        script = load_script()
        self.assertEqual(script.run_check(script.load_spec(), online=False), [])

    def test_every_engine_of_the_spec_is_pinned_to_a_version_that_resolved(self):
        script = load_script()
        for engine in script.load_spec():
            for platform in engine.platforms:
                text = (engine.directory(platform) / "requirements.txt").read_text()
                packages = script.parse_requirements(text, engine.id)
                versions = {row[0] for row in packages[script.normalize(engine.distribution)]}
                self.assertEqual(versions, {engine.version}, engine.id)

    def test_every_requirement_has_a_hash_and_the_installer_flags_are_in_the_header(self):
        script = load_script()
        for engine in script.load_spec():
            text = (engine.directory(engine.platforms[0]) / "requirements.txt").read_text()
            self.assertIn("--require-hashes --no-deps --only-binary=:all:", text.splitlines()[3])
            for name, rows in script.parse_requirements(text, engine.id).items():
                for version, _marker, hashes in rows:
                    self.assertTrue(hashes, f"{engine.id}: {name} {version} has no hash")

    def test_the_gate_runs_the_check(self):
        self.assertIn("generate-python-locks.py --check", (ROOT / "scripts" / "check.sh").read_text())


class RefusalTests(unittest.TestCase):
    def setUp(self):
        self.script = load_script()
        self.tmp = Path(tempfile.mkdtemp(prefix="python-locks-test-"))
        self.addCleanup(shutil.rmtree, self.tmp, True)
        shutil.copytree(ROOT / "python-locks", self.tmp / "python-locks")
        module = self.tmp / "src/product/recipes/python_lock_data.rs"
        module.parent.mkdir(parents=True)
        shutil.copy(self.script.RUST_MODULE, module)
        self.script.ROOT = self.tmp
        self.script.LOCKS = self.tmp / "python-locks"
        self.script.SPEC = self.tmp / "python-locks/spec.toml"
        self.script.RUST_MODULE = module

    def problems(self):
        return self.script.run_check(self.script.load_spec(self.script.SPEC), online=False)

    def edit(self, relative, old, new):
        path = self.tmp / relative
        text = path.read_text()
        self.assertIn(old, text)
        path.write_text(text.replace(old, new, 1))

    def test_the_copy_passes(self):
        self.assertEqual(self.problems(), [])

    def test_a_changed_native_windows_dependency_hash_is_refused(self):
        path = "python-locks/vllm/windows-x86_64/requirements.txt"
        self.edit(path, self.first_hash(path), "b" * 64)
        self.assertTrue(any("reviewed hash" in problem for problem in self.problems()))

    def test_metadata_refresh_refuses_an_unreviewed_lock_without_rewriting_rust(self):
        before = self.script.RUST_MODULE.read_bytes()
        path = "python-locks/vllm/windows-x86_64/requirements.txt"
        self.edit(path, self.first_hash(path), "b" * 64)
        with self.assertRaises(self.script.LockError):
            self.script.write_metadata(self.script.load_spec(self.script.SPEC))
        self.assertEqual(self.script.RUST_MODULE.read_bytes(), before)

    def test_a_version_changed_in_the_spec_alone_is_out_of_date(self):
        self.edit("python-locks/spec.toml", 'version = "0.35.0"', 'version = "0.36.0"')
        found = "\n".join(self.problems())
        self.assertIn("vllm/linux-x86_64: pyproject.toml differs from the spec", found)
        self.assertIn("the spec says 0.36.0", found)
        self.assertIn("python_lock_data.rs differs", found)

    def test_an_edited_pin_in_the_requirements_is_found(self):
        self.edit("python-locks/vllm/linux-x86_64/requirements.txt", "vllm==0.35.0 ;", "vllm==0.35.1 ;")
        found = "\n".join(self.problems())
        self.assertIn("holds vllm 0.35.1, the spec says 0.35.0", found)
        self.assertIn("uv.lock", found)

    def test_a_requirement_without_a_hash_is_refused(self):
        path = self.tmp / "python-locks/freetoken/linux-x86_64/requirements.txt"
        lines = path.read_text().splitlines(keepends=True)
        start = next(i for i, line in enumerate(lines) if line.startswith("annotated-doc=="))
        # Drop the hash lines of the first package; its own line keeps the `\` and joins the next pin.
        del lines[start + 1 : start + 3]
        lines[start] = lines[start].rstrip("\\\n") + "\n"
        path.write_text("".join(lines))
        self.assertTrue(any("not a pinned requirement with hashes" in p for p in self.problems()))

    def test_an_unpinned_or_url_requirement_is_refused(self):
        for line in ["requests>=2 \\\n    --hash=sha256:" + "a" * 64 + "\n",
                     "pkg @ https://example.org/pkg.whl \\\n    --hash=sha256:" + "a" * 64 + "\n"]:
            with self.subTest(line=line):
                with self.assertRaises(self.script.LockError):
                    self.script.parse_requirements(line, "x")

    def test_a_package_that_only_one_file_holds_is_found(self):
        self.edit("python-locks/freetoken/linux-x86_64/uv.lock", 'name = "einops"', 'name = "einops-gone"')
        self.assertTrue(any("einops" in p and "does not" in p for p in self.problems()))

    def test_a_locked_package_without_a_wheel_is_refused(self):
        path = self.tmp / "python-locks/freetoken/linux-x86_64/uv.lock"
        lines = path.read_text().splitlines(keepends=True)
        start = next(i for i, line in enumerate(lines) if line.strip() == 'name = "einops"')
        end = next(i for i in range(start, len(lines)) if lines[i].startswith("[[package]]"))
        block = "".join(lines[start:end])
        stripped = block[: block.index("wheels = [")] + "\n"
        path.write_text("".join(lines[:start]) + stripped + "".join(lines[end:]))
        self.assertTrue(any("einops" in p and "no wheel" in p for p in self.problems()))

    def first_hash(self, relative):
        text = (self.tmp / relative).read_text()
        return re.search(r"--hash=sha256:([0-9a-f]{64})", text).group(1)

    def test_a_changed_hash_in_the_embedded_requirements_fails_the_check(self):
        # The reviewer's probe: requirements.txt is what the binary embeds and pip enforces.
        relative = "python-locks/vllm/linux-x86_64/requirements.txt"
        self.edit(relative, "--hash=sha256:" + self.first_hash(relative), "--hash=sha256:dead" + "0" * 60)
        found = "\n".join(self.problems())
        self.assertIn("has the hash dead000000000000... that uv.lock does not", found)
        self.assertIn("lacks the hash", found)

    def test_a_hash_dropped_from_the_requirements_or_the_lock_is_found(self):
        relative = "python-locks/freetoken/linux-x86_64/requirements.txt"
        digest = self.first_hash(relative)
        path = self.tmp / relative
        # Drop the last hash of the first package: keep its line, lose one digest.
        lines = path.read_text().splitlines(keepends=True)
        start = next(i for i, line in enumerate(lines) if line.startswith("annotated-doc=="))
        lines[start + 1] = lines[start + 1].rstrip("\\\n").rstrip() + "\n"
        del lines[start + 2]
        path.write_text("".join(lines))
        self.assertTrue(any("lacks the hash" in p for p in self.problems()), digest)

    def test_a_changed_hash_in_uv_lock_alone_is_found(self):
        relative = "python-locks/vllm/linux-x86_64/uv.lock"
        text = (self.tmp / relative).read_text()
        digest = re.search(r'hash = "sha256:([0-9a-f]{64})"', text).group(1)
        self.edit(relative, digest, "beef" + "0" * 60)
        self.assertTrue(any("that uv.lock does not" in p for p in self.problems()))

    @unittest.skipUnless(shutil.which("uv"), "uv is not installed")
    def test_a_changed_marker_is_found_by_comparing_with_uv_export(self):
        self.edit(
            "python-locks/vllm/linux-x86_64/requirements.txt",
            "networkx==3.6.1 ; python_full_version < '3.12'",
            "networkx==3.6.1 ; python_full_version < '3.0'",
        )
        found = "\n".join(self.problems())
        self.assertIn("under the marker `python_full_version < '3.0'", found)
        self.assertIn("uv export has networkx 3.6.1 under the marker `python_full_version < '3.12'", found)

    def test_a_marker_in_other_words_is_the_same_marker(self):
        old = ("(implementation_name != 'PyPy' and platform_python_implementation != 'PyPy') or "
               "(implementation_name == 'pypy' and platform_python_implementation == 'PyPy')")
        new = ("(implementation_name != 'PyPy' and implementation_name != 'pypy' and "
               "platform_python_implementation != 'PyPy') or implementation_name == 'pypy'")
        same = self.script.same_marker
        self.assertTrue(same(old, new))
        self.assertTrue(same("python_full_version < '3.11'", "python_full_version < '3.11.0'"))
        for one, other in [
            (old, new.replace("== 'pypy'", "== 'cpython'")),
            ("python_full_version < '3.9'", "python_full_version < '3.10'"),
            ("python_full_version < '3.11'", "python_full_version <= '3.11'"),
            ("python_full_version <= '3.11'", "python_full_version < '3.11.1'"),
            ("sys_platform == 'linux'", ""),
            ("sys_platform > 'a'", "sys_platform > 'b'"),
        ]:
            with self.subTest(one=one, other=other):
                self.assertFalse(same(one, other))

    def test_without_uv_the_markers_are_not_compared_and_the_check_says_so(self):
        original = self.script.shutil.which
        self.addCleanup(setattr, self.script.shutil, "which", original)
        self.script.shutil.which = lambda name, *a, **k: None
        notes = []
        self.assertEqual(self.script.run_check(self.script.load_spec(self.script.SPEC), False, notes), [])
        self.assertTrue(any("markers" in note for note in notes), notes)

    def test_a_missing_file_says_to_run_the_generator(self):
        (self.tmp / "python-locks/vllm/linux-x86_64/uv.lock").unlink()
        self.assertTrue(any("run scripts/generate-python-locks.py" in p for p in self.problems()))

    def test_a_directory_the_spec_does_not_know_is_stray(self):
        (self.tmp / "python-locks/vllm/unknown-platform").mkdir()
        self.assertTrue(any("not in the spec" in p for p in self.problems()))

    def test_the_spec_refuses_a_platform_it_has_no_marker_for(self):
        self.edit("python-locks/spec.toml", '"linux-x86_64"', '"beos-ppc"')
        with self.assertRaises(self.script.LockError):
            self.script.load_spec(self.script.SPEC)


if __name__ == "__main__":
    unittest.main()
