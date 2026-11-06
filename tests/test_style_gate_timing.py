"""Timing budgets in tests: a ratchet against fixed upper bounds and fixed must-happen waits.

A test that asserts "this took less than 100 ms" or waits "up to 2 s" for an event is right on an
idle machine and wrong on the gate host, which runs at `nice 19` next to builds. `testkit::wait_until`
with `PATIENCE` (a 30 s ceiling that costs nothing on a pass) is the way to wait for an event that
must happen, and an upper bound on a duration is asserted by what the operation was held back by,
not by the clock (style rule 15, `docs/development/style.md`). Two ratchets and one hard zero over
the test code of `src/` and `tests/`, each a `dict[path, count]` that may only fall, like the
checks of `test_style_gate.py`:

1. `FIXED_UPPER_BOUNDS`: `elapsed < Duration::from_*(..)`, a wall-clock ceiling on an operation.
2. `FIXED_WAITS`, four shapes of waiting for something with a guessed budget:
   - `recv_timeout(Duration::from_*(..))` followed by `.unwrap()`, `.expect(..)` or `?`;
   - `wait_until`, `wait_for`, `wait_for_describing` or `wait_for_daemon_ready` with a
     `Duration::from_*(..)` budget instead of `PATIENCE`;
   - a hand-rolled deadline, `Instant::now() + Duration::from_*(..)`;
   - `thread::sleep(..)` without `// negative assertion: bounded observation window` on its line
     or in the three lines above it (a sleep that waits for nothing to happen, which no event
     can end early, is the one legitimate use).
3. Hard zero: `std::env::temp_dir().join(format!(..))`, a hand-built temporary directory
   (`testkit::TempDir` is random, removed on drop and on a panic).

Test code is every `src/` file that only exists for tests, every file in `tests/`, and the
`#[cfg(test)]` items of the other `src/` files. Comments and string literals are blanked before a
pattern is looked for, as in `test_style_gate.py`.

Run alone: `python3 -B -m unittest tests.test_style_gate_timing`.
"""

import re
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from test_architecture import (  # noqa: E402  (path set up above)
    matching,
    remove_test_items,
    strip_comments_and_strings,
)
from test_style_gate import (  # noqa: E402
    SRC,
    TESTS,
    all_files,
    failure,
    is_test_file,
    ratchet_problems,
    relative,
)

# Check 1. Test files with a fixed ceiling on a duration, with the count. These 36 sites were
# counted on 2026-10-25; they are converted as the tests are touched, and the entry falls with each
# one. A new entry is a new flaky test.
FIXED_UPPER_BOUNDS: dict[str, int] = {
    "src/backend_http.rs": 1,
    "src/backend_shutdown.rs": 2,
    "src/clock.rs": 1,
    "src/context_probe.rs": 1,
    "src/daemon/tests/connection.rs": 1,
    "src/gpu.rs": 3,
    "src/http_lite/tests.rs": 2,
    "src/inference_gateway/accept_tests.rs": 1,
    "src/platform/tty/tests.rs": 1,
    "src/pre_start_hook.rs": 3,
    "src/process_lifecycle.rs": 1,
    "src/product/service.rs": 1,
    "src/product/service/stop_tests.rs": 2,
    "src/protocol/client_tests.rs": 3,
    "src/supervisor/tests/gpu_resume.rs": 2,
    "src/supervisor/tests/mod.rs": 1,
    "src/testkit/tests.rs": 4,
    "src/tui/cockpit/overlay_tests.rs": 1,
    "src/tui/cockpit/theme_tests.rs": 2,
    "src/tui/mod.rs": 1,
}

