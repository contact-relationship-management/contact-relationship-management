-- CRM-T426: a confirmation link that still works now confirms over a withdrawal, because a withdrawal spends the
-- links made before it. A link outstanding from before that rule is spent here when its contact has withdrawn the
-- purpose since it was made, or stands `withdrawn` for it now. `detail` is the purpose's place in the fixed list.
UPDATE public.link_tokens t
SET used_at = now()
FROM (VALUES (0, 'marketing'), (1, 'newsletter'), (2, 'events'), (3, 'product_updates')) AS p (detail, purpose)
WHERE t.kind = 'confirm' AND t.used_at IS NULL AND p.detail = t.detail AND (
    EXISTS (
        SELECT 1 FROM public.consent_events e
        WHERE e.contact_pid = t.contact_pid AND e.purpose = p.purpose AND e.channel = 'email'
          AND e.action = 'withdrawn' AND e.occurred_at >= t.created_at
    )
    OR (p.purpose = 'marketing' AND EXISTS (
        SELECT 1 FROM public.contacts c WHERE c.pid = t.contact_pid AND c.marketing_consent = 'withdrawn'
    ))
    OR EXISTS (
        SELECT 1 FROM public.contact_consents s
        WHERE s.contact_pid = t.contact_pid AND s.purpose = p.purpose AND s.channel = 'email'
          AND s.state = 'withdrawn'
    )
);
