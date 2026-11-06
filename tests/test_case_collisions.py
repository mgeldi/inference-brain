"""No two tracked files in one directory may share a name that differs only by case.

Windows (and macOS by default) resolve paths without regard to case: next to `EnergyCard.tsx`
a helper called `energyCard.ts` makes `import './EnergyCard'` resolve to the helper there, and the
front end fails to build on Windows while it builds on Linux. The rule is per directory and per
stem (the name before its first dot), so `Card.tsx` and `card.ts` collide as well as `A.ts` and `a.ts`.
"""
import collections
import subprocess
import unittest
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def tracked() -> list[str]:
    out = subprocess.run(["git", "ls-files", "-z"], cwd=ROOT, check=True, capture_output=True).stdout
    return [path for path in out.decode().split("\0") if path]


def collisions(paths: list[str]) -> list[list[str]]:
    groups: dict[tuple[str, str], list[str]] = collections.defaultdict(list)
    for path in paths:
        parent, _, name = path.rpartition("/")
        groups[(parent.lower(), name.split(".")[0].lower())].append(path)
    return [sorted(group) for group in groups.values() if len({p.rpartition("/")[2].split(".")[0] for p in group}) > 1]


class CaseCollisionTest(unittest.TestCase):
    def test_no_two_names_in_a_directory_differ_only_by_case(self) -> None:
        self.assertEqual(collisions(tracked()), [], "rename one of each pair: Windows cannot tell them apart")

    def test_the_rule_sees_a_stem_that_differs_by_case(self) -> None:
        found = collisions(["ui/EnergyCard.tsx", "ui/energyCard.ts", "ui/other.ts", "x/Card.ts", "y/card.ts"])
        self.assertEqual(found, [["ui/EnergyCard.tsx", "ui/energyCard.ts"]])


if __name__ == "__main__":
    unittest.main()
