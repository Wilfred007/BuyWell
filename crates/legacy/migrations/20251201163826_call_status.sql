-- Add migration script here
ALTER TABLE calls 
ALTER COLUMN status TYPE VARCHAR(30);