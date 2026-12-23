-- A product's displayed image references. Separate attachment-style table,
-- deliberately not embedded in the products row — mirrors this feature's
-- sibling group-attachment/package tables (product_complimentary_groups
-- etc, migration 20260907000001) rather than Service's embedded-array
-- shape (service_media), to avoid touching the already-shipped Product
-- entity and its existing test suite.
SET lock_timeout = '5s';

CREATE TABLE product_images (
    product_id  UUID NOT NULL REFERENCES products(id) ON DELETE CASCADE,
    media_id    UUID NOT NULL REFERENCES media(id) ON DELETE CASCADE,
    url         TEXT NOT NULL,
    position    SMALLINT NOT NULL CHECK (position BETWEEN 0 AND 4),
    created_at  TIMESTAMPTZ NOT NULL DEFAULT now(),
    PRIMARY KEY (product_id, media_id),
    UNIQUE (product_id, position)
);

CREATE INDEX idx_product_images_product_id ON product_images (product_id);
