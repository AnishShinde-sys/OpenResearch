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
            let checkpoint = crate::post_training::pickable(
                &store,
                &experiment.id,
                chat.as_deref(),
                &request.run_id,
                request.checkpoint_id.as_deref(),
            )
            .map_err(refused)?;
            (experiment, checkpoint)
        };
        super::verify(&checkpoint).await?;
        let store = Store::open()?;
        let _admission = cx.host.admit(Admit::Project(&experiment.project_id))?;
        crate::post_training::pick(
            &store,
            &experiment.id,
            chat.as_deref(),
            &request.run_id,
            request.checkpoint_id.as_deref(),
        )
        .map_err(refused)
    }
}
