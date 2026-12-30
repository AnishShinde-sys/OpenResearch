use crate::db::{schema::post_training_experiments as experiments, RunsDb};
use compute::backend::PostTrainingRunPlan;
use diesel::prelude::*;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use store::{LocalExperiment, LocalProject, Store};
use system::error::{anyhow, bail, Result};

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Gym {
    pub id: String,
    pub revision: String,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(tag = "type", rename_all = "camelCase", deny_unknown_fields)]
pub enum ModelInput {
    Base { model: String },
    Checkpoint { experiment: String },
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ExperimentPlan {
    pub goal: String,
    pub method: String,
    pub configuration: std::collections::BTreeMap<String, serde_json::Value>,
    pub allowed_changes: Vec<String>,
    pub max_runs: u32,
    pub gyms: Vec<Gym>,
    pub evaluation_suite: String,
    pub input: ModelInput,
}

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ModelSource {
    pub base_model: String,
    pub checkpoint_id: Option<String>,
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

#[derive(Clone, Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct PlannedRun {
    pub run_id: String,
    pub plan: PostTrainingRunPlan,
    pub retry_of: Option<String>,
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
}

fn nonempty(value: &str, name: &str) -> Result<()> {
    if value.trim().is_empty() {
        bail!("The post-training plan needs {name}.");
    }
    Ok(())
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
    Ok(())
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
    nonempty(&plan.evaluation_suite, "a versioned evaluation suite")?;
    if plan.max_runs == 0 {
        bail!("Set a positive maximum number of candidate runs.");
    }
    let mut changes = std::collections::HashSet::new();
    for key in &plan.allowed_changes {
        if !plan.configuration.contains_key(key) || !changes.insert(key) {
            bail!("Allowed change {key} must name a distinct key in the starting configuration.");
        }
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
                source_experiment_id: None,
                source_run_id: None,
            }
        }
        ModelInput::Checkpoint { experiment } => {
            let source = crate::resolve::resolve_experiment(store, experiment)?;
            if source.project_id != project.id {
                bail!("The input checkpoint must belong to this project.");
            }
            let selected = get(store, &source.id)?
                .ok_or_else(|| anyhow!("The source has no post-training checkpoint record."))?;
            let checkpoint = selected.output_checkpoint_id.ok_or_else(|| {
                anyhow!(
                    "The source has no selected checkpoint. Select its output before branching."
                )
            })?;
            let source_run = selected
                .selected_run_id
                .ok_or_else(|| anyhow!("The source has no selected run."))?;
            completed_run(store, &source.id, &source_run)?;
            ModelSource {
                base_model: selected.input.base_model,
                checkpoint_id: Some(checkpoint),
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
                    selected
                        .selected_run_id
                        .as_deref()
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
        anyhow!("Supply --run-plan with the method, seed and allowed configuration changes.")
    })?;
    if plan.method != record.plan.method {
        bail!(
            "This experiment is restricted to {}. Propose a separate experiment for {}.",
            record.plan.method,
            plan.method
        );
    }
    for key in plan.changes.keys() {
        if !record.plan.allowed_changes.contains(key) {
            bail!("Configuration key {key} is outside this experiment's allowed changes.");
        }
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
    } else if record
        .runs
        .iter()
        .filter(|run| run.retry_of.is_none())
        .count()
        >= record.plan.max_runs as usize
    {
        bail!("This experiment has reached its limit of {} candidate runs. Return the evidence to its orchestrator.", record.plan.max_runs);
    }
    Ok(Some(record))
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

pub fn select_run(
    store: &Store,
    experiment: &str,
    caller: Option<&str>,
    run_id: &str,
    checkpoint: Option<&str>,
) -> Result<Experiment> {
    if let Some(checkpoint) = checkpoint {
        nonempty(checkpoint, "a checkpoint id from the training adapter")?;
        if checkpoint.contains("://") {
            bail!("Use an opaque checkpoint id, not a provider URI.");
        }
    }
    let tx = store.begin_immediate()?;
    let mut record = owned(store, experiment, caller)?;
    completed_run(store, experiment, run_id)?;
    require_stopped(store, &RunsDb(store).list_runs_by_experiment(experiment)?)?;
    if record.selected_run_id.is_some()
        && (record.selected_run_id.as_deref() != Some(run_id)
            || record.output_checkpoint_id.as_deref() != checkpoint)
    {
        bail!("The selected result is fixed. Create a child to investigate further.");
    }
    record.selected_run_id = Some(run_id.into());
    record.output_checkpoint_id = checkpoint.map(str::to_owned);
    record.retry_after_run_id = None;
    save(store, &record)?;
    tx.commit()?;
    Ok(record)
}
