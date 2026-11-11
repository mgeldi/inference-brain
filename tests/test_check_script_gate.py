"""The test steps of `scripts/check.sh`: the leak guard on the Python steps, the skip report, and
the opt-in wine run of the Windows tests.

`tests/test_check_script.py` pins the step list and the Windows branches. This file pins:

- every Python step and every `cargo test` run goes through `test_step`, which gives the step a
  fresh `TMPDIR`, fails it when it leaves anything there, and reports what it did not run;
- the guard and the report themselves, by running the real functions of the script (cut out as
  text) around a fake command: a leak fails, a clean step passes, the ignored tests of cargo's
  `test result:` lines and the skips of `CHECK_SKIP_LOG` and of a verbose unittest run are counted
  and named, and nothing is left behind in `TMPDIR` afterwards;
- the wine step runs only with `CHECK_WINE=1` and wine installed, after the Windows test compile,
  in a throwaway prefix without a display, and says how to turn it on otherwise;
- the documentation names both variables.

Run alone: `python3 -B -m unittest tests.test_check_script_gate`.
"""

import os
try:
    import pty
except ImportError:
    pty = None
import re
import shlex
import shutil
import subprocess
import sys
import tempfile
import textwrap
import unittest
from pathlib import Path
from unittest import mock

sys.path.insert(0, str(Path(__file__).resolve().parent))
from test_check_script import (  # noqa: E402  (path set up above)
    CHECK_SH,
    DEVELOPMENT_MD,
    ROOT,
    WINDOWS_TARGET,
    WINDOWS_TEST_COMPILE,
    run_fragment,
    steps,
    windows_steps,
)

# A test step of the gate: the bus is named to one that is not running, as every other one.
WINE_COMMAND = (
    f"env DBUS_SESSION_BUS_ADDRESS=unix:path=/nonexistent/ib-test-bus "
    f"cargo test --locked --target {WINDOWS_TARGET} --lib -- --test-threads=4"
)
RUNNER_VARIABLE = "CARGO_TARGET_X86_64_PC_WINDOWS_GNU_RUNNER"
RUSTUP = {"rustup": f"echo x86_64-unknown-linux-gnu; echo {WINDOWS_TARGET}"}

# `announce`, `step`, the scratch directories, the leak guard and the skip report: everything
# between the helper comment and the optional wine run.
LIBRARY = CHECK_SH[
    CHECK_SH.index("# Prints `[check] <command>`"): CHECK_SH.index("# The optional run of the Windows")
]

CARGO_RESULT = (
    "test result: ok. {passed} passed; 0 failed; {ignored} ignored; 0 measured; 0 filtered out; "
    "finished in 0.1s"
)


def run_library(call, tmpdir):
    """Run `call` after the library part of the script, with `tmpdir` as TMPDIR.

    Returns (exit status, stdout, stderr). The library's EXIT trap removes its scratch
    directories, so `tmpdir` is empty again afterwards.
    """
    script = "set -euo pipefail\n" + LIBRARY + call
    result = subprocess.run(
        [shutil.which("bash"), "-c", script],
        env=child_environment(TMPDIR=str(tmpdir)), text=True, capture_output=True, timeout=60,
    )
    return result.returncode, result.stdout, result.stderr


def child_environment(**extra):
    """The environment of the script under test: the caller's, without the switches of the gate.

    `CHECK_KEEP_TMP=1` (the documented way to inspect a leak) reaches the Python steps of a gate
    run, and would otherwise keep the scratch directories these tests expect to be removed.
    """
    kept = {name: value for name, value in os.environ.items() if not name.startswith("CHECK_")}
    return {**kept, **extra}


def run_library_on_a_terminal(call, tmpdir, **extra):
    """Like `run_library`, with the script's standard output a pseudo-terminal.

    Returns (exit status, what the script wrote to the terminal).
    """
    if pty is None:
        raise unittest.SkipTest("this Python build has no POSIX pseudo-terminals")
    script = "set -euo pipefail\n" + LIBRARY + call
    master, slave = pty.openpty()
    try:
        process = subprocess.Popen(
            [shutil.which("bash"), "-c", script], stdout=slave, stderr=subprocess.DEVNULL,
            env=child_environment(TMPDIR=str(tmpdir), **extra),
        )
        os.close(slave)
        output = b""
        while True:
            try:
                chunk = os.read(master, 4096)
            except OSError:  # the slave side is closed: the script is done
                break
            if not chunk:
                break
            output += chunk
        return process.wait(timeout=60), output.decode(errors="replace")
    finally:
        os.close(master)


