"""Decisions about the desktop app (`desktop/`) that must not drift, pinned as text checks.

The desktop app is a Tauri shell (`desktop/src-tauri`, crate `inference-brain-desktop`) around a
React front end (`desktop/ui`). Its gate is `scripts/check-desktop.sh`, a step of `scripts/check.sh`.
These tests read the configuration files; they start no build and need neither node nor WebKitGTK:

- the content security policy of the webview allows IPC with the shell and no other origin, and the
  capability files (`.json`, `.json5` and `.toml`, as tauri-build reads them: `capabilities/**` at
  any depth) list individual permissions, never `core:default`, and hold exactly the plan's core and
  plugin permissions: no clipboard, notification, file, shell or network door. A capability written
  inline in `tauri.conf.json` (`app.security.capabilities`) is a grant this gate cannot read, so it
  is refused;
- every front-end dependency, both Tauri crates and every Tauri plugin are exact pins; pnpm is
  pinned and its lock file is committed and agrees with `package.json`;
- the lint table is one table for the workspace, and the desktop release profile does not touch the
  plain `release` profile that `ib` is built with;
- the gate script has the desktop step before the privacy gate and `docs/development.md` lists it;
- the build outputs are ignored by git and the sources are not;
- the vendored fonts match the checksums recorded beside them, and `index.html` names no font host;
- the fixture harness: the scenario names are one list in three places, the dist audit forbids the
  string that marks the fixture API, and the front end has one place that picks the API;
- the shell's commands are one list in `desktop/src-tauri/src/commands/core.rs`, every one of them
  is `async` (a plain `fn` command runs on the toolkit's main thread), the webview calls every one
  of them (and only `app_info` is the shell's own), the event channels are the channels the front
  end listens to, and the capability file grants no permission a linked plugin does not answer;
- a release build without the `custom-protocol` feature does not compile.
- the Windows installer is per user: `currentUser` in the NSIS overlay, no HKLM or elevation in the hook;
  it speaks English and German, carries the brand bitmaps, and the hook sets every string in both.

Run alone: `python3 -B -m unittest tests.test_desktop_config`. Needs Python 3.11 or newer.
"""

import hashlib
import json
import os
import re
import shutil
import shlex
import struct
import subprocess
import tempfile
import tomllib
import unittest
from tests.shell_tools import link_tool
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
TAURI = ROOT / "desktop" / "src-tauri"
UI = ROOT / "desktop" / "ui"
FONTS = UI / "src" / "assets" / "fonts"

TAURI_CONF = json.loads((TAURI / "tauri.conf.json").read_text(encoding="utf-8"))
PACKAGE = json.loads((UI / "package.json").read_text(encoding="utf-8"))
ROOT_CARGO = tomllib.loads((ROOT / "Cargo.toml").read_text(encoding="utf-8"))
DESKTOP_CARGO = tomllib.loads((TAURI / "Cargo.toml").read_text(encoding="utf-8"))
CHECK_SH = (ROOT / "scripts" / "check.sh").read_text(encoding="utf-8")
CHECK_DESKTOP_SH = (ROOT / "scripts" / "check-desktop.sh").read_text(encoding="utf-8")
DEVELOPMENT_MD = (ROOT / "docs" / "development.md").read_text(encoding="utf-8")

EXACT_NPM = re.compile(r"^\d+\.\d+\.\d+$")
EXACT_CARGO = re.compile(r"^=\d+\.\d+\.\d+$")
PERMISSION = re.compile(r"^[a-z][a-z0-9-]*(:[a-z][a-z0-9-]*){0,2}$")
ALLOWED_CONNECT = {"ipc:", "http://ipc.localhost"}


def csp_directives():
    """The content security policy of tauri.conf.json as {directive: [source, ...]}."""
    csp = TAURI_CONF["app"]["security"]["csp"]
    assert isinstance(csp, str), "the policy is a string; null would switch it off"
    directives = {}
    for part in csp.split(";"):
        words = part.split()
        if words:
            directives[words[0]] = words[1:]
    return directives


def capability_files():
    """Every capability file tauri-build would load.

    It reads `.json`, `.json5` and `.toml`, and it reads them from `capabilities/**` at any depth:
    tauri-build's `acl.rs` calls `parse_capabilities("./capabilities/**/*")`. A file in a folder
    below `capabilities/` is therefore a capability, and the gate has to see it.
    """
    folder = TAURI / "capabilities"
    return sorted(
        path
        for path in folder.rglob("*")
        if path.is_file() and path.suffix in {".json", ".json5", ".toml"}
    )


def where(path):
    """How a capability file is named in a failure: its path below `desktop/src-tauri`."""
    return str(path.relative_to(TAURI))


def read_capability(path):
    """One capability file as a dict. JSON5 is refused: this test cannot read it, and a file it
    cannot read is a file it cannot pin."""
    if path.suffix == ".toml":
        return tomllib.loads(path.read_text(encoding="utf-8"))
    if path.suffix == ".json5":
        raise AssertionError(f"{path.name}: .json5 capabilities are not read by this gate")
    return json.loads(path.read_text(encoding="utf-8"))


def git_ignored(path):
    """Whether git ignores `path` (relative to the repository root); the path need not exist."""
    status = subprocess.run(
        ["git", "check-ignore", "-q", "--no-index", path], cwd=ROOT, check=False
    ).returncode
    return status == 0


