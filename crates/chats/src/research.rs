use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use agents::transcript::{OrxDisplay, OrxKind, OrxSource};
use store::Store;
use system::clock::paced;
use system::error::Result;
use system::now_ms;
use tokio::sync::broadcast;
use turns::Reserve;

use super::ORX_MESSAGE_PREFIX;
use crate::db::{ChatResearch, ChatStore, ChatsDb, ResearchProgress, ResearchStatus};
use crate::swarm::with_delegates;
use crate::{Chats, TurnSubmission};

const IDLE_WAIT: Duration = Duration::from_secs(2 * 60);

impl Chats {
    pub async fn end_all_research(&self) -> Result<()> {
        let store = Store::open()?;
        for id in ChatsDb(&store).end_all_chat_research()? {
            self.emit_session(store.get_chat_session(&id)?).await;
        }
        Ok(())
    }
}

fn millis(duration: Duration) -> i64 {
    i64::try_from(duration.as_millis()).unwrap_or(i64::MAX)
}

pub(crate) async fn run_research(
    chat: Arc<Chats>,
    mut runs: broadcast::Receiver<runs::RunEvent>,
    gate: turns::LeaseGate,
) {
    let mut chats = chat.turns.subscribe();
    let mut tick = tokio::time::interval(paced(Duration::from_secs(30)));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tokio::select! {
            event = runs.recv() => match event {
                Ok(runs::RunEvent::Changed { .. } | runs::RunEvent::Notices { .. })
                | Err(broadcast::error::RecvError::Lagged(_)) => {},
                Err(broadcast::error::RecvError::Closed) => return,
                _ => continue,
            },
            event = chats.recv() => match event {
                Ok(turns::TurnEvent::ChatBusy { busy: false, .. })
                | Err(broadcast::error::RecvError::Lagged(_)) => {},
                Err(broadcast::error::RecvError::Closed) => return,
                _ => continue,
            },
            _ = tick.tick() => {},
        }
        if gate.moving() {
            continue;
        }
        let _guard = gate.lock().await;
        if gate.moving() {
            continue;
        }
        if let Err(error) = sweep(&chat).await {
            eprintln!("orx up: research: sweep failed: {error:#}");
        }
    }
}

async fn sweep(chat: &Arc<Chats>) -> Result<()> {
    let chats = {
        let store = Store::open()?;
        if !account::ui_state(&store)?.keep_researching {
            return Ok(());
        }
        ChatsDb(&store).researching_chats()?
    };
    let mut waiting = Waiting::now(chat).await?;
    for research in chats {
        if waiting.busy.contains(&research.session_id) {
            continue;
        }
        match consider(chat, &research, &waiting).await {
            Ok(true) => waiting = Waiting::now(chat).await?,
            Ok(false) => {}
            Err(error) => {
                eprintln!("orx up: research: chat {}: {error:#}", research.session_id)
            }
        }
    }
    Ok(())
}

struct Waiting {
    busy: HashSet<String>,
    pending: HashSet<String>,
    news: HashSet<String>,
    running: HashSet<String>,
}

impl Waiting {
    async fn now(chat: &Arc<Chats>) -> Result<Self> {
        let busy = chat.turns.busy().await.into_iter().collect();
        let store = Store::open()?;
        Ok(Self {
            busy,
            pending: runs::Runs::chats_with_pending_notices(&store)?,
            news: ChatsDb(&store)
                .list_ready_chat_subscriptions(chat.leases())?
                .into_iter()
                .map(|ready| ready.subscriber_session_id)
                .collect(),
            running: runs::Runs::chats_with_active_runs(&store)?,
        })
    }
}

pub(crate) async fn has_pending_work(chat: &Arc<Chats>, id: &str) -> Result<bool> {
    let waiting = Waiting::now(chat).await?;
    let store = Store::open()?;
    let undelivered = runs::Runs::chats_with_unstarted_notices(&store)?;
    let family = with_delegates(&store, [id.to_owned()])?;
    let sides = ChatsDb(&store).side_chats_of(id)?;
    Ok(family.iter().chain(&sides).any(|member| {
        (member != id && waiting.busy.contains(member))
            || waiting.running.contains(member)
            || undelivered.contains(member)
            || waiting.news.contains(member)
    }))
}

pub(crate) fn context(store: &Store, id: &str) -> Result<String> {
    let view = ChatsDb(store).research_view(id)?;
    let enabled = account::ui_state(store)?.keep_researching;
    Ok(format!("\n\n## Saved research goal\n\nContinuous research setting: {enabled}. This local record is the last saved decision, not proof that a result is correct. Refresh with `orx research view` and check live runs and worker reports before acting. An inactive goal does not authorize restarting without a current research request.\n\n```json\n{}\n```\n", serde_json::to_string_pretty(&view)?))
}

