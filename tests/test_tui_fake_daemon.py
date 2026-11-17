import importlib.util
import json
import os
import signal
import socket
import subprocess
import sys
import tempfile
import time
import unittest
from contextlib import contextmanager
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SCRIPT = ROOT / "scripts" / "tui_fake_daemon.py"
FIXTURES = ROOT / "tests" / "fixtures" / "tui"
SCENARIOS = ROOT / "desktop" / "ui" / "src" / "api" / "scenarios"
DASHBOARDS = sorted(path.stem for path in FIXTURES.glob("*.json") if path.stem != "telemetry-history")
NOT_FOUND = (404, {"ok": False, "error": "not found"})
# The ceiling of a wait for something that must happen, in seconds: it costs nothing when the
# event comes at once and keeps a loaded host from failing a correct test (`testkit::PATIENCE`).
PATIENCE = 30.0


def fixture(name):
    return json.loads((FIXTURES / f"{name}.json").read_text(encoding="utf-8"))


def script_module():
    spec = importlib.util.spec_from_file_location("tui_fake_daemon", SCRIPT)
    assert spec and spec.loader
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


class Served:
    def __init__(self, path):
        self.path = path
        self.stderr = ""


@contextmanager
def serving(name, *extra):
    """The script on a temporary socket; `stderr` is filled in once it has been stopped."""
    with tempfile.TemporaryDirectory() as directory:
        served = Served(os.path.join(directory, "control.sock"))
        process = subprocess.Popen(
            [sys.executable, str(SCRIPT), "--socket", served.path, "--fixture", name, *extra],
            stderr=subprocess.PIPE,
            text=True,
        )
        assert process.stderr
        try:
            deadline = time.monotonic() + PATIENCE
            while not os.path.exists(served.path):
                if process.poll() is not None:
                    error = process.stderr.read()
                    if "this Python build has no Unix socket support" in error:
                        raise unittest.SkipTest("this Python build has no Unix socket support")
                    raise RuntimeError(f"the fake daemon exited with {process.returncode}: {error}")
                if time.monotonic() > deadline:
                    raise TimeoutError("the fake daemon did not start")
                time.sleep(0.02)
            yield served
        finally:
            if process.poll() is None:
                process.send_signal(signal.SIGTERM)
                process.wait(timeout=5)
            served.stderr = process.stderr.read()
            process.stderr.close()


def exchange(path, raw):
    """Send `raw` bytes and read the whole answer as (status, headers, body)."""
    with socket.socket(socket.AF_UNIX) as connection:
        connection.settimeout(5)
        connection.connect(path)
        connection.sendall(raw)
        connection.shutdown(socket.SHUT_WR)
        reply = b""
        while chunk := connection.recv(65536):
            reply += chunk
    head, _, payload = reply.partition(b"\r\n\r\n")
    lines = head.decode().split("\r\n")
    headers = {k.lower(): v.strip() for k, _, v in (line.partition(":") for line in lines[1:])}
    assert int(headers["content-length"]) == len(payload)
    assert headers["connection"] == "close"
    assert "transfer-encoding" not in headers
    return int(lines[0].split()[1]), json.loads(payload)


def request(path, target, method="GET", body=""):
    """One HTTP/1.1 exchange, framed as the TUI's client does it."""
    return exchange(path, f"{method} {target} HTTP/1.1\r\nContent-Length: {len(body)}\r\n\r\n{body}".encode())


def dashboard_when(path, what, reached):
    """`/dashboard` once `reached(dashboard)` holds: a test waits for the animation to be where it
    asserts it is, instead of guessing how long that takes or how many ticks it has run.
    """
    deadline = time.monotonic() + PATIENCE
    while True:
        _, dashboard = request(path, "/dashboard")
        if reached(dashboard):
            return dashboard
        if time.monotonic() > deadline:
            raise TimeoutError(f"the animation did not reach: {what}")
        time.sleep(0.02)


