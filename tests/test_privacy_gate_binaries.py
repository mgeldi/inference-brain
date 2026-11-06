"""The privacy gate's `--binaries personal` mode: an executable is read as its printable strings.

`tests/test_privacy_gate.py` covers the patterns and `tests/test_privacy_gate_staged.py` the staged
mode. This file covers what a release package needs. A compiled executable holds, by chance or by
design, matches that are not leaks: a short private pattern in compressed bytes, a contact address
in a vendored assembler tag, a secret prefix of our own detector table beside a neighbouring string.
With `--binaries personal` a file that starts with the ELF magic number is scanned as the strings
in it (runs of 8 or more printable bytes), for home paths, the private patterns and a private key
header only; the e-mail and the token shapes are counted on stderr and are not a finding there.
Every other file, and every file in the default mode, is scanned exactly as before.

Synthetic patterns only (the real private pattern file is never read). Fixtures are assembled from
pieces so this file stays clean under the gate it tests.
"""
import os
import subprocess
import tempfile
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
GATE = ROOT / "scripts" / "privacy-gate.sh"

ELF = b"\x7fELF\x02\x01\x01\x00"
# Bytes above 0x7f: nothing printable, so no run of them is a string.
NOISE = bytes(range(0x80, 0x100)) * 2
# A short private pattern, the kind that matches compressed bytes by chance.
SHORT = "zq" + "x"
HOME_PATH = "/home/" + "alice/models"
EMAIL = "bob" + "@" + "mailbox.net"
TOKEN = "ghp" + "_" + "a1B2c3D4e5" * 3
KEY_HEADER = "-----BEGIN " + "RSA PRIVATE KEY-----"


