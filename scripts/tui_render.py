#!/usr/bin/env python3
"""Render the real TUI headless to a PNG, for checking how it looks without a visible terminal.

The release binary runs in a pty against scripts/tui_fake_daemon.py; pyte builds the screen; the
screen becomes an HTML page in a foot palette and font; headless Chrome saves it as a PNG. A text
dump of the screen is written next to it (<out>.txt) and is the cheap thing to check first.

Needs pyte (`pip install --target DIR pyte` and PYTHONPATH=DIR, or a user install) and
google-chrome-stable. Build first: cargo build --release.

  scripts/tui_render.py --fixture running --size 105x40 --out /tmp/x.png
      [--seconds 4] [--palette foot|breeze|FILE] [--env K=V ...] [--key 2.0:m ...]

--palette foot uses the theme included from ~/.config/foot/foot.ini, falling back to
Breeze; FILE is any foot theme file. The TUI's palette questions (OSC 10, 11, 4) are answered from
that palette, so the colour mode is the one a real terminal with it would get. --key sends keys at
a time offset in seconds.
"""
import argparse, fcntl, html, os, pty, re, select, signal, struct, subprocess, sys, termios, time
from pathlib import Path

try:
    import pyte
    from pyte.graphics import FG_BG_256
except ImportError:
    sys.exit("tui_render.py needs pyte: pip install --target DIR pyte, then PYTHONPATH=DIR")

REPO = Path(__file__).resolve().parent.parent
FOOT_INI = Path.home() / ".config/foot/foot.ini"
BREEZE = {"regular": ["232627", "ed1515", "11d116", "f67400", "1d99f3", "9b59b6", "1abc9c", "fcfcfc"],
          "bright": ["7f8c8d", "c0392b", "1cdc9a", "fdbc4b", "3daee9", "8e44ad", "16a085", "ffffff"],
          "foreground": "fcfcfc", "background": "232627"}
NAMES = ["black", "red", "green", "brown", "blue", "magenta", "cyan", "white"]


def foot_setting(key):
    if not FOOT_INI.exists():
        return None
    for line in FOOT_INI.read_text().splitlines():
        if line.startswith(f"{key}="):
            return line.split("=", 1)[1].strip()
    return None


def theme_file(path):
    pal = {"regular": list(BREEZE["regular"]), "bright": list(BREEZE["bright"]),
           "foreground": BREEZE["foreground"], "background": BREEZE["background"]}
    for line in Path(path).expanduser().read_text().splitlines():
        if "=" not in line or line.lstrip().startswith(("[", "#")):
            continue
        k, v = (x.strip() for x in line.split("=", 1))
        v = v.split()[-1]
        if re.fullmatch(r"regular[0-7]", k):
            pal["regular"][int(k[-1])] = v
        elif re.fullmatch(r"bright[0-7]", k):
            pal["bright"][int(k[-1])] = v
        elif k in ("foreground", "background"):
            pal[k] = v
    return pal


def palette(choice):
    if choice == "breeze":
        return BREEZE
    if choice == "foot":
        include = foot_setting("include")
        return theme_file(include) if include and Path(include).expanduser().exists() else BREEZE
    return theme_file(choice)


def resolve(color, pal, fg):
    """pyte colour -> hex, mapping the 16 base colours to the palette."""
    if color == "default":
        return pal["foreground"] if fg else pal["background"]
    if color in NAMES:
        return pal["regular"][NAMES.index(color)]
    if color.startswith("bright") and color[6:] in NAMES:
        return pal["bright"][NAMES.index(color[6:])]
    c = color.lower()
    for i in range(16):
        if FG_BG_256[i].lower() == c:
            return (pal["regular"] + pal["bright"])[i]
    return c


QUERY = re.compile(rb"\x1b\](10|11|4;([0-7]));\?\x1b\\")


def answer_queries(data, pal):
    """The replies a real terminal gives to the TUI's palette questions (OSC 10, 11, 4;0-7 and
    the DA1 request that ends them), so the TUI classifies the palette as it does for the owner."""
    spec = lambda hexa: "rgb:%s/%s/%s" % (hexa[0:2], hexa[2:4], hexa[4:6])
    out = b""
    for match in QUERY.finditer(data):
        which, index = match.group(1), match.group(2)
        if which == b"10":
            out += f"\x1b]10;{spec(pal['foreground'])}\x1b\\".encode()
        elif which == b"11":
            out += f"\x1b]11;{spec(pal['background'])}\x1b\\".encode()
        else:
            out += f"\x1b]4;{index.decode()};{spec(pal['regular'][int(index)])}\x1b\\".encode()
    if b"\x1b[c" in data:
        out += b"\x1b[?62;4c"
    return out


