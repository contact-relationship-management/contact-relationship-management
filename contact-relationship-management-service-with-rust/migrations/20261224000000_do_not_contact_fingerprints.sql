-- CRM-T379 (the owner's decision, 2026-12-24): what an erasure leaves of a person who had asked not to be contacted.
-- A keyed one-way fingerprint of their person reference, so that marketing stays stopped if the same reference comes
-- back. Written only while CONTACT_RELATIONSHIP_MANAGEMENT_DO_NOT_CONTACT_KEY is set; the key is never in the database.
-- It names no contact, and holds a day and not a time, so that a row says as little as it can.
CREATE TABLE public.do_not_contact_fingerprints (
    fingerprint character varying PRIMARY KEY,
    created_on date NOT NULL DEFAULT CURRENT_DATE
);
