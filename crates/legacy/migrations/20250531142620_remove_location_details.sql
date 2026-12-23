-- Add migration script here
ALTER TABLE stores
DROP COLUMN location,
DROP COLUMN address,
DROP COLUMN latitude,
DROP COLUMN longitude;