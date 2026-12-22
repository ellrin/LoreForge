//! What a meeting decided goes into the piece of research it was about.
//!
//! | route | body → answer |
//! |---|---|
//! | `GET /api/meetings/{id}/decisions` | → `{ items: [{ id, kind, text }], research: [Card] }` |
//! | `POST /api/meetings/{id}/research` | `{ pid, items, stage? }` → `View` |
//!
//! `decisions`: the scribe's notes that say something was settled, by the label they open with, as
//! `lc_core::export` reads it (結論 → `conclusion`, 決定 → `decision`, 待辦 → `todo`, 未解 or 未決 →
//! `question`; anything else is left out). A meeting that was wrapped up: its closing run only
//! (`export::closing_run`); else every labelled item. `text` is without the `【整理】` mark and the label
//! (「待辦（daidai）：寫問卷」 → `daidai：寫問卷`); `id` names the item for the second route and does not change
//! while the minutes do not. `research` = the research the meeting is linked to already.
//!
//! `research`: link the meeting (`app: "lc"`, `key` = its id, `url` = `lore-lc://meeting/<id>`, `stage` =
//! the given one, else the research's next, else `plan`) and write each chosen item as one entry of the
//! project (`Research::report`, `app: "lc"`, `refs` = the meeting's link), its label before it
//! (「結論：…」, 「決定：…」, 「待辦：…」, 「未解：…」). The same item twice on a day is one entry. An unknown item
//! id → 400 and nothing is written. `items: []` only links the meeting.

