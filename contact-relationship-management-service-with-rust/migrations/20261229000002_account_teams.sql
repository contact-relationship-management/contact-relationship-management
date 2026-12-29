-- Multi-member account teams for partner and public engagement (CRM-T324, idea 11).
-- DDL only: no rows inserted by migration (CRM-R100).

CREATE TABLE account_team_members (
    account_pid uuid NOT NULL REFERENCES accounts(pid) ON DELETE CASCADE,
    person_ref character varying(128) NOT NULL,
    role character varying(64) NOT NULL,
    added_at timestamp with time zone NOT NULL DEFAULT CURRENT_TIMESTAMP,
    added_by character varying,
    PRIMARY KEY (account_pid, person_ref)
);

CREATE INDEX idx_account_team_members_person_ref ON account_team_members (person_ref);
