-- Tier 4: admins. Run after 30_chat.sql:  psql -v ON_ERROR_STOP=1 --single-transaction
--
-- Password hashes copy over unchanged. Legacy stored Argon2i PHC strings; the
-- new Argon2PasswordHasher verifies through argon2's PasswordVerifier, which
-- reads the algorithm from the hash itself, so argon2i/d/id all verify (checked
-- against argon2 0.5.3 for all three). The one legacy row holding the literal
-- 'disabled' is not a PHC string and can never verify, and it imports inactive.
--
-- Legacy admins had no role. Least privilege: everyone lands as 'support' and
-- must be promoted by a superadmin. Never guess a higher role from a table that
-- did not record one. Login still requires the email OTP second factor, and
-- the new-stack admin flow locks an account after repeated failures.
--
-- Legacy phone_number has no target column and is dropped. An email that
-- already exists (the env-seeded first admin) wins: ON CONFLICT DO NOTHING
-- covers both the id and the unique email.
INSERT INTO admins (id, email, password_hash, status, role, created_at, updated_at)
SELECT a.id, lower(btrim(a.email)), a.password_hash,
       CASE WHEN lower(a.status) IN ('active', 'inactive') THEN lower(a.status) END,
       'support', a.created_at, a.updated_at
FROM legacy_src.admins a
ON CONFLICT DO NOTHING;
