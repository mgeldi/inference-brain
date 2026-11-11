"""Style gate: the greppable rules of docs/development/style.md, run as a test.

Nine checks over the Rust sources of the library (`src/`) and of the desktop shell crate
(`desktop/src-tauri/src/`). Checks 1 to 3 and 7 are hard zero. Checks 4 to 6, 8 and 9 are
ratchets: a `dict[path, count]` that may only fall. A count above its entry fails ("fix the new
site"), and an entry above reality fails ("tighten the entry"), so a fix cannot be undone quietly
and the dictionary is empty on the day the migration ends.

1. No `.lock()`, `.read()` or `.write()` followed by `.unwrap()` / `.expect(..)` anywhere in
   `src/` (rule 2: poisoning is recovered through `sync::LockExt`).
2. Every `let _ =`, `_ =` and `.ok();` in non-test code carries `// best effort: <reason>` on the same
   line or on the line directly above (rule 8).
3. No `include!(` in `src/`; `#[path` only in `tests/` and only for `src/test_ports.rs` and
   `src/testkit/{tempdir,wait,http}.rs`; no blanket `allow(dead_code)` in `src/` or `tests/`
   (rule 13): an inner attribute or an unconditional one is hard zero. A
   `cfg_attr(<configuration>, allow(dead_code))` that names the build is a ratchet by file
   (`CFG_ATTR_DEAD_CODE`, empty since T41); `expect(dead_code, reason = ..)` is the form for new code.
4. `unsafe` only under `src/platform/` (rule 4). Ratchet `UNSAFE_OUTSIDE`, empty since T36.
5. Every non-test `src/**/*.rs` starts with `//!`. Ratchet `MISSING_MODULE_DOC`, empty since T48.
6. No `-> Result<.., String>` on a `pub` or `pub(crate)` `fn` in `src/` (rule 3).
   Ratchet `STRING_ERRORS` by file, empty since T34.
7. Every `unsafe` block and `unsafe impl` in `src/` and `tests/` has a `// SAFETY:` comment, and
   every `unsafe fn` a `# Safety` doc section (rule 4). Hard zero. It reads the text, so it also
   covers the `cfg(windows)` code and the test fixtures that the Linux clippy run cannot see.
8. No bare `.spawn()`, `.output()` or `.status()` on a `Command` outside `src/platform/` (rule 6),
   including a `Command` a helper builds. Its one exception is the protected runner.
9. No string literal naming a path below `/proc`, `/sys` or `/dev` outside `src/platform/`.

The timing rules for tests (no fixed ceiling on a duration, no fixed must-happen wait) live in
`tests/test_style_gate_timing.py`.

Non-test code is every `src/` file that is not a test file (`tests.rs`, `*_tests.rs`, a
`tests/` or `testkit/` directory, `test_ports.rs`) with the items behind a test-only `#[cfg]`
blanked out. Comments and string literals are blanked before a pattern is looked for, so a rule
quoted in a doc comment does not count. The blanking helpers are those of `test_architecture`.

Run alone: `python3 -B -m unittest tests.test_style_gate`.
"""

import re
import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from test_architecture import (  # noqa: E402  (path set up above)
    blanked,
    matching,
    production_text,
    strip_comments_and_strings,
)

ROOT = Path(__file__).resolve().parents[1]
SRC = ROOT / "src"
TESTS = ROOT / "tests"
# The desktop shell crate is held to the same rules as the library (one workspace, one style).
DESKTOP_SRC = ROOT / "desktop" / "src-tauri" / "src"
DESKTOP_TESTS = ROOT / "desktop" / "src-tauri" / "tests"
SOURCES = (SRC, DESKTOP_SRC)

# Check 4. Production files outside `src/platform/` that still hold `unsafe`, with the count of
# the keyword. There are none since T36 (36a process and signals, 36b filesystem, 36c GPU, 36d tty
# and 36e Windows moved theirs into `platform`); a new entry is a new site to move.
UNSAFE_OUTSIDE: dict[str, int] = {}

# Check 5. Production files that do not start with `//!`. There are none since T48; a new entry
# is a new module without a header, which is a defect to fix and not a debt to carry.
MISSING_MODULE_DOC: frozenset[str] = frozenset()

# Check 6. Files with `pub` / `pub(crate)` functions returning `Result<_, String>`, with the
# count. The migration to typed errors is complete (T34): the dict is empty and stays empty.
STRING_ERRORS: dict[str, int] = {}

# Check 3. Files with a `#[cfg_attr(<configuration>, allow(dead_code))]`, with the count. There
# are none since T41: the items that are dead in a build without the tray carry
# `cfg_attr(<configuration>, expect(dead_code, reason = ..))`, which the compiler flags when
# the configuration turns out to use them. A new entry is a new site to turn into an `expect`.
CFG_ATTR_DEAD_CODE: dict[str, int] = {}

# Check 3: the one `#[path]` use that remains, the integration tests' view of the test fixtures.
PATH_TARGETS = re.compile(
    r"(?:\.\./)+src/(?:test_ports\.rs|testkit/(?:tempdir|wait|http)\.rs)"
)

TEST_FILE_NAMES = {"tests.rs", "test_ports.rs"}
TEST_DIRECTORIES = {"tests", "testkit"}


# ---------------------------------------------------------------------------------------------
# Files
# ---------------------------------------------------------------------------------------------


def relative(path: Path) -> str:
    """`path` relative to the repository root, with forward slashes."""
    return path.relative_to(ROOT).as_posix()


def is_test_file(path: Path, src: Path) -> bool:
    """Whether the file under `src` only exists for tests."""
    parts = path.relative_to(src).parts
    return (
        path.name in TEST_FILE_NAMES
        or path.name.endswith("_tests.rs")
        or bool(set(parts[:-1]) & TEST_DIRECTORIES)
    )


def all_files(directory: Path) -> list[Path]:
    """Every `.rs` file under `directory`, sorted."""
    return sorted(directory.rglob("*.rs"))


def production_files(src: Path) -> list[Path]:
    """The `.rs` files under `src` that are not test files, sorted."""
    return [path for path in all_files(src) if not is_test_file(path, src)]


# ---------------------------------------------------------------------------------------------
# Detection. Each function takes source text and returns the 1-based lines of its findings.
# ---------------------------------------------------------------------------------------------


