"""Docs drift test: what the code accepts must be written down, and what the docs link to must exist.

Six checks, all stdlib-only text scans of the checkout:

a. every `INFERENCE_BRAIN_*` name the code reads is named under `docs/` (`TEST_ONLY_ENV` lists the
   names that only tests read, each with its reason);
b. every route the control plane handles appears in `docs/control-api.md`, including the routes
   `ControlPlane::read` serves through `published_field`, and the closed-sets table of that file
   lists exactly the words of the `wire_enum!` declarations in `src/protocol/`;
c. every relative link and `#anchor` in the maintained Markdown files resolves;
d. every `ib` subcommand in `HELP_TEXT` appears in a doc;
e. `docs/architecture.md` lists every top-level module of the library, and its module table
   gives each one the layer that `LAYERS` in `tests/test_architecture.py` gives it;
f. `docs/configuration.md` has a row for every key the parsers accept (the catalog, the local
   overlay, `app.toml`, `tui.toml`), says for each whether it is required exactly as the parser
   does, has no row for a key that is gone, and every table the reference calls strict still
   carries `deny_unknown_fields`. The keys come from the `Deserialize` structs themselves,
   following `serde(rename)`, `alias`, `skip` and `flatten` and the structs nested under a root
   (a nested struct without a table fails). It does not check defaults, types, the values an enum
   accepts or what a key does.

A seventh group pins documented facts that were once wrong (starter catalog, launcher usage,
`ib help`, `--socket`) to the code that decides them.

A failure names the offenders. The fix is nearly always to document the new name or route in the
file the message points at; a name that only tests read goes into `TEST_ONLY_ENV` instead.

Needs Python 3.11 or newer (`tomllib`). Run alone: `python3 -B -m unittest tests.test_docs_drift`.
"""

import ast
import re
import tempfile
import tomllib
import unittest
from pathlib import Path
from urllib.parse import unquote, urlsplit

ROOT = Path(__file__).resolve().parents[1]

# --- Check a: environment variables ---------------------------------------------------------

# Names that are read only by test code or by test fixtures, so no user can set them to any
# effect. Each entry says which test reads it. Do not add a name the product reads.
TEST_ONLY_ENV = {
    "INFERENCE_BRAIN_COMPARISON_PREVIEW": "tui view test: directory to export rendered screens to",
    "INFERENCE_BRAIN_FAMILY_FIXTURE": "platform::process test: names the fixture a test starts the binary on",
    "INFERENCE_BRAIN_JOB_FIXTURE": "platform::process Windows test: selects the fixture child's role",
    "INFERENCE_BRAIN_JOB_MARKER": "platform::process Windows test: marker file of the fixture child",
    "INFERENCE_BRAIN_KILL_PARENT_MARKER": "platform::process test: turns a test into the fixture parent",
    "INFERENCE_BRAIN_OOM_FIXTURE": "platform::process test: turns a test into the process the kernel lists as owned by root",
    "INFERENCE_BRAIN_OWNED_PARENT_MARKER": "platform::process test: turns a test into the fixture parent",
    "INFERENCE_BRAIN_PERFORMANCE_SIGNAL_MARKER": "host_performance test: marker file of the signal fixture",
    "INFERENCE_BRAIN_PERFORMANCE_TEST_MARKER": "host_performance test: marker file of the protected-command fixture",
    "INFERENCE_BRAIN_REAL_SCOPE_PROBE": "platform::scope probe test (ignored): allows the one check against the real systemd user manager",
    "INFERENCE_BRAIN_RAISE_DEFAULT_SIGNAL": "platform::process test: the signal the fixture raises with its default action",
    "INFERENCE_BRAIN_RUNNER_FIXTURE": "platform::process Windows test: selects the behaviour of the re-entered helper",
    "INFERENCE_BRAIN_TEST_CHILD_PID_FILE": "supervisor test: where the fixture child records its pid",
}

# Where the code reads variables: the library and its embedded adapters, the launcher and the
# helper scripts. Rust and Python name a variable as a string literal; shell names it bare.
ENV_NAME = r"INFERENCE_BRAIN_[A-Z0-9_]+"
# A name may hold `{}` or `{id}` format captures: they stand for a runtime ID.
ENV_LITERAL = re.compile(r"""["'](INFERENCE_BRAIN_(?:[A-Z0-9_]|\{[^{}"']*\})+)["']""")
ENV_BARE = re.compile(rf"(?<![A-Z0-9_])({ENV_NAME})(?![A-Z0-9_])")


def source_files():
    yield from sorted((ROOT / "src").rglob("*.rs"))
    yield from sorted((ROOT / "src").rglob("*.py"))


def shell_files():
    yield ROOT / "start-inference-brain.sh"
    yield from sorted((ROOT / "scripts").glob("*.sh"))


def env_names_in(text, pattern):
    """The variable names in `text`; a `format!` capture such as `{}` becomes the doc's `<ID>`."""
    return {re.sub(r"\{[^{}]*\}", "<ID>", name) for name in pattern.findall(text)}


def env_names_read_by_code():
    names = {}
    for path in source_files():
        for name in env_names_in(path.read_text(encoding="utf-8"), ENV_LITERAL):
            names.setdefault(name, path.relative_to(ROOT).as_posix())
    for path in shell_files():
        for name in env_names_in(path.read_text(encoding="utf-8"), ENV_BARE):
            names.setdefault(name, path.relative_to(ROOT).as_posix())
    return names


def documented(name, text):
    """Whether `text` names `name` as a whole word, or a `<ID>` template that covers it."""
    if re.search(rf"(?<![A-Z0-9_]){re.escape(name)}(?![A-Z0-9_])", text):
        return True
    for template in set(re.findall(rf"INFERENCE_BRAIN_[A-Z0-9_]*<ID>[A-Z0-9_]*", text)):
        parts = template.split("<ID>")
        if re.fullmatch("[A-Z0-9_]+".join(map(re.escape, parts)), name):
            return True
    return False


def docs_text():
    return "\n".join(path.read_text(encoding="utf-8") for path in sorted((ROOT / "docs").rglob("*.md")))


# --- Check b: control routes ----------------------------------------------------------------

# The functions that decide which route runs. A route handled anywhere else is a bug to fix by
# moving it here or by adding its function to this list. `read` hands the routes that serve one
# published field as it is to `published_field`, so that function is a router too.
ROUTE_FUNCTIONS = [
    ("src/control_plane/mod.rs", "read"),
    ("src/control_plane/mod.rs", "published_field"),
    ("src/control_protocol/mod.rs", "dispatch"),
    ("src/control_protocol/mod.rs", "mutation"),
    ("src/daemon/connection.rs", "serve_connection"),
]
ROUTE_LITERAL = re.compile(r'"(/[a-z][a-z0-9_-]*(?:/[a-z][a-z0-9_-]*)*)"')


def function_body(source, name):
    """The text of the first `fn name` in Rust `source`, up to the closing brace at its indent."""
    start = re.search(rf"^([ \t]*)(?:pub(?:\([a-z]+\))?[ \t]+)?fn {name}\b", source, re.M)
    if start is None:
        return None
    end = re.compile(rf"^{start.group(1)}}}[ \t]*$", re.M).search(source, start.end())
    return source[start.start() : end.end() if end else len(source)]


