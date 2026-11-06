"""The private session bus of the gate starts nothing.

`scripts/check-desktop.sh` and every probe that hands a program a private bus use
`scripts/dbus-no-activation.conf`. The stock session configuration lists the machine's service
directories, so a call to `org.freedesktop.secrets` starts the person's keyring (which finds their
own through the inherited `XDG_RUNTIME_DIR`) and one to `org.freedesktop.Notifications` starts
their notification daemon (which draws on their screen). This file pins the three things that keep
that from happening:

- the configuration names no service directory, no standard directories and no included file
  (`ServiceDirsOfTest`: read as XML, so the comment that talks about them does not count);
- a bus that runs it starts no service, and the same check on a configuration that does list the
  directories sees the service start (`StartsNothingTest`: it needs `dbus-run-session`,
  `dbus-send` and `touch`, and is skipped without them; nothing but its own bus and temporary
  directory is used);
- every script that starts a bus does it in one function (`scripts/private-bus.sh`), with that
  configuration, a runtime directory of its own and without the display variables, and no script
  runs a bus test outside `private_bus_step`. The guard reads a line as its commands: it cuts the
  trailing comment, splits on `;`, `&&`, `||` and `|`, removes the `command -v` probe from each
  segment and does not search a segment that is a message (it starts with the word that announces
  or prints), and searches the rest, quoted or not — a run in a quoted word, in an array, behind
  an `eval`, or after a message on the same line is seen. The check is tested against each way
  round it (`BusGuardTest`, `GateScriptTest`);
- every test step of the gate — the plain and headless steps, the desktop crate's step and the
  optional Windows run under wine — names a session bus that is not running, so none of them finds
  the person's own (left unset, the variable would fall back to `$XDG_RUNTIME_DIR/bus`).

Run alone: `python3 -B -m unittest tests.test_dbus_probe_config`. Needs Python 3.11 or newer.
"""

import os
import re
import shutil
import subprocess
import tempfile
import time
import unittest
import xml.etree.ElementTree as ET
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
CONFIG = ROOT / "scripts" / "dbus-no-activation.conf"
CHECK_DESKTOP_SH = (ROOT / "scripts" / "check-desktop.sh").read_text()

# What lets a bus start a program, or pull in a file that does.
ACTIVATING = ("servicedir", "standard_session_servicedirs", "standard_system_servicedirs", "servicehelper", "include", "includedir")
SERVICE = "org.example.IbProbe"


def activating_elements(text):
    """The names of the elements of a bus configuration that let it start a program, in order."""
    return [element.tag for element in ET.fromstring(text).iter() if element.tag in ACTIVATING]


class ServiceDirsOfTest(unittest.TestCase):
    def test_the_shipped_configuration_names_no_service_directory(self):
        text = CONFIG.read_text()

        self.assertEqual(ET.fromstring(text).tag, "busconfig")
        self.assertEqual(activating_elements(text), [], "a bus that can start programs reaches the person's keyring and screen")

    def test_the_check_sees_every_way_a_configuration_gains_one(self):
        base = CONFIG.read_text()
        for element in (
            "<servicedir>/usr/share/dbus-1/services</servicedir>",
            "<standard_session_servicedirs />",
            "<standard_system_servicedirs />",
            "<include>/etc/dbus-1/session.conf</include>",
            "<includedir>session.d</includedir>",
        ):
            changed = base.replace("</busconfig>", f"  {element}\n</busconfig>")

            self.assertNotEqual(activating_elements(changed), [], element)

    def test_the_bus_is_a_session_bus_with_a_socket_in_tmp_that_is_not_the_runtime_directorys(self):
        listen = [element.text for element in ET.fromstring(CONFIG.read_text()).iter("listen")]

        # The tray test refuses `$XDG_RUNTIME_DIR/bus` as the person's own session bus.
        self.assertEqual(listen, ["unix:tmpdir=/tmp"])
        self.assertEqual([element.text for element in ET.fromstring(CONFIG.read_text()).iter("type")], ["session"])