# Check 2. Test files with a wait or a sleep on a guessed budget, with the count: 26 receives,
# 4 wait-helper budgets, 15 deadlines and 66 sleeps at the time of counting. Same
# rule as above.
FIXED_WAITS: dict[str, int] = {
    "src/app/daemon_child.rs": 1,
    "src/app/lock.rs": 2,
    "src/backend_http.rs": 2,
    "src/backend_shutdown.rs": 1,
    "src/cli/tests/wire.rs": 1,
    "src/context_probe.rs": 1,
    "src/context_probe/runner_tests.rs": 1,
    "src/control_plane/active_energy_tests.rs": 1,
    "src/control_plane/mod.rs": 5,
    # The native-slot fixture of the archive's tests, moved out of `src/conversation_cache.rs`
    # with its two bounded deadlines, so the module under test keeps the size it was given.
    "src/conversation_cache/tests/native_fixture.rs": 2,
    "src/daemon/tests/connection.rs": 4,
    "src/daemon/tests/http.rs": 1,
    "src/daemon/tests/sampler.rs": 2,
    "src/gpu.rs": 3,
    "src/gpu/limits_tests.rs": 1,
    # The one sleep of the protected-runner test's `try_wait` loop: the loop keeps the test's
    # cleanup of the detached child, so it is a poll and not a wait on an event. Its two
    # hand-rolled deadlines and the sleep that waited for a pid file are gone.
    "src/host_performance.rs": 1,
    "src/host_power.rs": 2,
    "src/http_lite/limits_tests.rs": 2,
    "src/http_lite/tests.rs": 6,
    "src/inference_gateway/accept_tests.rs": 1,
    "src/inference_gateway/core_tests.rs": 4,
    "src/model_profile.rs": 1,
    "src/platform/gpu/nvml.rs": 1,
    "src/platform/ipc.rs": 2,
    "src/platform/process/windows.rs": 5,
    "src/platform/tty/tests.rs": 1,
    "src/pre_start_hook.rs": 3,
    "src/process_lifecycle.rs": 6,
    "src/product/archive/archive_tests.rs": 1,
    "src/product/service/stop_tests.rs": 1,
    "src/prompt_cache/staging.rs": 1,
    "src/protocol/client_tests.rs": 5,
    "src/readiness.rs": 6,
    "src/supervisor/limits_tests.rs": 1,
    "src/supervisor/tests/cache.rs": 2,
    "src/supervisor/tests/gpu_resume.rs": 1,
    "src/supervisor/tests/hibernation.rs": 1,
    "src/supervisor/tests/mod.rs": 4,
    "src/supervisor/tests/port_probe.rs": 1,
    "src/supervisor/tests/pre_start_hook.rs": 1,
    "src/supervisor/tests/writeback.rs": 1,
    "src/testkit/script_tests.rs": 1,
    "src/testkit/tests.rs": 4,
    "src/tui/actions.rs": 1,
    "src/tui/cockpit/overlay_tests.rs": 1,
    "src/tui/cockpit/theme_tests.rs": 1,
    "src/tui/dashboard.rs": 2,
    "src/tui/mod.rs": 4,
    "tests/app_headless.rs": 1,
    "tests/fix_transport.rs": 3,
}

NEGATIVE_ASSERTION = re.compile(r"negative assertion")
DURATION = r"(?:std::time::)?Duration::from_\w+\s*\("


# ---------------------------------------------------------------------------------------------
# Test code
# ---------------------------------------------------------------------------------------------


def test_code(text: str, whole_file: bool) -> str:
    """`text` with comments and strings blanked, and, unless `whole_file`, only its test items.

    Everything that is not test code becomes spaces; newlines stay, so a line number in the
    result is a line number in the file.
    """
    code = strip_comments_and_strings(text)
    if whole_file:
        return code
    production = remove_test_items(code)
    return "".join(
        char if production_char != char or char == "\n" else " "
        for production_char, char in zip(production, code)
    )


def line_of(text: str, offset: int) -> int:
    return text.count("\n", 0, offset) + 1


# ---------------------------------------------------------------------------------------------
# Detection. Each function takes test code (and the raw text where a comment matters) and returns
# the 1-based lines of its findings.
# ---------------------------------------------------------------------------------------------

UPPER_BOUND = re.compile(
    r"\b(?:elapsed\w*\s*(?:\(\s*\))?|duration_since\s*\([^)]*\))\s*<=?\s*" + DURATION
)


