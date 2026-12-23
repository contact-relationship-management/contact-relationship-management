-- CRM-T427: indexes for lookups that read a whole table: a contact's merged duplicates, leads, tickets,
-- deals and enrolments (its page, export, erasure and merge), a person's contacts (hires, forms), a
-- campaign's leads, a sequence's active enrolments, and the deals closed in a period. Each was
-- measured with EXPLAIN ANALYZE on 100,000 to 200,000 rows and is used. An index on
-- audit_logs (entity, action) was measured too and left out: it did not make its queries faster, and
-- every write adds an audit row.
CREATE INDEX contacts_merged_into ON public.contacts (merged_into_pid) WHERE merged_into_pid IS NOT NULL;
CREATE INDEX contacts_person_ref ON public.contacts (person_ref);
CREATE INDEX leads_contact ON public.leads (contact_pid) WHERE contact_pid IS NOT NULL;
CREATE INDEX leads_campaign ON public.leads (campaign_pid) WHERE campaign_pid IS NOT NULL;
CREATE INDEX tickets_contact ON public.tickets (contact_pid) WHERE contact_pid IS NOT NULL;
CREATE INDEX deals_primary_contact ON public.deals (primary_contact_pid) WHERE primary_contact_pid IS NOT NULL;
CREATE INDEX deals_closed_at ON public.deals (closed_at) WHERE closed_at IS NOT NULL;
CREATE INDEX nurture_enrollments_contact ON public.nurture_enrollments (contact_pid);
CREATE INDEX nurture_enrollments_sequence ON public.nurture_enrollments (sequence_pid) WHERE status = 'active';
