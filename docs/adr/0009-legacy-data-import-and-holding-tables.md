# 9. Legacy data is copied into the new schema; unresolved data goes to holding tables

- Status: Accepted
- Date: 2026-09-30

## Context

The new server was deployed on its own empty database while the legacy
production database kept all real data (228 users, 129 stores, 571 products,
6,565 chat messages). Users saw an empty app.

The two schemas share 40 table names and 36 of them differ. Applying the
new-stack migrations to the legacy database would fail on 38 plain
`CREATE TABLE`s, and the 194 legacy rows in `_sqlx_migrations` have no matching
files, which sqlx rejects. Even a forced fix would inherit legacy money and
identity shapes the new design replaced: `wallets.balance` is a `double
precision`, while the new design keeps money as `NUMERIC(20,4)` derived from the ledger, ids are
integers, and messages are end-to-end ciphertext the new `messages` table
cannot represent.

## Options

1. Reconcile the legacy schema in place, then run the new migrations on it.
2. Roll back to the legacy binary.
3. Copy the data into the new database and leave the legacy database untouched.

## Decision

Option 3. The legacy database is a read-only source and is never migrated.

- A pre-import backup is taken. The legacy dump is restored into a scratch
  database, its schema is renamed `legacy_src` and copied into the target
  database, and numbered SQL files under `tools/legacy-import/` move the data.
  The whole ETL runs in one transaction per file and every statement is
  re-runnable (`ON CONFLICT DO NOTHING`, ids derived from legacy ids with
  `md5('<kind>:' || id)::uuid`).
- Anything with an obvious target is mapped. A value the mapping does not
  recognise produces `NULL` in a `NOT NULL` column and aborts the transaction, so
  an unknown status is looked at rather than guessed.
- Anything whose new shape is undecided or would need invented data goes to a
  `legacy_*` **holding table** with the original values, added by forward
  migrations `20260930000001` to `20260930000003`:
  - `legacy_wallets`, `legacy_wallet_transactions`, `legacy_user_loyalty_points`
    (ledger and rewards shape not final; ledger entries are not fabricated).
  - `legacy_orders`, `legacy_order_items`, `legacy_order_status_history`
    (`orders.ledger_transaction_id` is required and legacy orders never had a
    ledger transaction).
  - `legacy_service_pricing`, `legacy_unpriced_services` (services need a price
    above zero; 39 legacy services had none).
  - `legacy_chat_*`, `legacy_notifications` (ciphertext and wrapped keys
    preserved byte for byte; the new schema has no equivalent, and importing
    them would show garbage or thousands of stale unread items).
- Money in holding tables is `NUMERIC(20,4)` plus a `*_raw` text column holding
  the exact legacy float, so no rounding decision at import time is final.
  Holding-table rows reference `users` with `ON DELETE RESTRICT`, so erasing a
  user cannot silently delete financial records.
- No mapping copies a vendor's private category into the public
  `catalog_categories` (ADR 0008). Services take the seeded category with the
  same name, else `Other`.
- Nothing reads a holding table. Each is dropped once its data has been moved
  to the final table and checked.

## Consequences

- Users get their accounts, stores, catalog, keywords and chat requests back.
  Wallet balances, order history, chat history and notifications are not visible
  in the app until the follow-up work that reads the holding tables: the ledger
  and rewards schemas, an order-history policy, and a chat key format.
- Every holding table is a debt with an owner: the holding-table migrations are
  forward-only and each names what will consume it.
- Passwords for legacy admins carry over (argon2i hashes verify under the new
  verifier). They import as `support`, the lowest role, because legacy recorded
  no role.
- Some legacy fields have no target and are dropped from the import (store
  logos and banners, product stock counts, user settings JSON). The backup keeps
  them. The 2026-09-30 dump is `/root/backups/legacy-main-20260930-053348.dump`
  on the production host.
- The import is rehearsed against a throwaway database on the production host,
  so real data never leaves it, and `99_verify.sql` reports per-table parity and
  money totals before the live run.
