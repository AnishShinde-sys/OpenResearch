# Local Tinker lab

Open a project, choose your coding agent, and give the chat a goal, a base model available in Tinker, and a small compute budget. The agent saves that chat as the project's orchestrator. Opening the project again returns to it.

A training goal authorizes iterative research: the orchestrator chooses useful competing hypotheses within the budget and revises the plan from their results. A single before/after pilot is not the default finish line. There is no required experiment count or sequence. It may run independent hypotheses in parallel, continue a checkpoint, return to an earlier one, improve the evaluation or stop when more work is not justified. It records the evidence behind each decision and resumes from run-completion events and worker reports without another user prompt. Enable **Let agents keep researching between messages** in Settings so an unfinished goal also resumes when no run or worker is active. Stop takes precedence over planned work. Workers and run controls use OpenResearch's existing behavior.

The goal row shows the latest saved decision, next action, evidence references and remaining limits. These survive restarts and are included alongside the project and lab context. The agent records `continue`, `wait`, `blocked` or `complete` through `orx research update`; `orx research view` reads the current record. Waiting requires an active dependency. Completion requires evidence references and no outstanding work or unread results. The application validates this bookkeeping; the agent must still inspect the evidence, verify actual optimizer updates, keep comparisons fair and use fresh confirmation before claiming improvement. Recorded limits are not a spending meter or hard cap. Three recovery reviews without a changed decision or new run evidence pause the loop with a visible reason.

The orchestrator creates experiments and delegates them to workers in separate Git worktrees. Each worker writes its own training and evaluation code and launches its controller through `orx exp run <experiment> --backend tinker`. The controller uses the Tinker SDK for training, sampling and saving model state. SFT, GRPO and OPSD are possible methods, not built-in recipes. Results and evaluation evidence can be ordinary text.

The local database stores the goal, base model, evaluation instructions, orchestrator chat, checkpoint references and the selected checkpoint. Tinker stores the model state. A checkpoint reference records the OpenResearch run that produced it; that run supplies the code commit. Chats, experiment code, run logs and the experiment history remain in the existing local store and project repository.

## Commands available to the agent

```sh
orx lab init --base-model MODEL --goal "GOAL" --evaluation "HOW TO COMPARE"
orx lab view
orx lab record RUN_ID tinker://TRAINING_RUN/weights/NAME --note "Evaluation evidence"
orx lab select CHECKPOINT_ID_OR_PATH --reason "Why it is best"
orx lab branch CHECKPOINT_ID_OR_PATH --title "Next hypothesis"
```

`init` runs from the main chat. An experiment worker can record checkpoints, but only the orchestrator or the user can change the selection. All commands also accept `--project PROJECT_ID`. The lab panel shows the selected checkpoint, evidence and recorded checkpoints. Its branch action creates and opens a new experiment; the agent then writes or adjusts the controller and starts the run.

`branch` accepts any recorded checkpoint, including one older than the selected checkpoint. It creates a fresh experiment and Git branch at the source run's recorded commit, preserves the parent experiment, and records the exact input Tinker path. The agent must load that path using Tinker's `create_training_client_from_state`, or the optimizer-preserving variant when appropriate. It must treat a failed load as a blocker. Branching does not replace the selected checkpoint or erase failed experiments.

The orchestrator can launch a baseline, but the run command refuses its attempts to launch a recorded checkpoint branch and directs it to delegate that experiment. Workers and the user's manual run controls can launch those branches. This uses the existing authenticated chat identity, lab owner and branch records; it adds no new ownership fields. It is a workflow check, not a sandbox against an agent deliberately bypassing the app.

Prefer Tinker `save_state` checkpoints for future training. LoRA sampler checkpoints can initialize weights-only training, but do not restore optimizer state; full fine-tuning sampler checkpoints cannot initialize training. Export paths are not accepted as resumable checkpoints. Registration validates the reference and its local run, but the agent is responsible for checking that the remote checkpoint exists and loading it successfully.

## Limits of this first version