class ContentSecurityPolicyTest(unittest.TestCase):
    def test_csp_has_no_remote_origin(self):
        directives = csp_directives()

        self.assertEqual(set(directives["connect-src"]), ALLOWED_CONNECT, "IPC with the shell only")
        self.assertEqual(directives["default-src"], ["'none'"])
        for name, sources in directives.items():
            for source in sources:
                remote = re.match(r"^(https?|wss?|ftp)://", source) or source.startswith("*")
                if name == "connect-src" and source in ALLOWED_CONNECT:
                    continue
                self.assertFalse(remote, f"{name} allows the remote source {source}")
        self.assertNotIn("'unsafe-eval'", directives.get("script-src", []))
        self.assertNotIn("'unsafe-inline'", directives.get("script-src", []))

    def test_the_webview_has_no_global_tauri_object_and_one_window(self):
        app = TAURI_CONF["app"]

        self.assertIs(app["withGlobalTauri"], False)
        self.assertEqual([window["label"] for window in app["windows"]], ["main"])
        window = app["windows"][0]
        self.assertGreaterEqual(window["minWidth"], 800)
        self.assertGreaterEqual(window["minHeight"], 520)

    def test_capabilities_list_explicit_permissions_and_not_core_default(self):
        files = capability_files()
        self.assertTrue(files, "the main window needs a capability file")

        for path in files:
            capability = read_capability(path)
            name = where(path)
            self.assertEqual(capability["windows"], ["main"], name)
            self.assertNotIn("remote", capability, f"{name}: no remote URL gets IPC access")
            permissions = capability["permissions"]
            self.assertTrue(permissions, name)
            for permission in permissions:
                self.assertIsInstance(permission, str, f"{name}: scoped objects need a review")
                self.assertRegex(permission, PERMISSION, name)
                self.assertFalse(permission.endswith(":default"), f"{name}: {permission} is a bundle")
                # A plugin permission is `plugin:allow-x`. The application's own commands are named
                # by a bare identifier of `permissions/*.toml`, which has no prefix to carry.
                if ":" in permission:
                    self.assertTrue(
                        ":allow-" in permission or ":deny-" in permission,
                        f"{name}: {permission} is not one named permission",
                    )
                else:
                    self.assertTrue(
                        permission.startswith("allow-"),
                        f"{name}: {permission} is not one named app permission",
                    )

    def test_the_webview_holds_exactly_the_planned_core_and_plugin_permissions(self):
        """AD-3: the one list. A permission added for a button that needs it is a red test here, not
        a quiet grant: the clipboard holds the gateway token after `token_copy`, so the webview
        must never be able to read it, and the dialog is the picker (open) and nothing that saves."""
        allowed = {
            "core:event:allow-listen",
            "core:event:allow-unlisten",
            "core:window:allow-hide",
            "core:window:allow-show",
            "core:window:allow-set-focus",
            "dialog:allow-open",
        }
        never = ("clipboard-manager:", "notification:", "fs:", "shell:", "http:", "opener:", "os:")

        held = {}
        for path in capability_files():
            for permission in read_capability(path)["permissions"]:
                if ":" in permission:
                    held.setdefault(permission, []).append(where(path))
        for permission, files in sorted(held.items()):
            self.assertFalse(
                permission.startswith(never),
                f"{permission} in {', '.join(files)}: the webview gets no clipboard, "
                "notification, file, shell or network door",
            )
        self.assertEqual(
            set(held),
            allowed,
            "the plugin and core permissions of the webview are exactly the plan's list",
        )

    def test_no_capability_is_written_inline_in_the_configuration(self):
        """Every grant is a file, where this gate reads it.

        tauri-build resolves `app.security.capabilities` — capability objects written inline in
        `tauri.conf.json` — together with the files under `capabilities/`, and an entry there grants
        its windows the permissions it names. A grant the gate cannot read is a grant the gate does
        not pin, so the shell keeps every capability in a file and the configuration names none.
        """
        security = TAURI_CONF["app"]["security"]
        conf = (TAURI / "tauri.conf.json").read_text(encoding="utf-8")

        self.assertNotIn("capabilities", security, "an inline capability escapes this gate")
        self.assertIsNone(
            re.search(r'"capabilities"\s*:', conf),
            "tauri.conf.json names no capability list at any depth",
        )


class PinningTest(unittest.TestCase):
    def test_frontend_dependencies_are_exact_pins(self):
        for table in ("dependencies", "devDependencies"):
            self.assertTrue(PACKAGE[table], table)
            for name, version in PACKAGE[table].items():
                self.assertRegex(version, EXACT_NPM, f"{table}.{name} is {version}, not an exact pin")
        for table in ("optionalDependencies", "peerDependencies", "overrides"):
            self.assertNotIn(table, PACKAGE, f"{table} would escape the exact pins")

    def test_tauri_crates_are_exact_pins(self):
        build = DESKTOP_CARGO["build-dependencies"]["tauri-build"]["version"]
        runtime = DESKTOP_CARGO["dependencies"]["tauri"]["version"]

        self.assertRegex(build, EXACT_CARGO)
        self.assertRegex(runtime, EXACT_CARGO)

    def test_tauri_plugins_are_exact_pins(self):
        plugins = {
            name: spec
            for name, spec in DESKTOP_CARGO["dependencies"].items()
            if name.startswith("tauri-plugin-")
        }

        self.assertTrue(plugins, "the shell links the plugins the plan pins")
        for name, spec in plugins.items():
            version = spec if isinstance(spec, str) else spec.get("version", "")
            self.assertRegex(version, EXACT_CARGO, f"{name} is {version!r}, not an exact pin")
            if isinstance(spec, dict):
                self.assertNotIn("git", spec, f"{name} must come from the registry")
                self.assertNotIn("path", spec, f"{name} must come from the registry")

    def test_package_manager_is_pinned_and_lockfile_present(self):
        self.assertRegex(PACKAGE["packageManager"], r"^pnpm@\d+\.\d+\.\d+$")
        self.assertIn("save-exact=true", (UI / ".npmrc").read_text(encoding="utf-8").split())
        # pnpm 12 writes two YAML documents: its own lock first, the project's second.
        lock = (UI / "pnpm-lock.yaml").read_text(encoding="utf-8").split("\n---\n")[-1]
        importers = lock.split("\npackages:\n", 1)[0]
        for table in ("dependencies", "devDependencies"):
            for name, version in PACKAGE[table].items():
                quoted = re.escape(name)
                pattern = rf"^ +'?{quoted}'?:\n +specifier: {re.escape(version)}\n"
                self.assertRegex(importers, re.compile(pattern, re.MULTILINE), f"{name} {version} is not in pnpm-lock.yaml")
        self.assertFalse((UI / "package-lock.json").exists())
        self.assertFalse((UI / "yarn.lock").exists())


