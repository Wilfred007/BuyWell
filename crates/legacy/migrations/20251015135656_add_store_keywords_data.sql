-- Insert store-specific keywords
INSERT INTO keywords (keyword_text) VALUES
    ('fast_response'),
    ('new_vendor'),
    ('open'),
    ('closed'),
    ('top_rated'),
    ('verified'),
    ('premium'),
    ('free_delivery'),
    ('express_delivery'),
    ('bulk_orders'),
    ('wholesale'),
    ('retail'),
    ('trending'),
    ('featured'),
    ('discount_available'),
    ('high_conversion'),
    ('popular'),
    ('loyal_customers')
ON CONFLICT (keyword_text) DO NOTHING;