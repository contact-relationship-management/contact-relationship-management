#!/usr/bin/env python3
"""Tests for check-crypto-inventory.py."""

import importlib.util
import unittest
from pathlib import Path

spec = importlib.util.spec_from_file_location(
    "inventory", Path(__file__).with_name("check-crypto-inventory.py")
)
inventory = importlib.util.module_from_spec(spec)
spec.loader.exec_module(inventory)

TABLE = """
## Cryptographic dependencies

| Dependency | Use |
| --- | --- |
| `sha2` | hashes, see `other` |

## After
| `ignored` | |
"""


class Inventory(unittest.TestCase):
    def test_names_come_from_the_first_column_of_the_section(self):
        self.assertEqual(inventory.named(TABLE), {"sha2"})

    def test_a_new_dependency_fails(self):
        found = inventory.problems({"sha2", "ring"}, {"sha2"}, frozenset())
        self.assertEqual(len(found), 1)
        self.assertTrue(found[0].startswith("ring:"))

    def test_stale_names_fail(self):
        found = inventory.problems(set(), {"sha2"}, frozenset({"serde"}))
        self.assertEqual(len(found), 2)

    def test_a_missing_table_fails(self):
        self.assertTrue(inventory.problems(set(), set(), frozenset()))

    def test_conflicting_classifications_fail(self):
        found = inventory.problems({"sha2"}, {"sha2"}, frozenset({"sha2"}))
        self.assertEqual(found, ["sha2: both in the inventory and classed as no cryptography"])

    def test_this_repository_passes(self):
        self.assertEqual(inventory.main(), 0)


if __name__ == "__main__":
    unittest.main()
