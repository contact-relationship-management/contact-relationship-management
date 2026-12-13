-- CRM-T380: what a campaign does with a delivery whose outcome is unknown (its run stopped at or after
-- the hand-off to the provider). `resend` sends it again; `do_not_resend` records it as failed.
-- Campaigns that exist already keep the behaviour they were made under (`resend`); a new campaign is
-- `do_not_resend` unless it asks, as a nurture step is (CRM-T366).
ALTER TABLE public.campaigns
    ADD COLUMN unknown_outcome character varying DEFAULT 'resend' NOT NULL,
    ADD CONSTRAINT campaigns_unknown_outcome_check
        CHECK (unknown_outcome IN ('resend', 'do_not_resend'));
ALTER TABLE public.campaigns ALTER COLUMN unknown_outcome SET DEFAULT 'do_not_resend';
