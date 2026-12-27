-- CRM-T460. Keep progress for enrolments that ended during a provider call.
-- Earlier versions could record the outcome without advancing an exited row.
UPDATE nurture_enrollments e
SET current_step = e.current_step + 1
FROM nurture_steps s JOIN email_deliveries d ON d.campaign_pid = s.pid
WHERE e.sequence_pid = s.sequence_pid AND e.current_step = s.position
  AND e.contact_pid = d.contact_pid AND e.status = 'exited' AND e.deleted_at IS NULL
  AND (d.state = 'sent' OR (d.state = 'failed' AND d.error LIKE 'permanent: outcome unknown%'));

CREATE INDEX nurture_progress ON nurture_enrollments (sequence_pid, contact_pid, current_step)
    WHERE deleted_at IS NULL;