class WorkspaceTest(unittest.TestCase):
    def test_lint_tables_come_from_the_workspace(self):
        workspace = ROOT_CARGO["workspace"]

        self.assertEqual(workspace["members"], [".", "desktop/src-tauri"])
        self.assertEqual(workspace["default-members"], ["."], "default commands must not need WebKitGTK")
        self.assertIn("lints", workspace)
        self.assertEqual(ROOT_CARGO["lints"], {"workspace": True}, "the root package has no table of its own")
        self.assertEqual(DESKTOP_CARGO["lints"], {"workspace": True})
        self.assertIn("rust", workspace["lints"])
        self.assertIn("clippy", workspace["lints"])
        for level in workspace["lints"]["clippy"].values():
            self.assertIn(level, {"allow", "deny"}, "every lint is deny, the few allows are for good")

    def test_the_desktop_release_profile_leaves_the_plain_release_alone(self):
        profiles = ROOT_CARGO["profile"]

        self.assertNotIn("release", profiles, "profile.release would change `ib` and the library tests")
        self.assertEqual(profiles["desktop-release"]["inherits"], "release")
        self.assertNotIn("panic", profiles["desktop-release"], "the lock policy relies on unwinding (ADR 0002)")

    def test_the_bin_carries_the_product_name_and_the_config_agrees(self):
        names = {binary["name"] for binary in DESKTOP_CARGO["bin"]}

        self.assertEqual(
            names,
            {"inference-brain"},
            "the egui bin of that name is gone (task T23); the desktop shell carries it (D-031)",
        )
        self.assertEqual(
            TAURI_CONF.get("mainBinaryName"),
            "inference-brain",
            "tauri.conf.json names the same main binary as the [[bin]]; the crate stays "
            "inference-brain-desktop",
        )


class GateTest(unittest.TestCase):
    def test_check_script_runs_the_desktop_gate_and_development_md_lists_it(self):
        lines = CHECK_SH.splitlines()
        desktop = lines.index("step scripts/check-desktop.sh")
        privacy = lines.index("step scripts/privacy-gate.sh")

        self.assertLess(desktop, privacy, "the desktop gate runs before the privacy gate")
        self.assertTrue("`scripts/check-desktop.sh`" in DEVELOPMENT_MD, "docs/development.md lists the step")
        self.assertTrue("CHECK_DESKTOP" in DEVELOPMENT_MD, "docs/development.md names the variable")
        self.assertTrue("CHECK_DESKTOP" in CHECK_SH.split("set -euo pipefail", 1)[0], "the header of check.sh names it")

    def test_the_desktop_gate_has_every_step_the_decision_names(self):
        steps = [
            "pnpm --dir desktop/ui install --frozen-lockfile --offline",
            "pnpm --dir desktop/ui run typecheck",
            "pnpm --dir desktop/ui run lint",
            "pnpm --dir desktop/ui run test",
            "pnpm --dir desktop/ui run build",
            "pnpm --dir desktop/ui run build:fixture",
            "pnpm --dir desktop/ui run e2e",
            "cargo fmt --check -p inference-brain-desktop",
            "cargo clippy --locked -p inference-brain-desktop --all-targets -- -D warnings",
            "cargo test --locked -p inference-brain-desktop",
        ]
        text = re.sub(r'"\$ui"', "desktop/ui", CHECK_DESKTOP_SH)
        text = text.replace("step ", "")
        positions = [text.find(step) for step in steps]

        self.assertNotIn(-1, positions, dict(zip(steps, positions)))
        self.assertEqual(positions, sorted(positions), "the steps run in this order")
        for mode in ("auto", "1", "0"):
            self.assertIn(mode, CHECK_DESKTOP_SH)
        self.assertIn("CHECK_DESKTOP", CHECK_DESKTOP_SH)

    def test_gitignore_covers_frontend_outputs(self):
        ignored = [
            "desktop/ui/node_modules/x",
            "desktop/ui/dist/index.html",
            "desktop/ui/dist-fixture/index.html",
            "desktop/ui/playwright-report/index.html",
            "desktop/ui/test-results/x",
            "desktop/src-tauri/gen/schemas/x.json",
            ".pnpm-store/v11/x",
        ]
        versioned = [
            "desktop/ui/pnpm-lock.yaml",
            "desktop/ui/package.json",
            "desktop/ui/src/assets/fonts/InterVariable.woff2",
            "desktop/ui/src/styles/tokens.css",
            "desktop/src-tauri/tauri.conf.json",
            "desktop/src-tauri/capabilities/main.json",
        ]
        self.assertEqual([path for path in ignored if not git_ignored(path)], [])
        self.assertEqual([path for path in versioned if git_ignored(path)], [])


