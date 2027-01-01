# Training experiments

The researcher talks to one chat, the orchestrator. It starts experiments, gives them to fresh workers or runs them itself, picks checkpoints and builds on them. An experiment needs a goal and a starting model. Everything else is optional.

Four rules always hold:

1. Training code never scores itself. OpenResearch does the scoring.
2. The final test stays separate from the questions used to pick checkpoints.
3. Every run has a time limit.
4. Nothing in the history is overwritten. Failed and rejected work stays visible.

## Start an experiment

```sh
orx create-experiment --title sft --goal "Improve grade-school maths" --model MODEL --test gsm8k-v1
orx create-experiment --title grpo --goal "Improve grade-school maths" --from EXPERIMENT
```

`--model` starts from a base model. `--from` starts from a checkpoint that an earlier experiment saved: the picked one, or the only one. To go back to any other checkpoint, add `--from-run RUN` and, if that run saved several, `--checkpoint ID`. `orx project view` lists every checkpoint with its run and score.

An experiment that starts from a checkpoint appears under the experiment that saved it. `--parent` puts it under another one, and its code then comes from there. The starting checkpoint is recorded either way.

`--method` and `--note` record what you intend, for people reading the tree. They limit nothing: a worker may change method, data or settings. `--time-limit`, such as `90m`, caps every run in the experiment. Without it a run stops after four hours unless its `--timeout` says otherwise. Ask the researcher before inventing other limits.

## Choose a test

`--test` takes one of these:

- `gsm8k-v1`: grade-school maths. Picking uses the last 500 training rows, and the final test uses the test set.
- The name of a benchmark in Tinker Cookbook, such as `math500`, `ifeval` or `mmlu_pro`. Its questions are split in two, one part for picking and one for the final test. Benchmarks that need a judge model, a sandbox or a login do not work.
- A Python file of your own that sets `benchmark` to a Cookbook `BenchmarkBuilder`. Each question needs an `example_id`. OpenResearch keeps its own copy, so later edits to your file change nothing. Pass the file again to use a new version.

Without `--test`, an experiment uses the test of its starting point, or the project's only test. With no test at all, checkpoints are kept without scores. Scores from different tests cannot be compared; each change is measured against the same run's starting score.

Never train on the test's questions. For `gsm8k-v1`, leave out the last 500 training rows. For the others, leave out the whole dataset.

## Run it

To use a fresh worker, call `delegate` with `experimentId`, `model` and a complete `task`. The worker gets its own worktree on the experiment's branch and sees only its own experiment. It does not get your conversation, so write down what it needs to know. Each experiment has one worker: send that worker messages to continue, or start another experiment for a fresh one. You may also run an experiment yourself.

The worker writes whatever code it wants. `orx skill orx-tinker` has Tinker's documentation and recipes. A run starts `uv run train.py` unless the experiment or project has another run command.

```sh
orx exp run EXPERIMENT --note "learning rate 2e-4, seed 2"
orx exp wait EXPERIMENT
```

Run as often as needed, one at a time. A failed run can simply be run again. Each run keeps its commit, log, note and checkpoints.

The run command gets these variables:

- `ORX_POSTTRAIN_INPUT`: JSON with `baseModel` and, when starting from a checkpoint, `checkpointPath`.
- `ORX_POSTTRAIN_GOAL`: the goal.
- `ORX_POSTTRAIN_CHECKPOINTS`: the file to list saved checkpoints in, best last: `[{"id":"final","statePath":"tinker://.../weights/final"}]`.

That list is the only thing training code must produce. Save each checkpoint with `save_state` and no expiry, and rewrite the list after each save, so a run that fails later still keeps them.

When training succeeds, OpenResearch scores the starting model and every checkpoint on the picking questions. Scores written by training code are ignored. If training fails, its checkpoints are kept without scores.

## Pick, build on it, or go back

```sh
orx exp pick EXPERIMENT --run RUN --checkpoint ID
```

Leave out `--checkpoint` for the last one the run saved. Tinker must still have the checkpoint. A pick can change later; earlier picks stay on record, and the experiment stays open.

To build on a checkpoint or go back to an earlier one, start a new experiment with `--from`. Training experiments cannot be moved or deleted one by one, but they can be archived.

## Final test

```sh
orx exp run EXPERIMENT --final-test
```

This scores the picked checkpoint and works once per project, and never from a worker. Do not use the result to decide what to train next.

## What the scores do not prove

With 500 questions, a difference of two points can be chance. These tests are public, so a model may have seen them. A worker runs as the same user on the same computer, so the separation guides an honest worker and does not contain a dishonest one. Read the code behind any surprising result. A time limit is not a spending limit: use only the free model unless the researcher approves a paid one.
