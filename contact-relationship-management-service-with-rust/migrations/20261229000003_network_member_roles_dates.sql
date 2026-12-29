-- Network / working-group member roles and dates (CRM-T324, idea 10).
-- DDL only: no rows inserted by migration (CRM-R100).

ALTER TABLE working_group_members
    ADD COLUMN role character varying(64),
    ADD COLUMN joined_on date,
    ADD COLUMN left_on date;
