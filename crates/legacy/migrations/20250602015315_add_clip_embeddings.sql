-- Add migration script here
-- Add CLIP embedding column to product_images table
ALTER TABLE product_images 
ADD COLUMN clip_embedding JSONB;

-- Add index for faster embedding searches (if using pgvector extension)
-- CREATE INDEX IF NOT EXISTS idx_product_images_clip_embedding ON product_images USING gin(clip_embedding);