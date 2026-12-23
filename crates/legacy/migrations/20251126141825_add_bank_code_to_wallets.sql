-- Add migration script here
ALTER TABLE wallets
    ADD COLUMN bank_code VARCHAR(20);