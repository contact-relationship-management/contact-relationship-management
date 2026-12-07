-- CRM-T389: persisted ring-wrapping scan cursor for nurture_enrollments so held rows cannot starve later ones.
CREATE TABLE public.nurture_sweep (
    id smallint PRIMARY KEY,
    scan_after_id integer NOT NULL DEFAULT 0,
    CONSTRAINT nurture_sweep_singleton_check CHECK (id = 1)
);
