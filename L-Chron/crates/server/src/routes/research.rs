//! A new piece of research, before it exists: what the author wrote about his idea becomes a name,
//! a question, search words and dates he can change. Nothing is written here; `POST /api/research`
//! (lore_chron::research_http) makes the project once he confirmed.
//!
//! | route | body → answer |
//! |---|---|
//! | `POST /api/research/draft` | `{ about, due? }` → `{ new: New, due_said, engine }` |
//! | `POST /api/research/{pid}/replan` | `{ due }` → `View` |
//!
//! `draft`: task `ch-research` (tasks.toml), one JSON reply `{ name, question, keywords, due?, weeks? }`.
//! - `name` at most 20 characters, `question` one sentence in his words, `keywords` 3–8 English
//!   search words. A missing name or question is filled from `about`, never left empty.
//! - The deadline: `due` of the body wins; else a date the model read in `about` (`due_said` true
//!   for both); else today + `weeks` (4–52, default 16) with `due_said` false, so the page can say
//!   it is only a proposal. A date not after today is ignored like a missing one.
//! - `new.dates` holds all seven stages (`research::plan_dates`).
//! - `about` empty → 400; no model → 503 `{ error, new }` where `new` is what can be made without
//!   one (name and question from `about`, no keywords, the 16 weeks).
//!
//! `replan`: the deadline moved. Finished stages keep their dates; the others share the days from
//! today to `due` in the same proportions, in order, the last one on `due`. Titles, progress and his
//! own milestones stay.

use axum::Json;
use axum::Router;
use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::post;
use chrono::{Duration, NaiveDate};
use lore_chron::llm::Prompt;
use lore_chron::research::{New, Research, View, plan_dates};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::Shared;
use crate::api::{ApiError, Res, today};

/// The task of tasks.toml.
const TASK: &str = "ch-research";
const NAME_CHARS: usize = 20;
/// A longer "question" is not one sentence.
const QUESTION_CHARS: usize = 200;
const WORD_CHARS: usize = 60;
const ABOUT_CHARS: usize = 4000;
const WEEKS: i64 = 16;

pub fn routes() -> Router<Shared> {
    Router::new().route("/api/research/draft", post(draft)).route("/api/research/{pid}/replan", post(replan))
}

// ── draft ──

#[derive(Deserialize)]
struct Idea {
    #[serde(default)]
    about: String,
    /// Text, so that an empty date field of the form is no date rather than a refused body.
    due: Option<String>,
}

/// A date after `today`, else none.
fn ahead(text: Option<&str>, today: NaiveDate) -> Option<NaiveDate> {
    text.and_then(|t| t.trim().parse::<NaiveDate>().ok()).filter(|d| *d > today)
}

fn one_line(t: &str) -> String {
    t.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn cut_name(t: &str) -> String {
    let line = one_line(t);
    let mut cut: String = line.chars().take(NAME_CHARS).collect();
    // too long: end at a clause, not inside a word
    if cut.len() < line.len()
        && let Some((i, _)) = cut.char_indices().rfind(|(i, c)| *i > 0 && "，。、；：,;: ".contains(*c)).filter(|(i, _)| cut[..*i].chars().count() >= 4)
    {
        cut.truncate(i);
    }
    cut.trim_end_matches(|c: char| c.is_whitespace() || "，。、；：,.;:".contains(c)).to_string()
}

fn finish(mut new: New, due: NaiveDate, today: NaiveDate) -> New {
    new.due = Some(due);
    new.dates = plan_dates(today, due);
    new
}

/// What can be made without a model: his own words and the date he gave, else the 16 weeks.
fn plain(about: &str, due: Option<NaiveDate>, today: NaiveDate) -> New {
    let mut name = cut_name(about);
    if name.is_empty() {
        // nothing but punctuation
        name = about.chars().take(NAME_CHARS).collect();
    }
    let new = New { name, question: about.to_string(), ..Default::default() };
    finish(new, due.unwrap_or(today + Duration::weeks(WEEKS)), today)
}

/// 3–8 different English search words, else none.
fn keywords(v: &Value) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for w in v.as_array().into_iter().flatten().filter_map(Value::as_str).map(one_line) {
        let english = w.chars().any(|c| c.is_ascii_alphabetic()) && !w.chars().any(|c| c.is_alphabetic() && !c.is_ascii());
        if english && w.len() <= WORD_CHARS && !out.iter().any(|x| x.eq_ignore_ascii_case(&w)) {
            out.push(w);
        }
    }
    out.truncate(8);
    if out.len() < 3 {
        out.clear();
    }
    out
}

