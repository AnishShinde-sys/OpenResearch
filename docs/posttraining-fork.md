# Post-training fork: source audit and first slice

Audited upstream revision: `66a48da91d428d7e5783250bc47db1414e75d4b0`.

The immediate goal is reliable experiment machinery: start from known code, run an investigation, retain its evidence, and return to an earlier branch without losing the rejected work. Whether a training method improves a model is a separate result. The first slice exercises local runs with scripted external agents; it does not train a model or establish research quality.

| Question | What the source implements | Consequence for this fork |
| --- | --- | --- |
| Are fresh workers already available? | `delegate` creates a separate chat with an explicit task. Existing chats can receive follow-up messages. See `crates/chats/src/commands/tools.rs` and `crates/chats/src/delegation.rs`. | Assign one fresh worker per bounded post-training experiment. It compares multiple in-scope candidates; new goals/methods belong to new experiments. |
| Does a fresh worker have separate files? | Delegates default to a shared worktree. `worktree: own` creates a worktree from the project baseline, not the caller's current experiment. See `crates/projects/src/git.rs`. | Post-training delegation automatically creates a separate worktree on the experiment branch. A worktree is not a security sandbox. |
| What does one parent mean? | An experiment stores one `parent_experiment_id`. Creating a child branches from the parent's current Git branch. Moving an experiment changes its displayed parent without rewriting Git history. See `crates/runs/src/experiments.rs`. | Keep the experiment tree for organization. It cannot by itself establish exact code ancestry, model ancestry, or all evidence used. |
| Are exact code versions recorded? | Runs have `commit_sha`, exposed as `commitSha`. See `crates/runs/src/run.rs` and `ui/src/api/api.gen.ts`. | Reuse run records. A parent experiment's branch can advance, so selecting an old run is different from selecting its experiment. |
| Is orchestration missing? | Delegation, subscriptions and completion notifications already exist. Research Swarm adds a board, review assignment and time/spend settings. See `crates/chats/src/swarm.rs` and `crates/chats/src/commands/tools.rs`. | Extend the existing machinery only where a workflow demonstrates a gap. Do not add a second scheduler or board. Existing budget accounting is not proof of a hard Tinker spending cap. |
| Do runs survive the app closing? | Submission, supervision and reconciliation have existing recovery paths. See `crates/runs/src/submit.rs`, `crates/runs/src/reconcile.rs` and `crates/supervisor`. | Preserve these owners. Recovery across every backend remains separate from this slice's local happy-path check. |
| Is Tinker integrated? | The local supervised controller can call the remote SDK. Its environment must supply the SDK and credentials. Guidance asks scripts to log model IDs and checkpoint paths. See `shipped-prompts/skills/orx-compute/references/tinker.md`. | Reuse the backend. Structured input/output checkpoint provenance and resumable-versus-sampling checkpoint validation still need a design and implementation. |
| Does review protect evaluation data? | Review delegation selects an agent/model and supplies a review brief. This does not create a separate data-access boundary. | Independent judgment and protected evaluation are different requirements. A trusted evaluator and explicit dataset access rules remain future work. |

## First change

The fork keeps upstream's checks and uses GitHub-hosted runners when it is outside `alphaXiv/OpenResearch`. Blacksmith mounts remain available to upstream. No new dependency, persistent record or agent command is introduced.

`e2e/tests/experiment-lineage.spec.ts` exercises baseline → approach → abandoned, then a fresh worker branching from approach. It checks separate worktrees, the selected code ancestry, recorded run commits and logs, preserved abandoned evidence, and the absence of an unrelated parent-chat note from the child's stored transcript. This last assertion is not an access-control or complete model-context isolation claim.

The API now rejects a request that specifies both `baseline` and `parent`, matching the CLI's existing mutual exclusion. Its regression check verifies the error and absence of an extra experiment or branch.

## Bounded experiment ownership

The fork now adds optional `postTraining` plans to existing experiments. It reuses the experiment tree, chat/delegate owner, SQLite store and run engine. A new additive table stores the immutable scope, worker binding, declared candidate plans, recovery decisions and selected output. Existing ordinary projects keep their behavior; no second scheduler, service or database owner is added.

The accepted workflow is an SFT experiment with one fresh worker that tries several SFT configurations or seeds. The orchestrator fixes the goal, method, starting configuration, gyms, test and input model, and may set a candidate limit or a time limit. The worker writes its own training code and may change any setting; each run records what it declared and its commit. Launch checks reject a different declared method, an unassigned worker, overlapping runs or an exhausted candidate limit. Admission and recording happen in the same database transaction, including consumption of recovery authorization. Worker proposals and comparisons return through existing chat notifications.

The worker recommends a result. The orchestrator selects a completed run, sealing the experiment, and optionally records the adapter's opaque checkpoint handle. The selected run can be earlier than the latest candidate. Children start from its recorded commit; their checkpoint source is independently resolved from a selected experiment result. New children permit multi-gym continuation and backtracking without modifying rejected branches. Individual experiment deletion and reparenting are refused for these records; whole-project deletion retains its existing meaning.

Recovery attempts preserve the candidate plan and commit, need an explicit owner decision, and retain separate execution records linked to the prior attempt. They do not consume another candidate slot. A new scientific candidate uses another slot. The supervisor's existing internal transport/submission retries remain unchanged.

This design replaces the proposed one-planned-run rule: that rule made useful within-method comparisons unnecessarily cumbersome. Leaving everything as prompts would be smaller but would not enforce ownership or declared scope. A separate orchestration service would duplicate existing state owners. The chosen addition keeps the durable workflow in OpenResearch and leaves provider enforcement to the training adapter.

See `shipped-prompts/skills/orx-experiment-runs/references/post-training.md` for the CLI and plan contracts. `e2e/tests/post-training.spec.ts` exercises two SFT candidates, undeclared settings, optional candidate limits, selection of an earlier run, different-method child experiments, multi-gym branching/backtracking, persisted ownership and explicit recovery. The scripted test outputs are machinery fixtures, not trained models or demonstrated scientific improvements.

### Tinker documentation in every chat

`shipped-prompts/skills/orx-tinker` carries the Tinker SDK and Cookbook docs, chosen and laid out like the ones TinkerBench gives its agents. OpenResearch writes bundled skills into each chat's worktree, so every new chat and worker has them offline. They replace the training script this fork used to ship. `docs/SOURCE.md` there records versions and licenses.

### Remaining boundary

Runs train on Tinker, name the checkpoints they save, and are scored by a scorer OpenResearch owns. A checkpoint is checked with Tinker before it can be selected or trained from. Each run has a time limit, and the final test runs once per project. Workers' `orx` commands show only their own experiment.

What is still missing: a worker runs as the same user on the same machine, so this separation guides an honest agent and does not contain a hostile one. Full separation needs a container per worker. Training code can still ignore its declared method or train on the picking problems. There is no spending cap. The tests use a stand-in for Tinker, so they prove the workflow and not that any model improved.
