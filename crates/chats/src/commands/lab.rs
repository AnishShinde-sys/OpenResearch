use super::*;
use api::{Agent, ProjectIdPath};
use runs::lab::{TinkerLab, TinkerLabView};

pub struct LabCx {
    pub chat: Cx,
    pub caller: std::result::Result<Option<String>, ApiError>,
}

pub struct GetLab;

impl Command for GetLab {
    const NAME: &'static str = "lab.get";
    const METHOD: Option<Method> = Some(Method::GET);
    const PATH: &'static str = "/api/projects/{id}/lab";
    const AGENT: Agent = Agent::CLI;
    type Path = ProjectIdPath;
    type Input = ();
    type Output = TinkerLabView;
    type Error = ApiError;
    type Cx = LabCx;

    async fn handle(
        _: LabCx,
        ProjectIdPath { id }: ProjectIdPath,
        (): (),
    ) -> std::result::Result<TinkerLabView, ApiError> {
        let store = Store::open()?;
        let id = projects::get(&store, &id)?.id;
        Ok(runs::lab::view(&store, &id)?)
    }
}

#[derive(Serialize, Deserialize, schemars::JsonSchema)]
#[serde(tag = "action", rename_all = "camelCase")]
pub enum LabAction {
    Init {
        base_model: String,
        goal: String,
        evaluation: String,
    },
    Record {
        run: String,
        path: String,
        note: String,
    },
    Branch {
        checkpoint: String,
        title: String,
    },
    Select {
        checkpoint: String,
        reason: String,
    },
}

#[derive(Serialize, Deserialize, schemars::JsonSchema)]
pub struct LabReply {
    pub state: TinkerLabView,
    pub experiment: Option<store::LocalExperiment>,
}

pub struct UpdateLab;

impl Command for UpdateLab {
    const NAME: &'static str = "lab.update";
    const METHOD: Option<Method> = Some(Method::POST);
    const PATH: &'static str = "/api/projects/{id}/lab";
    const AGENT: Agent = Agent::CLI;
    type Path = ProjectIdPath;
    type Input = LabAction;
    type Output = LabReply;
    type Error = ApiError;
    type Cx = LabCx;

    async fn handle(
        cx: LabCx,
        ProjectIdPath { id }: ProjectIdPath,
        action: LabAction,
    ) -> std::result::Result<LabReply, ApiError> {
        let store = Store::open()?;
        let caller = cx.caller?;
        let mut cx = cx.chat;
        if cx.agent.is_none() {
            cx.agent = caller
                .map(|session| {
                    store
                        .get_chat_session(&session)?
                        .ok_or_else(|| bad_request("The calling chat no longer exists."))
                })
                .transpose()?;
        }
        let id = projects::get(&store, &id)?.id;
        let _admission = cx.host.admit(Admit::Project(&id))?;
        if cx
            .agent
            .as_ref()
            .is_some_and(|agent| agent.project_id != id)
        {
            return Err(bad_request("The agent belongs to another project."));
        }
        let mut experiment = None;
        match action {
            LabAction::Init {
                base_model,
                goal,
                evaluation,
            } => {
                let agent = cx.agent()?;
                if !ChatsDb(&store).is_main_chat(&agent.id)? {
                    return Err(bad_request(
                        "Set up the lab from the main orchestrator chat.",
                    ));
                }
                runs::lab::setup(
                    &store,
                    &TinkerLab {
                        project_id: id.clone(),
                        session_id: Some(agent.id.clone()),
                        base_model,
                        goal,
                        evaluation,
                        selected_checkpoint: None,
                        selection_reason: String::new(),
                    },
                )?;
            }
            LabAction::Record { run, path, note } => {
                runs::lab::record(&store, &id, &run, &path, &note)?;
            }
            LabAction::Select { checkpoint, reason } => {
                if let Some(agent) = &cx.agent {
                    let lab = runs::lab::get(&store, &id)?
                        .ok_or_else(|| bad_request("Set up the lab first."))?;
                    if lab.session_id.as_deref() != Some(&agent.id) {
                        return Err(bad_request(
                            "Only the orchestrator selects the best checkpoint.",
                        ));
                    }
                }
                runs::lab::select(&store, &id, &checkpoint, &reason)?;
            }
            LabAction::Branch { checkpoint, title } => {
                let lab = runs::lab::get(&store, &id)?
                    .ok_or_else(|| bad_request("Set up the lab first."))?;
                experiment = Some(runs::lab::branch(
                    &store,
                    &id,
                    &checkpoint,
                    &title,
                    cx.agent
                        .as_ref()
                        .map(|agent| agent.id.clone())
                        .or(lab.session_id),
                )?);
            }
        }
        Ok(LabReply {
            state: runs::lab::view(&store, &id)?,
            experiment,
        })
    }
}
