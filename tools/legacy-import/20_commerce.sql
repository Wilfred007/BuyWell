-- Tier 2: commerce. Run after 10_identity.sql, in one transaction:
--   psql -v ON_ERROR_STOP=1 -v delivery_url=<Cloudflare Images delivery base> --single-transaction
-- Legacy integer ids become uuids via md5('<prefix>:' || id)::uuid so a re-run
-- lands on the same rows. Every INSERT is ON CONFLICT DO NOTHING.
--
-- Dropped on purpose (no target column): store logo/banner/contact_email/
-- settings/address/hierarchy fields, product quantity/approval fields, service
-- pricing type (kept in legacy_service_pricing), carts (ephemeral, and the new
-- cart is one-per-buyer while legacy was one-per-store), legacy orders (held in
-- legacy_orders, see migration 20260930000002).

-- store_categories ------------------------------------------------------------
-- Legacy `store_category_mappings` is the real global category table (every
-- assignment, keyword and favourite points at it). Legacy `store_categories`
-- (20 rows) is an older, unreferenced list and is NOT imported.
-- The legacy icon is a plain image URL, kept as text in icon_url rather than as
-- a media object (a media row needs an owning user, and a category has none).
INSERT INTO store_categories (id, name, description, icon_url, is_active, created_at, updated_at)
SELECT md5('legacy_store_category:' || m.id)::uuid, m.name, m.description,
       CASE WHEN m.icon ~ '^https?://' THEN m.icon END, true,
       COALESCE(m.created_at, now()), COALESCE(m.updated_at, now())
FROM legacy_src.store_category_mappings m
ON CONFLICT DO NOTHING;

-- Categories that already existed (same name) or were imported before icons were
-- carried get theirs now. Never overwrites an icon that is already set.
UPDATE store_categories c SET icon_url = m.icon
FROM legacy_src.store_category_mappings m
WHERE c.name = m.name AND m.icon ~ '^https?://'
  AND c.icon_url IS NULL AND c.icon_media_id IS NULL;

-- A migration may already have seeded a category with the same name; the unique
-- name then makes the insert above a no-op, so resolve legacy id -> target id by
-- name rather than assuming the derived id landed.
CREATE TEMP TABLE _store_cat_map AS
SELECT m.id AS legacy_id, c.id AS new_id
FROM legacy_src.store_category_mappings m
JOIN store_categories c ON c.name = m.name;

-- stores ----------------------------------------------------------------------
-- 'deleted' has no target status; suspended is the read-only state, which keeps
-- the history without letting the store trade. lat/lon are kept only when both
-- are present and in range (a CHECK ties them together).
INSERT INTO stores (id, owner_user_id, name, description, store_type, status, created_at, updated_at, latitude, longitude)
SELECT s.id, s.owner_id, s.name, s.description, lower(s.store_type::text),
       CASE WHEN lower(s.status) = 'active' THEN 'active'
            WHEN lower(s.status) IN ('deleted', 'suspended') THEN 'suspended' END,
       s.created_at, s.updated_at,
       CASE WHEN s.latitude BETWEEN -90 AND 90 AND s.longitude BETWEEN -180 AND 180 THEN s.latitude::text::numeric END,
       CASE WHEN s.latitude BETWEEN -90 AND 90 AND s.longitude BETWEEN -180 AND 180 THEN s.longitude::text::numeric END
FROM legacy_src.stores s
WHERE EXISTS (SELECT 1 FROM users u WHERE u.id = s.owner_id)
ON CONFLICT (id) DO NOTHING;

UPDATE stores st SET master_store_id = ls.master_store_id
FROM legacy_src.stores ls
WHERE ls.id = st.id AND ls.master_store_id IS NOT NULL AND st.master_store_id IS NULL
  AND ls.master_store_id <> ls.id
  AND EXISTS (SELECT 1 FROM stores m WHERE m.id = ls.master_store_id);

INSERT INTO store_category_assignments (store_id, category_id, created_at)
SELECT a.store_id, m.new_id, COALESCE(a.created_at, now())
FROM legacy_src.store_category_assignments a
JOIN _store_cat_map m ON m.legacy_id = a.category_id
WHERE a.category_type = 'system'
  AND EXISTS (SELECT 1 FROM stores s WHERE s.id = a.store_id)
