-- Funding intents for Stellar: the memo that ties an on-chain payment to a user.
--
-- A Stellar deposit has no hosted checkout and no provider-echoed reference.
-- The payer sends USDC to one shared platform address, and the **memo** on the
-- transaction is the only thing that says whose deposit it is — the same job
-- `reference` does for Paystack.
--
-- `MEMO_ID` (a u64) is used rather than `MEMO_TEXT` because wallets and
-- exchanges handle a bare number more reliably than a string, and because a
-- text memo is capped at 28 bytes. Postgres `BIGINT` is signed, so the CHECK
-- keeps the value inside 1..=i64::MAX; the memo space is then 2^63, which is
-- ample for random allocation without a collision in practice, and the UNIQUE
-- constraint turns the astronomically unlikely collision into an error the
-- caller retries rather than two intents sharing a memo.
--
-- NULL for every non-Stellar intent. A memo identifies *which intent*, never
-- *how much* or *in what asset*: those come from the on-chain operation, and
-- the intent's own amount and currency are only what the user said they would
-- pay.
SET lock_timeout = '5s';

ALTER TABLE funding_intents
    ADD COLUMN stellar_memo BIGINT,
    ADD CONSTRAINT funding_intents_stellar_memo_positive
        CHECK (stellar_memo IS NULL OR stellar_memo > 0),
    ADD CONSTRAINT funding_intents_stellar_memo_unique
        UNIQUE (stellar_memo);
