-- CRM-R104, CRM-T281: how far the audit trail has been sent to the customer's SIEM. One row at most: the
-- id of the last audit row the receiver accepted, moved only after it answered 2xx.
CREATE TABLE public.audit_stream (
    id smallint PRIMARY KEY,
    last_id bigint NOT NULL DEFAULT 0,
    accepted_at timestamptz,
    CONSTRAINT audit_stream_singleton_check CHECK (id = 1)
);