ON CONFLICT DO NOTHING;

-- team ------------------------------------------------------------------------
-- The new model makes a store's creator its first Owner member; legacy kept the
-- owner only on stores.owner_id, so add that row. Legacy members carried a
-- permissions blob, not a role: anyone with team or admin rights becomes
-- manager, everyone else staff (least privilege, and staff is read-only).
INSERT INTO store_team_members (store_id, user_id, role, created_at)
SELECT id, owner_user_id, 'owner', created_at FROM stores
ON CONFLICT DO NOTHING;

INSERT INTO store_team_members (store_id, user_id, role, created_at)
SELECT m.store_id, m.user_id,
       CASE WHEN m.permissions->'team' IS NOT NULL AND m.permissions->'team' <> 'null'::jsonb THEN 'manager'
            WHEN m.permissions->'admin' IS NOT NULL AND m.permissions->'admin' <> 'null'::jsonb THEN 'manager'
            ELSE 'staff' END,
       COALESCE(m.joined_at, m.created_at, now())
FROM legacy_src.store_team_members m
WHERE lower(COALESCE(m.status, 'active')) = 'active'
  AND EXISTS (SELECT 1 FROM stores s WHERE s.id = m.store_id)
  AND EXISTS (SELECT 1 FROM users u WHERE u.id = m.user_id)
ON CONFLICT DO NOTHING;

INSERT INTO team_member_status (store_id, user_id, is_online, is_available_for_chats, last_activity_at, updated_at)
SELECT t.store_id, t.user_id, t.is_online, t.is_available_for_chats, t.last_activity_at, t.updated_at
FROM legacy_src.team_member_status t
WHERE EXISTS (SELECT 1 FROM stores s WHERE s.id = t.store_id)
  AND EXISTS (SELECT 1 FROM users u WHERE u.id = t.user_id)
ON CONFLICT DO NOTHING;

-- store_hours -----------------------------------------------------------------
-- Weekday numbering is Monday = 0 (chrono num_days_from_monday). The new table
-- holds one row per day; where legacy had several slots the earliest wins.
INSERT INTO store_hours (store_id, day_of_week, open_time, close_time)
SELECT DISTINCT ON (h.store_id, d.n) h.store_id, d.n, sl.start_time, sl.end_time
FROM legacy_src.store_hours_settings h
JOIN legacy_src.store_schedule_slots sl ON sl.store_hours_settings_id = h.id
JOIN (VALUES ('monday', 0), ('tuesday', 1), ('wednesday', 2), ('thursday', 3),
             ('friday', 4), ('saturday', 5), ('sunday', 6)) AS d(name, n) ON d.name = lower(sl.day_of_week)
WHERE h.hours_enabled AND EXISTS (SELECT 1 FROM stores s WHERE s.id = h.store_id)
ORDER BY h.store_id, d.n, sl.start_time
ON CONFLICT DO NOTHING;

-- store_call_settings ---------------------------------------------------------
-- Dropped: availability_mode, calls_muted, offline_calls_enabled, is_ai_assistant.
INSERT INTO store_call_settings (id, user_id, call_waiting_enabled, queue_enabled, max_queue_size, queue_timeout_seconds, created_at, updated_at)
SELECT c.id, c.user_id, c.call_waiting_enabled, c.queue_enabled, c.max_queue_size, c.queue_timeout_seconds, c.created_at, c.updated_at
FROM legacy_src.call_settings c
WHERE EXISTS (SELECT 1 FROM users u WHERE u.id = c.user_id)
ON CONFLICT DO NOTHING;

-- personal + catalog categories -----------------------------------------------
-- icon columns are text in legacy and a media id in the target: not carried.
INSERT INTO user_categories (id, user_id, name, description, created_at, updated_at)
SELECT DISTINCT ON (uc.user_id, uc.name)
       md5('legacy_user_category:' || uc.id)::uuid, uc.user_id, uc.name, uc.description,
       COALESCE(uc.created_at, now()), COALESCE(uc.updated_at, now())
FROM legacy_src.user_categories uc
WHERE EXISTS (SELECT 1 FROM users u WHERE u.id = uc.user_id)
ORDER BY uc.user_id, uc.name, uc.updated_at DESC NULLS LAST, uc.id DESC
ON CONFLICT DO NOTHING;

