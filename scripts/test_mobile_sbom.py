#!/usr/bin/env python3
"""Tests for mobile-sbom.py."""

import importlib.util
import unittest
from pathlib import Path

spec = importlib.util.spec_from_file_location("sbom", Path(__file__).with_name("mobile-sbom.py"))
sbom = importlib.util.module_from_spec(spec)
spec.loader.exec_module(sbom)

TREE = """
------------------------------------------------------------
Project ':app'
------------------------------------------------------------

releaseRuntimeClasspath - Runtime classpath of '/release'.
+--- org.jetbrains.kotlin:kotlin-stdlib:2.4.21
|    \\--- org.jetbrains:annotations:13.0 -> 23.0.0
+--- project ':core'
|    +--- org.jetbrains.kotlinx:kotlinx-serialization-json:1.13.0
|    |    +--- org.jetbrains.kotlinx:kotlinx-serialization-bom:1.13.0
|    |    |    \\--- org.jetbrains.kotlinx:kotlinx-serialization-core:9.9.9 (c)
|    |    \\--- org.jetbrains.kotlin:kotlin-stdlib:2.4.10 -> 2.4.21 (*)
+--- io.github.lilydesignsystem:lily-compose:0.1.0 -> project ':lily-design-system-kotlin:lily-compose'
|    \\--- androidx.compose.foundation:foundation -> 1.13.0
\\--- androidx.compose:compose-bom:2026.11.01
"""

LOCK = "# pinned\nremote=https://github.com/LilyDesignSystem/lily-design-system.git\ncommit=" + "a" * 40 + "\n"


class Gradle(unittest.TestCase):
    def test_each_module_is_listed_once_at_the_version_gradle_resolved(self):
        self.assertEqual(
            sbom.gradle_modules(TREE),
            [
                ("androidx.compose.foundation", "foundation", "1.13.0"),
                ("org.jetbrains", "annotations", "23.0.0"),
                ("org.jetbrains.kotlin", "kotlin-stdlib", "2.4.21"),
                ("org.jetbrains.kotlinx", "kotlinx-serialization-json", "1.13.0"),
            ],
        )

    def test_a_constraint_a_platform_and_a_project_are_not_components(self):
        names = {name for _, name, _ in sbom.gradle_modules(TREE)}
        self.assertNotIn("kotlinx-serialization-core", names)
        self.assertNotIn("compose-bom", names)
        self.assertNotIn("lily-compose", names)

    def test_a_line_that_cannot_be_read_is_an_error(self):
        for line in ("+--- what is this", "+--- group:name", "+--- group:name:1.0 (n)"):
            with self.assertRaises(sbom.Unreadable, msg=line):
                sbom.gradle_modules(TREE + line + "\n")

    def test_no_dependencies_is_an_error(self):
        with self.assertRaises(sbom.Unreadable):
            sbom.gradle_modules("BUILD SUCCESSFUL\n")

    def test_a_component_names_its_package_url(self):
        self.assertEqual(
            sbom.maven_component("org.jetbrains", "annotations", "23.0.0")["purl"],
            "pkg:maven/org.jetbrains/annotations@23.0.0",
        )


class Lily(unittest.TestCase):
    def test_lily_is_listed_at_the_pinned_commit(self):
        self.assertEqual(
            sbom.lily(LOCK)["purl"], "pkg:github/LilyDesignSystem/lily-design-system@" + "a" * 40
        )

    def test_a_lock_without_a_whole_commit_is_an_error(self):
        with self.assertRaises(sbom.Unreadable):
            sbom.lily(LOCK.replace("a" * 40, "main"))


class Swift(unittest.TestCase):
    def test_a_local_package_is_not_remote(self):
        self.assertEqual(sbom.swift_remote_packages('.package(name: "Lily", path: "../vendor/lily"),'), [])

    def test_a_remote_package_is_found_and_a_commented_one_is_not(self):
        manifest = '// .package(url: "https://example.invalid/a", from: "1.0.0")\n.package(url: "https://example.invalid/b", from: "2.0.0")'
        self.assertEqual(len(sbom.swift_remote_packages(manifest)), 1)


if __name__ == "__main__":
    unittest.main()
