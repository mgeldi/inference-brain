"""Architecture test: the crate's modules form layers, and layers have no cycles.

Every `crate::<module>` path in non-test Rust code is an edge from the module that contains
it (the first path component under `src/`) to `<module>`. Four checks run on those edges:

1. no strongly connected component with more than one module (no dependency cycle);
2. an edge may only go to the same or a lower layer of `LAYERS`, and every module appears
   in exactly one layer (names in `LAYERS` that have no module yet are ignored);
3. `crate::<name>` where `<name>` is not a module is a reach-up into the crate root;
4. `BASELINE` lists the edges that violate 1 to 3 and are tolerated. It is empty: any cycle,
   upward edge or crate-root reach-up fails, and `test_baseline_is_empty` keeps it that way. A
   listed edge that no longer violates would fail as a stale entry.

Comments, strings and `#[cfg(test)]` / `#[cfg(all(test, ..))]` items are stripped before the
paths are read, so test code may reach anywhere. `super::` and glob imports are not seen.

Run alone: `python3 -B -m unittest tests.test_architecture`.
"""

import re
import tempfile
import unittest
from collections import defaultdict
from dataclasses import dataclass
from pathlib import Path
from unittest import mock

ROOT = Path(__file__).resolve().parents[1]

# Lowest layer first. An edge may go to the same layer or a lower one, never a higher one.
# The layers are the intended architecture, not the minimum the edges need. To place a module
# one layer higher than it is now, write a one-line comment beside its name that justifies the
# move from its real edges; an upward edge alone is no reason.
LAYERS = [
    # L0: foundations. Nothing here may use a module of a higher layer.
    {
        "file_memo", "sync", "clock", "args", "ident", "human", "units", "identity", "platform",
        "backend_kind", "http_lite", "backend_http", "control_error",
        "performance", "telemetry", "telemetry_history", "request_history", "host_power",
        "credentials", "daemon_launch", "model_file",
        # The preflight's figure object: serde only, and `telemetry` (L0) writes it on an event,
        # so it cannot sit with the other reply types in `protocol`.
        "preflight_facts",
    },
    # L1: catalog, launch description and small state files.
    {
        "launch", "config", "host_config", "config_edit", "profile_edit", "runtime_modes",
        "model_slots", "electricity", "raw_logs", "gpu_lease", "hibernation_policy",
        "control_http", "last_model", "protocol",
    },
    # L2: backends and the services built on the catalog and launch types.
    {
        "backends", "launcher", "model_profile", "model_history", "active_energy", "energy",
        "doctor", "gpu", "host_performance", "process_lifecycle", "backend_shutdown",
        "pre_start_hook", "prompt_cache", "cache_writeback", "conversation_cache",
        "hibernation",
    },
    # L3: startup readiness and the public inference port.
    {"readiness", "inference_gateway"},
    # L4: the model lifecycle owner, which also implements the gateway's host trait.
    {"supervisor"},
    # L5: the context-size probe, which restarts models through the supervisor.
    {"context_probe"},
    # L6: the serial command worker and published snapshots.
    {"control_plane"},
    # L7: the control API routes.
    {"control_protocol"},
    # L8: the daemon runtime.
    {"daemon"},
    # L9: front ends, the command line and the desktop shell's core.
    {"app", "tui", "product", "cli", "desktop"},
]

# Edges (from, to) that break checks 1 to 3 and are tolerated. There are none; do not add one,
# fix the dependency (see FIX_HINT).
BASELINE: frozenset[tuple[str, str]] = frozenset()

# Files that are not part of the production module graph, and the directories holding them.
EXCLUDED_FILES = {"main.rs", "lib.rs", "tests.rs", "test_ports.rs"}
EXCLUDED_DIRS = {"tests", "testkit", "bin"}

# Root files that another module pulls in with `include!`; their code belongs to that module.
# There are none: `include!` is not used for non-generated code, so do not add one.
INCLUDED_INTO: dict[str, str] = {}

ITEM_KEYWORDS = {
    "fn", "const", "static", "struct", "enum", "impl", "trait", "mod", "type", "union",
    "unsafe", "async", "extern", "use", "macro_rules", "default",
}