class BinaryGateCase(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory(prefix="inference-privacy-binaries-")
        self.addCleanup(self.temp.cleanup)
        self.repo = Path(self.temp.name) / "repo"
        self.repo.mkdir()
        self.git("init", "-q")
        self.patterns = Path(self.temp.name) / "patterns.txt"
        self.patterns.write_text(SHORT + "\n")

    def environment(self):
        env = {
            key: value for key, value in os.environ.items()
            if not key.startswith(("INFERENCE_BRAIN_", "GIT_"))
        }
        env["GIT_CONFIG_GLOBAL"] = os.devnull
        env["GIT_CONFIG_NOSYSTEM"] = "1"
        env["INFERENCE_BRAIN_PRIVACY_PATTERNS"] = str(self.patterns)
        return env

    def git(self, *args):
        subprocess.run(["git", "-C", str(self.repo), *args], check=True, capture_output=True)

    def write(self, relative, content, stage=False):
        path = self.repo / relative
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(content if isinstance(content, bytes) else content.encode())
        if stage:
            self.git("add", "--", relative)
        return path

    def gate(self, *flags):
        result = subprocess.run(
            ["bash", str(GATE), "--root", str(self.repo), *flags],
            env=self.environment(), text=True, capture_output=True,
        )
        return result.returncode, result.stdout + result.stderr


class PersonalModeTests(BinaryGateCase):
    def test_a_short_match_in_noise_is_a_finding_by_default_and_not_in_personal_mode(self):
        self.write("noise.elf", ELF + NOISE + SHORT.encode() + NOISE)
        code, output = self.gate()
        self.assertEqual(code, 1, output)
        self.assertRegex(output, r"noise\.elf:\d+: private:1")
        code, output = self.gate("--binaries", "all")
        self.assertEqual(code, 1, "`all` is the default mode")
        code, output = self.gate("--binaries", "personal")
        self.assertEqual(code, 0, output)
        self.assertIn("1 executables read as strings", output)

    def test_a_match_in_a_string_is_found_at_the_offset_of_the_string(self):
        string = b"/opt/" + SHORT.encode() + b"-server"
        data = ELF + NOISE + string + b"\x00" + NOISE
        self.write("tool.elf", data)
        code, output = self.gate("--binaries", "personal")
        self.assertEqual(code, 1, output)
        self.assertIn(f"tool.elf:@{data.index(string)}: private:1", output)
        self.assertNotIn(SHORT, output, "the matched text is never printed")

    def test_the_shortest_string_that_counts_is_eight_bytes(self):
        seven = b"abcd" + SHORT.encode()
        eight = b"abcde" + SHORT.encode()
        self.write("seven.elf", ELF + NOISE + seven + NOISE)
        code, output = self.gate("--binaries", "personal")
        self.assertEqual(code, 0, output)
        data = ELF + NOISE + eight + NOISE
        self.write("eight.elf", data)
        code, output = self.gate("--binaries", "personal")
        self.assertEqual(code, 1, output)
        self.assertIn(f"eight.elf:@{data.index(eight)}: private:1", output)
        self.assertNotIn("seven.elf", output)

    def test_a_home_path_in_an_executable_is_found_and_a_placeholder_is_not(self):
        self.write("ok.elf", ELF + NOISE + b"/home/me/.config/tool\x00" + NOISE)
        code, output = self.gate("--binaries", "personal")
        self.assertEqual(code, 0, output)
        path = HOME_PATH.encode()
        data = ELF + NOISE + b"panic at " + path + b"/src/lib.rs\x00" + NOISE
        self.write("bad.elf", data)
        code, output = self.gate("--binaries", "personal")
        self.assertEqual(code, 1, output)
        self.assertIn(f"bad.elf:@{data.index(b'panic at')}: home-path", output)
        self.assertNotIn("alice", output)
        self.assertNotIn("ok.elf", output)

    def test_a_private_key_header_in_an_executable_is_found(self):
        self.write("key.elf", ELF + NOISE + KEY_HEADER.encode() + b"\x00" + NOISE)
        code, output = self.gate("--binaries", "personal")
        self.assertEqual(code, 1, output)
        self.assertRegex(output, r"key\.elf:@\d+: secret")

    def test_the_address_and_the_token_shape_in_an_executable_are_noted_not_found(self):
        data = ELF + NOISE + (b"contact <" + EMAIL.encode() + b">\x00") * 2 + TOKEN.encode() + b" tail\x00" + NOISE
        self.write("lib.elf", data)
        code, output = self.gate("--binaries", "personal")
        self.assertEqual(code, 0, output)
        self.assertIn("privacy-gate: note: lib.elf: 2 email-shaped string(s)", output)
        self.assertIn("privacy-gate: note: lib.elf: 1 secret-shaped string(s)", output)
        self.assertNotIn(EMAIL, output)
        self.assertNotIn(TOKEN, output)
        # Nothing is hidden by default: the same executable is a finding there.
        code, output = self.gate()
        self.assertEqual(code, 1, output)
        self.assertRegex(output, r"lib\.elf:\d+: email")
        self.assertRegex(output, r"lib\.elf:\d+: secret")

    def test_text_files_keep_every_class_in_personal_mode(self):
        self.write("notes.md", "write to " + EMAIL + "\nkey " + TOKEN + "\n")
        self.write("lib.elf", ELF + NOISE + b"x\x00" + NOISE)
        code, output = self.gate("--binaries", "personal")
        self.assertEqual(code, 1, output)
        self.assertIn("notes.md:1: email", output)
        self.assertIn("notes.md:2: secret", output)

    def test_a_file_that_is_not_elf_is_scanned_as_before(self):
        self.write("blob.bin", b"\x00\x01" + NOISE + SHORT.encode() + NOISE)
        self.write("data.bin", b"\x89PNG\r\n\x1a\n" + NOISE + EMAIL.encode() + NOISE)
        code, output = self.gate("--binaries", "personal")
        self.assertEqual(code, 1, output)
        self.assertRegex(output, r"blob\.bin:\d+: private:1")
        self.assertRegex(output, r"data\.bin:\d+: email")
        self.assertNotIn("executables read as strings", output)

    def test_the_name_of_an_executable_is_still_scanned(self):
        self.write("bin/" + SHORT + "-tool", ELF + NOISE + b"x\x00" + NOISE)
        code, output = self.gate("--binaries", "personal")
        self.assertEqual(code, 1, output)
        self.assertIn("bin/***-tool:name: private:1", output)

    def test_a_staged_executable_is_read_as_its_staged_strings(self):
        string = b"/srv/" + SHORT.encode() + b"-cache"
        data = ELF + NOISE + string + b"\x00" + NOISE
        self.write("tool.elf", data, stage=True)
        self.write("tool.elf", ELF + NOISE + b"clean\x00" + NOISE)
        code, output = self.gate("--staged", "--binaries", "personal")
        self.assertEqual(code, 1, "the staged blob counts, not the working copy")
        self.assertIn(f"tool.elf:@{data.index(string)}: private:1", output)
        self.git("rm", "-q", "-f", "--cached", "--", "tool.elf")
        self.write("noise.elf", ELF + NOISE + SHORT.encode() + NOISE, stage=True)
        code, output = self.gate("--staged", "--binaries", "personal")
        self.assertEqual(code, 0, output)

    def test_an_unknown_mode_is_a_usage_error(self):
        for flags in (("--binaries", "everything"), ("--binaries",)):
            code, output = self.gate(*flags)
            self.assertEqual(code, 2, output)
            self.assertIn("usage:", output)


if __name__ == "__main__":
    unittest.main()