@unittest.skipUnless(
    shutil.which("dbus-run-session") and shutil.which("dbus-send") and shutil.which("touch"),
    "needs dbus-run-session, dbus-send and touch",
)
class StartsNothingTest(unittest.TestCase):
    """A synthetic service in a data directory of the test is started by a bus that lists the
    directories and not by the shipped one. The bus runs with nothing from the person's session."""

    def setUp(self):
        # Short: the sandbox holds a runtime directory, and socket paths are limited to 108 bytes.
        self.root = Path(tempfile.mkdtemp(prefix="ib-dbus-"))
        self.addCleanup(shutil.rmtree, self.root, ignore_errors=True)
        services = self.root / "data" / "dbus-1" / "services"
        services.mkdir(parents=True)
        self.marker = self.root / "started"
        (services / f"{SERVICE}.service").write_text(
            f"[D-BUS Service]\nName={SERVICE}\nExec={shutil.which('touch')} {self.marker}\n"
        )
        (self.root / "run").mkdir(mode=0o700)

    def ask_for_the_service(self, config):
        """Asks the bus of `config` to start the synthetic service; returns the process."""
        env = {
            "PATH": os.environ.get("PATH", "/usr/bin:/bin"),
            "HOME": str(self.root / "home"),
            "XDG_RUNTIME_DIR": str(self.root / "run"),
            "XDG_DATA_HOME": str(self.root / "data"),
            "XDG_DATA_DIRS": str(self.root / "data"),
        }
        return subprocess.run(
            [
                "dbus-run-session", f"--config-file={config}", "--", "dbus-send", "--session", "--print-reply", "--reply-timeout=2000",
                "--dest=org.freedesktop.DBus", "/org/freedesktop/DBus", "org.freedesktop.DBus.StartServiceByName",
                f"string:{SERVICE}", "uint32:0",
            ],
            env=env, text=True, capture_output=True, timeout=60, check=False,
        )

    def test_the_shipped_bus_starts_no_service(self):
        result = self.ask_for_the_service(CONFIG)

        self.assertIn("org.freedesktop.DBus.Error.ServiceUnknown", result.stderr, result.stderr)
        time.sleep(0.5)
        self.assertFalse(self.marker.exists(), "the service was started")

    def test_a_bus_that_lists_the_service_directories_does_start_it(self):
        # The control that makes the test above mean something: the same bus plus one line.
        listed = self.root / "listed.conf"
        listed.write_text(CONFIG.read_text().replace("</busconfig>", "  <standard_session_servicedirs />\n</busconfig>"))

        self.ask_for_the_service(listed)

        deadline = time.monotonic() + 10
        while not self.marker.exists() and time.monotonic() < deadline:
            time.sleep(0.1)
        self.assertTrue(self.marker.exists(), "the control bus did not start the synthetic service")


def code_lines(text):
    """The (number, line) pairs of a script that are not comments or blank."""
    return [(n, line) for n, line in enumerate(text.splitlines(), 1) if line.strip() and not line.lstrip().startswith("#")]


def function_lines(text, name):
    """The numbers of the lines inside the body of the shell function `name` (the header and the closing brace excluded)."""
    numbers, inside = set(), False
    for n, line in enumerate(text.splitlines(), 1):
        if line.startswith(f"{name}() {{"):
            inside = True
        elif inside and line == "}":
            inside = False
        elif inside:
            numbers.add(n)
    return numbers


# What a line may say about the bus tool without starting one: ask whether it is there
# (a `command -v` probe), say so (the words of a message: a segment that starts with the word
# that announces or prints), or keep it in a comment. None of the three is a run, so the probe is
# removed from a segment, a message segment is not searched, and a comment is cut from the line
# before any of it. Everything else is searched, quoted or not: a run in a double- or
# single-quoted word, in an array, behind an `eval`, or after a `;`, `&&`, `||` or `|` of a
# message — all are seen.
PROBE = re.compile(r"command\s+-v\s+dbus-run-session")
MESSAGE = re.compile(r"^\s*(?:then\s+)?(announce|printf|die|echo)\b")


def strip_comment(line):
    """The line without its trailing comment: from the first `#` outside quotes that the shell
    would read as one (at the start of the line, or after whitespace)."""
    quote = None
    index = 0
    while index < len(line):
        char = line[index]
        if quote == '"':
            if char == "\\" and index + 1 < len(line) and line[index + 1] in ('"', "\\"):
                index += 1
            elif char == '"':
                quote = None
        elif quote == "'":
            if char == "'":
                quote = None
        elif char in "'\"":
            quote = char
        elif char == "#" and (index == 0 or line[index - 1] in " \t"):
            return line[:index]
        index += 1
    return line


