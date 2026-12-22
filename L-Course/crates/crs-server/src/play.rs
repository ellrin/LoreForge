//! Progress: one command in, the state saved, the day's journal line written, the course's plan in
//! L-Chron ticked, and the summary L-Deck reads refreshed. All counts come from the journal.

use axum::extract::{Path as AxumPath, State};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Json, Response};
use chrono::{Datelike, Duration, Local, NaiveDate};
use crs_core::learning::{self, CourseLearning};
use crs_core::{AlertBuildingSummary, CommandResult, GameCommand, PlayerState, apply_command};
use serde_json::{Value, json};

use crate::{AppState, default_world, research, review};

/// Days shown in 每日學習量 (12 weeks).
const HEAT_DAYS: i64 = 84;
/// How far back the streak is counted.
const STREAK_DAYS: i64 = 400;
/// Journal kinds that are studying (not settings).
const STUDY: [&str; 9] = ["STAGE_COMPLETED", "LECTURE_COMPLETED", "QUIZ_ANSWERED", "REVIEWED", "TAUGHT_BACK", "DIAGNOSED", "LINK_TRIED", "PREDICTION_MADE", "PAPER_READ"];

/// Change the player with `f` and save; the state in memory changes only when the save worked.
pub fn change(st: &AppState, f: impl FnOnce(&mut PlayerState)) -> Result<PlayerState, String> {
    let mut guard = st.player.lock().unwrap();
    let mut next = guard.clone();
    f(&mut next);
    if next == *guard {
        return Ok(next);
    }
    next.revision = guard.revision.saturating_add(1);
    st.store.save_player(&next, Some(guard.revision)).map_err(|e| {
        let _ = st.log.append("ERROR", &format!("save_player failed: {e}"));
        format!("進度沒有存下來：{e}")
    })?;
    *guard = next.clone();
    Ok(next)
}

/// Run one command: saved, journalled and, for a finished step, noted in L-Chron.
pub async fn run(st: &AppState, cmd: GameCommand, minutes: Option<f64>) -> Result<CommandResult, (StatusCode, Value)> {
    let res = {
        let mut guard = st.player.lock().unwrap();
        let prev = guard.revision;
        let res = apply_command(&guard, cmd);
        if !res.ok {
            return Err((StatusCode::BAD_REQUEST, json!(res)));
        }
        if res.state != *guard {
            if let Err(e) = st.store.save_player(&res.state, Some(prev)) {
                let _ = st.log.append("ERROR", &format!("save_player failed: {e}"));
                return Err((StatusCode::CONFLICT, json!({ "error": format!("進度沒有存下來：{e}") })));
            }
            *guard = res.state.clone();
        }
        res
    };
    for ev in &res.events {
        journal(st, &ev.kind, ev.payload.clone(), minutes);
        note_in_chron(st, &ev.kind, &ev.payload, minutes).await;
        if ev.kind == "STAGE_COMPLETED"
            && let (Some(district), Some(stage)) = (ev.payload["districtId"].as_str(), ev.payload["stageId"].as_str())
        {
            research::stage_done(st, district, stage).await;
        }
    }
    if res.events.iter().any(|e| e.kind == "CONCEPTS_LEARNED") {
        review::sync(st, true).await;
    }
    write_summary(st).await;
    Ok(res)
}

pub fn journal(st: &AppState, kind: &str, mut line: Value, minutes: Option<f64>) {
    line["at"] = json!(Local::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, false));
    line["event"] = json!(kind);
    if let Some(m) = minutes.filter(|m| m.is_finite() && *m > 0.0) {
        line["minutes"] = json!(m.round());
    }
    if let Err(e) = st.store.append_journal_line(&st.member_id, &line) {
        let _ = st.log.append("ERROR", &format!("journal: {e}"));
    }
}

async fn note_in_chron(st: &AppState, kind: &str, p: &Value, minutes: Option<f64>) {
    let step = match kind {
        "STAGE_COMPLETED" => &p["stageId"],
        "LECTURE_COMPLETED" if p["first"] == true => &p["lectureId"],
        _ => return,
    };
    let (Some(root), Some(step), Some(district)) = (st.lore.chron.clone(), step.as_str().map(String::from), p["districtId"].as_str().map(String::from)) else { return };
    let title = p["title"].as_str().filter(|t| !t.is_empty()).unwrap_or(&step).to_string();
    let text = if kind == "STAGE_COMPLETED" { format!("完成實作：{title}") } else { format!("上完一課：{title}") };
    let done = tokio::task::spawn_blocking(move || crs_core::bridge::note_chron_progress(&root, &district, &step, &text, minutes)).await;
    if let Ok(Err(e)) = done {
        let _ = st.log.append("WARN", &e);
        st.set_problem("L-Chron", Some(e));
    } else {
        st.set_problem("L-Chron", None);
    }
}

