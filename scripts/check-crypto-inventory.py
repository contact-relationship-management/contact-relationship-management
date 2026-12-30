#!/usr/bin/env python3
"""CRM-R114: the cryptography inventory cannot go stale.

Every runtime dependency of the Rust crates and the web UI is either named in the
table "Cryptographic dependencies" of spec/post-quantum-cryptography/inventory.md
or listed below as doing no cryptography. A new dependency is neither, so it fails
here until someone has looked at it. A name that is listed and no longer a
dependency fails too.
"""

import json
import re
import sys
import tomllib
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
INVENTORY = ROOT / "spec/post-quantum-cryptography/inventory.md"
CARGO = [
    "contact-relationship-management-service-with-rust/Cargo.toml",
    "contact-relationship-management-service-with-rust/contact-relationship-management-domain/Cargo.toml",
    "contact-relationship-management-matcher-with-rust/Cargo.toml",
]
NPM = ["contact-relationship-management-ui-with-svelte/package.json"]

# Looked at, and doing no cryptography of their own and carrying no connection.
NOT_CRYPTO = {
    "async-trait", "axa-sveltekit-bff", "axum", "base64", "clap", "contact-relationship-management-domain",
    "contact-relationship-management-matcher", "csv", "entity-ref", "futures-util", "jiff", "prometheus",
    "schemars", "serde", "serde_json", "strsim", "thiserror", "tokio", "tower", "tracing",
    "unicode-normalization", "url", "csv-parse",
}
# Presentation only.
NOT_CRYPTO_PREFIXES = ("@lilydesignsystem/",)


def dependencies(root=ROOT):
    found = set()
    for manifest in CARGO:
        data = tomllib.loads((root / manifest).read_text(encoding="utf-8"))
        tables = [data] + list(data.get("target", {}).values())
        for table in tables:
            for name, spec in table.get("dependencies", {}).items():
                package = spec.get("package") if isinstance(spec, dict) else None
                found.add(package or name)
    for manifest in NPM:
        data = json.loads((root / manifest).read_text(encoding="utf-8"))
        found.update(data.get("dependencies", {}))
    return found


def named(text):
    """The backticked names in the first column of the dependency table."""
    section = re.split(r"^## Cryptographic dependencies$", text, maxsplit=1, flags=re.M)
    if len(section) != 2:
        return set()
    body = re.split(r"^## ", section[1], maxsplit=1, flags=re.M)[0]
    names = set()
    for line in body.splitlines():
        if line.startswith("|"):
            names.update(re.findall(r"`([^`]+)`", line.split("|")[1]))
    return names


def problems(used, listed, not_crypto=frozenset(NOT_CRYPTO)):
    out = []
    if not listed:
        out.append("the inventory has no table of cryptographic dependencies")
    for name in sorted(used - listed - not_crypto):
        if not name.startswith(NOT_CRYPTO_PREFIXES):
            out.append(f"{name}: a dependency the inventory does not name and nobody has classed")
    for name in sorted(listed - used):
        out.append(f"{name}: named by the inventory and no longer a dependency")
    for name in sorted(not_crypto - used):
        out.append(f"{name}: classed as no cryptography and no longer a dependency")
    for name in sorted(listed & not_crypto):
        out.append(f"{name}: both in the inventory and classed as no cryptography")
    return out


def main():
    found = problems(dependencies(), named(INVENTORY.read_text(encoding="utf-8")))
    for line in found:
        print(f"check-crypto-inventory: {line}", file=sys.stderr)
    return 1 if found else 0


if __name__ == "__main__":
    sys.exit(main())
