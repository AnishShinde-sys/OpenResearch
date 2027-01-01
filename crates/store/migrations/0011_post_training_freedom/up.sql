UPDATE post_training_experiments
SET record_json = jsonb_remove(record_json, '$.plan.allowedChanges');
