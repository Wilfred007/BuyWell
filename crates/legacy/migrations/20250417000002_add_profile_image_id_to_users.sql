ALTER TABLE users
    ADD COLUMN IF NOT EXISTS profile_image_file_id VARCHAR(64);