use crate::db::{schema::post_training_experiments as experiments, RunsDb};
use compute::backend::PostTrainingRunPlan;
use compute::jobs::huggingface::parse_timeout;
use compute::jobs::tinker::EVALUATION_SUITES;
use diesel::prelude::*;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use store::{LocalExperiment, LocalProject, Store};
use system::error::{anyhow, bail, Result};

const DEFAULT_TIME_LIMIT: &str = "4h";

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Gym {
    pub id: String,
    pub revision: String,
}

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
pub struct ExperimentPlan {
    pub goal: String,
    pub method: String,
    pub configuration: std::collections::BTreeMap<String, serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_runs: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub time_limit: Option<String>,
    pub gyms: Vec<Gym>,
    pub evaluation_suite: String,
    pub input: ModelInput,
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

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Retry {
    pub run_id: String,
    pub reason: String,
    pub requested_at: i64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SavedCheckpoint {
    pub id: String,
    pub state_path: String,
    pub score: f64,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct RunResult {
    pub evaluation_suite: String,
    pub split: Split,
    pub input_score: f64,
    pub checkpoints: Vec<SavedCheckpoint>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum Split {
    Picking,
    Final,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct FinalTest {
    pub run_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub score: Option<f64>,
}

impl RunResult {
    fn checkpoint(&self, id: Option<&str>) -> Result<&SavedCheckpoint> {
        match id {
            Some(id) => self
                .checkpoints
                .iter()
                .find(|saved| saved.id == id)
                .ok_or_else(|| anyhow!("The run saved no checkpoint named {id}.")),
            None => self
                .checkpoints
                .last()
                .ok_or_else(|| anyhow!("The run saved no checkpoint.")),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct PlannedRun {
    pub run_id: String,
    pub plan: PostTrainingRunPlan,
    pub retry_of: Option<String>,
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
    pub runs: Vec<PlannedRun>,
    pub selected_run_id: Option<String>,
    pub output_checkpoint_id: Option<String>,
    pub retry_after_run_id: Option<String>,
    pub retries: Vec<Retry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub final_test: Option<FinalTest>,
}

impl Experiment {
    pub fn is_final_test(&self, run_id: &str) -> bool {
        self.final_test
            .as_ref()
            .is_some_and(|test| test.run_id == run_id)
    }

    pub fn selected_source(&self) -> Result<ModelSource> {
        let run_id = self
            .selected_run_id
            .as_deref()
            .ok_or_else(|| anyhow!("Select this experiment's result first."))?;
        let saved = run_result(self, run_id)?.checkpoint(self.output_checkpoint_id.as_deref())?;
        Ok(ModelSource {
            base_model: self.input.base_model.clone(),
            checkpoint_id: Some(saved.id.clone()),
            checkpoint_path: Some(saved.state_path.clone()),
            source_experiment_id: Some(self.experiment_id.clone()),
            source_run_id: Some(run_id.into()),
        })
    }
}

fn nonempty(value: &str, name: &str) -> Result<()> {
    if value.trim().is_empty() {
        bail!("The post-training plan needs {name}.");
    }
    Ok(())
}

fn read_result(store: &Store, run_id: &str) -> Result<Option<RunResult>> {
    let path = store
        .data_dir()
        .join("local-runs")
        .join(run_id)
        .join(compute::jobs::tinker::RESULT_FILE);
    let bytes = match std::fs::read(&path) {
        Ok(bytes) => bytes,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(error) => bail!("Could not read {}: {error}", path.display()),
    };
    serde_json::from_slice(&bytes)
        .map(Some)
        .map_err(|error| anyhow!("Run {run_id} wrote an invalid {}: {error}", path.display()))
}

fn load_results(store: &Store, record: &mut Experiment) -> Result<()> {
    for run in &mut record.runs {
        if run.result.is_none() {
            run.result = read_result(store, &run.run_id)?;
        }
    }
    if let Some(test) = &mut record.final_test {
        if test.score.is_none() {
            test.score = read_result(store, &test.run_id)?.map(|result| result.input_score);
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

fn run_result<'a>(record: &'a Experiment, run_id: &str) -> Result<&'a RunResult> {
    let result = record
        .runs
        .iter()
        .find(|run| run.run_id == run_id)
        .and_then(|run| run.result.as_ref())
        .ok_or_else(|| anyhow!("Run {run_id} reported no score or checkpoint."))?;
    if result.split != Split::Picking {
        bail!("Run {run_id} was not scored on the picking test.");
    }
    if result.evaluation_suite != record.plan.evaluation_suite {
        bail!(
            "Run {run_id} was scored on {}, not this experiment's {}.",
            result.evaluation_suite,
            record.plan.evaluation_suite
        );
    }
    Ok(result)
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

pub fn require_orchestrator(store: &Store, chat: &str) -> Result<()> {
    if worker_assignment(store, chat)?.is_some() {
        bail!("This worker owns one experiment. Send follow-up experiment proposals to its orchestrator.");
    }
    Ok(())
}

pub fn prepare(
    store: &Store,
    project: &LocalProject,
    parent: Option<&LocalExperiment>,
    owner: &str,
    plan: ExperimentPlan,
) -> Result<Experiment> {
    require_orchestrator(store, owner)?;
    nonempty(&plan.goal, "a goal")?;
    nonempty(&plan.method, "a training method")?;
    let suite = plan.evaluation_suite.as_str();
    if !EVALUATION_SUITES.contains(&suite) {
        bail!(
            "There is no test called {suite}. Choose one of: {}.",
            EVALUATION_SUITES.join(", ")
        );
    }
    for other in in_project(store, &project.id)? {
        let used = &other.plan.evaluation_suite;
        if used != suite {
            bail!("This project's experiments are scored on {used}, so their scores can be compared. Use {used}, or start a new project for {suite}.");
        }
    }
    if plan.max_runs == Some(0) {
        bail!("Set a positive maximum number of candidate runs, or leave it out for no maximum.");
    }
    if let Some(limit) = &plan.time_limit {
        parse_timeout(limit)?;
    }
    if plan.gyms.is_empty() {
        bail!("Choose at least one versioned gym.");
    }
    let mut gyms = std::collections::HashSet::new();
    for gym in &plan.gyms {
        nonempty(&gym.id, "a gym id")?;
        nonempty(&gym.revision, "a gym revision")?;
        if !gyms.insert(&gym.id) {
            bail!("Gym {} appears more than once.", gym.id);
        }
    }
    let input = match &plan.input {
        ModelInput::Base { model } => {
            nonempty(model, "a base model")?;
            ModelSource {
                base_model: model.clone(),
                checkpoint_id: None,
                checkpoint_path: None,
                source_experiment_id: None,
                source_run_id: None,
            }
        }
        ModelInput::Checkpoint {
            experiment,
            run,
            checkpoint,
        } => {
            let source = crate::resolve::resolve_experiment(store, experiment)?;
            if source.project_id != project.id {
                bail!("The input checkpoint must belong to this project.");
            }
            if parent.map(|parent| &parent.id) != Some(&source.id) {
                bail!("Create this experiment under the one that saved its checkpoint, so its code and model come from the same place.");
            }
            let record = with_results(store, &source.id)?
                .ok_or_else(|| anyhow!("The source has no post-training checkpoint record."))?;
            let (source_run, checkpoint) = match run {
                Some(run) => (run.clone(), checkpoint.as_deref()),
                None => (
                    record.selected_run_id.clone().ok_or_else(|| {
                        anyhow!("The source has no selected run. Name the run to branch from.")
                    })?,
                    checkpoint
                        .as_deref()
                        .or(record.output_checkpoint_id.as_deref()),
                ),
            };
            completed_run(store, &source.id, &source_run)?;
            let saved = run_result(&record, &source_run)?.checkpoint(checkpoint)?;
            ModelSource {
                checkpoint_id: Some(saved.id.clone()),
                checkpoint_path: Some(saved.state_path.clone()),
                base_model: record.input.base_model,
                source_experiment_id: Some(source.id),
                source_run_id: Some(source_run),
            }
        }
    };
    let base_commit = match parent {
        Some(parent) => {
            let run = match get(store, &parent.id)? {
                Some(selected) => completed_run(
                    store,
                    &parent.id,
                    input
                        .source_run_id
                        .as_deref()
                        .or(selected.selected_run_id.as_deref())
                        .ok_or_else(|| anyhow!("Select the parent's result before branching."))?,
                )?,
                None => RunsDb(store)
                    .latest_run_for_experiment(&parent.id)?
                    .filter(|run| run.status == "done")
                    .ok_or_else(|| anyhow!("Choose a parent with a completed run."))?,
            };
            run.commit_sha
                .ok_or_else(|| anyhow!("The parent run has no recorded code commit."))?
        }
        None => projects::git::Repo::open(&project.repo_path)
            .branch_commit(&project.baseline_branch)?
            .ok_or_else(|| anyhow!("The project baseline has no commit."))?,
    };
    Ok(Experiment {
        experiment_id: String::new(),
        orchestrator_chat_id: owner.into(),
        worker_chat_id: None,
        plan,
        input,
        base_commit,
        runs: Vec::new(),
        selected_run_id: None,
        output_checkpoint_id: None,
        retry_after_run_id: None,
        retries: Vec::new(),
        final_test: None,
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

pub fn owned(store: &Store, experiment: &str, caller: Option<&str>) -> Result<Experiment> {
    let experiment = get(store, experiment)?
        .ok_or_else(|| anyhow!("This experiment has no post-training plan."))?;
    if caller != Some(experiment.orchestrator_chat_id.as_str()) {
        bail!("Only this experiment's orchestrator can make this decision.");
    }
    Ok(experiment)
}

pub fn assign_worker(
    store: &Store,
    experiment: &str,
    owner: &str,
    worker: &str,
) -> Result<Experiment> {
    let tx = store.begin_immediate()?;
    let mut record = owned(store, experiment, Some(owner))?;
    if record
        .worker_chat_id
        .as_deref()
        .is_some_and(|id| id != worker)
    {
        bail!("This experiment already has its worker.");
    }
    record.worker_chat_id = Some(worker.into());
    save(store, &record)?;
    tx.commit()?;
    Ok(record)
}

pub fn check_launch(
    store: &Store,
    experiment: &str,
    caller: Option<&str>,
    plan: Option<&PostTrainingRunPlan>,
    commit: Option<&str>,
) -> Result<Option<Experiment>> {
    if let Some(chat) = caller {
        if let Some(assigned) = worker_assignment(store, chat)? {
            if assigned.experiment_id != experiment {
                bail!("This worker may launch only its assigned experiment.");
            }
        }
    }
    let Some(record) = get(store, experiment)? else {
        if plan.is_some() {
            bail!("A run plan requires a post-training experiment.");
        }
        return Ok(None);
    };
    if caller.is_none() || caller != record.worker_chat_id.as_deref() {
        bail!("Delegate this experiment to its fresh worker before launching runs.");
    }
    if record.selected_run_id.is_some() {
        bail!("This experiment's result is already selected. Create a child for further investigation.");
    }
    let plan = plan.ok_or_else(|| {
        anyhow!("Supply --run-plan with the method, seed and configuration changes.")
    })?;
    if plan.method != record.plan.method {
        bail!(
            "This experiment is restricted to {}. Propose a separate experiment for {}.",
            record.plan.method,
            plan.method
        );
    }
    let previous = RunsDb(store).list_runs_by_experiment(experiment)?;
    require_stopped(store, &previous)?;
    if let Some(retry) = &record.retry_after_run_id {
        let attempted = record
            .runs
            .iter()
            .find(|run| &run.run_id == retry)
            .ok_or_else(|| anyhow!("The recovery run's plan is missing."))?;
        let previous = previous
            .iter()
            .find(|run| &run.id == retry)
            .ok_or_else(|| anyhow!("The recovery run is missing."))?;
        if &attempted.plan != plan
            || commit.is_some_and(|commit| previous.commit_sha.as_deref() != Some(commit))
        {
            bail!("Recovery must use the same run plan and code commit.");
        }
    } else if let Some(limit) = record.plan.max_runs {
        let candidates = record.runs.iter().filter(|run| run.retry_of.is_none());
        if candidates.count() >= limit as usize {
            bail!("This experiment has reached its limit of {limit} candidate runs. Return the evidence to its orchestrator.");
        }
    }
    Ok(Some(record))
}

pub fn run_time_limit(record: &Experiment, asked: Option<&str>) -> Result<String> {
    let limit = record
        .plan
        .time_limit
        .as_deref()
        .unwrap_or(DEFAULT_TIME_LIMIT);
    match asked {
        Some(asked) if parse_timeout(asked)? > parse_timeout(limit)? => {
            bail!("This experiment's runs may take at most {limit}, set by its orchestrator.")
        }
        asked => Ok(asked.unwrap_or(limit).into()),
    }
}

pub fn start_final_test(
    store: &Store,
    experiment: &str,
    caller: Option<&str>,
) -> Result<Experiment> {
    let record = owned(store, experiment, caller)?;
    record.selected_source()?;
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
    experiment.final_test = Some(FinalTest {
        run_id: run_id.into(),
        score: None,
    });
    save(store, &experiment)
}

pub fn record_run(
    store: &Store,
    mut experiment: Experiment,
    run_id: &str,
    plan: PostTrainingRunPlan,
) -> Result<()> {
    experiment.runs.push(PlannedRun {
        run_id: run_id.into(),
        plan,
        retry_of: experiment.retry_after_run_id.take(),
        result: None,
    });
    save(store, &experiment)
}

pub fn authorize_retry(
    store: &Store,
    experiment: &str,
    caller: Option<&str>,
    run_id: &str,
    reason: &str,
) -> Result<Experiment> {
    nonempty(reason, "a recovery reason")?;
    let tx = store.begin_immediate()?;
    let mut record = owned(store, experiment, caller)?;
    if record.selected_run_id.is_some() {
        bail!("This experiment's result is already selected.");
    }
    let run = RunsDb(store)
        .latest_run_for_experiment(experiment)?
        .ok_or_else(|| anyhow!("This experiment has no run to recover."))?;
    if run.id != run_id || !matches!(run.status.as_str(), "failed" | "cancelled") {
        bail!("Recovery requires the latest failed or confirmed-cancelled run.");
    }
    let state = RunsDb(store)
        .engine_run_state(run_id)?
        .ok_or_else(|| anyhow!("The run's recovery state is unavailable."))?;
    if !matches!(state.contact, compute::Contact::Live)
        || state
            .cancel_unconfirmed
            .as_ref()
            .is_some_and(|items| !items.is_empty())
    {
        bail!("The previous run has not been confirmed stopped.");
    }
    if record.retry_after_run_id.as_deref() != Some(run_id) {
        record.retries.push(Retry {
            run_id: run_id.into(),
            reason: reason.into(),
            requested_at: system::now_ms(),
        });
        record.retry_after_run_id = Some(run_id.into());
        save(store, &record)?;
    }
    tx.commit()?;
    Ok(record)
}

fn completed_run(store: &Store, experiment: &str, run_id: &str) -> Result<compute::StoredRun> {
    RunsDb(store)
        .get_run(run_id)?
        .filter(|run| run.experiment_id == experiment && run.status == "done")
        .ok_or_else(|| anyhow!("Select a completed run belonging to this experiment."))
}

fn require_stopped(store: &Store, runs: &[compute::StoredRun]) -> Result<()> {
    for run in runs {
        if !crate::is_terminal_status(&run.status) {
            bail!("Wait for this experiment's active run before starting another or selecting its result.");
        }
        let state = RunsDb(store)
            .engine_run_state(&run.id)?
            .ok_or_else(|| anyhow!("Run {} has no recovery state.", run.id))?;
        if !matches!(state.contact, compute::Contact::Live)
            || state
                .cancel_unconfirmed
                .as_ref()
                .is_some_and(|items| !items.is_empty())
        {
            bail!("Run {} has not been confirmed stopped.", run.id);
        }
    }
    Ok(())
}

pub struct SelectableCheckpoint {
    pub saved: SavedCheckpoint,
    pub base_model: String,
}

pub fn selectable_checkpoint(
    store: &Store,
    experiment: &str,
    caller: Option<&str>,
    run_id: &str,
    checkpoint: Option<&str>,
) -> Result<SelectableCheckpoint> {
    let mut record = owned(store, experiment, caller)?;
    completed_run(store, experiment, run_id)?;
    load_results(store, &mut record)?;
    Ok(SelectableCheckpoint {
        saved: run_result(&record, run_id)?.checkpoint(checkpoint)?.clone(),
        base_model: record.input.base_model,
    })
}

pub fn select_run(
    store: &Store,
    experiment: &str,
    caller: Option<&str>,
    run_id: &str,
    checkpoint: &SavedCheckpoint,
) -> Result<Experiment> {
    let tx = store.begin_immediate()?;
    let mut record = owned(store, experiment, caller)?;
    completed_run(store, experiment, run_id)?;
    require_stopped(store, &RunsDb(store).list_runs_by_experiment(experiment)?)?;
    load_results(store, &mut record)?;
    if !run_result(&record, run_id)?
        .checkpoints
        .contains(checkpoint)
    {
        bail!("The run's checkpoints changed while they were being checked. Try again.");
    }
    if record.selected_run_id.is_some()
        && (record.selected_run_id.as_deref() != Some(run_id)
            || record.output_checkpoint_id.as_deref() != Some(checkpoint.id.as_str()))
    {
        bail!("The selected result is fixed. Create a child to investigate further.");
    }
    record.selected_run_id = Some(run_id.into());
    record.output_checkpoint_id = Some(checkpoint.id.clone());
    record.retry_after_run_id = None;
    save(store, &record)?;
    tx.commit()?;
    Ok(record)
}