def segments(line):
    """The commands of the line: what `;`, `&&`, `||` and `|` outside quotes separate."""
    parts, part, quote = [], [], None
    index = 0
    while index < len(line):
        char = line[index]
        if quote == '"':
            part.append(char)
            if char == "\\" and index + 1 < len(line) and line[index + 1] in ('"', "\\"):
                part.append(line[index + 1])
                index += 1
            elif char == '"':
                quote = None
        elif quote == "'":
            part.append(char)
            if char == "'":
                quote = None
        elif char in "'\"":
            quote = char
            part.append(char)
        elif char == ";" or char in "&|" and line[index:index + 2] in ("&&", "||"):
            parts.append("".join(part))
            part = []
            if char in "&|":
                index += 1
        elif char == "|":
            # A bare pipe: the command after it is a command of its own.
            parts.append("".join(part))
            part = []
        else:
            part.append(char)
        index += 1
    parts.append("".join(part))
    return [part.strip() for part in parts if part.strip()]


def names_a_bus(line):
    """Whether the line starts a bus: it names the tool in a command that is no probe, no message
    and no comment."""
    for segment in segments(strip_comment(line)):
        segment = PROBE.sub("", segment)
        if MESSAGE.match(segment):
            continue  # the segment announces or says; it runs nothing
        if "dbus-run-session" in segment:
            return True
    return False


def bus_violations(files):
    """The places in `files` (name to text) where a bus is started outside `private_bus_prefix` of
    scripts/private-bus.sh, or a bus test runs outside `private_bus_step`."""
    found = []
    for name, text in sorted(files.items()):
        allowed = function_lines(text, "private_bus_prefix") if name == "private-bus.sh" else set()
        for number, line in code_lines(text):
            if "dbus-run-session" in line and number not in allowed and names_a_bus(line):
                found.append(f"{name}:{number}: starts a bus of its own: {line.strip()}")
            if "-- --ignored" in line and not line.lstrip().startswith("private_bus_step "):
                found.append(f"{name}:{number}: an ignored (bus) test outside private_bus_step: {line.strip()}")
    return found


GOOD_PREFIX = """\
private_bus_prefix() {
  private_bus=(env dbus-run-session --config-file=x --)
}
"""


class BusGuardTest(unittest.TestCase):
    """The check that every bus the scripts start is the private one, and that it catches each way round it."""

    def test_the_scripts_of_the_repository_start_a_bus_in_one_place_only(self):
        files = {path.name: path.read_text() for path in sorted((ROOT / "scripts").iterdir()) if path.suffix in (".sh", ".py")}
        files["start-inference-brain.sh"] = (ROOT / "start-inference-brain.sh").read_text()

        self.assertEqual(bus_violations(files), [])
        self.assertIn("private_bus_prefix", files["private-bus.sh"])
        self.assertTrue(function_lines(files["private-bus.sh"], "private_bus_prefix"), "the function is found")

    def test_every_way_round_the_private_bus_is_caught(self):
        bypasses = {
            "a bare line": "dbus-run-session -- cargo test --lib x -- --ignored\n",
            "a step with the stock bus": "step dbus-run-session -- cargo test x\n",
            "a step with a variable": "step env X=1 dbus-run-session -- cargo test x\n",
            "a condition": "if dbus-run-session -- true; then :; fi\n",
            "a probe and a run on the same line": "command -v dbus-run-session >/dev/null 2>&1 && dbus-run-session -- cargo test x\n",
            "a message and a run on the same line": "printf x; dbus-run-session -- cargo test x\n",
            "a run double-quoted inside a command": "step bash -c \"dbus-run-session -- cargo test x\"\n",
            "a run single-quoted inside a command": "sh -c 'dbus-run-session -- cargo test x'\n",
            "a quoted program word": "\"dbus-run-session\" -- cargo test x\n",
            "a quoted absolute path": "\"/usr/bin/dbus-run-session\" -- true\n",
            "an array with a quoted word": "cmd=(\"dbus-run-session\" -- cargo test)\n",
            "an eval of a quoted command": "eval \"dbus-run-session -- true\"\n",
            "a run with a trailing comment": "dbus-run-session -- true  # a bus of its own\n",
            "a continued line": "dbus-run-session \\\n  -- cargo test x\n",
            "an absolute path": "/usr/bin/dbus-run-session -- true\n",
            "a third bus test beside the two": "private_bus_step cargo test a -- --ignored\nstep cargo test --lib b -- --ignored\n",
            "an ignored test on the plain run": "cargo test --lib tray_menu_dbus -- --ignored\n",
        }
        for label, line in bypasses.items():
            with self.subTest(label):
                self.assertNotEqual(bus_violations({"check-desktop.sh": line}), [])
                self.assertNotEqual(bus_violations({"other.sh": line}), [])

    def test_only_the_prefix_function_of_the_library_may_name_the_tool(self):
        self.assertEqual(bus_violations({"private-bus.sh": GOOD_PREFIX}), [])
        outside = GOOD_PREFIX + "other() {\n  dbus-run-session -- true\n}\n"
        self.assertEqual(len(bus_violations({"private-bus.sh": outside})), 1)
        # the same function in another script is not the library's
        self.assertNotEqual(bus_violations({"check-desktop.sh": GOOD_PREFIX}), [])

    def test_a_probe_a_message_and_a_comment_are_not_a_bus(self):
        quiet = (
            "# runs under dbus-run-session -- cargo test -- --ignored\n"
            "command -v dbus-run-session >/dev/null 2>&1 || die 'dbus-run-session is needed'\n"
            "announce dbus-run-session --config-file=scripts/dbus-no-activation.conf -- \"$@\"\n"
            "printf '[check] note: skipping, dbus-run-session is not installed\\n' >&2\n"
            "cargo test x  # not under dbus-run-session\n"
            "private_bus_step cargo test --locked --lib tray_menu_dbus -- --ignored\n"
        )

        self.assertEqual(bus_violations({"check-desktop.sh": quiet}), [])


