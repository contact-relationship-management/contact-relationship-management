#!/usr/bin/env python3
"""Tests for check-actions-pinned.py: which files and registries it reads (CRM-T423)."""
import importlib.util
import subprocess
import tempfile
import unittest
from pathlib import Path

SPEC = importlib.util.spec_from_file_location("check", Path(__file__).with_name("check-actions-pinned.py"))
check = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(check)

DIGEST = "@sha256:" + "0" * 64


class Images(unittest.TestCase):
    def found(self, name: str, text: str) -> list[str]:
        """What the check says of a repository holding one file."""
        with tempfile.TemporaryDirectory() as directory:
            root = Path(directory)
            path = root / name
            path.parent.mkdir(parents=True, exist_ok=True)
            path.write_text(text)
            subprocess.run(["git", "init", "-q"], cwd=root, check=True)
            subprocess.run(["git", "add", "."], cwd=root, check=True)
            before, check.ROOT = check.ROOT, root
            try:
                return check.unpinned_images()
            finally:
                check.ROOT = before

    def test_a_script_in_bin_is_read(self):
        self.assertEqual(len(self.found("bin/tool", "podman run docker.io/library/redis:8\n")), 1)
        self.assertEqual(self.found("bin/tool", f"podman run docker.io/library/redis:8{DIGEST}\n"), [])

    def test_only_the_top_bin_is_scripts(self):
        self.assertEqual(self.found("docs/bin/note", "docker.io/library/redis:8\n"), [])

    def test_every_registry_we_pull_from_is_known(self):
        for registry in ("docker.io", "quay.io", "ghcr.io", "gcr.io"):
            self.assertEqual(len(self.found("scripts/x.sh", f"podman pull {registry}/a/b:1\n")), 1, registry)


class ThisRepository(unittest.TestCase):
    def test_the_real_files_pass(self):
        self.assertEqual(check.unpinned_images(), [])


if __name__ == "__main__":
    unittest.main()
