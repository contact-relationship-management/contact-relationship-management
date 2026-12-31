#!/usr/bin/env python3
"""Write llms.txt and llms.json at the repository root from one data table.

Run from anywhere:  python3 scripts/build-llms.py
Both files are generated; edit the table below, not the outputs. Every path
must exist (the script fails if one does not), so the files cannot point at
removed documents.
"""
import json
import pathlib
import re

ROOT = pathlib.Path(__file__).resolve().parent.parent
BASE = "https://github.com/contact-relationship-management/contact-relationship-management/blob/main/"

TITLE = "Contact Relationship Management"
SUMMARY = (
    "A contact relationship management (CRM) system: sales automation, marketing "
    "automation, customer support and analytics. A Rust JSON API (Axum, axa, sqlx, "
    "PostgreSQL 19, Redis 8), a pure Rust domain crate and contact matcher library, "
    "a Svelte 5 / SvelteKit 3 browser client built on the Lily Design System, and "
    "iOS (SwiftUI) and Android (Jetpack Compose) mobile apps, specified in spec/. "
    "Not ready for production: synthetic data only, no real email is sent by "
    "default, no accreditation or certification is claimed."
)
NOTES = [
    "The specification in spec/ is the single source of truth; code and docs follow it.",
    "Requirements are CRM-R<n> (spec/requirements.md); design decisions are CRM-D<n> (spec/design.md); tasks are CRM-T<n> (spec/tasks.md). Every task traces to a requirement.",
    "Be honest about limits: tasks.md records what was verified and what was not. Do not claim more than it does.",
    "Translations (21 UI locales, 54 documentation-site locales, and role briefs in locales/) are machine drafts that no native speaker has reviewed.",
    "Never put real personal data in examples, tests or fixtures; use synthetic data.",
]

# (section, [(title, path, description)])

def last(path: str, series: str) -> str:
    """The highest number `path` holds in `series`, such as CRM-R117, so a range below cannot go stale."""
    numbers = re.findall(rf"\b{series}(\d+)\b", (ROOT / path).read_text())
    return f"{series}{max(map(int, numbers))}"


