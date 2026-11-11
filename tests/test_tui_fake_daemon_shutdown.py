"""The fake daemon leaves when it is asked to shut down, as the daemon does.

`scripts/desktop-smoke.sh` and the desktop shell's own gate attach an app to this script. A shell
that asks a daemon to shut down and waits for its exit (the product's Quit, AD-4) waited for ever
on a fake that accepted the request and stayed; the owner's first real run found it.
"""
import os
import signal
import socket
import subprocess
import sys
import tempfile
import time
import unittest

from tests.test_tui_fake_daemon import PATIENCE, SCRIPT, request, serving


@unittest.skipUnless(hasattr(socket, "AF_UNIX"), "this Python build has no Unix socket support")
class ShutdownTests(unittest.TestCase):
    def test_a_shutdown_request_is_answered_and_then_the_daemon_leaves_and_its_socket_goes(self):
        for extra in ((), ("--animate",)):
            with self.subTest(extra=extra), tempfile.TemporaryDirectory() as directory:
                path = os.path.join(directory, "control.sock")
                fixture = "running" if extra else "idle"
                process = subprocess.Popen(
                    [sys.executable, str(SCRIPT), "--socket", path, "--fixture", fixture, *extra],
                    stderr=subprocess.PIPE,
                    text=True,
                )
                try:
                    deadline = time.monotonic() + PATIENCE
                    while not os.path.exists(path):
                        self.assertLess(time.monotonic(), deadline, "the fake daemon did not start")
                        time.sleep(0.02)
                    self.assertEqual(request(path, "/shutdown", "POST"), (200, {"ok": True}))
                    self.assertEqual(process.wait(timeout=PATIENCE), 0, "the daemon leaves by itself")
                    self.assertFalse(os.path.exists(path), "and takes its socket with it")
                    self.assertIn("ACTION /shutdown", process.stderr.read())
                finally:
                    if process.poll() is None:
                        process.send_signal(signal.SIGTERM)
                        process.wait(timeout=5)
                    process.stderr.close()

    def test_any_other_action_leaves_it_serving(self):
        with serving("running") as served:
            self.assertEqual(request(served.path, "/switch", "POST", "{}"), (200, {"ok": True}))
            self.assertEqual(request(served.path, "/status")[0], 200)
            self.assertTrue(os.path.exists(served.path))


if __name__ == "__main__":
    unittest.main()
