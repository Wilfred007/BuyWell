-- Profile fields for the P15-09 slice: freeform descriptive data about a
-- user, filled in over time, not required at registration. All nullable,
-- purely additive — no backfill, no default-value churn.
SET lock_timeout = '5s';

ALTER TABLE users
    ADD COLUMN first_name       TEXT,
    ADD COLUMN last_name        TEXT,
    ADD COLUMN email            TEXT,
    ADD COLUMN country          TEXT,
    ADD COLUMN state            TEXT,
    ADD COLUMN city             TEXT,
    ADD COLUMN website          TEXT,
    ADD COLUMN date_of_birth    DATE,
    ADD COLUMN profile_image_id TEXT;
