//! Acceptance: he may only want to talk; L-Echo offers an app and what to do there only when he asks
//! for something to be done, and opens it only on his word (`src/research.rs` holds the contract).
//! Written before the code; do not change.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::http::{Request, StatusCode};
use chrono::NaiveDate;
use http_body_util::BodyExt;
use le_server::llm::Llm;
use le_server::{AppState, Shared};
use lore_chron::research::{New, Research};
use lore_llm::MockProvider;
use lore_llm::router::MockFactory;
use serde_json::{Value, json};
use tower::ServiceExt;

const IDEA: &str = "我有一個新的點子，想做街樹讓路面降溫的研究";

struct T {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    shared: Shared,
    opened: Arc<Mutex<Vec<(String, Option<String>)>>>,
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() { copy_dir(&p, &to.join(e.file_name())) } else { std::fs::copy(&p, to.join(e.file_name())).map(|_| ()).unwrap() }
    }
}

impl T {
    fn new(llm: Llm) -> T {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().to_path_buf();
        copy_dir(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../private-example/LoreEcho"), &root.join("private-example/LoreEcho"));
        std::fs::create_dir_all(root.join("private")).unwrap();
        let shared = AppState::new(lore_home::Home::at(&root), root.join("web"), llm, None);
        shared.chron.pin(root.join("chron-cache"), NaiveDate::from_ymd_opt(2026, 12, 2).unwrap());
        let opened: Arc<Mutex<Vec<(String, Option<String>)>>> = Arc::default();
        let o = opened.clone();
        shared.opening.with(
            Arc::new(move |name, url| {
                o.lock().unwrap().push((name.to_string(), url.map(str::to_string)));
                Ok(())
            }),
            Arc::new(|_, _| Box::pin(async { vec![] })),
        );
        T { _tmp: tmp, root, shared, opened }
    }
    /// No model: every offer is the fixed question.
    fn plain() -> T {
        T::new(Llm::none())
    }
    fn mock(replies: &[&str]) -> (T, Arc<MockProvider>) {
        let m = Arc::new(MockProvider::new(replies.iter().map(|s| s.to_string()).collect()).named("mock:local"));
        (T::new(Llm::with_factory(MockFactory::default().with("local:current", m.clone()))), m)
    }
    fn research(&self, name: &str) -> String {
        let r = Research::at(&self.root.join("private/LoreChron")).unwrap();
        let day = |s: &str| s.parse::<NaiveDate>().unwrap();
        let new = New { name: name.into(), question: format!("{name}：多少？"), due: Some(day("2027-06-01")), ..Default::default() };
        r.create(&new, day("2026-12-01")).unwrap().id
    }
    /// The whole conversation so far, his sentences only; the answer's events.
    async fn say(&self, said: &[&str], extra: Value) -> (StatusCode, Vec<(String, Value)>) {
        let mut messages = vec![];
        for (i, t) in said.iter().enumerate() {
            if i > 0 {
                messages.push(json!({ "role": "assistant", "text": "嗯嗯。" }));
            }
            messages.push(json!({ "role": "user", "text": t }));
        }
        let mut b = json!({ "messages": messages });
        for (k, v) in extra.as_object().into_iter().flatten() {
            b[k] = v.clone();
        }
        let req = Request::builder().method("POST").uri("/api/chat").header("content-type", "application/json").body(Body::from(b.to_string())).unwrap();
        let res = le_server::router_isolated(self.shared.clone()).oneshot(req).await.unwrap();
        let st = res.status();
        let body = res.into_body().collect().await.unwrap().to_bytes();
        let ev = String::from_utf8_lossy(&body)
            .split("\n\n")
            .filter_map(|block| {
                let (mut name, mut data) = (String::new(), String::new());
                for line in block.lines() {
                    if let Some(v) = line.strip_prefix("event:") {
                        name = v.trim().into();
                    } else if let Some(v) = line.strip_prefix("data:") {
                        data.push_str(v.strip_prefix(' ').unwrap_or(v));
                    }
                }
                (!name.is_empty()).then(|| (name, serde_json::from_str(&data).unwrap_or(Value::Null)))
            })
            .collect();
        (st, ev)
    }
    async fn offer(&self, said: &[&str], extra: Value) -> Option<Value> {
        let (_, ev) = self.say(said, extra).await;
        assert!(self.opened.lock().unwrap().is_empty(), "asking opens nothing");
        ev.into_iter().find(|(n, _)| n == "open").map(|(_, v)| v)
    }
}

/// The `about` of a `lore-ch://research/new?about=…` link, decoded.
fn about(url: &str) -> String {
    let q = url.strip_prefix("lore-ch://research/new?about=").unwrap_or_else(|| panic!("{url}"));
    let (b, mut out, mut i) = (q.as_bytes(), vec![], 0);
    while i < b.len() {
        if b[i] == b'%' {
            out.push(u8::from_str_radix(&q[i + 1..i + 3], 16).unwrap());
            i += 3;
        } else {
            out.push(if b[i] == b'+' { b' ' } else { b[i] });
            i += 1;
        }
    }
    String::from_utf8(out).unwrap()
}

#[tokio::test]
async fn talking_about_an_idea_offers_nothing() {
    let t = T::plain();
    t.research("街樹降溫");
    for s in [IDEA, "最近在想論文題目，好煩", "文獻好多，看不完", "實驗又失敗了，好難過", "你覺得這個研究有意思嗎？", "簡報被老師罵了", "我對反照率不太懂"] {
        assert_eq!(t.offer(&[s], json!({})).await, None, "{s}");
    }
    let (t, _) = T::mock(&["聽起來很有意思，你想先看哪一條街？"]);
    let (_, ev) = t.say(&[IDEA], json!({})).await;
    assert_eq!(ev.iter().find(|(n, _)| n == "done").unwrap().1["text"], "聽起來很有意思，你想先看哪一條街？", "the model's own words, no question added");
}

#[tokio::test]
async fn asking_for_a_schedule_carries_the_idea_and_opens_only_on_yes() {
    let t = T::plain();
    let o = t.offer(&[IDEA, "先在一條街試", "幫我排個時程"], json!({})).await.expect("an offer");
    assert_eq!((&o["app"], &o["name"], &o["doing"], &o["ask"]), (&json!("ch"), &json!("L-Chron"), &json!("排時程"), &json!("要開 L-Chron 排時程嗎？")));
    assert!(o.get("research").is_none());
    let url = o["url"].as_str().unwrap().to_string();
    let a = about(&url);
    assert!(a.contains(IDEA) && a.contains("先在一條街試") && a.find(IDEA) < a.find("先在一條街試"), "{a}");
    // he goes on talking: nothing opens
    t.say(&["先不要，我想一下"], json!({ "open": { "app": "ch", "url": url } })).await;
    assert!(t.opened.lock().unwrap().is_empty());
    t.say(&["好"], json!({ "open": { "app": "ch", "url": url } })).await;
    assert_eq!(*t.opened.lock().unwrap(), [("L-Chron".to_string(), Some(url))]);
    // no idea in the conversation: the app, as before
    let t = T::plain();
    let o = t.offer(&["幫我排個時程"], json!({})).await.expect("an offer");
    assert_eq!((&o["app"], o["url"].as_str()), (&json!("ch"), None));
    // a long talk keeps its newest words and stays a link the OS takes
    let long = format!("{IDEA}{}", "很長的說明".repeat(200));
    let t = T::plain();
    let o = t.offer(&[&long, "重點是只看夏天", "幫我排個時程"], json!({})).await.expect("an offer");
    let url = o["url"].as_str().unwrap();
    assert!(url.len() <= 4096 && about(url).contains("重點是只看夏天"), "{}", url.len());
}

#[tokio::test]
async fn each_step_of_a_research_is_offered_where_it_is_done() {
    let t = T::plain();
    let id = t.research("街樹降溫");
    for (said, app, ask) in [
        ("幫我找文獻", "lr", "要開 L-Reader 找《街樹降溫》的文獻嗎？"),
        ("幫我分一下哪些我懂哪些不懂", "kb", "要開 L-Brain 分出《街樹降溫》裡懂和不懂的嗎？"),
        ("幫我做教材", "crs", "要開 L-Course 替《街樹降溫》開一門課嗎？"),
        ("幫我設計實驗", "lb", "要開 L-Lab 設計《街樹降溫》的實驗嗎？"),
        ("開始寫論文", "pc", "要開 L-Paper 寫《街樹降溫》的論文嗎？"),
        ("幫我做簡報", "sc", "要開 L-Slide 做《街樹降溫》的簡報嗎？"),
        ("下一步要做什麼", "kb", "要開 L-Brain 分出《街樹降溫》裡懂和不懂的嗎？"),
        ("我想繼續研究", "kb", "要開 L-Brain 分出《街樹降溫》裡懂和不懂的嗎？"),
    ] {
        let o = t.offer(&[said], json!({})).await.unwrap_or_else(|| panic!("no offer: {said}"));
        assert_eq!((o["app"].as_str(), o["ask"].as_str()), (Some(app), Some(ask)), "{said}");
        assert_eq!((o["research"].as_str(), o["url"].as_str()), (Some(id.as_str()), Some(format!("lore-{app}://research/{id}").as_str())), "{said}");
    }
}

#[tokio::test]
async fn with_several_the_named_one_is_meant_else_he_is_asked_which() {
    let t = T::plain();
    let (a, b) = (t.research("街樹降溫"), t.research("屋頂農園"));
    let o = t.offer(&["幫我找屋頂農園的文獻"], json!({})).await.unwrap();
    assert_eq!((o["research"].as_str(), o["ask"].as_str()), (Some(b.as_str()), Some("要開 L-Reader 找《屋頂農園》的文獻嗎？")));
    let o = t.offer(&["街樹降溫那個我想繼續", "幫我找文獻"], json!({})).await.unwrap();
    assert_eq!(o["research"], json!(a), "named a sentence ago");
    let o = t.offer(&["幫我找文獻"], json!({})).await.unwrap();
    assert_eq!((o["ask"].as_str(), o.get("research"), o.get("url")), (Some("要繼續哪一個研究？"), None, None), "{o}");
    let c: Vec<(&str, &str)> = o["choices"].as_array().unwrap().iter().map(|c| (c["title"].as_str().unwrap(), c["url"].as_str().unwrap())).collect();
    let (ua, ub) = (format!("lore-lr://research/{a}"), format!("lore-lr://research/{b}"));
    assert_eq!(c, [("街樹降溫", ua.as_str()), ("屋頂農園", ub.as_str())]);
}

#[tokio::test]
async fn an_offer_he_let_pass_is_not_made_again() {
    let t = T::plain();
    t.research("街樹降溫");
    assert!(t.offer(&["幫我找文獻"], json!({})).await.is_some());
    let passed = json!({ "asked": ["lr:找文獻"] });
    assert_eq!(t.offer(&["幫我找文獻"], passed.clone()).await, None);
    assert!(t.offer(&["開 L-Reader 找文獻"], passed.clone()).await.is_some(), "he names the app");
    assert_eq!(t.offer(&["幫我做簡報"], passed).await.unwrap()["app"], "sc", "another step is another question");
}

#[tokio::test]
async fn the_model_knows_where_the_research_stands_only_when_it_is_meant() {
    let (t, mock) = T::mock(&["還在第二步喔。", "天氣很好呀。"]);
    t.research("街樹降溫");
    t.say(&["街樹降溫現在到哪了"], json!({})).await;
    t.say(&["今天天氣真好"], json!({})).await;
    let seen = mock.seen.lock().unwrap();
    assert!(seen[0].system.contains("街樹降溫") && seen[0].system.contains("懂與不懂"), "{}", seen[0].system);
    assert!(!seen[1].system.contains("街樹降溫"), "{}", seen[1].system);
}

#[tokio::test]
async fn a_new_idea_does_not_go_to_the_only_research_there_is() {
    let t = T::plain();
    t.research("街樹降溫");
    let said = ["我有個想法：讓機械手臂學會用觸覺插插頭", "幫我把這個想法排個時程"];
    let o = t.offer(&said, json!({})).await.unwrap();
    assert!(about(o["url"].as_str().unwrap()).contains("機械手臂"), "{o}");
    let o = t.offer(&[said[0], "幫我找這個想法的文獻"], json!({})).await.unwrap();
    assert!(!o.to_string().contains("街樹") && o["app"] == "lr", "{o}");
    let o = t.offer(&["幫我找文獻"], json!({})).await.unwrap();
    assert!(o.to_string().contains("街樹"), "{o}");
}
