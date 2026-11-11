"""The privacy gate's staged mode, its file-name scan and its handling of NUL bytes.

`tests/test_privacy_gate.py` covers the patterns. This file covers what the pre-commit hook relies
on, with synthetic patterns only (the real private pattern file is never read):

- `--staged` scans the blob each staged path will commit, not the working copy, so a staged leak
  cannot hide behind a clean working tree and an unstaged leak is not part of the commit;
- the name of every scanned path is matched too, and a finding in a name masks what matched;
- a file with a NUL byte is scanned as it is and never passes unread, and so is its text with
  the NULs taken out (UTF-16 is text with a NUL after every character);
- `.githooks/pre-commit` runs the gate in staged mode, shown end to end with a real `git commit`.

Fixtures are assembled from pieces so this file stays clean under the gate it tests.
"""
import os
import shlex
import shutil
import stat
import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
GATE = ROOT / "scripts" / "privacy-gate.sh"
HOOK = ROOT / ".githooks" / "pre-commit"

HOME_PATH = "/home/" + "alice/models"
EMAIL = "bob" + "@" + "mailbox.net"
PRIVATE_WORD = "secret" + "word"
OTHER_PRIVATE_WORD = "hidden" + "name"
USER_ARGS = ["-c", "user.name=Test", "-c", "user.email=test@example.invalid"]


class GateRepoCase(unittest.TestCase):
    """A scratch git repository and a way to run the gate on it."""

    def setUp(self):
        self.temp = tempfile.TemporaryDirectory(prefix="inference-privacy-staged-")
        self.addCleanup(self.temp.cleanup)
        self.repo = Path(self.temp.name) / "repo"
        self.repo.mkdir()
        self.git("init", "-q")

    def environment(self, **overrides):
        env = {
            key: value for key, value in os.environ.items()
            if not key.startswith(("INFERENCE_BRAIN_", "GIT_"))
        }
        env["GIT_CONFIG_GLOBAL"] = os.devnull
        env["GIT_CONFIG_NOSYSTEM"] = "1"
        env.update(overrides)
        return env

    def git(self, *args, **overrides):
        subprocess.run(
            ["git", "-C", str(self.repo), *args],
            check=True, capture_output=True, env=self.environment(**overrides),
        )

    def commit(self, message="commit"):
        self.git(*USER_ARGS, "commit", "-q", "-m", message)

    def write(self, relative, content, stage=False):
        path = self.repo / relative
        path.parent.mkdir(parents=True, exist_ok=True)
        if isinstance(content, bytes):
            path.write_bytes(content)
        else:
            path.write_text(content, encoding="utf-8", newline="\n")
        if stage:
            self.git("add", "--", relative)
        return path

    def patterns(self, *lines):
        path = Path(self.temp.name) / "patterns.txt"
        path.write_text("\n".join(lines) + "\n", encoding="utf-8", newline="\n")
        return path

    def gate(self, *flags, patterns=None, **overrides):
        extra = {} if patterns is None else {"INFERENCE_BRAIN_PRIVACY_PATTERNS": str(patterns)}
        result = subprocess.run(
            ["bash", str(GATE), "--root", str(self.repo), *flags],
            env=self.environment(**extra, **overrides), text=True, capture_output=True,
        )
        return result.returncode, result.stdout + result.stderr

    def staged(self, **kwargs):
        return self.gate("--staged", **kwargs)


