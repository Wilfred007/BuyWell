-- Add quantity field to products table
ALTER TABLE products 
ADD COLUMN IF NOT EXISTS quantity INTEGER NOT NULL DEFAULT 1 CHECK (quantity >= 0);

-- Update existing products: if status is 'Available', set quantity to 1, else 0
UPDATE products 
SET quantity = CASE 
    WHEN status = 'Available' THEN 1 
    ELSE 0 
END
WHERE quantity IS NULL OR quantity < 0;

-- Create index for faster quantity-based queries
CREATE INDEX IF NOT EXISTS idx_products_quantity ON products(quantity) WHERE quantity > 0;

