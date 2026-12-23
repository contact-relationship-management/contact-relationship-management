-- CRM-T426: a message sent again gets a new Message-ID. The ones handed to the provider before are kept, so that a
-- bounce, complaint, open or click of an earlier copy still finds the delivery.
ALTER TABLE public.email_deliveries
    ADD COLUMN past_message_ids character varying[] NOT NULL DEFAULT '{}';

CREATE INDEX email_deliveries_past_messages ON public.email_deliveries USING gin (past_message_ids);
