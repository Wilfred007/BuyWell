-- Grant admins a privilege level (P4-14). Until now every admin was implicitly a
-- superadmin: authorization was the single coarse check "does this token carry
-- role=admin". The role is TEXT, like `status` here and `role` on `users`, so the
-- set can grow without a migration; unknown text is rejected in Rust by
-- AdminRole::parse (fail closed), which is why there is no CHECK constraint.
--
-- The DEFAULT exists only to backfill. Every admin row that can exist today came
-- from seed_first_admin, which creates the env-seeded break-glass account, so
-- 'superadmin' is the correct backfill. The default is dropped immediately after
-- so no FUTURE insert can acquire a privilege level by omission — it must name
-- one, which Admin::register already forces on the Rust side.
--
-- Auth state, not money. No money columns.
SET lock_timeout = '5s';

ALTER TABLE admins ADD COLUMN role TEXT NOT NULL DEFAULT 'superadmin';
ALTER TABLE admins ALTER COLUMN role DROP DEFAULT;
