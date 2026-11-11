#!/usr/bin/env python3
"""Serve one TUI dashboard fixture on a unix socket, the way the daemon does.

    scripts/tui_fake_daemon.py --socket /tmp/tfd.sock --fixture running [--animate] [--dir DIR]
    INFERENCE_BRAIN_SOCKET=/tmp/tfd.sock ib tui

The fixtures live in tests/fixtures/tui/. `--dir desktop/ui/src/api/scenarios` serves one of the
desktop app's scenario files instead (the files of scripts/generate-desktop-scenarios.py): the
file's `dashboard`, `telemetry_history` and `gateway` are what this serves, and a scenario that
describes a daemon that does not answer (`daemon-gone`) is refused, since there is nothing to serve.
It answers HTTP/1.1 with a Content-Length and `Connection: close`, frames requests as the daemon
does (a bad, duplicate or negative Content-Length and a Transfer-Encoding are a 400), and serves
these read routes, every other GET being a 404:

    GET  /dashboard          the fixture; `?models_rev=N` swaps the model list for
                             {"unchanged": true} when N is the fixture's `models_revision`
    GET  /telemetry/history  telemetry-history.json from the fixture directory, or the scenario's
    GET  /gateway            the scenario's `gateway`, else a listening 127.0.0.1:8081 with a token
    GET  /hibernation        the `hibernation` of the fixture's status
    GET  /host               the fixture's `host`, `{}` without one
    GET  /status /models /runtime /events /gpu /telemetry /context-probe /slots
                             the fixture's components (what a TUI without /dashboard reads)
    GET  /logs /requests     small canned bodies
    POST anything            {"ok":true}, and `ACTION <path> <body>` on stderr
    POST /shutdown           the same, and then the process ends and its socket goes, as the
                             daemon does: a client that waits for the daemon to exit sees it go

`old-daemon` behaves like a daemon from before those routes and fields: any query string is a
404, and so are /telemetry/history, /gateway, /hibernation and /host. Every timestamp in an answer is
moved so that the fixture's `sampled_at_ms` is the moment of the request, which keeps "last used" and
"since" honest.

--animate applies to `running` and `running-ninfer`. Once a second it moves power 470-480 W
(with the energy since load, and the CPU package's 55-70 W and energy) and adds a finished
request every 10 s. Four times a second, as the daemon republishes, it moves the live speed:
on `running` (llama.cpp) the slot decodes about 70 tokens more each quarter second and wraps at
the request's budget; on `running-ninfer` the scheduler's live decode rate is the average of the
last two half-second readings, each a draw from 255-330 t/s (a speculative decoder commits
several tokens at once), so the number the TUI shows has real steps to ease between. The
counters take a request in when it ends.
"""
import argparse
import copy
import json
import math
import os
import random
import re
import signal
import socket
import socketserver
import stat
import sys
import threading
import time
from pathlib import Path

REASONS = {200: "OK", 400: "Bad Request", 404: "Not Found", 502: "Bad Gateway", 503: "Service Unavailable"}
COMPONENTS = {
    "/status": "status",
    "/models": "models",
    "/runtime": "runtime",
    "/events": "events",
    "/gpu": "gpu",
    "/telemetry": "telemetry",
    "/context-probe": "context_probe",
}
MAX_HEAD_BYTES = 64 * 1024
MAX_BODY_BYTES = 1 << 20
RECENT_CAP = 32
ANIMATED = ("running", "running-ninfer")
NOT_FOUND = (404, {"ok": False, "error": "not found"})
DEFAULT_GATEWAY = {"listening": True, "address": "127.0.0.1", "port": 8081, "auth": "token", "lan_exposed": False}


def now_ms():
    return int(time.time() * 1000)


def shifted(value, offset):
    """`value` with every epoch-millisecond field (`*_ms` above 10^12) moved by `offset`."""
    if isinstance(value, dict):
        return {
            key: item + offset
            if key.endswith("_ms") and isinstance(item, int) and not isinstance(item, bool) and item > 10**12
            else shifted(item, offset)
            for key, item in value.items()
        }
    if isinstance(value, list):
        return [shifted(item, offset) for item in value]
    return value


def models_rev(query):
    """The daemon's reading of `models_rev`: the first pair whose value is a u64."""
    for pair in query.split("&"):
        key, _, held = pair.partition("=")
        if key == "models_rev" and re.fullmatch(r"\+?[0-9]+", held) and int(held) < 2**64:
            return int(held)
    return None


