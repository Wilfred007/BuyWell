-- Post-import report. Read-only. Each line: source rows vs copied rows. A gap is
-- not automatically a bug (dedup, orphans skipped) but every gap must be
-- explainable before this runs against the live database.
\pset tuples_only on
\pset format unaligned

SELECT format('%-28s src=%-7s dst=%-7s %s', t, s, d, CASE WHEN s = d THEN 'ok' ELSE 'GAP ' || (s - d) END)
FROM (
    SELECT 'users' AS t, (SELECT count(*) FROM legacy_src.users) AS s, (SELECT count(*) FROM users) AS d
    UNION ALL SELECT 'device_tokens (fcm/apns)', (SELECT count(*) FROM legacy_src.user_devices WHERE COALESCE(fcm_token, apns_token) IS NOT NULL), (SELECT count(*) FROM device_tokens)
    UNION ALL SELECT 'voip_device_tokens', (SELECT count(DISTINCT (user_id, device_identifier)) FROM legacy_src.user_devices WHERE voip_token IS NOT NULL), (SELECT count(*) FROM voip_device_tokens)
    UNION ALL SELECT 'addresses', (SELECT count(*) FROM legacy_src.preferred_addresses), (SELECT count(*) FROM addresses)
    UNION ALL SELECT 'contact_discovery_profiles', (SELECT count(DISTINCT user_id) FROM legacy_src.user_phone_hashes), (SELECT count(*) FROM contact_discovery_profiles)
    UNION ALL SELECT 'kyc_verifications', (SELECT count(*) FROM legacy_src.kyc_verifications), (SELECT count(*) FROM kyc_verifications)
    UNION ALL SELECT 'legacy_wallets', (SELECT count(*) FROM legacy_src.wallets), (SELECT count(*) FROM legacy_wallets)
    UNION ALL SELECT 'legacy_wallet_transactions', (SELECT count(*) FROM legacy_src.wallet_transactions), (SELECT count(*) FROM legacy_wallet_transactions)
    UNION ALL SELECT 'legacy_user_loyalty_points', (SELECT count(*) FROM legacy_src.users WHERE loyalty_points <> 0), (SELECT count(*) FROM legacy_user_loyalty_points)

    UNION ALL SELECT 'store_categories', (SELECT count(*) FROM legacy_src.store_category_mappings), (SELECT count(*) FROM store_categories)
    UNION ALL SELECT 'stores', (SELECT count(*) FROM legacy_src.stores), (SELECT count(*) FROM stores)
    UNION ALL SELECT 'store_categories with icon', (SELECT count(*) FROM legacy_src.store_category_mappings WHERE icon ~ '^https?://'), (SELECT count(*) FROM store_categories WHERE icon_url IS NOT NULL OR icon_media_id IS NOT NULL)
    UNION ALL SELECT 'store_category_assignments', (SELECT count(*) FROM legacy_src.store_category_assignments WHERE category_type = 'system'), (SELECT count(*) FROM store_category_assignments)
    UNION ALL SELECT 'store_team_members (-owners)', (SELECT count(*) FROM legacy_src.store_team_members), (SELECT count(*) FROM store_team_members WHERE role <> 'owner')
    UNION ALL SELECT 'team_member_status', (SELECT count(*) FROM legacy_src.team_member_status), (SELECT count(*) FROM team_member_status)
    UNION ALL SELECT 'store_hours', (SELECT count(DISTINCT (h.store_id, lower(sl.day_of_week))) FROM legacy_src.store_hours_settings h JOIN legacy_src.store_schedule_slots sl ON sl.store_hours_settings_id = h.id WHERE h.hours_enabled), (SELECT count(*) FROM store_hours)
    UNION ALL SELECT 'store_call_settings', (SELECT count(*) FROM legacy_src.call_settings), (SELECT count(*) FROM store_call_settings)
    UNION ALL SELECT 'user_categories', (SELECT count(*) FROM legacy_src.user_categories), (SELECT count(*) FROM user_categories)
    UNION ALL SELECT 'category_favourites', (SELECT count(*) FROM legacy_src.category_favourites), (SELECT count(*) FROM category_favourites)
    UNION ALL SELECT 'products', (SELECT count(*) FROM legacy_src.products), (SELECT count(*) FROM products)
    UNION ALL SELECT 'services + legacy_unpriced_services', (SELECT count(*) FROM legacy_src.services), (SELECT count(*) FROM services) + (SELECT count(*) FROM legacy_unpriced_services)
    UNION ALL SELECT 'legacy_service_pricing (= services)', (SELECT count(*) FROM services), (SELECT count(*) FROM legacy_service_pricing)
    UNION ALL SELECT 'product_images', (SELECT count(*) FROM legacy_src.product_images), (SELECT count(*) FROM product_images)
    UNION ALL SELECT 'service_media (priced svcs only)', (SELECT count(*) FROM legacy_src.service_images si WHERE EXISTS (SELECT 1 FROM services s WHERE s.id = md5('legacy_service:' || si.service_id)::uuid)), (SELECT count(*) FROM service_media)
    UNION ALL SELECT 'media (distinct image ids)', (SELECT count(DISTINCT image_id) FROM (SELECT image_id FROM legacy_src.product_images UNION ALL SELECT image_id FROM legacy_src.service_images) x), (SELECT count(*) FROM media)
    UNION ALL SELECT 'product_groups (dedup by name)', (SELECT count(DISTINCT (store_id, name)) FROM legacy_src.groups WHERE store_id IS NOT NULL), (SELECT count(*) FROM product_groups)
    UNION ALL SELECT 'product_group_members', (SELECT count(*) FROM legacy_src.group_products), (SELECT count(*) FROM product_group_members)
    UNION ALL SELECT 'product_extras_groups (dedup by name)', (SELECT count(DISTINCT (e.product_id, g.store_id, g.name)) FROM legacy_src.product_extras_groups e JOIN legacy_src.groups g ON g.id = e.group_id WHERE g.store_id IS NOT NULL), (SELECT count(*) FROM product_extras_groups)
    UNION ALL SELECT 'product_compl_groups (dedup by name)', (SELECT count(DISTINCT (e.product_id, g.store_id, g.name)) FROM legacy_src.product_complimentary_groups e JOIN legacy_src.groups g ON g.id = e.group_id WHERE g.store_id IS NOT NULL), (SELECT count(*) FROM product_complimentary_groups)
    UNION ALL SELECT 'service_extras_groups', (SELECT count(*) FROM legacy_src.service_extras_groups), (SELECT count(*) FROM service_extras_groups)
    UNION ALL SELECT 'product_likes', (SELECT count(*) FROM legacy_src.user_product_likes), (SELECT count(*) FROM product_likes)
    UNION ALL SELECT 'keywords', (SELECT count(*) FROM legacy_src.keywords), (SELECT count(*) FROM keywords)
    UNION ALL SELECT 'keywords with picture', (SELECT count(*) FROM legacy_src.keywords WHERE image_url ~ '^https?://'), (SELECT count(*) FROM keywords WHERE image_url IS NOT NULL)
    UNION ALL SELECT 'keyword_product_assignments', (SELECT count(*) FROM legacy_src.keyword_products), (SELECT count(*) FROM keyword_product_assignments)
    UNION ALL SELECT 'keyword_store_assignments', (SELECT count(*) FROM legacy_src.keyword_stores), (SELECT count(*) FROM keyword_store_assignments)
    UNION ALL SELECT 'keyword_favourites', (SELECT count(*) FROM legacy_src.keyword_favourites), (SELECT count(*) FROM keyword_favourites)
    UNION ALL SELECT 'keyword_analytics', (SELECT count(*) FROM legacy_src.keyword_analytics), (SELECT count(*) FROM keyword_analytics)
    UNION ALL SELECT 'keyword_suggestions', (SELECT count(*) FROM legacy_src.keyword_suggestions), (SELECT count(*) FROM keyword_suggestions)
    UNION ALL SELECT 'legacy_orders', (SELECT count(*) FROM legacy_src.orders), (SELECT count(*) FROM legacy_orders)
    UNION ALL SELECT 'legacy_order_items', (SELECT count(*) FROM legacy_src.order_items), (SELECT count(*) FROM legacy_order_items)
    UNION ALL SELECT 'legacy_order_status_history', (SELECT count(*) FROM legacy_src.order_status_history), (SELECT count(*) FROM legacy_order_status_history)
    UNION ALL SELECT 'chat_requests', (SELECT count(*) FROM legacy_src.keyword_category_chat_requests), (SELECT count(*) FROM chat_requests)
    UNION ALL SELECT 'chat_request_targets', (SELECT count(*) FROM legacy_src.keyword_category_chat_request_targets), (SELECT count(*) FROM chat_request_targets)
    UNION ALL SELECT 'chat_request_messages (>= src)', (SELECT count(*) FROM legacy_src.keyword_category_chat_request_messages), (SELECT count(*) FROM chat_request_messages)
    UNION ALL SELECT 'conversations (importable)',
        (SELECT count(*) FROM legacy_src.conversations c
          WHERE CASE WHEN c.conversation_type = 'group'
                     THEN EXISTS (SELECT 1 FROM legacy_src.conversation_participants p
                                  JOIN users u ON u.id = p.user_id
                                  WHERE p.conversation_id = c.id AND p.left_at IS NULL)
                     ELSE EXISTS (SELECT 1 FROM users u WHERE u.id = c.participant1_id)
                          AND c.participant2_id IS NOT NULL
                          AND EXISTS (SELECT 1 FROM users u WHERE u.id = c.participant2_id)
                END),
        (SELECT count(*) FROM conversations n WHERE EXISTS (SELECT 1 FROM legacy_src.conversations c WHERE c.id = n.id))
    UNION ALL SELECT 'imported conversations with no members', 0,
        (SELECT count(*) FROM conversations n
          WHERE EXISTS (SELECT 1 FROM legacy_src.conversations c WHERE c.id = n.id)
            AND NOT EXISTS (SELECT 1 FROM conversation_participants cp WHERE cp.conversation_id = n.id))
    UNION ALL SELECT 'legacy_chat_conversations', (SELECT count(*) FROM legacy_src.conversations), (SELECT count(*) FROM legacy_chat_conversations)
    UNION ALL SELECT 'legacy_chat_participants', (SELECT count(*) FROM legacy_src.conversation_participants), (SELECT count(*) FROM legacy_chat_participants)
    UNION ALL SELECT 'legacy_chat_messages', (SELECT count(*) FROM legacy_src.messages), (SELECT count(*) FROM legacy_chat_messages)
    UNION ALL SELECT 'legacy_chat_encryption_keys', (SELECT count(*) FROM legacy_src.conversation_encryption_keys), (SELECT count(*) FROM legacy_chat_encryption_keys)
    UNION ALL SELECT 'legacy_chat_message_reads', (SELECT count(*) FROM legacy_src.message_reads), (SELECT count(*) FROM legacy_chat_message_reads)
    UNION ALL SELECT 'legacy_chat_assignments', (SELECT count(*) FROM legacy_src.chat_assignments), (SELECT count(*) FROM legacy_chat_assignments)
    UNION ALL SELECT 'legacy_chat_assignment_history', (SELECT count(*) FROM legacy_src.chat_assignment_history), (SELECT count(*) FROM legacy_chat_assignment_history)
    UNION ALL SELECT 'admins (legacy + seeded)', (SELECT count(*) FROM legacy_src.admins) + (SELECT count(*) FROM admins a WHERE NOT EXISTS (SELECT 1 FROM legacy_src.admins l WHERE l.id = a.id)), (SELECT count(*) FROM admins)
    UNION ALL SELECT 'legacy_notifications', (SELECT count(*) FROM legacy_src.notifications), (SELECT count(*) FROM legacy_notifications)
) r;