def fixed_upper_bounds(code: str) -> list[int]:
    return [line_of(code, match.start()) for match in UPPER_BOUND.finditer(code)]


RECV_TIMEOUT = re.compile(r"\brecv_timeout\s*\(")
WAIT_CALL = re.compile(r"\b(?:wait_until|wait_for|wait_for_describing|wait_for_daemon_ready)\s*\(")
DEADLINE = re.compile(r"\bInstant::now\s*\(\s*\)\s*\+\s*" + DURATION)
SLEEP = re.compile(r"\bthread::sleep\s*\(")
LITERAL_DURATION = re.compile(r"^\s*" + DURATION)
MUST_HAPPEN = re.compile(r"\s*(?:\.\s*(?:unwrap|expect)\s*\(|\?)")


def literal_receive_budgets(code: str) -> list[int]:
    """`recv_timeout(Duration::from_*(..))` whose answer must be there: unwrapped or `?`-ed."""
    found = []
    for match in RECV_TIMEOUT.finditer(code):
        open_at = match.end() - 1
        close = matching(code, open_at)
        argument = code[open_at + 1 : close]
        if LITERAL_DURATION.match(argument) and MUST_HAPPEN.match(code, close + 1):
            found.append(line_of(code, match.start()))
    return found


def arguments_of(code: str, open_at: int) -> list[str]:
    """The top-level arguments of the call whose `(` is at `open_at`.

    Empty ones are kept: a string literal is blanked to spaces, and the arguments after it must
    stay where they are.
    """
    body = code[open_at + 1 : matching(code, open_at)]
    arguments, depth, start = [], 0, 0
    for index, char in enumerate(body):
        if char in "([{":
            depth += 1
        elif char in ")]}":
            depth -= 1
        elif char == "," and depth == 0:
            arguments.append(body[start:index])
            start = index + 1
    return arguments + [body[start:]]


def literal_wait_budgets(code: str) -> list[int]:
    """Calls of the wait helpers whose budget (the second argument) is a `Duration::from_*`."""
    found = []
    for match in WAIT_CALL.finditer(code):
        arguments = arguments_of(code, match.end() - 1)
        if len(arguments) > 1 and LITERAL_DURATION.match(arguments[1]):
            found.append(line_of(code, match.start()))
    return found


def hand_rolled_deadlines(code: str) -> list[int]:
    return [line_of(code, match.start()) for match in DEADLINE.finditer(code)]


def unmarked_sleeps(code: str, raw: str) -> list[int]:
    """Sleeps without a `negative assertion` comment on their line or the three lines above."""
    lines = raw.splitlines()
    found = []
    for match in SLEEP.finditer(code):
        line = line_of(code, match.start())
        nearby = lines[max(line - 4, 0) : line]
        if not any(NEGATIVE_ASSERTION.search(text) for text in nearby):
            found.append(line)
    return found


def fixed_waits(code: str, raw: str) -> list[int]:
    return sorted(
        literal_receive_budgets(code)
        + literal_wait_budgets(code)
        + hand_rolled_deadlines(code)
        + unmarked_sleeps(code, raw)
    )


HAND_BUILT_TEMP_DIR = re.compile(r"\btemp_dir\s*\(\s*\)\s*\.\s*join\s*\(\s*&?\s*format!")


def hand_built_temp_dirs(code: str) -> list[int]:
    return [line_of(code, match.start()) for match in HAND_BUILT_TEMP_DIR.finditer(code)]


# ---------------------------------------------------------------------------------------------
# The scan of this repository
# ---------------------------------------------------------------------------------------------


# The helper that implements the waiting; its own poll is the one sleep that is allowed.
WAIT_IMPLEMENTATION = "src/testkit/wait.rs"


def test_sources(src: Path, tests: Path):
    """(path, raw text, test code) of every Rust file that holds test code."""
    for path in all_files(src) + all_files(tests):
        if relative(path) == WAIT_IMPLEMENTATION:
            continue
        raw = path.read_text(encoding="utf-8")
        whole = tests in path.parents or is_test_file(path, src)
        code = test_code(raw, whole)
        if code.strip():
            yield path, raw, code


