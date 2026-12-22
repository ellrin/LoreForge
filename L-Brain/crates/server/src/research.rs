//! What a piece of research needs to know, and which of it the author knows: concepts from a model,
//! known or not from his own cards. The list itself is lore-chron's (`research_http`).
//!
//! | route | answer |
//! |---|---|
//! | `POST /api/research/{pid}/topics/suggest` | `{ view: View, added, engine }` |
//! | `POST /api/research/{pid}/topics/sync` | `{ view: View, changed }`, no model |
//!
//! `suggest`: task `kb-research-topics` (tasks.toml), prompt from the research's name, question and
//! search words, one JSON reply `{ topics: [{ term, zh, why }] }`, 8–20 concepts from the base ones to
//! the special ones: a technical term is a concept, an everyday word is not. Terms already in the list
//! are told to the model and not added twice.
//! - A concept matches a card when the title or an alias is the term or its Chinese name (any case,
//!   spaces and hyphens alike). `card` = its id; card state known → `known`, learning or stale →
//!   `learning`, no card → `unknown`. The model never says what he knows.
//! - What he set himself (`by_author`) never changes.
//! - An empty or unreadable reply → 502, no model → 503, and the list stays as it was.
//!
//! `sync`: read the cards again (he learned one, or made one): states and `card` follow, `by_author`
//! ones stay. `changed` = how many differ.

use std::collections::HashMap;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::post;
use axum::{Extension, Json, Router};
use kb_core::index::{Filter, NodeSummary};
use lore_chron::research::{Known, Topic, View};
use lore_chron::research_http::{At, Fail};
use lore_llm::{LlmRequest, zhtw};
use serde_json::{Value, json};

use crate::Shared;

type R = Result<Json<Value>, Fail>;

const TASK: &str = "kb-research-topics";
/// Most concepts one reply adds.
const MOST: usize = 20;

pub fn routes() -> Router<Shared> {
    Router::new().route("/api/research/{pid}/topics/suggest", post(suggest)).route("/api/research/{pid}/topics/sync", post(sync))
}

async fn suggest(State(s): State<Shared>, Extension(at): Extension<At>, Path(pid): Path<String>) -> R {
    let r = at.open()?;
    let view = r.view(&pid)?;
    let a = s.llm.complete_json(TASK, request(&view), None).await.map_err(|(line, _)| {
        // `Llm` words a failed call this way; anything else means there was no engine to call
        let code = if line.starts_with("模型沒有回答") { StatusCode::BAD_GATEWAY } else { StatusCode::SERVICE_UNAVAILABLE };
        Fail(code, line)
    })?;
    let taiwan = zhtw::from_home(Some(&s.home));
    let mut new = read_reply(&a.value, &view.topics, taiwan).ok_or_else(|| Fail(StatusCode::BAD_GATEWAY, "模型沒有列出概念，請再試一次".into()))?;
    look_up(&s, &mut new)?;
    r.put_topics(&pid, &new)?;
    Ok(Json(json!({ "view": r.view(&pid)?, "added": new.len(), "engine": a.engine })))
}

async fn sync(State(s): State<Shared>, Extension(at): Extension<At>, Path(pid): Path<String>) -> R {
    let r = at.open()?;
    let mut now: Vec<Topic> = r.view(&pid)?.topics.into_iter().filter(|t| !t.by_author).collect();
    look_up(&s, &mut now)?;
    let changed = r.match_topics(&pid, &now)?;
    Ok(Json(json!({ "view": r.view(&pid)?, "changed": changed })))
}