class StagedModeTests(GateRepoCase):
    def test_a_staged_leak_is_found_even_when_the_working_copy_is_clean(self):
        self.write("notes.txt", "write to " + EMAIL + "\n", stage=True)
        self.write("notes.txt", "nothing personal\n")

        code, output = self.gate()
        self.assertEqual(code, 0, "the tree scan reads the working copy, which is clean now")
        code, output = self.staged()
        self.assertEqual(code, 1, output)
        self.assertIn("notes.txt:1: email", output)

    def test_a_leak_only_in_the_working_copy_is_not_part_of_the_commit(self):
        self.write("notes.txt", "nothing personal\n", stage=True)
        self.write("notes.txt", HOME_PATH + "\n")

        code, output = self.staged()
        self.assertEqual(code, 0, output)
        self.assertIn("(1 files,", output)
        code, output = self.gate()
        self.assertEqual(code, 1, "the tree scan still sees the working copy")
        self.assertIn("notes.txt:1: home-path", output)

    def test_untracked_ignored_and_unstaged_files_are_not_scanned(self):
        self.write(".gitignore", "scratch/\n", stage=True)
        self.write("scratch/leak.txt", HOME_PATH + "\n")
        self.write("untracked.txt", HOME_PATH + "\n")
        self.write("tracked.txt", "clean\n", stage=True)
        self.commit()
        self.write("tracked.txt", HOME_PATH + "\n")

        code, output = self.staged()
        self.assertEqual(code, 0, output)
        self.assertIn("(0 files,", output)

    def test_only_what_the_commit_changes_is_scanned(self):
        self.write("old.txt", HOME_PATH + "\n", stage=True)
        self.commit()
        self.write("new.txt", "clean\n", stage=True)

        code, output = self.staged()
        self.assertEqual(code, 0, "an old leak is the tree scan's business, not this commit's")
        self.assertIn("(1 files,", output)
        code, output = self.gate()
        self.assertEqual(code, 1, output)
        self.assertIn("old.txt:1: home-path", output)

    def test_the_scan_works_before_the_first_commit_and_with_nothing_staged(self):
        code, output = self.staged()
        self.assertEqual(code, 0, output)
        self.assertIn("(0 files,", output)

        self.write("first.txt", "write to " + EMAIL + "\n", stage=True)
        code, output = self.staged()
        self.assertEqual(code, 1, output)
        self.assertIn("first.txt:1: email", output)

    def test_a_deleted_path_has_no_content_to_scan(self):
        self.write("gone.txt", HOME_PATH + "\n", stage=True)
        self.commit()
        self.git("rm", "-q", "--", "gone.txt")

        code, output = self.staged()
        self.assertEqual(code, 0, output)

    def test_a_renamed_file_is_scanned_under_its_new_name(self):
        self.write("before.txt", HOME_PATH + "\n", stage=True)
        self.commit()
        self.git("mv", "before.txt", "after.txt")

        code, output = self.staged()
        self.assertEqual(code, 1, output)
        self.assertIn("after.txt:1: home-path", output)
        self.assertNotIn("before.txt", output)

    def test_the_private_patterns_apply_to_the_staged_blob_and_are_not_echoed(self):
        patterns = self.patterns("# comment", PRIVATE_WORD)
        self.write("b.txt", "clean\nhas " + PRIVATE_WORD + "\n", stage=True)
        self.write("b.txt", "clean\n")

        code, output = self.staged(patterns=patterns)
        self.assertEqual(code, 1, output)
        self.assertIn("b.txt:2: private:2", output)
        self.assertNotIn(PRIVATE_WORD, output)

    def test_a_staged_file_name_with_spaces_is_reported_intact(self):
        self.write("my notes.txt", "ok\n" + HOME_PATH + "\n", stage=True)

        code, output = self.staged()
        self.assertEqual(code, 1, output)
        self.assertIn("my notes.txt:2: home-path", output)

    @unittest.skipIf(os.name == "nt", "creating Unix symlinks needs privileges on Windows")
    def test_a_staged_symlink_is_scanned_by_its_target_and_a_lockfile_is_skipped(self):
        (self.repo / "models").symlink_to("/home/" + "alice/models")
        (self.repo / "Cargo.lock").symlink_to("/home/" + "bob/Cargo.lock")
        self.git("add", "--", "models", "Cargo.lock")
        self.write("dir/Cargo.lock", HOME_PATH + "\n", stage=True)
        for name in ("models", "Cargo.lock"):
            (self.repo / name).unlink()
            (self.repo / name).write_text("clean\n", encoding="utf-8", newline="\n")

        code, output = self.staged()
        self.assertEqual(code, 1, output)
        self.assertIn("models:1: home-path", output)
        self.assertIn("Cargo.lock:1: home-path", output, "a link named Cargo.lock is not the lockfile")
        self.assertNotIn("dir/Cargo.lock", output, "a regular lockfile is skipped at any depth")
        self.assertNotIn("alice", output)

    def test_a_submodule_entry_is_not_text(self):
        sha = "1234567890abcdef1234567890abcdef12345678"
        self.git("update-index", "--add", "--cacheinfo", f"160000,{sha},vendor/sub")
        self.write("README.md", "clean\n", stage=True)

        code, output = self.staged()
        self.assertEqual(code, 0, output)
        self.assertIn("(1 files,", output)

    def test_the_index_the_commit_uses_is_the_one_scanned(self):
        # `git commit -a` and `git commit <path>` hand the hook a temporary index.
        self.write("notes.txt", "clean\n", stage=True)
        other = Path(self.temp.name) / "other-index"
        self.write("notes.txt", HOME_PATH + "\n")
        self.git("add", "--", "notes.txt", GIT_INDEX_FILE=str(other))
        self.write("notes.txt", "clean again\n")

        code, output = self.staged()
        self.assertEqual(code, 0, output)
        code, output = self.staged(GIT_INDEX_FILE=str(other))
        self.assertEqual(code, 1, output)
        self.assertIn("notes.txt:1: home-path", output)

    def test_the_usage_names_the_staged_flag(self):
        result = subprocess.run(
            ["bash", str(GATE), "--staged", "--nonsense"], text=True, capture_output=True)
        self.assertEqual(result.returncode, 2, result.stdout + result.stderr)
        self.assertIn("[--staged]", result.stderr)