def handled_routes():
    routes = {}
    for relative, name in ROUTE_FUNCTIONS:
        source = (ROOT / relative).read_text(encoding="utf-8")
        body = function_body(source, name)
        if body is None:
            raise AssertionError(
                f"fn {name} is gone from {relative}: update ROUTE_FUNCTIONS in tests/test_docs_drift.py"
            )
        for route in ROUTE_LITERAL.findall(body):
            routes.setdefault(route, f"{relative}::{name}")
    return routes


def route_documented(route, text):
    return re.search(rf"(?<![A-Za-z0-9_/-]){re.escape(route)}(?![A-Za-z0-9_/-])", text) is not None


# The closed-sets table of docs/control-api.md: its key (the last code span of the first cell) and
# the `wire_enum!` in `src/protocol/` whose words the row must list.
WIRE_WORD_ROWS = {
    "state": ("src/protocol/status.rs", "ProcessState"),
    "startup.state": ("src/protocol/status.rs", "StartupState"),
    "transition.phase": ("src/protocol/status.rs", "TransitionPhase"),
    "transition.state": ("src/protocol/status.rs", "TransitionState"),
    "approval.state": ("src/protocol/status.rs", "ApprovalState"),
    "hibernation.state": ("src/protocol/status.rs", "HibernationState"),
    "recovery.cause": ("src/protocol/status.rs", "RecoveryCause"),
    "recovery.action": ("src/protocol/status.rs", "RecoveryAction"),
    "availability": ("src/protocol/models.rs", "Availability"),
    "fit.verdict": ("src/protocol/models.rs", "FitVerdict"),
    "runtime_mode_profile": ("src/protocol/models.rs", "RuntimeModeProfile"),
}
WIRE_WORDS_HEADING = "## Status and model documents"


def wire_enum_words(source):
    """{enum name: [wire words]} for each `wire_enum! { Name { Variant = "word", .. } }` in `source`."""
    return {
        name: re.findall(r'\b\w+\s*=\s*"([^"]+)"', body)
        for name, body in re.findall(r"^    (\w+) \{\n(.*?)^    \}", source, re.M | re.S)
    }


def closed_set_rows(text):
    """{key: set of words} for the rows of the closed-sets table; `null` is no word of the enum."""
    rows = {}
    for line in section_lines(text, WIRE_WORDS_HEADING) or []:
        cells = [cell.strip() for cell in line.strip().strip("|").split("|")]
        if not line.lstrip().startswith("|") or len(cells) < 2 or not re.search(r"`", cells[0]):
            continue
        key = re.findall(r"`([^`]+)`", cells[0])[-1]
        rows[key] = set(re.findall(r"`([^`]+)`", cells[1])) - {"null"}
    return rows


def wire_word_problems(text, enums):
    """The rows of the closed-sets table in `text` that differ from `enums`, {key: set of words}."""
    rows, problems = closed_set_rows(text), []
    for key, words in sorted(enums.items()):
        if key not in rows:
            problems.append(f"`{key}`: no row in the closed-sets table")
        elif rows[key] != words:
            problems.append(
                f"`{key}`: the table lacks {sorted(words - rows[key])} and has the extra {sorted(rows[key] - words)}"
            )
    return problems


def wire_enums_by_row():
    """{row key: set of words} read from the enums of WIRE_WORD_ROWS."""
    found = {}
    for key, (relative, name) in WIRE_WORD_ROWS.items():
        words = wire_enum_words((ROOT / relative).read_text(encoding="utf-8")).get(name)
        if words is None:
            raise AssertionError(f"wire_enum {name} is gone from {relative}: update WIRE_WORD_ROWS")
        found[key] = set(words)
    return found


# --- Check c: Markdown links ----------------------------------------------------------------

FENCE = re.compile(r"^\s*(```|~~~)")
INLINE_CODE = re.compile(r"(`+)[^`\n]*?\1")
INLINE_LINK = re.compile(r"!?\[[^\]]*\]\(\s*(<[^>]*>|[^)\s]+)(?:\s+\"[^\"]*\")?\s*\)")
REFERENCE_DEFINITION = re.compile(r"^ {0,3}\[[^\]]+\]:\s*(<[^>]*>|\S+)")
HEADING = re.compile(r"^ {0,3}#{1,6}[ \t]+(.*?)[ \t]*#*[ \t]*$")


def markdown_files():
    names = ["README.md", "AGENTS.md", "examples/README.md", "patches/README.md"]
    paths = [ROOT / name for name in names]
    paths += sorted((ROOT / "docs").rglob("*.md"))
    return paths


def prose_lines(text):
    """The lines outside fenced code blocks."""
    fenced = False
    for line in text.splitlines():
        if FENCE.match(line):
            fenced = not fenced
            continue
        if not fenced:
            yield line


def code_fragments(text):
    """What `text` shows as code: each line of a fenced block and each inline span."""
    parts, fenced = [], False
    for line in text.splitlines():
        if FENCE.match(line):
            fenced = not fenced
        elif fenced:
            parts.append(line)
        else:
            parts += [match.group(0).strip("`") for match in INLINE_CODE.finditer(line)]
    return parts


def code_text(text):
    return "\n".join(code_fragments(text))


def link_targets(text):
    for line in prose_lines(text):
        line = INLINE_CODE.sub("", line)
        targets = INLINE_LINK.findall(line)
        reference = REFERENCE_DEFINITION.match(line)
        if reference:
            targets.append(reference.group(1))
        for target in targets:
            yield target[1:-1] if target.startswith("<") else target


def github_slug(heading):
    text = re.sub(r"!?\[([^\]]*)\]\([^)]*\)", r"\1", heading)
    text = re.sub(r"[`*~]", "", text).strip().lower()
    return re.sub(r"[^\w\- ]", "", text).replace(" ", "-")


def anchors_of(text):
    seen, anchors = {}, set()
    for line in prose_lines(text):
        match = HEADING.match(line)
        if not match:
            continue
        slug = github_slug(match.group(1))
        count = seen.get(slug, 0)
        seen[slug] = count + 1
        anchors.add(slug if count == 0 else f"{slug}-{count}")
    return anchors


def broken_links(path, root=ROOT):
    """`path: target` for each relative link or anchor in `path` that does not resolve."""
    text = path.read_text(encoding="utf-8")
    shown = path.relative_to(root).as_posix()
    broken = []
    for target in link_targets(text):
        parts = urlsplit(target)
        if parts.scheme or parts.netloc:
            continue
        relative = unquote(parts.path)
        if not relative:
            resolved = path
        elif relative.startswith("/"):
            resolved = root / relative.lstrip("/")
        else:
            resolved = path.parent / relative
        if not resolved.exists():
            broken.append(f"{shown}: {target} (no such file)")
            continue
        fragment = unquote(parts.fragment).lower()
        if fragment and resolved.suffix == ".md" and fragment not in anchors_of(resolved.read_text(encoding="utf-8")):
            broken.append(f"{shown}: {target} (no such heading)")
    return broken