- Tinker must be configured with a valid credential in the environment used by the controller. Checkpoints remain subject to Tinker's availability and retention; this app does not download a backup of the weights.
- The agent chooses methods, writes recipes, evaluates candidates and decides when to continue or stop. The application does not implement these choices as a fixed optimizer or enforce a numeric score format.
- Tinker spending is not metered or capped by the application. Give the agent an explicit small budget and bound controller steps, tokens and sampling before launching paid work.
- The new end-to-end tests use fixture agents and local controller commands through the Tinker backend. They verify bookkeeping, delegation, restart behavior and branching, not model quality or remote SDK execution.

The implementation reuses the existing chat research loop, delegation, experiment branches and Tinker compute backend. It adds no service or runtime dependency.

## Live validation

On January 1, 2027 (UTC), a real Codex orchestrator and two delegated workers ran the loop through the local app using Tinker, `Qwen/Qwen3.5-4B`, and rank-8 LoRA. The workers used two SFT learning rates and the same tiny synthetic training and held-out data. This was an execution test, not a model-quality benchmark or a validation of GRPO and OPSD recipes.

The workers produced three training checkpoints. The orchestrator selected the best measured checkpoint, created a continuation with `orx lab branch`, restored its weights and optimizer, trained another step, and recorded the result. It also created an intentional failure after a successful checkpoint load, then branched from the earlier step-one checkpoint. Both restores reproduced all 14 held-out log probabilities exactly before training. The earlier branch's next step reproduced the original step-two result, while the better continuation remained available for selection. Failed runs and branches stayed in the history.

| Candidate | Held-out negative log likelihood (lower is better) |
| --- | ---: |
| Base model | 4.33487 |
| A, step 1 | 3.31799 |
| A, step 2 | 2.46600 |
| B, step 1 | 2.67198 |
| Continuation from A, step 2 | 1.78052 |
| New branch from A, step 1, after one step | 2.46600 |

The test completed five optimizer steps and saved five checkpoints, processing 196 training and evaluation tokens in total. Charging every token at the published training rate, plus all five returned checkpoint sizes for 24 hours at the paid storage rate, gives an estimated upper cost of about **$0.0038**. This is an estimate, not a settled invoice; the billing API had not yet reported these sessions. Each disposable test checkpoint has an explicitly requested 24-hour expiry. Normal lab checkpoints have no automatic expiry imposed by the app.

Two initial attempts failed before training because Tinker rejected SDK 0.25.0. Updating only the test project's dependency and lockfile to 0.43.0, and resolving the current SDK's client-creation futures, fixed the issue. Seven launch attempts are preserved: four successful controllers, two SDK initialization failures, and one intentional failure after loading. The controller recipes remain in the local research project, rather than becoming application features.

The supplied credential was saved through the app's existing Environment setting. A stale process-level `TINKER_API_KEY` took precedence over that setting; starting the development app without that stale variable allowed it to use the saved credential. The connection then validated successfully. Keep credentials out of experiment code and logs.

