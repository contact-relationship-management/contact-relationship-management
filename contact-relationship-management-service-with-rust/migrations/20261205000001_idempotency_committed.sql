-- CRM-T343: a key whose request has committed a change, but not yet stored its response, is
-- 'committed'. The mark is written in the change's own transaction, so a process that stops
-- between the commit and the response does not let a retry make the change again.
ALTER TABLE idempotency_keys DROP CONSTRAINT idempotency_keys_state_check;
ALTER TABLE idempotency_keys ADD CONSTRAINT idempotency_keys_state_check
    CHECK (state IN ('in_progress', 'committed', 'done'));