class Fake:
    def __init__(self, dashboard, history, old, gateway=None):
        self.dashboard = dashboard
        self.history = history
        self.old = old
        self.gateway = gateway or DEFAULT_GATEWAY
        self.lock = threading.Lock()
        self.ticks = 0
        self.quarters = 0
        self.readings = []

    def offset(self):
        return now_ms() - self.dashboard["sampled_at_ms"]

    def logs(self, base):
        status = self.dashboard["status"]
        lines = []
        if status.get("model"):
            for n, text in enumerate(
                [
                    "srv  update_slots: all slots are idle",
                    "slot launch_slot_: id  0 | task 1842 | processing task",
                    "slot update_slots: id  0 | task 1842 | prompt processing done, n_tokens = 80942",
                ]
            ):
                lines.append(
                    {"timestamp_ms": base - 30_000 + n * 10_000, "role": "model", "stream": "stderr",
                     "model": status["model"], "pid": status["pid"], "text": text}
                )
        streams = [{"role": role, "stream": stream, "lines": lines if (role, stream) == ("model", "stderr") else []}
                   for role in ("model", "approval") for stream in ("stderr", "stdout")]
        return {"streams": streams, "persistence": {"status": "ok", "error": None, "failed_writes": 0},
                "truncated": False, "dropped_lines": 0}

    def requests(self, base):
        rows = [("GET", "/status", 200, 0), ("GET", "/gpu", 200, 0), ("GET", "/dashboard", 200, 1),
                ("POST", "/switch", 200, 1840), ("GET", "/dashboard", 200, 1)]
        return {"requests": [
            {"id": 100 + n, "timestamp_ms": base - 5_000 + n * 1_000, "method": method, "path": path,
             "status": status, "duration_ms": duration}
            for n, (method, path, status, duration) in enumerate(rows)]}

    def usage(self, dashboard, base):
        """The day the public port counted, in the shape of `GET /gateway/usage` (T-09L): the
        scenario's own role names, counts invented for a working day, and one switch between the
        models of two of them (the catalog **keys**, as the daemon states a pair; the role that
        asked for it is `role`). The names are the scenario's, so the Roles screen finds its own
        roles here."""
        roles = (dashboard.get("models") or {}).get("roles") or {}
        names = sorted(roles)
        counts = {name: 60 + 40 * index for index, name in enumerate(names)}
        last = None
        if len(names) >= 2:
            last = {
                "at_ms": base - 2 * 3_600_000,
                "from": roles[names[1]].get("model"),
                "from_mode": roles[names[1]].get("mode"),
                "to": roles[names[0]].get("model"),
                "to_mode": roles[names[0]].get("mode"),
                "role": names[0],
            }
        return {
            "requests": counts,
            "requests_total": counts,
            "switches": {
                "today": 3 if last else 0,
                "since_start": 17 if last else 0,
                "last": last,
                "refused": 1,
                "refused_since_start": 4,
            },
        }

    def get(self, target):
        path, _, query = target.partition("?")
        if self.old and "?" in target:
            return NOT_FOUND
        with self.lock:
            dashboard = copy.deepcopy(self.dashboard)
            offset = self.offset()
        base = dashboard["sampled_at_ms"]
        if path == "/dashboard":
            held = models_rev(query)
            if held is not None and held == dashboard.get("models_revision"):
                dashboard["models"] = {"unchanged": True}
            return 200, shifted(dashboard, offset)
        if path in COMPONENTS:
            return 200, shifted(dashboard[COMPONENTS[path]], offset)
        if path == "/slots":
            if dashboard["status"]["port"] is None:
                return 503, {"ok": False, "error": "model is not running"}
            error = dashboard["runtime"]["slots_error"]
            if error:
                return 502, {"ok": False, "error": "slots proxy: " + error}
            return 200, dashboard["runtime"]["slots"]
        if path == "/telemetry/history":
            if self.old or self.history is None:
                return NOT_FOUND
            return 200, shifted(self.history, offset)
        if path == "/gateway/usage":
            # The day of the public port (T-09L): the Roles screen's "Today" column. A daemon
            # marked `old` has no such read, which is what the page shows as a dash.
            if self.old:
                return NOT_FOUND
            return 200, shifted(self.usage(dashboard, base), offset)
        if path in ("/gateway", "/hibernation", "/host"):
            return self.aside(path, dashboard, offset)
        if path == "/logs":
            return 200, shifted(self.logs(base), offset)
        if path == "/requests":
            return 200, shifted(self.requests(base), offset)
        return NOT_FOUND

    def aside(self, path, dashboard, offset):
        """The reads of the control API that the dashboard does not carry as a component of its own."""
        if self.old:
            return NOT_FOUND
        if path == "/gateway":
            return 200, self.gateway
        if path == "/hibernation":
            return 200, shifted(dashboard["status"]["hibernation"], offset)
        return 200, shifted(dashboard.get("host") or {}, offset)

    def live_tick(self):
        """A quarter second of a running fixture: the speed, which the daemon republishes this often."""
        with self.lock:
            self.quarters += 1
            d = self.dashboard
            telemetry = d["telemetry"]
            slots = d["runtime"]["slots"]
            if slots:
                # llama.cpp keeps no live rate: the slot's counter moves and the metrics count as it goes.
                tokens = round(random.uniform(280, 300) / 4)
                slot = slots[0]
                state = slot["next_token"][0]
                budget = slot["params"]["max_tokens"]
                state["n_decoded"] += tokens
                if state["n_decoded"] >= budget:
                    state["n_decoded"] -= budget
                    slot["id_task"] += 1
                state["n_remain"] = budget - state["n_decoded"]
                totals = telemetry["totals"]
                totals["generated_tokens"] += tokens
                totals["decode_work_tokens"] += tokens
                totals["decode_seconds"] = round(totals["decode_seconds"] + 0.25, 3)
                telemetry["averages"]["decode_tps"] = totals["decode_work_tokens"] / totals["decode_seconds"]
            elif self.quarters % 2 == 0:
                # NInfer: the scheduler's rate is live, the last second of half-second readings.
                self.readings = (self.readings + [random.uniform(255, 330)])[-2:]
                telemetry["current"]["decode_tps"] = round(sum(self.readings) / len(self.readings), 1)

    def tick(self):
        """One second of a running fixture."""
        with self.lock:
            self.ticks += 1
            d = self.dashboard
            speed = random.uniform(280, 300)
            telemetry = d["telemetry"]
            telemetry["uptime_ms"] += 1000
            power = round(random.uniform(470, 480), 1)
            gpu = d["gpu"]
            gpu["power_draw_w"] = power
            gpu["gpu_utilization_pct"] = random.randint(95, 99)
            gpu["throttle"] = ["power_cap"] if power >= 478 else []
            gpu["energy_mj"] += round(power * 1000)
            telemetry["energy_since_load_j"] = round(telemetry["energy_since_load_j"] + power, 1)
            # The animated model is working every second, so what it used while requests ran grows
            # as fast as what it used in all.
            telemetry["active_energy_since_load_j"] = round(telemetry["active_energy_since_load_j"] + power, 1)
            telemetry["active_seconds_since_load"] = round(telemetry["active_seconds_since_load"] + 1, 3)
            host = d.get("host")
            if host and "cpu_power_w" in host:
                host["cpu_power_w"] = round(random.uniform(55, 70), 1)
                telemetry["cpu_energy_since_load_j"] = round(
                    telemetry["cpu_energy_since_load_j"] + host["cpu_power_w"], 1)
                if "cpu_active_energy_since_load_j" in telemetry:
                    telemetry["cpu_active_energy_since_load_j"] = round(
                        telemetry["cpu_active_energy_since_load_j"] + host["cpu_power_w"], 1)
            d["sampled_at_ms"] += 1000
            d["revision"] += 1
            if self.ticks % 10 == 0:
                self.finish_request(round(speed, 1))

    def finish_request(self, speed):
        """A request ends: it heads `recent_requests`, and on NInfer it enters the counters."""
        d = self.dashboard
        telemetry = d["telemetry"]
        recent = telemetry["recent_requests"]
        slots = d["runtime"]["slots"]
        if slots:
            slot = slots[0]
            prompt, cached = slot["n_prompt_tokens"], slot["n_prompt_tokens_cache"]
            out, ttft = slot["next_token"][0]["n_decoded"], random.randint(900, 6000)
        else:
            prompt = recent[0]["prompt_tokens"] + random.randint(150, 2500)
            cached = recent[0]["prompt_tokens"]
            out, ttft = random.randint(300, 1500), random.randint(300, 2500)
            self.count_done(telemetry, prompt, cached, out, ttft, speed)
        duration = math.ceil(ttft + out / speed * 1000) + random.randint(0, 300)
        recent.insert(0, {"ended_ms": d["sampled_at_ms"], "prompt_tokens": prompt, "cached_tokens": cached,
                          "output_tokens": out, "ttft_ms": ttft, "decode_tps": speed, "duration_ms": duration,
                          "approximate": bool(slots)})
        del recent[RECENT_CAP:]

    @staticmethod
    def count_done(telemetry, prompt, cached, out, ttft, speed):
        totals = telemetry["totals"]
        totals["evaluated_prompt_tokens"] += prompt - cached
        totals["cached_prompt_tokens"] += cached
        totals["generated_tokens"] += out
        totals["decode_work_tokens"] += out - 1
        totals["prompt_seconds"] = round(totals["prompt_seconds"] + ttft / 1000, 3)
        totals["decode_seconds"] = round(totals["decode_seconds"] + (out - 1) / speed, 3)
        totals["context_peak_tokens"] = max(totals["context_peak_tokens"], prompt + out)
        totals["drafted_tokens"] += round(out * 1.31)
        totals["accepted_draft_tokens"] += round(out * 1.31 * 0.64)
        averages = telemetry["averages"]
        averages["prompt_tps"] = totals["evaluated_prompt_tokens"] / totals["prompt_seconds"]
        averages["decode_tps"] = totals["decode_work_tokens"] / totals["decode_seconds"]
        averages["cache_reuse_ratio"] = totals["cached_prompt_tokens"] / (
            totals["cached_prompt_tokens"] + totals["evaluated_prompt_tokens"])
        averages["mtp_acceptance_ratio"] = totals["accepted_draft_tokens"] / totals["drafted_tokens"]


