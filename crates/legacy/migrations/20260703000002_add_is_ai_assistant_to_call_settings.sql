-- Stage 2 availability: flag AI-assistant stores so human vendors are prioritised.
-- When true, this store's responses are AI-handled and should ring after human vendors.
ALTER TABLE call_settings
    ADD COLUMN IF NOT EXISTS is_ai_assistant BOOLEAN NOT NULL DEFAULT FALSE;

CREATE INDEX IF NOT EXISTS idx_call_settings_is_ai_assistant
    ON call_settings(is_ai_assistant)
    WHERE is_ai_assistant = TRUE;
