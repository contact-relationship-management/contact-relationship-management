-- Seed the four built-in consent purposes that the baseline schema-only dump
-- leaves empty on fresh databases (CRM-D21 / CRM-T166). Existing installations
-- keep any administrator edits via ON CONFLICT DO NOTHING.

INSERT INTO consent_purposes (key, "position", names, descriptions, active, soft_opt_in_eligible)
VALUES
    ('marketing', 0, '{"en": "Marketing"}'::jsonb, '{"en": "Promotional and campaign messages"}'::jsonb, true, false),
    ('newsletter', 1, '{"en": "Newsletter"}'::jsonb, '{"en": "Periodic news and updates"}'::jsonb, true, false),
    ('events', 2, '{"en": "Events"}'::jsonb, '{"en": "Event invitations and announcements"}'::jsonb, true, false),
    ('product_updates', 3, '{"en": "Product updates"}'::jsonb, '{"en": "Release notes and product changes"}'::jsonb, true, false)
ON CONFLICT (key) DO NOTHING;