-- Legacy services pointed at a vendor's PERSONAL category. ADR 0008 forbids
-- copying those into the public catalog_categories (their names are private to
-- their creator), so nothing is created here. Each service instead takes the
-- seeded platform category whose name equals its personal category's name
-- (case-insensitive) and otherwise the seeded 'Other'. The personal category
-- itself is preserved, privately, in user_categories above.
CREATE TEMP TABLE _catalog_cat_map AS
SELECT uc.id AS legacy_id,
       COALESCE(
           (SELECT c.id FROM catalog_categories c WHERE lower(c.name) = lower(uc.name)),
           (SELECT c.id FROM catalog_categories c WHERE c.name = 'Other')
       ) AS new_id
FROM legacy_src.user_categories uc;

INSERT INTO category_favourites (category_id, user_id, created_at)
SELECT m.new_id, f.user_id, COALESCE(f.created_at, now())
FROM legacy_src.category_favourites f
JOIN _store_cat_map m ON m.legacy_id = f.category_id
WHERE EXISTS (SELECT 1 FROM users u WHERE u.id = f.user_id)
ON CONFLICT DO NOTHING;

-- products --------------------------------------------------------------------
-- The new stack has no approval workflow or stock count. A product is active
-- only if legacy had it Available AND approved; pending or out-of-stock rows
-- import inactive rather than being lost or wrongly published.
INSERT INTO products (id, store_id, name, description, price_amount, is_active, created_at, updated_at)
SELECT md5('legacy_product:' || p.id)::uuid, p.store_id, p.product_name, p.description,
       round(p.price::text::numeric, 4),
       (p.status = 'Available' AND p.approval_status = 'approved'),
       p.created_at, p.updated_at
FROM legacy_src.products p
WHERE EXISTS (SELECT 1 FROM stores s WHERE s.id = p.store_id)
ON CONFLICT (id) DO NOTHING;

-- services --------------------------------------------------------------------
-- price_amount = base price, else the range minimum. Services with neither
-- (39 unpriced hourly ones in the 2026-09-30 snapshot) are quote-on-request and
-- go to legacy_unpriced_services instead of getting an invented price.
INSERT INTO services (id, store_id, category_id, name, description, price_amount, is_active, created_at, updated_at)
SELECT md5('legacy_service:' || s.id)::uuid, s.store_id,
       cm.new_id,
       s.service_name, s.description,
       COALESCE(NULLIF(s.base_price, 0), NULLIF(s.min_price, 0)),
       (s.status = 'Available' AND s.approval_status = 'approved'),
       s.created_at, s.updated_at
FROM legacy_src.services s
JOIN _catalog_cat_map cm ON cm.legacy_id = s.category_id
WHERE EXISTS (SELECT 1 FROM stores st WHERE st.id = s.store_id)
  AND COALESCE(NULLIF(s.base_price, 0), NULLIF(s.min_price, 0)) IS NOT NULL
ON CONFLICT (id) DO NOTHING;

INSERT INTO legacy_unpriced_services (id, store_id, name, description, category_name, pricing_type, status, approval_status, created_at, updated_at)
SELECT md5('legacy_service:' || s.id)::uuid, s.store_id, s.service_name, s.description, uc.name,
       s.pricing_type, s.status, s.approval_status, s.created_at, s.updated_at
FROM legacy_src.services s
LEFT JOIN legacy_src.user_categories uc ON uc.id = s.category_id
WHERE EXISTS (SELECT 1 FROM stores st WHERE st.id = s.store_id)
  AND COALESCE(NULLIF(s.base_price, 0), NULLIF(s.min_price, 0)) IS NULL
ON CONFLICT (id) DO NOTHING;

INSERT INTO legacy_service_pricing (service_id, pricing_type, base_price, min_price, max_price)
SELECT md5('legacy_service:' || s.id)::uuid, s.pricing_type,
       round(s.base_price, 4), round(s.min_price, 4), round(s.max_price, 4)
FROM legacy_src.services s
WHERE EXISTS (SELECT 1 FROM services x WHERE x.id = md5('legacy_service:' || s.id)::uuid)
ON CONFLICT DO NOTHING;