fn request(v: &View) -> LlmRequest {
    let system = "List the concepts a person must understand to carry out a piece of research.\n\
        - 8 to 20 concepts, ordered from the basic ones to the special ones.\n\
        - A concept is a technical term of a field (a quantity, method, model, phenomenon or instrument). Never an everyday word.\n\
        - `term`: as the field writes it, one concept each, no explanation in it.\n\
        - `zh`: its usual Chinese name in Traditional Chinese with Taiwan wording, empty if there is none.\n\
        - `why`: one short line in Traditional Chinese (Taiwan) saying what this research needs it for.\n\
        - Do not repeat a concept that is already listed.\n\
        - Do not judge what the person knows.";
    let listed: Vec<&str> = v.topics.iter().map(|t| t.term.as_str()).collect();
    let user = format!("Research: {}\nQuestion: {}\nSearch words: {}\nAlready listed: {}", v.name, v.question, v.keywords.join(", "), listed.join("; "));
    let text = json!({ "type": "string" });
    let schema = json!({
        "type": "object",
        "properties": { "topics": { "type": "array", "items": {
            "type": "object",
            "properties": { "term": text, "zh": text, "why": text },
            "required": ["term"],
        } } },
        "required": ["topics"],
    });
    LlmRequest::prompt(system, user).max_tokens(4000).json(schema)
}

/// The concepts of a reply that are not listed yet (at most [`MOST`]); `None` when it names none.
fn read_reply(reply: &Value, listed: &[Topic], taiwan: bool) -> Option<Vec<Topic>> {
    let line = |v: &Value, k: &str| {
        let s = v[k].as_str().unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" ");
        if taiwan { zhtw::to_taiwan(&s) } else { s }
    };
    let mut seen: Vec<String> = listed.iter().map(|t| key(&t.term)).collect();
    let mut named = false;
    let mut out = vec![];
    for v in reply["topics"].as_array()? {
        let term = line(v, "term");
        let k = key(&term);
        if k.is_empty() {
            continue;
        }
        named = true;
        if !seen.contains(&k) && out.len() < MOST {
            seen.push(k);
            out.push(Topic { term, zh: line(v, "zh"), why: line(v, "why"), ..Default::default() });
        }
    }
    named.then_some(out)
}

/// A name as it is compared: case, spaces and hyphens do not count.
fn key(name: &str) -> String {
    name.chars().filter(|c| !c.is_whitespace() && !matches!(c, '-' | '‐' | '‑' | '‒' | '–' | '—' | '−')).flat_map(char::to_lowercase).collect()
}

/// Set each concept's `card` and `state` from the cards as they are now.
fn look_up(s: &Shared, topics: &mut [Topic]) -> Result<(), Fail> {
    let fail = |e: kb_core::KbError| Fail(StatusCode::INTERNAL_SERVER_ERROR, format!("讀不到知識卡：{e}"));
    let kb = s.kb.lock().unwrap_or_else(|p| p.into_inner());
    let cards = kb.list(&Filter { limit: Some(5000), ..Default::default() }).map_err(fail)?;
    // kb-core's own state of each matching card: its stale rule applies on this read
    let mut states = HashMap::new();
    for t in topics.iter_mut() {
        let mut best: Option<((bool, bool, u8, &str), Known)> = None;
        for (by_zh, by_alias, card) in matches(&cards, &t.term, &t.zh) {
            let (rank, known) = match states.get(&card.id) {
                Some(x) => *x,
                None => {
                    let x = state_of(kb.progress(&card.id).map_err(fail)?.map(|p| p.state));
                    states.insert(card.id.clone(), x);
                    x
                }
            };
            let order = (by_zh, by_alias, rank, card.id.as_str());
            if best.as_ref().is_none_or(|(b, _)| order < *b) {
                best = Some((order, known));
            }
        }
        t.card = best.as_ref().map(|((.., id), _)| id.to_string());
        t.state = best.map_or(Known::Unknown, |(_, k)| k);
    }
    Ok(())
}

