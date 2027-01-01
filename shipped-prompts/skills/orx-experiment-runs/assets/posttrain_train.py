# /// script
# requires-python = "==3.12.*"
# dependencies = ["tinker-cookbook[math-rl]==0.9.0"]
# ///
import asyncio
import json
import math
import os
import re
import tempfile
from pathlib import Path

import chz
import datasets
import tinker
from tinker.types import ParsedCheckpointTinkerPath

from tinker_cookbook.checkpoint_utils import load_checkpoints_file
from tinker_cookbook.model_info import get_default_renderer
from tinker_cookbook.recipes.math_rl.math_env import (
    Gsm8kDataset,
    Gsm8kDatasetBuilder,
    MathEnv,
    extract_gsm8k_final_answer,
)
from tinker_cookbook.rl import train as rl_train
from tinker_cookbook.rl.rollout_settings import with_default_rollout_settings
from tinker_cookbook.rl.rollout_strategy import RetryOnFailure
from tinker_cookbook.supervised import train as sl_train
from tinker_cookbook.supervised.data import SupervisedDatasetFromHFDataset, conversation_to_datums
from tinker_cookbook.supervised.types import ChatDatasetBuilder, ChatDatasetBuilderCommonConfig

RESERVED_ROWS = 500
DEFAULTS = {
    "sft": {
        "learningRate": 1e-4,
        "maxSteps": 50,
        "batchSize": 32,
        "loraRank": 32,
        "maxTokens": 1024,
    },
    "grpo": {
        "learningRate": 4e-5,
        "maxSteps": 20,
        "batchSize": 16,
        "groupSize": 8,
        "loraRank": 32,
        "maxTokens": 2048,
    },
}


def training_rows(seed):
    rows = datasets.load_dataset("openai/gsm8k", name="main", split="train")
    return rows.select(range(len(rows) - RESERVED_ROWS)).shuffle(seed=seed)


def worked_solution(row):
    solution = re.sub(r"<<.*?>>", "", row["answer"].split("####")[0]).strip()
    return [
        {"role": "user", "content": row["question"] + MathEnv.question_suffix()},
        {
            "role": "assistant",
            "content": f"{solution}\n\n\\boxed{{{extract_gsm8k_final_answer(row['answer'])}}}",
        },
    ]


@chz.chz
class SolutionsBuilder(ChatDatasetBuilder):
    seed: int

    def __call__(self):
        def to_datums(row):
            return conversation_to_datums(
                worked_solution(row), self.renderer, self.common_config.max_length
            )

        rows = training_rows(self.seed)
        batch_size = self.common_config.batch_size
        return SupervisedDatasetFromHFDataset(rows, batch_size, flatmap_fn=to_datums), None


@chz.chz
class ProblemsBuilder(Gsm8kDatasetBuilder):
    async def __call__(self):
        dataset = Gsm8kDataset(
            self.batch_size, self.group_size, self.renderer, self.convo_prefix, seed=self.seed
        )
        dataset.ds = training_rows(self.seed)
        return with_default_rollout_settings(dataset, strategy=RetryOnFailure()), None


def read_settings(method, given):
    if method not in DEFAULTS:
        raise SystemExit(f"Unknown method {method!r}. Supported: {', '.join(DEFAULTS)}.")
    defaults = DEFAULTS[method]
    unknown = sorted(set(given) - set(defaults))
    if unknown:
        raise SystemExit(
            f"Unknown {method} settings: {', '.join(unknown)}. Supported: {', '.join(defaults)}."
        )
    for key, value in given.items():
        kinds = (int, float) if key == "learningRate" else int
        if isinstance(value, bool) or not isinstance(value, kinds) or value <= 0:
            raise SystemExit(f"{key} must be a positive number, whole unless it is learningRate.")
    settings = {**defaults, **given}
    if settings.get("groupSize", 2) < 2:
        raise SystemExit("groupSize must be at least 2, because rewards are compared in a group.")
    return settings


def check_input_checkpoint(path, base_model, given_rank):
    if ParsedCheckpointTinkerPath.from_tinker_path(path).checkpoint_type != "training":
        raise SystemExit(f"{path} is not a resumable checkpoint (tinker://.../weights/...).")
    with tinker.ServiceClient() as service:
        info = service.create_rest_client().get_weights_info_by_tinker_path(path).result()
    if info.base_model != base_model:
        raise SystemExit(f"{path} belongs to {info.base_model}, not this run's {base_model}.")
    if given_rank and info.lora_rank and given_rank != info.lora_rank:
        raise SystemExit(
            f"loraRank is {given_rank}, but {path} has rank {info.lora_rank}. "
            "A checkpoint keeps its rank; remove loraRank or set it to match."
        )
    return info.lora_rank


def main():
    model = json.loads(os.environ["ORX_POSTTRAIN_INPUT"])
    run = json.loads(os.environ["ORX_POSTTRAIN_RUN"])
    given = json.loads(os.environ["ORX_POSTTRAIN_CONFIG"])
    output = Path(os.environ["ORX_POSTTRAIN_CHECKPOINTS"]).absolute()
    method, seed, base_model = run["method"], run["seed"], model["baseModel"]
    settings = read_settings(method, given)
    start = model.get("checkpointPath")
    if model.get("checkpointId") and not start:
        raise SystemExit("The input names a checkpoint but has no checkpointPath to load.")
    if start:
        rank = check_input_checkpoint(start, base_model, given.get("loraRank"))
        settings["loraRank"] = rank or settings["loraRank"]

    log_path = tempfile.mkdtemp(prefix="training-", dir=output.parent)
    renderer = get_default_renderer(base_model)
    batch_size, max_steps = settings["batchSize"], settings["maxSteps"]
    row_count = len(training_rows(seed))
    if batch_size > row_count:
        raise SystemExit(f"batchSize must be at most {row_count}, the number of training rows.")
    shared = {
        "log_path": log_path,
        "model_name": base_model,
        "recipe_name": f"openresearch_{method}",
        "session_name": os.environ.get("ORX_RUN_ID"),
        "load_checkpoint_path": start,
        "learning_rate": settings["learningRate"],
        "lora_rank": settings["loraRank"],
        "max_steps": max_steps,
        "num_epochs": math.ceil(max_steps / (row_count // batch_size)),
        "save_every": 0,
        "eval_every": 0,
        "ttl_seconds": None,
    }
    print(f"Training {base_model} with {method}, seed {seed}, settings {settings}", flush=True)
    if method == "sft":
        common = ChatDatasetBuilderCommonConfig(
            renderer=renderer, max_length=settings["maxTokens"], batch_size=batch_size
        )
        builder = SolutionsBuilder(common_config=common, seed=seed)
        asyncio.run(sl_train.main(sl_train.Config(dataset_builder=builder, **shared)))
    else:
        builder = ProblemsBuilder(
            batch_size=batch_size,
            group_size=settings["groupSize"],
            renderer=renderer,
            convo_prefix=None,
            seed=seed,
        )
        config = rl_train.Config(
            dataset_builder=builder,
            max_tokens=settings["maxTokens"],
            catch_group_errors=False,
            **shared,
        )
        asyncio.run(rl_train.main(config))

    saved = [
        {"id": record.name, "statePath": record.state_path}
        for record in load_checkpoints_file(log_path)
        if record.state_path
    ]
    if not saved or saved[-1]["id"] != "final":
        raise SystemExit("Training ended without saving a final checkpoint.")
    partial = output.with_name(output.name + ".part")
    partial.write_text(json.dumps(saved))
    partial.replace(output)


if __name__ == "__main__":
    main()
