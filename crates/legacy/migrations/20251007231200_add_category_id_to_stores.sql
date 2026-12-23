-- Add category_id column to stores table (only if it doesn't exist)
DO $$ 
BEGIN 
    IF NOT EXISTS (SELECT 1 FROM information_schema.columns 
                   WHERE table_name = 'stores' AND column_name = 'category_id') THEN
        ALTER TABLE stores ADD category_id INTEGER;
    END IF;
END $$;

-- Add foreign key constraint (only if it doesn't exist)
DO $$ 
BEGIN 
    IF NOT EXISTS (SELECT 1 FROM information_schema.table_constraints 
                   WHERE constraint_name = 'fk_stores_category_id') THEN
        ALTER TABLE stores ADD CONSTRAINT fk_stores_category_id 
            FOREIGN KEY (category_id) REFERENCES store_category_mappings(id) ON DELETE SET NULL;
    END IF;
END $$;

-- Add index for better performance (only if it doesn't exist)
DO $$ 
BEGIN 
    IF NOT EXISTS (SELECT 1 FROM pg_indexes 
                   WHERE indexname = 'idx_stores_category_id') THEN
        CREATE INDEX IF NOT EXISTS idx_stores_category_id ON stores(category_id);
    END IF;
END $$;