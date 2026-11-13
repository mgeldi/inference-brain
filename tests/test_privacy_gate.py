"""The local privacy gate fails on personal identifiers and secrets, never echoing private patterns."""
import os
import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
GATE = ROOT / "scripts" / "privacy-gate.sh"

# Fixtures are assembled from pieces so this file stays clean under the gate it tests.
HOME_PATH = "/home/" + "alice/models"
GITHUB_TOKEN = "ghp" + "_" + "a1B2c3D4e5" * 3
SK_BODY = "A1b2C3d4E5" * 4
SK_TOKENS = {
    "plain": "sk" + "-" + SK_BODY[:30],
    "anthropic": "sk" + "-ant-api03-" + SK_BODY,
    "project": "sk" + "-proj-" + SK_BODY,
}
PRIVATE_WORD = "secret" + "word"
# `\d` is not an ERE escape: GNU grep 3.8 and later warn "stray \ before d" and match a plain `d`.
WARNING_PATTERN = "secret" + "\\d" + "word"


class PrivacyGateTests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory(prefix="inference-privacy-gate-")
        self.addCleanup(self.temp.cleanup)
        self.repo = Path(self.temp.name) / "repo"
        self.repo.mkdir()
        self.git("init", "-q")

    def git(self, *args):
        subprocess.run(["git", "-C", str(self.repo), *args], check=True, capture_output=True)

    def write(self, relative, content, track=False):
        path = self.repo / relative
        path.parent.mkdir(parents=True, exist_ok=True)
        if isinstance(content, bytes):
            path.write_bytes(content)
        else:
            path.write_text(content)
        if track:
            self.git("add", "--", relative)
        return path

    def gate(self, patterns=None, **env_overrides):
        env = {
            key: value for key, value in os.environ.items()
            if not key.startswith(("INFERENCE_BRAIN_", "GIT_CONFIG"))
        }
        env["GIT_CONFIG_GLOBAL"] = os.devnull
        env["GIT_CONFIG_NOSYSTEM"] = "1"
        if patterns is not None:
            env["INFERENCE_BRAIN_PRIVACY_PATTERNS"] = str(patterns)
        env.update(env_overrides)
        result = subprocess.run(
            ["bash", str(GATE), "--root", str(self.repo)],
            env=env, text=True, capture_output=True,
        )
        return result.returncode, result.stdout + result.stderr

    def test_clean_tree_passes(self):
        self.write("README.md", "Plain text with nothing personal.\n", track=True)
        code, output = self.gate()
        self.assertEqual(code, 0, output)

    def test_untracked_file_with_home_path_fails(self):
        self.write("notes.txt", HOME_PATH + "\n")
        code, output = self.gate()
        self.assertEqual(code, 1, output)
        self.assertIn("notes.txt:1: home-path", output)

    def test_allowed_placeholders_pass(self):
        self.write(
            "doc.md",
            "/home/me/.config\n/home/someone/x/\n/home/user/y/\n"
            "Co-Authored-By: Claude <noreply@anthropic.com>\n"
            "octocat <12345+octocat@users.noreply.github.com>\n"
            "mail ops@example.com or ops@mail.example.org or a@host.test\n",
            track=True,
        )
        code, output = self.gate()
        self.assertEqual(code, 0, output)

    def test_other_email_address_fails_with_its_line_number(self):
        self.write("doc.md", "first line\nwrite to bob" + "@" + "mailbox.net today\n", track=True)
        code, output = self.gate()
        self.assertEqual(code, 1, output)
        self.assertIn("doc.md:2: email", output)

    def test_windows_user_directory_fails(self):
        self.write("win.txt", "C:\\Users\\" + "alice\\Documents\n")
        code, output = self.gate()
        self.assertEqual(code, 1, output)
        self.assertIn("win.txt:1: home-path", output)

    def test_private_pattern_file_is_applied_and_not_echoed(self):
        patterns = self.write("../patterns.txt", PRIVATE_WORD + "\n")
        self.write("a.txt", "clean\n", track=True)
        self.write("b.txt", "clean\nthis has " + PRIVATE_WORD + " in it\n", track=True)
        code, output = self.gate(patterns=patterns)
        self.assertEqual(code, 1, output)
        self.assertIn("b.txt:2: private:1", output)
        self.assertNotIn(PRIVATE_WORD, output)

    def test_private_patterns_are_found_through_git_config(self):
        patterns = self.write("../patterns.txt", "# comment\n\nunrelated\n" + PRIVATE_WORD + "\n")
        self.git("config", "inference-brain.privacyPatterns", str(patterns))
        self.write("b.txt", PRIVATE_WORD + "\n", track=True)
        code, output = self.gate()
        self.assertEqual(code, 1, output)
        self.assertIn("b.txt:1: private:4", output)
        self.assertNotIn(PRIVATE_WORD, output.lower())

    def test_private_patterns_are_case_sensitive(self):
        capitalised = PRIVATE_WORD.capitalize()
        patterns = self.write("../patterns.txt", capitalised + "\n")
        self.write("lower.txt", "has " + PRIVATE_WORD + " here\n", track=True)
        code, output = self.gate(patterns=patterns)
        self.assertEqual(code, 0, output)
        self.write("capital.txt", "has " + capitalised + " here\n", track=True)
        code, output = self.gate(patterns=patterns)
        self.assertEqual(code, 1, output)
        self.assertIn("capital.txt:1: private:1", output)
        self.assertNotIn("lower.txt", output)

    def test_private_pattern_character_class_matches_both_cases(self):
        first, rest = PRIVATE_WORD[0], PRIVATE_WORD[1:]
        patterns = self.write("../patterns.txt", "[" + first.upper() + first + "]" + rest + "\n")
        self.write("lower.txt", PRIVATE_WORD + "\n", track=True)
        self.write("capital.txt", PRIVATE_WORD.capitalize() + "\n", track=True)
        code, output = self.gate(patterns=patterns)
        self.assertEqual(code, 1, output)
        self.assertIn("lower.txt:1: private:1", output)
        self.assertIn("capital.txt:1: private:1", output)
        self.assertNotIn(rest, output)

    def test_missing_private_pattern_file_warns_and_still_runs_public_patterns(self):
        self.write("notes.txt", HOME_PATH + "\n")
        code, output = self.gate(patterns=Path(self.temp.name) / "absent.txt")
        self.assertEqual(code, 1, output)
        self.assertIn("warning", output)
        self.assertIn("notes.txt:1: home-path", output)

    def test_invalid_private_pattern_is_a_hard_error_without_echo(self):
        patterns = self.write("../patterns.txt", "bad(" + PRIVATE_WORD + "\n")
        self.write("a.txt", "clean\n", track=True)
        code, output = self.gate(patterns=patterns)
        self.assertEqual(code, 2, output)
        self.assertIn("private:1", output)
        self.assertNotIn(PRIVATE_WORD, output)

    def test_secret_token_fails(self):
        self.write("config.env.example", "TOKEN=" + GITHUB_TOKEN + "\n", track=True)
        code, output = self.gate()
        self.assertEqual(code, 1, output)
        self.assertIn("config.env.example:1: secret", output)

    def test_sk_api_keys_fail_in_every_format(self):
        for name, token in SK_TOKENS.items():
            with self.subTest(name):
                self.write("keys.txt", "API_KEY=" + token + "\n")
                code, output = self.gate()
                self.assertEqual(code, 1, output)
                self.assertIn("keys.txt:1: secret", output)

    def test_hyphenated_words_ending_in_sk_are_not_flagged(self):
        self.write("doc.md", "see task" + "-implementation-planning-something-long for details\n")
        code, output = self.gate()
        self.assertEqual(code, 0, output)

    def test_private_key_header_fails(self):
        self.write("key.txt", "-----BEGIN " + "RSA PRIVATE KEY-----\n")
        code, output = self.gate()
        self.assertEqual(code, 1, output)
        self.assertIn("key.txt:1: secret", output)

    def test_ignored_files_and_lockfiles_are_skipped_but_a_file_with_nul_bytes_is_not(self):
        self.write(".gitignore", "scratch/\n", track=True)
        self.write("scratch/leak.txt", HOME_PATH + "\n")
        self.write("Cargo.lock", HOME_PATH + "\n", track=True)
        code, output = self.gate()
        self.assertEqual(code, 0, output)
        self.write("blob.bin", b"\x00\x01" + HOME_PATH.encode() + b"\n", track=True)
        code, output = self.gate()
        self.assertEqual(code, 1, "grep would call this file binary and skip it; the gate reads it")
        self.assertIn("blob.bin:1: home-path", output)

    def test_file_names_with_spaces_are_reported_intact(self):
        self.write("my notes.txt", "ok\n" + HOME_PATH + "\n")
        code, output = self.gate()
        self.assertEqual(code, 1, output)
        self.assertIn("my notes.txt:2: home-path", output)


    def test_git_ssh_url_is_not_an_email(self):
        self.write(
            "doc.md",
            "git clone git@github.com:o/r.git\n"
            "git remote add up ssh://git@example.org/o/r.git\n"
            "git remote add up git@gitlab.example.net:group/sub/r.git\n",
            track=True,
        )
        code, output = self.gate()
        self.assertEqual(code, 0, output)
        # Only the `git` account of an SSH remote is exempt.
        self.write("other.md", "clone bob" + "@" + "mailbox.net:o/r.git\n", track=True)
        code, output = self.gate()
        self.assertEqual(code, 1, output)
        self.assertIn("other.md:1: email", output)
        self.assertNotIn("doc.md", output)

    def test_home_paths_inside_absolute_paths_and_urls_are_found(self):
        cases = {
            "url.txt": "see file:///home/" + "alice/x\n",
            "url-bare.txt": "see file:///home/" + "alice\n",
            "double.txt": "//home/" + "alice/x\n",
            "mount.txt": "/mnt/backup/home/" + "alice/x\n",
            "srv.txt": "cp /srv/home/" + "alice/ here\n",
            "media.txt": "ls /run/media/x/home/" + "alice\n",
            "mid-line.txt": "mounted at (/mnt/disk/home/" + "alice) today\n",
        }
        for name, content in cases.items():
            self.write(name, content)
        code, output = self.gate()
        self.assertEqual(code, 1, output)
        for name in cases:
            self.assertIn(f"{name}:1: home-path", output)
        self.assertNotIn("alice", output)

    def test_a_placeholder_home_after_a_real_home_in_one_path_is_still_a_home_path(self):
        cases = {
            "nested.txt": "/home/" + "alice/home/me\n",
            "nested-deep.txt": "/home/" + "alice/home/user/x\n",
            "nested-mount.txt": "/mnt/home/" + "alice/home/someone\n",
            "nested-url.txt": "file:///home/" + "alice/home/me/x\n",
        }
        for name, content in cases.items():
            self.write(name, content)
        code, output = self.gate()
        self.assertEqual(code, 1, output)
        for name in cases:
            self.assertIn(f"{name}:1: home-path", output)
        self.assertNotIn("alice", output)

    def test_a_real_home_path_and_a_placeholder_on_one_line_are_judged_apart(self):
        self.write(
            "ok.md",
            "cp /home/me/a /home/someone/b and file:///home/me/x, then /home/user/y\n",
            track=True,
        )
        code, output = self.gate()
        self.assertEqual(code, 0, output)
        self.write("both.txt", "cp /home/me/a /home/" + "alice/b\n", track=True)
        self.write("both-reversed.txt", "cp /home/" + "alice/b /home/me/a\n", track=True)
        code, output = self.gate()
        self.assertEqual(code, 1, output)
        self.assertIn("both.txt:1: home-path", output)
        self.assertIn("both-reversed.txt:1: home-path", output)
        self.assertNotIn("ok.md", output)

    def test_placeholder_names_pass_in_absolute_paths_and_urls_too(self):
        self.write(
            "doc.md",
            "file:///home/me/x and /mnt/backup/home/someone/y and //home/user\n",
            track=True,
        )
        code, output = self.gate()
        self.assertEqual(code, 0, output)

    def test_relative_paths_with_a_home_directory_are_not_home_paths(self):
        self.write(
            "doc.md",
            "src/home/x and docs/home/alice/notes.md and a/b/home/c/d.rs\n"
            "include!(\"home/alice.rs\") and ./home/alice and ../home/alice\n",
            track=True,
        )
        code, output = self.gate()
        self.assertEqual(code, 0, output)

    def test_git_account_is_exempt_only_for_a_public_forge_remote_with_a_repository(self):
        self.write(
            "ok.md",
            "git clone git@github.com:o/r.git\n"
            "git@gitlab.com:group/sub/r.git and git@bitbucket.org:o/r.git and git@codeberg.org:o/r\n"
            "ssh://git@github.com/o/r.git and ssh://git@github.com:22/o/r.git\n"
            "git@ci.example.org:o/r.git and ssh://git@example.net/o/r\n",
            track=True,
        )
        code, output = self.gate()
        self.assertEqual(code, 0, output)
        flagged = {
            "own-host-path.txt": "git" + "@" + "git.selfhosted-owner.dev:me/repo.git\n",
            "own-host-bare.txt": "ssh git" + "@" + "git.selfhosted-owner.dev\n",
            "own-host-url.txt": "ssh://git" + "@" + "git.selfhosted-owner.dev/me/repo\n",
            "forge-bare.txt": "ssh -T git" + "@" + "github.com\n",
            "forge-bare-url.txt": "ssh://git" + "@" + "github.com\n",
            "forge-no-owner.txt": "git" + "@" + "github.com:repo.git\n",
            "other-account.txt": "bob" + "@" + "github.com:o/r.git\n",
            "lookalike.txt": "git" + "@" + "github.com.evil.net:o/r.git\n",
        }
        for name, content in flagged.items():
            self.write(name, content)
        code, output = self.gate()
        self.assertEqual(code, 1, output)
        for name in flagged:
            self.assertIn(f"{name}:1: email", output)
        self.assertNotIn("ok.md", output)
        self.assertNotIn("selfhosted", output)

    def test_a_reserved_top_level_domain_must_end_the_host_not_the_text_after_it(self):
        allowed = "ann" + "@" + "mailbox.test and bob" + "@" + "host.example:/srv and eve" + "@" + "box.invalid/x\n"
        self.write("ok.md", allowed, track=True)
        code, output = self.gate()
        self.assertEqual(code, 0, output)
        flagged = {
            "colon-test.txt": "alice" + "@" + "private.com:x.test\n",
            "colon-example.txt": "alice" + "@" + "private.com:x.example\n",
            "slash-test.txt": "alice" + "@" + "private.com/x.test\n",
            "slash-invalid.txt": "alice" + "@" + "private.com/a/b.invalid\n",
            "example-in-path.txt": "alice" + "@" + "private.com:x.example.com\n",
        }
        for name, content in flagged.items():
            self.write(name, content)
        code, output = self.gate()
        self.assertEqual(code, 1, output)
        for name in flagged:
            self.assertIn(f"{name}:1: email", output)
        self.assertNotIn("ok.md", output)

    def test_a_regular_cargo_lock_is_skipped_at_any_depth(self):
        self.write("Cargo.lock", HOME_PATH + "\n", track=True)
        self.write("crates/x/Cargo.lock", HOME_PATH + "\n", track=True)
        code, output = self.gate()
        self.assertEqual(code, 0, output)

    def test_the_third_party_notices_are_read_for_everything_but_addresses(self):
        self.write("THIRD-PARTY-NOTICES.txt", "Copyright Ann <ann" + "@" + "mailbox.net>\n", track=True)
        self.write("pkg/THIRD-PARTY-NOTICES.txt", "Copyright Bo <bo" + "@" + "mailbox.net>\n", track=True)
        code, output = self.gate()
        self.assertEqual(code, 0, output)
        self.write("THIRD-PARTY-NOTICES.txt", "Copyright Ann\n" + HOME_PATH + "\n", track=True)
        code, output = self.gate()
        self.assertEqual(code, 1, output)
        self.assertIn("THIRD-PARTY-NOTICES.txt:2: home-path", output)

    def test_retina_asset_name_is_not_an_email(self):
        self.write(
            "doc.md",
            "![logo](assets/icon@2x.png) and assets/icon@3x.webp, assets/tray@1.5x.png\n",
            track=True,
        )
        code, output = self.gate()
        self.assertEqual(code, 0, output)
        self.write("mail.md", "write to ann" + "@" + "mailbox.png.net\n", track=True)
        code, output = self.gate()
        self.assertEqual(code, 1, output)
        self.assertIn("mail.md:1: email", output)

    def test_email_domains_are_matched_ignoring_case(self):
        self.write(
            "doc.md",
            "Ops@Example.COM and noreply@Anthropic.com and 1+x@Users.NoReply.GitHub.com\n"
            "scp ops@example.com:/srv/share and noreply@anthropic.com:note\n",
            track=True,
        )
        code, output = self.gate()
        self.assertEqual(code, 0, output)

    def test_home_path_without_trailing_slash_is_found(self):
        cases = {
            "end.txt": "export HOME_DIR=/home/" + "alice\n",
            "quoted.txt": 'path = "/home/' + 'alice"\n',
            "wrapped.txt": "see (/home/" + "alice) for details\n",
            "last-line.txt": "no newline at the end: /home/" + "alice",
        }
        for name, content in cases.items():
            self.write(name, content)
        code, output = self.gate()
        self.assertEqual(code, 1, output)
        for name in cases:
            self.assertIn(f"{name}:1: home-path", output)

    def test_placeholder_home_names_pass_with_and_without_a_trailing_slash(self):
        self.write(
            "doc.md",
            "/home/me\n/home/someone\ncd /home/user.\n\"/home/user\"\nC:\\Users\\Me\n"
            "c:/users/someone/x\n",
            track=True,
        )
        code, output = self.gate()
        self.assertEqual(code, 0, output)

    def test_placeholder_prefixes_are_still_home_names(self):
        self.write("a.txt", "/home/" + "user2/x\n")
        self.write("b.txt", "/home/" + "user.name\n")
        self.write("c.txt", "/home/" + "Me/x\n")
        code, output = self.gate()
        self.assertEqual(code, 1, output)
        for name in ("a.txt", "b.txt", "c.txt"):
            self.assertIn(f"{name}:1: home-path", output)

    def test_lowercase_windows_users_path_is_found(self):
        self.write("lower.txt", "C:\\users\\" + "x\n")
        self.write("upper-drive.txt", "see D:\\USERS\\" + "x\\Desktop\n")
        self.write("slashes.txt", "c:/users/" + "x\n")
        code, output = self.gate()
        self.assertEqual(code, 1, output)
        for name in ("lower.txt", "upper-drive.txt", "slashes.txt"):
            self.assertIn(f"{name}:1: home-path", output)

    def test_src_home_directory_is_not_a_home_path(self):
        self.write(
            "doc.md",
            "the module lives in src/home/lib.rs, not crates/home/mod.rs\n"
            "relative ./home/notes.txt and ../home/notes.txt and ~/home/notes.txt\n"
            "windows-style src\\home\\mod.rs\n",
            track=True,
        )
        code, output = self.gate()
        self.assertEqual(code, 0, output)

    @unittest.skipIf(os.name == "nt", "this fixture needs distinct filenames differing only by case")
    def test_no_comparison_in_the_script_ignores_case_globally(self):
        # A global `nocasematch` made `==` and `case` patterns case-insensitive too.
        self.write("cargo.lock", HOME_PATH + "\n", track=True)
        self.write("Cargo.LOCK", HOME_PATH + "\n", track=True)
        code, output = self.gate()
        self.assertEqual(code, 1, output)
        self.assertIn("cargo.lock:1: home-path", output)
        self.assertIn("Cargo.LOCK:1: home-path", output)
        result = subprocess.run(
            ["bash", str(GATE), "--ROOT", str(self.repo)], text=True, capture_output=True,
        )
        self.assertEqual(result.returncode, 2, result.stdout + result.stderr)
        self.assertIn("usage", result.stderr)

    @unittest.skipIf(os.name == "nt", "symlinks need privileges on Windows")
    def test_symlink_target_is_scanned(self):
        self.write("clean.txt", "ok\n", track=True)
        (self.repo / "models").symlink_to("/home/" + "alice/models")
        (self.repo / "dangling").symlink_to("nowhere/at/all")
        # Only a regular file named Cargo.lock is skipped: a link of that name is scanned.
        (self.repo / "Cargo.lock").symlink_to("/home/" + "bob/Cargo.lock")
        self.git("add", "--", "models", "dangling", "Cargo.lock")
        code, output = self.gate()
        self.assertEqual(code, 1, output)
        self.assertIn("models:1: home-path", output)
        self.assertIn("Cargo.lock:1: home-path", output)
        self.assertNotIn("dangling", output)
        self.assertNotIn("alice", output)
        self.assertNotIn("bob", output)

    @unittest.skipIf(os.name == "nt", "symlinks need privileges on Windows")
    def test_symlink_to_a_clean_target_passes(self):
        self.write("real.txt", "ok\n", track=True)
        (self.repo / "alias.txt").symlink_to("real.txt")
        (self.repo / "up").symlink_to("../elsewhere")
        self.git("add", "--", "alias.txt", "up")
        code, output = self.gate()
        self.assertEqual(code, 0, output)
        self.assertIn("(3 files,", output)

    def test_grep_warning_is_reported_not_swallowed(self):
        probe = subprocess.run(
            ["grep", "-E", "-e", WARNING_PATTERN], input="", text=True, capture_output=True,
        )
        if "warning" not in probe.stderr:
            self.skipTest("this grep does not warn about a stray backslash")
        patterns = self.write("../patterns.txt", "# first\nunrelated\n" + WARNING_PATTERN + "\n")
        self.write("a.txt", "secret" + "dword\n", track=True)
        code, output = self.gate(patterns=patterns)
        # The warning does not change the verdict (the stray backslash matched a plain d), but
        # it names the pattern's line, and neither the pattern nor grep's message reaches the output.
        self.assertEqual(code, 1, output)
        self.assertIn("a.txt:1: private:3", output)
        self.assertIn("private:3 warning", output)
        self.assertNotIn("private:2 warning", output)
        self.assertNotIn(PRIVATE_WORD, output)
        self.assertNotIn("stray", output)
        self.assertNotIn("grep:", output)

    def test_a_clean_scan_prints_no_warning(self):
        patterns = self.write("../patterns.txt", PRIVATE_WORD + "\n")
        self.write("a.txt", "clean\n", track=True)
        code, output = self.gate(patterns=patterns)
        self.assertEqual(code, 0, output)
        self.assertNotIn("warning", output)

    def test_empty_match_crlf_and_non_git_root(self):
        with self.subTest("a private pattern that matches the empty string"):
            for regex in ("x*", "(" + PRIVATE_WORD + ")?", "^"):
                patterns = self.write("../patterns.txt", "# comment\n" + PRIVATE_WORD + "\n" + regex + "\n")
                self.write("a.txt", "clean\n", track=True)
                code, output = self.gate(patterns=patterns)
                self.assertEqual(code, 2, output)
                self.assertIn("private:3 matches the empty string", output)
                self.assertNotIn(PRIVATE_WORD, output)
        with self.subTest("a pattern file with Windows line endings"):
            patterns = self.write(
                "../patterns-crlf.txt", b"# comment\r\n\r\n" + PRIVATE_WORD.encode() + b"\r\n")
            self.write("b.txt", "has " + PRIVATE_WORD + " here\n", track=True)
            code, output = self.gate(patterns=patterns)
            self.assertEqual(code, 1, output)
            self.assertIn("b.txt:1: private:3", output)
            self.assertNotIn(PRIVATE_WORD, output)
        with self.subTest("a root outside any git work tree"):
            bare = Path(self.temp.name) / "not-a-repo"
            bare.mkdir()
            (bare / "notes.txt").write_text(HOME_PATH + "\n")
            env = {key: value for key, value in os.environ.items() if not key.startswith("GIT_")}
            env["GIT_CEILING_DIRECTORIES"] = self.temp.name
            result = subprocess.run(
                ["bash", str(GATE), "--root", str(bare)], env=env, text=True, capture_output=True,
            )
            self.assertEqual(result.returncode, 2, result.stdout + result.stderr)
            self.assertIn("not inside a git work tree", result.stderr)
            self.assertEqual(result.stdout, "")


if __name__ == "__main__":
    unittest.main()
