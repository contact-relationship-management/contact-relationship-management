-- CRM-T475. Decode the old messages once. Changing diagnostic wording thereafter
-- has no bearing on whether the provider may receive another copy.
ALTER TABLE email_deliveries
  ADD COLUMN handed_off boolean NOT NULL DEFAULT false,
  ADD COLUMN failure_kind text CHECK (failure_kind IN ('transient', 'permanent', 'unknown', 'unknown_final'));

UPDATE email_deliveries
SET handed_off = CASE WHEN state = 'sending'
                      THEN error IS DISTINCT FROM 'claimed; not yet handed to the provider'
                      ELSE message_id IS NOT NULL END,
    failure_kind = CASE WHEN state <> 'failed' THEN NULL
                        WHEN error LIKE 'permanent: outcome unknown%' THEN 'unknown_final'
                        WHEN error LIKE 'permanent:%' THEN 'permanent'
                        WHEN error LIKE 'unknown:%' THEN 'unknown'
                        ELSE 'transient' END;

-- Listing and claiming evaluate the same rule on the current row. Remaining-work
-- counts include live leases but exclude address and suppression holds.
CREATE FUNCTION crm_delivery_due(d email_deliveries, max_attempts integer, lease_minutes integer)
RETURNS boolean LANGUAGE sql STABLE AS $$
    SELECT d.superseded_by_merge_pid IS NULL AND (
      d.state IN ('pending', 'no_address', 'suppressed')
      OR (d.state = 'failed' AND d.attempts < max_attempts
          AND (d.failure_kind IS NULL OR d.failure_kind = 'transient'))
      OR (d.state = 'sending' AND d.updated_at < now() - make_interval(mins => lease_minutes)
          AND NOT d.handed_off)
      OR (((d.state = 'failed' AND d.failure_kind = 'unknown' AND d.attempts < max_attempts)
           OR (d.state = 'sending' AND d.updated_at < now() - make_interval(mins => lease_minutes)
               AND d.handed_off))
          AND EXISTS (SELECT 1 FROM campaigns c WHERE c.pid = d.campaign_pid
                      AND c.deleted_at IS NULL AND c.unknown_outcome = 'resend'))
    )
$$;
