-- Let the outbox carry Stellar payouts.
--
-- `outbox.kind` is TEXT, but `20260924000012` pinned it to the kinds that existed then
-- with a CHECK. A Stellar payout is its own kind (`stellar_payout`) on purpose: the bank
-- payout worker decodes every `payout` message as a bank instruction and would abandon a
-- Stellar one as malformed. Without this, the very first Stellar withdrawal fails when
-- its message is written, after the user's money has been reserved in the same
-- transaction — which rolls back, so nothing is lost, but nothing can be withdrawn.
--
-- Added `NOT VALID` then validated, as that migration did, so the table is not held under
-- a long lock while every existing row is checked.
SET lock_timeout = '5s';

ALTER TABLE outbox DROP CONSTRAINT outbox_kind_supported;

ALTER TABLE outbox
    ADD CONSTRAINT outbox_kind_supported
    CHECK (kind IN ('payout', 'stellar_payout', 'chat_transfer_message')) NOT VALID;

ALTER TABLE outbox VALIDATE CONSTRAINT outbox_kind_supported;
