use diesel::prelude::*;
use serde::{Deserialize, Serialize};
use store::{LocalExperiment, Store};
use system::error::{anyhow, bail, Result};

use crate::db::RunsDb;

diesel::table! {
    tinker_labs (project_id) {
        project_id -> Text,
        session_id -> Nullable<Text>,
        base_model -> Text,
        goal -> Text,
        evaluation -> Text,
        selected_checkpoint -> Nullable<Text>,
        selection_reason -> Text,
    }
}

diesel::table! {
    tinker_checkpoints (id) {
        id -> Text,
        project_id -> Text,
        experiment_id -> Text,
        run_id -> Text,
        path -> Text,
        note -> Text,
        created_at -> BigInt,
    }
}

diesel::table! {
    tinker_branches (experiment_id) {
        experiment_id -> Text,
        checkpoint_id -> Text,
    }
}

#[derive(
    Debug, Clone, Serialize, Deserialize, schemars::JsonSchema, Queryable, Selectable, Insertable,
)]
#[serde(rename_all = "camelCase")]
#[diesel(table_name = tinker_labs)]
pub struct TinkerLab {
    pub project_id: String,
    pub session_id: Option<String>,
    pub base_model: String,
    pub goal: String,
    pub evaluation: String,
    pub selected_checkpoint: Option<String>,
    pub selection_reason: String,
}

#[derive(
    Debug, Clone, Serialize, Deserialize, schemars::JsonSchema, Queryable, Selectable, Insertable,
)]
#[serde(rename_all = "camelCase")]
#[diesel(table_name = tinker_checkpoints)]
pub struct TinkerCheckpoint {
    pub id: String,
    pub project_id: String,
    pub experiment_id: String,
    pub run_id: String,
    pub path: String,
    pub note: String,
    pub created_at: i64,
}

#[derive(Debug, Serialize, Deserialize, schemars::JsonSchema, Queryable, Selectable)]
#[serde(rename_all = "camelCase")]
#[diesel(table_name = tinker_branches)]
pub struct TinkerBranch {
    pub experiment_id: String,
    pub checkpoint_id: String,
}

#[derive(Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct TinkerLabView {
    pub lab: Option<TinkerLab>,
    pub checkpoints: Vec<TinkerCheckpoint>,
    pub branches: Vec<TinkerBranch>,
}

pub fn get(store: &Store, project: &str) -> Result<Option<TinkerLab>> {
    Ok(tinker_labs::table
        .find(project)
        .select(TinkerLab::as_select())
        .first(&mut *store.conn())
        .optional()?)
}

pub fn view(store: &Store, project: &str) -> Result<TinkerLabView> {
    let checkpoints = tinker_checkpoints::table
        .filter(tinker_checkpoints::project_id.eq(project))
        .order(tinker_checkpoints::created_at.asc())
        .select(TinkerCheckpoint::as_select())
        .load::<TinkerCheckpoint>(&mut *store.conn())?;
    let branches = tinker_branches::table
        .filter(tinker_branches::checkpoint_id.eq_any(checkpoints.iter().map(|c| &c.id)))
        .select(TinkerBranch::as_select())
        .load(&mut *store.conn())?;
    Ok(TinkerLabView {
        lab: get(store, project)?,
        checkpoints,
        branches,
    })
}

pub fn require_experiment_worker(
    store: &Store,
    experiment: &LocalExperiment,
    session: Option<&str>,
) -> Result<()> {
    let Some(session) = session else {
        return Ok(());
    };
    if get(store, &experiment.project_id)?
        .is_some_and(|lab| lab.session_id.as_deref() == Some(session))
        && diesel::select(diesel::dsl::exists(
            tinker_branches::table.find(&experiment.id),
        ))
        .get_result::<bool>(&mut *store.conn())?
    {
        bail!("Delegate this checkpoint experiment to a worker with its own worktree. The orchestrator compares and selects checkpoints; workers launch checkpoint-derived experiments.");
    }
    Ok(())
}

pub fn setup(store: &Store, lab: &TinkerLab) -> Result<()> {
    for (name, value) in [
        ("base model", &lab.base_model),
        ("goal", &lab.goal),
        ("evaluation", &lab.evaluation),
    ] {
        if value.trim().is_empty() || value.len() > 16000 {
            bail!("Give the lab a {name} of between 1 and 16000 bytes.");
        }
    }
    let tx = store.begin_immediate()?;
    if let Some(existing) = get(store, &lab.project_id)? {
        if existing.base_model != lab.base_model {
            bail!(
                "This lab already uses {}. Create another project to train a different base model.",
                existing.base_model
            );
        }
        if existing.session_id.is_some() && existing.session_id != lab.session_id {
            bail!("This project already has an orchestrator chat. Continue in that chat.");
        }
    }
    diesel::insert_into(tinker_labs::table)
        .values(lab)
        .on_conflict(tinker_labs::project_id)
        .do_update()
        .set((
            tinker_labs::session_id.eq(&lab.session_id),
            tinker_labs::goal.eq(&lab.goal),
            tinker_labs::evaluation.eq(&lab.evaluation),
        ))
        .execute(&mut *store.conn())?;
    projects::update_settings(store, &lab.project_id, |settings| {
        settings.compute = Some(store::ComputeDefault {
            backend: "tinker".into(),
            flavor: None,
        });
    })?;
    tx.commit()
}

