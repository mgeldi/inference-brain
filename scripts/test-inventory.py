#!/usr/bin/env python3
"""Compare the set of tests before and after a change that moves code.

    scripts/test-inventory.py save FILE
    scripts/test-inventory.py compare FILE [--rename old=new]...
    scripts/test-inventory.py count

The inventory is the multiset of leaf test names from `cargo test --locked -- --list
--format terse` over every test binary: `a::b::name` is `name`, so a test that only changes
module is not a difference, while one that is dropped, added, duplicated or renamed is.
`compare` exits 1 when names were removed or added; `--rename old=new` accepts a rename the
change meant to make (old as saved, new as listed now). Exit 2 means the tool itself failed.
"""
import argparse
import subprocess
import sys
from collections import Counter
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]
LIST_COMMAND = ["cargo", "test", "--locked", "--", "--list", "--format", "terse"]
TEST_SUFFIX = ": test"


def parse_list(text):
    """Leaf test names, counted, from the output of a terse `--list` run."""
    names = Counter()
    for line in text.splitlines():
        if line.endswith(TEST_SUFFIX):
            names[line[: -len(TEST_SUFFIX)].rsplit("::", 1)[-1]] += 1
    return names


def parse_renames(pairs):
    """`old=new` strings as a dict; a pair without both sides is a ValueError."""
    renames = {}
    for pair in pairs:
        old, separator, new = pair.partition("=")
        if not separator or not old or not new:
            raise ValueError(f"--rename needs old=new, got {pair!r}")
        renames[old] = new
    return renames


def compare(saved, current, renames):
    """(removed, added) after mapping the saved names through `renames`."""
    expected = Counter()
    for name, count in saved.items():
        expected[renames.get(name, name)] += count
    return expected - current, current - expected


def format_saved(names):
    """The save file: one line per test, sorted, so `wc -l` is the count and diffs read."""
    return "".join(f"{name}\n" for name in sorted(names.elements()))


def parse_saved(text):
    return Counter(line for line in text.splitlines() if line)


def list_tests():
    result = subprocess.run(
        LIST_COMMAND, cwd=ROOT, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True
    )
    if result.returncode != 0:
        tail = "\n".join(result.stderr.splitlines()[-20:])
        raise RuntimeError(f"{' '.join(LIST_COMMAND)} failed with status {result.returncode}:\n{tail}")
    return parse_list(result.stdout)


def describe(title, names):
    lines = [f"{title} ({sum(names.values())}):"]
    lines += [f"  {name}" + (f" (x{count})" if count > 1 else "") for name, count in sorted(names.items())]
    return "\n".join(lines)


def run_save(args):
    names = list_tests()
    Path(args.file).write_text(format_saved(names))
    print(f"saved {sum(names.values())} test names to {args.file}")
    return 0


def run_compare(args):
    renames = parse_renames(args.rename)
    saved = parse_saved(Path(args.file).read_text())
    current = list_tests()
    removed, added = compare(saved, current, renames)
    summary = (
        f"saved {sum(saved.values())}, now {sum(current.values())}, "
        f"removed {sum(removed.values())}, added {sum(added.values())}, "
        f"renamed {len(renames)}"
    )
    if not removed and not added:
        print(f"test inventory unchanged: {summary}")
        return 0
    for title, names in (("removed", removed), ("added", added)):
        if names:
            print(describe(title, names))
    print(f"test inventory differs: {summary}")
    return 1


def run_count(_args):
    print(sum(list_tests().values()))
    return 0


def build_parser():
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    commands = parser.add_subparsers(dest="command", required=True)
    save = commands.add_parser("save", help="write the current inventory to FILE")
    save.add_argument("file")
    save.set_defaults(run=run_save)
    check = commands.add_parser("compare", help="exit 1 if the inventory differs from FILE")
    check.add_argument("file")
    check.add_argument("--rename", action="append", default=[], metavar="old=new")
    check.set_defaults(run=run_compare)
    count = commands.add_parser("count", help="print the number of tests")
    count.set_defaults(run=run_count)
    return parser


def main(argv=None):
    args = build_parser().parse_args(argv)
    try:
        return args.run(args)
    except (OSError, RuntimeError, ValueError) as error:
        print(f"test-inventory: {error}", file=sys.stderr)
        return 2


if __name__ == "__main__":
    sys.exit(main())
