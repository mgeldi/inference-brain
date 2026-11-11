"""Text-level checks of `scripts/check.sh`, the local quality gate.

The gate is local, and no hosted workflow runs it (the one workflow, `windows-build.yml`, only builds
Windows packages), so the script is the only place a missing check can hide. These tests read
the script and `Cargo.toml` as text, in the way the other gate tests read the sources, and pin
three things:

- the gate compiles the unit tests for the Windows target (`cargo test --no-run`), because the
  logic tests run on every target and a Windows-only compile error must not wait for a Windows
  runner. The step is skipped with a warning, never failed, when the target or the mingw linker
  is missing, like the Windows clippy step beside it;
- the gate checks every optional Cargo feature on its own, with default features off;
- a failing `rustup` is reported as itself, not as a missing Windows target;
- `cargo deny check` is an optional step, skipped with a warning when cargo-deny is missing, and
  `deny.toml` holds the licence allow-list it enforces;
- `docs/development.md` lists every step of the script.

The test steps (the leak guard on the Python steps, the skip report, the opt-in wine run of the
Windows tests) are pinned in `tests/test_check_script_gate.py`.

The rustup and cargo-deny branches are also run: the fragment of the script is cut out as text and
executed by bash with `step` replaced by an echo and a PATH that holds only fake tools, so no
cargo or rustup command starts.

Needs Python 3.11 or newer (`tomllib`). Run alone: `python3 -B -m unittest tests.test_check_script`.
"""

import os
import re
import shutil
import subprocess
import tempfile
import tomllib
import unittest
from tests.shell_tools import link_tool
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
CHECK_SH = (ROOT / "scripts" / "check.sh").read_text()
DEVELOPMENT_MD = (ROOT / "docs" / "development.md").read_text()
FEATURES = tomllib.loads((ROOT / "Cargo.toml").read_text())["features"]
DENY = tomllib.loads((ROOT / "deny.toml").read_text())

# The features the matrix was written for; a feature added later is caught by
# `test_the_matrix_covers_every_optional_feature`, not by this list.
EXPECTED_FEATURES = {"tray", "host-performance", "systemd-scope"}

# The crates allowed under MPL-2.0 (deny.toml says why): a new one is a decision, not a silent pass.
MPL_CRATES = {"cssparser", "cssparser-macros", "dtoa-short", "option-ext", "selectors"}

_TARGET_LINE = re.search(r"^windows_target=(\S+)$", CHECK_SH, re.MULTILINE)
assert _TARGET_LINE is not None, "scripts/check.sh no longer defines windows_target"
WINDOWS_TARGET = _TARGET_LINE.group(1)
WINDOWS_TEST_COMPILE = f"cargo test --locked --target {WINDOWS_TARGET} --no-run"
STEP = re.compile(r"^\s*(step|test_step) (.+)$")


def steps():
    """(helper, command) for every `step ...` and `test_step ...` line, `$windows_target` resolved.

    The helper is `step` or `test_step`; the command is the rest of the line, as written.
    """
    found = []
    for line in CHECK_SH.splitlines():
        match = STEP.match(line)
        if match:
            command = match.group(2).replace('"$windows_target"', WINDOWS_TARGET)
            found.append((match.group(1), command.replace("$windows_target", WINDOWS_TARGET)))
    return found


def windows_block():
    """The body of the `if` that runs when the Windows target is installed."""
    start = CHECK_SH.index('if grep -qx "$windows_target"')
    end = CHECK_SH.index("\nfi\n", start)
    return CHECK_SH[start:end]


def windows_branches():
    """(installed, linker_present, linker_missing, target_missing): the parts of the Windows block.

    `installed` is the whole `then` side of the target check; `linker_present` and `linker_missing`
    are the two sides of the `command -v <linker>` check inside it; `target_missing` is the `else`
    side of the target check.
    """
    installed, _, target_missing = windows_block().partition("\nelse\n")
    linker_check = installed[installed.index("if command -v"):]
    linker_present, _, linker_missing = linker_check.partition("  else\n")
    return installed, linker_present, linker_missing, target_missing


def fragment(start_marker, end_marker="\nfi\n"):
    """The text of check.sh from `start_marker` through the first `end_marker` after it."""
    start = CHECK_SH.index(start_marker)
    return CHECK_SH[start:CHECK_SH.index(end_marker, start) + len(end_marker)]


def windows_steps():
    """The Windows steps, from the `rustup target list` call to the `fi` that closes them.

    The definition of `wine_tests` comes first: the steps call it.
    """
    return fragment("wine_tests() {", "\n}\n") + fragment("newline=$'\\n'\nif ! installed_targets")


def deny_step():
    return fragment("if cargo deny --version")