class TestStepsTest(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory(prefix="check-gate-test-")
        self.addCleanup(self.temp.cleanup)
        self.tmpdir = Path(self.temp.name)

    def run_step(self, *words):
        return run_library(f"test_step {shlex.join(words)}\n", self.tmpdir)

    def test_every_python_step_and_every_cargo_test_run_goes_through_the_leak_guard(self):
        guarded = [
            (helper, command) for helper, command in steps()
            if command.startswith("python3")
            or (command.startswith("cargo test") and "--target" not in command)
        ]

        self.assertEqual(
            sorted(command.split()[0] + " " + command.split()[1] for _, command in guarded),
            ["cargo test"] * 2 + ["python3 -B"] * 4,
            "the two cargo test runs and the four Python steps",
        )
        for helper, command in guarded:
            self.assertEqual(helper, "test_step", command)

    def test_the_python_unit_tests_run_verbose_so_that_their_skips_have_names(self):
        for _, command in steps():
            if command.startswith("python3 -B -m unittest"):
                self.assertIn(" -v ", command)

    def test_a_python_step_that_leaves_a_directory_in_tmpdir_fails_and_names_it(self):
        code, out, err = self.run_step(
            sys.executable, "-c",
            "import os, tempfile; os.mkdir(os.path.join(tempfile.gettempdir(), 'leaked-profile'))",
        )

        self.assertEqual(code, 1)
        self.assertIn("FAIL: the tests left 1 entries in TMPDIR", err)
        self.assertIn("leaked-profile", err)
        self.assertEqual(list(self.tmpdir.iterdir()), [], "the script cleaned up after itself")

    def test_a_clean_python_step_passes_and_leaves_nothing_behind(self):
        code, out, err = self.run_step(
            sys.executable, "-c",
            "import tempfile\nwith tempfile.TemporaryDirectory() as d: open(d + '/f', 'w').close()",
        )

        self.assertEqual((code, err), (0, ""))
        self.assertIn("not run by this step: 0 ignored, 0 skipped", out)
        self.assertEqual(list(self.tmpdir.iterdir()), [])

    def test_a_failing_step_fails_the_script_with_its_own_status_and_no_skip_report(self):
        code, out, err = self.run_step("sh", "-c", "echo before; exit 7")

        self.assertEqual(code, 7)
        self.assertIn("before", out)
        self.assertNotIn("not run by this step", out)
        self.assertEqual(list(self.tmpdir.iterdir()), [])

    def test_the_report_counts_ignored_tests_and_names_the_skips_of_both_kinds(self):
        script = textwrap.dedent(f"""
            echo 'running 3 tests'
            echo '{CARGO_RESULT.format(passed=3, ignored=2)}'
            echo '{CARGO_RESULT.format(passed=9, ignored=4)}'
            echo 'test_probe (tests.test_a.Probe.test_probe) ... skipped '"'"'no driver here'"'"
            echo 'test_ok (tests.test_a.Probe.test_ok) ... ok'
            echo 'gpu::tests::probe_without_a_driver: this host has a GPU driver' >> "$CHECK_SKIP_LOG"
        """)

        code, out, err = self.run_step("sh", "-c", script)

        self.assertEqual((code, err), (0, ""))
        self.assertIn("[check] not run by this step: 6 ignored, 2 skipped because the host lacks a capability", out)
        self.assertIn("[check]   skipped: gpu::tests::probe_without_a_driver: this host has a GPU driver", out)
        self.assertIn("[check]   skipped: test_probe (tests.test_a.Probe.test_probe): no driver here", out)
        self.assertNotIn("test_ok (tests.test_a.Probe.test_ok)]", out, "a test that ran is not a skip")

    def test_a_long_skip_list_is_cut_after_twenty_names(self):
        script = 'for n in $(seq 1 25); do echo "test_$n: reason" >> "$CHECK_SKIP_LOG"; done'

        code, out, err = self.run_step("sh", "-c", script)

        self.assertEqual(code, 0, err)
        self.assertIn("25 skipped", out)
        self.assertEqual(out.count("[check]   skipped: "), 20)
        self.assertIn("[check]   ... and 5 more", out)

    def test_each_step_starts_with_an_empty_skip_log(self):
        first = 'echo "a::first: only in the first step" >> "$CHECK_SKIP_LOG"'
        script = f"test_step sh -c {shlex.quote(first)}\ntest_step sh -c 'true'\n"

        code, out, err = run_library(script, self.tmpdir)

        self.assertEqual(code, 0, err)
        self.assertEqual(
            out.count("[check]   skipped: a::first"), 1, "the second step does not repeat the first one's skips")
        self.assertEqual(out.count("[check] not run by this step: 0 ignored, 0 skipped"), 1)

    def test_a_real_verbose_unittest_run_reports_its_skip_by_name(self):
        suite = self.tmpdir.parent / (self.tmpdir.name + "-suite")
        suite.mkdir()
        self.addCleanup(shutil.rmtree, suite, ignore_errors=True)
        (suite / "test_probe.py").write_text(textwrap.dedent("""
            import unittest

            class Probe(unittest.TestCase):
                def test_runs(self):
                    pass

                def test_needs_a_gpu(self):
                    self.skipTest("this host has no GPU")
        """), encoding="utf-8", newline="\n")

        code, out, err = self.run_step(
            sys.executable, "-B", "-m", "unittest", "discover", "-v", "-s", str(suite), "-p", "test_*.py")

        self.assertEqual(code, 0, err)
        self.assertIn("1 skipped because the host lacks a capability", out)
        self.assertIn("test_needs_a_gpu (test_probe.Probe.test_needs_a_gpu): this host has no GPU", out)

    def test_the_switches_of_the_callers_gate_do_not_reach_the_script_under_test(self):
        # CHECK_KEEP_TMP=1 is how a leak is inspected; it must not turn these tests red.
        with mock.patch.dict(os.environ, {
            "CHECK_KEEP_TMP": "1", "CHECK_WINE": "1", "CHECK_SKIP_LOG": "/nonexistent/skips",
        }):
            code, out, err = self.run_step("sh", "-c", "true")

        self.assertEqual((code, err), (0, ""))
        self.assertNotIn("kept ", out + err)
        self.assertEqual(list(self.tmpdir.iterdir()), [], "the scratch directories are removed")
        self.assertIn("not run by this step: 0 ignored, 0 skipped", out)

    def test_cargo_keeps_its_colour_on_a_terminal_unless_the_caller_chose_otherwise(self):
        report = "sh -c 'echo color=${CARGO_TERM_COLOR-unset}'"

        code, shown = run_library_on_a_terminal(f"test_step {report}\n", self.tmpdir)
        self.assertEqual(code, 0, shown)
        self.assertIn("color=always", shown)

        code, shown = run_library_on_a_terminal(
            f"test_step {report}\n", self.tmpdir, CARGO_TERM_COLOR="never")
        self.assertEqual(code, 0, shown)
        self.assertIn("color=never", shown, "a colour setting of the caller is kept")

        code, out, err = self.run_step("sh", "-c", "echo color=${CARGO_TERM_COLOR-unset}")
        self.assertEqual(code, 0, err)
        self.assertIn("color=unset", out, "nothing to colour when the output goes to a file or pipe")

    def test_the_output_of_the_step_still_reaches_the_terminal(self):
        code, out, err = self.run_step("sh", "-c", "echo to-stdout; echo to-stderr >&2")

        self.assertEqual(code, 0)
        self.assertIn("to-stdout", out)
        self.assertIn("to-stderr", out + err, "stderr is kept in the log and shown")


class WineStepTest(unittest.TestCase):
    ENV_REPORT = (
        'printf "RAN %s\\n" "$*"; '
        'printf "prefix-exists=%s\\n" "$([ -d "${WINEPREFIX-}" ] && echo yes || echo no)"; '
        'printf "display=%s wayland=%s\\n" "${DISPLAY-unset}" "${WAYLAND_DISPLAY-unset}"; '
        f'printf "runner=%s\\n" "${{{RUNNER_VARIABLE}-unset}}"; '
        'printf "prefix=%s\\n" "${WINEPREFIX-unset}"; '
        'printf "overrides=%s debug=%s\\n" "${WINEDLLOVERRIDES-unset}" "${WINEDEBUG-unset}"'
    )

    def setUp(self):
        self.temp = tempfile.TemporaryDirectory(prefix="check-wine-test-")
        self.addCleanup(self.temp.cleanup)
        self.tmpdir = Path(self.temp.name)

    def run_windows(self, tools, wine_env=None, step_body=None):
        env = {"TMPDIR": str(self.tmpdir), "DISPLAY": ":0", "WAYLAND_DISPLAY": "wayland-0", **(wine_env or {})}
        kwargs = {} if step_body is None else {"step_body": step_body}
        return run_fragment(windows_steps(), {**RUSTUP, "fake-mingw-gcc": "exit 0", **tools}, env, **kwargs)

    def test_without_the_variable_the_step_is_off_and_one_line_says_how_to_turn_it_on(self):
        for env in ({}, {"CHECK_WINE": "0"}, {"CHECK_WINE": ""}):
            with self.subTest(env=env):
                code, out, err = self.run_windows({"wine": "exit 0"}, env)

                self.assertEqual(code, 0)
                self.assertNotIn(WINE_COMMAND, out)
                self.assertEqual(
                    [line for line in err.splitlines() if "CHECK_WINE" in line],
                    ["[check] note: not running the Windows tests under wine; set CHECK_WINE=1 to run them (needs wine)"],
                )

    def test_with_the_variable_but_without_wine_the_step_is_skipped_with_a_warning(self):
        code, out, err = self.run_windows({}, {"CHECK_WINE": "1"})

        self.assertEqual(code, 0, "a missing tool never fails the gate")
        self.assertNotIn(WINE_COMMAND, out)
        self.assertIn("warning: skipping the Windows test run, CHECK_WINE=1 but wine is not installed", err)

    def test_with_the_variable_and_wine_the_library_tests_run_after_the_compile(self):
        code, out, err = self.run_windows({"wine": "exit 0"}, {"CHECK_WINE": "1"})

        self.assertEqual(code, 0, err)
        runs = [line for line in out.splitlines() if line.startswith("RAN ")]
        self.assertEqual(runs[-2:], [f"RAN {WINDOWS_TEST_COMPILE}", f"RAN {WINE_COMMAND}"])
        self.assertNotIn("CHECK_WINE", err, "nothing to explain when it ran")

    def test_the_run_gets_a_throwaway_prefix_no_display_and_wine_as_the_cargo_runner(self):
        code, out, err = self.run_windows(
            {"wine": "exit 0"}, {"CHECK_WINE": "1"}, step_body=self.ENV_REPORT)

        self.assertEqual(code, 0, err)
        # The stub reports the environment of every step; the wine run is the last one.
        report = out.split(f"RAN {WINE_COMMAND}")[1]
        before = out.split(f"RAN {WINE_COMMAND}")[0]
        self.assertIn("display=:0 wayland=wayland-0", before, "the earlier steps keep the display")
        self.assertIn("runner=unset", before, "and the runner is set for the wine run only")
        self.assertIn("prefix-exists=yes", report)
        self.assertIn("display=unset wayland=unset", report)
        self.assertIn("runner=wine", report)
        self.assertIn("overrides=mscoree,mshtml=d;winemenubuilder.exe=d debug=-all", report)
        value = re.search(r"^prefix=(.*)$", report, re.MULTILINE).group(1)
        if os.name == "nt":
            value = subprocess.run(["cygpath", "-m", value], capture_output=True, text=True, check=True).stdout.strip()
        prefix = Path(value)
        self.assertEqual(prefix.parent, self.tmpdir)
        self.assertTrue(prefix.name.startswith("inference-brain-wine."))
        self.assertFalse(prefix.exists(), "the prefix is removed afterwards")
        self.assertEqual(list(self.tmpdir.iterdir()), [])

    def test_the_wineserver_is_waited_for_inside_the_run_before_the_prefix_goes(self):
        log = self.tmpdir.parent / (self.tmpdir.name + "-wineserver.log")
        self.addCleanup(lambda: log.unlink(missing_ok=True))
        wineserver = (
            'echo "WINESERVER $* prefix_exists=$([ -d "${WINEPREFIX-}" ] && echo yes || echo no) '
            'display=${DISPLAY-unset}" >> "$WINESERVER_LOG"'
        )
        code, out, err = self.run_windows(
            {"wine": "exit 0", "wineserver": wineserver},
            {"CHECK_WINE": "1", "WINESERVER_LOG": str(log)})

        self.assertEqual(code, 0, err)
        self.assertEqual(
            log.read_text().splitlines(), ["WINESERVER -w prefix_exists=yes display=unset"],
            "once, after the run, in its environment, while the prefix still exists")
        self.assertEqual(list(self.tmpdir.iterdir()), [], "and the prefix is gone afterwards")

    def test_the_wineserver_wait_never_changes_the_status_of_the_run(self):
        step = 'echo "RAN $*"; case "$*" in *--lib*) exit 3;; esac'
        for wineserver in ("exit 1", "sleep 0; exit 0"):
            with self.subTest(wineserver=wineserver):
                code, out, err = self.run_windows(
                    {"wine": "exit 0", "wineserver": wineserver}, {"CHECK_WINE": "1"}, step_body=step)

                self.assertEqual(code, 3, "the run's own status, whatever the wait did")
                self.assertEqual(list(self.tmpdir.iterdir()), [])

        code, out, err = self.run_windows(
            {"wine": "exit 0", "wineserver": "exit 1"}, {"CHECK_WINE": "1"})
        self.assertEqual(code, 0, "a failing wait does not fail a passing run")

    def test_a_failing_wine_run_fails_the_gate_and_still_removes_the_prefix(self):
        code, out, err = self.run_windows(
            {"wine": "exit 0"}, {"CHECK_WINE": "1"},
            step_body='echo "RAN $*"; case "$*" in *--lib*) exit 3;; esac')

        self.assertEqual(code, 3)
        self.assertEqual(list(self.tmpdir.iterdir()), [], "no wine prefix is left behind")

    def test_the_run_needs_the_target_and_the_linker_like_the_compile_it_follows(self):
        code, out, err = run_fragment(
            windows_steps(), {**RUSTUP, "wine": "exit 0"},
            {"CHECK_WINE": "1", "TMPDIR": str(self.tmpdir)})
        self.assertEqual(code, 0)
        self.assertNotIn(WINE_COMMAND, out)
        self.assertIn("linker fake-mingw-gcc is not installed", err)
        self.assertNotIn("CHECK_WINE", err, "no wine note without a linker")

        code, out, err = run_fragment(
            windows_steps(), {"rustup": "echo x86_64-unknown-linux-gnu", "wine": "exit 0"},
            {"CHECK_WINE": "1", "TMPDIR": str(self.tmpdir)})
        self.assertEqual(code, 0)
        self.assertEqual(out, "")
        self.assertNotIn("CHECK_WINE", err)

    def test_the_wine_command_is_a_listed_plain_step_after_the_compile(self):
        found = steps()
        commands = [command for _, command in found]
        helpers = dict((command, helper) for helper, command in found)

        self.assertEqual(helpers[WINE_COMMAND], "step", "the host TMPDIR guard cannot see a wine run")
        self.assertIn(WINE_COMMAND, commands)
        self.assertIn(
            'step cargo test --locked --target "$windows_target" --no-run\n    wine_tests\n',
            CHECK_SH,
            "the wine run follows the compile of the same test binaries, inside the linker branch",
        )
        self.assertIn("--lib", WINE_COMMAND)

    def test_the_gate_script_still_runs_the_privacy_scan_of_the_tree(self):
        lines = [line.strip() for line in CHECK_SH.splitlines()]

        self.assertIn("step scripts/privacy-gate.sh", lines, "the whole tree, not only what is staged")
        self.assertFalse([line for line in lines if "privacy-gate.sh --staged" in line])

    def test_the_documentation_names_the_variables_and_the_python_guard(self):
        for needle in ("CHECK_WINE=1", "CHECK_SKIP_LOG", f"`{WINE_COMMAND}`"):
            self.assertIn(needle, DEVELOPMENT_MD)
        self.assertTrue((ROOT / "scripts" / "check.sh").exists())


if __name__ == "__main__":
    unittest.main()
