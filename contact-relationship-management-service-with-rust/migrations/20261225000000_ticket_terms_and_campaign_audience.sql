-- Private derivation inputs, independent of later policy and calendar edits.
-- A legacy ticket keeps its stored due dates. Its original terms are unknown.
ALTER TABLE tickets ADD COLUMN sla_terms jsonb;

-- A run can have started with zero matches. A manual move to running
-- has no "via" field and still needs its first selection.
ALTER TABLE campaigns ADD COLUMN audience_fixed boolean NOT NULL DEFAULT false;
UPDATE campaigns c SET audience_fixed = true
WHERE EXISTS (SELECT 1 FROM email_deliveries d WHERE d.campaign_pid = c.pid)
   OR (c.status = 'running' AND EXISTS (
       SELECT 1 FROM audit_logs a
       WHERE a.entity = 'campaign' AND a.entity_pid = c.pid
         AND a.action = 'campaign_started' AND a.snapshot->>'via' = 'run'
   ));
