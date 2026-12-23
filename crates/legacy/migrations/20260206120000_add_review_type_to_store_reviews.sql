-- Add review_type to store_reviews to distinguish between order and call reviews
ALTER TABLE store_reviews
ADD COLUMN review_type TEXT NOT NULL DEFAULT 'order';

-- Existing data will automatically be marked as 'order' reviews via the DEFAULT above

-- Update uniqueness so a user can have separate reviews per store per type
ALTER TABLE store_reviews
DROP CONSTRAINT IF EXISTS store_reviews_user_id_store_id_key;

ALTER TABLE store_reviews
ADD CONSTRAINT store_reviews_user_store_type_unique UNIQUE (user_id, store_id, review_type);

-- Optional index to help filter by review_type if needed
CREATE INDEX IF NOT EXISTS idx_store_reviews_review_type ON store_reviews(review_type);

