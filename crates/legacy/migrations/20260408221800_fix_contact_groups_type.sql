-- Fix mismatched type for group_type column in contact_groups table
-- Converts VARCHAR(50) to the custom group_type enum

-- 1. Drop the old default
ALTER TABLE contact_groups ALTER COLUMN group_type DROP DEFAULT;

-- 2. Convert the column type
ALTER TABLE contact_groups 
ALTER COLUMN group_type TYPE group_type 
USING group_type::group_type;

-- 3. Set the new default using the enum type
ALTER TABLE contact_groups ALTER COLUMN group_type SET DEFAULT 'personal'::group_type;