SECTIONS = [
    ("Start here", [
        ("README", "README.md", "What the project is and how the folders fit together."),
        ("Install and use", "INSTALL.md", "Prerequisites, running the service and the UI, sending email, the guided tour, the whole-repo check."),
        ("Root agent guide", "AGENTS.md", "Where to start: the five projects, how work is done here, the gates, easy mistakes."),
        ("Demo stack", "compose.yaml", "One command from a fresh clone: PostgreSQL, Redis and the API, sign-in off, synthetic data only."),
        ("Tutorial: run the guided tour", "docs/tutorial-first-tour.md", "Start the web UI on fictional data with no database: sign in, the six tour screens, the display settings."),
        ("Tutorial: first calls to the API", "docs/tutorial-first-api-calls.md", "Start the demo service and use curl to record a contact, record and withdraw consent, run a simulated campaign and verify the audit trail."),
        ("Tutorial: the family bridges", "docs/tutorial-family-bridges.md", "Configure the bridges to the worker service: the environment variables, a signed hire event sent with curl, and the employment check."),
        ("Skill: using the project", "skills/contact-relationship-management-skill/SKILL.md", "An agent skill for a person who wants to try, run, configure or call the project."),
        ("Skill: maintaining the project", "skills/contact-relationship-management-maintainer-skill/SKILL.md", "An agent skill for a maintainer: spec-first workflow, gates, dependencies, release."),
        ("Frequently asked questions", "docs/faq/index.md", "Short answers on trying the demo, using real data, and where each topic is documented."),
        ("Privacy notice", "docs/privacy-notice.md", "What the site and the UI keep in the browser (theme, language, text size, time zone, table layout), and why."),
        ("Specification index", "spec/index.md", "Entry point to the specification."),
        ("Purpose", "spec/purpose.md", "The problem and what the CRM provides."),
        ("Scope", "spec/scope.md", "What is in and out."),
        ("Path to production", "locales/en-us/path-to-production/index.md", "What production means here, and a readiness estimate for each part."),
        ("Regulatory position", "spec/regulatory.md", "Why this is not ready for production and what that means."),
        ("Worldwide by design", "spec/worldwide.md", "The worldwide equity requirement and decision (proposed), the audit of the spec and the code, and its tasks."),
        ("GitHub Pages site", "spec/github-pages-site.md", "The static documentation site built from these documents and the role briefs: pages, locales and direction, tests, and how it is published."),
    ]),
    ("Specification", [
        ("Requirements", "spec/requirements.md", f"Numbered requirements (CRM-R1 to {last('spec/requirements.md', 'CRM-R')}) with acceptance criteria."),
        ("Tasks", "spec/tasks.md", f"The delivery checklist (CRM-T0 to {last('spec/tasks.md', 'CRM-T')}) with resolutions, verification and stated limits."),
        ("Architecture", "spec/architecture.md", "Components and data flow."),
        ("Domain model", "spec/domain-model.md", "Entities and relationships, held as relationship wrappers over upstream URNs."),
        ("Design decisions", "spec/design.md", f"Numbered design decisions (CRM-D1 to {last('spec/design.md', 'CRM-D')})."),
        ("Authentication and authorisation", "spec/auth.md", "Personas, masking and record-level access."),
        ("Audit", "spec/audit.md", "The audit trail and events."),
        ("Local-first CI/CD", "spec/local-ci-cd.md", "Run CI locally first and record the result; options assessed, risks, order."),
        ("Arithmetic specification", "spec/arithmetic/index.md", "Checked arithmetic rules and money/time safety invariants."),
        ("Rust checked arithmetic", "spec/rust-checked-arithmetic/index.md", "Enforcement rules and repository guard for checked arithmetic in Rust."),
        ("Licences", "spec/licenses/index.md", "Multi-license SPDX expression (`CC-BY-SA-4.0` and compatible code licences)."),
        ("Sales automation", "spec/sales-automation.md", "Leads, scoring, pipelines, deals, forecasting."),
        ("Marketing automation", "spec/marketing-automation.md", "Consent, segments, campaigns, nurture."),
        ("Service and support", "spec/service-support.md", "Tickets, SLAs, knowledge base."),
        ("Analytics and reporting", "spec/analytics-reporting.md", "Dashboards and the honesty rules for derived numbers."),
        ("Integrations", "spec/integrations.md", "The upstream services CRM consumes (it holds EntityRef URNs and never duplicates upstream records) and how."),
        ("Testing", "spec/testing.md", "Test strategy."),
        ("Test and local CI optimizations", "spec/tests/optimizations/index.md", "Normative test and local CI optimization rules, smoke/changed stages, profiles, Vitest splits, and 4-mirror pre-push deduplication."),
        ("Roadmap", "spec/roadmap.md", "What comes beyond the v1 task queue."),
        ("Production-readiness plan", "spec/plan.md", "Engineering assessment of what stands between this demo and use by medical or governmental organisations (not a legal opinion)."),
        ("Glossary", "spec/glossary.md", "Terms."),
        ("Special files for public repos", "spec/special-files-for-public-repos/index.md", "The top-level files a public repository carries, and why."),
        ("Locales for global sharing", "spec/locales-for-global-sharing-with-svelte/index.md", "How content, the interface and documents are offered in many locales."),
        ("Locales for roles", "spec/locales-x-for-roles/index.md", "How the role briefs in locales/ are laid out: one file per role per locale."),
    ]),
    ("Rust service", [
        ("Service README", "contact-relationship-management-service-with-rust/README.md", "Quick start, configuration, endpoints."),
        ("Service agent guide", "contact-relationship-management-service-with-rust/AGENTS.md", "Working agreements for the service."),
        ("Service changelog", "contact-relationship-management-service-with-rust/CHANGELOG.md", "Changes to the service."),
        ("Service index", "contact-relationship-management-service-with-rust/index.md", "Documentation index for the service."),
        ("Service stack spec", "contact-relationship-management-service-with-rust/spec/index.md", "Stack detail for the service; the cross-cutting spec stays in spec/."),
    ]),
    ("Contact matcher", [
        ("Matcher README", "contact-relationship-management-matcher-with-rust/README.md", "The published crate that scores whether two contact records are the same person, with a per-field explanation."),
        ("Domain rules README", "contact-relationship-management-service-with-rust/contact-relationship-management-domain/README.md", "The crate of business rules and their dates and times, with no routes or storage (CRM-D25)."),
        ("Matcher changelog", "contact-relationship-management-matcher-with-rust/CHANGELOG.md", "Changes to the matcher."),
    ]),
    ("Svelte client", [
        ("UI README", "contact-relationship-management-ui-with-svelte/README.md", "Status, environment variables, stack, tests."),
        ("GitHub Pages site README", "contact-relationship-management.github.io/README.md", "The documentation site: what it shows, the content copy, build and test, and the steps to publish it."),
        ("UI agent guide", "contact-relationship-management-ui-with-svelte/AGENTS.md", "Working agreements for the client (Svelte 5 runes, Lily components, BFF auth, i18n)."),
        ("UI changelog", "contact-relationship-management-ui-with-svelte/CHANGELOG.md", "Changes to the client."),
        ("UI index", "contact-relationship-management-ui-with-svelte/index.md", "Documentation index for the client."),
        ("UI stack spec", "contact-relationship-management-ui-with-svelte/spec/index.md", "Stack detail for the client; the cross-cutting spec stays in spec/."),
        ("Translation register", "contact-relationship-management-ui-with-svelte/spec/translation-register.md", "Who wrote each locale's strings and whether a native speaker reviewed them."),
        ("Strings identical to English", "contact-relationship-management-ui-with-svelte/spec/locale-review.md", "Generated list of translated values that equal the English, for a reviewer."),
    ]),
    ("Mobile apps", [
        ("Mobile apps spec", "spec/mobile-apps/index.md", "The iOS and Android apps: screens, the rules MOB-1 to MOB-15, Lily at a pinned commit, tests (CRM-R111, CRM-D28)."),
        ("iOS app README", "contact-relationship-management-mobile-app-with-swift/README.md", "The Swift and SwiftUI app: layout, build and test, the demo, sign-in."),
        ("iOS app agent guide", "contact-relationship-management-mobile-app-with-swift/AGENTS.md", "Working agreements for the iOS app."),
        ("Android app README", "contact-relationship-management-mobile-app-with-kotlin/README.md", "The Kotlin and Jetpack Compose app: layout, build and test, the demo, sign-in."),
        ("Android app agent guide", "contact-relationship-management-mobile-app-with-kotlin/AGENTS.md", "Working agreements for the Android app."),
    ]),
    ("Security and compliance", [
        ("Security policy", "SECURITY.md", "Scope, reporting, response targets, severity, disclosure, safe harbour."),
        ("Post-quantum cryptography", "spec/post-quantum-cryptography/index.md", "Post-quantum cryptography guidance, standards, and language recommendations."),
        ("Cryptography inventory", "spec/post-quantum-cryptography/inventory.md", "Every TLS hop, cryptographic primitive, and dependency in this repository (CRM-R114)."),
        ("Compliance evidence pack", "spec/compliance/index.md", "Control mapping, DPIA template, runbook; not a certification."),
        ("Operations runbook", "spec/compliance/operations-runbook.md", "Hardening, backup, keys, logging, release verification."),
        ("Penetration test scope", "spec/compliance/penetration-test-scope.md", "Brief for an independent tester (no test has been done)."),
        ("Accessibility audit brief", "spec/compliance/accessibility-audit-brief.md", "Test plan for a manual audit (none has been done)."),
        ("First release checklist", "spec/compliance/first-release-checklist.md", "The dry run that proves release signing."),
        ("Control mapping", "spec/compliance/control-mapping.md", "Controls mapped to NIST, HIPAA, ISO and GDPR references, each marked Implemented, Partial, Deployer or Gap; not a certification."),
        ("DPIA template", "spec/compliance/dpia-template.md", "A pre-filled data protection impact assessment for the deploying organisation to complete."),
        ("API lifecycle", "spec/compliance/api-lifecycle.md", "API errors, what counts as a breaking change, and how an endpoint, field or version is retired."),
        ("Email provider brief", "spec/compliance/email-provider-brief.md", "What to hand a prospective email provider and the people who sign for it (CRM-T39); picks no vendor."),
        ("DPIA", "spec/compliance/dpia.md", "The data protection impact assessment for the demo as built."),
        ("Personal data inventory", "spec/compliance/personal-data-inventory.md", "Every personal-data field, where it is held and for how long."),
        ("Record of processing", "spec/compliance/record-of-processing.md", "The GDPR Article 30 record for the demo."),
        ("Risk management", "spec/compliance/risk-management.md", "A starting hazard analysis in the manner of ISO 14971, for an organisation that gives the software a medical purpose."),
        ("GDS API review", "spec/compliance/gds-api-review.md", "A self-review of the API against the UK Government Digital Service standards (a draft)."),
        ("DTAC supporting statements", "spec/compliance/dtac-supporting.md", "Draft answers for the NHS DTAC v2.0 form."),
        ("DTAC assessment", "docs/united-kingdom/national-health-service/digital-technology-assessment-criteria/2.0/index.md", "Self-assessment against the NHS Digital Technology Assessment Criteria v2.0, with its checklist."),
        ("DTAC checklist", "docs/united-kingdom/national-health-service/digital-technology-assessment-criteria/2.0/checklist.md", "The DTAC v2.0 questions the assessment answers."),
        ("AI statement", "AI_STATEMENT.md", "How AI was used in this project."),
    ]),
    ("Contributing", [
        ("Contributing", "CONTRIBUTING.md", "How to build, test and propose changes."),
        ("Code of conduct", "CODE_OF_CONDUCT.md", "Expected conduct for contributors and community spaces."),
        ("Governance", "GOVERNANCE.md", "A single maintainer; how decisions are made."),
        ("Changelog", "CHANGELOG.md", "Repository-level changes."),
        ("News", "NEWS.md", "Dated project updates."),
        ("RFC", "RFC.md", "Questions the project wants answered by people who build or run CRM systems."),
        ("Maintainers", "MAINTAINERS.md", "Who maintains the project."),
        ("Citation", "CITATION.cff", "Machine-readable citation metadata."),
        ("Licence", "LICENSE.md", "Licence terms."),
    ]),
]