fn review_due(research: &ChatResearch, waiting: &Waiting, now: i64) -> Result<bool> {
    let store = Store::open()?;
    let id = research.session_id.as_str();
    let Some(from) = research.from else {
        return Ok(false);
    };
    let family = with_delegates(&store, [id.to_string()])?;
    for chat in &family {
        if (waiting.pending.contains(chat) || waiting.news.contains(chat))
            && (chat == id || ChatsDb(&store).chat_paused_at(chat)?.is_none())
        {
            return Ok(false);
        }
    }
    let woke_at = research.woke_at.filter(|woke_at| *woke_at >= from);
    let Some(ended_at) = turns::Turns::latest_turn(&store, id)?
        .filter(|turn| turn.state == "completed")
        .map(|turn| turn.updated_at)
    else {
        return Ok(false);
    };
    let Some(session) = store.get_chat_session(id)? else {
        return Ok(false);
    };
    if ChatsDb(&store).chat_limit_timer_stopped(id)?
        || ChatsDb(&store)
            .usage_limit(
                &session.harness,
                session.profile_id.as_deref(),
                session.model.as_deref(),
            )?
            .is_some()
    {
        return Ok(false);
    }
    let side_chats = ChatsDb(&store).side_chats_of(id)?;
    if family
        .iter()
        .chain(&side_chats)
        .any(|chat| chat != id && waiting.busy.contains(chat))
    {
        return Ok(false);
    }
    let unsent = woke_at.is_some_and(|woke_at| woke_at > ended_at);
    let quiet = match woke_at {
        Some(woke_at) if !unsent => {
            !runs::chats_launched_run_since(&store, &family, woke_at)?
                && !runs::chats_got_result_since(&store, &family, woke_at)?
        }
        _ => false,
    };
    if (quiet
        || ChatsDb(&store)
            .research_progress(id)?
            .is_some_and(|progress| progress.status == ResearchStatus::Wait))
        && family
            .iter()
            .chain(&side_chats)
            .any(|chat| waiting.running.contains(chat))
    {
        return Ok(false);
    }
    let wait = if unsent || quiet {
        paced(IDLE_WAIT)
    } else {
        Duration::ZERO
    };
    let since = woke_at.map_or(ended_at, |woke_at| woke_at.max(ended_at));
    Ok(now >= since.saturating_add(millis(wait)))
}

fn prepare_review(research: &ChatResearch, now: i64) -> Result<Option<(String, u32)>> {
    let id = research.session_id.as_str();
    let store = Store::open()?;
    let tx = store.begin_immediate()?;
    let db = ChatsDb(&store);
    if !account::ui_state(&store)?.keep_researching || !db.research_is_on(id)? {
        tx.commit()?;
        return Ok(None);
    }
    let mut progress = db
        .research_progress(id)?
        .unwrap_or_else(|| ResearchProgress::started(String::new(), now));
    let family = with_delegates(&store, [id.to_owned()])?;
    let stale = research
        .woke_at
        .is_some_and(|wake| wake >= progress.updated_at);
    let new_results = if let Some(wake) = research.woke_at {
        runs::chats_launched_run_since(&store, &family, wake)?
            || runs::chats_got_result_since(&store, &family, wake)?
    } else {
        false
    };
    if stale && !new_results {
        if progress.recovery_reviews >= 3 {
            db.end_chat_research(id, "Recovery paused after three reviews without a new saved decision or run result. Send a new research instruction to resume.")?;
            progress.status = ResearchStatus::Blocked;
            progress.summary = "Recovery paused after three reviews without a new saved decision or run result. Send a new research instruction to resume.".into();
            progress.updated_at = now;
            db.save_research_progress(id, &progress)?;
            tx.commit()?;
            return Ok(None);
        }
        progress.recovery_reviews += 1;
    } else {
        progress.recovery_reviews = 0;
    }
    db.save_research_progress(id, &progress)?;
    db.record_chat_research_wake(id, now)?;
    let saved_context = context(&store, id)?;
    tx.commit()?;
    Ok(Some((saved_context, progress.recovery_reviews)))
}

async fn consider(chat: &Arc<Chats>, research: &ChatResearch, waiting: &Waiting) -> Result<bool> {
    let id = research.session_id.as_str();
    let now = now_ms();
    if !review_due(research, waiting, now)? {
        return Ok(false);
    }
    let Some(guard) = chat
        .turns
        .reserve(
            id,
            Reserve::Idle {
                allow_queued: false,
            },
        )
        .await
    else {
        return Ok(false);
    };
    let Some(research) = ChatsDb(&Store::open()?)
        .research_chat(id)?
        .filter(|current| current.from == research.from)
    else {
        guard.release().await;
        return Ok(false);
    };
    let Some((saved_context, recovery)) = prepare_review(&research, now)? else {
        guard.release().await;
        let session = Store::open()?.get_chat_session(id)?;
        chat.emit_session(session).await;
        return Ok(true);
    };
    let goal = research.goal.as_deref().unwrap_or("the user's goal");
    let lab = {
        let store = Store::open()?;
        store
            .get_chat_session(id)?
            .map(|s| runs::lab::get(&store, &s.project_id))
            .transpose()?
            .flatten()
    };
    let review = if lab.is_some() {
        "Read `orx lab view`, the current plan, your workers' reports and the actual run results. Apply the research loop, evaluation rules and completion criteria in your instructions to choose the next action. You are the reviewer; do not launch an extra review agent."
    } else {
        "Use `delegate` with `review: true` and no `model`, `route` or `effort` to start a fresh reviewer with the brief from `orx skill experiment-runs/review`, then end your turn; its answer arrives here. If you can't delegate, review it yourself."
    };
    let sent = chat
        .send_orx_messages(
            id,
            vec![(
                format!(
                    "{ORX_MESSAGE_PREFIX}**Review your progress.** Continuous research is on for this chat. Goal: {goal}\n\n\
                     {review}\n\n\
                     Continue useful work within the authorized scope and budget. Do not relaunch work already in flight. Before yielding, use `orx research update` to save continue, wait, blocked or complete with the next decision and evidence. A negative result is progress; repeating a plan is not. Recovery reviews without new saved progress: {recovery}/3.\n{saved_context}"
                ),
                OrxDisplay {
                    text: "Reviewed its progress".to_string(),
                    source: OrxSource {
                        kind: OrxKind::Other,
                        from: None,
                        status: Some("research_review".to_string()),
                        post_ids: Vec::new(),
                    },
                },
            )],
            guard,
        )
        .await;
    if matches!(sent, Ok(TurnSubmission::Started(_))) {
        account::telemetry::capture(account::telemetry::Event::ResearchReviewRequested {
            chat: id,
        });
    }
    sent?;
    Ok(true)
}