def line_of(text: str, offset: int) -> int:
    return text.count("\n", 0, offset) + 1


def lines_matching(code: str, pattern: re.Pattern[str]) -> list[int]:
    return [line_of(code, match.start()) for match in pattern.finditer(code)]


LOCK_UNWRAP = re.compile(
    r"\.\s*(?:lock|read|write|try_lock|try_read|try_write)\s*\(\s*\)\s*\.\s*(?:unwrap|expect)\s*\("
)


def lock_unwraps(text: str) -> list[int]:
    """Lines where a lock guard is unwrapped (check 1).

    Found in the code with strings blanked, then confirmed on the source: `plane.read("/x")`
    has an argument, which the blanking turns into spaces, so it is not `RwLock::read()`.
    """
    code = strip_comments_and_strings(text)
    return [
        line_of(code, match.start())
        for match in LOCK_UNWRAP.finditer(code)
        if LOCK_UNWRAP.match(text, match.start())
    ]


DISCARD = re.compile(
    r"\blet\s+_\s*(?::[^=;]+)?=(?!=)"  # let _ = f();
    r"|(?m:(?:^|(?<=[;{}]))[ \t]*_[ \t]*=(?![=>]))"  # _ = f();  (not a `_ =>` arm)
    r"|\.\s*ok\s*\(\s*\)\s*;"  # f().ok();
)
BEST_EFFORT = re.compile(r"//\s*best effort:\s*\S")


def unexplained_discards(text: str) -> list[int]:
    """Lines in production code with `let _ =`, `_ =` or `.ok();` and no `// best effort: <reason>`.

    The statement is found in the code (comments, strings and test items blanked) and the
    reason is looked for in the commented source on the same line or the line above (check 2).
    """
    source = text.split("\n")
    missing = []
    for line in lines_matching(production_text(text), DISCARD):
        here = source[line - 1]
        above = source[line - 2] if line >= 2 else ""
        if not (BEST_EFFORT.search(here) or BEST_EFFORT.search(above)):
            missing.append(line)
    return missing


INCLUDE = re.compile(r"\binclude!\s*\(")
ATTRIBUTE_PATH = re.compile(r"#\s*\[\s*path\b")
PATH_VALUE = re.compile(r'#\s*\[\s*path\s*=\s*"([^"]*)"\s*\]')
ALLOW_DEAD_CODE = re.compile(r"#\s*!?\s*\[[^\]]*\ballow\s*\([^)]*\bdead_code\b")
CFG_ATTR = re.compile(r"#\s*!?\s*\[\s*cfg_attr\b")


def include_macros(text: str) -> list[int]:
    """Lines with an `include!(` (check 3)."""
    return lines_matching(strip_comments_and_strings(text), INCLUDE)


def path_attributes(text: str, allowed: bool) -> list[int]:
    """Lines with a `#[path = ".."]` whose target is (`allowed`) or is not on `PATH_TARGETS`.

    The attribute is found in the code with strings blanked and read from `text`, which has
    the same offsets.
    """
    code = strip_comments_and_strings(text)
    lines = []
    for match in ATTRIBUTE_PATH.finditer(code):
        value = PATH_VALUE.match(text, match.start())
        is_allowed = bool(value and PATH_TARGETS.fullmatch(value.group(1)))
        if is_allowed == allowed:
            lines.append(line_of(code, match.start()))
    return lines


def dead_code_allows(text: str, conditional: bool) -> list[int]:
    """Lines with an `allow(dead_code)` attribute: the `cfg_attr(<configuration>, ..)` ones when
    `conditional`, the blanket ones (inner `#![..]`, or an unconditional `#[allow(..)]`)
    otherwise. `expect(dead_code, reason = ..)` is never matched: it fails when the code turns
    out to be used.
    """
    code = strip_comments_and_strings(text)
    found = []
    for match in ALLOW_DEAD_CODE.finditer(code):
        inner = bool(re.match(r"#\s*!", code[match.start() :]))
        is_conditional = not inner and bool(CFG_ATTR.match(code, match.start()))
        if is_conditional == conditional:
            found.append(line_of(code, match.start()))
    return found


def blanket_dead_code_allows(text: str) -> list[int]:
    """Lines with a blanket `allow(dead_code)` (check 3, hard zero)."""
    return dead_code_allows(text, conditional=False)


def conditional_dead_code_allows(text: str) -> list[int]:
    """Lines with a `cfg_attr(<configuration>, allow(dead_code))` (check 3, ratchet)."""
    return dead_code_allows(text, conditional=True)


UNSAFE = re.compile(r"\bunsafe\b")
SAFETY_COMMENT = re.compile(r"//\s*SAFETY:")
# What follows the keyword: a block, an `impl`, a `trait`, or a function with a name (a function
# type, `unsafe extern "C" fn(..)`, has none and is not a declaration).
UNSAFE_BLOCK = re.compile(r"\s*\{")
UNSAFE_IMPL = re.compile(r"\s*impl\b")
UNSAFE_DECLARATION = re.compile(r"\s*(?:trait\b|(?:extern\b\s*)?fn\s+\w)")


def unsafe_uses(text: str) -> list[int]:
    """Lines with the `unsafe` keyword in production code (check 4)."""
    return lines_matching(production_text(text), UNSAFE)


def comment_block_above(source: list[str], line: int) -> list[str]:
    """The `//` lines directly above the 1-based `line`, nearest first; blank lines are skipped.

    A line that continues the one above it (`let x =` and then `unsafe { .. }` on the next line,
    as rustfmt writes a long call) is part of that statement, and the comment goes above the
    statement.
    """
    index = line - 2
    while index >= 0 and not source[index].strip():
        index -= 1
    while index >= 0 and source[index].rstrip().endswith("="):
        index -= 1
    block = []
    while index >= 0 and source[index].lstrip().startswith("//"):
        block.append(source[index])
        index -= 1
    return block


def doc_block_above(source: list[str], line: int) -> list[str]:
    """The `///` lines above the 1-based `line`, attributes between them and it skipped."""
    index = line - 2
    while index >= 0 and source[index].lstrip().startswith("#["):
        index -= 1
    block = []
    while index >= 0 and source[index].lstrip().startswith("///"):
        block.append(source[index])
        index -= 1
    return block


