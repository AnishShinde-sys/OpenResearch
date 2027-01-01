UPDATE post_training_experiments
SET record_json = jsonb_set(
    record_json,
    '$.plan.allowedChanges', jsonb('[]'),
    '$.plan.maxRuns', coalesce(json_extract(record_json, '$.plan.maxRuns'), 4294967295)
);
