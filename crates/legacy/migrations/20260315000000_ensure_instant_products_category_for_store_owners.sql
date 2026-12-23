-- Backfill: ensure every store owner has an "Instant products" user category.
-- This allows instant product flows with complimentary/extras to work for existing stores
-- created before we started auto-creating this category on store creation.

INSERT INTO user_categories (user_id, name, created_at, updated_at)
SELECT DISTINCT s.owner_id, 'Instant products', NOW(), NOW()
FROM stores s
WHERE s.status = 'active'
  AND NOT EXISTS (
    SELECT 1 FROM user_categories uc
    WHERE uc.user_id = s.owner_id AND uc.name = 'Instant products'
  )
ON CONFLICT (user_id, name) DO NOTHING;
