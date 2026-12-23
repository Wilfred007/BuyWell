-- Add migration script here
-- Create image processing queue table
CREATE TABLE IF NOT EXISTS image_processing_queue (
    id SERIAL PRIMARY KEY,
    product_image_id INTEGER NOT NULL REFERENCES product_images(id) ON DELETE CASCADE,
    image_id VARCHAR(255) NOT NULL,
    status VARCHAR(20) NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'processing', 'completed', 'failed')),
    attempts INTEGER NOT NULL DEFAULT 0,
    last_attempt_at TIMESTAMPTZ,
    error_message TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

-- Add indexes for faster lookups
CREATE INDEX IF NOT EXISTS idx_image_processing_queue_status ON image_processing_queue(status);
CREATE INDEX IF NOT EXISTS idx_image_processing_queue_product_image_id ON image_processing_queue(product_image_id);