def blanked(span: str) -> str:
    """`span` with every character but the newlines replaced by a space."""
    return re.sub(r"[^\n]", " ", span)


TOKEN = re.compile(r"""//|/\*|(?<!\w)[bc]?r(#*)"|"|'""")


def strip_comments_and_strings(text: str, keep_strings: bool = False) -> str:
    """Blank out comments, string literals and char literals, keeping every newline.

    With `keep_strings` the string literals stay as they are (a `//` or `/*` inside one is not a
    comment either way); comments and char literals are blanked as before.
    """
    pieces, kept, i = [], 0, 0
    while (token := TOKEN.search(text, i)) is not None:
        start, mark = token.start(), token.group(0)
        if mark == "//":
            end = text.find("\n", start)
            end = len(text) if end < 0 else end
        elif mark == "/*":
            depth, end = 1, start + 2
            while end < len(text) and depth:
                if text.startswith("/*", end):
                    depth, end = depth + 1, end + 2
                elif text.startswith("*/", end):
                    depth, end = depth - 1, end + 2
                else:
                    end += 1
        elif mark == '"':
            end = start + 1
            while end < len(text) and text[end] != '"':
                end += 2 if text[end] == "\\" else 1
            end += 1
        elif mark == "'":
            if text.startswith("\\", start + 1):
                end = text.find("'", start + 3) + 1
            elif text.startswith("'", start + 2):
                end = start + 3
            else:
                i = start + 1  # a lifetime
                continue
        else:  # a raw string: r"..", r#".."#, br".."
            closing = '"' + token.group(1)
            end = text.find(closing, token.end())
            end = len(text) if end < 0 else end + len(closing)
        end = max(end, start + 1)  # an unterminated literal cannot stall the scan
        if keep_strings and mark not in ("//", "/*", "'"):
            i = end  # a string literal: left in place, the copy point stays where it was
            continue
        pieces += [text[kept:start], blanked(text[start:end])]
        kept = i = end
    return "".join(pieces) + text[kept:]


def matching(text: str, open_at: int) -> int:
    """Index of the bracket that closes the one at `open_at`; len(text) when unbalanced."""
    opener = text[open_at]
    closer = {"(": ")", "[": "]", "{": "}"}[opener]
    depth = 0
    for index in range(open_at, len(text)):
        if text[index] == opener:
            depth += 1
        elif text[index] == closer:
            depth -= 1
            if depth == 0:
                return index
    return len(text)


def split_top_level(text: str) -> list[tuple[int, str]]:
    """(offset, part) of `text` split at the commas outside brackets and braces."""
    parts, depth, start = [], 0, 0
    for index, char in enumerate(text):
        if char in "([{":
            depth += 1
        elif char in ")]}":
            depth -= 1
        elif char == "," and depth == 0:
            parts.append((start, text[start:index]))
            start = index + 1
    parts.append((start, text[start:]))
    return [(offset, part) for offset, part in parts if part.strip()]


def is_test_only(predicate: str) -> bool:
    """Whether a `cfg(..)` predicate is false in every non-test build."""
    predicate = predicate.strip()
    call = re.fullmatch(r"(all|any|not)\s*\((.*)\)", predicate, re.DOTALL)
    if call is None:
        return predicate == "test"
    parts = [is_test_only(part) for _, part in split_top_level(call.group(2))]
    if call.group(1) == "all":
        return any(parts)
    if call.group(1) == "any":
        return bool(parts) and all(parts)
    return False


def skip_attributes(text: str, index: int) -> int:
    """Index of the first character after whitespace and any `#[..]` attributes."""
    while True:
        while index < len(text) and text[index].isspace():
            index += 1
        if text.startswith("#", index) and text[index + 1 :].lstrip().startswith("["):
            index = matching(text, text.index("[", index)) + 1
        else:
            return index


ITEM_HEAD = re.compile(r"(?:pub\s*(?:\([^)]*\)\s*)?)?(\w+)")


