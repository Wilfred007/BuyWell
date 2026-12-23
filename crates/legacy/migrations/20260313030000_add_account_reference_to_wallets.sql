-- Add account_reference to wallets table
ALTER TABLE wallets ADD COLUMN IF NOT EXISTS account_reference VARCHAR(100);
CREATE UNIQUE INDEX IF NOT EXISTS idx_wallets_account_reference ON wallets(account_reference) WHERE account_reference IS NOT NULL;