/// How many study events each day has, oldest first, for the last `days` days with any.
fn study_days(st: &AppState, since: NaiveDate, district: Option<&str>) -> std::collections::BTreeMap<NaiveDate, u32> {
    let mut out = std::collections::BTreeMap::new();
    for (day, v) in st.store.journal_since(&st.member_id, since) {
        if v["event"].as_str().is_some_and(|k| STUDY.contains(&k)) && district.is_none_or(|d| v["districtId"] == d) {
            *out.entry(day).or_insert(0) += 1;
        }
    }
    out
}

/// `summary.json` for L-Deck: 今天這一步, what is due, at most one new paper.
pub async fn write_summary(st: &AppState) -> Option<crs_core::DeckSummary> {
    let today = Local::now().date_naive();
    let days = study_days(st, today - Duration::days(STREAK_DAYS), None);
    let monday = today - Duration::days(today.weekday().num_days_from_monday() as i64);
    let steps = st.store.journal_since(&st.member_id, monday).iter().filter(|(_, v)| v["event"] == "STAGE_COMPLETED" || (v["event"] == "LECTURE_COMPLETED" && v["first"] == true)).count();
    let alerts: Vec<AlertBuildingSummary> = review::due(st, None)
        .await
        .into_iter()
        .map(|d| AlertBuildingSummary { deep_link: format!("lore-crs://district/{}/review", d.district_id), district_id: d.district_id, building_id: d.building_id, title: d.term })
        .collect();
    let mut player = st.player.lock().unwrap().clone();
    player.clock.streak_days = learning::streak(&days.keys().copied().collect::<Vec<_>>(), today);
    let total = alerts.len();
    let mut summary = st.store.write_deck_summary(&player, alerts, steps, crate::papers::deck_line(st)).ok()?;
    summary.alert_count = total;
    Some(summary)
}

pub async fn post_cmd(State(st): State<AppState>, Json(body): Json<Value>) -> Response {
    let minutes = body["minutes"].as_f64();
    let cmd: GameCommand = match serde_json::from_value(body) {
        Ok(c) => c,
        Err(e) => return (StatusCode::UNPROCESSABLE_ENTITY, Json(json!({ "error": format!("看不懂的指令：{e}") }))).into_response(),
    };
    match run(&st, cmd, minutes).await {
        Ok(res) => Json(res).into_response(),
        Err((code, v)) => (code, Json(v)).into_response(),
    }
}

pub async fn get_world(State(st): State<AppState>) -> Json<Value> {
    let mut world = st.store.load_world().unwrap_or_else(|_| default_world());
    world.districts.retain(|d| crate::has_pack(&st, &d.id));
    review::sync(&st, false).await;
    let summary = write_summary(&st).await;
    let mut player = st.player.lock().unwrap().clone();
    if let Some(s) = &summary {
        player.clock.streak_days = s.streak_days;
    }
    Json(json!({ "world": world, "roads": roads(&player), "player": player, "summary": summary, "problems": st.problems() }))
}

/// Courses that teach the same concept (the same L-Brain card, or the same word): a road between
/// them on the map.
pub fn roads(p: &PlayerState) -> Vec<Value> {
    let all: Vec<(&String, &CourseLearning)> = p.learning.iter().collect();
    let mut out = vec![];
    for (i, (a, la)) in all.iter().enumerate() {
        for (b, lb) in &all[i + 1..] {
            let same: Vec<&str> = la
                .concepts
                .iter()
                .filter(|x| lb.concepts.iter().any(|y| (x.card_id.is_some() && x.card_id == y.card_id) || learning::same_term(&x.card.term, &y.card.term)))
                .map(|x| x.card.term.as_str())
                .collect();
            if !same.is_empty() {
                out.push(json!({ "from": a, "to": b, "terms": same }));
            }
        }
    }
    out
}

/// 學習分析 of one course: counted, or blank.
pub async fn get_learning(State(st): State<AppState>, AxumPath(district): AxumPath<String>) -> Json<Value> {
    let today = Local::now().date_naive();
    let since = today - Duration::days(HEAT_DAYS - 1);
    let days = study_days(&st, since, Some(&district));
    let heat: Vec<Value> = (0..HEAT_DAYS).map(|i| since + Duration::days(i)).map(|d| json!({ "date": d, "count": days.get(&d).copied().unwrap_or(0) })).collect();
    review::sync(&st, false).await;
    let l = st.player.lock().unwrap().learning.get(&district).cloned().unwrap_or_default();
    let stand = review::standings(&st);
    let mine: Vec<_> = l.concepts.iter().filter_map(|c| stand.get(&c.card.term.to_lowercase()).cloned().flatten()).collect();
    let axes = learning::axes(&l, &mine.iter().map(|s| s.score).collect::<Vec<_>>());
    Json(json!({
        "axes": axes,
        "heat": heat,
        "concepts": l.concepts.len(),
        "known": mine.iter().filter(|s| s.state.as_deref() == Some("known")).count(),
        "pending": l.concepts.iter().filter(|c| c.sent && c.card_id.is_none()).count(),
    }))
}
