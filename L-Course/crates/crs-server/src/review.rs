//! Review: L-Brain owns the dates. A finished lesson's concepts go to L-Brain's 待審 (unless the
//! card is there already); what L-Brain says is due is asked here as a short round, and
//! each answer goes back as a recall. A concept whose card still waits for the author gets one
//! first check the day after, so the first night is not lost.

use std::collections::BTreeMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Json, Response};
use chrono::Local;
use crs_core::learning::{
    ConceptRecord, MAX_PENDING_CARDS_PER_LESSON, partition_lesson_brain_cards, same_term,
};
use crs_core::GameCommand;
use lore_cards::Standing;
use lore_cards::pending::{self, PendingDraft, PendingError};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::{AppState, play};

static LATEST_STANDINGS: OnceLock<Mutex<BTreeMap<String, Option<Standing>>>> = OnceLock::new();

fn shared_standings() -> &'static Mutex<BTreeMap<String, Option<Standing>>> {
    LATEST_STANDINGS.get_or_init(|| Mutex::new(BTreeMap::new()))
}

/// Latest L-Brain standings snapshot shared with `focus::CourseHost` and `/api/echo/ask`.
pub fn latest_standings() -> BTreeMap<String, Option<Standing>> {
    shared_standings().lock().unwrap().clone()
}

/// Update the shared standings snapshot (called after `sync` and in unit tests).
pub fn publish_standings(map: &BTreeMap<String, Option<Standing>>) {
    *shared_standings().lock().unwrap() = map.clone();
}

/// L-Deck asks every minute; L-Brain is asked again at most this often.
const FRESH: Duration = Duration::from_secs(45);
/// Questions in one round.
pub const ROUND: usize = 5;
pub const VIA: &str = "lorecourse";

