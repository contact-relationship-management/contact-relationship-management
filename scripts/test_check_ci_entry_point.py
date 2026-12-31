#!/usr/bin/env python3
"""Tests for check-ci-entry-point.py: a guard that cannot fail proves nothing (CRM-T185).

    python3 scripts/test_check_ci_entry_point.py
"""
import importlib.util
import re
import sys
import unittest
from pathlib import Path

sys.dont_write_bytecode = True  # no scripts/__pycache__ in the working tree

SPEC = importlib.util.spec_from_file_location(
    "check_ci_entry_point", Path(__file__).with_name("check-ci-entry-point.py")
)
check = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(check)

STAGES = {"fmt", "test", "all", "mutants"}


def commands_bad(commands, matrix=frozenset()):
    bad, _ = check.check_commands("ci.yml", list(enumerate(commands, 1)), STAGES, set(matrix))
    return bad


class Release(unittest.TestCase):
    def test_an_image_is_started_and_used_before_it_is_pushed(self):
        """A pushed image that cannot start is a broken release (CRM-T575)."""
        text = (check.ROOT / ".github/workflows/release.yml").read_text()
        images = text.split("\n  images:\n", 1)[1].split("\n  manifest:\n", 1)[0]
        steps = images.split("\n      - ")
        push = next(i for i, step in enumerate(steps) if "podman push" in step)
        for image, script in (("service", "scripts/image-smoke.sh"), ("ui", "scripts/ui-image-smoke.sh")):
            found = [i for i, step in enumerate(steps) if f"run: {script} " in step]
            self.assertEqual(len(found), 1, script)
            self.assertLess(found[0], push, script)
            self.assertIn(f"if: matrix.name == '{image}'\n", steps[found[0]])
            self.assertNotIn("continue-on-error", steps[found[0]])


class Commands(unittest.TestCase):
    def test_a_call_to_a_stage_passes(self):
        self.assertEqual(commands_bad(["scripts/ci-check.sh fmt"]), [])

    def test_a_check_run_directly_fails(self):
        self.assertIn("cargo test", commands_bad(["cargo test"])[0])

    def test_a_check_chained_onto_an_installer_fails(self):
        self.assertTrue(commands_bad(["rustup component add clippy && cargo clippy"]))
        self.assertTrue(commands_bad(["npm install --global pnpm@11 && pnpm test"]))

    def test_a_check_chained_onto_a_call_fails(self):
        self.assertTrue(commands_bad(["scripts/ci-check.sh fmt && cargo test"]))

    def test_an_unknown_stage_fails(self):
        self.assertIn("does not have", commands_bad(["scripts/ci-check.sh nope"])[0])

    def test_a_listed_installer_passes(self):
        self.assertEqual(commands_bad(["rustup component add clippy"]), [])

    def test_the_pinned_sqlx_cli_passes_and_an_unpinned_one_or_a_chain_fails(self):
        pinned = "cargo install sqlx-cli --version 0.9.0 --locked --no-default-features --features postgres,sqlx-toml"
        self.assertEqual(commands_bad([pinned]), [])
        self.assertTrue(commands_bad([pinned + " && cargo sqlx prepare --check"]))
        self.assertTrue(commands_bad(["cargo install sqlx-cli --locked --no-default-features --features postgres"]))

    def test_a_matrix_call_counts_each_stage(self):
        _, called = check.check_commands(
            "ci.yml", [(1, "scripts/ci-check.sh ${{ matrix.stage }}")], STAGES, {"fmt", "test"}
        )
        self.assertEqual(called, {"fmt", "test"})

    def test_a_matrix_include_entry_names_its_stage(self):
        text = "        include:\n          - { language: rust, stage: \"\" }\n          - { language: java, stage: mobile-kotlin }\n"
        self.assertEqual(check.matrix_stages(text), {"mobile-kotlin"})

    def test_every_node_test_outside_the_apps_is_run_by_a_stage(self):
        """A test that no stage runs shows nothing (CRM-T577)."""
        script = check.ENTRY.read_text()
        tests = sorted(check.ROOT.glob("tests/**/*.test.mjs"))
        self.assertTrue(tests)
        for path in tests:
            self.assertIn(f"node --test {path.relative_to(check.ROOT)}", script)

    def test_no_workflow_calls_a_stage_listed_as_local_only(self):
        workflows = sorted((check.ROOT / ".github/workflows").glob("*.yml"))
        self.assertTrue(workflows)
        for path in workflows:
            text = path.read_text()
            called = set(re.findall(r"scripts/ci-check\.sh (mobile-[a-z]+|bench)", text))
            called |= set(re.findall(r"stage: (mobile-[a-z]+)", text))
            self.assertEqual(called & set(check.LOCAL_ONLY), set(), path.name)

    def test_a_matrix_of_an_unknown_stage_fails(self):
        self.assertTrue(commands_bad(["scripts/ci-check.sh ${{ matrix.stage }}"], {"nope"}))


class Parsing(unittest.TestCase):
    def test_run_reads_one_line_and_block_steps(self):
        text = "steps:\n  - run: one\n  - name: x\n    run: |\n      two\n      # note\n      three\n  - run: four\n"
        self.assertEqual([c for _, c in check.run_commands(text)], ["one", "two", "three", "four"])

    def test_woodpecker_reads_every_command(self):
        text = "steps:\n  - name: a\n    commands:\n      # note\n      - one\n      - two\n  - name: b\n    commands:\n      - three\n"
        self.assertEqual([c for _, c in check.woodpecker_commands(text)], ["one", "two", "three"])

    def test_stage_labels_and_the_all_list_are_read(self):
        script = 'ALL_STAGES=(fmt test)\ncase "${stage}" in\n  fmt)\n    ;;\n  test-db)\n    ;;\n  e2e)\n    ;;\n  *)\n    ;;\nesac\n'
        self.assertEqual(check.declared_stages(script), {"fmt", "test-db", "e2e"})
        self.assertEqual(check.all_stages(script), {"fmt", "test"})

    def test_a_multiline_all_list_is_read(self):
        self.assertEqual(check.all_stages("ALL_STAGES=(\n  fmt\n  test\n)\n"), {"fmt", "test"})


class Coverage(unittest.TestCase):
    def test_complete_coverage_passes(self):
        self.assertEqual(check.check_coverage(STAGES, {"fmt", "test", "mutants"}, {"fmt", "test"}), [])

    def test_a_stage_no_workflow_calls_fails(self):
        self.assertIn("no hosted workflow", check.check_coverage(STAGES, {"fmt", "mutants"}, {"fmt", "test"})[0])

    def test_a_stage_all_leaves_out_fails(self):
        self.assertIn("leaves out stage test", check.check_coverage(STAGES, {"fmt", "test", "mutants"}, {"fmt"})[0])

    def test_all_may_not_run_a_stage_it_excludes(self):
        self.assertTrue(check.check_coverage(STAGES, {"fmt", "test", "mutants"}, {"fmt", "test", "mutants"}))


class ThisRepository(unittest.TestCase):
    def test_the_real_files_pass(self):
        self.assertEqual(check.main(), 0)


if __name__ == "__main__":
    unittest.main()
