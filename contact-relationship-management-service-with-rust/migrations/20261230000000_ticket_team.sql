-- Ticket team ownership attribute for record-level ABAC confinement (CRM-T326).
-- DDL-only migration (CRM-R100).

ALTER TABLE tickets
    ADD COLUMN team TEXT;

CREATE INDEX idx_tickets_team
    ON tickets (team)
    WHERE team IS NOT NULL AND deleted_at IS NULL;
