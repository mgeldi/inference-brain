"""Error display gate: one convention for how an error shows its cause (docs/development/style.md, rule 3).

A `thiserror` variant that wraps a cause (`#[source]` or `#[from]`) is one of two things:

* `#[error(transparent)]`: it only forwards. It shows nothing of its own, so a reporter that
  walks `source()` prints the cause once.
* a message that interpolates the cause (`{source}`, `{0}`, ...): the `Display` text is the whole
  story, which is what the command line, the control API and the event log print. `source()` is
  there for code that matches on the cause, and a reporter prints `Display` only.

A variant that wraps a cause and does neither either hides the cause from every reader of
`Display` or, with a message of its own, leaves a reporter that walks the chain with half a
sentence. The check reads the source text, so it also covers the `cfg(windows)` code.

Run alone: `python3 -B -m unittest tests.test_error_display`.
"""

import re
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
SRC = ROOT / "src"

# Variants that wrap a cause and show something else on purpose, as `path::Enum::Variant`
# relative to `src/`, each with the reason. There are none: a new entry is a convention broken.
EXEMPT: dict[str, str] = {}

ENUM_HEADER = re.compile(
    r"#\[derive\([^\]]*thiserror::Error[^\]]*\)\]\s*(?:#\[[^\]]*\]\s*)*(?:pub(?:\([^)]*\))?\s+)?enum\s+(\w+)[^{]*\{"
)


def matching(text: str, open_at: int) -> int:
    """Index just past the bracket that closes the one at `open_at`, strings and chars skipped."""
    opener = text[open_at]
    closer = {"(": ")", "[": "]", "{": "}"}[opener]
    depth, i = 0, open_at
    while i < len(text):
        char = text[i]
        if char == '"':
            i += 1
            while i < len(text) and text[i] != '"':
                i += 2 if text[i] == "\\" else 1
        elif char == opener:
            depth += 1
        elif char == closer:
            depth -= 1
            if depth == 0:
                return i + 1
        i += 1
    return len(text)


def without_comment_lines(text: str) -> str:
    return "\n".join(line for line in text.split("\n") if not line.lstrip().startswith("//"))


def split_variants(body: str) -> list[str]:
    """The top-level, comma-separated chunks of an enum body: one per variant."""
    chunks, start, i = [], 0, 0
    while i < len(body):
        char = body[i]
        if char == '"':
            i += 1
            while i < len(body) and body[i] != '"':
                i += 2 if body[i] == "\\" else 1
        elif char in "({[":
            i = matching(body, i) - 1
        elif char == ",":
            chunks.append(body[start:i])
            start = i + 1
        i += 1
    chunks.append(body[start:])
    return [chunk.strip() for chunk in chunks if chunk.strip()]


def attribute_text(chunk: str, name: str) -> str | None:
    """The inside of the first `#[name(...)]` of a variant chunk."""
    found = re.search(rf"#\[{name}\(", chunk)
    if found is None:
        return None
    open_at = found.end() - 1
    return chunk[open_at + 1 : matching(chunk, open_at) - 1]


def cause_field(chunk: str) -> str | None:
    """The field that holds the cause: its name, its index in a tuple variant, or None."""
    head = re.sub(r"#\[[^\]]*\]", "", chunk)  # a variant's attributes hold no brackets of their own
    shape = re.search(r"\b[A-Z]\w*\s*([({])", head)
    if shape is None:
        return None
    open_at = chunk.rindex(shape.group(1), 0, chunk.index(shape.group(0).strip().split()[0]) + len(shape.group(0)))
    fields = chunk[open_at + 1 : matching(chunk, open_at) - 1]
    if shape.group(1) == "(":
        for index, field in enumerate(split_variants(fields)):
            if re.search(r"#\[(?:source|from)\b", field):
                return str(index)
        return None
    marked = re.search(r"#\[(?:source|from)\b[^\]]*\]\s*(?:pub\s+)?(\w+)\s*:(?!:)", fields)
    if marked:
        return marked.group(1)
    return "source" if re.search(r"\bsource\s*:(?!:)", fields) else None


def causes(path: Path):
    """Each variant that wraps a cause: (enum name, variant chunk, cause field)."""
    text = without_comment_lines(path.read_text(encoding="utf-8"))
    for header in ENUM_HEADER.finditer(text):
        open_at = header.end() - 1
        body = text[open_at + 1 : matching(text, open_at) - 1]
        for chunk in split_variants(body):
            cause = cause_field(chunk)
            if cause is not None:
                yield header.group(1), chunk, cause


def violations(path: Path) -> list[str]:
    found = []
    for enum, chunk, cause in causes(path):
        message = attribute_text(chunk, "error")
        if message is None or message.strip().startswith("transparent"):
            continue
        mentions = (
            re.search(rf"\{{{cause}(?::[^}}]*)?\}}|\.{cause}\b", message)
            if cause.isdigit()
            else re.search(rf"\b{re.escape(cause)}\b", message)
        )
        if mentions:
            continue
        name = re.search(r"\b([A-Z]\w*)\b", re.sub(r"#\[.*?\]", "", chunk, flags=re.S))
        key = f"{path.relative_to(SRC)}::{enum}::{name.group(1) if name else '?'}"
        if key not in EXEMPT:
            found.append(f"{key}: wraps `{cause}` but its message does not show it")
    return found


class ErrorDisplayGate(unittest.TestCase):
    def test_a_variant_that_wraps_a_cause_is_transparent_or_shows_it(self):
        found = [item for path in sorted(SRC.rglob("*.rs")) for item in violations(path)]
        self.assertEqual(found, [], "\n".join(found))

    def test_the_gate_inspects_the_causes_of_the_whole_tree(self):
        wrapped = sum(1 for path in SRC.rglob("*.rs") for _ in causes(path))
        # 267 variants wrapped a cause when the gate was written; far fewer means it stopped seeing.
        self.assertGreater(wrapped, 250, wrapped)

    def test_the_exemptions_are_empty(self):
        self.assertEqual(EXEMPT, {}, "a variant that breaks the convention is fixed, not listed")

    def test_the_check_sees_a_variant_that_hides_its_cause(self):
        sample = SRC / "sample.rs"
        original = Path.read_text
        cases = {
            '#[error("cannot read")] Read { #[source] source: io::Error },': 1,
            '#[error("cannot read: {source}")] Read { #[source] source: io::Error },': 0,
            "#[error(transparent)] Io(#[from] io::Error),": 0,
            '#[error("failed")] Io(#[from] io::Error),': 1,
            '#[error("failed: {0}")] Io(#[from] io::Error),': 0,
            '#[error("failed: {}", .0)] Io(#[from] io::Error),': 0,
            '#[error("plain")] Plain,': 0,
        }
        for variant, expected in cases.items():
            text = f"#[derive(Debug, thiserror::Error)]\nenum E {{\n    {variant}\n}}\n"
            Path.read_text = lambda self, *a, **k: text if self == sample else original(self, *a, **k)
            try:
                self.assertEqual(len(violations(sample)), expected, variant)
            finally:
                Path.read_text = original


if __name__ == "__main__":
    unittest.main()
