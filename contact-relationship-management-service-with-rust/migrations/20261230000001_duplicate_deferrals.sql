-- Reviewer deferrals for ambiguous duplicate contact pairs (CRM-T328).
-- Canonical pair ordering (contact_a_pid < contact_b_pid) ensures symmetric lookup.
-- DDL-only migration (CRM-R100).

CREATE TABLE duplicate_deferrals (
    contact_a_pid UUID NOT NULL REFERENCES contacts(pid) ON DELETE CASCADE,
    contact_b_pid UUID NOT NULL REFERENCES contacts(pid) ON DELETE CASCADE,
    reason TEXT NOT NULL,
    deferred_until DATE,
    deferred_by TEXT,
    deferred_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (contact_a_pid, contact_b_pid),
    CHECK (contact_a_pid < contact_b_pid)
);

CREATE INDEX idx_duplicate_deferrals_b ON duplicate_deferrals (contact_b_pid);
