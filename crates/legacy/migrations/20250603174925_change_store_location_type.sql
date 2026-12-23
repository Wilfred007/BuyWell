-- Convert location from VARCHAR to JSONB, wrapping existing values in quotes to make them valid JSON strings
ALTER TABLE stores ALTER COLUMN location TYPE JSONB USING 
  CASE 
    WHEN location IS NULL THEN NULL
    WHEN location = '' THEN NULL
    ELSE to_jsonb(location)
  END;