# --- Check d: ib subcommands ----------------------------------------------------------------

HELP_SOURCE = "src/cli/help.rs"
HELP_COMMAND = re.compile(r"^\s+ib\s+([a-z][a-z-]*)\b", re.M)


def help_text():
    source = (ROOT / HELP_SOURCE).read_text(encoding="utf-8")
    start = source.index("HELP_TEXT")
    return source[start : source.index('";', start)]


def help_subcommands():
    return sorted(set(HELP_COMMAND.findall(help_text())))


def mentioned_as_code(word, code):
    return re.search(rf"(?<![\w-]){re.escape(word)}(?![\w-])", code) is not None


def names_command(word, text):
    """Whether `text` uses `word` as an `ib` command, not merely as a word.

    That is: a code span or code line that runs `ib` or the launcher with it (`ib status`,
    `ib --config PATH doctor`, `start-inference-brain.sh daemon`), or a code span that starts with
    it in the first cell of a table row (a command table).
    """
    runs = re.compile(
        rf"(?:(?<![\w-])ib|\.sh)\s+(?:\[?--[\w-]+(?:[ =][^\s\]]+)?\]?\s+)*{re.escape(word)}(?![\w-])"
    )
    if any(runs.search(fragment) for fragment in code_fragments(text)):
        return True
    for line in text.splitlines():
        cells = line.strip().split("|")
        if line.lstrip().startswith("|") and len(cells) > 2:
            if any(span.split()[:1] == [word] for span in re.findall(r"`([^`]*)`", cells[1])):
                return True
    return False


# --- Check e: architecture.md ---------------------------------------------------------------

ARCHITECTURE = ROOT / "docs" / "architecture.md"
MODULE_DECLARATION = re.compile(r"^(?:pub(?:\(crate\))?\s+)?mod (\w+);", re.M)
# Declared in lib.rs for tests only (`#[cfg(test)]`): not a module of the product.
TEST_ONLY_MODULES = {"test_ports", "testkit"}


def top_level_modules():
    source = (ROOT / "src" / "lib.rs").read_text(encoding="utf-8")
    return sorted(set(MODULE_DECLARATION.findall(source)) - TEST_ONLY_MODULES)


# A row of the module table: `| L3 | `readiness` | purpose |`; `none` is a module outside the
# layer graph (there is none since the egui `gui` module is gone, task T23).
LAYER_ROW = re.compile(r"^\| (L\d|none) \| `(\w+)` \|", re.M)
ARCHITECTURE_TEST = ROOT / "tests" / "test_architecture.py"


def layer_rows(text):
    """(module, layer) for each row of the module table in `text`; the layer is a number or None."""
    return [(module, None if layer == "none" else int(layer[1:])) for layer, module in LAYER_ROW.findall(text)]


def architecture_test_layers(source):
    """module -> layer number from the `LAYERS` list of `tests/test_architecture.py`, read without
    importing it."""
    for node in ast.parse(source).body:
        if isinstance(node, ast.Assign) and any(isinstance(t, ast.Name) and t.id == "LAYERS" for t in node.targets):
            return {module: number for number, layer in enumerate(ast.literal_eval(node.value)) for module in layer}
    raise AssertionError(f"LAYERS is gone from {ARCHITECTURE_TEST.name}: update architecture_test_layers")


def layer_mismatches(rows, layers, modules):
    """What is wrong with the table `rows` against `layers`: a module placed in another layer or
    in a layer it is not in, and a module of `modules` that `layers` knows but the table lacks."""
    problems = [
        f"{module}: the table says {'no layer' if layer is None else f'L{layer}'}, LAYERS says "
        f"{'no layer' if module not in layers else f'L{layers[module]}'}"
        for module, layer in rows
        if layers.get(module) != layer
    ]
    listed = {module for module, _ in rows}
    problems += [f"{module}: in LAYERS (L{layers[module]}) but not in the table" for module in modules if module in layers and module not in listed]
    return problems


# --- Check f: the configuration reference --------------------------------------------------
#
# The check reads the keys and whether each is required from the parser's own `Deserialize`
# structs and compares them with the tables of docs/configuration.md. It follows `serde(rename)`,
# `serde(alias)`, `serde(skip)` and `serde(flatten)` on a field, finds the structs nested under a
# root by the types of its fields, and refuses what it cannot follow (`rename_all`, a flatten of
# a map). It does not check the defaults, the types, the values an enum accepts (backend kinds,
# `routing_status`, ...) or what a key does; those stay the reviewer's.

CONFIGURATION = ROOT / "docs" / "configuration.md"

# Where the `Deserialize` structs of the settings files live. A struct is found by name here, so a
# new nested struct in any of these files is seen without being listed.
PARSER_FILES = [
    "src/config/*.rs",
    "src/host_config.rs",
    "src/app/config.rs",
    "src/product/recipes/tuning/*.rs",
    "src/product/pairs/*.rs",
    "src/desktop/prefs.rs",
]
# The struct each settings file starts from.
SCHEMA_ROOTS = ["RawConfig", "RawLocalConfig", "AppConfig", "Recipe", "CandidatesFile", "UiPrefs"]
# The heading of docs/configuration.md that holds the table of each path (`Root.field.field`), or
# None for a struct with no table of keys. A struct found under a path missing here fails the
# check; so does a path here that the parser no longer has. Paths that share a heading share its
# table.
TABLE_HEADINGS = {
    "RawConfig": "### Top-level tables",
    "RawConfig.settings": "### `[settings]`",
    "RawConfig.settings.pre_start_hooks": "### Pre-start hooks",
    "RawConfig.backends": "### `[backends.<id>]`",
    "RawConfig.presets": "### `[presets.<name>]`",
    "RawConfig.roles": "### `[roles.<name>]`",
    "RawConfig.runtime_mode_profiles": "### `[runtime_mode_profiles.<name>]`",
    "RawConfig.runtime_mode_profiles.modes": "#### `[[runtime_mode_profiles.<name>.modes]]`",
    "RawConfig.models": "### `[[models]]`",
    "RawConfig.models.source": "### `[models.source]`",
    "RawConfig.models.archive": "### `[models.archive]`",
    "RawConfig.models.profile": "### `[models.profile]`",
    "RawConfig.models.profile.placement": "#### `[models.profile.placement]`",
    "RawConfig.models.profile.speculative": "#### `[models.profile.speculative]`",
    "RawConfig.models.profile.reasoning": "#### `[models.profile.reasoning]`",
    "RawConfig.models.profile.sampling": "#### `[models.profile.sampling]`",
    "RawConfig.models.profile.vision": "#### `[models.profile.vision]`",
    "RawConfig.models.profile.rope": "#### `[models.profile.rope]`",
    "RawLocalConfig": None,
    "RawLocalConfig.settings": "### The local overlay",
    "RawLocalConfig.backends": "### The local overlay",
    "AppConfig": "### `app.toml`",
    # A tuning recipe file (`recipes/*.toml`): the root and every table under it. The upstream
    # fallback of a `[[requires]]` mark is the shape of `[recipes.knobs]`, so it shares that table.
    "Recipe": "### `recipes/*.toml`",
    "Recipe.model": "### `[recipes.model]`",
    "Recipe.engine": "### `[recipes.engine]`",
    "Recipe.knobs": "### `[recipes.knobs]`",
    "Recipe.provenance": "### `[recipes.provenance]`",
    "Recipe.throughput": "### `[recipes.throughput]`",
    "Recipe.requires": "### `[recipes.requires]`",
    "Recipe.requires.upstream_fallback": "### `[recipes.knobs]`",
    # A candidates file of the pair recommendation (`pairs/candidates.toml`, `<data root>/pairs/*.toml`).
    "CandidatesFile": "### `pairs/*.toml`",
    "CandidatesFile.candidate": "### `[candidate]`",
    "CandidatesFile.candidate.model": "### `[candidate.model]`",
    "CandidatesFile.candidate.projector": "### `[candidate.projector]`",
    "CandidatesFile.candidate.header": "### `[candidate.header]`",
    "CandidatesFile.candidate.extra": "### `[candidate.extra]`",
    "CandidatesFile.candidate.prepare": "### `[candidate.prepare]`",
    "CandidatesFile.candidate.floor": "### `[candidate.floor]`",
    "CandidatesFile.candidate.low_ram": "### `[candidate.low_ram]`",
    "CandidatesFile.candidate.curated": "### `[candidate.curated]`",
    "UiPrefs": "### `ui.toml`",
}
TUI_SETTINGS_HEADING = "### `tui.toml`"
TUI_CONFIG = "src/tui/cockpit/config.rs"
TUI_COLORS = "src/tui/cockpit/colors.rs"
STRUCT_DECLARATION = r"^(?:pub(?:\([a-z]+\))?[ \t]+)?struct {}[ \t]*\{{"


