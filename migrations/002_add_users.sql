-- Migration: 002_add_users.sql
-- Adds user accounts and scopes all data to individual users.

CREATE TABLE IF NOT EXISTS users (
    id            UUID PRIMARY KEY DEFAULT uuid_generate_v4(),
    email         TEXT NOT NULL,
    password_hash TEXT NOT NULL,
    display_name  TEXT,
    created_at    TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at    TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE UNIQUE INDEX IF NOT EXISTS users_email_idx ON users (LOWER(email));

DO $$ BEGIN
    IF NOT EXISTS (
        SELECT 1 FROM pg_trigger WHERE tgname = 'users_updated_at'
    ) THEN
        CREATE TRIGGER users_updated_at BEFORE UPDATE ON users
            FOR EACH ROW EXECUTE FUNCTION touch_updated_at();
    END IF;
END $$;

-- Add user_id to notebooks (nullable first so existing rows don't violate NOT NULL)
ALTER TABLE notebooks ADD COLUMN IF NOT EXISTS user_id UUID REFERENCES users(id) ON DELETE CASCADE;
ALTER TABLE tags      ADD COLUMN IF NOT EXISTS user_id UUID REFERENCES users(id) ON DELETE CASCADE;

-- Assign all pre-existing data to a system placeholder user so we can enforce NOT NULL.
-- This data will be invisible to normal users (no one logs in as the system user).
INSERT INTO users (id, email, password_hash, display_name)
VALUES ('00000000-0000-0000-0000-000000000000', 'system@localhost', '', 'System')
ON CONFLICT DO NOTHING;

UPDATE notebooks SET user_id = '00000000-0000-0000-0000-000000000000' WHERE user_id IS NULL;
UPDATE tags      SET user_id = '00000000-0000-0000-0000-000000000000' WHERE user_id IS NULL;

ALTER TABLE notebooks ALTER COLUMN user_id SET NOT NULL;
ALTER TABLE tags      ALTER COLUMN user_id SET NOT NULL;

-- Replace single-column unique indexes with user-scoped ones.
DROP INDEX IF EXISTS notebooks_name_idx;
CREATE UNIQUE INDEX IF NOT EXISTS notebooks_user_name_idx ON notebooks (user_id, name);

DROP INDEX IF EXISTS tags_name_idx;
CREATE UNIQUE INDEX IF NOT EXISTS tags_user_name_idx ON tags (user_id, LOWER(name));

-- Index for fast per-user lookups
CREATE INDEX IF NOT EXISTS notebooks_user_idx ON notebooks (user_id);
CREATE INDEX IF NOT EXISTS tags_user_idx      ON tags      (user_id);
