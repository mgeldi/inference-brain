"""The test inventory compares the multiset of leaf test names, so moves are free and losses are not."""
import importlib.util
import unittest
from collections import Counter
from pathlib import Path

SCRIPT = Path(__file__).resolve().parents[1] / "scripts" / "test-inventory.py"


def load_inventory():
    spec = importlib.util.spec_from_file_location("test_inventory", SCRIPT)
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


inventory = load_inventory()

LIST_OUTPUT = """\
config::tests::parses_a_catalog: test
supervisor::tests::switch_keeps_the_port: test
supervisor_cache_tests::switch_keeps_the_port: test
platform::fs::tests::bench_write: benchmark
helper_not_a_test_line

2 tests, 1 benchmark
"""


class TestInventoryTests(unittest.TestCase):
    def test_parse_list_counts_leaf_names(self):
        names = inventory.parse_list(LIST_OUTPUT)

        self.assertEqual(
            names,
            Counter({"parses_a_catalog": 1, "switch_keeps_the_port": 2}),
        )

    def test_compare_reports_removed_and_added(self):
        saved = Counter({"kept": 1, "lost": 1, "twice": 2})
        current = Counter({"kept": 1, "twice": 1, "gained": 1})

        removed, added = inventory.compare(saved, current, {})

        self.assertEqual(removed, Counter({"lost": 1, "twice": 1}))
        self.assertEqual(added, Counter({"gained": 1}))

    def test_compare_is_clean_when_a_test_only_changes_module(self):
        saved = inventory.parse_list("old_module::tests::moved: test\n")
        current = inventory.parse_list("new_module::tests::moved: test\n")

        self.assertEqual(inventory.compare(saved, current, {}), (Counter(), Counter()))

    def test_rename_flag_maps_old_to_new(self):
        renames = inventory.parse_renames(["old_name=new_name", "a=b"])
        saved = Counter({"old_name": 1, "a": 2, "same": 1})
        current = Counter({"new_name": 1, "b": 2, "same": 1})

        self.assertEqual(renames, {"old_name": "new_name", "a": "b"})
        self.assertEqual(inventory.compare(saved, current, renames), (Counter(), Counter()))
        removed, added = inventory.compare(saved, current, {})
        self.assertEqual(removed, Counter({"old_name": 1, "a": 2}))
        self.assertEqual(added, Counter({"new_name": 1, "b": 2}))

    def test_rename_flag_rejects_a_malformed_pair(self):
        with self.assertRaises(ValueError):
            inventory.parse_renames(["no-equals-sign"])

    def test_save_file_round_trips(self):
        names = Counter({"b": 2, "a": 1})

        self.assertEqual(inventory.parse_saved(inventory.format_saved(names)), names)


if __name__ == "__main__":
    unittest.main()
