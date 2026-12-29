-- Structured engagement exercises for partner and public engagement (CRM-T324, idea 7).
-- DDL only: no rows inserted by migration (CRM-R100).

CREATE TABLE engagement_exercises (
    pid uuid PRIMARY KEY,
    title character varying(200) NOT NULL,
    purpose character varying(64) NOT NULL,
    status character varying(32) NOT NULL DEFAULT 'planned',
    opens_on date,
    closes_on date,
    summary character varying(1000),
    created_at timestamp with time zone NOT NULL DEFAULT CURRENT_TIMESTAMP,
    updated_at timestamp with time zone NOT NULL DEFAULT CURRENT_TIMESTAMP,
    created_by character varying
);

CREATE TABLE engagement_exercise_participants (
    exercise_pid uuid NOT NULL REFERENCES engagement_exercises(pid) ON DELETE CASCADE,
    contact_pid uuid NOT NULL REFERENCES contacts(pid) ON DELETE CASCADE,
    invited_on date,
    responded_on date,
    outcome character varying(32) NOT NULL DEFAULT 'invited',
    recorded_at timestamp with time zone NOT NULL DEFAULT CURRENT_TIMESTAMP,
    recorded_by character varying,
    PRIMARY KEY (exercise_pid, contact_pid)
);

CREATE INDEX idx_engagement_exercise_participants_contact
    ON engagement_exercise_participants (contact_pid);
