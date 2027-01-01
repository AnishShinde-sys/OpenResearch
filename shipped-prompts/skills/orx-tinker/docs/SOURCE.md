# Where these files come from

The selection and layout follow the docs that
[TinkerBench](https://github.com/thinking-machines-lab/tinkerbench) gives its
agents (commit `ecfd46f`, `environment/docs`). None of its tasks, data or
graders are here.

- `cookbook/`: [tinker-cookbook](https://github.com/thinking-machines-lab/tinker-cookbook)
  at `v0.9.0`, Apache-2.0. Its Markdown files, without the contributor, test and
  `lore` pages. The tutorials were converted from `.py` to `.md`, and each
  `skills/*/SKILL.md` was renamed to `README.md` so agents don't load it as a
  separate skill.
- `sdk/`: [tinker](https://github.com/thinking-machines-lab/tinker) 0.43.0 at
  commit `6343d53`, Apache-2.0. Its API pages.

TinkerBench itself uses Cookbook 0.5.7. Update these files together with the
Cookbook version in `crates/compute/src/jobs/tinker.rs`.