Pricing references: [model rates](https://tinker-docs.thinkingmachines.ai/tinker/models/models_and_pricing/) and [checkpoint storage](https://tinker-docs.thinkingmachines.ai/administration/checkpoint-storage-pricing/).

## Qwen 27B math test

A second live test on January 1, 2027 started with: “Train Qwen 27B on a math dataset and see how it does. Use Tinker and keep this test under $1.” The native Codex orchestrator chose `Qwen/Qwen3.8-27B`, rank-8 LoRA, 128 GSM8K training examples and 32 separate test problems. It wrote the controller, checked the budget and ran 16 SFT updates through the app.

A follow-up explicitly requested the rest of the lab loop. Two workers then ran four-update continuations in parallel, using the same 32 additional training examples with different learning rates. The orchestrator compared their reports, selected the gentle continuation, and created a fourth experiment from the original checkpoint after both newer branches had finished. Each continuation restored the original weights and optimizer into a distinct Tinker training client. The original checkpoint and all lower-scoring branches remained available.

| Candidate | Correct on the same 32 GSM8K test problems | Estimated token cost |
| --- | ---: | ---: |
| Base model | 32/32 | Included in the original run |
| Original SFT run | 31/32 | $0.170597094 |
| Gentle continuation | 32/32 | $0.042891529 |
| Stronger continuation | 31/32 | $0.043399029 |
| Return to the original checkpoint | 32/32 | $0.042930029 |

All four runs completed successfully: 28 optimizer steps and about **$0.30** in training and evaluation tokens. This is an estimate from recorded token counts and published prices, not a settled invoice. The four training states and four sampler checkpoints were verified through Tinker's API with no expiry. Together they occupy about 3.86 GB, or about **$0.40/month** at the published paid storage rate. No checkpoint was deleted. The best saved result matched the base model on this small test; this does not establish improved math capability or validate GRPO or OPSD recipes.

The test needed a credential intervention: shell startup loaded a stale Tinker key, so the already-valid app key was supplied through the project's secure credential form. Worker metadata checks encountered the same shell conflict; the orchestrator performed those checks with its working credential. The initial short request also needed the explicit follow-up to exercise parallel experiments and backtracking. After that, run-completion events and worker reports advanced the sequence without further steering, despite continuous research being disabled. This verifies the bounded execution loop, not unattended open-ended research from the initial sentence alone.

Independent checks recomputed scores from raw responses and costs from token counts, confirmed that the worker runs overlapped, and checked each continuation's checkpoint reference and source commit against the original run. Remote checkpoint metadata confirmed all eight saved files. The browser showed all four experiments completed, the selected checkpoint, and the retained branches; all agents were idle at the end.

## Prompt design and credential propagation

The prompt uses the local Qualia reference's separation of goals, context, workflow, delegation and evidence. It adapts those responsibilities to OpenResearch's existing tools rather than copying Qualia's tool names or output schema. The full lab prompt is delivered even before a lab is initialized, so the first turn receives the workflow and retention rules. Previously the detailed prompt was gated on an existing lab and could not guide a new chat's first turn. The general prompt routes training goals to those rules without conflicting delegation-consent or fresh-reviewer instructions. Workers receive a bounded experiment assignment; the orchestrator owns comparison, selection and the next round.

A live attempt still launched both initial experiments in the main chat: its saved plan cited the coding agent's restriction on proactive delegation. The existing experiment skill now explicitly requires workers for the lab workflow, and the Tinker guide directs agents to read it before launching. The launch check makes this division of work concrete instead of relying only on prompt wording. Methods, controller code, comparison criteria and checkpoint choices remain agent decisions.

The design follows several published references:

- [OpenAI's GPT-5 prompting guide](https://developers.openai.com/cookbook/examples/gpt-5/gpt-5_prompting_guide): make persistence, stopping conditions and decision boundaries explicit. This older model-specific guide is a design reference, not evidence of performance on the current agent.
- [Anthropic's context engineering guidance](https://www.anthropic.com/research/effective-context-engineering-for-ai-agents): give concrete behavioral guidance without encoding a brittle training algorithm in the prompt.
- [Anthropic's multi-agent research system](https://www.anthropic.com/research/multi-agent-research-system) and its [lead](https://github.com/anthropics/claude-cookbooks/blob/main/patterns/agents/prompts/research_lead_agent.md) and [worker](https://github.com/anthropics/claude-cookbooks/blob/main/patterns/agents/prompts/research_subagent.md) reference prompts: define ownership, useful delegation briefs and bounded effort; assess observed outcomes rather than trusting prompt wording.
- [Anthropic's long-running agent harness](https://www.anthropic.com/research/effective-harnesses-for-long-running-agents): persist the plan and next actions so a later turn can resume the work and verify the actual end state.

The credential fix reuses the existing per-chat shell hooks. Saved variables admitted into an agent's environment are also written to its private shell environment file at startup. Zsh reapplies that file after user startup files, so an old key in a personal startup file cannot replace the key OpenResearch supplied. Bash uses the existing `BASH_ENV` hook. This preserves existing process/project/global precedence and harness-specific exclusions; it does not modify personal shell files or agent configuration. Values explicitly set in the process that launches OpenResearch still take precedence over saved settings.

No scheduler, durable state schema, recipe registry or runtime dependency was added. The research plan is an agent-written artifact, and the existing run notifications and worker reports drive progress. A prompt improves behavior but is not an enforced spending cap or proof that every future request will follow the plan.

## One-prompt Qwen validation

This historical test used a prompt that required parallel experiments, a continuation and an earlier-checkpoint alternative. Its success demonstrates execution of that prescribed workflow, not an independent decision to backtrack. The orchestrator planned the earlier-baseline alternative before observing results; the seed controller already supported both full-solution and answer-only SFT. Those mandatory sequence and worker-count instructions have since been removed.

The fresh acceptance test on January 1, 2027 used one human message: “Train Qwen 27B on a math dataset and see how it does. Use Tinker and keep this test under $0.65.” The project reused the previous agent-written controller, dependency lock and frozen GSM8K data, but had no lab state, experiment history or research plan. The agent chose its hypotheses and settings. No credential form, follow-up request or manual training-code correction was needed.

The native Codex orchestrator evaluated Qwen3.8-27B, created two workers in separate worktrees, and had them launch independent SFT experiments in parallel. Each trained on the same 48 examples for 12 updates, with learning rates of 1e-4 and 3e-4. The orchestrator selected the first result, then reused both workers: one restored its weights and optimizer and trained on 48 new examples; the other returned to the earlier baseline checkpoint and tried answer-only SFT. Both follow-ups were created after the initial comparisons finished. All five runs completed and all five training states were registered. The worse branches remain visible.

| Candidate | Correct out of 24 | Full-solution answer NLL | Estimated model compute |
| --- | ---: | ---: | ---: |
| Baseline | 19 | 0.762939 | $0.047058 |
| SFT, 1e-4 | 24 | 0.432717 | $0.064470 |
| SFT, 3e-4 | 23 | 0.420171 | $0.063756 |
| Continuation from selected SFT | 24 | 0.419804 | $0.065638 |
| Answer-only branch from earlier baseline | 9 | 0.676909 | $0.040937 |

The orchestrator selected the continuation using the stated likelihood tie-breaker. The baseline's five misses were truncated by the 384-token output limit; this small, repeatedly consulted development set demonstrates better completion under that limit, not general math improvement. Answer-only training sharply reduced accuracy. Its full-solution NLL also measures a different response style from its training target. GRPO and OPSD recipes were not tested.

Independent verification confirmed exactly one human prompt, two worker owners, overlapping initial runs, 48 optimizer steps, matching evaluation populations, checkpoint restoration in the actual logs, and source-commit ancestry for all four branches. It recomputed scores from raw responses and costs from recorded token counts. The orchestrator finished its report and all three agents became idle without another human message.

The five-run compute estimate is **$0.281859577**. Tinker's billing query had not returned matching events, so this is not a settled charge. Direct checkpoint queries confirmed ten retained files across five distinct Tinker training clients, correct run ownership and no expiry. They occupy 1,899,923,461 bytes, about **$0.18/month** at the paid storage rate.

During diagnosis, two preflight chats were stopped before model calls. A separate three-run attempt was stopped after it revealed that the orchestrator owned both training experiments itself. Its completed runs and checkpoints are retained; their compute estimate is $0.202431512 and storage about $0.11/month. Including that attempt, this fix's live validation totals about **$0.48 in compute** and **$0.28/month in retained storage**.

Nine focused browser checks cover credential propagation, existing agent credential exclusions, first-turn prompt delivery, worker ownership, checkpoint lineage, failed branches, restart recovery and Stop. The parallel-worker fixture explicitly waits for launch acknowledgements before releasing its controllers, so intermediate reports cannot race the final reports. Rust lint, formatting, TypeScript checks and repository lint also passed.

One existing display issue remains: some direct worker messages appear under a “You” heading, alongside a “from [worker]” label. Their stored sender metadata identifies them as worker messages; they are not additional human instructions.

## Decisions without a prescribed sequence

The current prompt describes the goal, evidence, ownership and spending limits rather than a required series of experiments. It asks the orchestrator to explain the hypothesis and useful comparison before spending, then revise provisional plans from observed results. The number of experiments, their methods, parallelism, starting checkpoints and the decision to stop belong to the agent. Checkpoint branching, worker ownership and existing run events are unchanged; no scheduler or state schema was added.

A new test started from an empty Git repository with the same simple Qwen math request and a $0.65 compute limit. No controller, dataset, prior results or research plan was copied into it. The delivered first-turn prompt was checked for the new decision rules. The orchestrator chose one worker and a single SFT hypothesis, 128 GSM8K training examples, and a fixed 64-question paired evaluation. It increased the output allowance from 384 to 768 before measuring results, to reduce truncation while staying under a $0.451906293 worst-case compute estimate.

The first controller completed its baseline and all 16 training updates, then failed when it tried to run `orx lab record` through the limited controller-side CLI. The saved training checkpoint survived. The orchestrator read the failure evidence, had the worker register the checkpoint from its agent shell, and created a new experiment from that exact state. It reviewed and launched an evaluation-only recovery with the same worker, reusing the baseline, frozen evaluation and prior spending ledger. No human follow-up or manual recipe correction was supplied. This recovery branch was chosen after an actual failure, not specified in the initial plan.

The recovery saved all 64 post-training answers and the comparison, then exited with an error because its final `ServiceClient.close()` call omitted the required `status` argument. The orchestrator inspected the completed artifacts and chose not to repeat paid work for that cleanup failure. Both runs remain marked failed; neither status was relabeled as successful. The source cleanup call still needs correction before reusing that research controller.

The measured result was 63/64 before training and 64/64 after, with one win and no regressions. The baseline had already derived the correct answer on its missed question but hit the output limit before the required final-answer line. The orchestrator provisionally selected the trained state for this fixed protocol, explicitly declined a claim of broader math improvement, and chose to stop. Estimated combined model compute was **$0.187974609**, with a maximum reservation of $0.451906293. Provider billing was still unconfirmed. The state and sampler occupy 933,753,511 bytes, approximately **$0.09/month** at the paid storage rate, with no expiry.

This test demonstrates an independently chosen initial experiment, an unplanned recovery branch after observed failure, and a selection/stopping decision based on the resulting comparison. It does not demonstrate rejecting an underperforming trained lineage and returning to an older, better checkpoint. The recovery resumed the latest saved state. The earlier tests cover the mechanics of returning to older checkpoints, but a spontaneous performance-driven backtrack remains unobserved. The controller failures also mean this was not a clean two-run success.

Independent audit confirmed one human prompt, an initially empty repository, one worker, 16 optimizer updates, and no repeated training during recovery. It reproduced the seeded data selection, matched the downloaded dataset bytes to the pinned official files, recomputed correctness and costs from saved outputs, checked unchanged evaluation functions/data across recovery, verified the source-commit and checkpoint branch lineage, and queried both remote checkpoint objects. The selected checkpoint and final report were visible in the browser; both agents were idle. `pnpm lint` and all three `tinker-lab.spec.ts` browser tests passed for this prompt change. The fixture tests establish application behavior, not independent research judgment.

## Stopping and evaluation integrity

The one-experiment pilot stopped because the agent interpreted the request as a completed bounded comparison, not because it had exhausted its budget. Its stopping rule was too permissive for sustained research. The current instructions require useful follow-up hypotheses while evidence and budget justify them, without prescribing an experiment count, method order or mandatory backtrack. A recovery is execution repair and does not count as a new research hypothesis.

The agent may stop when the user stops or narrows the task, when the stated goal is confirmed on fresh evidence, when the remaining budget cannot support a meaningful experiment and fair comparison, or when accumulated results give a concrete reason that the strongest remaining alternatives are unlikely to help. It must explain those alternatives and costs before stopping for low expected value. Unused maximum token reservations are distinguished from verified completed costs; uncertain charges remain reserved. User Stop and the existing continuous-research setting remain authoritative. Spending limits are still agent instructions, not an application-enforced meter.

The latest pilot showed no evidence of post-result score manipulation. Its source and executed checks verified dataset hashes, disjoint splits, complete training labels and prompt masking before launch. Recovery preserved the data, evaluation functions, decoding limits and trained weights. Independent checks matched the dataset to its pinned official source, reproduced selection, and recomputed all scores. Comparing the 128 training and 64 evaluation questions found no exact, normalized or number-normalized template duplicates, and no lexical near-duplicate candidates at the audit's 0.85 similarity threshold. These checks do not prove semantic independence or exclude base-model pretraining exposure. The controller never trained on the held-out questions or appended reference answers to their prompts. These observations are specific to the audited run, not a guarantee against arbitrary agent code.

The evaluation was nevertheless available to the agents and used for checkpoint selection, so it is development evidence, not an independently held-out final benchmark. The prompt now requires freezing the comparison before measurement, checking exact/normalized overlap and relevant near-duplicates, excluding evaluation material from training/rewards/few-shot examples, and reserving fresh confirmation data before a final improvement claim. Reading confirmation outcomes to tune another candidate consumes that holdout; subsequent claims need fresh confirmation. Real evaluation bugs require preserving old results and comparing all candidates under the corrected protocol. These are auditable agent procedures; the app does not isolate a sealed evaluator from the agents' filesystem access.

### Continued live research under the original cap

With the revised instructions loaded, the same project received one follow-up: “Keep researching ways to improve this model's math ability. Keep the original total Tinker compute cap of $0.65, including all previous runs.” No method, dataset, worker count or checkpoint sequence was supplied. This was a continuation of the previous test, not another fresh single-prompt test.

The orchestrator reused its worker and chose a harder diagnostic probe before deciding on more training. Run `128d0060-4a08-4354-b3da-30bb4dae9c0e` evaluated the selected checkpoint on 16 frozen, stratified level-4/5 integer-answer questions from pinned HuggingFaceH4/MATH-500 data. It scored 8/16 and exposed mathematical errors beyond the original GSM8K saturation. This is a new population, not directly comparable to the GSM8K percentage. The controller exited successfully after correcting the earlier cleanup mistake.

After reviewing the actual errors, the orchestrator created a checkpoint-derived experiment using 24 original worked skill exercises, six optimizer updates, and a lower learning rate. Run `f1726b70-abc6-4e08-9aa8-35ce9bf6cda1` restored the exact earlier state and completed successfully. The generator used exact arithmetic and enumeration to check the exercises; these were structurally different tasks targeting broad weaknesses, not copies or numerical rewrites of evaluation questions. Training and comparison choices were frozen before measuring four newly selected confirmation questions. Those four are a procedural holdout, not an access-isolated evaluator.

| Comparison | Earlier checkpoint | New candidate |
| --- | ---: | ---: |
| Adaptive development questions | 8/16 | 6/16 |
| Fresh confirmation questions | 4/4 | 2/4 |
| Small GSM8K retention check | 4/4 | 4/4 |

The orchestrator rejected the candidate, explicitly retained the earlier checkpoint and preserved the worse state as a visible negative branch. It stopped because the remaining conservative allowance could not fund another useful training experiment and matched comparison. The measured regression is evidence against selecting this candidate, not a broad statistical claim from such small samples. No general improvement was established. This demonstrates a result-driven follow-up and rejection of a worse candidate; it still does not demonstrate launching a new experiment from an older state after that rejection.

Independent audit matched the probe bytes to the pinned public source, reproduced both probe and fresh-question selection, checked training/evaluation overlap, compared executed files with their recorded commits, recomputed every new score and paired win/loss count, and verified the exact checkpoint branch. It found no normalized or number-normalized template overlap; lexical near-duplicate checks on the new development/confirmation pairs found no candidates at 0.85 similarity. These checks do not exclude all semantic overlap or public-benchmark pretraining exposure. Remote queries confirmed all four retained checkpoint objects, run ownership and absent expiry. The new measurements used unchanged grading, prompts and decoding limits across each comparison. There were two actual user prompts in the complete history; worker messages were not counted as user steering.

Across all four runs, estimated compute was $0.244092515 and conservative maximum reservations were $0.624788171 of the original $0.65 cap. Provider billing remained unconfirmed, so unused reservations were not released. The two old controller failures remain recorded; the two new controllers exited zero. Four retained objects total 1,867,507,004 bytes, roughly $0.18/month at the reported storage rate, billed separately. The orchestrator's continuous-research start/stop commands reported that the setting was off; run and worker events still carried this bounded assignment to completion. Lint and all three relevant browser tests passed with the new instructions.


## Durable goal-loop validation

A separate local Codex smoke test used one user request to evaluate a numeric-answer parser, save a decision, yield, resume automatically, freeze its candidate and evaluation protocol, run confirmation, reopen its report and complete the goal. Three local runs finished. Independently recomputed confirmation scores were 4/12 for the original and 12/12 for the candidate, with unchanged evaluation files. Shared templates limit this result to the supplied toy examples; it is a continuation test, not evidence of model training quality. No Tinker work was launched.

Browser regressions cover project/lab context injection, saved decisions, worker and run handoffs, restart recovery, user Stop, invalid completion and waiting decisions, and bounded recovery from repeated unchanged decisions. The goal panel was also checked in the native macOS webview.

![Completed local goal with its saved evidence and stop decision](images/research-goal-complete.jpg)