def scan(src: Path, tests: Path, find) -> dict[str, int]:
    """The files with findings of `find(code, raw)`, with their counts."""
    counts = {}
    for path, raw, code in test_sources(src, tests):
        count = len(find(code, raw))
        if count:
            counts[relative(path)] = count
    return counts


def scan_sites(src: Path, tests: Path, find) -> list[str]:
    return [
        f"{relative(path)}:{line}"
        for path, raw, code in test_sources(src, tests)
        for line in find(code, raw)
    ]


class TimingBudgets(unittest.TestCase):
    def test_a_test_does_not_assert_a_fixed_ceiling_on_a_duration(self):
        found = scan(SRC, TESTS, lambda code, _: fixed_upper_bounds(code))
        problems = ratchet_problems("FIXED_UPPER_BOUNDS", found, FIXED_UPPER_BOUNDS)
        self.assertEqual(
            [],
            problems,
            failure(
                "`elapsed < Duration::from_*(..)` in a test: assert on what held the operation "
                "back (a release the test controls), not on the clock",
                problems,
            ),
        )

    def test_a_test_waits_for_an_event_with_patience_not_a_guessed_budget(self):
        found = scan(SRC, TESTS, fixed_waits)
        problems = ratchet_problems("FIXED_WAITS", found, FIXED_WAITS)
        self.assertEqual(
            [],
            problems,
            failure(
                "a wait or sleep with a guessed budget in a test: use `testkit::wait_until` "
                "with `PATIENCE` (or mark a sleep that waits for nothing to happen with "
                "`// negative assertion: bounded observation window`)",
                problems,
            ),
        )

    def test_no_test_builds_a_temporary_directory_by_hand(self):
        sites = scan_sites(SRC, TESTS, lambda code, _: hand_built_temp_dirs(code))
        self.assertEqual(
            [],
            sites,
            failure("`temp_dir().join(format!(..))` in a test: use `testkit::TempDir`", sites),
        )


# ---------------------------------------------------------------------------------------------
# The detectors on snippets: what each one flags and what it leaves alone
# ---------------------------------------------------------------------------------------------


def code_of(text: str) -> str:
    return strip_comments_and_strings(text)


