use super::*;
pub use crate::db::{ResearchProgress, ResearchStatus, ResearchView};

const MAX_GOAL: usize = 500;

pub struct StartResearch;

#[derive(Serialize, Deserialize, schemars::JsonSchema)]
pub struct StartResearchRequest {
    pub goal: String,
    #[serde(default)]
    pub limits: String,
}

impl Command for StartResearch {
    const NAME: &'static str = "chats.startResearch";
    const METHOD: Option<Method> = Some(Method::POST);
    const PATH: &'static str = "/api/chat/sessions/{id}/start-research";
    const AGENT: api::Agent = api::Agent::CLI;
    type Path = SessionPath;
    type Input = StartResearchRequest;
    type Output = OkReply;
    type Error = ApiError;
    type Cx = Cx;

    async fn handle(
        cx: Cx,
        SessionPath { id }: SessionPath,
        StartResearchRequest { goal, limits }: StartResearchRequest,
    ) -> std::result::Result<OkReply, ApiError> {
        let goal = goal.split_whitespace().collect::<Vec<_>>().join(" ");
        if goal.is_empty() || goal.chars().count() > MAX_GOAL {
            return Err(ApiError(
                StatusCode::BAD_REQUEST,
                format!(
                    "Name the goal in at most {MAX_GOAL} characters: `orx research start \"<goal>\"`."
                ),
            ));
        }
        validate_text(&limits, "Limits", 4000, false)?;
        let refused = |message: &str| ApiError(StatusCode::CONFLICT, message.to_owned());
        let session = {
            let store = Store::open()?;
            let tx = store.begin_immediate()?;
            if store.get_chat_session(&id)?.is_none() {
                return Err(ApiError(
                    StatusCode::GONE,
                    format!("Chat {id} no longer exists, so it can't keep researching."),
                ));
            }
            let previous = ChatsDb(&store).research_view(&id)?;
            if !account::ui_state(&store)?.keep_researching {
                return Err(refused("The user turned off \"Let agents keep researching between messages\" in Settings, so orx won't ask for reviews between turns. Carry on without them: run results and delegates' answers still arrive in this chat."));
            }
            if !ChatsDb(&store).is_main_chat(&id)? {
                return Err(refused("Only a main chat outside a swarm can keep researching. A delegate, side chat or swarm member finishes its task and ends its turn."));
            }
            if !ChatsDb(&store).start_chat_research(&id, &goal, now_ms())? {
                return Err(refused("The user stopped this chat, so research can't start until they write or resume it. End your turn."));
            }
            let same_goal = previous.active && previous.goal.as_deref() == Some(goal.as_str());
            if !same_goal {
                ChatsDb(&store)
                    .save_research_progress(&id, &ResearchProgress::started(limits, now_ms()))?;
            }
            let session = store.get_chat_session(&id)?;
            tx.commit()?;
            session
        };
        cx.chat.emit_session(session).await;
        Ok(OK)
    }
}

pub struct StopResearch;

impl Command for StopResearch {
    const NAME: &'static str = "chats.stopResearch";
    const METHOD: Option<Method> = Some(Method::POST);
    const PATH: &'static str = "/api/chat/sessions/{id}/stop-research";
    type Path = SessionPath;
    type Input = ();
    type Output = OkReply;
    type Error = ApiError;
    type Cx = Cx;

    async fn handle(
        cx: Cx,
        SessionPath { id }: SessionPath,
        (): (),
    ) -> std::result::Result<OkReply, ApiError> {
        let session = {
            let store = Store::open()?;
            ChatsDb(&store).stop_chat_research(&id, now_ms())?;
            store.get_chat_session(&id)?
        };
        cx.chat.stop_delegates_of_stopped(&id).await;
        cx.chat.emit_session(session).await;
        Ok(OK)
    }
}

#[derive(Serialize, Deserialize, schemars::JsonSchema)]
pub struct EndResearchRequest {
    pub reason: String,
}

pub struct EndResearch;

impl Command for EndResearch {
    const NAME: &'static str = "chats.endResearch";
    const METHOD: Option<Method> = Some(Method::POST);
    const PATH: &'static str = "/api/chat/sessions/{id}/end-research";
    const AGENT: api::Agent = api::Agent::CLI;
    type Path = SessionPath;
    type Input = Option<EndResearchRequest>;
    type Output = OkReply;
    type Error = ApiError;
    type Cx = Cx;

    async fn handle(
        cx: Cx,
        SessionPath { id }: SessionPath,
        request: Option<EndResearchRequest>,
    ) -> std::result::Result<OkReply, ApiError> {
        let reason = request.map_or_else(
            || "Agent ended research without a recorded reason.".into(),
            |request| request.reason,
        );
        validate_text(&reason, "Reason", 4000, true)?;
        let session = {
            let store = Store::open()?;
            let ended = ChatsDb(&store).end_chat_research(&id, &reason)?;
            let Some(session) = store.get_chat_session(&id)? else {
                return Err(ApiError(
                    StatusCode::GONE,
                    format!("Chat {id} no longer exists, so there is no research to stop."),
                ));
            };
            if !ended {
                return Err(ApiError(
                    StatusCode::CONFLICT,
                    "This chat isn't researching on its own, so there is nothing to stop.".into(),
                ));
            }
            session
        };
        cx.chat.emit_session(Some(session)).await;
        Ok(OK)
    }
}