class FileNameTests(GateRepoCase):
    def test_a_private_pattern_in_a_file_name_is_found_and_masked(self):
        patterns = self.patterns(PRIVATE_WORD)
        self.write("report-for-" + PRIVATE_WORD + ".txt", "clean\n", stage=True)

        for flags in ((), ("--staged",)):
            with self.subTest(flags=flags):
                code, output = self.gate(*flags, patterns=patterns)
                self.assertEqual(code, 1, output)
                self.assertIn("report-for-***.txt:name: private:1", output)
                self.assertNotIn(PRIVATE_WORD, output)

    def test_an_email_address_in_a_file_name_is_found(self):
        self.write("report-for-" + EMAIL + ".txt", "clean\n", stage=True)

        for flags in ((), ("--staged",)):
            with self.subTest(flags=flags):
                code, output = self.gate(*flags)
                self.assertEqual(code, 1, output)
                self.assertIn("***:name: email", output, "the address is the whole name")
                self.assertNotIn("mailbox", output)

    def test_a_directory_name_counts_and_every_match_in_a_name_is_masked(self):
        patterns = self.patterns(PRIVATE_WORD, OTHER_PRIVATE_WORD + "[0-9]")
        self.write(f"{PRIVATE_WORD}/{OTHER_PRIVATE_WORD}1-and-{OTHER_PRIVATE_WORD}2.txt", "x\n", stage=True)

        code, output = self.gate(patterns=patterns)
        self.assertEqual(code, 1, output)
        self.assertIn("***/***-and-***.txt:name: private:1", output)
        self.assertIn("***/***-and-***.txt:name: private:2", output)
        self.assertNotIn(PRIVATE_WORD, output)
        self.assertNotIn(OTHER_PRIVATE_WORD, output)

    @unittest.skipIf(os.name == "nt", "Windows filenames cannot contain a newline")
    def test_a_name_with_a_newline_keeps_its_own_line(self):
        patterns = self.patterns(PRIVATE_WORD)
        self.write("first\nsecond-" + PRIVATE_WORD, "x\n")
        self.write("third.txt", "clean\n")

        code, output = self.gate(patterns=patterns)
        self.assertEqual(code, 1, output)
        self.assertIn("first second-***:name: private:1", output)
        self.assertNotIn("third.txt", output)

    def test_ordinary_names_pass(self):
        self.write("assets/icon@2x.png", "x\n", stage=True)
        self.write("src/home/lib.rs", "x\n", stage=True)
        self.write("docs/my notes.md", "x\n", stage=True)

        for flags in ((), ("--staged",)):
            with self.subTest(flags=flags):
                code, output = self.gate(*flags, patterns=self.patterns(PRIVATE_WORD))
                self.assertEqual(code, 0, output)


