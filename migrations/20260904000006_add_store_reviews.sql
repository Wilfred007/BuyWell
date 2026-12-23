-- Store reviews: one user, at most one review per store. Rating is a
-- SMALLINT 1-5, not FLOAT — legacy stored it as FLOAT, which carries no
-- fractional meaning for a whole-number star rating (CLAUDE.md's binary-float
-- caution applies beyond money: don't use it for a value with exact expected
-- precision).
SET lock_timeout = '5s';

CREATE TABLE store_reviews (
    id           UUID PRIMARY KEY,
    store_id     UUID NOT NULL REFERENCES stores(id) ON DELETE CASCADE,
    user_id      UUID NOT NULL REFERENCES users(id),
    rating       SMALLINT NOT NULL CHECK (rating BETWEEN 1 AND 5),
    review_text  TEXT,
    created_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at   TIMESTAMPTZ NOT NULL DEFAULT now(),
    UNIQUE (store_id, user_id)
);