class Detectors(unittest.TestCase):
    def test_a_ceiling_on_elapsed_time_is_found_in_every_spelling(self):
        text = (
            "assert!(started.elapsed() < Duration::from_millis(100));\n"
            "assert!(start.elapsed() <= std::time::Duration::from_secs(2));\n"
            "assert!(elapsed < Duration::from_millis(500), \"slow\");\n"
            "assert!(Instant::now().duration_since(t) < Duration::from_secs(1));\n"
            "assert!(started.elapsed() > Duration::from_millis(100));\n"
            "assert!(started.elapsed() < budget);\n"
            "assert!(waited < Duration::from_secs(1));\n"
            "// assert!(started.elapsed() < Duration::from_secs(9));\n"
        )
        self.assertEqual([1, 2, 3, 4], fixed_upper_bounds(code_of(text)))

    def test_a_receive_that_must_succeed_on_a_literal_budget_is_found(self):
        text = (
            "rx.recv_timeout(Duration::from_millis(100)).unwrap();\n"
            "rx.recv_timeout(std::time::Duration::from_secs(1)).expect(\"event\");\n"
            "let value = rx.recv_timeout(Duration::from_secs(2))?;\n"
            "rx.recv_timeout(\n    Duration::from_secs(5),\n)\n.unwrap();\n"
            "rx.recv_timeout(PATIENCE).unwrap();\n"
            "assert!(rx.recv_timeout(Duration::from_millis(50)).is_err());\n"
            "let wait = Duration::from_secs(3);\nrx.recv_timeout(wait).unwrap();\n"
        )
        self.assertEqual([1, 2, 3, 4], literal_receive_budgets(code_of(text)))

    def test_a_wait_helper_with_a_literal_budget_is_found_and_patience_is_not(self):
        text = (
            'wait_until("a", Duration::from_secs(1), || ready());\n'
            'wait_for("b", std::time::Duration::from_millis(500), || Some(1));\n'
            "wait_for_daemon_ready(&socket, Duration::from_secs(2)).unwrap();\n"
            'wait_until("c", PATIENCE, || ready());\n'
            'wait_until("d", TIMEOUT, || ready());\n'
            'wait_until(\n    "e",\n    Duration::from_secs(1),\n    || ready(),\n);\n'
            'wait_until("f", PATIENCE, || poll(Duration::from_millis(5)));\n'
        )
        self.assertEqual([1, 2, 3, 6], literal_wait_budgets(code_of(text)))

    def test_a_hand_rolled_deadline_is_found(self):
        text = (
            "let deadline = Instant::now() + Duration::from_secs(5);\n"
            "let deadline = std::time::Instant::now() + std::time::Duration::from_millis(300);\n"
            "let deadline = Instant::now() + PATIENCE;\n"
            "let later = started + Duration::from_secs(1);\n"
        )
        self.assertEqual([1, 2], hand_rolled_deadlines(code_of(text)))

    def test_a_sleep_is_found_unless_it_is_marked_a_negative_assertion(self):
        text = (
            "std::thread::sleep(Duration::from_millis(10));\n"  # 1: found
            "// negative assertion: bounded observation window\n"
            "std::thread::sleep(Duration::from_millis(50));\n"  # 3: marked above
            "std::thread::sleep(Duration::from_millis(50)); // negative assertion: nothing arrives\n"  # 4
            "let a = 1;\nlet b = 2;\nlet c = 3;\nlet d = 4;\n"
            "std::thread::sleep(Duration::from_millis(10));\n"  # 9: the marker is out of reach
            "// a plain comment\nthread::sleep(pause);\n"  # 11: found
        )
        self.assertEqual([1, 9, 11], unmarked_sleeps(code_of(text), text))

    def test_every_shape_counts_once_per_site_and_comments_and_strings_do_not(self):
        text = (
            'let note = "rx.recv_timeout(Duration::from_secs(1)).unwrap()";\n'
            "// std::thread::sleep(Duration::from_secs(1));\n"
            "let deadline = Instant::now() + Duration::from_secs(1);\n"
        )
        self.assertEqual([3], fixed_waits(code_of(text), text))

    def test_a_hand_built_temporary_directory_is_found(self):
        text = (
            'let a = std::env::temp_dir().join(format!("x-{}", id));\n'
            'let b = std::env::temp_dir()\n    .join(format!("y-{id}"));\n'
            'let c = std::env::temp_dir().join("fixed");\n'
            "let d = TempDir::new(\"x\");\n"
            "fn current() -> PathBuf { std::env::temp_dir() }\n"
        )
        self.assertEqual([1, 2], hand_built_temp_dirs(code_of(text)))

    def test_only_test_items_of_a_production_file_are_test_code(self):
        text = (
            "fn run() { std::thread::sleep(Duration::from_secs(1)); }\n"
            "#[cfg(test)]\nmod tests {\n    fn t() { std::thread::sleep(Duration::from_secs(1)); }\n}\n"
        )
        code = test_code(text, whole_file=False)
        self.assertEqual(text.count("\n"), code.count("\n"))
        self.assertEqual([4], unmarked_sleeps(code, text))
        self.assertEqual([1, 4], unmarked_sleeps(test_code(text, whole_file=True), text))


class Repository(unittest.TestCase):
    def test_the_scan_sees_the_test_code_of_both_trees(self):
        paths = {relative(path) for path, _, _ in test_sources(SRC, TESTS)}
        self.assertIn("src/testkit/tests.rs", paths, "a test file of src")
        self.assertIn("tests/app_headless.rs", paths, "an integration test")
        self.assertIn("src/gpu.rs", paths, "a production file with a test module")


if __name__ == "__main__":
    unittest.main()