-- media + product/service images ------------------------------------------------
-- Legacy image_id is a Cloudflare Images id and the URL shape
-- {delivery_url}/{id}/public is identical in both stacks, so the id becomes
-- media.provider_ref unchanged. content_type is unknown (legacy did not record
-- it), hence image/*. owner is the store owner.
CREATE TEMP TABLE _legacy_image AS
SELECT DISTINCT ON (image_id) image_id, owner_id FROM (
    SELECT pi.image_id, s.owner_user_id AS owner_id
    FROM legacy_src.product_images pi
    JOIN legacy_src.products p ON p.id = pi.product_id
    JOIN stores s ON s.id = p.store_id
    UNION ALL
    SELECT si.image_id, st.owner_user_id
    FROM legacy_src.service_images si
    JOIN legacy_src.services sv ON sv.id = si.service_id
    JOIN stores st ON st.id = sv.store_id
) i
ORDER BY image_id, owner_id;

INSERT INTO media (id, owner_id, kind, status, content_type, provider_ref, url)
SELECT md5('legacy_media:' || image_id)::uuid, owner_id, 'image', 'ready', 'image/*', image_id,
       :'delivery_url' || '/' || image_id || '/public'
FROM _legacy_image
ON CONFLICT DO NOTHING;

-- position must be 0..4 and unique per product; legacy display_order may not be.
-- Anything past the fifth image is dropped (reported by 99_verify.sql).
INSERT INTO product_images (product_id, media_id, url, position)
SELECT product_id, md5('legacy_media:' || image_id)::uuid, :'delivery_url' || '/' || image_id || '/public', pos - 1
FROM (
    SELECT md5('legacy_product:' || pi.product_id)::uuid AS product_id, pi.image_id,
           row_number() OVER (PARTITION BY pi.product_id ORDER BY pi.display_order, pi.id) AS pos
    FROM legacy_src.product_images pi
) r
WHERE pos <= 5
  AND EXISTS (SELECT 1 FROM products p WHERE p.id = r.product_id)
ON CONFLICT DO NOTHING;

INSERT INTO service_media (service_id, media_id, position)
SELECT service_id, md5('legacy_media:' || image_id)::uuid, pos - 1
FROM (
    SELECT md5('legacy_service:' || si.service_id)::uuid AS service_id, si.image_id,
           row_number() OVER (PARTITION BY si.service_id ORDER BY si.image_order, si.id) AS pos
    FROM legacy_src.service_images si
) r
WHERE pos <= 5
  AND EXISTS (SELECT 1 FROM services s WHERE s.id = r.service_id)
ON CONFLICT DO NOTHING;

-- groups (extras / complimentary) -----------------------------------------------
-- (store_id, name) is unique in the target; legacy allowed duplicates. The
-- lowest legacy id survives and every reference to a duplicate is re-pointed
-- at it, so no member or extras link is lost (only exact duplicates collapse).
CREATE TEMP TABLE _group_map AS
SELECT g.id AS legacy_id,
       md5('legacy_group:' || first_value(g.id) OVER (PARTITION BY g.store_id, g.name ORDER BY g.id))::uuid AS new_id
FROM legacy_src.groups g
WHERE g.store_id IS NOT NULL AND EXISTS (SELECT 1 FROM stores s WHERE s.id = g.store_id);

INSERT INTO product_groups (id, store_id, name, created_at, updated_at)
SELECT md5('legacy_group:' || g.id)::uuid, g.store_id, g.name, g.created_at, g.updated_at
FROM legacy_src.groups g
JOIN _group_map gm ON gm.legacy_id = g.id AND gm.new_id = md5('legacy_group:' || g.id)::uuid
ON CONFLICT DO NOTHING;

INSERT INTO product_group_members (group_id, product_id)
SELECT gm.new_id, md5('legacy_product:' || gp.product_id)::uuid
FROM legacy_src.group_products gp
JOIN _group_map gm ON gm.legacy_id = gp.group_id
WHERE EXISTS (SELECT 1 FROM products p WHERE p.id = md5('legacy_product:' || gp.product_id)::uuid)
ON CONFLICT DO NOTHING;

INSERT INTO product_extras_groups (product_id, group_id, created_at)
SELECT md5('legacy_product:' || e.product_id)::uuid, gm.new_id, e.created_at
FROM legacy_src.product_extras_groups e
JOIN _group_map gm ON gm.legacy_id = e.group_id
WHERE EXISTS (SELECT 1 FROM products p WHERE p.id = md5('legacy_product:' || e.product_id)::uuid)
ON CONFLICT DO NOTHING;

INSERT INTO product_complimentary_groups (product_id, group_id, min_selections, max_selections, created_at)
SELECT md5('legacy_product:' || c.product_id)::uuid, gm.new_id, c.min_selections, c.max_selections, c.created_at
FROM legacy_src.product_complimentary_groups c
JOIN _group_map gm ON gm.legacy_id = c.group_id
WHERE EXISTS (SELECT 1 FROM products p WHERE p.id = md5('legacy_product:' || c.product_id)::uuid)
ON CONFLICT DO NOTHING;

INSERT INTO service_extras_groups (service_id, group_id, created_at)
SELECT md5('legacy_service:' || e.service_id)::uuid, gm.new_id, e.created_at
FROM legacy_src.service_extras_groups e
JOIN _group_map gm ON gm.legacy_id = e.group_id
WHERE EXISTS (SELECT 1 FROM services s WHERE s.id = md5('legacy_service:' || e.service_id)::uuid)
ON CONFLICT DO NOTHING;

INSERT INTO service_complimentary_groups (service_id, group_id, min_selections, max_selections, created_at)
SELECT md5('legacy_service:' || c.service_id)::uuid, gm.new_id, c.min_selections, c.max_selections, c.created_at
FROM legacy_src.service_complimentary_groups c
JOIN _group_map gm ON gm.legacy_id = c.group_id
WHERE EXISTS (SELECT 1 FROM services s WHERE s.id = md5('legacy_service:' || c.service_id)::uuid)
ON CONFLICT DO NOTHING;

INSERT INTO product_likes (product_id, user_id, created_at)
SELECT md5('legacy_product:' || l.product_id)::uuid, l.user_id, COALESCE(l.created_at, now())
FROM legacy_src.user_product_likes l
WHERE EXISTS (SELECT 1 FROM products p WHERE p.id = md5('legacy_product:' || l.product_id)::uuid)
  AND EXISTS (SELECT 1 FROM users u WHERE u.id = l.user_id)
ON CONFLICT DO NOTHING;

-- keywords ---------------------------------------------------------------------
-- Legacy keeps a picture URL in image_url beside icon (an image id or an emoji).
-- Both are carried: icon as is, image_url as text so the picture can be shown.
-- A keyword whose category did not import keeps a NULL store_category_id (the
-- FK is ON DELETE SET NULL, so NULL is allowed).
INSERT INTO keywords (id, name, description, icon, image_url, is_active, created_at, updated_at, store_category_id)
SELECT k.id, k.name, k.description, k.icon,
       CASE WHEN k.image_url ~ '^https?://' THEN k.image_url END,
       k.is_active, k.created_at, k.updated_at,
       (SELECT m.new_id FROM _store_cat_map m WHERE m.legacy_id = k.store_category_id)
FROM legacy_src.keywords k
ON CONFLICT DO NOTHING;

-- Keywords imported before pictures were carried get theirs now. Never
-- overwrites one that is already set.
UPDATE keywords k SET image_url = lk.image_url
FROM legacy_src.keywords lk
WHERE lk.id = k.id AND lk.image_url ~ '^https?://' AND k.image_url IS NULL;

-- relevance_score is CHECKed to [0, 1]; legacy did not enforce it, so clamp.
INSERT INTO keyword_product_assignments (keyword_id, product_id, relevance_score, created_at)
SELECT kp.keyword_id, md5('legacy_product:' || kp.product_id)::uuid,
       greatest(0, least(1, kp.relevance_score)), kp.created_at
FROM legacy_src.keyword_products kp
WHERE EXISTS (SELECT 1 FROM keywords k WHERE k.id = kp.keyword_id)
  AND EXISTS (SELECT 1 FROM products p WHERE p.id = md5('legacy_product:' || kp.product_id)::uuid)
ON CONFLICT DO NOTHING;

INSERT INTO keyword_store_assignments (keyword_id, store_id, relevance_score, created_at)
SELECT ks.keyword_id, ks.store_id, greatest(0, least(1, ks.relevance_score)), ks.created_at
FROM legacy_src.keyword_stores ks
WHERE EXISTS (SELECT 1 FROM keywords k WHERE k.id = ks.keyword_id)
  AND EXISTS (SELECT 1 FROM stores s WHERE s.id = ks.store_id)
ON CONFLICT DO NOTHING;

INSERT INTO keyword_favourites (keyword_id, user_id, created_at)
SELECT f.keyword_id, f.user_id, f.created_at
FROM legacy_src.keyword_favourites f
WHERE EXISTS (SELECT 1 FROM keywords k WHERE k.id = f.keyword_id)
  AND EXISTS (SELECT 1 FROM users u WHERE u.id = f.user_id)
ON CONFLICT DO NOTHING;

INSERT INTO keyword_analytics (keyword_id, recorded_on, view_count, click_count, search_count, conversion_count)
SELECT a.keyword_id, a.date, sum(a.view_count), sum(a.click_count), sum(a.search_count), sum(a.conversion_count)
FROM legacy_src.keyword_analytics a
WHERE EXISTS (SELECT 1 FROM keywords k WHERE k.id = a.keyword_id)
GROUP BY a.keyword_id, a.date
ON CONFLICT DO NOTHING;

-- suggested_vendors is free-form jsonb in legacy; the target wants store ids.
-- Only uuid-looking strings inside a JSON array are kept.
INSERT INTO keyword_suggestions (id, user_id, name, description, store_category_id, suggested_store_ids, status, created_at, updated_at)
SELECT s.id, s.user_id, s.name, s.description,
       m.new_id,
       COALESCE((SELECT array_agg(e.v::uuid)
                 FROM jsonb_array_elements_text(CASE WHEN jsonb_typeof(s.suggested_vendors) = 'array' THEN s.suggested_vendors ELSE '[]'::jsonb END) e(v)
                 WHERE e.v ~* '^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$'), '{}'),
       lower(s.status), s.created_at, COALESCE(s.reviewed_at, s.created_at)
FROM legacy_src.keyword_suggestions s
JOIN _store_cat_map m ON m.legacy_id = s.category_id
WHERE EXISTS (SELECT 1 FROM users u WHERE u.id = s.user_id)
ON CONFLICT DO NOTHING;

-- legacy orders (holding) --------------------------------------------------------
INSERT INTO legacy_orders (
    id, checkout_id, user_id, store_id, store_name, store_image, delivery_address, additional_notes,
    currency, total_amount, total_amount_raw, status, paystack_reference, escrow_release_type,
    escrow_release_date, paid_at, created_at, updated_at
)
SELECT o.id, o.checkout_id, o.user_id, o.store_id, o.store_name, o.store_image, o.delivery_address, o.additional_notes,
       o.currency, round(o.total_amount::text::numeric, 4), o.total_amount::text, o.status, o.paystack_reference,
       o.escrow_release_type, o.escrow_release_date, o.paid_at, o.created_at, o.updated_at
FROM legacy_src.orders o
WHERE EXISTS (SELECT 1 FROM users u WHERE u.id = o.user_id)
ON CONFLICT (id) DO NOTHING;

INSERT INTO legacy_order_items (
    id, order_id, legacy_product_id, legacy_service_id, product_name, price, price_raw,
    quantity, line_total, line_total_raw, metadata, created_at
)
SELECT i.id, i.order_id, i.product_id, i.service_id, i.product_name,
       round(i.price::text::numeric, 4), i.price::text, i.quantity,
       round(i.line_total::text::numeric, 4), i.line_total::text, i.metadata, i.created_at
FROM legacy_src.order_items i
WHERE EXISTS (SELECT 1 FROM legacy_orders o WHERE o.id = i.order_id)
ON CONFLICT (id) DO NOTHING;

INSERT INTO legacy_order_status_history (id, order_id, status, created_at)
SELECT h.id, h.order_id, h.status, h.created_at
FROM legacy_src.order_status_history h
WHERE EXISTS (SELECT 1 FROM legacy_orders o WHERE o.id = h.order_id)
ON CONFLICT (id) DO NOTHING;