class BadRequest(Exception):
    pass


def parse_head(head):
    """(method, target, Content-Length) from a request head, framed as the daemon frames it."""
    lines = head.decode("utf-8").split("\r\n")
    parts = lines[0].split(" ")
    if len(parts) != 3:
        raise BadRequest("malformed request line")
    length = None
    for line in lines[1:]:
        name, colon, value = line.partition(":")
        if not colon:
            raise BadRequest("malformed request header")
        name = name.lower()
        if name == "transfer-encoding":
            raise BadRequest("request Transfer-Encoding unsupported")
        if name == "content-length":
            value = value.strip()
            if not re.fullmatch(r"[0-9]+", value):
                raise BadRequest("invalid request Content-Length")
            if length is not None:
                raise BadRequest("duplicate request Content-Length")
            length = int(value)
    length = length or 0
    if length > MAX_BODY_BYTES:
        raise BadRequest("request body too large")
    return parts[0], parts[1], length


class Handler(socketserver.StreamRequestHandler):
    def setup(self):
        super().setup()
        self.request.settimeout(5)

    def read_request(self):
        data = b""
        while b"\r\n\r\n" not in data:
            if len(data) > MAX_HEAD_BYTES:
                raise BadRequest("request headers too large")
            chunk = self.request.recv(8192)
            if not chunk:
                raise BadRequest("incomplete request")
            data += chunk
        head, _, body = data.partition(b"\r\n\r\n")
        method, target, length = parse_head(head)
        while len(body) < length:
            chunk = self.request.recv(8192)
            if not chunk:
                raise BadRequest("incomplete request")
            body += chunk
        if len(body) > length:
            raise BadRequest("request exceeds declared Content-Length")
        return method, target, body.decode("utf-8", "replace")

    def handle(self):
        server = self.server
        assert isinstance(server, Server)
        shutdown = False
        try:
            method, target, text = self.read_request()
        except BadRequest as error:
            status, body = 400, {"ok": False, "error": str(error)}
        except (OSError, ValueError):
            status, body = 400, {"ok": False, "error": "bad request"}
        else:
            if method == "POST":
                print(f"ACTION {target.partition('?')[0]} {text}", file=sys.stderr, flush=True)
                status, body = 200, {"ok": True}
                shutdown = target.partition("?")[0] == "/shutdown"
            elif method == "GET":
                status, body = server.fake.get(target)
            else:
                status, body = NOT_FOUND
        payload = json.dumps(body, separators=(",", ":"), ensure_ascii=False).encode()
        head = (f"HTTP/1.1 {status} {REASONS.get(status, 'Error')}\r\nContent-Type: application/json\r\n"
                f"Content-Length: {len(payload)}\r\nConnection: close\r\n\r\n").encode()
        try:
            self.request.sendall(head + payload)
        except OSError:
            pass
        if shutdown:
            # after the answer: the client that asked has it before the socket goes away
            server.shutdown_asked.set()