/// The model's reply over [`plain`], field by field; `None` when it holds no JSON object.
/// The flag is `due_said`.
fn read_reply(answer: &str, about: &str, his: Option<NaiveDate>, today: NaiveDate, taiwan: bool) -> Option<(New, bool)> {
    let v = lore_llm::json::extract_json(answer).filter(Value::is_object)?;
    let text = |key: &str| {
        let t = one_line(v[key].as_str().unwrap_or(""));
        let t = if taiwan { lore_llm::zhtw::to_taiwan(&t) } else { t };
        (!t.is_empty()).then_some(t)
    };
    let mut new = plain(about, his, today);
    if let Some(n) = text("name").map(|n| cut_name(&n)).filter(|n| !n.is_empty()) {
        new.name = n;
    }
    if let Some(q) = text("question").filter(|q| q.chars().count() <= QUESTION_CHARS) {
        new.question = q;
    }
    new.keywords = keywords(&v["keywords"]);
    let said = his.or_else(|| ahead(v["due"].as_str(), today));
    let weeks = v["weeks"].as_i64().filter(|w| (4..=52).contains(w)).unwrap_or(WEEKS);
    Some((finish(new, said.unwrap_or(today + Duration::weeks(weeks)), today), said.is_some()))
}

fn prompt(about: &str, his: Option<NaiveDate>, today: NaiveDate) -> Prompt {
    let system = "你幫使用者把一個研究點子整理成研究草稿。只回一個 JSON 物件：\n\
        name：研究名稱，最多 20 個字，繁體中文（台灣用詞）。\n\
        question：研究要回答的問題，一句話，沿用使用者自己的說法，繁體中文。\n\
        keywords：3 到 8 個找文獻用的英文搜尋詞。\n\
        due：使用者有說完成日期或期限才填（YYYY-MM-DD），沒說就填 null，不要猜。\n\
        weeks：估計要幾週，4 到 52 的整數。\n\
        不要加使用者沒說的內容。";
    let mut user = format!("今天：{today}\n");
    if let Some(d) = his {
        user.push_str(&format!("完成日期：{d}\n"));
    }
    user.push_str("點子：\n");
    user.extend(about.chars().take(ABOUT_CHARS));
    let schema = json!({
        "type": "object",
        "properties": {
            "name": { "type": "string" },
            "question": { "type": "string" },
            "keywords": { "type": "array", "items": { "type": "string" } },
            "due": { "anyOf": [{ "type": "string" }, { "type": "null" }] },
            "weeks": { "type": "integer" }
        },
        "required": ["name", "question", "keywords", "due", "weeks"],
        "additionalProperties": false
    });
    Prompt { system: system.into(), user, schema: Some(schema) }
}

/// An error that still carries the form made without a model.
fn without_model(status: StatusCode, msg: &str, new: New) -> ApiError {
    ApiError { status, body: json!({ "error": one_line(msg), "new": new }) }
}

async fn draft(State(s): State<Shared>, Json(b): Json<Idea>) -> Res<Json<Value>> {
    let about = b.about.trim();
    if about.is_empty() {
        return Err(ApiError::bad("先寫下你的點子"));
    }
    let today = today();
    let his = ahead(b.due.as_deref(), today);
    let answer = match s.models.complete(TASK, &prompt(about, his, today)).await {
        Ok(a) => a,
        Err(e) => return Err(without_model(StatusCode::SERVICE_UNAVAILABLE, &e, plain(about, his, today))),
    };
    let taiwan = lore_llm::zhtw::from_home(s.home.as_ref());
    let Some((new, due_said)) = read_reply(&answer, about, his, today, taiwan) else {
        return Err(without_model(StatusCode::UNPROCESSABLE_ENTITY, "模型的回答不能用，請再試一次或自己填", plain(about, his, today)));
    };
    // `Models::complete` does not say which engine answered
    Ok(Json(json!({ "new": new, "due_said": due_said, "engine": null })))
}

// ── replan ──

#[derive(Deserialize)]
struct Moved {
    due: NaiveDate,
}

