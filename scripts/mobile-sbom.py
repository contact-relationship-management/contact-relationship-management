#!/usr/bin/env python3
"""Write a CycloneDX 1.5 bill of materials for a mobile app (CRM-T404).

    mobile-sbom.py android < gradle-dependencies.txt > sbom/android.cdx.json
    mobile-sbom.py ios Package.swift [more Package.swift or project.pbxproj ...] > sbom/ios.cdx.json

android reads what `./gradlew -q :app:dependencies --configuration releaseRuntimeClasspath` prints: the
versions Gradle resolved for the release build. ios reads the package manifests and the Xcode project and
refuses one that names a remote package, because then the single pinned Lily commit would no longer be the whole list.

Both list the Lily Design System at the commit in lily-design-system.lock. A line that cannot be read is an
error, never left out. Not listed: Gradle plugins and the build tools, the Android and Apple SDKs, and the
platform (BOM) modules, which only choose versions and ship no code.
"""

import json
import re
import sys
from pathlib import Path

LOCK = Path(__file__).resolve().parent.parent / "lily-design-system.lock"
# "+--- group:name[:asked][ -> resolved][ (*)]" at any depth of the tree.
NODE = re.compile(r"^[| ]*[+\\]--- (?P<what>.+?)(?P<mark> \((?:\*|c|n)\))?$")
MODULE = re.compile(r"^(?P<group>[A-Za-z0-9_.\-]+):(?P<name>[A-Za-z0-9_.\-]+)(?::(?P<asked>[^ :]+))?$")


class Unreadable(Exception):
    """A line or a file this cannot turn into a component."""


def lily(lock_text):
    """The Lily Design System as a component, from the text of lily-design-system.lock."""
    found = dict(
        line.split("=", 1) for line in lock_text.splitlines() if "=" in line and not line.startswith("#")
    )
    remote, commit = found.get("remote", ""), found.get("commit", "")
    where = re.fullmatch(r"https://github\.com/([^/]+)/([^/]+?)(?:\.git)?", remote)
    if not where or not re.fullmatch(r"[0-9a-f]{40}", commit):
        raise Unreadable("lily-design-system.lock must name a GitHub remote and a 40-character commit")
    owner, name = where.groups()
    purl = f"pkg:github/{owner}/{name}@{commit}"
    return {"type": "library", "bom-ref": purl, "name": name, "version": commit, "purl": purl}


def gradle_modules(text):
    """The (group, name, version) of each module Gradle resolved, from its dependency tree."""
    modules = set()
    for line in text.splitlines():
        node = NODE.match(line)
        if not node:
            if "---" in line and not set(line) <= {"-"}:
                raise Unreadable(f"not a dependency line: {line!r}")
            continue
        # A constraint names a version without putting the module on the classpath.
        if node["mark"] == " (c)":
            continue
        if node["mark"] == " (n)":
            raise Unreadable(f"Gradle did not resolve: {line!r}")
        asked, arrow, resolved = node["what"].partition(" -> ")
        # A project of this build, or a module replaced by one (Lily, listed by its commit).
        if asked.startswith("project ") or resolved.startswith("project "):
            continue
        module = MODULE.match(asked)
        if not module:
            raise Unreadable(f"not a module: {line!r}")
        version = resolved if arrow else module["asked"]
        if not version or " " in version:
            raise Unreadable(f"no resolved version: {line!r}")
        if module["name"].endswith("-bom"):
            continue
        modules.add((module["group"], module["name"], version))
    if not modules:
        raise Unreadable("no dependencies were read; is this the output of :app:dependencies?")
    return sorted(modules)


def maven_component(group, name, version):
    purl = f"pkg:maven/{group}/{name}@{version}"
    return {"type": "library", "bom-ref": purl, "group": group, "name": name, "version": version, "purl": purl}


def swift_remote_packages(manifest):
    """The .package(...) entries of a Package.swift that are not a local path."""
    # "//" after a colon is the inside of a URL, not a comment.
    without_comments = re.sub(r"(?<!:)//[^\n]*", "", manifest)
    return [
        entry
        for entry in re.findall(r"\.package\s*\(([^)]*)\)", without_comments)
        if not re.search(r"\bpath\s*:", entry)
    ]


def bom(app, components):
    return {
        "bomFormat": "CycloneDX",
        "specVersion": "1.5",
        "version": 1,
        "metadata": {"component": {"type": "application", "bom-ref": app, "name": app}},
        "components": components,
    }


def main(argv):
    if len(argv) >= 2 and argv[1] == "android" and len(argv) == 2:
        components = [maven_component(*module) for module in gradle_modules(sys.stdin.read())]
        components.append(lily(LOCK.read_text()))
        app = "contact-relationship-management-mobile-app-with-kotlin"
    elif len(argv) >= 3 and argv[1] == "ios":
        for path in argv[2:]:
            text = Path(path).read_text()
            if path.endswith(".pbxproj"):
                if "XCRemoteSwiftPackageReference" in text:
                    raise Unreadable(f"{path} names a remote Swift package")
                continue
            remote = swift_remote_packages(text)
            if remote:
                raise Unreadable(f"{path} names a package that is not a local path: {remote[0].strip()}")
        components = [lily(LOCK.read_text())]
        app = "contact-relationship-management-mobile-app-with-swift"
    else:
        print(__doc__, file=sys.stderr)
        return 2
    json.dump(bom(app, components), sys.stdout, indent=2)
    sys.stdout.write("\n")
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main(sys.argv))
    except Unreadable as error:
        print(f"mobile-sbom: {error}", file=sys.stderr)
        sys.exit(1)