def unsafe_without_safety(text: str) -> list[int]:
    """Lines where an `unsafe` block or `unsafe impl` has no `// SAFETY:` and an `unsafe fn` or
    `unsafe trait` no `# Safety` doc section (check 7).

    The keyword is found in the code, with comments and strings blanked, and every kind of item
    is looked at, test items included. A block or `impl` is documented by `// SAFETY:` on its own
    line or in the comment lines directly above it (a comment may run over several lines; a blank
    line between is allowed). A declaration is documented by `# Safety` in its `///` lines.
    """
    code = strip_comments_and_strings(text)
    source = text.split("\n")
    missing = []
    for match in UNSAFE.finditer(code):
        after = code[match.end() :]
        line = line_of(code, match.start())
        if UNSAFE_BLOCK.match(after) or UNSAFE_IMPL.match(after):
            documented = SAFETY_COMMENT.search(source[line - 1]) or any(
                SAFETY_COMMENT.search(above) for above in comment_block_above(source, line)
            )
        elif UNSAFE_DECLARATION.match(after):
            documented = any("# Safety" in above for above in doc_block_above(source, line))
        else:
            continue
        if not documented:
            missing.append(line)
    return missing


def lacks_module_doc(text: str) -> bool:
    """Whether the file does not start with a `//!` line (check 5)."""
    return not text.lstrip().startswith("//!")


PUBLIC_FN = re.compile(
    r"\bpub\s*(?:\(\s*crate\s*\)\s*)?"
    r'(?:(?:const|async|unsafe|extern(?:\s*"\s*")?)\s+)*fn\s+\w+'
)


def skip_generics(code: str, index: int) -> int:
    """Index after the `<..>` generic list at `index`, or `index` when there is none."""
    index = skip_space(code, index)
    if not code.startswith("<", index):
        return index
    depth = 0
    while index < len(code):
        if code.startswith("->", index):
            index += 2
            continue
        if code[index] == "<":
            depth += 1
        elif code[index] == ">":
            depth -= 1
            if depth == 0:
                return index + 1
        index += 1
    return index


def skip_space(code: str, index: int) -> int:
    while index < len(code) and code[index].isspace():
        index += 1
    return index


def return_type(code: str, start: int) -> str | None:
    """The text after `->` of the signature whose `fn name` ends at `start`, if it has one."""
    index = skip_generics(code, start)
    index = skip_space(code, index)
    if not code.startswith("(", index):
        return None
    index = skip_space(code, matching(code, index) + 1)
    if not code.startswith("->", index):
        return None
    index += 2
    depth, begin = 0, index
    while index < len(code):
        if code.startswith("->", index):
            index += 2
            continue
        char = code[index]
        if char in "(<[":
            depth += 1
        elif char in ")>]":
            depth -= 1
        elif depth == 0 and (char in "{;" or re.match(r"where\b", code[index:])):
            break
        index += 1
    return code[begin:index].strip()


def error_argument(type_text: str) -> str | None:
    """The last generic argument of a `Result<..>` type, `None` for any other type."""
    head = re.fullmatch(r"(?:\w+\s*::\s*)*Result\s*<(.*)>", type_text, re.DOTALL)
    if head is None:
        return None
    inner = head.group(1)
    arguments, depth, start, index = [], 0, 0, 0
    while index < len(inner):
        if inner.startswith("->", index):
            index += 2
            continue
        char = inner[index]
        if char in "(<[":
            depth += 1
        elif char in ")>]":
            depth -= 1
        elif char == "," and depth == 0:
            arguments.append(inner[start:index])
            start = index + 1
        index += 1
    arguments.append(inner[start:])
    arguments = [argument.strip() for argument in arguments if argument.strip()]
    # `io::Result<T>` and `fmt::Result` are aliases with a fixed error type, not `Result<T, E>`.
    return arguments[-1] if len(arguments) >= 2 else None


def string_errors(text: str) -> list[int]:
    """Lines of `pub` / `pub(crate)` functions returning `Result<_, String>` (check 6)."""
    code = production_text(text)
    found = []
    for match in PUBLIC_FN.finditer(code):
        returned = return_type(code, match.end())
        argument = error_argument(returned) if returned else None
        if argument is not None and re.fullmatch(r"(?:\w+\s*::\s*)*String", argument):
            found.append(line_of(code, match.start()))
    return found


# ---------------------------------------------------------------------------------------------
# Ratchets
# ---------------------------------------------------------------------------------------------


def ratchet_problems(name: str, found: dict[str, int], allowed: dict[str, int]) -> list[str]:
    """What is wrong with `found` against the ratchet `allowed` named `name`.

    A count above its entry is a new violation. A count below its entry means the entry is
    stale: lowering it is what keeps the fix.
    """
    problems = []
    for path in sorted(found.keys() | allowed.keys()):
        count, limit = found.get(path, 0), allowed.get(path, 0)
        if count > limit:
            problems.append(f"{path}: {count} found, {name} allows {limit}: fix the new site")
        elif count < limit:
            problems.append(
                f"{path}: {count} found, {name} allows {limit}: tighten the entry"
                + (" (delete it)" if count == 0 else "")
            )
    return problems


def failure(title: str, problems: list[str]) -> str:
    return title + ":\n  " + "\n  ".join(problems)


def in_each(scan, *, tests: bool = False):
    """The findings of `scan` over the library and the desktop crate, merged.

    `scan` takes a source root, and its tests root as a second argument when `tests` is set. A list
    result is concatenated, a dict result merged (its keys are paths from the repository root, so
    the two crates cannot collide) and a set result united.
    """
    results = [
        scan(src, tests_dir) if tests else scan(src)
        for src, tests_dir in ((SRC, TESTS), (DESKTOP_SRC, DESKTOP_TESTS))
    ]
    first = results[0]
    if isinstance(first, list):
        return [item for result in results for item in result]
    if isinstance(first, set):
        return set().union(*results)
    return {key: value for result in results for key, value in result.items()}


# ---------------------------------------------------------------------------------------------
# Scans of the tree
# ---------------------------------------------------------------------------------------------


def located(path: Path, lines: list[int]) -> list[str]:
    return [f"{relative(path)}:{line}" for line in lines]