def item_end(text: str, start: int) -> int:
    """End of the item, field or statement that begins at `start`, found by bracket matching."""
    index = skip_attributes(text, start)
    head = ITEM_HEAD.match(text, index)
    keyword = head.group(1) if head else ""
    is_item = keyword in ITEM_KEYWORDS
    depth = 0
    while index < len(text):
        char = text[index]
        if char in "([":
            depth += 1
        elif char in ")]":
            depth -= 1
        elif char == "{":
            end = matching(text, index)
            if depth == 0 and keyword != "use":
                return end + 1
            index = end
        elif char == "}":
            return index
        elif char == ";" and depth == 0:
            return index + 1
        elif char == "," and depth == 0 and not is_item:
            return index + 1
        index += 1
    return index


CFG_ATTRIBUTE = re.compile(r"#\s*(!?)\s*\[\s*cfg\s*\(")


def remove_test_items(text: str) -> str:
    """Blank out every item guarded by a test-only `#[cfg(..)]`."""
    position = 0
    while (match := CFG_ATTRIBUTE.search(text, position)) is not None:
        predicate_end = matching(text, match.end() - 1)
        close = text.find("]", predicate_end)
        predicate = text[match.end() : predicate_end]
        if close < 0 or text[predicate_end + 1 : close].strip():
            position = match.end()
        elif not is_test_only(predicate):
            position = close + 1
        elif match.group(1):  # `#![cfg(test)]`: the whole file is test code
            return blanked(text)
        else:
            end = item_end(text, close + 1)
            text = text[: match.start()] + blanked(text[match.start() : end]) + text[end:]
            position = end
    return text


def production_text(text: str) -> str:
    """The code of a Rust file with comments, strings and test-only items blanked out."""
    return remove_test_items(strip_comments_and_strings(text))


@dataclass(frozen=True)
class Edge:
    """One `crate::` path that makes `source` depend on `target`."""

    source: str
    target: str
    path: str
    line: int
    written: str

    def where(self) -> str:
        return f"{self.path}:{self.line}: {self.written}"


CRATE_PATH = re.compile(r"(?<![\w:])crate\s*::\s*")


def crate_paths(code: str) -> list[tuple[str, str, int]]:
    """(target, written path, character offset) of every `crate::<name>` in `code`."""
    found = []
    for match in CRATE_PATH.finditer(code):
        if re.search(r"\bpub\s*\(\s*in\s*$", code[: match.start()]):
            continue  # `pub(in crate::x)` names a scope, not a dependency
        if code.startswith("{", match.end()):  # `crate::{a, b::c}`
            body_start = match.end() + 1
            body = code[body_start : matching(code, match.end())]
            for offset, element in split_top_level(body):
                name = re.match(r"\s*(\w+|\*)", element)
                if name and name.group(1) != "self":
                    written = f"crate::{{{' '.join(element.split())}}}"
                    found.append((name.group(1), written, body_start + offset + name.start(1)))
            continue
        name = re.match(r"(\w+|\*)((?:\s*::\s*\w+)*)", code[match.end() :])
        if name:
            written = "crate::" + re.sub(r"\s+", "", name.group(0))
            found.append((name.group(1), written, match.start()))
    return found


def source_files(src: Path) -> list[Path]:
    """The production Rust files under `src`, sorted."""
    files = []
    for path in sorted(src.rglob("*.rs")):
        directories = set(path.relative_to(src).parts[:-1])
        if path.name in EXCLUDED_FILES or path.name.endswith("_tests.rs"):
            continue
        if not directories & EXCLUDED_DIRS:
            files.append(path)
    return files


def module_of(path: Path, src: Path) -> str:
    """The module a file belongs to: its first path component under `src`."""
    name = path.relative_to(src).parts[0].removesuffix(".rs")
    return INCLUDED_INTO.get(name, name)


def module_names(src: Path) -> set[str]:
    """Every module declared at the crate root, test-only and feature-gated ones included."""
    names = set()
    for path in src.iterdir():
        if path.is_dir() and path.name != "bin":
            names.add(path.name)
        elif path.suffix == ".rs" and path.name not in {"lib.rs", "main.rs"}:
            names.add(path.stem)
    return names - INCLUDED_INTO.keys()


