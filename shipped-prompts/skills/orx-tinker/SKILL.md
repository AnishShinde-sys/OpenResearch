---
name: orx-tinker
description: "Tinker and Tinker Cookbook documentation. Use before training, sampling or evaluating a model with Tinker: SFT, RL, DPO, distillation, losses, renderers, checkpoints, models and errors."
---

Tinker's own docs are in `docs/` beside this file. Read them instead of
working from memory: the SDK and the Cookbook change often. They match
`tinker==0.43.0` and `tinker-cookbook==0.9.0`. From a shell,
`orx skill tinker/docs/cookbook/README.md` prints any one of them.

Write the training code yourself. There is no house script, method or
settings list to follow.

| For | Read |
| --- | --- |
| How to run post-training research, and which method to try | `docs/cookbook/skills/research/README.md` and its `references/` |
| Inkling models, before any Inkling code | `docs/cookbook/skills/inkling/README.md` |
| Slow, hanging or wrong runs, and error messages | `docs/cookbook/skills/debug/README.md` |
| Step-by-step tutorials, from a first call to RLHF | `docs/cookbook/tutorials/` |
| Working recipes to adapt: chat SFT, math and code RL, DPO, distillation, tool use | `docs/cookbook/tinker_cookbook/recipes/README.md` |
| Ready-made evaluations | `docs/cookbook/tinker_cookbook/eval/README.md` |
| The exact SDK calls and types | `docs/sdk/docs/api/` |

The recipe READMEs describe code that ships in the `tinker_cookbook` package.
Install the package and read the source next to them:

```sh
uv venv && uv pip install 'tinker-cookbook==0.9.0'
```

Model names in the examples may be retired. Ask Tinker which models it serves
(`ServiceClient.get_server_capabilities`) before choosing one. Use a paid model
only when the researcher has agreed to it.

`TINKER_API_KEY` comes from the environment. Never print or commit it.
Read `orx-compute/references/tinker.md` before launching, and
`orx-experiment-runs/references/post-training.md` when the experiment has a
post-training plan.
