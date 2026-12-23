-- Notification preferences: one row per user, per-category push toggles.
-- Owned by the notification bounded context. `users` is read-only from
-- here (a plain FK), never written. No row need exist until a user changes
-- something — the domain default (all enabled) covers everyone else; the
-- timestamps here are for ops/debugging only, not exposed by the domain
-- entity (see NotificationPreferences's doc comment).
SET lock_timeout = '5s';

CREATE TABLE notification_preferences (
    user_id              UUID PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    order_status_updates BOOLEAN NOT NULL DEFAULT true,
    promotional_offers   BOOLEAN NOT NULL DEFAULT true,
    product_alerts       BOOLEAN NOT NULL DEFAULT true,
    post_activities      BOOLEAN NOT NULL DEFAULT true,
    chat_messages        BOOLEAN NOT NULL DEFAULT true,
    wallet_transactions  BOOLEAN NOT NULL DEFAULT true,
    created_at           TIMESTAMPTZ NOT NULL DEFAULT now(),
    updated_at           TIMESTAMPTZ NOT NULL DEFAULT now()
);
