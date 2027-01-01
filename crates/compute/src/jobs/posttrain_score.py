import asyncio
import copy
import dataclasses
import importlib
import json
import logging
import os
import random
from pathlib import Path

import tinker
from tinker.types import ParsedCheckpointTinkerPath

from tinker_cookbook.eval.benchmarks import REGISTRY, BenchmarkConfig, run_benchmark
from tinker_cookbook.eval.benchmarks._common import (
    limit_dataset,
    load_benchmark_dataset,
    make_example_id,
)
from tinker_cookbook.eval.benchmarks.gsm8k import GSM8KBenchmarkBuilder, GSM8KMessageEnv
from tinker_cookbook.model_info import get_default_renderer
from tinker_cookbook.rl.message_env import EnvFromMessageEnv

RESERVED_ROWS = 500
QUESTION_SUFFIX = " Write your answer in \\boxed{} format."
SPLITS = ("picking", "final")
GSM8K = "gsm8k-v1"
PICKING_ROWS = 500
FINAL_ROWS = 2000


class Gsm8kSplit(GSM8KBenchmarkBuilder):
    def __init__(self, split):
        self.split = split

    def make_envs(self, renderer, config):
        source = "train" if self.split == "picking" else "test"
        rows = load_benchmark_dataset("openai/gsm8k", name="main", split=source)
        if self.split == "picking":
            rows = rows.select(range(len(rows) - RESERVED_ROWS, len(rows)))
        return [
            EnvFromMessageEnv(
                renderer=renderer,
                message_env=GSM8KMessageEnv(
                    row["question"] + QUESTION_SUFFIX,
                    row["answer"].split("####")[-1].strip(),
                    example_id=make_example_id("gsm8k", row["question"]),
                ),
                failed_parse_reward=0.0,
                context_overflow_reward=0.0,
            )
            for row in limit_dataset(rows, config.max_examples)
        ]


def load_suite(name, split):
    if name == GSM8K:
        return Gsm8kSplit(split), ""
    importlib.import_module(f"tinker_cookbook.eval.benchmarks.{name}")
    benchmark = copy.copy(REGISTRY[name])
    all_envs = benchmark.make_envs

    def split_envs(renderer, config):
        envs = list(all_envs(renderer, dataclasses.replace(config, max_examples=None)))
        random.Random(0).shuffle(envs)
        size = min(PICKING_ROWS, len(envs) // 2)
        part = envs[:size] if split == "picking" else envs[size : size + FINAL_ROWS]
        return part[: config.max_examples]

    benchmark.make_envs = split_envs
    return benchmark, None


def require_state_path(path):
    if ParsedCheckpointTinkerPath.from_tinker_path(path).checkpoint_type != "training":
        raise SystemExit(f"{path} is not a resumable checkpoint (tinker://.../weights/...).")
    return path


def read_checkpoints():
    path = Path(os.environ["ORX_POSTTRAIN_CHECKPOINTS"])
    if not path.exists():
        raise SystemExit("Training finished without writing ORX_POSTTRAIN_CHECKPOINTS.")
    saved = [
        {"id": item["id"], "statePath": require_state_path(item["statePath"])}
        for item in json.loads(path.read_text())
    ]
    ids = [item["id"] for item in saved]
    if not ids or len(set(ids)) != len(ids) or not all(isinstance(i, str) and i for i in ids):
        raise SystemExit("Checkpoints need at least one entry, each with its own id.")
    return saved


async def score(service, base_model, state_path, benchmark, config):
    if state_path:
        training = await service.create_training_client_from_state(
            state_path, base_model=base_model
        )
        sampler = await training.save_weights_and_get_sampling_client()
    else:
        sampler = await service.create_sampling_client(base_model=base_model)
    result = await run_benchmark(benchmark, sampler, get_default_renderer(base_model), config)
    label = state_path or base_model
    if result.num_errors or not result.num_examples:
        raise SystemExit(
            f"Could not score {label}: {result.num_errors} of {result.num_examples} answers failed."
        )
    print(
        f"{label}: {result.num_correct}/{result.num_examples} correct, "
        f"{result.num_truncated} cut off at {config.max_tokens} tokens",
        flush=True,
    )
    return result.score


async def main():
    logging.basicConfig(level=logging.INFO)
    logging.getLogger("httpx").setLevel(logging.WARNING)
    model = json.loads(os.environ["ORX_POSTTRAIN_INPUT"])
    suite = json.loads(os.environ["ORX_POSTTRAIN_PLAN"]).get("evaluationSuite")
    split = os.environ["ORX_POSTTRAIN_SPLIT"]
    if split not in SPLITS:
        raise SystemExit(f"Unknown split {split!r}. Supported: {', '.join(SPLITS)}.")
    base_model, start = model["baseModel"], model.get("checkpointPath")
    if start:
        require_state_path(start)
    elif model.get("checkpointId"):
        raise SystemExit("The input names a checkpoint but has no checkpointPath to load.")
    checkpoints = read_checkpoints() if split == "picking" else []
    examples = os.environ.get("ORX_POSTTRAIN_EXAMPLES")
    benchmark, system_prompt = load_suite(suite, split)
    config = BenchmarkConfig(
        max_examples=int(examples) if examples else None,
        temperature=0.0,
        max_tokens=8192,
        timeout_seconds=3600,
        system_prompt=system_prompt,
    )

    with tinker.ServiceClient(user_metadata={"recipe_name": "openresearch_score"}) as service:
        input_score = await score(service, base_model, start, benchmark, config)
        for item in checkpoints:
            item["score"] = await score(
                service, base_model, item["statePath"], benchmark, config
            )

    output = Path(os.environ["ORX_POSTTRAIN_RESULT"])
    partial = output.with_name(output.name + ".part")
    partial.write_text(
        json.dumps(
            {
                "evaluationSuite": suite,
                "split": split,
                "inputScore": input_score,
                "checkpoints": checkpoints,
            }
        )
    )
    partial.replace(output)


if __name__ == "__main__":
    asyncio.run(main())
