-- CRM-T426: a contact is in a nurture sequence once at a time. Of the active enrolments of one contact in one
-- sequence the furthest along stays (the earliest, of two at the same step). The others end as `exited`, as any
-- enrolment that ends early does; none is deleted, and the audit trail is not touched. They all carry the time of
-- this migration in `updated_at`, which tells them from the rest.
UPDATE public.nurture_enrollments e
SET status = 'exited', next_due_at = NULL, updated_at = now()
FROM (
    SELECT id, row_number() OVER (
        PARTITION BY sequence_pid, contact_pid ORDER BY current_step DESC, id
    ) AS place
    FROM public.nurture_enrollments
    WHERE status = 'active' AND deleted_at IS NULL
) ranked
WHERE ranked.id = e.id AND ranked.place > 1;

CREATE UNIQUE INDEX nurture_enrollments_one_active_idx
    ON public.nurture_enrollments (sequence_pid, contact_pid)
    WHERE status = 'active' AND deleted_at IS NULL;
