use super::{refused, Cx, ExperimentPath};
use api::{Admit, Agent, ApiError, Command, Method};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use store::Store;

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SelectRequest {
    pub run_id: String,
    pub checkpoint_id: Option<String>,
}

pub struct SelectExperimentRun;

impl Command for SelectExperimentRun {
    const NAME: &'static str = "experiments.selectPostTrainingRun";
    const METHOD: Option<Method> = Some(Method::POST);
    const PATH: &'static str = "/api/experiments/{id}/post-training/select";
    const AGENT: Agent = Agent::CLI;
    type Path = ExperimentPath;
    type Input = SelectRequest;
    type Output = crate::post_training::Experiment;
    type Error = ApiError;
    type Cx = Cx;

    async fn handle(
        cx: Cx,
        ExperimentPath { id }: ExperimentPath,
        request: SelectRequest,
    ) -> Result<Self::Output, ApiError> {
        let chat = cx.chat?;
        let (experiment, checkpoint) = {
            let store = Store::open()?;
            let experiment = crate::resolve::resolve_experiment(&store, &id)?;
            let checkpoint = crate::post_training::selectable_checkpoint(
                &store,
                &experiment.id,
                chat.as_deref(),
                &request.run_id,
                request.checkpoint_id.as_deref(),
            )
            .map_err(refused)?;
            (experiment, checkpoint)
        };
        compute::jobs::tinker::verify_checkpoint(
            &checkpoint.saved.state_path,
            &checkpoint.base_model,
        )
        .await
        .map_err(refused)?;
        let store = Store::open()?;
        let _admission = cx.host.admit(Admit::Project(&experiment.project_id))?;
        crate::post_training::select_run(
            &store,
            &experiment.id,
            chat.as_deref(),
            &request.run_id,
            &checkpoint.saved,
        )
        .map_err(refused)
    }
}

#[derive(Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RetryRequest {
    pub run_id: String,
    pub reason: String,
}

pub struct RetryExperimentRun;

impl Command for RetryExperimentRun {
    const NAME: &'static str = "experiments.retryPostTrainingRun";
    const METHOD: Option<Method> = Some(Method::POST);
    const PATH: &'static str = "/api/experiments/{id}/post-training/retry";
    const AGENT: Agent = Agent::CLI;
    type Path = ExperimentPath;
    type Input = RetryRequest;
    type Output = crate::post_training::Experiment;
    type Error = ApiError;
    type Cx = Cx;

    async fn handle(
        cx: Cx,
        ExperimentPath { id }: ExperimentPath,
        request: RetryRequest,
    ) -> Result<Self::Output, ApiError> {
        let store = Store::open()?;
        let experiment = crate::resolve::resolve_experiment(&store, &id)?;
        let _admission = cx.host.admit(Admit::Project(&experiment.project_id))?;
        crate::post_training::authorize_retry(
            &store,
            &experiment.id,
            cx.chat?.as_deref(),
            &request.run_id,
            &request.reason,
        )
        .map_err(refused)
    }
}
