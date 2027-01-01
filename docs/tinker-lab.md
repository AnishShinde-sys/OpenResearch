# Local Tinker lab

Open a project, choose your coding agent, and give the chat a goal, a base model available in Tinker, and a small compute budget. The agent saves that chat as the project's orchestrator. Opening the project again returns to it.

Enable **Let agents keep researching between messages** in Settings for unattended rounds. Stop pauses the existing research loop. Workers and run controls use OpenResearch's existing behavior.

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
