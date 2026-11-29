# Lessons from a public roadmap-editor repository: test hygiene and API sign-in

Date: 2026-11-29. **Status: proposed, nothing built.** This file is an assessment and advice. It changes no behaviour and
takes no CRM-R or CRM-D id. The work is CRM-T347 to CRM-T352 in [tasks.md](../../tasks.md).

## Source and evidence

The source is the last 20 commits (2026-11-27 and 2026-11-28) of a public repository for a roadmap editor with a Python
API. **Anonymous on purpose, as in [20261124](../20261124/index.md):** name no organization, repository or person from it
in any requirement, task, test or commit message that comes from it. It is a different product, so only practices
transfer, not code.

Read: the commit messages, the file lists, and the bodies of eight commits (route authorisation and same-origin guard,
OIDC sign-in and sessions, three test-hygiene commits, two agent-guide commits and a delivery-run record). The diffs were
**not** read line by line. The CRM side was checked on 2026-11-29 by search and by reading `tests/requests/key_refresh.rs`,
`tests/requests/policy_file.rs`, `tests/smtp_live.rs`, `src/auth/extract.rs` and `clippy.toml`. No test was run.

## What transfers

| # | Practice in the source | CRM today | Advice |
| --- | --- | --- | --- |
| L1 | Tests may not pause for a fixed time; they wait on state, a fake clock or an injected lock. The linter bans `sleep`, and a separate rule bans timers in browser tests. | Three real fixed waits in service tests (`key_refresh.rs`, `smtp_live.rs`); the 1 s and 16 s waits in `policy_file.rs` run on a paused clock and cost nothing (found when CRM-T347 was built; the first reading was wrong). `setTimeout` waits in UI unit tests simulate latency or flush a task. | **Done (CRM-T347).** |
| L2 | Every route carries a declared policy, a public-route list is checked, and a test fails for a route with neither. A layer rule keeps authorisation code from reaching the database directly. | `app.rs` and `auth/mod.rs` mention route censuses; whether one covers every route was not checked. | **Check, then do (CRM-T348).** |
| L3 | A read-only `GET` is proved read-only by asking PostgreSQL whether the transaction was assigned an id. | None found. | **Do (CRM-T349).** Cheap, and it catches a write hidden in a read path. |
| L4 | An unknown tenant slug is rejected by format before any query; all failures give one uniform 404. | Not checked for the tenant and contact paths. | **Check (CRM-T350).** |
| L5 | ID-token claims that a library already checks are left to the library; `aud` and `azp` are checked explicitly because the library default accepts a wrong `aud` whose `azp` names this client. The key cache holds one lock across a fetch and has a retry backoff and a rate limit on unknown-key refetch. | PASETO and Keycloak paths in `src/auth/extract.rs`; the Keycloak key refresh was not reviewed against this list. | **Review (CRM-T351).** |
| L6 | Database tests read state through typed queries, so a renamed column fails compilation, and a raw read says why. | 116 runtime-checked `sqlx::query` calls in tests and no macros (counted in CRM-T352); a renamed column fails only against a database. | **Counted (CRM-T352); moving them is not scheduled.** |
| L7 | Retrospectives may not only add rules to the agent guides; a guide has a size cap and a rule that is added names what it replaces. | `AGENTS.md` files are held under 40 KB by the project rule. | **No task.** Already covered. |

## Not advised

Treating one run's assessment of an AI delivery agent as a benchmark (the commit is a one-run record). Copying the
Python layering tools: CRM's equivalent is the crate boundary and `clippy.toml`'s `disallowed-methods`. Adopting the
server-side session store: CRM uses signed tokens and the sign-in design is already decided (`spec/auth.md`).

## Limits

Commit messages describe intent; they do not prove the practice works well. Each task re-checks its finding first.
