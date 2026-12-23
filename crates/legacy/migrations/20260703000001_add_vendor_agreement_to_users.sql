-- Stage 1 eligibility: track when a vendor accepted the latest vendor agreement.
-- NULL means they have not yet accepted. Non-null means accepted.
ALTER TABLE users
    ADD COLUMN IF NOT EXISTS accepted_vendor_agreement_at TIMESTAMPTZ;

CREATE INDEX IF NOT EXISTS idx_users_accepted_vendor_agreement
    ON users(accepted_vendor_agreement_at)
    WHERE accepted_vendor_agreement_at IS NOT NULL;