class FrontEndAssetsTest(unittest.TestCase):
    def test_vendored_fonts_match_the_checksums_in_sources_txt(self):
        sources = (FONTS / "SOURCES.txt").read_text(encoding="utf-8")
        files = ["InterVariable.woff2", "GeistMono-Variable.woff2", "OFL-Inter.txt", "OFL-Geist.txt"]

        for name in files:
            digest = hashlib.sha256((FONTS / name).read_bytes()).hexdigest()
            self.assertIn(digest, sources, f"{name} changed without SOURCES.txt")
        for licence in ("OFL-Inter.txt", "OFL-Geist.txt"):
            self.assertIn("SIL OPEN FONT LICENSE Version 1.1", (FONTS / licence).read_text(encoding="utf-8"))
        for name in files[:2]:
            self.assertEqual((FONTS / name).read_bytes()[:4], b"wOF2", f"{name} is not a woff2 file")

    def test_index_html_names_no_remote_host_and_boots_the_theme(self):
        html = (UI / "index.html").read_text(encoding="utf-8")

        self.assertNotRegex(html, r"https?://", "no link to a font host or CDN")
        self.assertIn("data-theme", html)
        self.assertIn('src="/src/main.tsx"', html)

    def test_font_face_rules_use_local_files_and_block(self):
        css = (UI / "src" / "styles" / "fonts.css").read_text(encoding="utf-8")

        self.assertEqual(css.count("@font-face"), 2)
        self.assertEqual(css.count("font-display: block;"), 2)
        self.assertNotRegex(css, r"url\((?!\"\.\./assets/fonts/)")


class FixtureHarnessTest(unittest.TestCase):
    API = UI / "src" / "api"

    def scenario_names(self):
        options = (self.API / "fixtureOptions.ts").read_text(encoding="utf-8")
        block = re.search(r"SCENARIO_NAMES = \[(.*?)\] as const", options, re.S)
        assert block, "fixtureOptions.ts lists SCENARIO_NAMES"
        return re.findall(r"'([a-z-]+)'", block.group(1))

    def test_the_scenario_names_are_the_files_and_the_rust_contract_test_names_the_same(self):
        names = self.scenario_names()
        files = sorted(path.stem for path in (self.API / "scenarios").glob("*.json"))
        rust = (ROOT / "src" / "desktop" / "fixture_contract_tests.rs").read_text(encoding="utf-8")
        listed = re.search(r"const NAMES: \[&str; (\d+)\] = \[(.*?)\];", rust, re.S)
        assert listed, "the Rust test has a NAMES list"
        in_rust = re.findall(r'"([a-z-]+)"', listed.group(2))
        self.assertEqual(sorted(names), files)
        self.assertEqual(sorted(in_rust), files)
        self.assertEqual(int(listed.group(1)), len(files))
        self.assertEqual(len(names), len(set(names)))

    def test_the_dist_audit_forbids_the_string_that_marks_the_fixture_api(self):
        sentinel = re.search(r"FIXTURE_SENTINEL = '([^']+)'", (self.API / "fixtureOptions.ts").read_text(encoding="utf-8"))
        assert sentinel, "fixtureOptions.ts names the sentinel"
        config = json.loads((UI / "tools" / "audit-config.json").read_text(encoding="utf-8"))
        self.assertEqual([entry["text"] for entry in config["forbiddenStrings"]], [sentinel.group(1)])

    def test_only_one_module_chooses_the_api_and_the_fixture_is_a_dynamic_import_behind_the_build_constant(self):
        index = (self.API / "index.ts").read_text(encoding="utf-8")
        self.assertIn("import.meta.env.VITE_IB_API === 'fixture'", index)
        self.assertIn("await import('./fixtureApi')", index)
        for path in sorted((UI / "src").rglob("*.ts*")):
            text = path.read_text(encoding="utf-8")
            if path == self.API / "index.ts" or path.name.startswith("fixture") or "__tests__" in path.parts:
                continue
            self.assertNotIn("fixtureApi", text, f"{path.relative_to(ROOT)} must not name the fixture API")
        self.assertIn("'fixture' : 'tauri'", (UI / "vite.config.ts").read_text(encoding="utf-8"))

    def test_the_webview_code_calls_no_network_api(self):
        for path in sorted((UI / "src").rglob("*.ts*")):
            if "__tests__" in path.parts or path.name.endswith((".test.ts", ".test.tsx")):
                continue
            text = path.read_text(encoding="utf-8")
            self.assertIsNone(
                re.search(r"\b(fetch|XMLHttpRequest|WebSocket|EventSource)\s*\(", text),
                f"{path.relative_to(ROOT)} calls a network API",
            )

    def test_the_commands_the_front_end_calls_are_listed_once_in_the_tauri_api(self):
        tauri = (self.API / "tauriApi.ts").read_text(encoding="utf-8")
        commands = re.findall(r"^  \w+: '([a-z_]+)',$", tauri.split("const COMMAND = {")[1].split("} as const")[0], re.M)
        self.assertEqual(len(commands), len(set(commands)))
        self.assertEqual(
            sorted(commands),
            sorted([
                "dashboard", "telemetry_history", "telemetry_requests", "gateway", "role_usage", "energy_history", "credentials", "product_dispatch",
                "product_cancel", "product_snapshot", "token_copy", "token_reveal", "token_regenerate", "port_taken", "model_name", "prefs_get", "session_language",
                "prefs_set", "profile_preview", "profile_costs", "profile_facts", "scan_installs", "locate_runtime", "recipes_list", "recipes_fit",
                "setup_pair", "setup_model_folder", "engine_facts", "engine_offers_set", "engine_release_check",
                "app_update", "app_update_check", "app_update_set", "app_update_install", "window_hide", "quit_app", "force_quit", "open_logs", "open_models_folder",
                "crash_summary", "open_crash_folder", "open_terminal_dashboard",
                "app_ready", "daemon_start", "lease_revoke",
            ]),
        )


