# Post-training fork: source audit and first slice

Audited upstream revision: `66a48da91d428d7e5783250bc47db1414e75d4b0`.

The immediate goal is reliable experiment machinery: start from known code, run an investigation, retain its evidence, and return to an earlier branch without losing the rejected work. Whether a training method improves a model is a separate result. The first slice exercises local runs with scripted external agents; it does not train a model or establish research quality.

| Question | What the source implements | Consequence for this fork |
| --- | --- | --- |
| Are fresh workers already available? | `delegate` creates a separate chat with an explicit task. Existing chats can receive follow-up messages. See `crates/chats/src/commands/tools.rs` and `crates/chats/src/delegation.rs`. | Choose worker lifetime per investigation. Reuse it for debugging and controls; start a fresh one for independent hypotheses and reviews. No mandatory worker per run. |
| Does a fresh worker have separate files? | Delegates default to a shared worktree. `worktree: own` creates a worktree from the project baseline, not the caller's current experiment. See `crates/projects/src/git.rs`. | Request a separate worktree and explicitly select the intended experiment or commit. A worktree is not a security sandbox. |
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

## Next bounded change

Before adding persistent checkpoint fields, settle the minimal record for a run's model input and output: provider reference, checkpoint kind, originating run where known, and compatibility information required to resume. Keep these separate from the code commit and the experiment's organizational parent. No checkpoint merging is required.

The next behavior check should resume from an explicitly selected earlier checkpoint while retaining both branches' evidence. Until that works, code backtracking must not be described as model backtracking. Protected evaluation and authoritative compute budget enforcement need their own checks before unattended training is enabled.
