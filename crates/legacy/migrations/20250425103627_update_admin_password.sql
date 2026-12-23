-- Add migration script here
-- Update admin password
UPDATE admins 
SET password_hash = '$argon2id$v=19$m=163,t=20,p=10$cUFma1pWRkwyU01tdWtNYQ$iIHvWCVUKXq4QGbEp55dMPtQK9/idN/i8lYgZJsTpvZ0+n/F+j4smIUeDRF9nBVB3gG8lqfQLEKCjZTkx4q7sKIfPMLp267dKG5U233b4C6rb6KF6H4nqD76w9McgeqZrYbcfQ'
WHERE email = 'iteoluwakisibello@gmail.com';