class Server(socketserver.ThreadingMixIn, getattr(socketserver, "UnixStreamServer", socketserver.TCPServer)):
    daemon_threads = True
    fake: "Fake"

    def __init__(self, path, fake):
        self.fake = fake
        # set once a `POST /shutdown` has been answered: the main thread then leaves
        self.shutdown_asked = threading.Event()
        super().__init__(path, Handler)


def claim(path):
    """Free `path` if a dead socket sits on it; never take one that something is listening on."""
    try:
        mode = os.lstat(path).st_mode
    except FileNotFoundError:
        return
    if not stat.S_ISSOCK(mode):
        sys.exit(f"{path} exists and is not a socket")
    probe = socket.socket(socket.AF_UNIX)
    try:
        probe.connect(path)
    except OSError:
        os.unlink(path)
        return
    finally:
        probe.close()
    sys.exit(f"{path} is in use by a running server; pick another --socket")


def load(directory, name):
    path = directory / f"{name}.json"
    if not path.is_file():
        known = ", ".join(sorted(p.stem for p in directory.glob("*.json") if p.stem != "telemetry-history"))
        sys.exit(f"no fixture {name!r} in {directory}; have: {known}")
    return json.loads(path.read_text(encoding="utf-8"))


def parts(document, name):
    """(dashboard, history, gateway) of a loaded file: a desktop scenario wraps them, a TUI fixture is the dashboard."""
    if "scenario" not in document:
        return document, None, None
    if document["dashboard"] is None:
        sys.exit(f"scenario {name!r} describes a daemon that does not answer; there is nothing to serve")
    return document["dashboard"], document["telemetry_history"], document["gateway"]