def scan_lock_unwraps(src: Path) -> list[str]:
    return [site for path in all_files(src) for site in located(path, lock_unwraps(path.read_text(encoding="utf-8")))]


def scan_unexplained_discards(src: Path) -> dict[str, list[int]]:
    found = {}
    for path in production_files(src):
        lines = unexplained_discards(path.read_text(encoding="utf-8"))
        if lines:
            found[relative(path)] = lines
    return found


def scan_blanket_and_includes(src: Path, tests: Path) -> list[str]:
    problems = []
    for path in all_files(src):
        text = path.read_text(encoding="utf-8")
        problems += [f"{site}: include!" for site in located(path, include_macros(text))]
        problems += [f"{site}: #[path]" for site in located(path, path_attributes(text, True))]
        problems += [f"{site}: #[path]" for site in located(path, path_attributes(text, False))]
    for path in all_files(tests):
        text = path.read_text(encoding="utf-8")
        problems += [f"{site}: #[path]" for site in located(path, path_attributes(text, False))]
    for path in all_files(src) + all_files(tests):
        text = path.read_text(encoding="utf-8")
        problems += [
            f"{site}: unconditional allow(dead_code)"
            for site in located(path, blanket_dead_code_allows(text))
        ]
    return problems


def scan_conditional_dead_code(src: Path, tests: Path) -> dict[str, int]:
    return scan_counts(all_files(src) + all_files(tests), conditional_dead_code_allows)


def scan_counts(files: list[Path], count) -> dict[str, int]:
    """Per-file number of findings of `count`, files without any left out."""
    found = {}
    for path in files:
        number = len(count(path.read_text(encoding="utf-8")))
        if number:
            found[relative(path)] = number
    return found


def scan_unsafe(src: Path) -> dict[str, int]:
    outside = [
        path for path in production_files(src) if path.relative_to(src).parts[0] != "platform"
    ]
    return scan_counts(outside, unsafe_uses)


def scan_undocumented_unsafe(*roots: Path) -> list[str]:
    return [
        site
        for root in roots
        for path in all_files(root)
        for site in located(path, unsafe_without_safety(path.read_text(encoding="utf-8")))
    ]


def scan_missing_module_doc(src: Path) -> set[str]:
    return {relative(path) for path in production_files(src) if lacks_module_doc(path.read_text(encoding="utf-8"))}


def scan_string_errors(src: Path) -> dict[str, int]:
    return scan_counts(production_files(src), string_errors)


# ---------------------------------------------------------------------------------------------
# The checks against this repository
# ---------------------------------------------------------------------------------------------


class RepositoryStyleGate(unittest.TestCase):
    def test_1_no_lock_guard_is_unwrapped(self):
        sites = in_each(scan_lock_unwraps)
        self.assertEqual([], sites, failure("lock guard unwrapped, use sync::LockExt *_recover()", sites))

    def test_2_every_discarded_result_says_why(self):
        found = in_each(scan_unexplained_discards)
        sites = [f"{path}:{line}" for path, lines in found.items() for line in lines]
        self.assertEqual(
            {},
            found,
            failure("`let _ =` / `.ok();` without `// best effort: <reason>`", sites),
        )

    def test_3_no_include_path_or_blanket_dead_code_allow(self):
        problems = in_each(scan_blanket_and_includes, tests=True)
        self.assertEqual([], problems, failure("layout escapes (rule 13)", problems))

    def test_3_conditional_dead_code_allows_only_fall(self):
        problems = ratchet_problems(
            "CFG_ATTR_DEAD_CODE", in_each(scan_conditional_dead_code, tests=True), CFG_ATTR_DEAD_CODE
        )
        self.assertEqual(
            [],
            problems,
            failure("`cfg_attr(.., allow(dead_code))`, use expect(dead_code, reason = ..)", problems),
        )

    def test_4_unsafe_stays_in_platform(self):
        problems = ratchet_problems("UNSAFE_OUTSIDE", in_each(scan_unsafe), UNSAFE_OUTSIDE)
        self.assertEqual([], problems, failure("`unsafe` outside src/platform/", problems))

    def test_unsafe_blocks_each_have_a_safety_comment(self):
        sites = scan_undocumented_unsafe(*SOURCES, TESTS)
        self.assertEqual(
            [],
            sites,
            failure("`unsafe` without `// SAFETY:` (or `# Safety` on an `unsafe fn`)", sites),
        )

    def test_5_every_module_has_a_header(self):
        found = dict.fromkeys(in_each(scan_missing_module_doc), 1)
        allowed = dict.fromkeys(MISSING_MODULE_DOC, 1)
        problems = ratchet_problems("MISSING_MODULE_DOC", found, allowed)
        self.assertEqual([], problems, failure("module without a `//!` header", problems))

    def test_6_public_functions_return_typed_errors(self):
        problems = ratchet_problems("STRING_ERRORS", in_each(scan_string_errors), STRING_ERRORS)
        self.assertEqual([], problems, failure("`Result<_, String>` in a public signature", problems))


# ---------------------------------------------------------------------------------------------
# The detectors on snippets: what each one flags and, as important, what it leaves alone
# ---------------------------------------------------------------------------------------------


