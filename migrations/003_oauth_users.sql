-- Migration: 003_oauth_users.sql
-- Switches authentication to Google OAuth.
-- Keeps email and display_name; makes password_hash nullable (OAuth users have none).

ALTER TABLE users ALTER COLUMN password_hash DROP NOT NULL;

-- Clear the dummy empty-string hashes left by the system placeholder user.
UPDATE users SET password_hash = NULL WHERE password_hash = '';

-- Add OAuth identity columns.
ALTER TABLE users ADD COLUMN IF NOT EXISTS google_id  TEXT UNIQUE;
ALTER TABLE users ADD COLUMN IF NOT EXISTS avatar_url TEXT;