def dashboard_after(path, start_revision, ticks):
    """`/dashboard` once the animation has run `ticks` of its one-second ticks past `start_revision`.

    The dashboard's `revision` counts the ticks. The caller scales what it expects by the ticks
    that really ran (`revision - start_revision`): a slow host may run more than asked.
    """
    return dashboard_when(
        path,
        f"{ticks} ticks past revision {start_revision}",
        lambda dashboard: dashboard["revision"] - start_revision >= ticks,
    )


def without_moments(value):
    if isinstance(value, dict):
        return {
            key: without_moments(item)
            for key, item in value.items()
            if not (key.endswith("_ms") and isinstance(item, int) and item > 10**12)
        }
    if isinstance(value, list):
        return [without_moments(item) for item in value]
    return value


class FakeDaemonTest(unittest.TestCase):
    def test_serves_every_fixture_with_its_moment_moved_to_now(self):
        for name in DASHBOARDS:
            with self.subTest(name), serving(name) as served:
                status, body = request(served.path, "/dashboard")
                self.assertEqual(status, 200)
                self.assertEqual(without_moments(body), without_moments(fixture(name)))
                self.assertLess(abs(body["sampled_at_ms"] - time.time() * 1000), 2000)

    def test_serves_the_hour_of_history_ending_now(self):
        with serving("running-ninfer") as served:
            status, history = request(served.path, "/telemetry/history")
        self.assertEqual(status, 200)
        self.assertEqual(len(history["samples"]), 720)
        self.assertLess(abs(history["samples"][-1]["t_ms"] - time.time() * 1000), 2000)

    def test_gateway_hibernation_and_host_reads(self):
        running = fixture("running")
        with serving("running") as served:
            gateway = request(served.path, "/gateway")
            hibernation = request(served.path, "/hibernation")
            host = request(served.path, "/host")
            # The day of the public port (T-09L): the Roles screen's figures, named by the
            # scenario's own roles, with the moment of the last switch moved to now.
            usage = request(served.path, "/gateway/usage")
        self.assertEqual(gateway, (200, {"listening": True, "address": "127.0.0.1", "port": 8081,
                                         "auth": "token", "lan_exposed": False}))
        self.assertEqual(hibernation[0], 200)
        self.assertEqual(without_moments(hibernation[1]), without_moments(running["status"]["hibernation"]))
        self.assertEqual(host, (200, running["host"]))
        code, body = usage
        self.assertEqual(code, 200)
        roles = sorted((running["models"]["roles"] or {}).keys())
        self.assertEqual(sorted(body["requests"]), roles)
        self.assertEqual(body["requests_total"], body["requests"])
        self.assertEqual(body["switches"]["refused"], 1)
        self.assertGreater(body["switches"]["today"], 0)
        last = body["switches"]["last"]
        table = running["models"]["roles"]
        # The pair is two model keys, as the daemon states it; the role is the one that asked.
        self.assertEqual([last["from"], last["to"], last["role"]],
                         [table[roles[1]]["model"], table[roles[0]]["model"], roles[0]])
        self.assertNotIn(last["from"], roles)
        # The switch is two hours old in the fixture, and its moment moved with the rest.
        self.assertLess(abs(last["at_ms"] + 2 * 3_600_000 - time.time() * 1000), 2000)
        with serving("old-daemon") as served:
            for route in ("/gateway", "/hibernation", "/host", "/gateway/usage"):
                self.assertEqual(request(served.path, route), NOT_FOUND, route)

    def test_serves_a_desktop_scenario_file_with_its_own_gateway_and_history(self):
        scenario = json.loads((SCENARIOS / "ready.json").read_text(encoding="utf-8"))
        with serving("ready", "--dir", str(SCENARIOS)) as served:
            _, dashboard = request(served.path, "/dashboard")
            _, history = request(served.path, "/telemetry/history")
            _, gateway = request(served.path, "/gateway")
            _, models = request(served.path, "/models")
        self.assertEqual(without_moments(dashboard), without_moments(scenario["dashboard"]))
        self.assertEqual(len(history["samples"]), len(scenario["telemetry_history"]["samples"]))
        self.assertLess(abs(history["samples"][-1]["t_ms"] - time.time() * 1000), 2000)
        self.assertEqual(gateway, scenario["gateway"])
        self.assertEqual(len(models["models"]), 9)

    def test_a_scenario_without_a_daemon_is_not_served(self):
        with self.assertRaises(RuntimeError) as raised:
            with serving("daemon-gone", "--dir", str(SCENARIOS)):
                self.fail("there is no daemon to serve")
        self.assertIn("does not answer", str(raised.exception))

    def test_every_scenario_with_a_daemon_is_served(self):
        for path in sorted(SCENARIOS.glob("*.json")):
            if path.stem == "daemon-gone":
                continue
            with self.subTest(path.stem), serving(path.stem, "--dir", str(SCENARIOS)) as served:
                self.assertEqual(request(served.path, "/status")[0], 200)
                self.assertEqual(request(served.path, "/gateway")[0], 200)

    def test_models_rev_swaps_an_unchanged_list_for_a_marker(self):
        revision = fixture("running")["models_revision"]
        with serving("running") as served:
            _, full = request(served.path, "/dashboard")
            _, held = request(served.path, f"/dashboard?models_rev={revision}")
            _, stale = request(served.path, f"/dashboard?models_rev={revision + 1}")
            _, garbled = request(served.path, "/dashboard?models_rev=abc")
            _, later = request(served.path, f"/dashboard?x=1&models_rev={revision}&y=2")
        self.assertEqual(held["models"], {"unchanged": True})
        self.assertEqual(later["models"], {"unchanged": True})
        self.assertEqual(without_moments(stale["models"]), without_moments(full["models"]))
        self.assertEqual(without_moments(garbled["models"]), without_moments(full["models"]))
        self.assertEqual(held["models_revision"], revision)
        self.assertLess(len(json.dumps(held)), 16 * 1024)

    def test_old_daemon_has_no_revision_no_history_and_404s_a_query(self):
        with serving("old-daemon") as served:
            status, body = request(served.path, "/dashboard")
            queried = request(served.path, "/dashboard?models_rev=1")
            bare_query = request(served.path, "/dashboard?")
            history = request(served.path, "/telemetry/history")
        self.assertEqual(status, 200)
        self.assertNotIn("models_revision", body)
        self.assertEqual([queried, bare_query, history], [NOT_FOUND] * 3)

    def test_components_slots_and_canned_bodies(self):
        with serving("running") as served:
            _, status = request(served.path, "/status")
            _, models = request(served.path, "/models")
            slots_status, slots = request(served.path, "/slots")
            _, logs = request(served.path, "/logs")
            _, requests = request(served.path, "/requests")
            unknown = request(served.path, "/nope")
            stats = request(served.path, "/stats")
        running = fixture("running")
        self.assertEqual(without_moments(status), without_moments(running["status"]))
        self.assertEqual(models["default_model"], running["models"]["default_model"])
        self.assertEqual((slots_status, slots), (200, running["runtime"]["slots"]))
        self.assertEqual(len(logs["streams"]), 4)
        self.assertEqual(len(requests["requests"]), 5)
        self.assertEqual([unknown, stats], [NOT_FOUND] * 2)
        with serving("idle") as served:
            self.assertEqual(request(served.path, "/slots")[0], 503)
        with serving("loading") as served:
            self.assertEqual(request(served.path, "/slots")[0], 502)
        with serving("running-ninfer") as served:
            self.assertEqual(request(served.path, "/slots"), (200, []))

    def test_a_daemon_that_dies_at_start_is_reported_at_once_with_its_own_words(self):
        # Without a check of the process the wait for the socket would run out its whole PATIENCE
        # and fail with a TimeoutError that says nothing.
        with self.assertRaises(RuntimeError) as raised:
            with serving("no-such-fixture"):
                self.fail("the daemon is not serving")
        self.assertIn("no fixture 'no-such-fixture'", str(raised.exception))

    def test_an_action_is_acknowledged_and_printed(self):
        with serving("running") as served:
            reply = request(served.path, "/switch", "POST", '{"model":"example-27b-mtp"}')
        self.assertEqual(reply, (200, {"ok": True}))
        self.assertIn('ACTION /switch {"model":"example-27b-mtp"}', served.stderr)

    def test_bad_framing_is_a_400(self):
        head = "POST /switch HTTP/1.1\r\n"
        with serving("running") as served:
            for raw in [
                head + "Content-Length: -5\r\n\r\nabcde",
                head + "Content-Length: abc\r\n\r\n",
                head + "Content-Length: +5\r\n\r\nabcde",
                head + "Content-Length: 1 2\r\n\r\nx",
                head + "Content-Length: 1\r\nContent-Length: 1\r\n\r\nx",
                head + "Transfer-Encoding: chunked\r\n\r\n",
                head + "Content-Length: 1\r\n\r\nxyz",
                head + "not a header\r\n\r\n",
                "GET\r\n\r\n",
            ]:
                with self.subTest(raw):
                    status, body = exchange(served.path, raw.encode())
                    self.assertEqual(status, 400)
                    self.assertFalse(body["ok"])
            # a request without a Content-Length is still fine, as the CLI sends it
            self.assertEqual(exchange(served.path, b"GET /status HTTP/1.1\r\n\r\n")[0], 200)
        self.assertNotIn("ACTION", served.stderr)

    def test_animate_moves_the_llama_fixture_by_its_slot(self):
        with serving("running", "--animate") as served:
            _, before = request(served.path, "/dashboard")
            after = dashboard_after(served.path, before["revision"], 2)
        ticks = after["revision"] - before["revision"]

        def decoded(dashboard):
            return dashboard["runtime"]["slots"][0]["next_token"][0]["n_decoded"]

        # Every quarter second moves the counter by 70-75 tokens; a tick is four of them.
        self.assertGreater(decoded(after) - decoded(before), 100 * ticks)
        self.assertGreaterEqual(ticks, 2)
        self.assertIsNone(after["telemetry"]["current"]["decode_tps"], "llama.cpp keeps no live rate")
        self.assertTrue(470 <= after["gpu"]["power_draw_w"] <= 480)

    def test_animate_moves_the_ninfer_fixture_by_its_live_rate(self):
        start = fixture("running-ninfer")
        fixture_rate = start["telemetry"]["current"]["decode_tps"]
        fixture_power = start["gpu"]["power_draw_w"]

        def moved(dashboard):
            return (
                dashboard["telemetry"]["current"]["decode_tps"] != fixture_rate
                and dashboard["gpu"]["power_draw_w"] != fixture_power
            )

        with serving("running-ninfer", "--animate") as served:
            after = dashboard_when(served.path, "the live rate and the power left the fixture's", moved)
        self.assertEqual(after["runtime"]["slots"], [])
        # The mean of the last second's half-second readings, each 255-330 tok/s. Which value it is
        # is a draw (any of them, 291.4 as well), so it is never compared with a literal.
        self.assertTrue(255 <= after["telemetry"]["current"]["decode_tps"] <= 330)
        self.assertTrue(470 <= after["gpu"]["power_draw_w"] <= 480)

    def test_animate_keeps_the_energy_since_load_and_the_cpu_package_counting(self):
        start = fixture("running")
        with serving("running", "--animate") as served:
            after = dashboard_after(served.path, start["revision"], 2)
        telemetry, before = after["telemetry"], start["telemetry"]
        ticks = after["revision"] - start["revision"]
        # A watt-second per watt and second, one second per tick: the board at 470-480 W, the
        # package at 55-70 W.
        gpu_j = telemetry["energy_since_load_j"] - before["energy_since_load_j"]
        cpu_j = telemetry["cpu_energy_since_load_j"] - before["cpu_energy_since_load_j"]
        self.assertTrue(465 * ticks < gpu_j < 485 * ticks, (ticks, gpu_j))
        self.assertTrue(54 * ticks < cpu_j < 71 * ticks, (ticks, cpu_j))
        self.assertTrue(55 <= after["host"]["cpu_power_w"] <= 70)
        self.assertEqual(after["host"]["cpu_source"], "hwmon")
        # The model is working throughout, so what it used while requests ran keeps up.
        for active, whole in (
            ("active_energy_since_load_j", "energy_since_load_j"),
            ("cpu_active_energy_since_load_j", "cpu_energy_since_load_j"),
        ):
            self.assertAlmostEqual(
                telemetry[active] - before[active], telemetry[whole] - before[whole], delta=0.2)
        self.assertEqual(
            telemetry["active_seconds_since_load"] - before["active_seconds_since_load"], ticks)

    def test_animate_does_not_invent_a_cpu_source(self):
        module = script_module()
        dashboard = fixture("running")
        del dashboard["host"]
        del dashboard["telemetry"]["cpu_energy_since_load_j"]
        del dashboard["telemetry"]["cpu_active_energy_since_load_j"]
        fake = module.Fake(dashboard, None, old=False)
        fake.tick()
        self.assertNotIn("host", fake.dashboard)
        self.assertNotIn("cpu_energy_since_load_j", fake.dashboard["telemetry"])
        self.assertNotIn("cpu_active_energy_since_load_j", fake.dashboard["telemetry"])

    @staticmethod
    def second(fake):
        """One second of the animation as its loop runs it: four quarter-second live ticks
        (the speed and, on llama.cpp, the slot and the token counters), then the second's tick."""
        for _ in range(4):
            fake.live_tick()
        fake.tick()

    def test_animate_finishes_a_request_every_ten_ticks(self):
        module = script_module()
        for name, exact in (("running", False), ("running-ninfer", True)):
            with self.subTest(name):
                fake = module.Fake(fixture(name), None, old=False)
                before = fake.dashboard["telemetry"]
                totals = dict(before["totals"])
                head = before["recent_requests"][0]
                for _ in range(9):
                    self.second(fake)
                self.assertEqual(fake.dashboard["telemetry"]["recent_requests"][0], head)
                self.second(fake)
                ring = fake.dashboard["telemetry"]["recent_requests"]
                self.assertEqual(len(ring), 32)
                self.assertNotEqual(ring[0], head)
                self.assertEqual(ring[1], head)
                self.assertEqual(ring[0]["approximate"], not exact)
                self.assertGreaterEqual(
                    ring[0]["duration_ms"], ring[0]["ttft_ms"] + ring[0]["output_tokens"] / ring[0]["decode_tps"] * 1000
                )
                # NInfer counts a request when it is done, llama.cpp counts as it goes
                new = fake.dashboard["telemetry"]["totals"]
                self.assertGreater(new["generated_tokens"], totals["generated_tokens"])
                if exact:
                    self.assertEqual(new["generated_tokens"] - totals["generated_tokens"], ring[0]["output_tokens"])
                    self.assertEqual(new["decode_work_tokens"] - totals["decode_work_tokens"], ring[0]["output_tokens"] - 1)

    def test_animate_wraps_the_slot_at_the_requests_budget(self):
        fake = script_module().Fake(fixture("running"), None, old=False)
        slot = fake.dashboard["runtime"]["slots"][0]
        initial_task = slot["id_task"]
        budget = slot["params"]["max_tokens"]
        for _ in range(30):
            self.second(fake)
        self.assertEqual(slot["id_task"], initial_task + 1)
        self.assertEqual(slot["next_token"][0]["n_decoded"] + slot["next_token"][0]["n_remain"], budget)

    def test_animate_only_applies_to_the_running_fixtures(self):
        with tempfile.TemporaryDirectory() as directory:
            for name in ("idle", "old-daemon"):
                with self.subTest(name):
                    result = subprocess.run(
                        [sys.executable, str(SCRIPT), "--socket", os.path.join(directory, "s"),
                         "--fixture", name, "--animate"],
                        capture_output=True,
                        text=True,
                        check=False,
                    )
                    self.assertNotEqual(result.returncode, 0)
                    self.assertIn("`running` and `running-ninfer`", result.stderr)


if __name__ == "__main__":
    unittest.main()