class Detectors(unittest.TestCase):
    def test_a_lock_guard_unwrap_is_found_on_one_line_or_across_lines(self):
        text = "let a = m.lock().unwrap();\nlet b = rw\n    .write()\n    .expect(\"x\");\n"
        self.assertEqual([1, 3], lock_unwraps(text))

    def test_recovering_locks_comments_and_strings_are_not_lock_unwraps(self):
        text = (
            "let a = m.lock_recover();\n// m.lock().unwrap()\n"
            'let s = "m.lock().unwrap()";\nlet n = file.write(&buf).unwrap();\n'
        )
        self.assertEqual([], lock_unwraps(text))

    def test_a_discard_needs_a_best_effort_reason_here_or_above(self):
        text = (
            "let _ = a(); // best effort: gone already\n"
            "// best effort: the next start repairs it\nlet _ = b();\n"
            "let _ = c();\n"
            "d().ok();\n"
            "let _ = e(); // best effort:\n"
        )
        self.assertEqual([4, 5, 6], unexplained_discards(text))

    def test_the_destructuring_discard_is_a_discard_but_a_match_arm_is_not(self):
        text = (
            "_ = f();\n"
            "fn g() { _ = h(); }\n"
            "_ = i(); // best effort: gone already\n"
            "match x {\n    _ => 1,\n    _ if y => 2,\n}\n"
            "let _unused = 1;\nif a == b {}\nlet t = (_, 1);\n"
        )
        self.assertEqual([1, 2], unexplained_discards(text))

    def test_named_bindings_comparisons_and_chained_ok_are_not_discards(self):
        text = (
            "let _guard = lock();\nlet _x = f();\nif a == b {}\n"
            "let v = f().ok()?;\nlet w = g().ok().unwrap_or(1);\n"
            'let s = "let _ = f()";\n'
        )
        self.assertEqual([], unexplained_discards(text))

    def test_a_typed_discard_is_a_discard(self):
        text = "let _: u8 = f();\nlet _\n    = f();\n"
        self.assertEqual([1, 2], unexplained_discards(text))

    def test_discards_in_test_items_are_not_production_code(self):
        text = "#[cfg(test)]\nmod tests {\n    fn t() { let _ = f(); }\n}\nfn p() { let _ = g(); }\n"
        self.assertEqual([5], unexplained_discards(text))

    def test_include_and_unexpected_path_attributes_are_found(self):
        text = (
            'include!("a.rs");\n#[path = "x.rs"]\nmod x;\n'
            '#[path = "../src/test_ports.rs"]\nmod p;\n'
            '#[path = "../../src/testkit/wait.rs"]\nmod w;\n'
            '#[path = "../src/testkit/other.rs"]\nmod o;\n'
            '//! quoted: #[path = "x.rs"] and include!("y")\n'
        )
        self.assertEqual([1], include_macros(text))
        self.assertEqual([2, 8], path_attributes(text, False))
        self.assertEqual([4, 6], path_attributes(text, True))

    def test_a_cfg_attr_dead_code_allow_is_counted_not_refused(self):
        text = (
            '#[cfg_attr(not(feature = "tray"), allow(dead_code))]\nfn a() {}\n'
            "#[cfg_attr(unix, allow(dead_code))]\nmod b;\n"
            "#[allow(dead_code)]\nfn c() {}\n"
            "#![cfg_attr(test, allow(dead_code))]\n"
        )
        self.assertEqual([1, 3], conditional_dead_code_allows(text))
        self.assertEqual([5, 7], blanket_dead_code_allows(text))

    def test_dead_code_allows_are_refused_unless_a_cfg_attr_names_the_build(self):
        text = (
            "#![allow(dead_code)]\n"
            "#[allow(dead_code)]\nfn a() {}\n"
            "#[allow(unused, dead_code)]\nmod b {}\n"
            '#[cfg_attr(not(feature = "tray"), allow(dead_code))]\nfn c() {}\n'
            '#[cfg_attr(not(feature = "tray"), allow(dead_code))]\npub(crate) mod d;\n'
            "#![cfg_attr(test, allow(dead_code))]\n"
            '#[cfg_attr(not(feature = "tray"), expect(dead_code, reason = "tray only"))]\nfn f() {}\n'
            '#[expect(dead_code, reason = "used from T9")]\nmod g;\n'
            "// #[allow(dead_code)]\n"
        )
        self.assertEqual([1, 2, 4, 10], blanket_dead_code_allows(text))

    def test_unsafe_is_counted_in_code_not_in_test_items_comments_or_lint_names(self):
        text = (
            "unsafe impl Send for A {}\nfn f() { unsafe { g() } }\n"
            "// unsafe\n#![forbid(unsafe_code)]\n#[cfg(test)]\nmod t { fn x() { unsafe { y() } } }\n"
        )
        self.assertEqual([1, 2], unsafe_uses(text))

    def test_unsafe_needs_a_safety_comment_on_its_line_or_directly_above(self):
        text = (
            "// SAFETY: a\nlet a = unsafe { f() };\n"  # 2: documented
            "let b = unsafe { f() }; // SAFETY: b\n"  # 3: documented on its line
            "let c = unsafe { f() };\n"  # 4: not documented
            "// SAFETY: d\n// and more words\n\nlet d = unsafe { f() };\n"  # 8: long comment, blank
            "// a plain comment\nlet e = unsafe { f() };\n"  # 10: not documented
            "let f = g(\n    // SAFETY: f\n    unsafe { h() },\n);\n"  # 13: documented
            "// SAFETY: g\nlet g =\n    unsafe { f() };\n"  # 17: documented, statement split
            "let h =\n    unsafe { f() };\n"  # 19: not documented
        )
        self.assertEqual([4, 10, 19], unsafe_without_safety(text))

    def test_unsafe_impl_needs_a_safety_comment_and_unsafe_fn_a_safety_section(self):
        text = (
            "// SAFETY: threads\nunsafe impl Send for A {}\n"  # 2: documented
            "unsafe impl Sync for A {}\n"  # 3: not documented
            "/// Does a thing.\n///\n/// # Safety\n///\n/// Be careful.\n"
            "#[inline]\npub(crate) unsafe fn a() {}\n"  # 10: documented
            "/// Does a thing.\nunsafe fn b() {}\n"  # 12: not documented
            "unsafe extern \"system\" fn c(event: u32) {}\n"  # 13: not documented
            "// SAFETY: x\nunsafe trait T {}\n"  # a trait wants `# Safety`: 15
        )
        self.assertEqual([3, 12, 13, 15], unsafe_without_safety(text))

    def test_function_types_attributes_comments_strings_and_lint_names_are_not_unsafe_code(self):
        text = (
            "type F = unsafe extern \"C\" fn(u8) -> u8;\n"
            "struct S { f: unsafe fn(u8) }\n"
            "#[unsafe(no_mangle)]\nfn a() {}\n"
            "// unsafe { not code }\nlet s = \"unsafe { x }\";\n"
            "#![forbid(unsafe_code)]\n#![deny(unsafe_op_in_unsafe_fn)]\n"
        )
        self.assertEqual([], unsafe_without_safety(text))

    def test_a_module_header_is_the_first_thing_in_the_file(self):
        self.assertFalse(lacks_module_doc("//! Header.\nuse a;\n"))
        self.assertFalse(lacks_module_doc("\n//! Header.\n"))
        self.assertTrue(lacks_module_doc("use a;\n//! late\n"))
        self.assertTrue(lacks_module_doc("// plain comment\n"))

    def test_string_errors_are_found_in_pub_and_pub_crate_signatures_only(self):
        text = (
            "pub fn a() -> Result<(), String> { Ok(()) }\n"
            "pub(crate) fn b(x: u8) -> Result<Vec<(u8, u8)>, String> { todo() }\n"
            "pub(crate) async fn c<T: Fn() -> u8>(x: T) -> std::result::Result<T, String> {}\n"
            "pub(super) fn d() -> Result<(), String> {}\n"
            "fn e() -> Result<(), String> {}\n"
            "pub fn f() -> Result<(), ParseError> {}\n"
            "pub fn g() -> Result<String, Error> {}\n"
            "pub fn h() -> Result<(), Box<String>> {}\n"
            "pub fn i()\n    -> Result<\n        (),\n        String,\n    >\nwhere\n    T: X,\n{}\n"
            "pub trait T { fn j() -> Result<(), String>; }\n"
            "pub(crate) fn k() -> Option<String> {}\n"
        )
        self.assertEqual([1, 2, 3, 9], string_errors(text))

    def test_aliases_with_a_fixed_error_type_are_not_string_errors(self):
        text = (
            "pub fn a() -> io::Result<String> {}\n"
            "pub(crate) fn b() -> std::io::Result<Vec<String>> {}\n"
            "pub fn c() -> fmt::Result {}\n"
            "pub fn d() -> anyhow::Result<String> {}\n"
            "pub fn e() -> Result<String, String> {}\n"
        )
        self.assertEqual([5], string_errors(text))

    def test_string_errors_in_test_items_are_not_counted(self):
        text = "#[cfg(test)]\nmod t { pub(crate) fn a() -> Result<(), String> {} }\n"
        self.assertEqual([], string_errors(text))

    def test_a_trait_declaration_without_a_body_is_found_too(self):
        text = "pub trait T {\n    pub(crate) fn a(&self) -> Result<u8, String>;\n}\n"
        self.assertEqual([2], string_errors(text))