class MaskedNamesTests(GateRepoCase):
    """A path is printed in a finding of its content as well as in one of its name."""

    def test_a_private_match_in_a_name_is_masked_in_a_content_finding_too(self):
        patterns = self.patterns(PRIVATE_WORD)
        self.write(PRIVATE_WORD + "-file.txt", "has " + PRIVATE_WORD + " inside\n", stage=True)

        for flags in ((), ("--staged",)):
            with self.subTest(flags=flags):
                code, output = self.gate(*flags, patterns=patterns)
                self.assertEqual(code, 1, output)
                self.assertIn("***-file.txt:1: private:1", output)
                self.assertIn("***-file.txt:name: private:1", output)
                self.assertNotIn(PRIVATE_WORD, output)

    def test_a_private_match_in_a_name_is_masked_when_only_a_public_pattern_hits_the_content(self):
        patterns = self.patterns(PRIVATE_WORD)
        self.write("dir-" + PRIVATE_WORD + "/notes.txt", "write to " + EMAIL + "\n", stage=True)

        for flags in ((), ("--staged",)):
            with self.subTest(flags=flags):
                code, output = self.gate(*flags, patterns=patterns)
                self.assertEqual(code, 1, output)
                self.assertIn("dir-***/notes.txt:1: email", output)
                self.assertNotIn(PRIVATE_WORD, output)

    @unittest.skipIf(os.name == "nt", "creating Unix symlinks needs privileges on Windows")
    def test_a_symlink_and_a_file_with_nul_bytes_are_masked_by_their_own_names(self):
        patterns = self.patterns(PRIVATE_WORD)
        (self.repo / (PRIVATE_WORD + "-link")).symlink_to("/home/" + "alice/models")
        self.write(PRIVATE_WORD + ".bin", b"\x00" + HOME_PATH.encode() + b"\n")
        self.git("add", "--", PRIVATE_WORD + "-link", PRIVATE_WORD + ".bin")

        for flags in ((), ("--staged",)):
            with self.subTest(flags=flags):
                code, output = self.gate(*flags, patterns=patterns)
                self.assertEqual(code, 1, output)
                self.assertIn("***-link:1: home-path", output)
                self.assertIn("***.bin:1: home-path", output)
                self.assertNotIn(PRIVATE_WORD, output)

    def test_every_name_in_the_output_is_masked_with_everything_that_matched_in_it(self):
        patterns = self.patterns(PRIVATE_WORD, OTHER_PRIVATE_WORD + "[0-9]")
        self.write(f"{PRIVATE_WORD}/{OTHER_PRIVATE_WORD}1.txt", "has " + PRIVATE_WORD + "\n", stage=True)

        code, output = self.gate(patterns=patterns)
        self.assertEqual(code, 1, output)
        self.assertIn("***/***.txt:1: private:1", output)
        self.assertNotIn(PRIVATE_WORD, output)
        self.assertNotIn(OTHER_PRIVATE_WORD, output)


class SubmoduleNameTests(GateRepoCase):
    def test_the_path_of_a_submodule_is_scanned_like_any_other_name(self):
        patterns = self.patterns(PRIVATE_WORD)
        sha = "1234567890abcdef1234567890abcdef12345678"
        self.git("update-index", "--add", "--cacheinfo", f"160000,{sha},vendor/{PRIVATE_WORD}-sub")
        (self.repo / "vendor" / (PRIVATE_WORD + "-sub")).mkdir(parents=True)
        self.write("README.md", "clean\n", stage=True)

        for flags in ((), ("--staged",)):
            with self.subTest(flags=flags):
                code, output = self.gate(*flags, patterns=patterns)
                self.assertEqual(code, 1, output)
                self.assertIn("vendor/***-sub:name: private:1", output)
                self.assertNotIn(PRIVATE_WORD, output)

    def test_a_submodule_is_a_name_and_not_a_file(self):
        sha = "1234567890abcdef1234567890abcdef12345678"
        self.git("update-index", "--add", "--cacheinfo", f"160000,{sha},vendor/sub")
        (self.repo / "vendor" / "sub").mkdir(parents=True)
        self.write("README.md", "clean\n", stage=True)

        for flags in ((), ("--staged",)):
            with self.subTest(flags=flags):
                code, output = self.gate(*flags)
                self.assertEqual(code, 0, output)
                self.assertIn("(1 files,", output)


