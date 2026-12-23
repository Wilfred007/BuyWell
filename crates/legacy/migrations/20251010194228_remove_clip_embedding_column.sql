-- Remove clip_embedding column from product_images table
-- This column is no longer needed as embeddings are now stored in Qdrant

ALTER TABLE product_images DROP COLUMN IF EXISTS clip_embedding;