def run_fragment(text, tools, env=None, step_body='printf "RAN %s\\n" "$*"'):
    """Run `text` with `step` running `step_body` (by default, printing `RAN <command>`) and PATH
    holding only a few real tools and `tools`.

    The real tools are grep, mktemp, rm, timeout and tr. `tools` maps a command name to the body of a
    /bin/sh script; a name left out is not found. `env` adds variables to the environment.
    Returns (exit status, stdout, stderr).
    """
    with tempfile.TemporaryDirectory(prefix="check-script-test-") as directory:
        bin_dir = Path(directory)
        for real in ("grep", "mktemp", "rm", "timeout", "tr"):
            link_tool(shutil.which(real), bin_dir / real)
        for name, body in tools.items():
            tool = bin_dir / name
            tool.write_text("#!/bin/sh\n" + body + "\n", encoding="utf-8", newline="\n")
            tool.chmod(0o755)
        script = (
            "set -euo pipefail\n"
            "step() { " + step_body + "; }\n"
            f"windows_target={WINDOWS_TARGET}\nwindows_linker=fake-mingw-gcc\n" + text
        )
        result = subprocess.run(
            [shutil.which("bash"), "-c", script],
            env={"PATH": str(bin_dir), **(env or {})}, text=True, capture_output=True, timeout=30,
        )
    return result.returncode, result.stdout, result.stderr


def matrix_features():
    """The feature of each `cargo check --locked --no-default-features --features <name>` step."""
    prefix = "cargo check --locked --no-default-features --features "
    return [command[len(prefix):] for _, command in steps() if command.startswith(prefix)]


