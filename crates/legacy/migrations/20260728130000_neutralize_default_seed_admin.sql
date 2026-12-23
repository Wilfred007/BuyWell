-- Neutralize the default seeded admin (hardcoded credential, CLAUDE.md §2.3).
-- The seed lives in 20250411000001_create_auth_tables.sql, which is already
-- applied everywhere and must never be edited (§2.4) — this is a forward
-- migration. We neutralize rather than DELETE to avoid failing on unknown
-- foreign-key references (a failed migration blocks boot). This makes the known
-- password 'password@123' stop authenticating; the value below is not a valid
-- Argon2 PHC string, so password verification rejects it outright. Admin login
-- is already fail-closed in code — this is defense in depth.
SET lock_timeout = '5s';

UPDATE admins
SET password_hash = 'disabled-by-migration-slice-e1',
    status = 'inactive',
    updated_at = NOW()
WHERE email = 'iteoluwakisibello@gmail.com';
