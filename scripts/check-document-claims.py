#!/usr/bin/env python3
"""Hold statements in the documents to what the repository does.

Each function compares one kind of claim with the code or file that decides it, and returns what is
wrong. Run from anywhere: python3 scripts/check-document-claims.py
"""
import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
TOUR = "CONTACT_RELATIONSHIP_MANAGEMENT_DEMO_TOUR"

# Routes that act on the passing of time only when something calls them (CRM-T578). The server's own
# minute loop does the rest, so a deployer has to schedule these.
SCHEDULED_CALLS = (
    "POST /api/sla/sweep",
    "POST /api/nurture/advance",
    "POST /api/webhook-subscriptions/relay",
    "POST /api/retention/sweep",
)


def read(path: str) -> str:
    return (ROOT / path).read_text(encoding="utf-8")


def scheduled_calls() -> list[str]:
    """The runbook and INSTALL each name every call a deployment has to schedule."""
    wrong = []
    for path in ("spec/compliance/operations-runbook.md", "INSTALL.md"):
        text = read(path)
        wrong += [f"{path}: does not name {call}" for call in SCHEDULED_CALLS if call not in text]
    return wrong


def tour_documents() -> list[Path]:
    """The documents that tell a reader how to open the guided tour."""
    return [
        *sorted(ROOT.glob("locales/*/index.md")),
        ROOT / "llms.txt",
        ROOT / "llms.json",
        ROOT / "scripts/build-llms.py",
        ROOT / "contact-relationship-management-ui-with-svelte/Makefile",
    ]


def tour_commands() -> list[str]:
    """A command that starts the UI for the tour turns the tour on, which is off by default (CRM-T579)."""
    wrong = []
    for path in tour_documents():
        for number, line in enumerate(path.read_text(encoding="utf-8").splitlines(), 1):
            # `pnpm dev` not preceded by the setting.
            starts = line.count("pnpm dev")
            if starts > line.count(f"{TOUR}=on pnpm dev"):
                wrong.append(f"{path.relative_to(ROOT)}:{number}: starts the UI for the tour without {TOUR}=on")
    for path in ROOT.glob("locales/**/*.md"):
        if re.search(r"(?<![A-Z_])CRM_DEMO_TOUR", path.read_text(encoding="utf-8")):
            wrong.append(f"{path.relative_to(ROOT)}: names CRM_DEMO_TOUR, which nothing reads")
    return wrong


CHECKS = (scheduled_calls, tour_commands)


def main() -> int:
    wrong = [line for check in CHECKS for line in check()]
    for line in wrong:
        print(line, file=sys.stderr)
    if wrong:
        print(f"check-document-claims: {len(wrong)} wrong", file=sys.stderr)
        return 1
    print("check-document-claims: ok")
    return 0


if __name__ == "__main__":
    sys.exit(main())