def run(binary, socket, cols, rows, seconds, env_extra, keys, pal):
    env = dict(os.environ, INFERENCE_BRAIN_SOCKET=socket, TERM="xterm-256color", COLORTERM="truecolor")
    env.update(env_extra)  # --env wins, so COLORTERM= (empty) can show the 256-colour fallback
    pid, fd = pty.fork()
    if pid == 0:
        os.execve(binary, [binary, "tui"], env)
    fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack("HHHH", rows, cols, 0, 0))
    os.kill(pid, signal.SIGWINCH)
    screen = pyte.Screen(cols, rows)
    stream = pyte.ByteStream(screen)
    start = time.time()
    pending = sorted(keys)
    asked = False
    while time.time() < start + seconds:
        while pending and time.time() >= start + pending[0][0]:
            os.write(fd, pending.pop(0)[1].encode())
        if select.select([fd], [], [], 0.05)[0]:
            try:
                data = os.read(fd, 65536)
                stream.feed(data)
                reply = answer_queries(data, pal) if not asked else b""
                if reply:
                    asked = True
                    os.write(fd, reply)
            except OSError:
                break
    try:
        os.write(fd, b"q")
        time.sleep(0.3)
        os.kill(pid, signal.SIGTERM)
    except OSError:
        pass
    os.waitpid(pid, 0)
    return screen


def to_html(screen, pal, title, font):
    out = []
    for y in range(screen.lines):
        row = screen.buffer[y]
        spans = []
        for x in range(screen.columns):
            ch = row[x]
            fg, bg = resolve(ch.fg, pal, True), resolve(ch.bg, pal, False)
            if ch.reverse:
                fg, bg = bg, fg
            style = f"color:#{fg};"
            if bg != pal["background"]:
                style += f"background:#{bg};"
            if ch.bold:
                style += "font-weight:bold;"
            if ch.italics:
                style += "font-style:italic;"
            if ch.underscore:
                style += "text-decoration:underline;"
            spans.append(f'<span style="{style}">{html.escape(ch.data or " ")}</span>')
        out.append("".join(spans))
    return (f"<!doctype html><meta charset=utf-8><title>{html.escape(title)}</title>"
            f"<style>body{{margin:0;background:#{pal['background']}}}pre{{margin:12px;font:15px/1.22 "
            f"'{font}','DejaVu Sans Mono',monospace}}</style><pre>" + "\n".join(out) + "</pre>")


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--fixture", required=True)
    ap.add_argument("--size", default="105x40")
    ap.add_argument("--seconds", type=float, default=4.0)
    ap.add_argument("--palette", default="breeze")
    ap.add_argument("--env", action="append", default=[])
    ap.add_argument("--key", action="append", default=[], help="t:key, e.g. 2.0:m")
    ap.add_argument("--binary", default=str(REPO / "target/release/ib"))
    ap.add_argument("--fixture-dir", type=Path, default=REPO / "tests/fixtures/tui")
    ap.add_argument("--out", required=True)
    a = ap.parse_args()
    cols, rows = map(int, a.size.split("x"))
    runtime = Path(os.environ.get("XDG_RUNTIME_DIR", "/tmp"))
    sock = str(runtime / f"inference-tui-render-{os.getpid()}.sock")
    fake = subprocess.Popen([sys.executable, str(REPO / "scripts/tui_fake_daemon.py"), "--socket", sock,
                             "--fixture", a.fixture, *(["--animate"] if a.fixture in ("running", "running-ninfer") else []),
                             "--dir", str(a.fixture_dir)],
                            stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    try:
        for _ in range(50):
            if os.path.exists(sock):
                break
            time.sleep(0.1)
        env = dict(kv.split("=", 1) for kv in a.env)
        keys = [(float(k.split(":", 1)[0]), k.split(":", 1)[1]) for k in a.key]
        screen = run(a.binary, sock, cols, rows, a.seconds, env, keys, palette(a.palette))
    finally:
        fake.terminate()
        fake.wait()
        Path(sock).unlink(missing_ok=True)
    font = (foot_setting("font") or "FantasqueSansM Nerd Font Mono").split(":")[0]
    out = Path(a.out).resolve()
    out.with_suffix(".txt").write_text("\n".join(screen.display))
    page = out.with_suffix(".html")
    page.write_text(to_html(screen, palette(a.palette), a.fixture, font))
    w, h = int(cols * 8.3 + 40), int(rows * 18.4 + 30)
    subprocess.run(["google-chrome-stable", "--headless=new", "--disable-gpu", "--hide-scrollbars",
                    f"--screenshot={out}", f"--window-size={w},{h}", page.as_uri()],
                   stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, timeout=60)
    page.unlink(missing_ok=True)
    print(out, out.exists())


if __name__ == "__main__":
    main()
