-- A message that has exhausted its attempts is `dead`: no further delivery is
-- attempted and somebody must be paged. `failed` cannot express it — that state
-- carries a `next_attempt_at` and means "try again later", which is precisely
-- what must stop happening.
--
-- A silently abandoned payout is a customer who never got their money, so the
-- terminal state is explicit and greppable rather than implied by an attempt
-- count nobody watches.
--
-- `ALTER TYPE ... ADD VALUE` is permitted inside a transaction on PostgreSQL 12
-- and later provided the new label is not used in the same transaction. It is
-- not used here.
SET lock_timeout = '5s';

ALTER TYPE outbox_status ADD VALUE 'dead';