def rust_struct(source, name):
    """(attributes above the struct, body between its braces) of `struct name` in `source`."""
    start = re.search(STRUCT_DECLARATION.format(name), source, re.M)
    if start is None:
        raise AssertionError(f"struct {name} is gone: update SCHEMA_ROOTS or TABLE_HEADINGS in tests/test_docs_drift.py")
    above = []
    for line in reversed(source[: start.start()].splitlines()):
        if line.lstrip().startswith(("#[", "///")):
            above.append(line.strip())
        else:
            break
    end = re.compile(r"^\}", re.M).search(source, start.end())
    return above, source[start.end() : end.start() if end else len(source)]


def serde_options(attributes):
    """The text inside every `#[serde(..)]` of the attribute lines."""
    found = (re.search(r"#\[serde\((.*)\)\]", line) for line in attributes)
    return " ".join(match.group(1) for match in found if match)


def struct_fields(source, name):
    """(struct-level serde options, [(field, type, field-level serde options)]) of `struct name`."""
    above, body = rust_struct(source, name)
    fields, attributes = [], []
    for line in body.splitlines():
        line = line.strip()
        if line.startswith("#["):
            attributes.append(line)
        elif line.startswith("//") or not line:
            continue
        else:
            field = re.match(r"(?:pub(?:\([a-z]+\))?\s+)?(\w+)\s*:\s*(.+?),?$", line)
            if field is None:
                raise AssertionError(f"struct {name}: cannot read the field in `{line}`")
            fields.append((field.group(1), field.group(2), serde_options(attributes)))
            attributes = []
    return serde_options(above), fields


def struct_schema(registry, name, stack=()):
    """What the parser accepts for `struct name`: {"keys": {key: required}, "nested": {key: struct},
    "flattened": [(field, struct)], "strict": whether it carries deny_unknown_fields}.

    A key is the field's name, or its `serde(rename)`; each `serde(alias)` is a further key, never
    required. A key is optional when its type is an `Option`, when it has `serde(default..)` or when
    the struct does. A flattened struct adds its keys to this one. `registry` maps the name of each
    `Deserialize` struct to the source that declares it."""
    if name in stack:
        raise AssertionError(f"struct {name} contains itself")
    options, fields = struct_fields(registry[name], name)
    if "rename_all" in options:
        raise AssertionError(f"struct {name}: serde(rename_all) is not followed; extend struct_schema")
    everything_optional = re.search(r"\bdefault\b", options) is not None
    schema = {"keys": {}, "nested": {}, "flattened": [], "strict": "deny_unknown_fields" in options}
    for field, kind, field_options in fields:
        if re.search(r"\bskip(?:_deserializing)?\b", field_options):
            continue
        optional = everything_optional or kind.startswith("Option<") or re.search(r"\bdefault\b", field_options)
        known = [word for word in re.findall(r"\b[A-Z]\w*", kind) if word in registry]
        if re.search(r"\bflatten\b", field_options):
            if not known:
                raise AssertionError(
                    f"struct {name}: serde(flatten) of `{field}: {kind}` accepts any key; list its keys by hand "
                    "and extend struct_schema"
                )
            inner = struct_schema(registry, known[0], stack + (name,))
            schema["keys"].update({key: required and not optional for key, required in inner["keys"].items()})
            schema["nested"].update(inner["nested"])
            schema["flattened"] += [(field, known[0])] + inner["flattened"]
            continue
        renamed = re.search(r'\brename\s*=\s*"([^"]+)"', field_options) or re.search(
            r'\brename\s*\([^)]*\bdeserialize\s*=\s*"([^"]+)"', field_options
        )
        key = renamed.group(1) if renamed else field
        schema["keys"][key] = not optional
        for alias in re.findall(r'\balias\s*=\s*"([^"]+)"', field_options):
            schema["keys"][alias] = False
        if known:
            schema["nested"][key] = known[0]
    return schema


def parser_registry():
    """{struct name: source} for every `Deserialize` struct in PARSER_FILES."""
    registry = {}
    for pattern in PARSER_FILES:
        for path in sorted(ROOT.glob(pattern)):
            if path.stem.endswith("tests"):
                continue
            source = path.read_text(encoding="utf-8")
            for name in re.findall(STRUCT_DECLARATION.format(r"(\w+)"), source, re.M):
                if any("Deserialize" in line for line in rust_struct(source, name)[0]):
                    registry.setdefault(name, source)
    return registry


def schema_tree(registry, root):
    """[(path, struct name, schema)] for `root` and every struct nested under it, found through the
    types of the fields. A path is `Root.key.key`."""
    found = []

    def visit(name, path, depth):
        if depth > 8:
            raise AssertionError(f"{path}: nested too deep")
        schema = struct_schema(registry, name)
        found.append((path, name, schema))
        for key, inner in schema["nested"].items():
            visit(inner, f"{path}.{key}", depth + 1)

    visit(root, root, 0)
    return found


def section_lines(text, heading):
    """The prose lines under the heading line `heading`, up to the next heading."""
    lines, inside = [], False
    for line in prose_lines(text):
        if line.strip() == heading:
            inside = True
        elif inside and HEADING.match(line):
            break
        elif inside:
            lines.append(line)
    return lines if inside else None


