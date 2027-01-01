use crate::db::{schema::post_training_experiments as experiments, RunsDb};
use compute::jobs::huggingface::parse_timeout;
use diesel::prelude::*;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use store::{LocalExperiment, LocalProject, Store};
use system::error::{anyhow, bail, Context, Result};

const DEFAULT_TIME_LIMIT: &str = "4h";

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub enum ModelInput {
    Base {
        model: String,
    },
    Checkpoint {
        experiment: String,
        run: Option<String>,
        checkpoint: Option<String>,
    },
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TrainingRequest {
    pub goal: String,
    pub input: ModelInput,
    pub method: Option<String>,
    pub note: Option<String>,
    pub time_limit: Option<String>,
    pub test: Option<String>,
    pub test_code: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ExperimentPlan {
    pub goal: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub method: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_limit: Option<String>,
    #[serde(
        default,
        alias = "evaluationSuite",
        skip_serializing_if = "Option::is_none"
    )]
    pub test: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ModelSource {
    pub base_model: String,
    pub checkpoint_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checkpoint_path: Option<String>,
    pub source_experiment_id: Option<String>,
    pub source_run_id: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SavedCheckpoint {
    pub id: String,
    pub state_path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub score: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct RunResult {
    #[serde(
        default,
        alias = "evaluationSuite",
        skip_serializing_if = "Option::is_none"
    )]
    pub test: Option<String>,
    pub split: Split,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub input_score: Option<f64>,
    pub checkpoints: Vec<SavedCheckpoint>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum Split {
    Picking,
    Final,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Pick {
    pub run_id: String,
    pub checkpoint_id: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct FinalTest {
    pub run_id: String,
    pub picked: Pick,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub score: Option<f64>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct TrainingRun {
    pub run_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<RunResult>,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Experiment {
    pub experiment_id: String,
    pub orchestrator_chat_id: String,
    pub worker_chat_id: Option<String>,
    pub plan: ExperimentPlan,
    pub input: ModelSource,
    pub base_commit: String,
    pub runs: Vec<TrainingRun>,
    pub selected_run_id: Option<String>,
    pub output_checkpoint_id: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub earlier_picks: Vec<Pick>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub final_test: Option<FinalTest>,
}

impl Experiment {
    pub fn picked(&self) -> Option<Pick> {
        Some(Pick {
            run_id: self.selected_run_id.clone()?,
            checkpoint_id: self.output_checkpoint_id.clone(),
        })
    }

    fn checkpoint(&self, run_id: &str, id: Option<&str>) -> Result<&SavedCheckpoint> {
        let saved = self
            .runs
            .iter()
            .find(|run| run.run_id == run_id)
            .and_then(|run| run.result.as_ref())
            .map_or(&[][..], |result| &result.checkpoints);
        match id {
            Some(id) => saved
                .iter()
                .find(|saved| saved.id == id)
                .ok_or_else(|| anyhow!("Run {run_id} saved no checkpoint named {id}.")),
            None => saved
                .last()
                .ok_or_else(|| anyhow!("Run {run_id} saved no checkpoint.")),
        }
    }

    pub fn source(&self, pick: &Pick) -> Result<ModelSource> {
        let saved = self.checkpoint(&pick.run_id, pick.checkpoint_id.as_deref())?;
        Ok(ModelSource {
            base_model: self.input.base_model.clone(),
            checkpoint_id: Some(saved.id.clone()),
            checkpoint_path: Some(saved.state_path.clone()),
            source_experiment_id: Some(self.experiment_id.clone()),
            source_run_id: Some(pick.run_id.clone()),
        })
    }

    fn pick_or_only(&self) -> Result<Pick> {
        if let Some(pick) = self.picked() {
            return Ok(pick);
        }
        let saved: Vec<Pick> = self
            .runs
            .iter()
            .flat_map(|run| {
                let checkpoints = run.result.iter().flat_map(|result| &result.checkpoints);
                checkpoints.map(|saved| Pick {
                    run_id: run.run_id.clone(),
                    checkpoint_id: Some(saved.id.clone()),
                })
            })
            .collect();
        match saved.as_slice() {
            [] => bail!("Experiment {} has saved no checkpoint yet.", self.experiment_id),
            [only] => Ok(only.clone()),
            several => bail!(
                "Experiment {} saved several checkpoints. Name the run and checkpoint to start from: {}.",
                self.experiment_id,
                several
                    .iter()
                    .map(|pick| format!("{} of run {}", pick.checkpoint_id.as_deref().unwrap_or_default(), pick.run_id))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        }
    }
}

fn nonempty(value: &str, name: &str) -> Result<()> {
    if value.trim().is_empty() {
        bail!("A training experiment needs {name}.");
    }
    Ok(())
}

fn run_file(store: &Store, run_id: &str, name: &str) -> Result<Option<Vec<u8>>> {
    let path = store.data_dir().join("local-runs").join(run_id).join(name);
    match std::fs::read(&path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(error) => bail!("Could not read {}: {error}", path.display()),
    }
}

fn read_result(store: &Store, run_id: &str) -> Result<Option<RunResult>> {
    let Some(run) = RunsDb(store).get_run(run_id)? else {
        return Ok(None);
    };
    if run.status == "done" {
        return run_file(store, run_id, compute::jobs::tinker::RESULT_FILE)?
            .map(|bytes| serde_json::from_slice(&bytes))
            .transpose()
            .with_context(|| format!("Run {run_id}'s scores could not be read."));
    }
    if !crate::is_terminal_status(&run.status) {
        return Ok(None);
    }
    let saved = run_file(store, run_id, compute::jobs::tinker::CHECKPOINTS_FILE)?
        .and_then(|bytes| serde_json::from_slice::<Vec<SavedCheckpoint>>(&bytes).ok())
        .unwrap_or_default();
    Ok((!saved.is_empty()).then(|| RunResult {
        test: None,
        split: Split::Picking,
        input_score: None,
        checkpoints: saved
            .into_iter()
            .map(|saved| SavedCheckpoint {
                score: None,
                ..saved
            })
            .collect(),
    }))
}

fn load_results(store: &Store, record: &mut Experiment) -> Result<()> {
    for run in &mut record.runs {
        if run.result.is_none() {
            run.result = read_result(store, &run.run_id)?;
        }
    }
    if let Some(test) = &mut record.final_test {
        if test.score.is_none() {
            test.score = read_result(store, &test.run_id)?.and_then(|result| result.input_score);
        }
    }
    Ok(())
}

pub fn in_project(store: &Store, project: &str) -> Result<Vec<Experiment>> {
    crate::db::experiments(store, project)?
        .iter()
        .filter_map(|experiment| with_results(store, &experiment.id).transpose())
        .collect()
}

pub fn with_results(store: &Store, experiment: &str) -> Result<Option<Experiment>> {
    let mut record = get(store, experiment)?;
    if let Some(record) = &mut record {
        load_results(store, record)?;
    }
    Ok(record)
}

pub fn get(store: &Store, experiment: &str) -> Result<Option<Experiment>> {
    let json = experiments::table
        .find(experiment)
        .select(experiments::record_json)
        .first::<serde_json::Value>(&mut *store.conn())
        .optional()?;
    Ok(json.map(serde_json::from_value).transpose()?)
}

fn save(store: &Store, experiment: &Experiment) -> Result<()> {
    diesel::update(experiments::table.find(&experiment.experiment_id))
        .set(experiments::record_json.eq(serde_json::to_value(experiment)?))
        .execute(&mut *store.conn())?;
    RunsDb(store).mark_experiment_changed(&experiment.experiment_id)
}

pub fn worker_assignment(store: &Store, chat: &str) -> Result<Option<Experiment>> {
    use diesel::sqlite::expression::dsl::json_extract_string;
    let json = experiments::table
        .filter(json_extract_string(experiments::record_json, "$.workerChatId").eq(chat))
        .select(experiments::record_json)
        .first::<serde_json::Value>(&mut *store.conn())
        .optional()?;
    Ok(json.map(serde_json::from_value).transpose()?)
}

pub fn require_orchestrator(store: &Store, chat: Option<&str>) -> Result<()> {
    if let Some(chat) = chat {
        if worker_assignment(store, chat)?.is_some() {
            bail!("This worker has one experiment. Send its orchestrator what you found and what to try next.");
        }
    }
    Ok(())
}

fn training(store: &Store, experiment: &str, caller: Option<&str>) -> Result<Experiment> {
    require_orchestrator(store, caller)?;
    with_results(store, experiment)?
        .ok_or_else(|| anyhow!("This experiment does not train a model."))
}

fn store_test(store: &Store, name: &str, code: &str) -> Result<String> {
    let digest = Sha256::digest(code.as_bytes());
    let short: String = digest[..6]
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    let test = format!("{name}@{short}");
    let path = test_file(store, &test).ok_or_else(|| anyhow!("{name} is not a test name."))?;
    let folder = path
        .parent()
        .ok_or_else(|| anyhow!("{name} is not a test name."))?;
    std::fs::create_dir_all(folder)
        .and_then(|()| std::fs::write(&path, code))
        .with_context(|| format!("Could not save the test to {}.", path.display()))?;
    Ok(test)
}

pub fn test_file(store: &Store, test: &str) -> Option<std::path::PathBuf> {
    test.contains('@').then(|| {
        store
            .data_dir()
            .join("posttrain-tests")
            .join(format!("{test}.py"))
    })
}

fn choose_test(
    store: &Store,
    project: &str,
    request: &TrainingRequest,
    source: Option<&Experiment>,
) -> Result<Option<String>> {
    let Some(name) = request
        .test
        .as_deref()
        .map(str::trim)
        .filter(|name| !name.is_empty())
    else {
        if let Some(source) = source {
            return Ok(source.plan.test.clone());
        }
        let mut tests = in_project(store, project)?
            .into_iter()
            .filter_map(|record| record.plan.test)
            .collect::<Vec<_>>();
        tests.sort();
        tests.dedup();
        return match tests.as_slice() {
            [] => Ok(None),
            [only] => Ok(Some(only.clone())),
            several => bail!(
                "This project uses several tests. Name the one to score on: {}.",
                several.join(", ")
            ),
        };
    };
    if !name
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    {
        bail!(
            "A test's name can use letters, numbers, dots, dashes and underscores, not {name:?}."
        );
    }
    match &request.test_code {
        Some(code) => store_test(store, name, code).map(Some),
        None => Ok(Some(name.into())),
    }
}

pub struct Start {
    pub parent: Option<LocalExperiment>,
    pub record: Experiment,
}

pub fn prepare(
    store: &Store,
    project: &LocalProject,
    parent: Option<LocalExperiment>,
    baseline: bool,
    owner: &str,
    request: TrainingRequest,
) -> Result<Start> {
    nonempty(&request.goal, "a goal")?;
    if let Some(limit) = &request.time_limit {
        parse_timeout(limit)?;
    }
    let (source, input) = match &request.input {
        ModelInput::Base { model } => {
            nonempty(model, "a base model")?;
            let input = ModelSource {
                base_model: model.clone(),
                checkpoint_id: None,
                checkpoint_path: None,
                source_experiment_id: None,
                source_run_id: None,
            };
            (None, input)
        }
        ModelInput::Checkpoint {
            experiment,
            run,
            checkpoint,
        } => {
            let source = crate::resolve::resolve_experiment(store, experiment)?;
            if source.project_id != project.id {
                bail!("The starting checkpoint must belong to this project.");
            }
            let record = with_results(store, &source.id)?
                .ok_or_else(|| anyhow!("Experiment {} does not train a model.", source.id))?;
            let pick = match run {
                Some(run) => Pick {
                    run_id: run.clone(),
                    checkpoint_id: checkpoint.clone(),
                },
                None => record.pick_or_only()?,
            };
            let input = record.source(&Pick {
                checkpoint_id: checkpoint.clone().or(pick.checkpoint_id),
                ..pick
            })?;
            (Some((source, record)), input)
        }
    };
    let parent = parent.or_else(|| {
        source
            .as_ref()
            .filter(|_| !baseline)
            .map(|(source, _)| source.clone())
    });
    let repo = projects::git::Repo::open(&project.repo_path);
    let branch = parent
        .as_ref()
        .map_or(&project.baseline_branch, |parent| &parent.branch_name);
    let parent_run = match &parent {
        Some(parent) if input.source_experiment_id.as_ref() == Some(&parent.id) => {
            input.source_run_id.clone()
        }
        Some(parent) => get(store, &parent.id)?.and_then(|record| record.selected_run_id),
        None => None,
    };
    let base_commit = match parent_run {
        Some(run) => RunsDb(store).get_run(&run)?.and_then(|run| run.commit_sha),
        None => repo.branch_commit(branch)?,
    }
    .ok_or_else(|| anyhow!("There is no saved code to start from on {branch}."))?;
    let test = choose_test(
        store,
        &project.id,
        &request,
        source.as_ref().map(|(_, record)| record),
    )?;
    Ok(Start {
        parent,
        record: Experiment {
            experiment_id: String::new(),
            orchestrator_chat_id: owner.into(),
            worker_chat_id: None,
            plan: ExperimentPlan {
                goal: request.goal,
                method: request.method,
                note: request.note,
                time_limit: request.time_limit,
                test,
            },
            input,
            base_commit,
            runs: Vec::new(),
            selected_run_id: None,
            output_checkpoint_id: None,
            earlier_picks: Vec::new(),
            final_test: None,
        },
    })
}

pub fn insert(store: &Store, mut record: Experiment, experiment: &str) -> Result<()> {
    record.experiment_id = experiment.into();
    diesel::insert_into(experiments::table)
        .values((
            experiments::experiment_id.eq(experiment),
            experiments::record_json.eq(serde_json::to_value(record)?),
        ))
        .execute(&mut *store.conn())?;
    Ok(())
}

pub fn require_free_for(store: &Store, experiment: &str, worker: &str) -> Result<()> {
    let record = get(store, experiment)?
        .ok_or_else(|| anyhow!("This experiment does not train a model."))?;
    match record.worker_chat_id {
        Some(current) if current != worker => bail!(
            "Chat {current} already works on this experiment. Send it a message, or start a new experiment for a fresh worker."
        ),
        _ => Ok(()),
    }
}

pub fn assign_worker(
    store: &Store,
    experiment: &str,
    owner: &str,
    worker: &str,
) -> Result<Experiment> {
    let tx = store.begin_immediate()?;
    require_free_for(store, experiment, worker)?;
    let mut record = training(store, experiment, Some(owner))?;
    record.orchestrator_chat_id = owner.into();
    record.worker_chat_id = Some(worker.into());
    save(store, &record)?;
    tx.commit()?;
    Ok(record)
}

pub fn check_launch(
    store: &Store,
    experiment: &str,
    caller: Option<&str>,
    note: Option<&str>,
) -> Result<Option<Experiment>> {
    if let Some(chat) = caller {
        if worker_assignment(store, chat)?
            .is_some_and(|assigned| assigned.experiment_id != experiment)
        {
            bail!("This worker may launch only its assigned experiment.");
        }
    }
    let record = get(store, experiment)?;
    if record.is_none() && note.is_some() {
        bail!("--note belongs to training runs. Use `orx exp desc` for this experiment.");
    }
    Ok(record)
}

pub fn run_time_limit(record: &Experiment, asked: Option<&str>) -> Result<String> {
    let limit = record
        .plan
        .time_limit
        .as_deref()
        .unwrap_or(DEFAULT_TIME_LIMIT);
    match (asked, &record.plan.time_limit) {
        (Some(asked), Some(_)) if parse_timeout(asked)? > parse_timeout(limit)? => {
            bail!("This experiment's runs may take at most {limit}.")
        }
        (asked, _) => Ok(asked.unwrap_or(limit).into()),
    }
}

pub fn start_final_test(
    store: &Store,
    experiment: &str,
    caller: Option<&str>,
) -> Result<Experiment> {
    let record = training(store, experiment, caller)?;
    let pick = record
        .picked()
        .ok_or_else(|| anyhow!("Pick this experiment's checkpoint first."))?;
    record.source(&pick)?;
    if record.plan.test.is_none() {
        bail!("This experiment has no test to score on.");
    }
    let project = RunsDb(store)
        .get_local_experiment(experiment)?
        .ok_or_else(|| anyhow!("This experiment no longer exists."))?
        .project_id;
    for tested in in_project(store, &project)? {
        let Some(test) = &tested.final_test else {
            continue;
        };
        let run = RunsDb(store)
            .get_run(&test.run_id)?
            .ok_or_else(|| anyhow!("Final test run {} is missing.", test.run_id))?;
        if !matches!(run.status.as_str(), "failed" | "cancelled") || test.score.is_some() {
            bail!("This project's final test has already been used by run {}. It runs once so its score stays honest.", test.run_id);
        }
    }
    Ok(record)
}

pub fn record_final_test(store: &Store, mut experiment: Experiment, run_id: &str) -> Result<()> {
    let picked = experiment
        .picked()
        .ok_or_else(|| anyhow!("Pick this experiment's checkpoint first."))?;
    experiment.final_test = Some(FinalTest {
        run_id: run_id.into(),
        picked,
        score: None,
    });
    save(store, &experiment)
}

pub fn record_run(
    store: &Store,
    mut experiment: Experiment,
    run_id: &str,
    note: Option<&str>,
) -> Result<()> {
    experiment.runs.push(TrainingRun {
        run_id: run_id.into(),
        note: note.map(str::to_string),
        result: None,
    });
    save(store, &experiment)
}

pub fn pickable(
    store: &Store,
    experiment: &str,
    caller: Option<&str>,
    run_id: &str,
    checkpoint: Option<&str>,
) -> Result<ModelSource> {
    training(store, experiment, caller)?.source(&Pick {
        run_id: run_id.into(),
        checkpoint_id: checkpoint.map(str::to_string),
    })
}

pub fn pick(
    store: &Store,
    experiment: &str,
    caller: Option<&str>,
    run_id: &str,
    checkpoint: Option<&str>,
) -> Result<Experiment> {
    let tx = store.begin_immediate()?;
    let mut record = training(store, experiment, caller)?;
    let pick = Pick {
        run_id: run_id.into(),
        checkpoint_id: Some(record.checkpoint(run_id, checkpoint)?.id.clone()),
    };
    if let Some(previous) = record.picked().filter(|previous| previous != &pick) {
        record.earlier_picks.push(previous);
    }
    record.selected_run_id = Some(pick.run_id);
    record.output_checkpoint_id = pick.checkpoint_id;
    save(store, &record)?;
    tx.commit()?;
    Ok(record)
}