class Utf16Tests(GateRepoCase):
    """Text with a NUL after every character (UTF-16) is scanned with the NULs taken out."""

    TEXT = "write to " + EMAIL + " about " + PRIVATE_WORD + "\nsecond line\n" + HOME_PATH + "\n"

    def test_utf16_text_is_scanned_in_both_byte_orders_with_and_without_a_byte_order_mark(self):
        patterns = self.patterns(PRIVATE_WORD)
        for encoding in ("utf-16-le", "utf-16-be", "utf-16"):
            with self.subTest(encoding=encoding):
                repo_file = f"notes-{encoding}.txt"
                self.write(repo_file, self.TEXT.encode(encoding), stage=True)

                for flags in ((), ("--staged",)):
                    code, output = self.gate(*flags, patterns=patterns)
                    self.assertEqual(code, 1, output)
                    self.assertIn(f"{repo_file}:1: email", output)
                    self.assertIn(f"{repo_file}:1: private:1", output)
                    self.assertIn(f"{repo_file}:3: home-path", output, "line numbers are the file's")
                    self.assertNotIn(PRIVATE_WORD, output)
                self.git("rm", "-q", "-f", "--", repo_file)

    def test_clean_utf16_text_passes_and_is_one_file(self):
        self.write("clean.txt", "nothing personal\nat all\n".encode("utf-16"), stage=True)

        for flags in ((), ("--staged",)):
            with self.subTest(flags=flags):
                code, output = self.gate(*flags, patterns=self.patterns(PRIVATE_WORD))
                self.assertEqual(code, 0, output)
                self.assertIn("(1 files,", output)

    def test_a_finding_in_both_readings_of_a_file_is_reported_once(self):
        # ASCII text with a stray NUL: the plain reading and the NUL-free one both see the leak.
        self.write("notes.txt", b"first\x00\n" + HOME_PATH.encode() + b"\n", stage=True)

        code, output = self.gate("--staged")
        self.assertEqual(code, 1, output)
        self.assertEqual(output.count("notes.txt:2: home-path"), 1, output)
        self.assertIn("1 finding(s)", output)

    def test_a_grep_without_pcre_cannot_tell_which_files_have_a_nul_so_it_strips_them_all(self):
        shim_dir = Path(self.temp.name) / "shim"
        shim_dir.mkdir()
        shim = shim_dir / "grep"
        shim.write_text(
            "#!/bin/sh\n"
            'case "$*" in *-laPZ*) echo "grep: Perl matching not supported" >&2; exit 2;; esac\n'
            f'exec {shlex.quote(Path(shutil.which("grep")).as_posix())} "$@"\n',
            encoding="utf-8", newline="\n")
        shim.chmod(0o755)
        self.write("notes.txt", self.TEXT.encode("utf-16-le"), stage=True)
        self.write("plain.txt", "clean\n", stage=True)

        code, output = self.gate(
            "--staged", PATH=os.pathsep.join((str(shim_dir), os.environ["PATH"])))
        self.assertEqual(code, 1, output)
        self.assertIn("notes.txt:1: email", output)
        self.assertNotIn("plain.txt", output)

    def test_text_split_by_nuls_is_found_even_when_the_first_nul_is_far_into_the_file(self):
        patterns = self.patterns(PRIVATE_WORD)
        text = ("x" * 100_000 + "\n").encode() + PRIVATE_WORD.encode("utf-16-le") + b"\n"
        self.write("late.txt", text, stage=True)

        code, output = self.gate("--staged", patterns=patterns)
        self.assertEqual(code, 1, output)
        self.assertIn("late.txt:2: private:1", output)