def main():
    parser = argparse.ArgumentParser(description="Serve a TUI dashboard fixture on a unix socket.")
    parser.add_argument("--socket", required=True, help="socket path to listen on")
    parser.add_argument("--fixture", required=True, help="fixture name, e.g. running or idle")
    parser.add_argument("--animate", action="store_true", help="keep a running fixture moving (running, running-ninfer)")
    parser.add_argument("--dir", type=Path, default=Path(__file__).resolve().parent.parent / "tests/fixtures/tui",
                        help="fixture directory (default: tests/fixtures/tui)")
    args = parser.parse_args()
    dashboard, history, gateway = parts(load(args.dir, args.fixture), args.fixture)
    history_path = args.dir / "telemetry-history.json"
    if history is None and history_path.is_file():
        history = json.loads(history_path.read_text(encoding="utf-8"))
    if args.animate and args.fixture not in ANIMATED:
        sys.exit("--animate only applies to " + " and ".join(f"`{name}`" for name in ANIMATED))
    fake = Fake(dashboard, history, old=args.fixture == "old-daemon", gateway=gateway)
    if not hasattr(socket, "AF_UNIX"):
        sys.exit("this Python build has no Unix socket support")
    claim(args.socket)
    server = Server(args.socket, fake)
    os.chmod(args.socket, 0o600)
    signal.signal(signal.SIGTERM, lambda *_: sys.exit(0))
    threading.Thread(target=server.serve_forever, args=(0.05,), daemon=True).start()
    print(f"serving {args.fixture} on {args.socket}", file=sys.stderr, flush=True)
    try:
        if args.animate:
            started = time.monotonic()
            while not server.shutdown_asked.is_set():
                time.sleep(max(0.0, started + (fake.quarters + 1) / 4 - time.monotonic()))
                fake.live_tick()
                if fake.quarters % 4 == 0:
                    fake.tick()
        else:
            server.shutdown_asked.wait()
    except (KeyboardInterrupt, SystemExit):
        pass
    finally:
        server.shutdown()
        server.server_close()
        try:
            os.unlink(args.socket)
        except FileNotFoundError:
            pass


if __name__ == "__main__":
    main()