#[derive(Default)]
pub struct Cache {
    at: Option<Instant>,
    by_term: BTreeMap<String, Option<Standing>>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Due {
    pub district_id: String,
    pub building_id: String,
    pub term: String,
    pub kind: String,
    pub question: String,
    pub answer: String,
    pub source: String,
    pub card_id: Option<String>,
}

/// How this course's words stand in L-Brain, as last read (lower-case word → card).
pub fn standings(st: &AppState) -> BTreeMap<String, Option<Standing>> {
    st.standing.lock().unwrap().by_term.clone()
}

/// Read L-Brain, link cards to concepts and hand over what has no card. A closed or missing
/// L-Brain is a problem the page can show, never an error here.
pub async fn sync(st: &AppState, now: bool) {
    let _one = st.syncing.lock().await;
    if !now && st.standing.lock().unwrap().at.is_some_and(|t| t.elapsed() < FRESH) {
        return;
    }
    let concepts: Vec<(String, ConceptRecord)> = {
        let p = st.player.lock().unwrap();
        p.learning.iter().flat_map(|(d, l)| l.concepts.iter().map(move |c| (d.clone(), c.clone()))).collect()
    };
    let words: Vec<String> = concepts.iter().map(|(_, c)| c.card.term.clone()).collect();
    let found = match st.lore.brain.standing(&words).await {
        Ok(v) => v,
        Err(e) => {
            st.standing.lock().unwrap().at = Some(Instant::now());
            if !concepts.is_empty() {
                st.set_problem("L-Brain", Some(e.message));
            }
            return;
        }
    };
    {
        let mut c = st.standing.lock().unwrap();
        c.at = Some(Instant::now());
        c.by_term = words.iter().map(|w| w.to_lowercase()).zip(found.iter().cloned()).collect();
        publish_standings(&c.by_term);
    }
    // Anti-spam rule: only checked concepts without an existing L-Brain card are eligible,
    // capped at MAX_PENDING_CARDS_PER_LESSON (3) per sync; remainder wait for chapter-end batch.
    let unchecked_filtered: Vec<ConceptRecord> = concepts
        .iter()
        .zip(&found)
        .filter(|((_, c), f)| f.is_none() && c.check_passed && !c.sent && c.superseded_by.is_none())
        .map(|((_, c), _)| c.clone())
        .collect();
    let (send_terms, defer_terms) =
        partition_lesson_brain_cards(&unchecked_filtered, MAX_PENDING_CARDS_PER_LESSON);
    let new: Vec<&(String, ConceptRecord)> = concepts
        .iter()
        .zip(&found)
        .filter(|((_, c), f)| {
            f.is_none()
                && !c.sent
                && c.check_passed
                && c.superseded_by.is_none()
                && send_terms.iter().any(|t| same_term(t, &c.card.term))
        })
        .map(|(c, _)| c)
        .collect();
    let mut problem = None;
    let mut sent: Vec<String> = vec![];
    if !new.is_empty() {
        let mut drafts: Vec<PendingDraft> = vec![];
        for (d, c) in &new {
            if drafts.iter().any(|x| same_term(&x.title, &c.card.term)) {
                continue;
            }
            let fixed_key = crs_core::learning::program_concept_key(
                c.program_id.as_deref().unwrap_or(d),
                &c.card.term,
            );
            drafts.push(PendingDraft {
                title: c.card.term.clone(),
                kind: "concept".into(),
                summary: c.card.summary.clone(),
                body: body_of(c),
                tags: vec![format!("course/{d}"), fixed_key],
                links: vec![],
                source: format!("LoreCourse：{}", if c.card.source.is_empty() { d } else { &c.card.source }),
            });
        }
        let wrote = match pending::target(&st.lore.brain).await {
            Ok(t) => pending::write(&t, &drafts, "", Local::now().fixed_offset()).await.map(|_| ()),
            Err(e) => Err(e),
        };
        match wrote {
            Ok(()) => sent = drafts.into_iter().map(|d| d.title).collect(),
            Err(PendingError::Down) => problem = Some("找不到 L-Brain，新概念先留在這裡".to_string()),
            Err(e) => problem = Some(e.to_string()),
        }
    }
    st.set_problem("L-Brain", problem);
    let saved = play::change(st, |p| {
        for l in p.learning.values_mut() {
            for c in &mut l.concepts {
                if let Some(i) = words.iter().position(|w| same_term(w, &c.card.term)) {
                    c.card_id = found[i].as_ref().map(|s| s.id.clone());
                }
                c.sent |= sent.iter().any(|t| same_term(t, &c.card.term));
                if defer_terms.iter().any(|t| same_term(t, &c.card.term)) && !c.sent {
                    c.chapter_queued = true;
                }
            }
        }
    });
    if let Err(e) = saved {
        st.set_problem("L-Course", Some(e));
    }
}

fn body_of(c: &ConceptRecord) -> String {
    c.card.questions.iter().map(|q| format!("**{}**\n\n{}", q.question, q.answer)).collect::<Vec<_>>().join("\n\n")
}

/// What to ask now, for one course or all of them.
pub async fn due(st: &AppState, district: Option<&str>) -> Vec<Due> {
    let today = Local::now().date_naive();
    let stand = standings(st);
    let p = st.player.lock().unwrap();
    let mut out: Vec<Due> = vec![];
    for (d, l) in p.learning.iter().filter(|(d, _)| district.is_none_or(|x| x == d.as_str())) {
        for c in &l.concepts {
            let card = stand.get(&c.card.term.to_lowercase()).cloned().flatten();
            let ask = c.superseded_by.is_none() && card.as_ref().map_or_else(|| c.first_check_due(today), |s| s.due);
            if !ask || out.iter().any(|x| same_term(&x.term, &c.card.term)) {
                continue;
            }
            let (kind, question, answer) = match c.next_question() {
                Some(q) => (q.kind.clone(), q.question.clone(), q.answer.clone()),
                None => {
                    let summary = card.as_ref().map(|s| s.summary.clone()).filter(|s| !s.is_empty()).unwrap_or_else(|| c.card.summary.clone());
                    ("what".into(), format!("用自己的話說：{} 是什麼？", c.card.term), summary)
                }
            };
            out.push(Due { district_id: d.clone(), building_id: c.card.building_id.clone(), term: c.card.term.clone(), kind, question, answer, source: c.card.source.clone(), card_id: c.card_id.clone() });
        }
    }
    out
}

#[derive(Deserialize)]
pub struct DueQ {
    district: Option<String>,
}

/// `GET /api/review?district=`: this round's questions, how many are due in all, and how many new
/// cards wait in L-Brain.
pub async fn get_review(State(st): State<AppState>, Query(q): Query<DueQ>) -> Json<Value> {
    sync(&st, false).await;
    let all = due(&st, q.district.as_deref()).await;
    let waiting: std::collections::BTreeSet<String> = {
        let p = st.player.lock().unwrap();
        p.learning.iter().filter(|(d, _)| q.district.as_ref().is_none_or(|x| x == *d)).flat_map(|(_, l)| l.concepts.iter().filter(|c| c.sent && c.card_id.is_none()).map(|c| c.card.term.to_lowercase())).collect()
    };
    let dim: Vec<Value> = all.iter().map(|d| json!({ "districtId": d.district_id, "buildingId": d.building_id })).collect();
    Json(json!({ "due": all.iter().take(ROUND).collect::<Vec<_>>(), "total": all.len(), "dim": dim, "pending": waiting.len(), "problem": st.problem("L-Brain") }))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AnswerBody {
    district_id: String,
    term: String,
    kind: String,
    /// `remembered` | `unfamiliar` | `forgot`
    outcome: String,
}

pub async fn post_answer(State(st): State<AppState>, Json(b): Json<AnswerBody>) -> Response {
    if !["remembered", "unfamiliar", "forgot"].contains(&b.outcome.as_str()) {
        return (StatusCode::BAD_REQUEST, Json(json!({ "error": "答案要是 remembered、unfamiliar 或 forgot" }))).into_response();
    }
    let card = {
        let p = st.player.lock().unwrap();
        let Some(c) = p.learning.get(&b.district_id).and_then(|l| l.concept(&b.term)) else {
            return (StatusCode::NOT_FOUND, Json(json!({ "error": "這門課沒有這個概念" }))).into_response();
        };
        c.card_id.clone()
    };
    if let Some(id) = &card
        && let Err(e) = st.lore.brain.recall(id, &b.outcome, VIA).await
    {
        return (StatusCode::BAD_GATEWAY, Json(json!({ "error": format!("沒有寫回 L-Brain：{}", e.message) }))).into_response();
    }
    let cmd = GameCommand::RecordReview { district_id: b.district_id.clone(), term: b.term.clone(), kind: b.kind, remembered: b.outcome == "remembered" };
    if let Err((code, v)) = play::run(&st, cmd, None).await {
        return (code, Json(v)).into_response();
    }
    sync(&st, true).await;
    let next = standings(&st).get(&b.term.to_lowercase()).cloned().flatten().and_then(|s| s.next_check_at);
    Json(json!({ "ok": true, "inBrain": card.is_some(), "nextCheckAt": next, "left": due(&st, Some(&b.district_id)).await.len() })).into_response()
}
