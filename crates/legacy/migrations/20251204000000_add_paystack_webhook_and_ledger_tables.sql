-- Add tables and columns to support hardened Paystack webhook processing,
-- checkout sessions, reconciliation, payouts, and richer wallet ledger semantics.

-- 1) Webhook events table (idempotency + audit)
CREATE TABLE IF NOT EXISTS webhook_events (
    id UUID PRIMARY KEY DEFAULT uuid_generate_v4(),
    reference VARCHAR(100) NOT NULL,
    paystack_event_id VARCHAR(100),
    event_type VARCHAR(50),
    status VARCHAR(20) NOT NULL DEFAULT 'processing', -- processing | processed | failed
    raw_body TEXT,
    headers_json JSONB,
    verification_ok BOOLEAN,
    last_error TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

-- Ensure each Paystack reference is processed at most once.
CREATE UNIQUE INDEX IF NOT EXISTS idx_webhook_events_reference
    ON webhook_events(reference);

-- Optional index if you decide to use Paystack event id as an additional idempotency key.
CREATE INDEX IF NOT EXISTS idx_webhook_events_paystack_event_id
    ON webhook_events(paystack_event_id);


-- 2) Checkout sessions table (authoritative record for checkouts)
CREATE TABLE IF NOT EXISTS checkout_sessions (
    checkout_id UUID PRIMARY KEY,
    user_id UUID NOT NULL REFERENCES users(id),
    amount DOUBLE PRECISION NOT NULL,
    currency VARCHAR(10) NOT NULL DEFAULT 'NGN',
    payment_source VARCHAR(20) NOT NULL DEFAULT 'card', -- card | wallet | other
    status VARCHAR(30) NOT NULL DEFAULT 'pending',      -- pending | processing | processed | failed | manual_review
    paystack_reference VARCHAR(100),
    metadata JSONB,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_checkout_sessions_user_id
    ON checkout_sessions(user_id);

CREATE INDEX IF NOT EXISTS idx_checkout_sessions_paystack_reference
    ON checkout_sessions(paystack_reference);

CREATE INDEX IF NOT EXISTS idx_checkout_sessions_status
    ON checkout_sessions(status);


-- 3) Extend wallet_transactions to behave as a richer immutable ledger
ALTER TABLE wallet_transactions
    ADD COLUMN IF NOT EXISTS currency VARCHAR(10) NOT NULL DEFAULT 'NGN',
    ADD COLUMN IF NOT EXISTS source VARCHAR(50), -- wallet | paystack_card | paystack_transfer | adjustment | etc.
    ADD COLUMN IF NOT EXISTS fee_amount DOUBLE PRECISION NOT NULL DEFAULT 0,
    ADD COLUMN IF NOT EXISTS gross_amount DOUBLE PRECISION,
    ADD COLUMN IF NOT EXISTS net_amount DOUBLE PRECISION;

-- Backfill gross_amount/net_amount for existing rows where they are NULL.
UPDATE wallet_transactions
SET
    gross_amount = COALESCE(gross_amount, amount),
    net_amount   = COALESCE(net_amount, amount)
WHERE gross_amount IS NULL
   OR net_amount IS NULL;


-- 4) Reconciliation issues table (optional, used by background reconciliation job)
CREATE TABLE IF NOT EXISTS reconciliation_issues (
    id UUID PRIMARY KEY DEFAULT uuid_generate_v4(),
    paystack_reference VARCHAR(100),
    local_reference VARCHAR(100),
    kind VARCHAR(50) NOT NULL, -- missing_local | amount_mismatch | status_mismatch | duplicate | other
    details JSONB,
    resolved BOOLEAN NOT NULL DEFAULT FALSE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    resolved_at TIMESTAMPTZ
);

CREATE INDEX IF NOT EXISTS idx_reconciliation_issues_paystack_reference
    ON reconciliation_issues(paystack_reference);

CREATE INDEX IF NOT EXISTS idx_reconciliation_issues_resolved
    ON reconciliation_issues(resolved);


-- 5) Payouts table (for Paystack transfer flows and retries)
CREATE TABLE IF NOT EXISTS payouts (
    id UUID PRIMARY KEY DEFAULT uuid_generate_v4(),
    user_id UUID REFERENCES users(id),
    wallet_id UUID REFERENCES wallets(id),
    amount DOUBLE PRECISION NOT NULL,
    currency VARCHAR(10) NOT NULL DEFAULT 'NGN',
    paystack_transfer_code VARCHAR(100),
    status VARCHAR(30) NOT NULL DEFAULT 'pending', -- pending | processing | succeeded | failed | manual_review
    attempts INTEGER NOT NULL DEFAULT 0,
    last_error TEXT,
    metadata JSONB,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX IF NOT EXISTS idx_payouts_user_id
    ON payouts(user_id);

CREATE INDEX IF NOT EXISTS idx_payouts_wallet_id
    ON payouts(wallet_id);

CREATE INDEX IF NOT EXISTS idx_payouts_status
    ON payouts(status);


