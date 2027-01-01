use super::schema::{chat_research_progress as p, chat_sessions as c};
use super::ChatsDb;
use diesel::prelude::*;
use serde::{Deserialize, Serialize};
use system::error::Result;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ResearchStatus {
    Continue,
    Wait,
    Blocked,
    Complete,
    Stopped,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ResearchProgress {
    pub status: ResearchStatus,
    pub summary: String,
    pub next_step: String,
    pub evidence: Vec<String>,
    pub limits: String,
    pub recovery_reviews: u32,
    pub updated_at: i64,
}

impl ResearchProgress {
    pub fn started(limits: String, now: i64) -> Self {
        Self {
            status: ResearchStatus::Continue,
            summary: "Goal started; establish the baseline and evaluation.".into(),
            next_step: "Inspect existing evidence and choose the next useful action.".into(),
            evidence: Vec::new(),
            limits,
            recovery_reviews: 0,
            updated_at: now,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ResearchView {
    pub goal: Option<String>,
    pub active: bool,
    pub progress: Option<ResearchProgress>,
}

impl ChatsDb<'_> {
    pub fn research_progress(self, id: &str) -> Result<Option<ResearchProgress>> {
        p::table
            .filter(p::session_id.eq(id))
            .select(p::progress_json)
            .first::<String>(&mut *self.conn())
            .optional()?
            .map(|json| Ok(serde_json::from_str(&json)?))
            .transpose()
    }

    pub fn save_research_progress(self, id: &str, progress: &ResearchProgress) -> Result<()> {
        let json = serde_json::to_string(progress)?;
        diesel::insert_into(p::table)
            .values((p::session_id.eq(id), p::progress_json.eq(&json)))
            .on_conflict(p::session_id)
            .do_update()
            .set(p::progress_json.eq(&json))
            .execute(&mut *self.conn())?;
        Ok(())
    }

    pub fn research_view(self, id: &str) -> Result<ResearchView> {
        let goal = c::table
            .filter(c::id.eq(id))
            .select(c::research_goal)
            .first(&mut *self.conn())?;
        Ok(ResearchView {
            goal,
            active: self.research_is_on(id)?,
            progress: self.research_progress(id)?,
        })
    }

    pub fn close_research_progress(self, id: &str, reason: &str) -> Result<()> {
        let mut progress = self
            .research_progress(id)?
            .unwrap_or_else(|| ResearchProgress::started(String::new(), system::now_ms()));
        progress.status = ResearchStatus::Stopped;
        progress.summary = reason.to_owned();
        progress.next_step.clear();
        progress.updated_at = system::now_ms();
        self.save_research_progress(id, &progress)
    }
}
