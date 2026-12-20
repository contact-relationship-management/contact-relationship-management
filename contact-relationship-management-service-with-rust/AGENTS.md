# AGENTS.md — working agreements

A pocket guide for human and AI collaborators working in this
subproject. Read this **before** opening a PR.

## What this project is

A **back-end JSON API**, written in Rust on [Axum](https://docs.rs/axum) and
[axa](https://crates.io/crates/axa) (PostgreSQL through sqlx, CRM-D24; SeaORM
was removed in CRM-T232), for contact relationship management:
contacts and accounts with relationship timelines, leads with
rule-based scoring, deal pipelines (Kanban) and stage-weighted
forecasting, email campaigns / segments / nurture sequences with
consent-first enforcement, support tickets with SLA tracking, a
knowledge base, and derived dashboards (win rate, ROI, CLV, SLA
health). There is no built-in UI — the
[Svelte sibling](../contact-relationship-management-ui-with-svelte/)
is the sales / marketing / support client.

**Domain ownership.** CRM **owns relationship state** (its own
tables) but **references identities**: contacts are person-service
records, accounts organization-service, reps/agents the signed-in
users, named by the person id of their sign-in subject (`person:<sub>`,
CRM-D18; `worker:<sub>` is still accepted as input and rewritten,
`rules/user_ref.rs` in the domain crate) — always as EntityRef URNs (`person:<uuid>`),
never duplicated demographics. Imported teams name their members by
`person:` too (CRM-R73). Dedup/merge of identities stays upstream. See the
cross-cutting spec's [scope boundary](../spec/scope.md).

> ⚠️ Not ready for production; no real email is sent.
> See the [path to production](../locales/en-us/path-to-production/index.md).

## Ground rules

1. **Spec first.** The cross-cutting spec at
   [`../spec/`](../spec/index.md) is the single source of truth;
   this subproject's `spec/` adds stack detail only. A behavioural
   change is spec edit + code + tests in one PR. The live task queue
   is [`../spec/tasks.md`](../spec/tasks.md) (CRM-T* ids, traced to
   CRM-D*/CRM-R*).
2. **Family conventions.** Conventional layout
   (`src/controllers/`), `#![forbid(unsafe_code)]`, thiserror,
   tracing + OTLP, OpenAPI/Swagger, header API versioning
   (`Accepts-version`), Podman not Docker, PostgreSQL not SQLite,
   `worker` (Postgres-backed) jobs, a Redis cache (`CONTACT_RELATIONSHIP_MANAGEMENT_REDIS_URL`,
   required in production, in-process elsewhere). The family notes cited in comments as
   `agents/share/*.md` (for example `jwt.md` and
   `event-bus.md`) live in the `main-x-service` repository, not here.
3. **Pure core.** Every lifecycle machine (lead, deal, campaign,
   ticket, article), the scoring rule table + breakdown, forecast /
   ROI / CLV / win-rate / attribution arithmetic, SLA deadline +
   breach derivation, segment evaluation, and the family-bridge
   decisions (WPM event signature, meaning and ordering in
   `wpm_events.rs`; the employment-check batches and answers in
   `employment_check.rs`; the teams import in `teams_import.rs`) live
   in DB-free `rules` modules with exhaustive unit tests, in the
   domain crate `contact-relationship-management-domain/src/rules/`
   (CRM-T260; re-exported as `crate::rules`);
   controllers only wire them ([design](../spec/design.md) CRM-D3–D5).
4. **Consent gates sends.** The campaign job and nurture scheduler
   re-check `marketing_consent` at send time; segments AND
   `consent = granted` structurally; ConsentEvent history is
   append-only. Never add a send path that skips this.
5. **Money discipline.** Minor units (`i64`) + ISO-4217; overflow
   refused; mixed currencies report per-currency lines, never a
   silent sum. No floats.
6. **Known family gotchas.** Checked `sqlx::query!` statements validate
   against `.sqlx/` offline (`cargo sqlx prepare` regenerates the cache from
   a migrated PostgreSQL 19 database, and dynamic SQL requires
   `sqlx::AssertSqlSafe`);
   `ModelError::EntityNotFound` is NOT mapped to 404 (return
   `Error::NotFound` at `find_by_pid` call sites); the integration
   tests are one binary, `tests/main.rs` (CRM-T263), so a test that
   changes the settings or the environment does it through
   `tests/support/scoped_auth.rs` or `scoped_env.rs`, which put them
   back, and is `#[serial]`.

## Running

```bash
cargo run -- db migrate && cargo run -- task seed && cargo run -- start   # :1241
cargo test --features keycloak                     # DB-free unit tests
DB_URL=postgres://… cargo test --features keycloak -- --ignored --test-threads=1
```

The request tests (`--ignored`) need PostgreSQL with the `uuid-ossp`,
`citext` and `unaccent` extensions; the Redis ones also need
`CONTACT_RELATIONSHIP_MANAGEMENT_REDIS_URL`. From the repository root, `scripts/ci-check.sh
<fmt|clippy|test|test-db|…>` runs exactly what CI runs.