class ShellCommandListTest(unittest.TestCase):
    """The shell's command table, its event channels and its capability file are one list.

    The Rust registry is the truth: `commands/core.rs` names every command once, in the call that
    builds the handler table, and the front end's table, the event channels, the application
    permission file and the capability file are read against it. A command the capability does not
    grant is refused by the shell's access list at run time, which is the rule AD-3 states for the
    window. No build and no node are needed.
    """

    REGISTRY = TAURI / "src" / "commands" / "core.rs"
    EVENTS = ROOT / "src" / "desktop" / "events.rs"
    SHELL_API = UI / "src" / "api" / "tauriApi.ts"

    def rust_commands(self):
        text = self.REGISTRY.read_text(encoding="utf-8")
        block = re.search(r"^registry!\[(.*?)\];", text, re.S | re.M)
        assert block, "commands/core.rs builds its table with one registry![..] call"
        return re.findall(r"[a-z][a-z_]*", block.group(1))

    def rust_channels(self):
        text = self.EVENTS.read_text(encoding="utf-8")
        block = re.search(r"pub const CHANNELS: \[&'static str; (\d+)\] = \[(.*?)\];", text, re.S)
        assert block, "desktop::DesktopEvent names its channels once"
        names = re.findall(r'"([^"]+)"', block.group(2))
        self.assertEqual(len(names), int(block.group(1)), "the channel count is the length of the list")
        return names

    def typescript_table(self, block_name):
        text = self.SHELL_API.read_text(encoding="utf-8")
        block = re.search(rf"const {block_name} = \{{(.*?)\}} as const;", text, re.S)
        assert block, f"tauriApi.ts names its {block_name} table once"
        return re.findall(r": '([^']+)',", block.group(1))

    def test_capabilities_match_the_command_list(self):
        commands = self.rust_commands()
        self.assertEqual(len(commands), len(set(commands)), "a command is registered once")
        called = self.typescript_table("COMMAND")
        self.assertEqual(
            set(called),
            set(commands) - {"app_info"},
            "the webview calls every command of the table, and `app_info` is the shell's own",
        )
        self.assertEqual(
            sorted(commands),
            sorted([
                "app_info", "dashboard", "telemetry_history", "telemetry_requests", "gateway", "role_usage", "energy_history", "credentials",
                "product_dispatch", "product_cancel", "product_snapshot", "profile_preview", "profile_costs", "profile_facts", "scan_installs",
                "locate_runtime", "recipes_list", "recipes_fit", "setup_pair", "setup_model_folder", "engine_facts", "engine_offers_set", "engine_release_check",
                "app_update", "app_update_check", "app_update_set", "app_update_install",
                "token_copy", "token_reveal", "token_regenerate", "port_taken", "model_name", "prefs_get", "prefs_set", "session_language", "window_hide", "quit_app",
                "force_quit", "open_logs", "open_models_folder", "crash_summary", "open_crash_folder", "open_terminal_dashboard", "app_ready",
                "daemon_start", "lease_revoke",
            ]),
        )

        plugins = {
            name.removeprefix("tauri-plugin-")
            for name in DESKTOP_CARGO["dependencies"]
            if name.startswith("tauri-plugin-")
        }
        self.assertTrue(plugins, "the shell links the plugins the plan pins")

        # The application's own commands are one permission each (`allow-` and the command name, with
        # `_` read as `-`), declared in `permissions/*.toml` and named in the capability file: the
        # shell's access list refuses a command the window was not granted.
        declared = set()
        for path in sorted((TAURI / "permissions").glob("*.toml")):
            declared |= set(re.findall(r'^identifier = "(allow-[a-z-]+)"', path.read_text(encoding="utf-8"), re.M))
        self.assertTrue(declared, "the app declares one permission per command")

        granted = set()
        for path in capability_files():
            capability = read_capability(path)
            self.assertEqual(capability["windows"], ["main"], where(path))
            for permission in capability["permissions"]:
                if ":" not in permission:
                    granted.add(permission)
                    continue
                issuer = permission.split(":")[0]
                self.assertTrue(
                    issuer == "core" or issuer in plugins,
                    f"{where(path)} grants {permission}, which no linked plugin answers",
                )
        wanted = {f"allow-{name.replace('_', '-')}" for name in commands}
        self.assertEqual(
            granted, wanted, "the capability grants every command of the table, and nothing beside"
        )
        self.assertEqual(
            declared, wanted, "every command of the table has a permission of its own"
        )

    def test_every_command_runs_off_the_toolkits_main_thread(self):
        lines = self.REGISTRY.read_text(encoding="utf-8").splitlines()
        declared = [
            lines[at + 1].strip()
            for at, line in enumerate(lines)
            if line.strip() == "#[tauri::command]"
        ]

        self.assertEqual(len(declared), len(self.rust_commands()), "one attribute per command")
        for signature in declared:
            self.assertTrue(
                signature.startswith("pub(crate) async fn "),
                f"a plain fn command blocks the event loop of the window and the tray: {signature}",
            )

    def test_a_release_build_without_the_embedded_front_end_does_not_compile(self):
        text = (TAURI / "src" / "lib.rs").read_text(encoding="utf-8")

        self.assertRegex(
            text,
            r'#\[cfg\(all\(not\(debug_assertions\), not\(feature = "custom-protocol"\)\)\)\]\s*compile_error!',
            "without custom-protocol a release binary loads the dev server's origin as local",
        )

    def test_the_event_channels_are_the_channels_the_front_end_listens_on(self):
        # The shell's own channels (the countdown of a quit, the question before one) are constants
        # of its lib.rs beside the core's.
        shell = (TAURI / "src" / "lib.rs").read_text(encoding="utf-8")
        own = set(re.findall(r'pub const \w+: &str = "(ib://[a-z-]+)";', shell))
        self.assertIn("ib://quit-progress", own)
        channels = set(self.rust_channels()) | own

        self.assertEqual(
            set(self.typescript_table("EVENT")),
            channels,
            "the shell publishes on the channels the webview listens to",
        )