/// The cards with exactly this name, as `(by the Chinese name only, by an alias, card)`. The
/// smallest of these wins: the term before the Chinese name, a title before an alias.
fn matches<'a>(cards: &'a [NodeSummary], term: &str, zh: &str) -> Vec<(bool, bool, &'a NodeSummary)> {
    let (term, zh) = (key(term), key(zh));
    cards
        .iter()
        .filter_map(|c| {
            std::iter::once(&c.title)
                .chain(&c.aliases)
                .enumerate()
                .filter_map(|(i, name)| {
                    let k = key(name);
                    let by_term = !term.is_empty() && k == term;
                    (by_term || (!zh.is_empty() && k == zh)).then_some((!by_term, i > 0))
                })
                .min()
                .map(|(by_zh, by_alias)| (by_zh, by_alias, c))
        })
        .collect()
}

/// A card's learning state as `(rank among cards of one name, what he knows)`. A card he has no
/// learning state for (another member's) says nothing about what he knows.
fn state_of(state: Option<kb_core::State>) -> (u8, Known) {
    match state {
        Some(kb_core::State::Known) => (0, Known::Known),
        Some(kb_core::State::Learning | kb_core::State::Stale) => (1, Known::Learning),
        None => (2, Known::Unknown),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn card(id: &str, title: &str, aliases: &[&str]) -> NodeSummary {
        serde_json::from_value(json!({
            "id": id, "space": "me", "kind": "concept", "title": title, "aliases": aliases, "summary": "", "tags": [], "domains": [],
            "created_at": "", "updated_at": "", "revision": 1, "image": null, "state": null, "streak": 0, "next_check_at": null, "score": 0,
        }))
        .unwrap()
    }

    #[test]
    fn a_name_matches_whole_whatever_its_case_spaces_and_hyphens() {
        let cards = [card("a", "Urban Heat-Island", &[]), card("b", "attention map", &["注意力圖"])];
        let ids = |term: &str, zh: &str| matches(&cards, term, zh).iter().map(|m| m.2.id.as_str()).collect::<Vec<_>>();
        assert_eq!(ids("urban heatisland", ""), ["a"]);
        assert_eq!(ids("urban‐heat island", ""), ["a"]);
        assert!(ids("attention", "注意力").is_empty());
        assert_eq!(ids("Saliency", "注意力圖"), ["b"]);
        assert!(ids("-", "").is_empty());
    }

    #[test]
    fn the_term_beats_the_chinese_name_and_a_title_beats_an_alias() {
        let cards = [card("a", "反照率", &[]), card("b", "Surface albedo", &["albedo"]), card("c", "Albedo", &[])];
        let mut m = matches(&cards, "albedo", "反照率");
        m.sort_by_key(|m| (m.0, m.1));
        assert_eq!(m.iter().map(|m| m.2.id.as_str()).collect::<Vec<_>>(), ["c", "b", "a"]);
    }

    #[test]
    fn a_stale_card_is_learning_and_no_state_is_unknown() {
        assert_eq!(state_of(Some(kb_core::State::Known)).1, Known::Known);
        assert_eq!(state_of(Some(kb_core::State::Learning)).1, Known::Learning);
        assert_eq!(state_of(Some(kb_core::State::Stale)).1, Known::Learning);
        assert_eq!(state_of(None).1, Known::Unknown);
    }

    #[test]
    fn a_reply_is_checked_before_it_is_used() {
        let listed = [Topic { term: "Heat island".into(), ..Default::default() }];
        let reply = json!({ "topics": [{ "term": "heat-island" }, { "term": "  " }, { "zh": "沒有詞" }, { "term": "Albedo", "why": "兩\n行" }, { "term": "al bedo" }] });
        let got = read_reply(&reply, &listed, false).unwrap();
        assert_eq!(got.iter().map(|t| (t.term.as_str(), t.zh.as_str(), t.why.as_str())).collect::<Vec<_>>(), [("Albedo", "", "兩 行")]);
        assert_eq!(read_reply(&json!({ "topics": [{ "term": "Heat island" }] }), &listed, false), Some(vec![]), "nothing new is not an error");
        for bad in [json!({}), json!({ "topics": [] }), json!({ "topics": [{ "term": "" }] }), json!("text")] {
            assert_eq!(read_reply(&bad, &[], false), None, "{bad}");
        }
        let many: Vec<Value> = (0..30).map(|i| json!({ "term": format!("t{i}") })).collect();
        assert_eq!(read_reply(&json!({ "topics": many }), &[], false).unwrap().len(), MOST);
    }

    #[test]
    fn simplified_chinese_becomes_taiwan_wording() {
        let got = read_reply(&json!({ "topics": [{ "term": "Data", "zh": "数据", "why": "网络" }] }), &[], true).unwrap();
        assert_eq!((got[0].zh.as_str(), got[0].why.as_str()), ("資料", "網路"));
    }

    #[tokio::test]
    async fn an_unreadable_reply_is_502_and_a_deleted_card_is_unknown_again() {
        use axum::body::{Body, to_bytes};
        use axum::http::Request;
        use std::sync::Arc;
        use tower::ServiceExt;

        let dir = tempfile::tempdir().unwrap();
        let space = dir.path().join("personal");
        std::fs::create_dir_all(space.join("nodes")).unwrap();
        std::fs::write(space.join("space.toml"), "id = \"me\"\nname = \"我的\"\nkind = \"personal\"\nmembers = [\"ellrin\"]\n").unwrap();
        let config = crate::Config { spaces: vec![space], member: "ellrin".into(), port: 0, web: dir.path().join("web"), intervals: Default::default(), app_dir: None };
        let kb = crate::open(&config, Default::default()).unwrap();
        let rem = crate::reminders::Reminders::isolated(&dir.path().join("app"), Arc::new(lore_store::SystemRunner), "http://127.0.0.1:7700");
        let replies = vec!["no".into(), "no".into(), r#"{"topics":[{"term":"Albedo"},{"term":"Emissivity"}]}"#.into()];
        let mock = Arc::new(lore_llm::MockProvider::new(replies).named("mock:topics"));
        let mut f = lore_llm::router::MockFactory::default();
        for m in ["claude:selected", "local:current"] {
            f = f.with(m, mock.clone());
        }
        let llm = crate::llm::Llm::with_factory(f);
        let app = crate::router_isolated_with(crate::AppState::with_llm(kb, config.web.clone(), rem, llm), At::dir(dir.path().join("chron")));
        let call = async |method: &str, uri: String, body: Value| {
            let req = Request::builder().method(method).uri(uri).header("content-type", "application/json").body(Body::from(body.to_string())).unwrap();
            let res = app.clone().oneshot(req).await.unwrap();
            let st = res.status();
            (st, serde_json::from_slice::<Value>(&to_bytes(res.into_body(), usize::MAX).await.unwrap()).unwrap_or(Value::Null))
        };
        let (_, v) = call("POST", "/api/research".into(), json!({ "name": "街樹降溫", "question": "降溫多少？" })).await;
        let at = format!("/api/research/{}", v["id"].as_str().unwrap());
        let (st, v) = call("POST", format!("{at}/topics/suggest"), json!({})).await;
        assert_eq!((st, v["error"].is_string()), (StatusCode::BAD_GATEWAY, true), "{v}");

        let (_, v) = call("POST", "/api/nodes".into(), json!({ "space": "me", "title": "Albedo", "initial_state": "known" })).await;
        let id = v["node"]["id"].as_str().unwrap().to_string();
        let (_, v) = call("POST", format!("{at}/topics/suggest"), json!({})).await;
        assert_eq!(v["view"]["topics"][0]["card"], json!(id), "{v}");
        let (st, _) = call("DELETE", format!("/api/nodes/{id}"), json!({})).await;
        assert_eq!(st, StatusCode::OK);
        let (_, v) = call("POST", format!("{at}/topics/sync"), json!({})).await;
        assert_eq!(v["changed"], 1, "{v}");
        let a = v["view"]["topics"].as_array().unwrap().iter().find(|t| t["term"] == "Albedo").unwrap();
        assert_eq!((&a["state"], &a["card"]), (&json!("unknown"), &Value::Null));
        assert_eq!(v["view"]["topics"].as_array().unwrap().len(), 2);
    }
}
