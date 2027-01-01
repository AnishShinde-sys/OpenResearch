CREATE TABLE tinker_labs (
    project_id TEXT PRIMARY KEY NOT NULL REFERENCES local_projects(id) ON DELETE CASCADE,
    session_id TEXT REFERENCES chat_sessions(id) ON DELETE SET NULL,
    base_model TEXT NOT NULL,
    goal TEXT NOT NULL,
    evaluation TEXT NOT NULL,
    selected_checkpoint TEXT REFERENCES tinker_checkpoints(id) ON DELETE SET NULL,
    selection_reason TEXT NOT NULL DEFAULT ''
);

CREATE TABLE tinker_checkpoints (
    id TEXT PRIMARY KEY NOT NULL,
    project_id TEXT NOT NULL REFERENCES tinker_labs(project_id) ON DELETE CASCADE,
    experiment_id TEXT NOT NULL REFERENCES local_experiments(id) ON DELETE CASCADE,
    run_id TEXT NOT NULL REFERENCES runs(id) ON DELETE CASCADE,
    path TEXT NOT NULL,
    note TEXT NOT NULL,
    created_at BIGINT NOT NULL,
    UNIQUE(project_id, path)
);

CREATE TABLE tinker_branches (
    experiment_id TEXT PRIMARY KEY NOT NULL REFERENCES local_experiments(id) ON DELETE CASCADE,
    checkpoint_id TEXT NOT NULL REFERENCES tinker_checkpoints(id) ON DELETE CASCADE
);