class CheckDesktopScriptTest(unittest.TestCase):
    """What `scripts/check-desktop.sh` does before its first step: skip, or fail, by CHECK_DESKTOP.

    The script runs with a PATH that holds only `dirname` and `readlink`, so node is never found and
    no build, pnpm or cargo command can start.
    """

    @staticmethod
    def run_script(mode):
        with tempfile.TemporaryDirectory(prefix="check-desktop-test-") as directory:
            for tool in ("dirname", "readlink"):
                link_tool(shutil.which(tool), Path(directory) / tool)
            env = {"PATH": directory}
            if mode is not None:
                env["CHECK_DESKTOP"] = mode
            result = subprocess.run(
                [shutil.which("bash"), str(ROOT / "scripts" / "check-desktop.sh")],
                env=env, text=True, capture_output=True, timeout=30, check=False,
            )
        return result.returncode, result.stdout, result.stderr

    def test_auto_skips_with_a_warning_naming_what_is_missing(self):
        for mode in (None, "auto"):
            code, out, err = self.run_script(mode)

            self.assertEqual(code, 0, mode)
            self.assertEqual(out, "", "no step runs")
            self.assertRegex(err, r"warning: skipping the desktop gate, not found: .*node.*pnpm")
            self.assertIn("webkit2gtk-4.1", err)

    def test_one_makes_a_missing_tool_a_failure(self):
        code, out, err = self.run_script("1")

        self.assertEqual(code, 1)
        self.assertEqual(out, "")
        self.assertIn("FAIL: the desktop gate needs", err)

    def test_zero_skips_and_anything_else_is_a_usage_error(self):
        code, _, err = self.run_script("0")
        self.assertEqual((code, "CHECK_DESKTOP=0" in err), (0, True))

        code, _, err = self.run_script("yes")
        self.assertEqual(code, 2)
        self.assertIn("must be auto, 1 or 0", err)


class PnpmStoreTest(unittest.TestCase):
    """The install step always names its store, and the store is never inside a checkout.

    Without `--store-dir`, pnpm falls back to a `.pnpm-store` inside the checkout when its default
    store is on another file system, and the privacy gate then scans the packages in it. The script
    runs here with stub tools: node and pkg-config succeed, pnpm records its arguments and fails.
    """

    @staticmethod
    def run_script(store):
        with tempfile.TemporaryDirectory(prefix="check-desktop-store-") as directory:
            bin_dir = Path(directory) / "bin"
            bin_dir.mkdir()
            for tool in ("dirname", "readlink", "git"):
                link_tool(shutil.which(tool), bin_dir / tool)
            record = Path(directory) / "pnpm-arguments"
            for name, body in (
                ("node", "exit 0"),
                ("pkg-config", "exit 0"),
                ("pnpm", f'echo "$@" >> {shlex.quote(record.as_posix())}; exit 1'),
            ):
                stub = bin_dir / name
                stub.write_text("#!/bin/sh\n" + body + "\n", encoding="utf-8", newline="\n")
                stub.chmod(0o755)
            env = {"PATH": str(bin_dir), "HOME": directory, "CHECK_DESKTOP": "1"}
            if store is not None:
                env["PNPM_STORE_DIR"] = str(store(Path(directory)))
            result = subprocess.run(
                [shutil.which("bash"), str(ROOT / "scripts" / "check-desktop.sh")],
                env=env, text=True, capture_output=True, timeout=30, check=False,
            )
            arguments = record.read_text(encoding="utf-8").replace("\\", "/") if record.exists() else ""
        return result.returncode, result.stderr, arguments

    def test_the_install_names_a_store_outside_the_repository(self):
        code, err, arguments = self.run_script(lambda directory: directory / "store")

        self.assertEqual(code, 1, "the stub pnpm fails the install")
        self.assertRegex(arguments, r"^--dir desktop/ui install --frozen-lockfile --offline --store-dir \S+/store\n$")
        self.assertIn("hint: the first install on a machine needs the network", err)
        self.assertIn("--store-dir", err)

    def test_the_default_store_is_below_home_not_in_the_checkout(self):
        code, _, arguments = self.run_script(None)

        self.assertEqual(code, 1)
        self.assertRegex(arguments, r"--store-dir \S+/\.local/share/pnpm/store\n$")
        self.assertNotIn(str(ROOT), arguments)

    def test_a_store_inside_the_repository_is_refused_before_pnpm_runs(self):
        code, err, arguments = self.run_script(lambda _: ROOT / ".pnpm-store")

        self.assertEqual(code, 1)
        self.assertIn("is inside the repository", err)
        self.assertEqual(arguments, "", "pnpm never ran")

    @unittest.skipUnless(os.name == "nt", "the drive-letter spellings of one path exist on Windows only")
    def test_every_windows_spelling_of_a_store_inside_the_repository_is_refused(self):
        native = str(ROOT / ".pnpm-store")
        mixed = native.replace("\\", "/")
        posix = "/" + mixed[0].lower() + mixed[2:]
        for spelling in (native, mixed, posix, native.upper(), native.lower()):
            with self.subTest(spelling=spelling):
                code, err, arguments = self.run_script(lambda _, spelling=spelling: spelling)

                self.assertEqual(code, 1)
                self.assertIn("is inside the repository", err)
                self.assertEqual(arguments, "", "pnpm never ran")

    @unittest.skipUnless(os.name == "nt", "the drive-letter spellings of one path exist on Windows only")
    def test_a_windows_store_outside_the_repository_is_accepted_in_every_spelling(self):
        for spell in (str, lambda p: str(p).replace("\\", "/")):
            code, err, arguments = self.run_script(lambda directory: spell(directory / "store"))

            self.assertEqual(code, 1, "the stub pnpm fails the install")
            self.assertNotIn("is inside the repository", err)
            self.assertIn("--store-dir", arguments)

    def test_check_script_and_docs_name_the_variable(self):
        self.assertTrue("PNPM_STORE_DIR" in CHECK_DESKTOP_SH)
        self.assertTrue("PNPM_STORE_DIR" in DEVELOPMENT_MD, "docs/development.md names the variable")
        self.assertTrue("--store-dir" in CHECK_DESKTOP_SH)