use std::collections::HashMap;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use chrono::Local;
use lc_core::export::{closing_run, labelled};
use lc_core::types::{Meeting, MinuteItem};
use lore_chron::research::{Card, Link, Report, Stage};
use lore_chron::research_http::{At, Fail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::Shared;
use crate::api::{Body, status_of};

type R = Result<Json<Value>, Fail>;

pub fn routes() -> Router<Shared> {
    Router::new().route("/api/meetings/{id}/decisions", get(decisions)).route("/api/meetings/{id}/research", post(to_research))
}

#[derive(Serialize)]
struct Item {
    id: String,
    kind: &'static str,
    text: String,
    #[serde(skip)]
    label: &'static str,
}

/// What the meeting settled. An id is made from the item's time and words (16 hex digits of their
/// sha256) and which of the identical ones it is (`-0`, `-1`), counted over the whole minutes: it
/// holds while the minutes do, and never comes to name other words.
fn settled(items: &[MinuteItem]) -> Vec<Item> {
    let (start, end) = closing_run(items);
    let mut seen: HashMap<String, usize> = HashMap::new();
    let mut out = vec![];
    for (n, i) in items.iter().enumerate() {
        let Some(l) = labelled(i) else { continue };
        let hash = hex::encode(&Sha256::digest(format!("{}\n{}", i.at, i.text))[..8]);
        let nth = seen.entry(hash.clone()).or_default();
        let id = format!("{hash}-{nth}");
        *nth += 1;
        // end == 0: not wrapped up, every labelled item counts
        if end == 0 || (start..end).contains(&n) {
            out.push(Item { id, kind: l.kind, text: l.text, label: l.label });
        }
    }
    out
}

fn core_fail(e: lc_core::Error) -> Fail {
    Fail(status_of(&e), e.to_string())
}

fn read(s: &Shared, id: &str) -> Result<(Meeting, Vec<Item>), Fail> {
    if !lc_core::text::valid_id(id) {
        return Err(Fail(StatusCode::BAD_REQUEST, "會議的編號不對".into()));
    }
    let meeting = s.cx.store.meeting(id).map_err(core_fail)?;
    let minutes = s.cx.store.minutes(id).map_err(core_fail)?;
    Ok((meeting, settled(&minutes.items)))
}

/// The research the meeting is linked to; none on a machine without L-Chron's data.
fn linked(at: &At, id: &str) -> Result<Vec<Card>, Fail> {
    let r = match at.open() {
        Ok(r) => r,
        Err(Fail(StatusCode::SERVICE_UNAVAILABLE, _)) => return Ok(vec![]),
        Err(e) => return Err(e),
    };
    let pids = r.of("lc", id)?;
    Ok(r.list()?.into_iter().filter(|c| pids.contains(&c.id)).collect())
}

async fn decisions(State(s): State<Shared>, Extension(at): Extension<At>, Path(id): Path<String>) -> R {
    let (_, items) = read(&s, &id)?;
    Ok(Json(json!({ "items": items, "research": linked(&at, &id)? })))
}

#[derive(Deserialize)]
struct Chosen {
    pid: String,
    items: Vec<String>,
    #[serde(default)]
    stage: Option<Stage>,
}

async fn to_research(State(s): State<Shared>, Extension(at): Extension<At>, Path(id): Path<String>, Body(b): Body<Chosen>) -> R {
    let (meeting, all) = read(&s, &id)?;
    // every id is known before anything is written
    let chosen = b
        .items
        .iter()
        .map(|want| all.iter().find(|i| &i.id == want))
        .collect::<Option<Vec<_>>>()
        .ok_or_else(|| Fail(StatusCode::BAD_REQUEST, "記錄已經變了，請重新整理再選".into()))?;
    let r = at.open()?;
    // read first, also with a given stage: an unknown research writes nothing
    let next = r.view(&b.pid)?.next;
    let stage = b.stage.or(next).unwrap_or(Stage::Plan);
    let url = format!("lore-lc://meeting/{id}");
    let topic = meeting.topic;
    let title = [topic.title, topic.doc].into_iter().find(|t| !t.trim().is_empty()).unwrap_or_else(|| "會議".into());
    let today = Local::now().date_naive();
    r.link(&b.pid, Link { app: "lc".into(), key: id, title, stage, url: url.clone(), added: today })?;
    for i in chosen {
        let line = Report { app: "lc".into(), text: format!("{}：{}", i.label, i.text), refs: vec![url.clone()], ..Default::default() };
        r.report(&b.pid, stage, &line, today)?;
    }
    Ok(Json(json!(r.view(&b.pid)?)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::{Kit, call};
    use lc_core::fake::Fakes;
    use lc_core::types::Minutes;

    const ID: &str = "m0sample";

    fn item(text: &str) -> MinuteItem {
        MinuteItem { at: "2026-12-08T10:00:00Z".into(), text: text.into(), refs: vec![] }
    }

    struct T {
        kit: Kit,
        app: Router,
        pid: String,
    }

    async fn with(texts: &[&str]) -> T {
        let kit = Kit::with(Fakes::sample(40, 2_000), crate::llm::Models::scripted(&[]));
        let minutes = Minutes { items: texts.iter().map(|t| item(t)).collect(), contradictions: vec![], upto: 40 };
        kit.shared.cx.store.put_minutes(ID, &minutes).unwrap();
        let app = crate::router_with(kit.shared.clone(), At::dir(kit.dir.path().join("chron")));
        let (_, v) = call(&app, "POST", "/api/research", Some(json!({ "name": "街樹降溫" }))).await;
        T { pid: v["id"].as_str().unwrap().into(), kit, app }
    }

    impl T {
        async fn items(&self, meeting: &str) -> Vec<Value> {
            let (st, v) = call(&self.app, "GET", &format!("/api/meetings/{meeting}/decisions"), None).await;
            assert_eq!(st, StatusCode::OK, "{v}");
            v["items"].as_array().unwrap().clone()
        }
        async fn send(&self, body: Value) -> (StatusCode, Value) {
            call(&self.app, "POST", &format!("/api/meetings/{ID}/research"), Some(body)).await
        }
        fn entries(&self) -> Vec<String> {
            let r = lore_chron::research::Research::at(&self.kit.dir.path().join("chron")).unwrap();
            let day = Local::now().date_naive();
            r.store().entries(&self.pid, day - chrono::Duration::days(1), day).unwrap().into_iter().map(|e| e.text).collect()
        }
    }

    #[test]
    fn identical_lines_have_their_own_ids_which_hold_when_a_closing_is_added() {
        let mut items = vec![item("決定：甲"), item("決定：甲"), item("閒聊")];
        let ids = |items: &[MinuteItem]| settled(items).into_iter().map(|i| i.id).collect::<Vec<_>>();
        let before = ids(&items);
        assert_eq!(before.len(), 2);
        assert_ne!(before[0], before[1]);
        items.push(item("【整理】決定：甲"));
        let after = ids(&items);
        assert_eq!(after.len(), 1, "the closing only");
        assert!(!before.contains(&after[0]));
        items.truncate(3);
        assert_eq!(ids(&items), before);
    }

    #[tokio::test]
    async fn identical_lines_and_a_very_long_one_are_written_whole_and_once() {
        let long = "很長".repeat(20_000);
        let t = with(&["決定：甲", "決定：甲", &format!("未解：{long}"), "結論："]).await;
        let items = t.items(ID).await;
        assert_eq!(items.len(), 3, "the empty item is left out");
        let ids: Vec<&Value> = items.iter().map(|i| &i["id"]).collect();
        for _ in 0..2 {
            let (st, v) = t.send(json!({ "pid": t.pid, "items": ids })).await;
            assert_eq!(st, StatusCode::OK, "{v}");
        }
        let mut got = t.entries();
        got.sort();
        assert_eq!(got, [format!("未解：{long}"), "決定：甲".to_string()]);
    }

    #[tokio::test]
    async fn a_meeting_without_a_scribe_has_no_items() {
        let t = with(&[]).await;
        let mut m = t.kit.shared.cx.store.meeting(ID).unwrap();
        m.id = "m1".into();
        m.seats.clear();
        t.kit.shared.cx.store.create(&m).unwrap();
        assert!(t.items("m1").await.is_empty());
    }

    #[tokio::test]
    async fn bad_requests_write_nothing() {
        let t = with(&["決定：甲"]).await;
        let id = t.items(ID).await[0]["id"].clone();
        for body in [json!({ "pid": t.pid }), json!({ "pid": t.pid, "items": [], "stage": "nope" }), json!({ "pid": "../x", "items": [id] })] {
            let (st, v) = t.send(body).await;
            assert_eq!((st, v["error"].is_string()), (StatusCode::BAD_REQUEST, true), "{v}");
        }
        assert_eq!(t.send(json!({ "pid": "p_nowhere1", "items": [id], "stage": "paper" })).await.0, StatusCode::NOT_FOUND);
        assert!(t.entries().is_empty());
    }

    #[tokio::test]
    async fn without_chron_data_the_items_are_still_listed() {
        let t = with(&["決定：甲"]).await;
        let app = crate::router_with(t.kit.shared.clone(), At::none());
        let (st, v) = call(&app, "GET", &format!("/api/meetings/{ID}/decisions"), None).await;
        assert_eq!((st, v["items"][0]["text"].as_str(), &v["research"]), (StatusCode::OK, Some("甲"), &json!([])));
    }
}
