-- Add bulk dispatch columns to calls table (spec §7)
ALTER TABLE calls ADD COLUMN IF NOT EXISTS id_type TEXT;
ALTER TABLE calls ADD COLUMN IF NOT EXISTS call_ui_type TEXT;
ALTER TABLE calls ADD COLUMN IF NOT EXISTS callee_user_id UUID;
ALTER TABLE calls ADD COLUMN IF NOT EXISTS callee_store_id UUID;
ALTER TABLE calls ADD COLUMN IF NOT EXISTS callee_category_id INTEGER;
ALTER TABLE calls ADD COLUMN IF NOT EXISTS callee_keyword_id UUID;
ALTER TABLE calls ADD COLUMN IF NOT EXISTS dispatch_queue JSONB;
ALTER TABLE calls ADD COLUMN IF NOT EXISTS attempt_history JSONB;
ALTER TABLE calls ADD COLUMN IF NOT EXISTS current_attempt_index INTEGER DEFAULT 0;

CREATE INDEX IF NOT EXISTS idx_calls_id_type ON calls(id_type);