def scan(src: Path) -> tuple[list[Edge], set[str], set[str]]:
    """(edges between different modules, scanned modules, all modules) of the crate at `src`."""
    edges, scanned = [], set()
    for path in source_files(src):
        source = module_of(path, src)
        scanned.add(source)
        code = production_text(path.read_text(encoding="utf-8"))
        for target, written, offset in crate_paths(code):
            if target != source:
                line = code.count("\n", 0, offset) + 1
                edges.append(Edge(source, target, path.relative_to(src.parent).as_posix(), line, written))
    return edges, scanned, module_names(src)


def strongly_connected(nodes: set[str], graph: dict[str, set[str]]) -> list[set[str]]:
    """Tarjan's strongly connected components, each as a set of module names."""
    index_of, low, stack, on_stack, components = {}, {}, [], set(), []

    def visit(node: str) -> None:
        index_of[node] = low[node] = len(index_of)
        stack.append(node)
        on_stack.add(node)
        for neighbour in sorted(graph.get(node, ())):
            if neighbour not in index_of:
                visit(neighbour)
                low[node] = min(low[node], low[neighbour])
            elif neighbour in on_stack:
                low[node] = min(low[node], index_of[neighbour])
        if low[node] == index_of[node]:
            component = set()
            while True:
                member = stack.pop()
                on_stack.discard(member)
                component.add(member)
                if member == node:
                    break
            components.append(component)

    for node in sorted(nodes):
        if node not in index_of:
            visit(node)
    return components


def layer_of(layers: list[set[str]]) -> tuple[dict[str, int], list[str]]:
    """(module -> layer index, problems) for a layer list; a module in two layers is a problem."""
    index, problems = {}, []
    for number, layer in enumerate(layers):
        for name in sorted(layer):
            if name in index:
                problems.append(
                    f"module `{name}` is in layers L{index[name]} and L{number}; "
                    "LAYERS lists every module exactly once"
                )
            else:
                index[name] = number
    return index, problems


def violations(
    edges: list[Edge], scanned: set[str], modules: set[str], layers: list[set[str]]
) -> tuple[dict[tuple[str, str], list[str]], list[str]]:
    """({violating edge: reasons}, layer-map problems) for checks 1 to 3."""
    layer, layer_problems = layer_of(layers)
    layer_problems += [
        f"module `{name}` is in no layer; add it to LAYERS, at the lowest layer its edges allow"
        for name in sorted(scanned - layer.keys())
    ]
    keys = sorted({(edge.source, edge.target) for edge in edges})
    graph: dict[str, set[str]] = defaultdict(set)
    for source, target in keys:
        if target in modules:
            graph[source].add(target)
    cycle_of = {}
    for component in strongly_connected(scanned | modules, graph):
        if len(component) > 1:
            cycle_of.update({name: component for name in component})

    found = {}
    for source, target in keys:
        reasons = []
        if target not in modules:
            reasons.append(f"`crate::{target}` is not a module: a reach-up into the crate root")
        else:
            cycle = cycle_of.get(source, ())
            if target in cycle:
                reasons.append(f"inside the dependency cycle of {', '.join(sorted(cycle))}")
            if target not in layer:
                reasons.append(f"`{target}` is in no layer of LAYERS")
            elif source in layer and layer[target] > layer[source]:
                reasons.append(
                    f"upward layer edge: `{source}` is L{layer[source]}, "
                    f"`{target}` is L{layer[target]}"
                )
        if reasons:
            found[(source, target)] = reasons
    return found, layer_problems


FIX_HINT = (
    "Fix the dependency (move the shared type down to a lower layer, pass it in, or invert "
    "the call); do not add it to BASELINE."
)


