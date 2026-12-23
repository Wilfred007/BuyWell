-- Stellar as a payment rail: admit `'stellar'` wherever a provider is recorded.
--
-- Only the two money-provider CHECKs change. `kyc_verifications` and `media`
-- also have a `provider` column, but those name an identity vendor and a
-- storage backend, not a payment rail, and are deliberately left alone.
--
-- The constraints are inline CHECKs from their original migrations, so
-- Postgres named them `<table>_provider_check`. They are dropped and re-added
-- in the same transaction: there is no window in which a row can be written
-- that neither version would have accepted.
SET lock_timeout = '5s';

ALTER TABLE webhook_events
    DROP CONSTRAINT webhook_events_provider_check,
    ADD CONSTRAINT webhook_events_provider_check
        CHECK (provider IN ('paystack', 'monnify', 'stellar'));

ALTER TABLE reconciliation_issues
    DROP CONSTRAINT reconciliation_issues_provider_check,
    ADD CONSTRAINT reconciliation_issues_provider_check
        CHECK (provider IN ('paystack', 'monnify', 'stellar'));