def table_rows(lines):
    """{key: required cell} for the table rows whose first cell is a code span: `key`."""
    rows = {}
    for line in lines:
        cells = [cell.strip() for cell in line.strip().strip("|").split("|")]
        key = re.fullmatch(r"`([^`]+)`", cells[0]) if line.lstrip().startswith("|") and len(cells) >= 3 else None
        if key:
            rows[key.group(1)] = cells[2].lower()
    return rows


def schema_problems(text, tables):
    """What is wrong with the reference in `text` against `tables`, a list of (heading, {key:
    required})."""
    problems = []
    for heading, expected in tables:
        lines = section_lines(text, heading)
        if lines is None:
            problems.append(f"{heading}: no such section in docs/configuration.md")
            continue
        rows = table_rows(lines)
        for key, required in sorted(expected.items()):
            if key not in rows:
                problems.append(f"{heading}: no row for `{key}`")
            elif rows[key] != ("yes" if required else "no"):
                problems.append(
                    f"{heading}: `{key}` is {'required' if required else 'optional'} in the parser, "
                    f"the Required column says {rows[key]!r}"
                )
        problems += [f"{heading}: row `{key}` names no key the parser accepts" for key in sorted(rows.keys() - expected.keys())]
    return problems


def parser_tables(registry):
    """(tables, problems): (heading, {key: required}) for each table of the reference, read from the
    parser's structs, and what is wrong with TABLE_HEADINGS against them."""
    grouped, problems, walked = {}, [], set()
    for root in SCHEMA_ROOTS:
        for path, name, schema in schema_tree(registry, root):
            walked.add(path)
            if path not in TABLE_HEADINGS:
                problems.append(f"{path} ({name}) has no table: add its heading to TABLE_HEADINGS and its table to docs/configuration.md")
            elif TABLE_HEADINGS[path] is not None:
                grouped.setdefault(TABLE_HEADINGS[path], {}).update(schema["keys"])
    problems += [f"TABLE_HEADINGS names {path}, which the parser no longer has" for path in sorted(TABLE_HEADINGS.keys() - walked)]
    return list(grouped.items()), problems


def lax_problems_of(registry, root):
    """`lax_tables` for a single root, for the tests of the check itself."""
    saved = SCHEMA_ROOTS[:]
    try:
        SCHEMA_ROOTS[:] = [root]
        return lax_tables(registry)
    finally:
        SCHEMA_ROOTS[:] = saved


# A settings file whose parser is allowed to ignore a key it does not know, and why. Every other
# root must reject unknown keys, because a typo in a contract the product owns is a silent
# behaviour change. `ui.toml` is the window's own state, written by a program that may be newer
# than the one reading it, so a key it does not know is a fact about the future, not a refusal.
TOLERANT_ROOTS = {"UiPrefs": "ui.toml is written by a newer build on purpose (AD-7)"}


def lax_tables(registry):
    """What breaks 'unknown keys are rejected' among the structs under SCHEMA_ROOTS."""
    problems = []
    for root in SCHEMA_ROOTS:
        if root in TOLERANT_ROOTS:
            continue
        for path, name, schema in schema_tree(registry, root):
            if schema["flattened"]:
                fields = ", ".join(field for field, _ in schema["flattened"])
                problems.append(
                    f"{path} ({name}) flattens {fields}: serde cannot reject an unknown key through a flatten"
                )
            elif not schema["strict"]:
                problems.append(f"{path} ({name}) lacks deny_unknown_fields")
    return problems


def tui_settings_keys():
    """The dotted keys `tui.toml` reads, found in the cockpit's own reading code: the
    `get("table")?.get("key")` pairs and the `[colors]` slot names."""
    config = (ROOT / TUI_CONFIG).read_text(encoding="utf-8")
    keys = {f"{table}.{key}" for table, key in re.findall(r'\.get\("(\w+)"\)\??\s*\.get\("(\w+)"\)', config)}
    if '("mode", toml::Value::String' in config:
        keys.add("colors.mode")
    slot_key = function_body((ROOT / TUI_COLORS).read_text(encoding="utf-8"), "key")
    if slot_key is None:
        raise AssertionError(f"fn key is gone from {TUI_COLORS}: update tui_settings_keys")
    keys.update(f"colors.{key}" for key in re.findall(r'=> "(\w+)",', slot_key))
    return keys


# --- Facts that were once documented wrongly -------------------------------------------------

STARTER_CATALOG = ROOT / "inference-brain.models.toml"
CLI_SOURCE = "src/cli/mod.rs"
CLI_DISPATCH_FUNCTIONS = ["run", "run_cli_command", "control_read_path"]
# The only production files that name `--socket`: the daemon parses it; the launcher of the
# daemon passes it on. A control command that parsed it too would need the docs changed.
SOCKET_OPTION_FILES = {"src/daemon/options.rs", "src/daemon_launch.rs"}


def catalog_files():
    return [STARTER_CATALOG, *sorted((ROOT / "examples").glob("*.models.toml"))]


def load_catalog(path):
    return tomllib.loads(path.read_text(encoding="utf-8"))


def launcher_preset_names():
    """The names after `starter catalog has:` in the launcher's `--preset` usage line."""
    usage = (ROOT / "start-inference-brain.sh").read_text(encoding="utf-8")
    match = re.search(r"--preset NAME\s.*\(the starter catalog has: ([^)]*)\)", usage)
    return None if match is None else [name.strip() for name in match.group(1).split(",")]


def dispatcher_words():
    """(command words, option words) the `ib` dispatcher in src/cli/mod.rs matches on."""
    source = (ROOT / CLI_SOURCE).read_text(encoding="utf-8")
    commands, options = set(), set()
    for name in CLI_DISPATCH_FUNCTIONS:
        body = function_body(source, name)
        if body is None:
            raise AssertionError(f"fn {name} is gone from {CLI_SOURCE}: update CLI_DISPATCH_FUNCTIONS")
        for word in re.findall(r'"([a-z][a-z-]*)"', body):
            commands.add(word)
        if name == "run":
            options.update(re.findall(r'"(--[a-z][a-z-]*)"', body))
    return commands, options


def production_sources_naming(literal):
    found = set()
    for path in source_files():
        relative = path.relative_to(ROOT).as_posix()
        if path.suffix == ".rs" and "tests" not in relative and f'"{literal}"' in path.read_text(encoding="utf-8"):
            found.add(relative)
    return found


# --- Tests ----------------------------------------------------------------------------------


class EnvironmentVariableTests(unittest.TestCase):
    def test_every_variable_the_code_reads_is_documented(self):
        text = docs_text()
        missing = [
            f"{name} (read in {where})"
            for name, where in sorted(env_names_read_by_code().items())
            if name not in TEST_ONLY_ENV and not documented(name, text)
        ]
        self.assertEqual(
            missing, [], "name these under docs/ (docs/configuration.md has the table), or add them to TEST_ONLY_ENV"
        )

    def test_test_only_entries_are_still_read_and_still_undocumented(self):
        read, text = env_names_read_by_code(), docs_text()
        stale = [name for name in TEST_ONLY_ENV if name not in read]
        self.assertEqual(stale, [], "no longer read anywhere: remove from TEST_ONLY_ENV")
        public = [name for name in TEST_ONLY_ENV if documented(name, text)]
        self.assertEqual(public, [], "documented, so not test-only: remove from TEST_ONLY_ENV")


