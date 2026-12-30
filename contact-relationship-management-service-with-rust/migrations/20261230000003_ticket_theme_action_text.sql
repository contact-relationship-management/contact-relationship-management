-- Widen ticket_theme_assignments.action from varchar(500) to text so AES-256-GCM
-- field-encrypted values (enc:v1:<kid>:...) fit for 500-character actions (CRM-T279, CRM-T319).
-- DDL only: no rows inserted by migration (CRM-R100).

ALTER TABLE ticket_theme_assignments
    ALTER COLUMN action TYPE text;
