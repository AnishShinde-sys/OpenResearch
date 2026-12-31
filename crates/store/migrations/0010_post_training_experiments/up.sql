CREATE TABLE post_training_experiments (
    experiment_id TEXT PRIMARY KEY NOT NULL REFERENCES local_experiments(id) ON DELETE CASCADE,
    record_json JSONB BLOB NOT NULL
);
CREATE UNIQUE INDEX post_training_worker ON post_training_experiments (
    json_extract(record_json, '$.workerChatId')
) WHERE json_extract(record_json, '$.workerChatId') IS NOT NULL;