pub fn checkpoint(store: &Store, project: &str, id: &str) -> Result<TinkerCheckpoint> {
    tinker_checkpoints::table
        .filter(tinker_checkpoints::project_id.eq(project))
        .filter(
            tinker_checkpoints::id
                .eq(id)
                .or(tinker_checkpoints::path.eq(id)),
        )
        .select(TinkerCheckpoint::as_select())
        .first(&mut *store.conn())
        .optional()?
        .ok_or_else(|| {
            anyhow!("Checkpoint {id} is not recorded in this project. Run `orx lab view`.")
        })
}

pub fn record(
    store: &Store,
    project: &str,
    run_id: &str,
    path: &str,
    note: &str,
) -> Result<TinkerCheckpoint> {
    get(store, project)?.ok_or_else(|| anyhow!("Set up the lab with `orx lab init` first."))?;
    let parts: Vec<_> = path
        .strip_prefix("tinker://")
        .unwrap_or_default()
        .split('/')
        .collect();
    if parts.len() != 3
        || !matches!(parts[1], "weights" | "sampler_weights")
        || parts
            .iter()
            .any(|p| p.is_empty() || *p == "." || *p == ".." || p.chars().any(char::is_whitespace))
    {
        bail!("Record a Tinker weights or sampler_weights checkpoint: tinker://<run>/weights/<name>. External exports cannot be loaded directly for training.");
    }
    let run = RunsDb(store)
        .get_run(run_id)?
        .ok_or_else(|| anyhow!("Run {run_id} was not found."))?;
    let tinker_run = match compute::handle::handle_of(&run) {
        Some(compute::handle::Handle::Tinker { .. }) => true,
        Some(compute::handle::Handle::Legacy { descriptor }) => descriptor.kind == "tinker_job",
        _ => false,
    };
    if !tinker_run {
        bail!("Record checkpoints against the Tinker run that produced them.");
    }
    if run.project_id != project || run.commit_sha.is_none() {
        bail!("The checkpoint needs a run in this project with a recorded code commit.");
    }
    let value = TinkerCheckpoint {
        id: uuid::Uuid::new_v4().to_string(),
        project_id: project.into(),
        experiment_id: run.experiment_id,
        run_id: run.id,
        path: path.into(),
        note: note.into(),
        created_at: system::now_ms(),
    };
    diesel::insert_into(tinker_checkpoints::table)
        .values(&value)
        .on_conflict((tinker_checkpoints::project_id, tinker_checkpoints::path))
        .do_nothing()
        .execute(&mut *store.conn())?;
    let saved = checkpoint(store, project, path)?;
    if saved.run_id != value.run_id {
        bail!("That checkpoint is already attributed to another run. Check its Tinker path.");
    }
    Ok(saved)
}

pub fn select(store: &Store, project: &str, id: &str, reason: &str) -> Result<()> {
    if reason.trim().is_empty() {
        bail!("Explain why this checkpoint was selected, citing the evaluation results.");
    }
    let checkpoint = checkpoint(store, project, id)?;
    diesel::update(tinker_labs::table.find(project))
        .set((
            tinker_labs::selected_checkpoint.eq(checkpoint.id),
            tinker_labs::selection_reason.eq(reason),
        ))
        .execute(&mut *store.conn())?;
    Ok(())
}

pub fn branch(
    store: &Store,
    project_id: &str,
    id: &str,
    title: &str,
    session: Option<String>,
) -> Result<LocalExperiment> {
    if title.trim().is_empty() {
        bail!("Give the new experiment a title.");
    }
    RunsDb(store).with_run_artifacts_shared(|| {
        let checkpoint = checkpoint(store, project_id, id)?;
        let run = RunsDb(store)
            .get_run(&checkpoint.run_id)?
            .ok_or_else(|| anyhow!("The checkpoint's run is missing."))?;
        let parent = RunsDb(store)
            .get_local_experiment(&checkpoint.experiment_id)?
            .ok_or_else(|| anyhow!("The checkpoint's experiment is missing."))?;
        let project = projects::get_local_project(store, project_id)?
            .ok_or_else(|| anyhow!("The project is missing."))?;
        let commit = run
            .commit_sha
            .as_deref()
            .ok_or_else(|| anyhow!("The checkpoint's code commit is missing."))?;
        let tx = store.begin_immediate()?;
        let experiment = crate::experiments::create_checkpoint_experiment_locked(
            store,
            &project,
            &parent,
            commit,
            title.into(),
            format!(
                "Start from Tinker checkpoint {}.\n\n{}",
                checkpoint.path, checkpoint.note
            ),
            session,
        )?;
        diesel::insert_into(tinker_branches::table)
            .values((
                tinker_branches::experiment_id.eq(&experiment.id),
                tinker_branches::checkpoint_id.eq(&checkpoint.id),
            ))
            .execute(&mut *store.conn())?;
        tx.commit()?;
        Ok(experiment)
    })
}

pub fn context(store: &Store, project: &str) -> Result<String> {
    let state = view(store, project)?;
    Ok(format!(
        "\n\n## Tinker post-training lab\n\n{}\n\nCurrent lab state:\n{}",
        include_str!("../../../shipped-prompts/TINKER_LAB.md"),
        serde_json::to_string(&state)?
    ))
}