-- Money: sums must agree to 4dp per table, or the rounding rule needs a look.
SELECT format('wallet balance   legacy(float)=%s copied(numeric)=%s',
    (SELECT round(sum(balance)::numeric, 4) FROM legacy_src.wallets),
    (SELECT sum(balance) FROM legacy_wallets));

-- Every legacy wallet balance, for the owner sign-off.
SELECT format('  %s  %s  raw=%s', user_id, balance, balance_raw) FROM legacy_wallets ORDER BY balance DESC;

-- Distinct legacy values the mappings collapse; eyeball for surprises.
SELECT 'user status/role: ' || string_agg(DISTINCT status || '/' || role::text, ', ') FROM legacy_src.users;
SELECT 'kyc status: ' || coalesce(string_agg(DISTINCT status::text, ', '), '-') FROM legacy_src.kyc_verifications;

SELECT 'orders total legacy(float)=' || (SELECT round(sum(total_amount)::numeric, 4) FROM legacy_src.orders)
    || ' copied=' || (SELECT sum(total_amount) FROM legacy_orders);
SELECT 'product active/inactive: ' || count(*) FILTER (WHERE is_active) || '/' || count(*) FILTER (WHERE NOT is_active) FROM products;
SELECT 'service price rule: ' || count(*) FILTER (WHERE price_amount = COALESCE(NULLIF(l.base_price, 0), NULLIF(l.min_price, 0))) || '/' || count(*) FROM services s JOIN legacy_service_pricing l ON l.service_id = s.id;

-- Ciphertext must survive byte for byte; compare a digest of the source and the copy.
SELECT 'messages ciphertext digest ' || CASE WHEN
    (SELECT md5(string_agg(coalesce(encrypted_message, '') || '|' || nonce, ',' ORDER BY id)) FROM legacy_src.messages) =
    (SELECT md5(string_agg(coalesce(encrypted_message, '') || '|' || nonce, ',' ORDER BY id)) FROM legacy_chat_messages)
    THEN 'ok' ELSE 'MISMATCH' END;
SELECT 'encryption keys digest ' || CASE WHEN
    (SELECT md5(string_agg(key_encrypted_for_user1 || '|' || key_encrypted_for_user2, ',' ORDER BY id)) FROM legacy_src.conversation_encryption_keys) =
    (SELECT md5(string_agg(key_encrypted_for_user1 || '|' || key_encrypted_for_user2, ',' ORDER BY id)) FROM legacy_chat_encryption_keys)
    THEN 'ok' ELSE 'MISMATCH' END;

SELECT 'admin roles: ' || string_agg(DISTINCT role || '/' || status, ', ') FROM admins;
