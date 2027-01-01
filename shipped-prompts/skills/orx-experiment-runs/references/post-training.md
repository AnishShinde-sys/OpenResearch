# Post-training experiments

The orchestrator owns an experiment with one fresh worker and as many runs as it needs. The worker investigates one goal, compares candidates and recommends a result. The orchestrator selects the result and creates follow-up experiments. Ordinary OpenResearch experiments keep their existing behavior.

Create the experiment from the orchestrator chat with an explicit plan:

```json
{
  "goal": "Improve gym B performance while retaining gym A skills",
  "method": "sft",
  "configuration": {"learningRate": 0.0001, "maxSteps": 20},
  "gyms": [{"id": "gsm8k", "revision": "train-v1"}],
  "evaluationSuite": "gsm8k-v1",
  "input": {"type": "base", "model": "provider/model-version"}
}
```

```sh
orx create-experiment PROJECT --baseline --title sft-baseline --post-training-plan experiment.json --run-command 'uv run train.py'
```

The worker writes the training code. `orx-tinker` holds Tinker's documentation, tutorials and recipes. The worker may use any of them or none, and may change any code or setting.

Two fields are optional. `maxRuns` caps the number of candidates; without it there is no cap. `timeLimit`, such as `"90m"` or `"8h"`, is the longest any run may take; without it a run stops after four hours. Ask the researcher instead of inventing a cap.

`evaluationSuite` is the test every run is scored on. It is the researcher's choice:

| Name | What it tests |
| --- | --- |
| `gsm8k-v1` | Grade-school math |
| `math500` | Competition math |
| `ifeval`, `ifbench` | Following instructions |
| `mmlu_pro`, `supergpqa` | Broad knowledge |

All experiments in a project use the same test, so that scores can be compared. A different test needs a new project.

The goal, method, gym revisions, test and model input are fixed once the experiment exists. Changing one needs a new experiment. Multiple gym entries describe a joint training recipe; sequential training across gyms uses children. The plan records references; OpenResearch does not resolve them itself.

Call `delegate` with `experimentId`, `model` and a complete `task`. OpenResearch assigns one fresh worker, subscribes the orchestrator to its results, and starts the worker on the experiment's branch in a separate worktree. Do not pass shared-worktree, reviewer or nested-delegation options. Repeating delegation for that experiment returns its existing worker. The task and fixed plan are supplied; the orchestrator's transcript is not copied. The worker's `orx` commands show only its own experiment, runs and chat. This keeps an honest worker focused; it is not a security sandbox, since the worker still shares this machine and its Git history.

The worker writes a run plan for each candidate:

```json
{"method":"sft","seed":42,"changes":{"learningRate":0.0002}}
```

```sh
orx exp run EXPERIMENT --backend tinker --run-plan candidate.json
orx exp wait EXPERIMENT
```

`changes` may hold any setting. It records what this candidate tried, so list everything that differs from the starting configuration. Replication with a different seed is another candidate within the same experiment. Candidates run sequentially, each from the same resolved model input. The worker may change implementation code to pursue the experiment's goal; each run records its exact commit. It cannot create another experiment through these APIs. `--force` does not override ownership, scope, active-run checks or a candidate limit.

The run environment contains JSON values:

- `ORX_POSTTRAIN_PLAN`: the fixed experiment plan.
- `ORX_POSTTRAIN_INPUT`: the resolved base model/checkpoint source.
- `ORX_POSTTRAIN_RUN`: this run's method, seed and declared changes.
- `ORX_POSTTRAIN_CONFIG`: the starting configuration with this run's changes applied.
- `ORX_POSTTRAIN_CHECKPOINTS`: a file the run command must write, listing what it saved, best last: `[{"id":"final","statePath":"tinker://.../weights/final"}]`.

The checkpoint file is the only thing the training code must produce. Save each checkpoint with `save_state` and no expiry, so that it can be loaded again.

Post-training runs use `--backend tinker`. `--timeout` may shorten a run but not exceed the experiment's limit. After the run command succeeds, OpenResearch runs its own scorer, which the worker cannot edit. It loads each saved checkpoint from Tinker, then scores it and the starting model on the same questions, with the Cookbook's benchmark of that name, the model's default renderer, temperature 0 and at most 8192 tokens a reply. The scores appear in `orx exp status EXPERIMENT --json` under `postTraining.runs[].result`. Anything the run command writes as a score is ignored. A run fails if its checkpoints cannot be loaded and scored.

Each test is split once into picking questions, used here, and final questions, used only by the final test. For `gsm8k-v1` the picking questions are the last 500 rows of GSM8K's training set, and the final test is its test set. The other tests split their own questions in two. Never train on any of them: for GSM8K, leave out the last 500 training rows; for the others, leave out the whole dataset.

The worker compares all relevant development evaluations and recommends a result with evidence, including regressions and tradeoffs across gyms. A completed execution is not proof of model improvement. The orchestrator may select any completed run, not necessarily the last:

```sh
orx exp select EXPERIMENT --run RUN --checkpoint-id final
```

Selection closes the experiment to new runs and fixes its output. Omit the checkpoint to take the last one the run saved. Before selecting, OpenResearch asks Tinker whether the checkpoint still exists, can be resumed and belongs to this base model; otherwise it refuses. The worker's recommendation remains in its chat; selection is the orchestrator's explicit decision.

To continue training, make the child's plan input `{"type":"checkpoint","experiment":"SOURCE_EXPERIMENT"}` and create it with `--parent CODE_PARENT`. Code starts from the parent's selected run commit, even if its branch or a later candidate moved elsewhere. The child must be created under the experiment that saved the checkpoint, and its code comes from the same run. A child of an ordinary experiment uses its latest completed run commit.

To go back, create a new child under any earlier experiment. To start from a checkpoint that was not selected, name it: `{"type":"checkpoint","experiment":"SOURCE","run":"RUN","checkpoint":"final"}`. Retain rejected experiments and run evidence. Parents and selected results cannot be rewritten; archive experiments instead of deleting them individually. No checkpoint merging occurs. Inspect the full record with `orx exp status EXPERIMENT --json` under `postTraining`.

Existing transport/submission recovery stays with the supervisor. A new execution attempt of the latest failed or confirmed-cancelled run needs explicit orchestrator authorization:

```sh
orx exp retry EXPERIMENT --run FAILED_RUN --reason 'Execution host failed; repeat the unchanged candidate'
```

Send the existing worker a follow-up to launch the same run plan and code commit again. The attempt keeps its own run record and logs, links to its failed attempt, and does not consume another candidate slot. Authorization is consumed once; an unknown or still-running execution is not eligible. Scientific changes use another candidate, or a new experiment when outside scope.

When the search is finished, score the selected checkpoint once on the final questions:

```sh
orx exp run EXPERIMENT --backend tinker --final-test
```

This works once per project, and only from the orchestrator. Do not use the final score to choose what to train next. These tests are public, so the base model may already have seen them.

These checks do not make training code trustworthy. It can ignore its declared method, configuration or starting checkpoint, or train on the picking problems, so read the code of any surprising result. A time limit is not a dollar budget: use only the free model unless the user approves a paid one.