class CheckScriptTest(unittest.TestCase):
    def test_check_sh_runs_the_windows_test_compile_and_the_feature_matrix(self):
        commands = [command for _, command in steps()]

        self.assertIn(WINDOWS_TEST_COMPILE, commands)
        self.assertEqual(WINDOWS_TARGET, "x86_64-pc-windows-gnu")
        self.assertLess(
            commands.index(f"cargo clippy --locked --target {WINDOWS_TARGET} --all-targets -- -D warnings"),
            commands.index(WINDOWS_TEST_COMPILE),
            "the compile follows the cheaper Windows clippy step",
        )
        self.assertTrue(
            EXPECTED_FEATURES <= FEATURES.keys(),
            f"Cargo.toml [features] no longer has {sorted(EXPECTED_FEATURES - FEATURES.keys())}",
        )
        self.assertEqual(sorted(matrix_features()), sorted(EXPECTED_FEATURES))

    def test_the_windows_test_compile_runs_no_tests_and_is_skipped_with_a_warning(self):
        helper = dict((command, helper) for helper, command in steps())[WINDOWS_TEST_COMPILE]
        self.assertEqual(helper, "step", "--no-run starts no test, so the TMPDIR guard has nothing to see")

        _, linker_present, linker_missing, target_missing = windows_branches()
        self.assertRegex(linker_present, r"^if command -v \S+", "the compile needs the mingw linker, not only the target")
        self.assertIn(
            f"step {WINDOWS_TEST_COMPILE}".replace(WINDOWS_TARGET, '"$windows_target"'),
            linker_present,
            "the compile runs only when the linker is there",
        )
        self.assertNotIn("step ", linker_missing, "a missing linker skips the compile, it does not fail")
        self.assertRegex(
            linker_missing,
            r"printf '\[check\] warning: skipping the Windows test compile, linker %s is not installed",
            "a missing linker is a warning, like the Windows clippy step",
        )
        self.assertRegex(
            target_missing,
            r"printf '\[check\] warning: skipping the Windows test compile, target %s is not installed",
            "a missing target is a warning too",
        )

    def test_the_matrix_covers_every_optional_feature(self):
        optional = set(FEATURES) - {"default"}

        self.assertEqual(set(matrix_features()), optional)
        self.assertEqual(len(matrix_features()), len(optional), "each feature is checked once")

    def test_the_matrix_runs_after_the_headless_build_and_before_the_python_checks(self):
        commands = [command for _, command in steps()]
        headless = commands.index("cargo test --locked --no-default-features")
        first_python = next(index for index, command in enumerate(commands) if command.startswith("python3"))

        for feature in matrix_features():
            position = commands.index(f"cargo check --locked --no-default-features --features {feature}")
            self.assertTrue(headless < position < first_python, feature)

    def test_development_md_lists_every_step_of_the_script(self):
        missing = [command for _, command in steps() if f"`{command}`" not in DEVELOPMENT_MD]

        self.assertEqual(missing, [], "add these to the step list under 'Checks' in docs/development.md")


    def test_a_failing_rustup_is_reported_as_itself_and_skips_the_windows_steps(self):
        code, out, err = run_fragment(windows_steps(), {
            "rustup": 'echo "error: rustup could not read its settings" >&2; echo "second line" >&2; exit 1',
        })

        self.assertEqual(code, 0, "the gate goes on: Windows is optional")
        self.assertEqual(out, "", "no Windows step runs")
        self.assertIn("skipping the Windows steps", err)
        self.assertIn("error: rustup could not read its settings", err, "rustup's own message")
        self.assertNotIn("second line", err, "one line is enough")
        self.assertNotIn("is not installed", err, "a broken rustup is not a missing target")

    def test_a_missing_rustup_is_reported_as_itself(self):
        code, out, err = run_fragment(windows_steps(), {})

        self.assertEqual(code, 0)
        self.assertEqual(out, "")
        self.assertRegex(err, r"skipping the Windows steps.*rustup.*not found")
        self.assertNotIn("is not installed", err)

    def test_a_missing_windows_target_is_still_reported_as_a_missing_target(self):
        code, out, err = run_fragment(windows_steps(), {"rustup": "echo x86_64-unknown-linux-gnu"})

        self.assertEqual(code, 0)
        self.assertEqual(out, "")
        self.assertEqual(err.count(f"target {WINDOWS_TARGET} is not installed"), 2, err)
        self.assertNotIn("rustup", err)

    def test_the_windows_steps_run_with_the_target_and_the_linker(self):
        rustup = {"rustup": f"echo x86_64-unknown-linux-gnu; echo {WINDOWS_TARGET}"}

        code, out, err = run_fragment(windows_steps(), {**rustup, "fake-mingw-gcc": "exit 0"})
        self.assertEqual(code, 0)
        self.assertEqual(err.count("CHECK_WINE=1"), 1, "the wine step is off, and says so once")
        self.assertEqual(out.splitlines(), [
            f"RAN cargo clippy --locked --target {WINDOWS_TARGET} --all-targets -- -D warnings",
            f"RAN {WINDOWS_TEST_COMPILE}",
        ])

        code, out, err = run_fragment(windows_steps(), rustup)
        self.assertEqual(code, 0)
        self.assertEqual(out.splitlines(), [
            f"RAN cargo clippy --locked --target {WINDOWS_TARGET} --all-targets -- -D warnings"])
        self.assertIn("linker fake-mingw-gcc is not installed", err)

    def test_cargo_deny_is_an_optional_step_after_the_tests_and_before_the_python_checks(self):
        commands = [command for _, command in steps()]
        helpers = dict((command, helper) for helper, command in steps())
        first_python = next(index for index, command in enumerate(commands) if command.startswith("python3"))

        self.assertEqual(helpers["cargo deny check"], "step")
        self.assertTrue(commands.index("cargo test --locked --no-default-features")
                        < commands.index("cargo deny check") < first_python)

    def test_cargo_deny_runs_when_installed_and_is_skipped_with_a_warning_when_not(self):
        code, out, err = run_fragment(deny_step(), {"cargo": "exit 0"})
        self.assertEqual((code, out, err), (0, "RAN cargo deny check\n", ""))

        for tools in ({}, {"cargo": 'echo "error: no such command: `deny`" >&2; exit 101'}):
            with self.subTest(tools=sorted(tools)):
                code, out, err = run_fragment(deny_step(), tools)
                self.assertEqual((code, out), (0, ""), "a missing tool never fails the gate")
                self.assertIn("warning: skipping the advisory and licence check", err)
                self.assertIn("cargo install cargo-deny", err)

    def test_deny_toml_allows_the_permissive_licenses_and_only_those(self):
        licenses = DENY["licenses"]

        self.assertEqual(licenses["version"], 2)
        self.assertEqual(
            licenses["allow"], ["MIT", "Apache-2.0", "Unicode-3.0", "Zlib", "ISC", "BSL-1.0"])
        # Everything else is a per-crate exception, with a reason in the file. Copyleft stays out,
        # except the file-level MPL-2.0 of the crates the desktop shell's tauri-utils brings, by name.
        for exception in licenses["exceptions"]:
            self.assertEqual(sorted(exception), ["allow", "crate"])
            for name in exception["allow"]:
                if name == "MPL-2.0":
                    self.assertIn(exception["crate"], MPL_CRATES)
                    continue
                self.assertNotRegex(name, r"GPL|AGPL|LGPL|MPL|EUPL|CDDL", exception["crate"])
        self.assertEqual(DENY["advisories"]["version"], 2)
        self.assertEqual(DENY["sources"], {"unknown-registry": "deny", "unknown-git": "deny"})
        self.assertIs(DENY["graph"]["all-features"], True, "optional features are held to the policy too")


if __name__ == "__main__":
    unittest.main()
