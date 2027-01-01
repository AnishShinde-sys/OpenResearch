CREATE TABLE chat_research_progress (
    session_id TEXT PRIMARY KEY NOT NULL REFERENCES chat_sessions(id) ON DELETE CASCADE,
    progress_json TEXT NOT NULL
);