fn validate_text(
    text: &str,
    name: &str,
    max: usize,
    required: bool,
) -> std::result::Result<(), ApiError> {
    if (required && text.trim().is_empty()) || text.chars().count() > max {
        return Err(bad_request(format!(
            "{name} must {}contain at most {max} characters.",
            if required { "be nonempty and " } else { "" }
        )));
    }
    Ok(())
}

#[derive(Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct UpdateResearchRequest {
    pub status: ResearchStatus,
    pub summary: String,
    #[serde(default)]
    pub next_step: String,
    #[serde(default)]
    pub evidence: Vec<String>,
    pub limits: Option<String>,
}

pub struct UpdateResearch;

impl Command for UpdateResearch {
    const NAME: &'static str = "chats.updateResearch";
    const METHOD: Option<Method> = Some(Method::POST);
    const PATH: &'static str = "/api/chat/sessions/{id}/research";
    const AGENT: api::Agent = api::Agent::CLI;
    type Path = SessionPath;
    type Input = UpdateResearchRequest;
    type Output = ResearchView;
    type Error = ApiError;
    type Cx = Cx;

    async fn handle(
        cx: Cx,
        SessionPath { id }: SessionPath,
        request: Self::Input,
    ) -> std::result::Result<Self::Output, ApiError> {
        validate_text(&request.summary, "Summary", 4000, true)?;
        let continuing = matches!(
            request.status,
            ResearchStatus::Continue | ResearchStatus::Wait
        );
        validate_text(&request.next_step, "Next step", 4000, continuing)?;
        if let Some(limits) = &request.limits {
            validate_text(limits, "Limits", 4000, false)?;
        }
        if request.evidence.len() > 32 {
            return Err(bad_request("Record at most 32 evidence references."));
        }
        for evidence in &request.evidence {
            validate_text(evidence, "Evidence reference", 2000, true)?;
        }
        if request.status == ResearchStatus::Complete && request.evidence.is_empty() {
            return Err(bad_request("Completing research requires evidence. Add --evidence with the confirmation report or run reference, or mark the result blocked or stopped."));
        }
        let dependent = crate::research::has_pending_work(&cx.chat, &id).await?;
        if request.status == ResearchStatus::Wait && !dependent {
            return Err(bad_request("No active run, worker or pending result can wake this chat. Refresh the results and choose continue, blocked or complete."));
        }
        if request.status == ResearchStatus::Complete && dependent {
            return Err(bad_request("Runs, workers or results are still pending. Review them before completing the goal."));
        }
        let (view, session) = {
            let store = Store::open()?;
            let tx = store.begin_immediate()?;
            if !account::ui_state(&store)?.keep_researching
                || !ChatsDb(&store).research_is_on(&id)?
            {
                return Err(ApiError(StatusCode::CONFLICT, "Research is off for this chat. Respect the user's Stop or settings; start again only for an authorized research request.".into()));
            }
            let previous = ChatsDb(&store).research_progress(&id)?;
            let mut progress = ResearchProgress {
                status: request.status,
                summary: request.summary,
                next_step: request.next_step,
                evidence: request.evidence,
                limits: request.limits.unwrap_or_else(|| {
                    previous
                        .as_ref()
                        .map(|p| p.limits.clone())
                        .unwrap_or_default()
                }),
                recovery_reviews: 0,
                updated_at: now_ms(),
            };
            if let Some(previous) = &previous {
                let mut comparison = progress.clone();
                comparison.updated_at = previous.updated_at;
                comparison.recovery_reviews = previous.recovery_reviews;
                if comparison == *previous {
                    progress = previous.clone();
                }
            }
            if !continuing {
                ChatsDb(&store).end_chat_research(&id, "agent_decision")?;
            }
            ChatsDb(&store).save_research_progress(&id, &progress)?;
            let view = ChatsDb(&store).research_view(&id)?;
            let session = store.get_chat_session(&id)?;
            tx.commit()?;
            (view, session)
        };
        cx.chat.emit_session(session).await;
        Ok(view)
    }
}

pub struct ViewResearch;

impl Command for ViewResearch {
    const NAME: &'static str = "chats.viewResearch";
    const METHOD: Option<Method> = Some(Method::GET);
    const PATH: &'static str = "/api/chat/sessions/{id}/research";
    const AGENT: api::Agent = api::Agent::CLI;
    type Path = SessionPath;
    type Input = ();
    type Output = ResearchView;
    type Error = ApiError;
    type Cx = Cx;

    async fn handle(
        _: Cx,
        SessionPath { id }: SessionPath,
        (): (),
    ) -> std::result::Result<Self::Output, ApiError> {
        let store = Store::open()?;
        if store.get_chat_session(&id)?.is_none() {
            return Err(not_found(&format!("Chat {id} no longer exists.")));
        }
        Ok(ChatsDb(&store).research_view(&id)?)
    }
}
