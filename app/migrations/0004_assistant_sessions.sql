CREATE TABLE assistant_sessions (
    id TEXT PRIMARY KEY,
    workspace_id TEXT NOT NULL,
    title TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL
);
CREATE INDEX assistant_sessions_workspace_idx ON assistant_sessions(workspace_id, updated_at DESC);

ALTER TABLE assistant_messages ADD COLUMN session_id TEXT REFERENCES assistant_sessions(id);
CREATE INDEX assistant_messages_session_idx ON assistant_messages(session_id, created_at);

INSERT INTO assistant_sessions (id, workspace_id, title, created_at, updated_at)
SELECT 'legacy-session-' || workspace_id, workspace_id, '历史会话', MIN(created_at), MAX(created_at)
FROM assistant_messages
GROUP BY workspace_id;

UPDATE assistant_messages
SET session_id = 'legacy-session-' || workspace_id
WHERE session_id IS NULL;
