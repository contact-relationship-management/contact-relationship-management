#!/usr/bin/env python3
"""Hold statements in the documents to what the repository does.

Each function compares one kind of claim with the code or file that decides it, and returns what is
wrong. Run from anywhere: python3 scripts/check-document-claims.py
"""
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent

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


CHECKS = (scheduled_calls,)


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
