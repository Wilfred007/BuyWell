-- Owner-scoped media objects, backed by Cloudflare Images (kind = 'image')
-- or R2 (kind = 'file'). Owned by the media bounded context. `users` is
-- read-only from here (a plain FK), never written. CASCADE is safe: media is
-- not financial data.
SET lock_timeout = '5s';

CREATE TABLE media (
    id           UUID PRIMARY KEY,
    owner_id     UUID NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    kind         TEXT NOT NULL CHECK (kind IN ('image', 'file')),
    status       TEXT NOT NULL CHECK (status IN ('pending', 'ready')),
    content_type TEXT NOT NULL,
    provider_ref TEXT NOT NULL,
    url          TEXT,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at   TIMESTAMPTZ NOT NULL DEFAULT now()
);
