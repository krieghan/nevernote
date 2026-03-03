-- Migration: 001_initial_schema.sql
-- Creates the core tables for notebooks, notes, and tags

CREATE EXTENSION IF NOT EXISTS "uuid-ossp";

-- Notebooks: containers for notes (like Evernote notebooks/stacks)
CREATE TABLE notebooks (
    id          UUID PRIMARY KEY DEFAULT uuid_generate_v4(),
    name        TEXT NOT NULL,
    description TEXT,
    stack       TEXT,                          -- optional grouping (like Evernote "stacks")
    created_at  TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE UNIQUE INDEX notebooks_name_idx ON notebooks (name);

-- Notes: the core content
CREATE TABLE notes (
    id          UUID PRIMARY KEY DEFAULT uuid_generate_v4(),
    notebook_id UUID NOT NULL REFERENCES notebooks(id) ON DELETE CASCADE,
    title       TEXT NOT NULL,
    content     TEXT NOT NULL DEFAULT '',
    is_pinned   BOOLEAN NOT NULL DEFAULT FALSE,
    created_at  TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at  TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX notes_notebook_idx ON notes (notebook_id);
CREATE INDEX notes_created_idx  ON notes (created_at DESC);

-- Tags: free-form labels attached to notes
CREATE TABLE tags (
    id         UUID PRIMARY KEY DEFAULT uuid_generate_v4(),
    name       TEXT NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE UNIQUE INDEX tags_name_idx ON tags (LOWER(name));

-- Note <-> Tag many-to-many join
CREATE TABLE note_tags (
    note_id UUID NOT NULL REFERENCES notes(id) ON DELETE CASCADE,
    tag_id  UUID NOT NULL REFERENCES tags(id)  ON DELETE CASCADE,
    PRIMARY KEY (note_id, tag_id)
);

CREATE INDEX note_tags_tag_idx ON note_tags (tag_id);

-- Full-text search index on title + content
ALTER TABLE notes ADD COLUMN search_vector tsvector
    GENERATED ALWAYS AS (
        setweight(to_tsvector('english', coalesce(title, '')), 'A') ||
        setweight(to_tsvector('english', coalesce(content, '')), 'B')
    ) STORED;

CREATE INDEX notes_search_idx ON notes USING GIN (search_vector);

-- Auto-update updated_at via trigger
CREATE OR REPLACE FUNCTION touch_updated_at()
RETURNS TRIGGER LANGUAGE plpgsql AS $$
BEGIN
    NEW.updated_at = NOW();
    RETURN NEW;
END;
$$;

CREATE TRIGGER notes_updated_at     BEFORE UPDATE ON notes     FOR EACH ROW EXECUTE FUNCTION touch_updated_at();
CREATE TRIGGER notebooks_updated_at BEFORE UPDATE ON notebooks FOR EACH ROW EXECUTE FUNCTION touch_updated_at();
