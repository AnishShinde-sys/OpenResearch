# Post-training fork: source audit and first slice

Audited upstream revision: `66a48da91d428d7e5783250bc47db1414e75d4b0`.

The immediate goal is reliable experiment machinery: start from known code, run an investigation, retain its evidence, and return to an earlier branch without losing the rejected work. Whether a training method improves a model is a separate result. The first slice exercises local runs with scripted external agents; it does not train a model or establish research quality.

| Question | What the source implements | Consequence for this fork |
| --- | --- | --- |
| Are fresh workers already available? | `delegate` creates a separate chat with an explicit task. Existing chats can receive follow-up messages. See `crates/chats/src/commands/tools.rs` and `crates/chats/src/delegation.rs`. | Give a training experiment one fresh worker, which may try as many runs as it needs. |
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

## Training experiments

The researcher talks to one chat. It starts experiments, hands them to fresh workers or runs them itself, and builds on any checkpoint. An experiment needs a goal and a starting model. Four rules are enforced: training code cannot score itself, the final test stays separate, every run has a time limit, and history is never overwritten.

An earlier version also fixed each experiment's method, settings, data and test, asked for a form before every run, closed an experiment once a result was picked, and needed permission to repeat a failed run. Those checks constrained the research without protecting any of the four rules, so they are gone. Migration `0012_post_training_notes` keeps what they recorded as notes on the old experiments and runs.

The records extend OpenResearch's own experiments, chats, store and run engine. There is no second scheduler, service or database.

See `shipped-prompts/skills/orx-experiment-runs/references/post-training.md` for how it is used. `e2e/tests/post-training.spec.ts` covers changing a pick, building on a checkpoint, going back to one that was not picked, repeating a failed run, time limits, a researcher's own test and the single final test. It uses a stand-in for Tinker, so its scores are not results.

### Tinker documentation in every chat

`shipped-prompts/skills/orx-tinker` carries the Tinker SDK and Cookbook docs, chosen and laid out like the ones TinkerBench gives its agents. OpenResearch writes bundled skills into each chat's worktree, so every new chat and worker has them offline. They replace the training script this fork used to ship. `docs/SOURCE.md` there records versions and licenses.

### Remaining boundary

A worker runs as the same user on the same machine, so this separation guides an honest agent and does not contain a hostile one. Full separation needs a container per worker. Training code can still train on the picking questions. There is no spending cap. No model has been trained with this yet, so it has not shown that any model improves.
