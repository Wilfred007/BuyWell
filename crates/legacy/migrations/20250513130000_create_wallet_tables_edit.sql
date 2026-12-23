-- Update existing schema (if using a new migration)
ALTER TABLE wallets
    ALTER COLUMN balance TYPE DOUBLE PRECISION;

ALTER TABLE wallet_transactions
    ALTER COLUMN amount TYPE DOUBLE PRECISION;
