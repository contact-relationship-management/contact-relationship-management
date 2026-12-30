-- Customer-approved, time-limited supplier support grants (CRM-T280, CRM-R103).
-- DDL-only migration (CRM-R100).

CREATE TABLE support_grants (
    id SERIAL PRIMARY KEY,
    pid UUID NOT NULL UNIQUE,
    requester TEXT NOT NULL,
    ticket_ref TEXT NOT NULL,
    reason TEXT NOT NULL,
    minutes BIGINT NOT NULL,
    vetting_claim TEXT,
    requested_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    approved_at TIMESTAMPTZ,
    approved_by TEXT,
    expires_at TIMESTAMPTZ,
    revoked_at TIMESTAMPTZ,
    revoked_by TEXT,
    revoke_reason TEXT
);

CREATE INDEX idx_support_grants_requester_active
    ON support_grants (requester, expires_at)
    WHERE approved_at IS NOT NULL AND revoked_at IS NULL;

CREATE TABLE support_grant_record_approvals (
    id SERIAL PRIMARY KEY,
    grant_pid UUID NOT NULL REFERENCES support_grants(pid) ON DELETE CASCADE,
    entity TEXT NOT NULL,
    entity_pid UUID NOT NULL,
    reason TEXT NOT NULL,
    approved_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    approved_by TEXT NOT NULL,
    UNIQUE (grant_pid, entity, entity_pid)
);

CREATE INDEX idx_support_grant_record_approvals_grant
    ON support_grant_record_approvals (grant_pid);