class RouteTests(unittest.TestCase):
    def test_every_handled_route_is_in_the_control_api_reference(self):
        text = (ROOT / "docs" / "control-api.md").read_text(encoding="utf-8")
        missing = [
            f"{route} (handled in {where})"
            for route, where in sorted(handled_routes().items())
            if not route_documented(route, text)
        ]
        self.assertEqual(missing, [], "document these in docs/control-api.md")

    def test_the_routes_served_through_published_field_are_scanned(self):
        """`ControlPlane::read` answers eight routes through `published_field`, not in its own body."""
        source = (ROOT / "src" / "control_plane" / "mod.rs").read_text(encoding="utf-8")
        served = set(ROUTE_LITERAL.findall(function_body(source, "published_field")))
        self.assertGreaterEqual(len(served), 8, "published_field parse found too few routes")
        found = handled_routes()
        missing = sorted(route for route in served if found.get(route) != "src/control_plane/mod.rs::published_field")
        self.assertEqual(missing, [], "ROUTE_FUNCTIONS no longer reads these from published_field")


class WireWordTests(unittest.TestCase):
    def test_the_closed_sets_table_lists_the_words_of_the_wire_enums(self):
        enums = wire_enums_by_row()
        self.assertGreaterEqual(len(enums["hibernation.state"]), 9, "the wire_enum parse found too few words")
        self.assertEqual(
            wire_word_problems((ROOT / "docs" / "control-api.md").read_text(encoding="utf-8"), enums),
            [],
            "fix the closed-sets table in docs/control-api.md (or WIRE_WORD_ROWS when an enum moved)",
        )


class LinkTests(unittest.TestCase):
    def test_every_relative_link_and_anchor_resolves(self):
        missing_files = [path.relative_to(ROOT).as_posix() for path in markdown_files() if not path.is_file()]
        self.assertEqual(missing_files, [], "listed in markdown_files() but absent")
        broken = [problem for path in markdown_files() if path.is_file() for problem in broken_links(path)]
        self.assertEqual(broken, [])


class HelpTextTests(unittest.TestCase):
    def test_every_subcommand_in_the_help_text_is_in_a_doc(self):
        text = "\n".join(path.read_text(encoding="utf-8") for path in markdown_files() if path.is_file())
        commands = help_subcommands()
        self.assertGreater(len(commands), 10, "HELP_TEXT parse found too few commands")
        missing = [command for command in commands if not names_command(command, text)]
        self.assertEqual(
            missing,
            [],
            "show these as commands: `ib <name>` in code, or the first cell of a command table (docs/operation.md)",
        )


class DocumentedFactTests(unittest.TestCase):
    def test_every_catalog_row_names_its_adapter(self):
        """A row without `backend_kind` is typed from its display label (configuration.md)."""
        bare = [
            f"{path.relative_to(ROOT).as_posix()}: {row.get('key', '?')}"
            for path in catalog_files()
            for row in load_catalog(path).get("models", [])
            if "backend_kind" not in row
        ]
        self.assertEqual(bare, [], "add backend_kind to these rows")

    def test_launcher_usage_lists_the_presets_of_the_starter_catalog(self):
        stated = launcher_preset_names()
        self.assertIsNotNone(stated, "start-inference-brain.sh: the --preset usage line lost '(the starter catalog has: ...)'")
        self.assertEqual(sorted(stated), sorted(load_catalog(STARTER_CATALOG).get("presets", {})))

    def test_ib_help_lists_every_command_and_the_config_option_the_dispatcher_knows(self):
        text = help_text()
        commands, options = dispatcher_words()
        self.assertIn("--config", options, "the dispatcher no longer takes --config: update this test")
        missing = [word for word in sorted(commands | options) if not mentioned_as_code(word, text)]
        self.assertEqual(missing, [], f"add these to HELP_TEXT in {HELP_SOURCE}")

    def test_only_the_daemon_takes_the_socket_option(self):
        """configuration.md says control commands have no --socket option."""
        self.assertEqual(
            production_sources_naming("--socket"),
            SOCKET_OPTION_FILES,
            "a file gained or lost the --socket option: update docs/configuration.md (Command-line options) and SOCKET_OPTION_FILES",
        )


class ArchitectureTests(unittest.TestCase):
    def test_architecture_lists_every_top_level_module(self):
        self.assertTrue(ARCHITECTURE.is_file(), "docs/architecture.md is missing")
        code = code_text(ARCHITECTURE.read_text(encoding="utf-8"))
        missing = [module for module in top_level_modules() if not mentioned_as_code(module, code)]
        self.assertEqual(missing, [], "add these modules to docs/architecture.md (as code, e.g. `name`)")

    def test_the_module_table_gives_each_module_its_layer(self):
        rows = layer_rows(ARCHITECTURE.read_text(encoding="utf-8"))
        self.assertGreater(len(rows), 40, "the module table parse found too few rows")
        layers = architecture_test_layers(ARCHITECTURE_TEST.read_text(encoding="utf-8"))
        self.assertEqual(layer_mismatches(rows, layers, top_level_modules()), [], "fix the Layer column in docs/architecture.md")

    def test_the_module_list_is_read_from_lib_rs(self):
        modules = top_level_modules()
        self.assertIn("supervisor", modules)
        self.assertIn("backend_kind", modules)
        self.assertNotIn("testkit", modules)


class ConfigurationReferenceTests(unittest.TestCase):
    """docs/configuration.md lists every key the parsers accept, and says whether it is required."""

    def test_the_catalog_overlay_and_app_tables_match_the_parsers(self):
        tables, problems = parser_tables(parser_registry())
        self.assertEqual(problems, [], "register the struct in TABLE_HEADINGS (and document it), or drop the stale path")
        self.assertGreater(len(dict(tables)["### `[[models]]`"]), 25, "the RawModel parse found too few keys")
        self.assertEqual(
            schema_problems(CONFIGURATION.read_text(encoding="utf-8"), tables),
            [],
            "fix the tables of docs/configuration.md (Catalog reference, Tray app and dashboard settings)",
        )

    def test_tui_settings_match_the_reading_code(self):
        keys = tui_settings_keys()
        self.assertIn("cost.kwh_price_eur", keys)
        self.assertIn("view.comparison_pinned", keys)
        self.assertIn("colors.mode", keys)
        self.assertGreaterEqual(len(keys), 11, "the tui.toml scan found too few keys")
        problems = schema_problems(
            CONFIGURATION.read_text(encoding="utf-8"), [(TUI_SETTINGS_HEADING, {key: False for key in keys})]
        )
        self.assertEqual(problems, [], "fix the tui.toml table of docs/configuration.md")

    def test_every_table_the_reference_calls_strict_rejects_unknown_keys(self):
        self.assertEqual(
            lax_tables(parser_registry()),
            [],
            "these accept unknown keys: restore deny_unknown_fields, or fix 'Unknown keys are rejected'",
        )


