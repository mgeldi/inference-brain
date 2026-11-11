"""The desktop app's hidden state and its render policy, pinned as text checks.

The shell destroys the webview when its window is closed and builds it when it is shown (T-09M: the
tray is the app, and a webview is hundreds of megabytes), and composites the page on the CPU where
the NVIDIA driver holds the card (T-09K). Neither needs a build here:

- the entry of `tauri.conf.json` says `create: false`, so the app starts with no window; without it
  every start and every `--no-window` run would hold the webview the tray does not need;
- the render policy's variables are named where an owner looks for them, and the policy never
  overwrites a value the owner set (the policy source reads the environment before it writes it);
- closing the window ends its web process before it destroys the window: WebKitGTK keeps the web
  process of a closed window for ever, and the 140 MB that the whole change exists to save are that
  process. No test of the shell can see a real web process, so the order is pinned as text.
"""
import json
import re
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
TAURI_CONF = json.loads((ROOT / "desktop" / "src-tauri" / "tauri.conf.json").read_text(encoding="utf-8"))
RENDER = (ROOT / "src" / "platform" / "render.rs").read_text(encoding="utf-8")
CONFIGURATION = (ROOT / "docs" / "configuration.md").read_text(encoding="utf-8")
OPERATION = (ROOT / "docs" / "operation.md").read_text(encoding="utf-8")
WEBVIEW = (ROOT / "desktop" / "src-tauri" / "src" / "webview.rs").read_text(encoding="utf-8")
WEBKIT = (ROOT / "desktop" / "src-tauri" / "src" / "webkit.rs").read_text(encoding="utf-8")


def env_rows(name):
    """The rows of the environment tables of docs/configuration.md that name `name` first."""
    return [line for line in CONFIGURATION.splitlines() if line.startswith(f"| `{name}` |")]


class HiddenStateTests(unittest.TestCase):
    def test_the_app_starts_with_no_window(self):
        (window,) = TAURI_CONF["app"]["windows"]

        self.assertEqual(window["label"], "main")
        self.assertIs(window.get("create"), False, "the shell builds the window when it is shown")
        self.assertIs(window["visible"], False, "and shows it itself, once it is built")

    def test_the_render_variables_are_one_row_each_in_the_configuration_table(self):
        for name in (
            "WEBKIT_DISABLE_COMPOSITING_MODE",
            "WEBKIT_DISABLE_DMABUF_RENDERER",
            "INFERENCE_BRAIN_DESKTOP_SAFE_RENDER",
        ):
            with self.subTest(name):
                self.assertEqual(len(env_rows(name)), 1, f"{name} has one row in docs/configuration.md")
                self.assertIn(name, RENDER, f"{name} is a name the policy source uses")

    def test_a_value_the_owner_set_wins_and_the_docs_say_how_to_ask_for_the_gpu_back(self):
        (row,) = env_rows("WEBKIT_DISABLE_COMPOSITING_MODE")

        self.assertIn("never overwritten", row)
        self.assertIn("WEBKIT_DISABLE_COMPOSITING_MODE=0", row)
        self.assertIn("WEBKIT_DISABLE_COMPOSITING_MODE=0", OPERATION)
        # the source reads the environment into the decision before anything is written
        self.assertRegex(RENDER, r"compositing_chosen:\s*std::env::var_os\(COMPOSITING_ENV\)\.is_some\(\)")
        self.assertRegex(RENDER, r"dmabuf_chosen:\s*std::env::var_os\(DMABUF_ENV\)\.is_some\(\)")

    def test_the_shell_writes_a_variable_only_when_the_decision_says_set(self):
        writes = re.findall(r"set_env_at_startup\((\w+), ON\)", RENDER)

        self.assertEqual(sorted(writes), ["COMPOSITING_ENV", "DMABUF_ENV"])
        for name in ("COMPOSITING_ENV", "DMABUF_ENV"):
            self.assertRegex(
                RENDER,
                rf"if decision\.\w+ == Setting::Set \{{\s*set_env_at_startup\({name}, ON\);",
                f"{name} is written under `Setting::Set` and nowhere else",
            )


def method_body(source, signature):
    """The text of the method that starts with `signature`, up to its closing brace (4-space indent)."""
    start = source.index(signature)
    end = source.index("\n    }\n", start)
    return source[start:end]


class WebProcessTests(unittest.TestCase):
    def test_a_close_ends_the_web_process_and_only_then_destroys_the_window(self):
        body = method_body(WEBVIEW, "pub(crate) fn hide(&self)")

        ended = body.index("webkit::end_web_process(&window);")
        destroyed = body.index("window.destroy()")
        self.assertLess(ended, destroyed, "the process is ended while the webview can still be asked")

    def test_the_web_process_is_ended_through_the_one_door_webkit_has_for_it(self):
        self.assertIn("terminate_web_process()", WEBKIT)
        self.assertIn("with_webview(", WEBKIT, "on the toolkit's main thread, through the webview's own handle")

    def test_a_window_is_built_on_the_route_and_the_size_of_the_last(self):
        create = method_body(WEBVIEW, "pub(crate) fn create(")
        config = method_body(WEBVIEW, "pub(crate) fn window_config(")

        self.assertIn("self.window_config(route)", create, "the builder takes the config with the route and the size")
        self.assertIn("config.url = WebviewUrl::App(page_for(route))", config)
        self.assertIn("self.gate.size()", config)
        self.assertRegex(config, r"config\.width = width;\s*config\.height = height;")


if __name__ == "__main__":
    unittest.main()