class Ratchets(unittest.TestCase):
    def test_a_count_at_its_entry_passes(self):
        self.assertEqual([], ratchet_problems("R", {"a.rs": 2}, {"a.rs": 2}))
        self.assertEqual([], ratchet_problems("R", {}, {}))

    def test_a_count_above_its_entry_or_a_new_file_fails(self):
        problems = ratchet_problems("R", {"a.rs": 3, "b.rs": 1}, {"a.rs": 2})
        self.assertEqual(2, len(problems))
        self.assertIn("a.rs: 3 found, R allows 2: fix the new site", problems[0])
        self.assertIn("b.rs: 1 found, R allows 0", problems[1])

    def test_an_entry_above_reality_must_be_tightened_or_deleted(self):
        problems = ratchet_problems("R", {"a.rs": 1}, {"a.rs": 2, "gone.rs": 4})
        self.assertEqual(2, len(problems))
        self.assertIn("a.rs: 1 found, R allows 2: tighten the entry", problems[0])
        self.assertIn("gone.rs: 0 found, R allows 4: tighten the entry (delete it)", problems[1])


class FileClassification(unittest.TestCase):
    def test_test_files_are_recognised_by_name_and_directory(self):
        src = Path("/r/src")
        for name in (
            "a/tests.rs", "a/b_tests.rs", "supervisor/tests/mod.rs", "testkit/mod.rs", "test_ports.rs",
        ):
            self.assertTrue(is_test_file(src / name, src), name)
        for name in ("a/mod.rs", "a/tester.rs", "contests.rs", "tui/cockpit/app.rs"):
            self.assertFalse(is_test_file(src / name, src), name)

    def test_blanking_keeps_offsets_so_a_path_value_can_be_read_back(self):
        text = '#[path = "../src/test_ports.rs"] // c\n'
        self.assertEqual(len(text), len(strip_comments_and_strings(text)))
        self.assertEqual(len(text), len(blanked(text)))


# =============================================================================================
# T50 (M1.5 phase 7): every process call and every OS fact goes through `platform` (rule 6)
#
# Check 8: no bare `.spawn()`, `.output()` or `.status()` on a `Command` outside `src/platform/`.
# Check 9: no string literal naming a path below `/proc`, `/sys` or `/dev` outside `src/platform/`.
# Both are ratchets with a reason per allowed site, read from production code (test items,
# comments and test files are not looked at). Both hold their exceptions to a dict that may only
# fall; an exception is a site that cannot go through `platform`, and its reason says why.
# =============================================================================================

# Check 8. Production files outside `src/platform/` that call `.spawn()`, `.output()` or
# `.status()` on a `Command`: `(count, reason)`. Everything else starts its child through
# `platform::process` (`spawn_owned`, `OwnedProcess::wait_with_output_within`, `spawn_detached`) or
# `process_lifecycle` (backends and the bounded GPU helper).
BARE_PROCESS_CALLS: dict[str, tuple[int, str]] = {
    "src/host_performance.rs": (
        1,
        "allowed by rule 6, which names the protected runner: it chooses its process group itself "
        "(it keeps its caller's group when a terminal is attached, where `spawn_owned` would "
        "always add one and break job control), arms `die_with_owner` and forks on the main "
        "thread of the command",
    ),
}

# Check 9. Production files outside `src/platform/` with a string literal that names a path below
# `/proc`, `/sys` or `/dev`: `(count, reason)`. There are none: the process, memory, boot, sysfs
# and terminal facts live in `platform::{process, machine, tty}`.
OS_PATH_LITERALS: dict[str, tuple[int, str]] = {}

COMMAND_CALL = re.compile(r"\.\s*(?:spawn|output|status)\s*\(\s*\)")
LAST_NAME = re.compile(r"(\w+)\s*$")
# `use std::process::Command as Cmd` names the type something else.
COMMAND_ALIAS = re.compile(r"\bCommand\s+as\s+(\w+)")
# A function that returns a `Command`, or a `Result` of one whose error follows it:
# `fn daemon_command(..) -> Command`, `fn daemon_command(..) -> Result<Command, E>`.
COMMAND_FUNCTION = re.compile(
    r"\bfn\s+(\w+)\b[^{;]*?->\s*(?:(?:\w+\s*::\s*)*Result\s*<\s*)?(?:\w+\s*::\s*)*(\w+)\s*"
    r"(?:,[^{;]*?)?>?\s*(?:where\b|\{|;)"
)


