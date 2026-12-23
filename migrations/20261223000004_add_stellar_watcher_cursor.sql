-- Where the Stellar deposit watcher left off.
--
-- The watcher streams payments to the platform account from Horizon. On
-- restart it must resume from the last payment it finished with, or it either
-- replays history (harmless but slow) or skips whatever arrived while it was
-- down (a deposit nobody credits).
--
-- Keyed by account, not a singleton. If the platform address is ever rotated,
-- the new address starts with no row and therefore from the beginning, rather
-- than inheriting a cursor that means nothing on a different account's stream.
--
-- The cursor is advanced only **after** the credit it covers has committed, so
-- a crash between the two replays that payment. The replay is safe because the
-- credit is idempotent on the transaction hash and operation index; the
-- converse order would lose it.
SET lock_timeout = '5s';

CREATE TABLE stellar_watcher_cursors (
    account      TEXT PRIMARY KEY CHECK (account ~ '^G[A-Z2-7]{55}$'),
    -- Horizon's opaque `paging_token` for the last payment fully handled.
    paging_token TEXT NOT NULL CHECK (paging_token <> ''),
    updated_at   TIMESTAMPTZ NOT NULL DEFAULT now()
);
