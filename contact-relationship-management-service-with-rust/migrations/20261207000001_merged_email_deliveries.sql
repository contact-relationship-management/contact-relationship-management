-- CRM-T388: preserve both contacts' delivery history across merge while keeping one active send slot.
ALTER TABLE public.email_deliveries
    DROP CONSTRAINT email_deliveries_campaign_pid_contact_pid_key,
    ADD COLUMN superseded_by_merge_pid uuid;

CREATE UNIQUE INDEX email_deliveries_active_slot_idx
    ON public.email_deliveries (campaign_pid, contact_pid)
    WHERE superseded_by_merge_pid IS NULL;