def command_types(code: str) -> list[str]:
    """`Command` and every name `use .. Command as <name>` gives it in the code."""
    return sorted({"Command"} | set(COMMAND_ALIAS.findall(code)), key=lambda name: (-len(name), name))


def command_builders(text: str) -> set[str]:
    """Names of the functions in `text` (production code) that return a `Command`.

    Their callers hold a `Command` that no `Command::new` shows, so check 8 takes the names of
    the whole tree: a command built in `daemon_launch` and run in another module is seen there.
    """
    code = production_text(text)
    types = command_types(code)
    return {name for name, returned in COMMAND_FUNCTION.findall(code) if returned in set(types)}


def expression_before(code: str, end: int) -> str:
    """The text of the expression that ends at `end`: back to the `;`, `,`, `{`, `}` or unmatched
    opening bracket that starts it. Brackets inside are skipped, so a chain of calls is one piece.
    """
    depth, index = 0, end
    while index > 0:
        char = code[index - 1]
        if char in ")]":
            depth += 1
        elif char in "([":
            if depth == 0:
                break
            depth -= 1
        elif char in ";,{}" and depth == 0:
            break
        index -= 1
    return code[index:end]


def bare_process_calls(text: str, builders: frozenset[str] | set[str] = frozenset()) -> list[int]:
    """Lines in production code where a `Command` is run by `.spawn()`, `.output()` or
    `.status()` (check 8).

    A call is on a `Command` when the expression it ends starts from `Command::new(..)` or from a
    call of a function in `builders` (the functions that return a `Command`, see
    `command_builders`), or ends in a name that the file binds to one (`let mut command =
    Command::new(..)`, `let mut command = daemon_command(..)`) or declares as one
    (`command: &mut Command`). `use .. Command as Cmd` is followed. Another receiver
    (`response.status()`, `tray.spawn()`) is left alone. A `Command` that reaches a method
    through any other route (a closure result, a generic parameter) is not seen; review
    catches that.
    """
    code = production_text(text)
    types = command_types(code)
    mentioned = [*types, *map(re.escape, sorted(builders))]
    if not re.search(rf"\b(?:{'|'.join(mentioned)})\b", code):
        return []
    # What makes a `Command`: `Command::new` (under any alias) or a call of a builder.
    makes = [rf"(?:{'|'.join(types)})\s*::\s*new\b"]
    if builders:
        makes.append(rf"(?:{'|'.join(map(re.escape, sorted(builders)))})\s*\(")
    makes = "|".join(makes)
    binding = re.compile(
        rf"\b(\w+)\s*(?::\s*&?\s*(?:mut\s+)?(?:\w+\s*::\s*)*(?:{'|'.join(types)})\b"
        rf"|=\s*(?:\w+\s*::\s*)*(?:{makes}))"
    )
    names = {match.group(1) for match in binding.finditer(code)}
    producer = re.compile(rf"\b(?:{makes})")
    lines = []
    for call in COMMAND_CALL.finditer(code):
        chain = expression_before(code, call.start())
        last = LAST_NAME.search(chain)
        if producer.search(chain) or (last and last.group(1) in names):
            lines.append(line_of(code, call.start()))
    return lines


# The path starts a literal or follows a character that cannot be part of a path, and ends at a
# `/` or at the end of the literal (`"/proc"`, `"/proc/{pid}/stat"`; not `"/procs.py"`).
OS_PATH = re.compile(r"(?<![\w.\-/])/(?:proc|sys|dev)(?:/|(?![\w.\-]))")


def os_path_literals(text: str) -> list[int]:
    """Lines in production code with a string literal that names a path below `/proc`, `/sys` or
    `/dev`, or one of those directories (check 9).

    The blanking helper keeps the string literals (`keep_strings`) and blanks comments and char
    literals; a `//` inside a string is not a comment. Test items are the ones the usual helper
    removes: a literal is in one when the nearest code character before it was blanked there.
    """
    kept = strip_comments_and_strings(text, keep_strings=True)
    blank = strip_comments_and_strings(text)
    production = production_text(text)
    lines = []
    for match in OS_PATH.finditer(kept):
        before = match.start()
        while before > 0 and blank[before - 1].isspace():
            before -= 1
        if before > 0 and production[before - 1].isspace():
            continue  # inside a test item
        lines.append(line_of(kept, match.start()))
    return lines


def scan_outside_platform(src: Path, detector) -> dict[str, int]:
    """Per-file number of findings of `detector` in the production files outside `src/platform/`."""
    outside = [
        path for path in production_files(src) if path.relative_to(src).parts[0] != "platform"
    ]
    return scan_counts(outside, detector)


def scan_bare_process_calls(src: Path) -> dict[str, int]:
    """Check 8 over the tree: the builders of `Command`s are collected from every production file,
    because a command is built in one module and run in another."""
    builders: set[str] = set()
    for path in production_files(src):
        builders |= command_builders(path.read_text(encoding="utf-8"))
    return scan_outside_platform(src, lambda text: bare_process_calls(text, builders))


def counts_of(allowed: dict[str, tuple[int, str]]) -> dict[str, int]:
    return {path: count for path, (count, _reason) in allowed.items()}


class ProcessBoundaryGate(unittest.TestCase):
    def test_8_every_process_is_started_through_platform(self):
        found = in_each(scan_bare_process_calls)
        problems = ratchet_problems("BARE_PROCESS_CALLS", found, counts_of(BARE_PROCESS_CALLS))
        self.assertEqual(
            [],
            problems,
            failure(
                "bare `.spawn()` / `.output()` / `.status()` on a Command outside src/platform/ "
                "(start it with platform::process::spawn_owned, OwnedProcess::wait_with_output_within or "
                "process_lifecycle)",
                problems,
            ),
        )

    def test_9_no_os_path_is_named_outside_platform(self):
        found = in_each(lambda src: scan_outside_platform(src, os_path_literals))
        problems = ratchet_problems("OS_PATH_LITERALS", found, counts_of(OS_PATH_LITERALS))
        self.assertEqual(
            [],
            problems,
            failure(
                'a "/proc/", "/sys/" or "/dev/" path outside src/platform/ (ask a function of '
                "platform::process, platform::machine or platform::tty)",
                problems,
            ),
        )

    def test_every_exception_has_a_reason(self):
        for name, allowed in (("BARE_PROCESS_CALLS", BARE_PROCESS_CALLS), ("OS_PATH_LITERALS", OS_PATH_LITERALS)):
            for path, (count, reason) in allowed.items():
                self.assertGreater(count, 0, f"{name}[{path}]")
                self.assertGreater(len(reason.split()), 5, f"{name}[{path}] needs a reason")


