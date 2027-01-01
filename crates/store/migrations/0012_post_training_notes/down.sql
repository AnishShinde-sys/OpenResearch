UPDATE post_training_experiments
SET record_json = jsonb(json_remove(
    json_set(
        record_json,
        '$.plan.method', coalesce(json_extract(record_json, '$.plan.method'), 'training'),
        '$.plan.configuration', json('{}'),
        '$.plan.gyms', json('[]'),
        '$.plan.evaluationSuite', coalesce(
            json_extract(record_json, '$.plan.test'),
            json_extract(record_json, '$.plan.evaluationSuite'),
            'none'
        ),
        '$.plan.input', json_object('type', 'base', 'model', json_extract(record_json, '$.input.baseModel')),
        '$.runs', json('[]'),
        '$.retries', json('[]')
    ),
    '$.plan.test', '$.plan.note', '$.earlierPicks', '$.finalTest'
));
