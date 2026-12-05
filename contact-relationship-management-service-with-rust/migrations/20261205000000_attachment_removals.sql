-- CRM-T325: a file whose row is deleted is recorded here in the same transaction, and the row stays
-- until the file is gone, so a removal that fails (or a process that stops after the commit) is
-- retried rather than forgotten. The key is the stored file's random id: no name and no content.
CREATE TABLE attachment_removals (
    storage_key uuid PRIMARY KEY,
    queued_at timestamptz NOT NULL DEFAULT now()
);