class GateScriptTest(unittest.TestCase):
    def test_the_prefix_names_the_configuration_a_runtime_directory_and_no_display(self):
        library = (ROOT / "scripts" / "private-bus.sh").read_text()
        body = "\n".join(line for n, line in enumerate(library.splitlines(), 1) if n in function_lines(library, "private_bus_prefix"))

        self.assertIn('"--config-file=$ib_bus_config"', body)
        self.assertIn("dbus-no-activation.conf", library)
        self.assertIn('"XDG_RUNTIME_DIR=$runtime"', body)
        for variable in ("DISPLAY", "WAYLAND_DISPLAY", "WAYLAND_SOCKET", "DBUS_SESSION_BUS_ADDRESS"):
            self.assertRegex(body, rf"-u {variable}\b", f"{variable} reaches the bus")
        on_bus = "\n".join(line for n, line in enumerate(library.splitlines(), 1) if n in function_lines(library, "on_private_bus"))
        self.assertIn("mktemp -d", on_bus)
        self.assertIn("rm -rf", on_bus, "the runtime directory is removed again")

    def test_the_gate_and_the_smoke_harness_use_the_library(self):
        self.assertIn(". scripts/private-bus.sh", CHECK_DESKTOP_SH)
        self.assertIn("on_private_bus", CHECK_DESKTOP_SH)
        smoke = (ROOT / "scripts" / "desktop-smoke.sh").read_text()
        self.assertIn(". scripts/private-bus.sh", smoke)
        self.assertRegex(smoke, r'setsid "\$\{private_bus\[@\]\}"', "the app of the smoke run starts on the private bus")

    def test_both_bus_steps_use_the_private_bus_step(self):
        steps = re.findall(r"(?m)^\s*private_bus_step (cargo test .*)$", CHECK_DESKTOP_SH)

        self.assertEqual(len(steps), 2, steps)
        self.assertTrue(any("notify_tests" in step for step in steps))
        self.assertTrue(any("tray_menu_dbus" in step for step in steps))

    def test_the_plain_test_steps_of_the_gate_run_without_the_session_bus(self):
        # The gate's test steps name a bus that is not running; left unset, the variable would
        # fall back to the person's own $XDG_RUNTIME_DIR/bus. That includes the desktop crate's
        # own run and the optional Windows run under wine: they are test steps of the gate, even
        # though they are steps of their own.
        check = (ROOT / "scripts" / "check.sh").read_text()
        check_desktop = (ROOT / "scripts" / "check-desktop.sh").read_text()

        self.assertIn("logged env DBUS_SESSION_BUS_ADDRESS=unix:path=/nonexistent/ib-test-bus TMPDIR=", check)
        self.assertIn(
            "step env DBUS_SESSION_BUS_ADDRESS=unix:path=/nonexistent/ib-test-bus cargo test --locked -p inference-brain-desktop",
            check_desktop,
        )
        self.assertRegex(
            check,
            r"step env DBUS_SESSION_BUS_ADDRESS=unix:path=/nonexistent/ib-test-bus cargo test --locked --target",
            "the Windows run under wine is a test step of the gate",
        )


if __name__ == "__main__":
    unittest.main()
