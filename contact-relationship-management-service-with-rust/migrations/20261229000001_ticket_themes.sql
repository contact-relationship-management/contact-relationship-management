-- Deployment-set ticket themes and per-ticket human-chosen theme assignments (CRM-T319).
-- DDL only: no rows inserted by migration (CRM-R100).

CREATE TABLE ticket_themes (
    key character varying(64) PRIMARY KEY,
    label character varying(120) NOT NULL,
    active boolean NOT NULL DEFAULT true,
    updated_at timestamp with time zone NOT NULL DEFAULT CURRENT_TIMESTAMP,
    set_by character varying
);

CREATE TABLE ticket_theme_assignments (
    ticket_pid uuid PRIMARY KEY REFERENCES tickets(pid) ON DELETE CASCADE,
    theme_key character varying(64) NOT NULL REFERENCES ticket_themes(key),
    action character varying(500),
    closed_on date,
    updated_at timestamp with time zone NOT NULL DEFAULT CURRENT_TIMESTAMP,
    set_by character varying
);

CREATE INDEX idx_ticket_theme_assignments_theme_key ON ticket_theme_assignments (theme_key);
