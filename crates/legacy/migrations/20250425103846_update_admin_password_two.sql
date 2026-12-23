-- Add migration script here

UPDATE admins 
SET password_hash = '$argon2id$v=19$m=163,t=20,p=10$cUFma1pWRkwyU01tdWtNYQ$7covXLIjASVHGbUkmLczKJDULUg'
WHERE email = 'iteoluwakisibello@gmail.com';
