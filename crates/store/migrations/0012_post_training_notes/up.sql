UPDATE post_training_experiments
SET record_json = jsonb(json_remove(
    json_set(
        record_json,
        '$.plan.note', json_patch('{}', json_object(
            'configuration', json_extract(record_json, '$.plan.configuration'),
            'gyms', json_extract(record_json, '$.plan.gyms'),
            'maxRuns', json_extract(record_json, '$.plan.maxRuns'),
            'retries', json_extract(record_json, '$.retries')
        )) || '',
        '$.runs', json((
            SELECT json_group_array(json(json_remove(
                json_set(run.value, '$.note', json_patch(
                    json_extract(run.value, '$.plan'),
                    json_object('retryOf', json_extract(run.value, '$.retryOf'))
                ) || ''),
                '$.plan', '$.retryOf'
            )) ORDER BY run.key)
            FROM json_each(post_training_experiments.record_json, '$.runs') AS run
        )),
        '$.finalTest.picked', json_object(
            'runId', json_extract(record_json, '$.selectedRunId'),
            'checkpointId', json_extract(record_json, '$.outputCheckpointId')
        )
    ),
    '$.plan.configuration', '$.plan.gyms', '$.plan.maxRuns', '$.plan.input',
    '$.retries', '$.retryAfterRunId'
));
UPDATE post_training_experiments
SET record_json = jsonb_remove(record_json, '$.finalTest')
WHERE json_extract(record_json, '$.finalTest.runId') IS NULL;