class HelperTests(unittest.TestCase):
    """The scans above must find what they claim to; these pin their helpers on synthetic text."""

    def test_env_names_cover_literals_and_format_placeholders(self):
        rust = (
            'env::var_os("INFERENCE_BRAIN_SOCKET"); format!("INFERENCE_BRAIN_BACKEND_{}_PROGRAM", id);'
            ' format!("INFERENCE_BRAIN_BACKEND_{id}_RUNTIME_DIR")'
        )
        self.assertEqual(
            env_names_in(rust, ENV_LITERAL),
            {
                "INFERENCE_BRAIN_SOCKET",
                "INFERENCE_BRAIN_BACKEND_<ID>_PROGRAM",
                "INFERENCE_BRAIN_BACKEND_<ID>_RUNTIME_DIR",
            },
        )
        self.assertEqual(env_names_in('"INFERENCE_BRAIN_ is a prefix"', ENV_LITERAL), set())
        shell = 'dir=${INFERENCE_BRAIN_STATE_DIR:-x} # not INFERENCE_BRAIN_STATE_DIR_NOT'
        self.assertEqual(
            env_names_in(shell, ENV_BARE), {"INFERENCE_BRAIN_STATE_DIR", "INFERENCE_BRAIN_STATE_DIR_NOT"}
        )

    def test_a_name_is_documented_whole_or_through_a_template(self):
        text = "`INFERENCE_BRAIN_LOG_DIR` and `INFERENCE_BRAIN_BACKEND_<ID>_PROGRAM`"
        self.assertTrue(documented("INFERENCE_BRAIN_LOG_DIR", text))
        self.assertTrue(documented("INFERENCE_BRAIN_BACKEND_STRATA_PROGRAM", text))
        self.assertTrue(documented("INFERENCE_BRAIN_BACKEND_<ID>_PROGRAM", text))
        self.assertFalse(documented("INFERENCE_BRAIN_LOG", text))
        self.assertFalse(documented("INFERENCE_BRAIN_BACKEND_STRATA_RUNTIME_DIR", text))

    def test_wire_words_are_read_from_the_macro_and_compared_with_the_table(self):
        source = (
            "macro_rules! wire_enum {\n    (\n        $name:ident { $($variant:ident = $wire:literal),+ }\n    ) => {};\n}\n"
            'wire_enum! {\n    /// doc\n    Phase {\n        /// first\n        Idle = "idle",\n        Busy = "busy",\n    }\n}\n'
        )
        self.assertEqual(wire_enum_words(source), {"Phase": ["idle", "busy"]})
        text = "## Status and model documents\n\n| Field | Words |\n| --- | --- |\n| `phase` | `idle`, `gone` |\n| model row `kind` | `a`, or `null` |\n"
        self.assertEqual(closed_set_rows(text), {"phase": {"idle", "gone"}, "kind": {"a"}})
        self.assertEqual(
            wire_word_problems(text, {"phase": {"idle", "busy"}, "kind": {"a"}, "other": {"x"}}),
            [
                "`other`: no row in the closed-sets table",
                "`phase`: the table lacks ['busy'] and has the extra ['gone']",
            ],
        )

    def test_struct_schema_tells_required_from_optional_and_follows_renames_and_aliases(self):
        source = (
            "#[derive(Debug, serde::Deserialize)]\n#[serde(deny_unknown_fields)]\nstruct Raw {\n"
            "    name: String,\n    port: Option<Port>,\n    #[serde(default)]\n    hooks: Vec<Hook>,\n"
            '    #[serde(default = "fallback")]\n    tier: String,\n    /// doc\n    pub(crate) path: PathBuf,\n'
            '    #[serde(rename = "dir")]\n    directory: PathBuf,\n'
            '    #[serde(alias = "old", alias = "older")]\n    current: u8,\n'
            '    #[serde(rename(serialize = "s", deserialize = "r"))]\n    both: u8,\n'
            "    #[serde(skip)]\n    cache: u8,\n}\n"
            "#[derive(serde::Deserialize)]\n#[serde(default, deny_unknown_fields)]\nstruct App {\n    pub config: PathBuf,\n}\n"
            "#[derive(serde::Deserialize)]\nstruct Lax {\n    a: u8,\n}\n"
        )
        registry = {name: source for name in ("Raw", "App", "Lax")}
        schema = struct_schema(registry, "Raw")
        self.assertEqual(
            schema["keys"],
            {
                "name": True,
                "port": False,
                "hooks": False,
                "tier": False,
                "path": True,
                "dir": True,
                "current": True,
                "old": False,
                "older": False,
                "r": True,
            },
        )
        self.assertTrue(schema["strict"])
        self.assertEqual(struct_schema(registry, "App")["keys"], {"config": False})
        self.assertFalse(struct_schema(registry, "Lax")["strict"])
        self.assertEqual(lax_problems_of(registry, "Lax"), ["Lax (Lax) lacks deny_unknown_fields"])

    def test_nested_structs_are_found_through_field_types_and_need_a_table(self):
        source = (
            "#[derive(serde::Deserialize)]\n#[serde(deny_unknown_fields)]\nstruct Root {\n"
            "    items: Vec<Item>,\n    by_name: BTreeMap<String, Entry>,\n    limits: Option<Limits>,\n    port: Port,\n}\n"
            "#[derive(serde::Deserialize)]\n#[serde(deny_unknown_fields)]\nstruct Item {\n    inner: Entry,\n}\n"
            "#[derive(serde::Deserialize)]\n#[serde(deny_unknown_fields)]\nstruct Entry {\n    id: String,\n}\n"
            "#[derive(serde::Deserialize)]\n#[serde(deny_unknown_fields)]\nstruct Limits {\n    max: u8,\n}\n"
        )
        registry = {name: source for name in ("Root", "Item", "Entry", "Limits")}
        self.assertEqual(
            [(path, name) for path, name, _ in schema_tree(registry, "Root")],
            [
                ("Root", "Root"),
                ("Root.items", "Item"),
                ("Root.items.inner", "Entry"),
                ("Root.by_name", "Entry"),
                ("Root.limits", "Limits"),
            ],
        )

    def test_a_flattened_struct_adds_its_keys_and_defeats_the_strict_claim(self):
        source = (
            "#[derive(serde::Deserialize)]\nstruct Root {\n    name: String,\n    #[serde(flatten)]\n    extra: Extra,\n"
            "    #[serde(flatten)]\n    maybe: Option<Maybe>,\n}\n"
            "#[derive(serde::Deserialize)]\nstruct Extra {\n    colour: String,\n}\n"
            "#[derive(serde::Deserialize)]\nstruct Maybe {\n    size: u8,\n}\n"
            "#[derive(serde::Deserialize)]\nstruct Open {\n    #[serde(flatten)]\n    rest: HashMap<String, Value>,\n}\n"
            "#[derive(serde::Deserialize)]\n#[serde(rename_all = \"kebab-case\")]\nstruct Cased {\n    a_b: u8,\n}\n"
        )
        registry = {name: source for name in ("Root", "Extra", "Maybe", "Open", "Cased")}
        schema = struct_schema(registry, "Root")
        self.assertEqual(schema["keys"], {"name": True, "colour": True, "size": False})
        self.assertEqual(schema["flattened"], [("extra", "Extra"), ("maybe", "Maybe")])
        self.assertEqual(
            lax_problems_of(registry, "Root"),
            ["Root (Root) flattens extra, maybe: serde cannot reject an unknown key through a flatten"],
        )
        with self.assertRaisesRegex(AssertionError, "accepts any key"):
            struct_schema(registry, "Open")
        with self.assertRaisesRegex(AssertionError, "rename_all"):
            struct_schema(registry, "Cased")

    def test_unregistered_and_stale_table_headings_are_named(self):
        source = (
            "#[derive(serde::Deserialize)]\n#[serde(deny_unknown_fields)]\nstruct RawConfig {\n    extra: Option<Extra>,\n}\n"
            "#[derive(serde::Deserialize)]\n#[serde(deny_unknown_fields)]\nstruct Extra {\n    a: u8,\n}\n"
        )
        registry = {"RawConfig": source, "Extra": source}
        saved = SCHEMA_ROOTS[:]
        try:
            SCHEMA_ROOTS[:] = ["RawConfig"]
            _, problems = parser_tables(registry)
        finally:
            SCHEMA_ROOTS[:] = saved
        self.assertIn(
            "RawConfig.extra (Extra) has no table: add its heading to TABLE_HEADINGS and its table to docs/configuration.md",
            problems,
        )
        self.assertIn("TABLE_HEADINGS names RawConfig.settings, which the parser no longer has", problems)

    def test_the_reference_check_names_a_missing_stale_and_misjudged_key(self):
        text = (
            "## T\n\n### `[a]`\n\n| Key | Type | Required | Default | Meaning |\n| --- | --- | --- | --- | --- |\n"
            "| `one` | string | yes | none | x |\n| `two` | string | yes | none | x |\n| `gone` | string | no | none | x |\n\n"
            "```toml\n# a comment is not a heading\n```\n\n### `[b]`\n\n| `three` | x | no | x | x |\n"
        )
        tables = [("### `[a]`", {"one": True, "two": False, "four": False}), ("### `[c]`", {"five": True})]
        self.assertEqual(
            schema_problems(text, tables),
            [
                "### `[a]`: no row for `four`",
                "### `[a]`: `two` is optional in the parser, the Required column says 'yes'",
                "### `[a]`: row `gone` names no key the parser accepts",
                "### `[c]`: no such section in docs/configuration.md",
            ],
        )
        self.assertEqual(schema_problems(text, [("### `[a]`", {"one": True, "two": True, "gone": False})]), [])

    def test_function_body_stops_at_the_closing_brace_of_its_indent(self):
        source = "impl A {\n    pub fn read(&self) {\n        if x {\n            y\n        }\n    }\n\n    fn other() {}\n}\n"
        self.assertEqual(function_body(source, "read"), "    pub fn read(&self) {\n        if x {\n            y\n        }\n    }")
        self.assertIsNone(function_body(source, "missing"))

    def test_a_route_counts_only_as_a_whole_path(self):
        text = "`POST /context-probe/start` and `GET /dashboard?models_rev=N`"
        self.assertFalse(route_documented("/context-probe", text))
        self.assertTrue(route_documented("/context-probe/start", text))
        self.assertTrue(route_documented("/dashboard", text))

    def test_slugs_follow_github(self):
        self.assertEqual(github_slug("Model rows and parallel slots"), "model-rows-and-parallel-slots")
        self.assertEqual(github_slug("`/switch` and [links](x.md)!"), "switch-and-links")
        self.assertEqual(anchors_of("# A\n## A\n```\n# no\n```\n"), {"a", "a-1"})

    def test_links_skip_code_and_external_targets(self):
        text = (
            "[a](x.md) ![i](img.png \"t\") `[no](y.md)` [web](https://e.org/z) [b](<s p.md>)\n"
            "```\n[no](z.md)\n```\n[ref]: r.md\n"
        )
        self.assertEqual(list(link_targets(text)), ["x.md", "img.png", "https://e.org/z", "s p.md", "r.md"])

    def test_code_text_keeps_spans_and_blocks_only(self):
        text = "prose ib status `ib doctor` more\n```bash\nib stop\n```\n"
        code = code_text(text)
        self.assertTrue(mentioned_as_code("doctor", code))
        self.assertTrue(mentioned_as_code("stop", code))
        self.assertFalse(mentioned_as_code("status", code))
        self.assertFalse(mentioned_as_code("print-env", "ib --print-env"))

    def test_a_command_needs_a_command_context(self):
        prose = "`GET /status` and `status` and `stop` and ib status"
        self.assertFalse(names_command("status", prose))
        self.assertFalse(names_command("stop", prose))
        self.assertTrue(names_command("status", "```bash\n~/.local/bin/ib status\n```"))
        self.assertTrue(names_command("doctor", "run `ib --config PATH doctor` first"))
        self.assertTrue(names_command("daemon", "`./start-inference-brain.sh daemon --idle`"))
        self.assertFalse(names_command("print-env", "`./start-inference-brain.sh --print-env`"))
        self.assertTrue(names_command("stop", "| `stop` / `fallback` | Switch |"))
        self.assertTrue(names_command("launch", "| `launch [--preset NAME] <model>` | Run |"))
        self.assertFalse(names_command("stop", "| Variable | `stop` here is second |\n| --- | --- |"))

    def test_layer_mismatches_name_the_module_and_both_layers(self):
        table = "| L0 | `sync` | x |\n| L2 | `readiness` | x |\n| none | `gui` | x |\n| L1 | `ghost` | x |\n"
        rows = layer_rows(table)
        self.assertEqual(rows, [("sync", 0), ("readiness", 2), ("gui", None), ("ghost", 1)])
        layers = architecture_test_layers("A = 1\nLAYERS = [\n    {'sync', 'args'},  # L0\n    set(),\n    set(),\n    {'readiness'},\n]\n")
        self.assertEqual(layers, {"sync": 0, "args": 0, "readiness": 3})
        self.assertEqual(
            layer_mismatches(rows, layers, ["sync", "args", "readiness", "gui"]),
            [
                "readiness: the table says L2, LAYERS says L3",
                "ghost: the table says L1, LAYERS says no layer",
                "args: in LAYERS (L0) but not in the table",
            ],
        )

    def test_broken_links_name_the_missing_file_and_heading(self):
        with tempfile.TemporaryDirectory(prefix="inference-docs-drift-") as directory:
            root = Path(directory)
            (root / "a.md").write_text("# Title\n[ok](b.md#top) [gone](c.md) [bad](b.md#nope) [self](#title)\n")
            (root / "b.md").write_text("# Top\n")
            self.assertEqual(
                broken_links(root / "a.md", root),
                ["a.md: c.md (no such file)", "a.md: b.md#nope (no such heading)"],
            )


if __name__ == "__main__":
    unittest.main()
