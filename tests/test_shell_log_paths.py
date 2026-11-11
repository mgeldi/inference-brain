"""Where the desktop shell's log file can be started, pinned as text checks.

`inference_brain::desktop::shell_log::start` makes the process-wide log write `desktop.log` into the
folder it is given, and nothing takes that back: a test that started it on a folder it removes
afterwards would find the folder again with the next line the process says (`private_directory`
makes it recursively). So a test process must never start it on a folder of its own making outside
the library's `TempDir` test, and the shell's tests must not start it at all. The lines the shell
says before it is started wait in memory and reach no file.

- the one call in the shell's non-test code is `boot`, which a window of the toolkit runs;
- no test file of the shell crate starts the log;
- in the library only `shell_log_tests` does, on a `TempDir` of the testkit, and nothing else of the
  library calls `shell_log::note` or `start`.
"""
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SHELL = ROOT / "desktop" / "src-tauri" / "src"
LIBRARY = ROOT / "src"


def sources(directory):
    return sorted(directory.rglob("*.rs"))


def is_test_file(path):
    return path.name.endswith("_tests.rs") or path.name == "tests.rs"


def mentions(path, needle):
    return needle in path.read_text(encoding="utf-8")


class ShellLogPathTests(unittest.TestCase):
    def test_the_shell_starts_the_log_in_its_boot_and_nowhere_else(self):
        callers = [path for path in sources(SHELL) if mentions(path, "shell_log::start(")]

        self.assertEqual([path.name for path in callers], ["lib.rs"], callers)
        lib = (SHELL / "lib.rs").read_text(encoding="utf-8")
        boot = lib[lib.index("fn boot("):]
        self.assertIn("shell_log::start(", boot, "in `boot`, after the core is up")

    def test_no_test_of_the_shell_crate_starts_the_log(self):
        starters = [path for path in sources(SHELL) if is_test_file(path) and mentions(path, "shell_log::")]

        self.assertEqual(starters, [], "a test hands the rejected command to a fake `Bridge::note` instead")

    def test_in_the_library_only_its_own_module_and_its_test_touch_the_log(self):
        touching = [
            path.relative_to(ROOT).as_posix()
            for path in sources(LIBRARY)
            if mentions(path, "shell_log::note(") or mentions(path, "shell_log::start(")
        ]

        self.assertEqual(touching, ["src/desktop/shell_log_tests.rs"])
        test = (LIBRARY / "desktop" / "shell_log_tests.rs").read_text(encoding="utf-8")
        self.assertIn('TempDir::new("shell-log-global")', test, "on a folder of the testkit that is removed")


if __name__ == "__main__":
    unittest.main()