class TelemetryGapReasonTest(unittest.TestCase):
    """The window says every reason an engine reports no speed in its own words.

    The daemon words a reason once, in English, and names it with a stable code
    (`TelemetryGap::code`). The start page maps the code to a sentence of the EN and DE catalogs, so a
    German window never shows the daemon's English for a reason it knows; a code that is added in Rust
    without its words fails here.
    """

    DAEMON = ROOT / "src" / "backend_kind" / "telemetry.rs"
    WINDOW = UI / "src" / "screens" / "home" / "gapReason.ts"

    def test_every_gap_code_of_the_daemon_has_a_sentence_in_both_catalogs(self):
        daemon = self.DAEMON.read_text(encoding="utf-8")
        code_fn = re.search(r"pub const fn code\(self\).*?\n    }\n", daemon, re.S)
        assert code_fn, "TelemetryGap::code is where the stable words are written"
        codes = re.findall(r'Self::\w+ => "([a-z_]+)",', code_fn.group(0))
        self.assertTrue(codes, "the daemon declares at least one reason")

        mapped = dict(re.findall(r"^\s+(\w+): '(home\.gap\.\w+)',$", self.WINDOW.read_text(encoding="utf-8"), re.M))
        self.assertEqual(sorted(mapped), sorted(codes), "the window knows exactly the codes the daemon declares")
        for key in mapped.values():
            leaf = key.split(".")[-1]
            for catalog in ("en.ts", "de.ts"):
                text = (UI / "src" / "i18n" / catalog).read_text(encoding="utf-8")
                self.assertRegex(text, rf"\b{leaf}: ", f"{catalog} has {key}")


