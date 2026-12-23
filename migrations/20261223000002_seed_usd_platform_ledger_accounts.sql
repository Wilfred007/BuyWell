-- The platform accounts for USD, one per kind, mirroring the NGN set seeded by
-- `20260809000008`.
--
-- That migration said "a USD platform account is one INSERT the day one does".
-- This is that day: Stellar USDC deposits are credited as a USD balance, and
-- `FundWallet` looks up the `payment_gateway` account for the funded currency,
-- so without this row the very first USDC deposit would fail with
-- `AccountNotFound`.
--
-- All four kinds are seeded, not just the gateway. Escrow, revenue and
-- settlement are looked up the same way by their own flows, and a half-seeded
-- currency fails at the first of those flows rather than here.
--
-- Fixed literal UUIDs, continuing the sequence, for the same reason as the NGN
-- set: a support query written against one environment works in another.
SET lock_timeout = '5s';

INSERT INTO ledger_accounts (id, kind, owner_user_id, currency, active)
VALUES
    ('00000000-0000-4000-8000-000000000005', 'escrow',           NULL, 'USD', TRUE),
    ('00000000-0000-4000-8000-000000000006', 'platform_revenue', NULL, 'USD', TRUE),
    ('00000000-0000-4000-8000-000000000007', 'payment_gateway',  NULL, 'USD', TRUE),
    ('00000000-0000-4000-8000-000000000008', 'settlement_bank',  NULL, 'USD', TRUE)
ON CONFLICT (id) DO NOTHING;

-- A zero snapshot up front, so the `SELECT ... FOR UPDATE` that every ledger
-- write takes always finds a row to lock and never has to insert one under
-- contention.
INSERT INTO ledger_balance_snapshots (account_id, balance, last_entry_seq)
SELECT id, 0, 0
FROM ledger_accounts
WHERE kind <> 'user_wallet'
  AND currency = 'USD'
ON CONFLICT (account_id) DO NOTHING;