class NulByteTests(GateRepoCase):
    def test_a_text_file_with_a_stray_nul_byte_is_scanned(self):
        patterns = self.patterns(PRIVATE_WORD)
        leak = b"first\x00 line\n" + HOME_PATH.encode() + b" and " + PRIVATE_WORD.encode() + b"\n"
        self.write("notes.txt", leak)

        code, output = self.gate(patterns=patterns)
        self.assertEqual(code, 1, output)
        self.assertIn("notes.txt:2: home-path", output)
        self.assertIn("notes.txt:2: private:1", output)
        self.assertNotIn(PRIVATE_WORD, output)

    def test_a_staged_text_file_with_a_stray_nul_byte_is_scanned(self):
        patterns = self.patterns(PRIVATE_WORD)
        leak = b"first\x00 line\n" + HOME_PATH.encode() + b" and " + PRIVATE_WORD.encode() + b"\n"
        self.write("notes.txt", leak, stage=True)
        self.write("notes.txt", b"clean\n")

        code, output = self.staged(patterns=patterns)
        self.assertEqual(code, 1, output)
        self.assertIn("notes.txt:2: home-path", output)
        self.assertIn("notes.txt:2: private:1", output)

    def test_a_binary_file_is_scanned_too_and_the_report_is_not_derailed(self):
        patterns = self.patterns(PRIVATE_WORD)
        # The NUL sits right before the match, so that it is part of the text grep prints.
        self.write("blob.bin", b"\x89PNG\x1a\x00\x00" + b"\x00" + HOME_PATH.encode() + b"\n"
                   + b"\x00" + PRIVATE_WORD.encode() + b"\x00\n", stage=True)
        self.write("clean.bin", bytes(range(256)) * 4, stage=True)

        for flags in ((), ("--staged",)):
            with self.subTest(flags=flags):
                code, output = self.gate(*flags, patterns=patterns)
                self.assertEqual(code, 1, output)
                self.assertIn("blob.bin:1: home-path", output)
                self.assertIn("blob.bin:2: private:1", output)
                self.assertNotIn("clean.bin", output)
                self.assertNotIn("warning", output)
                self.assertNotIn(PRIVATE_WORD, output)
                self.assertIn("2 finding(s)", output)

    def test_a_binary_file_without_a_match_passes(self):
        self.write("clean.bin", bytes(range(256)) * 4, stage=True)

        for flags in ((), ("--staged",)):
            with self.subTest(flags=flags):
                code, output = self.gate(*flags)
                self.assertEqual(code, 0, output)
                self.assertIn("(1 files,", output)


class PreCommitHookTests(GateRepoCase):
    """`.githooks/pre-commit` in a scratch repository, with a fake `cargo` that succeeds."""

    def setUp(self):
        super().setUp()
        for source, target in ((GATE, "scripts/privacy-gate.sh"), (HOOK, ".githooks/pre-commit")):
            destination = self.repo / target
            destination.parent.mkdir(parents=True, exist_ok=True)
            shutil.copy(source, destination)
            destination.chmod(destination.stat().st_mode | stat.S_IXUSR)
        fake_bin = Path(self.temp.name) / "bin"
        fake_bin.mkdir()
        (fake_bin / "cargo").write_text("#!/bin/sh\nexit 0\n", encoding="utf-8", newline="\n")
        (fake_bin / "cargo").chmod(0o755)
        self.fake_bin = fake_bin
        self.git("config", "core.hooksPath", str(self.repo / ".githooks"))
        self.write("README.md", "clean\n", stage=True)
        self.git("add", "scripts", ".githooks")

    def try_commit(self):
        env = self.environment(PATH=f"{self.fake_bin}:{os.environ['PATH']}")
        result = subprocess.run(
            ["git", "-C", str(self.repo), *USER_ARGS, "commit", "-q", "-m", "change"],
            env=env, text=True, capture_output=True,
        )
        return result.returncode, result.stdout + result.stderr

    def commits(self):
        result = subprocess.run(
            ["git", "-C", str(self.repo), "rev-list", "--count", "--all"],
            env=self.environment(), text=True, capture_output=True)
        return int(result.stdout.strip() or 0)

    def test_the_hook_runs_the_gate_on_the_index(self):
        text = HOOK.read_text()

        self.assertIn("scripts/privacy-gate.sh --staged\n", text)
        self.assertNotIn("\nscripts/privacy-gate.sh\n", text, "a bare run would scan the working tree")

    def test_a_commit_with_a_staged_leak_and_a_clean_working_copy_is_refused(self):
        self.write("notes.txt", "write to " + EMAIL + "\n", stage=True)
        self.write("notes.txt", "nothing personal\n")

        code, output = self.try_commit()
        self.assertNotEqual(code, 0, output)
        self.assertIn("notes.txt:1: email", output)
        self.assertEqual(self.commits(), 0, "nothing was committed")

        self.git("add", "--", "notes.txt")
        code, output = self.try_commit()
        self.assertEqual(code, 0, output)
        self.assertEqual(self.commits(), 1)

    def test_an_unstaged_leak_does_not_block_a_clean_commit(self):
        self.write("notes.txt", "nothing personal\n", stage=True)
        self.write("scratch.txt", HOME_PATH + "\n")

        code, output = self.try_commit()
        self.assertEqual(code, 0, output)


if __name__ == "__main__":
    unittest.main()
