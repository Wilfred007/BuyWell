-- 20250605120000_create_user_saved_cards.sql
CREATE TABLE user_saved_cards (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    user_id UUID NOT NULL REFERENCES users(id),
    email TEXT NOT NULL,
    authorization_code TEXT NOT NULL,
    signature TEXT NOT NULL,
    authorization_json JSONB NOT NULL,
    created_at TIMESTAMP DEFAULT now(),
    UNIQUE(user_id, signature)
);
