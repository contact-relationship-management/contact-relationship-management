-- CRM-T427: one live SLA policy per priority. A deadline was derived from the oldest live policy of a
-- priority and the sweeps went by the newest, so a priority with two followed both. The oldest stays,
-- because the deadlines tickets hold came from it; the others are soft-deleted, not removed.
UPDATE public.sla_policies newer SET deleted_at = now()
WHERE newer.deleted_at IS NULL
  AND EXISTS (SELECT 1 FROM public.sla_policies older
              WHERE older.deleted_at IS NULL AND older.priority = newer.priority
                AND older.id < newer.id);

CREATE UNIQUE INDEX sla_policies_live_priority_idx
    ON public.sla_policies (priority) WHERE deleted_at IS NULL;
