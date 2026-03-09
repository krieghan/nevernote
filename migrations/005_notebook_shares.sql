CREATE TABLE notebook_shares (
  notebook_id         UUID REFERENCES notebooks(id) ON DELETE CASCADE,
  shared_with_user_id UUID REFERENCES users(id) ON DELETE CASCADE,
  permission          TEXT NOT NULL CHECK (permission IN ('read', 'edit')),
  created_at          TIMESTAMPTZ NOT NULL DEFAULT NOW(),
  PRIMARY KEY (notebook_id, shared_with_user_id)
);

CREATE INDEX notebook_shares_shared_with_idx ON notebook_shares(shared_with_user_id);
