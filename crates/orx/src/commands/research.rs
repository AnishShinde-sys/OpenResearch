use chats::commands::{
    EndResearch, EndResearchRequest, ResearchStatus, SessionPath, StartResearch,
    StartResearchRequest, UpdateResearch, UpdateResearchRequest, ViewResearch,
};
use system::error::{anyhow, Result};

pub async fn run(args: crate::ResearchArgs) -> Result<()> {
    let chat = system::shell_env::launching_chat_session().ok_or_else(|| {
        anyhow!("`orx research` manages the goal of this chat; run it from the agent's shell in an OpenResearch chat.")
    })?;
    let path = SessionPath { id: chat };
    match args.command {
        crate::ResearchCommand::Start { goal, limits } => {
            crate::plane::local_plane::invoke::<StartResearch>(
                &path,
                &StartResearchRequest { goal, limits },
            )
            .await?;
            println!("Continuous research is on. Save decisions with `orx research update`; read `orx research view` on resumption. Continue within the user's limits until the goal is complete, blocked or stopped.");
        }
        crate::ResearchCommand::View => {
            let view = crate::plane::local_plane::invoke::<ViewResearch>(&path, &()).await?;
            println!("{}", serde_json::to_string_pretty(&view)?);
        }
        crate::ResearchCommand::Update {
            state,
            summary,
            next,
            evidence,
            limits,
        } => {
            let status = match state.as_str() {
                "continue" => ResearchStatus::Continue,
                "wait" => ResearchStatus::Wait,
                "blocked" => ResearchStatus::Blocked,
                "complete" => ResearchStatus::Complete,
                _ => return Err(anyhow!("Unknown research state: {state}")),
            };
            let view = crate::plane::local_plane::invoke::<UpdateResearch>(
                &path,
                &UpdateResearchRequest {
                    status,
                    summary,
                    next_step: next,
                    evidence,
                    limits,
                },
            )
            .await?;
            println!("{}", serde_json::to_string_pretty(&view)?);
        }
        crate::ResearchCommand::Stop { why } => {
            crate::plane::local_plane::invoke::<EndResearch>(
                &path,
                &Some(EndResearchRequest { reason: why }),
            )
            .await?;
            println!("Continuous research is off. The stop reason is saved. Report the evidence, limitations and anything needed to unblock the work.");
        }
    }
    Ok(())
}
