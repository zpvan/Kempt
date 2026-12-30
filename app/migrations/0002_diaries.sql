CREATE TABLE diary_entries (
    user_id TEXT NOT NULL REFERENCES app_users(id) ON DELETE CASCADE,
    date TEXT NOT NULL,
    content TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    PRIMARY KEY (user_id, date)
);
CREATE INDEX diary_entries_user_idx ON diary_entries(user_id);