OPTIONAL = [
    ("Role briefs and translations", "spec/locale/index.md", "Briefs for executives, security, legal and testers, in many locales (unreviewed)."),
    ("Comparisons", "COMPARISONS.md", "How this project relates to other CRM software (a demonstration, not a competitor)."),
    ("Benchmarks", "BENCHMARKS.md", "Criterion micro-benchmark and demo stack measurements with recorded conditions."),
]

COMMANDS = {
    "full check": "scripts/ci-check.sh all",
    "fast local smoke check": "scripts/ci-check.sh smoke",
    "service tests (the --ignored ones need DB_URL)": "cd contact-relationship-management-service-with-rust && cargo test --features keycloak && cargo test --features keycloak -- --ignored --test-threads=1",
    "ios app tests (macOS with Xcode)": "scripts/ci-check.sh mobile-swift",
    "android app tests (needs the Android SDK)": "scripts/ci-check.sh mobile-kotlin",
    "ui tests": "cd contact-relationship-management-ui-with-svelte && pnpm install && pnpm test && pnpm exec playwright test",
    "ui live tests (need a running service on :5160)": "pnpm test:live",
    "guided tour (no service needed)": "cd contact-relationship-management-ui-with-svelte && CONTACT_RELATIONSHIP_MANAGEMENT_DEMO_TOUR=on pnpm dev, then sign in as example@example.com",
}