def problems(
    src: Path, layers: list[set[str]] = LAYERS, baseline: frozenset = BASELINE
) -> list[str]:
    """Every architecture problem of the crate at `src`, as messages ready to print."""
    edges, scanned, modules = scan(src)
    broken, found = violations(edges, scanned, modules, layers)
    sites: dict[tuple[str, str], list[Edge]] = defaultdict(list)
    for edge in edges:
        sites[(edge.source, edge.target)].append(edge)
    for key in sorted(broken.keys() - baseline):
        lines = [f"new architecture violation: {key[0]} -> {key[1]}"]
        lines += [f"  because {reason}" for reason in broken[key]]
        lines += [f"  {edge.where()}" for edge in sites[key]]
        lines.append(f"  {FIX_HINT}")
        found.append("\n".join(lines))
    for key in sorted(baseline - broken.keys()):
        state = "no longer occurs" if key not in sites else "no longer violates a rule"
        found.append(f"stale baseline entry, delete it: {key!r} ({state})")
    return found


def missing_included_files(src: Path, included: dict = INCLUDED_INTO) -> list[str]:
    """One message per `INCLUDED_INTO` file that is no longer in the crate root."""
    return [
        f"stale INCLUDED_INTO entry, delete it: `{name}` ({name}.rs is no longer in src/)"
        for name in sorted(included)
        if not (src / f"{name}.rs").is_file()
    ]


class ArchitectureTest(unittest.TestCase):
    def test_the_crate_has_no_new_violations_and_the_baseline_has_no_stale_entries(self):
        found = problems(ROOT / "src") + missing_included_files(ROOT / "src")
        self.assertEqual(found, [], "\n" + "\n".join(found))

    def test_baseline_is_empty(self):
        self.assertEqual(BASELINE, frozenset(), "the architecture test is strict: no baseline")


class Tree:
    """A synthetic crate in a temporary directory."""

    def __init__(self, files: dict[str, str]):
        self.directory = tempfile.TemporaryDirectory()
        self.src = Path(self.directory.name) / "src"
        for name, text in files.items():
            path = self.src / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(text)

    def problems(self, layers, baseline=frozenset()):
        return problems(self.src, layers, baseline)


