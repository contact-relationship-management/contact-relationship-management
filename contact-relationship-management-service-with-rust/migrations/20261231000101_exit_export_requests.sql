-- An exit export runs only after a second administrator has approved it, signed in as themselves
-- (CRM-R109). The reason is kept here and in the audit trail.
CREATE TABLE exit_export_requests (
    id SERIAL PRIMARY KEY,
    pid UUID NOT NULL UNIQUE,
    requested_by TEXT NOT NULL,
    reason TEXT NOT NULL,
    requested_at TIMESTAMPTZ NOT NULL DEFAULT now(),
    expires_at TIMESTAMPTZ NOT NULL,
    approved_by TEXT,
    approved_at TIMESTAMPTZ,
    exported_at TIMESTAMPTZ,
    CONSTRAINT exit_export_requests_two_people CHECK (approved_by IS DISTINCT FROM requested_by),
    CONSTRAINT exit_export_requests_approval CHECK ((approved_by IS NULL) = (approved_at IS NULL))
);
