-- Create store_categories table if it doesn't exist
CREATE TABLE IF NOT EXISTS store_categories (
    id SERIAL PRIMARY KEY,
    name VARCHAR(255) NOT NULL UNIQUE,
    description TEXT,
    icon VARCHAR(255),
    is_active BOOLEAN NOT NULL DEFAULT true,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

-- Create product_categories table if it doesn't exist
CREATE TABLE IF NOT EXISTS product_categories (
    id SERIAL PRIMARY KEY,
    name VARCHAR(255) NOT NULL,
    store_id UUID NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

-- Update products foreign key only if the table exists
DO $$
BEGIN
    IF EXISTS (SELECT FROM information_schema.tables WHERE table_name = 'products') THEN
        ALTER TABLE products
        DROP CONSTRAINT IF EXISTS products_category_id_fkey;
        
        IF EXISTS (SELECT FROM information_schema.tables WHERE table_name = 'store_categories') THEN
            ALTER TABLE products
            ADD CONSTRAINT products_category_id_fkey
            FOREIGN KEY (category_id) REFERENCES store_categories(id) ON DELETE RESTRICT;
        END IF;
    END IF;
END $$;

-- Update store_category_mappings foreign key only if the table exists
DO $$
BEGIN
    IF EXISTS (SELECT FROM information_schema.tables WHERE table_name = 'store_category_mappings') THEN
        ALTER TABLE store_category_mappings
        DROP CONSTRAINT IF EXISTS store_category_mappings_category_id_fkey;
        
        IF EXISTS (SELECT FROM information_schema.tables WHERE table_name = 'product_categories') THEN
            ALTER TABLE store_category_mappings
            ADD CONSTRAINT store_category_mappings_category_id_fkey
            FOREIGN KEY (category_id) REFERENCES product_categories(id) ON DELETE CASCADE;
        END IF;
    END IF;
END $$;