class ProcessBoundaryDetectors(unittest.TestCase):
    def test_a_command_run_by_spawn_output_or_status_is_found(self):
        text = (
            'fn a() { Command::new("x").arg(1).spawn(); }\n'
            'fn b() { std::process::Command::new("x").output(); }\n'
            'fn c() {\n    let mut command = Command::new("x");\n    command.arg(1);\n'
            "    command.status();\n}\n"
            "fn d(process: &mut Command) { process.spawn(); }\n"
            "fn e(command: &mut Command) { retry(|| command.spawn()); }\n"
            "struct S { child: Command }\nfn f(s: S) { s.child.output(); }\n"
        )
        self.assertEqual([1, 2, 6, 8, 9, 11], bare_process_calls(text))

    def test_other_receivers_comments_strings_and_test_items_are_left_alone(self):
        text = (
            "use std::process::Command;\n"
            "fn a(response: Response) { response.status(); self.status(); tray.spawn(); }\n"
            '// Command::new("x").spawn()\nfn b() { let s = "Command::new(x).spawn()"; }\n'
            'fn c() { let c = Command::new("x"); platform::process::spawn_owned(&mut c); }\n'
            '#[cfg(test)]\nmod tests { fn t() { Command::new("x").spawn(); } }\n'
        )
        self.assertEqual([], bare_process_calls(text))

    def test_a_command_returned_by_a_builder_is_found_where_it_is_run(self):
        builders = command_builders(
            "pub(crate) fn daemon_command(a: &Path) -> Command { todo() }\n"
            "fn idle<T>(x: T) -> std::process::Command\nwhere\n    T: Into<u8>,\n{ todo() }\n"
            "fn other() -> Child { todo() }\nfn text() -> String { todo() }\n"
            "pub(crate) fn fallible(a: &Path) -> Result<Command, SocketPathError> { todo() }\n"
            "fn io_form() -> io::Result<std::process::Command> { todo() }\n"
            "fn listed() -> Vec<Command> { todo() }\nfn kept() -> Result<Child, Error> { todo() }\n"
        )
        self.assertEqual({"daemon_command", "idle", "fallible", "io_form"}, builders)
        text = (
            "use std::process::Command;\n"
            "fn a() { daemon_launch::daemon_command(&p).spawn(); }\n"
            "fn b() {\n    let mut command = daemon_command(&p);\n    command.arg(1);\n"
            "    command.output();\n}\n"
            "fn c() { let mut child = idle(1); platform::process::spawn_owned(&mut child); }\n"
            "fn d() { other_tool().spawn(); }\n"
        )
        self.assertEqual([2, 6], bare_process_calls(text, builders))
        self.assertEqual([], bare_process_calls(text), "without the builders only Command::new shows")

    def test_a_command_under_another_name_is_found(self):
        text = (
            "use std::process::Command as Cmd;\n"
            'fn a() { Cmd::new("x").status(); }\n'
            "fn b(c: &mut Cmd) { c.spawn(); }\n"
            "fn make() -> Cmd { todo() }\n"
        )
        self.assertEqual({"make"}, command_builders(text))
        self.assertEqual([2, 3], bare_process_calls(text))

    def test_a_file_without_a_command_is_not_looked_at(self):
        self.assertEqual([], bare_process_calls("fn a() { tray.spawn(); client.status(); }\n"))

    def test_a_file_that_only_calls_a_builder_is_looked_at(self):
        text = "fn a() { let mut c = daemon_command(1); c.status(); }\n"
        self.assertEqual([1], bare_process_calls(text, {"daemon_command"}))

    def test_a_path_below_proc_sys_or_dev_in_a_literal_is_found(self):
        text = (
            'fn a() { std::fs::read_to_string(format!("/proc/{pid}/stat")); }\n'
            'fn b() { read_dir("/proc"); }\n'
            'fn c() { Path::new("/sys").join("class"); }\n'
            'fn d() { open("/dev/tty"); }\n'
            'const E: &str = "cat /sys/kernel/x";\n'
        )
        self.assertEqual([1, 2, 3, 4, 5], os_path_literals(text))

    def test_a_slash_pair_inside_a_string_does_not_hide_the_rest_of_the_line(self):
        text = (
            'fn a() { let url = "http://host"; open("/dev/nvidia0"); }\n'
            'fn b() { let glob = "/*"; read("/sys/class"); } // "/proc/x"\n'
            'fn c() { let both = ("//", "/proc/self"); }\n'
        )
        self.assertEqual([1, 2, 3], os_path_literals(text))

    def test_similar_names_comments_and_test_items_are_not_os_paths(self):
        text = (
            'const A: &str = "strata_control/procs.py";\nconst B: &str = "/devices/x";\n'
            'const C: &str = "/usr/dev/x";\nconst D: &str = "proc/self";\n'
            '// reads "/proc/self/stat"\n/// the "/dev/tty" device\n'
            '#[cfg(test)]\nmod tests {\n    fn t() { read("/proc/self/stat"); }\n}\n'
            'fn p() { let _ = "/sys/ok"; }\n'
        )
        self.assertEqual([11], os_path_literals(text))

    def test_a_test_item_between_two_production_literals_hides_only_its_own(self):
        text = (
            'fn a() { open("/dev/null"); }\n'
            '#[cfg(test)]\nfn t() { open("/dev/zero"); }\n'
            'fn b() { open("/dev/tty"); }\n'
        )
        self.assertEqual([1, 4], os_path_literals(text))


if __name__ == "__main__":
    unittest.main()
