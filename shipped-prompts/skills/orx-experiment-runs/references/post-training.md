# Bounded post-training experiments

The orchestrator owns an experiment with one fresh worker and several constrained runs. The worker investigates one goal, compares candidates and recommends a result. The orchestrator selects the result and creates follow-up experiments. Ordinary OpenResearch experiments keep their existing behavior.

Create the experiment from the orchestrator chat with an explicit plan:

```json
{
  "goal": "Improve gym B performance while retaining gym A skills",
  "method": "sft",
  "configuration": {"learningRate": 0.0001, "epochs": 1},
  "allowedChanges": ["learningRate"],
  "maxRuns": 4,
  "gyms": [{"id": "gym-b", "revision": "recipe-v1"}],
  "evaluationSuite": "cross-gym-development-v1",
  "input": {"type": "base", "model": "provider/model-version"}
}
```

```sh
orx create-experiment PROJECT --baseline --title sft-baseline --post-training-plan experiment.json --run-command 'python train.py'
```

The goal, method, baseline configuration, allowed changes, candidate limit, gym revisions, evaluation reference and model input are fixed. Changing method, input checkpoint, gyms or evaluation suite needs a new experiment. Multiple gym entries describe a joint training recipe; sequential training across gyms uses children. Each gym revision must resolve to fixed data and a recipe in the training adapter, including any mixture weights. The plan records references; OpenResearch does not resolve them itself.

Call `delegate` with `experimentId`, `model` and a complete `task`. OpenResearch assigns one fresh worker, subscribes the orchestrator to its results, and starts the worker on the experiment's branch in a separate worktree. Do not pass shared-worktree, reviewer or nested-delegation options. Repeating delegation for that experiment returns its existing worker. The task and fixed plan are supplied; the orchestrator's transcript is not copied. A worktree is not a security sandbox.

The worker writes a run plan for each candidate:

```json
{"method":"sft","seed":42,"changes":{"learningRate":0.0002}}
```

```sh
orx exp run EXPERIMENT --backend local --run-plan candidate.json
orx exp wait EXPERIMENT
```

Only the declared method and allowed configuration keys are accepted. Replication with a different seed is another candidate within the same experiment. Candidates run sequentially, each from the same resolved model input. The worker may change implementation code to pursue the experiment's goal; each run records its exact commit. It cannot create another experiment through these APIs. `--force` does not override ownership, scope, active-run checks or the candidate limit.

The run environment contains JSON values:

- `ORX_POSTTRAIN_PLAN`: the fixed experiment plan.
- `ORX_POSTTRAIN_INPUT`: the resolved base model/checkpoint source.
- `ORX_POSTTRAIN_RUN`: this run's method, seed and declared changes.
- `ORX_POSTTRAIN_CONFIG`: the baseline configuration with allowed changes applied.

The worker compares all relevant development evaluations and recommends a result with evidence, including regressions and tradeoffs across gyms. A completed execution is not proof of model improvement. The orchestrator may select any completed run, not necessarily the last:

```sh
orx exp select EXPERIMENT --run RUN --checkpoint-id cp-example
```

Selection closes the experiment to new runs and fixes its output. Omit the checkpoint for an analysis/evaluation result that produces no model. Checkpoint IDs are immutable, orchestrator-supplied references; this command does not verify provider existence, model compatibility or resumable checkpoint kind. Use an opaque handle from a trusted adapter, never a raw provider URI. Select only after reviewing that adapter's evidence. The worker's recommendation remains in its chat; selection is the orchestrator's explicit decision.

To continue training, make the child's plan input `{"type":"checkpoint","experiment":"SOURCE_EXPERIMENT"}` and create it with `--parent CODE_PARENT`. Code starts from the parent's selected run commit, even if its branch or a later candidate moved elsewhere. Model input independently resolves the selected source experiment's checkpoint and run. Both sources must belong to this project. A child of an ordinary experiment uses its latest completed run commit.

To backtrack, select an earlier code parent and checkpoint source and create a new child. Retain rejected experiments and run evidence. Parents and selected results cannot be rewritten; archive experiments instead of deleting them individually. No checkpoint merging occurs. Inspect the full record with `orx exp status EXPERIMENT --json` under `postTraining`.

Existing transport/submission recovery stays with the supervisor. A new execution attempt of the latest failed or confirmed-cancelled run needs explicit orchestrator authorization:

```sh
orx exp retry EXPERIMENT --run FAILED_RUN --reason 'Execution host failed; repeat the unchanged candidate'
```

Send the existing worker a follow-up to launch the same run plan and code commit again. The attempt keeps its own run record and logs, links to its failed attempt, and does not consume another candidate slot. Authorization is consumed once; an unknown or still-running execution is not eligible. Scientific changes use another candidate, or a new experiment when outside scope.

These are workflow and declared-plan checks. Arbitrary training code can ignore its declared method, configuration or input. Before unattended real training, a trusted adapter must enforce method dispatch, checkpoint resolution, protected evaluation and actual compute/time/spend limits. The candidate limit alone is not a dollar budget. Use development evaluations for search and reserve blind tests for the final evaluation.