async fn replan(State(s): State<Shared>, Path(pid): Path<String>, Json(b): Json<Moved>) -> Res<Json<View>> {
    let today = today();
    if b.due <= today {
        return Err(ApiError::bad("期限要在今天之後"));
    }
    let view = tokio::task::spawn_blocking(move || {
        // `Research` takes the store's lock itself, so not `AppState::write`
        let r = Research::at(&s.data)?;
        r.replan(&pid, b.due, today)?;
        s.sync_index();
        r.view(&pid)
    });
    Ok(Json(view.await.map_err(|e| ApiError::internal(format!("寫入中斷：{e}")))??))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn day(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }
    const ABOUT: &str = "想知道街樹能讓夏天的路面降溫多少，先在一條街試";

    #[test]
    fn without_a_model_his_words_and_sixteen_weeks() {
        let today = day("2030-01-01");
        let n = plain(ABOUT, None, today);
        assert!(!n.name.is_empty() && n.name.chars().count() <= NAME_CHARS && ABOUT.starts_with(&n.name), "{}", n.name);
        assert_eq!((n.question.as_str(), n.due, n.dates.len()), (ABOUT, Some(today + Duration::weeks(16)), 7));
        assert_eq!(n.keywords, Vec::<String>::new());
        assert_eq!(plain("。，", None, today).name, "。，");
        assert_eq!(plain("街樹。\n", Some(day("2030-02-01")), today).due, Some(day("2030-02-01")));
    }

    #[test]
    fn every_field_of_the_reply_is_checked_on_its_own() {
        let today = day("2030-01-01");
        let read = |r: &str, his| read_reply(r, ABOUT, his, today, false);
        let base = plain(ABOUT, None, today);
        // wrong types, too long, not English, out of range, a past date
        let long = "長".repeat(QUESTION_CHARS + 1);
        let bad = format!(r#"{{"name":7,"question":"{long}","keywords":["street tree","路樹","shade","Shade",3,""],"due":"2029-12-31","weeks":200}}"#);
        assert_eq!(read(&bad, None), Some((base.clone(), false)));
        assert_eq!(read("{}", None), Some((base, false)));
        // a long name is cut, more than eight words too, a fence is read through
        let words: Vec<String> = (0..10).map(|i| format!("word {i}")).collect();
        let ok = format!("好的：\n```json\n{}\n```", json!({ "name": "樹".repeat(30), "question": "降溫\n多少？", "keywords": words, "due": "明年", "weeks": 4 }));
        let (n, said) = read(&ok, None).unwrap();
        assert_eq!((n.name.chars().count(), n.question.as_str(), n.keywords.len(), said), (NAME_CHARS, "降溫 多少？", 8, false));
        assert_eq!(n.due, Some(today + Duration::weeks(4)));
        // his date wins over the model's; today is no date
        let (n, said) = read(r#"{"due":"2030-06-01"}"#, Some(day("2030-03-01"))).unwrap();
        assert_eq!((n.due, said), (Some(day("2030-03-01")), true));
        assert_eq!(ahead(Some("2030-01-01"), today), None);
        assert_eq!(ahead(Some(""), today), None);
        // not a reply at all
        assert_eq!(read("抱歉，我不知道。", None), None);
        assert_eq!(read("[1,2]", None), None);
    }

    #[test]
    fn model_text_follows_the_taiwan_switch() {
        let today = day("2030-01-01");
        let r = r#"{"name":"数据软件","question":"服务器上的视频？"}"#;
        let (n, _) = read_reply(r, "我的软件", None, today, true).unwrap();
        assert_eq!((n.name.as_str(), n.question.as_str()), ("資料軟體", "伺服器上的影片？"));
        let (n, _) = read_reply(r, "我的软件", None, today, false).unwrap();
        assert_eq!(n.name, "数据软件");
    }

    #[test]
    fn the_task_is_in_the_table() {
        let tasks: toml::Value = toml::from_str(crate::TASKS).unwrap();
        assert!(tasks["task"].get(TASK).is_some());
    }

    fn state(dir: &std::path::Path, models: crate::llm::Models) -> Shared {
        let deps = crate::Deps { models: std::sync::Arc::new(models), lore: Some(Box::new(lore_chron::lore::NoLore)), crawler: crate::work::crawler(&dir.join("cache")), launch_agents: None, isolated: true };
        crate::state_with(None, dir.join("data"), dir.join("cache"), dir.join("web"), deps)
    }

    #[tokio::test]
    async fn a_draft_that_fails_keeps_his_date_in_the_form() {
        let d = tempfile::tempdir().unwrap();
        let his = today() + Duration::days(9);
        let idea = || Json(Idea { about: ABOUT.into(), due: Some(his.to_string()) });
        for (script, status) in [(&[][..], StatusCode::SERVICE_UNAVAILABLE), (&[(TASK, &["不是 JSON"][..])][..], StatusCode::UNPROCESSABLE_ENTITY)] {
            let s = state(d.path(), crate::llm::Models::scripted(script));
            let e = draft(State(s), idea()).await.err().unwrap();
            assert_eq!((e.status, &e.body["new"]["due"]), (status, &json!(his)), "{}", e.body);
        }
    }

    #[tokio::test]
    async fn replan_leaves_finished_stages_and_answers_404() {
        let d = tempfile::tempdir().unwrap();
        let s = state(d.path(), crate::llm::Models::scripted(&[]));
        let due = today() + Duration::days(10);
        let call = |pid: &str| replan(State(s.clone()), Path(pid.to_string()), Json(Moved { due }));
        assert_eq!(call("p_nobody01").await.err().map(|e| e.status), Some(StatusCode::NOT_FOUND));
        let research = Research::at(&s.data).unwrap();
        let p = research.create(&New { name: "街樹".into(), ..Default::default() }, today()).unwrap();
        // no deadline before: every stage gets one
        let v = call(&p.id).await.unwrap().0;
        assert_eq!((v.due, v.stages.iter().filter(|x| x.due.is_some()).count()), (Some(due), 7));
        // all finished: nothing moves
        let mut ms = research.store().milestones(&p.id).unwrap();
        for m in &mut ms {
            m.done_at = Some(today());
        }
        research.store().put_milestones(&p.id, &ms).unwrap();
        let later = Moved { due: due + Duration::days(30) };
        assert!(replan(State(s.clone()), Path(p.id.clone()), Json(later)).await.is_ok());
        assert_eq!(research.store().milestones(&p.id).unwrap(), ms);
    }
}
