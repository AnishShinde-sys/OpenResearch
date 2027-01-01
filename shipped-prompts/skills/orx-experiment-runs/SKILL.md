---
name: orx-experiment-runs
description: "Run telemetry, stage plans, charts, stop rules and watcher flags."
---

## Tinker lab orchestration

For a post-training goal in the Tinker lab, this skill requires the main chat
to delegate the experiments it chooses to workers using the orx `delegate`
tool and `worktree: own`. The orchestrator chooses the number of experiments,
their methods and starting checkpoints from the goal, evidence and budget.
Run independent assignments in parallel when useful and reuse workers for
related work. There is no required continuation or earlier-checkpoint branch.
Workers perform only their assigned work and do not delegate further. The
researcher does not need to repeat permission in each training prompt. An
explicit user limit on delegation, scope or spending still takes precedence.

The orchestrator may prepare shared code and data and run the baseline. Each
worker implements and launches its assigned branches and reports evidence;
the orchestrator compares the results and chooses the next starting checkpoint.

For Python, include the standard library helper in the experiment commit.

```sh
orx skill compute/assets/orx_run.py > orx_run.py
```

Other programs can write progress lines to stdout.

```text
::orx:: {"phase":"download","step":3,"of":9,"unit":"shards"}
::orx:: {"step":1240,"of":5000,"t":1824.5,"m":{"loss":2.31,"val_bpb":1.17}}
::orx:: {"row":"tasks","m":{"task":"arc_easy","accuracy":0.62}}
```

`orx exp run --estimate` needs a stage plan. Set one with
`orx exp view set <expId> --config plan.json`.

```json
{"plan": [{"phase": "install"}, {"phase": "train", "of": 5000, "unit": "steps"}, {"phase": "eval"}]}
```

Children inherit their own copy of the view, patterns, plan and rules;
update a child's stage plan when its workload changes before running `--estimate`.
`orx exp view check <runId>` diagnoses missing measurements. You can fix
charts and extract data from the existing log during a run. Changes to
stop rules take effect on the next run.

Read a reference with `orx skill experiment-runs/<name>`.

- `progress` covers Python, shell, multiple processes and checkpoints.
- `patterns` extracts measurements from existing log lines.
- `view` covers charts and comparisons.
- `review` briefs a fresh reviewer of your progress.
- `rules` covers automatic and manual stops.
- `watcher` covers briefs and resolving flags with `orx exp flag`.
- `status-json` describes status fields for scripts.
