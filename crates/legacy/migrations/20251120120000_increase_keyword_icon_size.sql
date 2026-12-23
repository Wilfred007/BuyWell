-- Increase icon column size to support Cloudflare UUIDs (36 characters) and emojis
-- UUIDs are 36 characters, so we increase to VARCHAR(500) to be safe

ALTER TABLE keywords 
    ALTER COLUMN icon TYPE VARCHAR(500);

COMMENT ON COLUMN keywords.icon IS 'Cloudflare image UUID (36 chars) or emoji. Auto-filled with UUID when image is uploaded.';

