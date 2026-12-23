CREATE TABLE IF NOT EXISTS user_notification_settings (
    user_id UUID PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    order_status_updates BOOLEAN NOT NULL DEFAULT TRUE,
    promotional_offers BOOLEAN NOT NULL DEFAULT TRUE,
    product_alerts BOOLEAN NOT NULL DEFAULT TRUE,
    post_activities BOOLEAN NOT NULL DEFAULT TRUE,
    chat_messages BOOLEAN NOT NULL DEFAULT TRUE,
    wallet_transactions BOOLEAN NOT NULL DEFAULT TRUE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

-- Trigger to update updated_at timestamp
CREATE OR REPLACE FUNCTION update_notification_settings_timestamp()
RETURNS TRIGGER AS $$
BEGIN
    NEW.updated_at = NOW();
    RETURN NEW;
END;
$$ language 'plpgsql';

CREATE TRIGGER update_notification_settings_modtime
    BEFORE UPDATE ON user_notification_settings
    FOR EACH ROW
    EXECUTE PROCEDURE update_notification_settings_timestamp();
