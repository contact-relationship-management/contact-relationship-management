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


PROVIDERS = ("Brevo", "Mailjet", "SES", "Azure", "Mailgun", "SendGrid")


def coverage_floors() -> list[str]:
    """The line floors the gates enforce: matcher and service in ci-check.sh, the UI's own file."""
    rust = re.findall(r"--fail-under-lines ([0-9.]+)", read("scripts/ci-check.sh"))
    ui = re.search(r"^export const OVERALL = ([0-9.]+);", read("contact-relationship-management-ui-with-svelte/coverage-floor.ts"), re.M)
    if len(rust) != 2 or ui is None:
        raise SystemExit("check-document-claims: the coverage floors could not be read")
    return [*rust, ui.group(1)]


def interface_languages() -> int:
    return len(list((ROOT / "contact-relationship-management-ui-with-svelte/src/lib/locales").glob("*.ts")))


def bullets(text: str) -> list[str]:
    """Each `- ` item of a Markdown page with its continuation lines, on one line."""
    found = re.findall(r"^- .*(?:\n  .*)*", text, re.M)
    return [" ".join(part.strip() for part in item.splitlines()) for item in found]


def states(figure: str, text: str) -> bool:
    """Whether `text` gives the number, with a point or a comma for the decimals."""
    pattern = re.escape(figure).replace(r"\.", "[.,]")
    return re.search(rf"(?<![0-9.,]){pattern}(?![0-9])", text) is not None


def readiness_pages() -> list[str]:
    """The readiness page, in every locale, and the home pages' language count (CRM-T580)."""
    wrong = []
    floors = coverage_floors()
    languages = str(interface_languages())
    pages = [p for p in sorted(ROOT.glob("locales/*/*/index.md")) if "CRM-G1" in p.read_text(encoding="utf-8")]
    homes = sorted(ROOT.glob("locales/*/index.md"))
    if len(pages) != len(homes) or not pages:
        wrong.append(f"locales: {len(homes)} home pages but {len(pages)} readiness pages found")
    for path in pages:
        name = path.relative_to(ROOT)
        items = bullets(path.read_text(encoding="utf-8"))
        email = next((item for item in items if "CRM-T39" in item), "")
        wrong += [f"{name}: the email item does not name {p}" for p in PROVIDERS if p not in email]
        integration = next((item for item in items if "CRM-T94" in item), "")
        wrong += [f"{name}: the integration item does not give the {f}% floor" for f in floors if not states(f, integration)]
        # The translations item follows the accessibility one.
        after = next((items[i + 1] for i, item in enumerate(items[:-1]) if "CRM-T48" in item), "")
        if not states(languages, after):
            wrong.append(f"{name}: the translations item does not say there are {languages} interface languages")
    for path in homes:
        if not any(states(languages, item) for item in bullets(path.read_text(encoding="utf-8"))):
            wrong.append(f"{path.relative_to(ROOT)}: does not say there are {languages} interface languages")
    return wrong


def public_routes() -> list[str]:
    """SECURITY.md names every path the service answers with no sign-in (CRM-T581)."""
    policy = read("contact-relationship-management-service-with-rust/src/auth/policy.rs")
    body = policy.split("fn is_public_path", 1)[1].split("\n}", 1)[0]
    operational = policy.split("fn is_operational_path", 1)[1].split("\n}", 1)[0]
    paths = re.findall(r'"(/[^"]*)"', body + operational)
    if len(paths) < 5:
        raise SystemExit("check-document-claims: the public paths could not be read")
    text = read("SECURITY.md")
    return [f"SECURITY.md: does not name the public path {path}" for path in paths if path.rstrip("/") not in text]


def log_horizons() -> list[str]:
    """The exit certificate puts each log table beside the retention setting the sweep uses for it."""
    rules = read(
        "contact-relationship-management-service-with-rust/contact-relationship-management-domain/src/rules/privacy.rs"
    )
    tables = re.findall(r'table: "([a-z_]+)",\s+horizon: Horizon::(Event|Mail)', rules)
    if not tables:
        raise SystemExit("check-document-claims: the log rules could not be read")
    rows = read("spec/compliance/exit-erasure-certificate.md").splitlines()
    setting = {kind: f"CONTACT_RELATIONSHIP_MANAGEMENT_{kind.upper()}_RETENTION_DAYS" for kind in ("Event", "Mail")}
    wrong = []
    for table, kind in tables:
        row = next((line for line in rows if line.startswith("|") and setting[kind] in line), "")
        if f"`{table}`" not in row:
            wrong.append(f"spec/compliance/exit-erasure-certificate.md: {table} is kept by {setting[kind]}")
    return wrong


def coverage_claims() -> list[str]:
    """The coverage floors quoted outside the gates are the gates' own."""
    matcher, service, _ = coverage_floors()
    wrong = []
    testing = read("spec/testing.md")
    skill = read("skills/contact-relationship-management-maintainer-skill/SKILL.md")
    for flag in re.findall(r"--fail-under-lines ([0-9.]+)", testing):
        if flag not in (matcher, service):
            wrong.append(f"spec/testing.md: quotes a floor of {flag}, which no gate has")
    for name, text in (("spec/testing.md", testing), ("SKILL.md", skill)):
        if re.search(r"(fails below|matcher) 95%", text):
            wrong.append(f"{name}: says 95%; the floors are {matcher}% and {service}%")
    if re.search(r"coverage.*not a gate", read("INSTALL.md")):
        wrong.append("INSTALL.md: says coverage is not a gate; the stage fails below its floors")
    return wrong


def missing_files() -> list[str]:
    """A configuration file the service's README names exists."""
    service = "contact-relationship-management-service-with-rust"
    named = re.findall(r"`(config/[\w./-]+)`", read(f"{service}/README.md"))
    return [f"{service}/README.md: {path} does not exist" for path in named if not (ROOT / service / path).exists()]


CHECKS = (
    scheduled_calls,
    tour_commands,
    readiness_pages,
    public_routes,
    log_horizons,
    coverage_claims,
    missing_files,
)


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
