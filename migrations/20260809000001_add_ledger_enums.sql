-- Enum types for the double-entry ledger.
--
-- Every value here is a transcription of a value object in
-- `crates/domain/src/wallet/value_object/` — the domain is the source of
-- truth and this file must not invent a variant it does not have.
--
-- These are native Postgres enums rather than the `TEXT` + `CHECK` pattern the
-- rest of the new stack uses (see `media`, `contacts`). arch-ref §4.3 specifies
-- real enum types for the ledger, and the money tables are the ones worth the
-- stronger typing: an adapter binds a typed value, not an arbitrary string.
--
-- `normal_balance` is deliberately absent. It is a pure function of the account
-- kind (`LedgerAccountKind::normal_balance`); storing a copy creates a second
-- source of truth that can disagree with the first.
SET lock_timeout = '5s';

-- `LedgerAccountKind`
CREATE TYPE ledger_account_kind AS ENUM (
    'user_wallet',
    'escrow',
    'platform_revenue',
    'payment_gateway',
    'settlement_bank'
);

-- `EntryDirection`
CREATE TYPE entry_direction AS ENUM ('debit', 'credit');

-- `TransactionStatus`
CREATE TYPE ledger_tx_status AS ENUM ('pending', 'posted', 'archived');

-- `LedgerTransactionKind`
CREATE TYPE ledger_tx_kind AS ENUM (
    'funding',
    'withdrawal',
    'transfer',
    'purchase',
    'escrow_release',
    'reversal',
    'adjustment'
);

-- `InitiatedVia`
CREATE TYPE initiated_via AS ENUM ('api', 'webhook', 'admin', 'scheduler');

-- The persisted half of `IdempotencyOutcome`. `Started` is not a stored state:
-- it is what the caller is told when the INSERT wins, and the row it inserts is
-- `in_progress`.
CREATE TYPE idempotency_status AS ENUM ('in_progress', 'succeeded', 'failed');

-- The `Outbox` port's message lifecycle.
CREATE TYPE outbox_status AS ENUM ('pending', 'dispatched', 'failed');

-- Provider webhook processing lifecycle.
CREATE TYPE webhook_status AS ENUM ('received', 'processed', 'failed');