class WindowsInstallerIsPerUserTest(unittest.TestCase):
    """The Windows setup needs no administrator rights (docs/backend-installers.md, "Windows CUDA policy").

    The NSIS package installs for the current user and its hook touches only HKCU; the hosted build
    workflow uses no other configuration. A machine-wide install or an elevation request fails here.
    """

    PACKAGING = ROOT / "packaging" / "windows"

    def test_the_nsis_overlay_and_hook_ask_for_no_elevation(self):
        overlay = json.loads((self.PACKAGING / "tauri-nsis.conf.json").read_text(encoding="utf-8"))
        self.assertEqual(overlay["bundle"]["windows"]["nsis"]["installMode"], "currentUser")
        hook = (self.PACKAGING / "hooks.nsh").read_text(encoding="utf-8")
        for elevated in ("HKLM", "HKEY_LOCAL_MACHINE", "RequestExecutionLevel", "requireAdministrator"):
            self.assertNotIn(elevated, hook)
        for text in (json.dumps(TAURI_CONF), json.dumps(overlay)):
            for elevated in ("perMachine", "requireAdministrator"):
                self.assertNotIn(elevated, text)
        workflow = (ROOT / ".github" / "workflows" / "packages.yml").read_text(encoding="utf-8")
        self.assertIn("packaging/windows/tauri-nsis.conf.json", workflow)

    def test_the_installer_and_the_zip_ship_the_licence_files_and_the_notices(self):
        overlay = json.loads((self.PACKAGING / "tauri-nsis.conf.json").read_text(encoding="utf-8"))
        resources = overlay["bundle"]["resources"]
        workflow = (ROOT / ".github" / "workflows" / "packages.yml").read_text(encoding="utf-8")
        for name in ("LICENSE-APACHE", "THIRD-PARTY-NOTICES.txt"):
            self.assertTrue((ROOT / name).is_file())
            # Relative to desktop/src-tauri, installed under its own name beside the program.
            self.assertEqual(resources.get("../../" + name), name)
            self.assertIn(name, workflow)

    def test_the_installer_speaks_english_and_german_and_carries_the_brand_art(self):
        nsis = json.loads((self.PACKAGING / "tauri-nsis.conf.json").read_text(encoding="utf-8"))["bundle"]["windows"]["nsis"]
        # English first: the fallback for every system language that is not German.
        self.assertEqual(nsis["languages"], ["English", "German"])
        self.assertFalse(nsis["displayLanguageSelector"])
        sizes = {"headerImage": (150, 57), "uninstallerHeaderImage": (150, 57), "sidebarImage": (164, 314)}
        for key, size in sizes.items():
            data = (ROOT / "desktop" / "src-tauri" / nsis[key]).resolve().read_bytes()
            self.assertEqual(data[:2], b"BM", key)
            width, height, _, bits = struct.unpack("<iiHH", data[18:30])
            self.assertEqual(((width, height), bits), (size, 24), key)
        for key in ("installerIcon", "uninstallerIcon"):
            self.assertTrue((ROOT / "desktop" / "src-tauri" / nsis[key]).is_file(), key)
        # Each string of our own is set for both languages.
        hook = (self.PACKAGING / "hooks.nsh").read_text(encoding="utf-8")
        strings = re.findall(r"^LangString (\w+) (\d+) ", hook, re.MULTILINE)
        for name in {name for name, _ in strings}:
            self.assertEqual(sorted(lang for key, lang in strings if key == name), ["1031", "1033"], name)

    def test_the_uninstaller_deletes_the_two_data_folders_only_when_asked(self):
        hook = (self.PACKAGING / "hooks.nsh").read_text(encoding="utf-8")
        # Exactly the two folders, nothing else, and only under the box (off by default) outside an update.
        removed = re.findall(r"^\s*RMDir /r \"([^\"]+)\"", hook, re.MULTILINE)
        self.assertEqual(
            removed,
            [r"$LOCALAPPDATA\InferenceBrain", r"$LOCALAPPDATA\inference-brain", r"$APPDATA\inference-brain"],
        )
        post = re.search(r"!macro NSIS_HOOK_POSTUNINSTALL(.*?)!macroend", hook, re.S)
        self.assertIsNotNone(post)
        guard = re.search(r"\$\{If\} \$DeleteAppDataCheckboxState = 1\s+\$\{AndIf\} \$UpdateMode <> 1(.*?)\$\{EndIf\}", post.group(1), re.S)
        self.assertIsNotNone(guard)
        self.assertEqual(re.findall(r"RMDir /r", guard.group(1)), ["RMDir /r"] * 3)
        self.assertNotIn("cmdkey", hook)
        # Before that, under the same guard, the product deletes its own folders (long paths and the
        # control socket's folder in %ProgramData%) with ib.exe, after the app is closed.
        pre = re.search(r"!macro NSIS_HOOK_PREUNINSTALL(.*?)!macroend", hook, re.S)
        self.assertIsNotNone(pre)
        pre_guard = re.search(r"\$\{If\} \$DeleteAppDataCheckboxState = 1\s+\$\{AndIf\} \$UpdateMode <> 1(.*?)\$\{EndIf\}", pre.group(1), re.S)
        self.assertIsNotNone(pre_guard)
        body = pre_guard.group(1)
        self.assertLess(pre.group(1).index("ibStopProgram"), pre.group(1).index("uninstall-data --yes"))
        self.assertIn(r'"$INSTDIR\ib.exe" uninstall-data --yes', body)
        # The page says what stays and where, and the box says what it deletes.
        stays = re.findall(r"^LangString ibDataStays \d+ \"(.*)\"$", hook, re.MULTILINE)
        self.assertEqual(len(stays), 2)
        for text in stays:
            self.assertIn(r"%LOCALAPPDATA%\InferenceBrain", text)
            self.assertIn(r"%LOCALAPPDATA%\inference-brain", text)
            self.assertIn(r"%APPDATA%\inference-brain", text)

    def test_the_setup_stops_the_daemon_and_fails_when_ib_exe_stays_locked(self):
        hook = (self.PACKAGING / "hooks.nsh").read_text(encoding="utf-8")
        for name in ("PREINSTALL", "PREUNINSTALL"):
            body = re.search(rf"!macro NSIS_HOOK_{name}(.*?)!macroend", hook, re.S).group(1)
            self.assertRegex(body, r"(?m)^  !insertmacro ibStopProgram$", name)  # outside every condition
        stop = re.search(r"!macro ibStopProgram(.*?)!macroend", hook, re.S).group(1)
        steps = [
            r'CheckIfAppIsRunning "$INSTDIR\${MAINBINARYNAME}.exe"',
            r'"$INSTDIR\ib.exe" shutdown',
            r'CheckIfAppIsRunning "$INSTDIR\ib.exe"',
            "SetErrorLevel 2",
            "Abort",
        ]
        places = [stop.index(step) for step in steps]
        self.assertEqual(places, sorted(places))

    def test_the_install_says_an_earlier_setup_will_be_used_and_never_blocks_or_deletes(self):
        hook = (self.PACKAGING / "hooks.nsh").read_text(encoding="utf-8")
        label = dict(re.findall(r"^LangString ibDeleteData (\d+) \"(.*)\"$", hook, re.MULTILINE))
        notice = dict(re.findall(r"^LangString ibEarlierSetup (\d+) \"(.*)\"$", hook, re.MULTILINE))
        self.assertEqual(sorted(notice), ["1031", "1033"])
        for lang, text in notice.items():
            # The uninstaller's box is quoted as the uninstaller words it, and the command with its safe default.
            self.assertIn(label[lang], text, lang)
            self.assertIn(r"%LOCALAPPDATA%\inference-brain", text)
            self.assertIn("ib.exe uninstall-data", text)
            self.assertIn("--yes", text)
        pre = re.search(r"!macro NSIS_HOOK_PREINSTALL(.*?)!macroend", hook, re.S)
        self.assertIsNotNone(pre)
        body = pre.group(1)
        # One box with OK only, behind the guards: nobody answers it in a silent or passive run, and an
        # update or an install over the program still there is no new start.
        self.assertEqual(re.findall(r"MessageBox (\S+)", body), ["MB_OK|MB_ICONINFORMATION"])
        self.assertIn("$(ibEarlierSetup)", body)
        for guard in (
            "${IfNot} ${Silent}",
            "${AndIf} $PassiveMode <> 1",
            "${AndIf} $UpdateMode <> 1",
            r'${AndIfNot} ${FileExists} "$INSTDIR\${MAINBINARYNAME}.exe"',
        ):
            self.assertIn(guard, body)
            self.assertLess(body.index(guard), body.index("MessageBox"), guard)
        for name in ("app.toml", "inference-brain.models.toml"):
            self.assertIn(rf'"$LOCALAPPDATA\inference-brain\{name}"', body)
        # It only looks: nothing is deleted, run or written.
        for action in ("RMDir", "Delete", "Exec", "WriteReg", "WriteINI", "CopyFiles", "Rename"):
            self.assertNotIn(action, body)


if __name__ == "__main__":
    unittest.main()
