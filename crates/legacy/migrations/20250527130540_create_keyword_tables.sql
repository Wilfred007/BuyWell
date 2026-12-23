-- Create keywords table to store unique keywords extracted from images
CREATE TABLE IF NOT EXISTS keywords (
    id SERIAL PRIMARY KEY,
    keyword_text VARCHAR(255) NOT NULL UNIQUE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

-- Create product_keywords table to link products to keywords (many-to-many)
CREATE TABLE IF NOT EXISTS product_keywords (
    id SERIAL PRIMARY KEY,
    product_id INTEGER NOT NULL REFERENCES products(id) ON DELETE CASCADE,
    keyword_id INTEGER NOT NULL REFERENCES keywords(id) ON DELETE CASCADE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (product_id, keyword_id) -- Ensure a product is not linked to the same keyword multiple times
);

-- Create product_image_keywords table to link specific product images to keywords (many-to-many)
CREATE TABLE IF NOT EXISTS product_image_keywords (
    id SERIAL PRIMARY KEY,
    product_image_id INTEGER NOT NULL REFERENCES product_images(id) ON DELETE CASCADE,
    keyword_id INTEGER NOT NULL REFERENCES keywords(id) ON DELETE CASCADE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    UNIQUE (product_image_id, keyword_id) -- Ensure an image is not linked to the same keyword multiple times
);

-- Optional: Add indexes for faster lookups
CREATE INDEX IF NOT EXISTS idx_keywords_text ON keywords(keyword_text);
CREATE INDEX IF NOT EXISTS idx_product_keywords_product_id ON product_keywords(product_id);
CREATE INDEX IF NOT EXISTS idx_product_keywords_keyword_id ON product_keywords(keyword_id);
CREATE INDEX IF NOT EXISTS idx_product_image_keywords_product_image_id ON product_image_keywords(product_image_id);
CREATE INDEX IF NOT EXISTS idx_product_image_keywords_keyword_id ON product_image_keywords(keyword_id);