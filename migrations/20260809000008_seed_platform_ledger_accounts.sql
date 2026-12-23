-- The platform accounts, one per kind per currency (OQ-L2, resolved).
--
-- Fixed literal UUIDs so the same identifiers hold in dev, CI and production —
-- a support query written against one environment works in another. Each gets a
-- zero snapshot row up front, so O3's `SELECT ... FOR UPDATE` on the snapshot
-- always finds a row to lock and never has to insert one under contention.
--
-- NGN only. `common::Currency` also has USD, and the CHECK admits it, but no
-- USD flow exists; a USD platform account is one INSERT the day one does.
SET lock_timeout = '5s';

INSERT INTO ledger_accounts (id, kind, owner_user_id, currency, active)
VALUES
    ('00000000-0000-4000-8000-000000000001', 'escrow',           NULL, 'NGN', TRUE),
    ('00000000-0000-4000-8000-000000000002', 'platform_revenue', NULL, 'NGN', TRUE),
    ('00000000-0000-4000-8000-000000000003', 'payment_gateway',  NULL, 'NGN', TRUE),
    ('00000000-0000-4000-8000-000000000004', 'settlement_bank',  NULL, 'NGN', TRUE)
ON CONFLICT (id) DO NOTHING;

INSERT INTO ledger_balance_snapshots (account_id, balance, last_entry_seq)
SELECT id, 0, 0
FROM ledger_accounts
WHERE kind <> 'user_wallet'
ON CONFLICT (account_id) DO NOTHING;