class ArchitectureSelfTest(unittest.TestCase):
    def tree(self, files: dict[str, str]) -> Tree:
        tree = Tree(files)
        self.addCleanup(tree.directory.cleanup)
        return tree

    def test_detects_a_two_module_cycle(self):
        tree = self.tree({
            "a.rs": "use crate::b::Thing;\n",
            "b.rs": "fn f() { crate::a::g(); }\n",
        })
        found = tree.problems([{"a", "b"}])
        self.assertEqual(len(found), 2, found)
        self.assertTrue(all("inside the dependency cycle of a, b" in text for text in found))
        self.assertIn("src/a.rs:1: crate::b::Thing", found[0])
        self.assertIn("src/b.rs:1: crate::a::g", found[1])

    def test_detects_an_upward_layer_edge(self):
        tree = self.tree({
            "low.rs": "use crate::high::Thing;\n",
            "high.rs": "pub struct Thing;\n",
        })
        found = tree.problems([{"low"}, {"high"}])
        self.assertEqual(len(found), 1, found)
        self.assertIn("low -> high", found[0])
        self.assertIn("`low` is L0, `high` is L1", found[0])
        self.assertIn("src/low.rs:1: crate::high::Thing", found[0])
        self.assertEqual(tree.problems([{"high"}, {"low"}]), [])

    def test_detects_a_crate_root_reach_up(self):
        tree = self.tree({
            "only.rs": "fn f() { crate::root_helper(); }\nuse crate::{other, take_flag};\n",
            "other.rs": "",
        })
        found = tree.problems([{"other"}, {"only"}])
        self.assertEqual(len(found), 2, found)
        self.assertIn("only -> root_helper", found[0])
        self.assertIn("`crate::root_helper` is not a module", found[0])
        self.assertIn("only -> take_flag", found[1])
        self.assertIn("src/only.rs:2: crate::{take_flag}", found[1])

    def test_ignores_edges_inside_cfg_test_modules(self):
        tree = self.tree({
            "low.rs": (
                "pub fn f() {}\n"
                "#[cfg(test)]\nmod tests { use crate::high::Thing; }\n"
                "#[cfg(all(test, unix))]\nuse crate::high::Other;\n"
                "#[cfg(all(test, unix))]\nfn helper() -> Result<(), String> { crate::high::x() }\n"
                "// crate::high::in_a_comment\n"
                'const NOTE: &str = "crate::high::in_a_string";\n'
            ),
            "high.rs": "use crate::low::f;\n",
            "low_tests.rs": "use crate::high::Thing;\n",
        })
        self.assertEqual(tree.problems([{"low"}, {"high"}]), [])

    def test_keeps_edges_of_code_that_is_not_test_only(self):
        tree = self.tree({
            "low.rs": "#[cfg(not(all(test, unix)))]\nuse crate::high::Thing;\n",
            "high.rs": "",
        })
        self.assertEqual(len(tree.problems([{"low"}, {"high"}])), 1)

    def test_a_baseline_entry_hides_its_edge_and_a_stale_one_fails(self):
        tree = self.tree({"low.rs": "use crate::high::Thing;\n", "high.rs": ""})
        layers = [{"low"}, {"high"}]
        self.assertEqual(tree.problems(layers, frozenset({("low", "high")})), [])
        found = tree.problems([{"high", "low"}], frozenset({("low", "high"), ("high", "low")}))
        self.assertEqual(len(found), 2, found)
        self.assertTrue(all("stale baseline entry, delete it" in text for text in found))

    def test_every_module_needs_exactly_one_layer(self):
        tree = self.tree({"a.rs": "", "b.rs": ""})
        found = tree.problems([{"a"}, {"a", "ghost"}])
        self.assertTrue(any("`a` is in layers L0 and L1" in text for text in found), found)
        self.assertTrue(any("`b` is in no layer" in text for text in found), found)
        self.assertFalse(any("ghost" in text for text in found), found)

    def test_an_included_root_file_counts_for_its_host_module(self):
        tree = self.tree({
            "host.rs": "",
            "host_part.rs": "use crate::low::Thing;\n",
            "low.rs": "use crate::host::Back;\n",
        })
        with mock.patch.dict(INCLUDED_INTO, {"host_part": "host"}):
            found = tree.problems([{"host", "low"}])
        self.assertEqual(len(found), 2, found)
        self.assertIn("host -> low", found[0])
        self.assertIn("inside the dependency cycle of host, low", found[0])
        self.assertIn("src/host_part.rs:1: crate::low::Thing", found[0])

    def test_a_missing_included_file_is_reported(self):
        tree = self.tree({"host.rs": "", "host_part.rs": ""})
        self.assertEqual(missing_included_files(tree.src, {"host_part": "host"}), [])
        found = missing_included_files(tree.src, {"host_part": "host", "gone": "host"})
        self.assertEqual(len(found), 1, found)
        self.assertIn("stale INCLUDED_INTO entry, delete it: `gone`", found[0])

    def test_a_for_loop_over_a_crate_path_is_an_edge_but_a_scoped_visibility_is_not(self):
        tree = self.tree({
            "a.rs": (
                "fn f() { for item in crate::b::items() {} }\n"
                "pub ( in crate::z ) fn scoped() {}\n"
                "fn g() { for item in crate::c::ITEMS {} }\n"
            ),
            "b.rs": "", "c.rs": "",
        })
        edges, _, _ = scan(tree.src)
        self.assertEqual([(edge.target, edge.line) for edge in edges], [("b", 1), ("c", 3)])

    def test_reads_group_imports_char_literals_and_scoped_visibility(self):
        tree = self.tree({
            "a.rs": (
                "use crate::{b::{One, Two}, c as renamed, self};\n"
                "pub(in crate::z) fn scoped() {}\n"
                "fn quote() -> char { '\"' }\n"
                "fn lifetime<'a>(text: &'a str) -> &'a str { text }\n"
                'const RAW: &str = r#"crate::e::raw"#; /* /* crate::e::nested */ */\n'
                "fn next() { crate::d::run(); }\n"
            ),
            "b.rs": "", "c.rs": "", "d.rs": "", "e.rs": "",
        })
        edges, _, _ = scan(tree.src)
        self.assertEqual(
            [(edge.target, edge.line) for edge in edges], [("b", 1), ("c", 1), ("d", 6)]
        )


if __name__ == "__main__":
    unittest.main()
