-- Add new admin
INSERT INTO admins (email, password_hash, phone_number, created_at, updated_at)
SELECT 'ekeneifunanya@gmail.com', '$argon2id$v=19$m=163,t=20,p=10$cUFma1pWRkwyU01tdWtNYQ$7covXLIjASVHGbUkmLczKJDULUg', '+2348123456789', NOW(), NOW()
WHERE NOT EXISTS (SELECT 1 FROM admins WHERE email = 'ekeneifunanya@gmail.com');