def link(path: str) -> str:
    if not (ROOT / path).exists():
        raise SystemExit(f"missing: {path}")
    return BASE + path


def txt() -> str:
    out = [f"# {TITLE}", "", f"> {SUMMARY}", ""]
    out += [f"- {n}" for n in NOTES] + [""]
    for name, items in SECTIONS:
        out += [f"## {name}", ""]
        out += [f"- [{t}]({link(p)}): {d}" for t, p, d in items] + [""]
    out += ["## Optional", ""]
    out += [f"- [{t}]({link(p)}): {d}" for t, p, d in OPTIONAL]
    out += ["", "## Commands", ""]
    out += [f"- {k}: `{v}`" for k, v in COMMANDS.items()]
    return "\n".join(out) + "\n"


def data() -> dict:
    sec = lambda items: [{"title": t, "url": link(p), "path": p, "description": d} for t, p, d in items]
    return {
        "name": TITLE,
        "summary": SUMMARY,
        "repository": "https://github.com/contact-relationship-management/contact-relationship-management",
        "status": "not ready for production; synthetic data only",
        "stack": {
            "service": "Rust, Axum, axa, sqlx, PostgreSQL 19, Redis 8",
            "matcher": "Pure Rust contact deduplication and record-linkage library",
            "client": "Svelte 5 runes, SvelteKit 3 (SPA mode), Lily Design System",
            "site": "Static SvelteKit 3, Lily Design System, Schema.org JSON-LD, per-locale search indexes",
            "mobile_ios": "Swift 6, SwiftUI, Lily Design System for Swift",
            "mobile_android": "Kotlin, Jetpack Compose, Lily Design System for Kotlin",
        },
        "notes": NOTES,
        "sections": [{"name": n, "links": sec(i)} for n, i in SECTIONS],
        "optional": sec(OPTIONAL),
        "commands": COMMANDS,
    }


(ROOT / "llms.txt").write_text(txt(), encoding="utf-8")
(ROOT / "llms.json").write_text(json.dumps(data(), indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
print("wrote llms.txt and llms.json")
