-- Update product price to use DOUBLE PRECISION instead of DECIMAL
ALTER TABLE products ALTER COLUMN price TYPE DOUBLE PRECISION;