-- Product likes: one row per (product, user) like.
SET lock_timeout = '5s';

CREATE TABLE product_likes (
    product_id  UUID NOT NULL REFERENCES products(id) ON DELETE CASCADE,
    user_id     UUID NOT NULL REFERENCES users(id),
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (product_id, user_id)
);

CREATE INDEX idx_product_likes_user_id ON product_likes (user_id);
