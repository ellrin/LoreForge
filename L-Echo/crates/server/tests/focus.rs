//! The app in front (`/api/focus`) and chat turns for its functions, against an injected app link
//! (no real app, no ports.json) and the mock model.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use le_server::chat::BREVITY_RULE;
use le_server::focus::Link;
use le_server::llm::Llm;
use le_server::{AppState, Shared};
use lore_llm::MockProvider;
use lore_llm::router::MockFactory;
use lore_shell::focus::{Act, Brief, BriefRequest,Refusal, Turn, TurnDone};
use serde_json::{Value, json};
use tower::ServiceExt;

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            copy_dir(&p, &to.join(e.file_name()));
        } else {
            std::fs::copy(&p, to.join(e.file_name())).unwrap();
        }
    }
}

/// What the fake app saw and what it answers.
#[derive(Default)]
struct Fake {
    alive: AtomicBool,
    briefs: Mutex<Vec<BriefRequest>>,
    turns: Mutex<Vec<TurnDone>>,
    acts: Mutex<Vec<Act>>,
    brief: Mutex<Option<Result<Brief, Refusal>>>,
    act: Mutex<Option<Refusal>>,
}

struct T {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    shared: Shared,
    fake: Arc<Fake>,
}

impl T {
    fn new(llm: Llm) -> T {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().to_path_buf();
        copy_dir(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../private-example/LoreEcho"), &root.join("private-example/LoreEcho"));
        std::fs::create_dir_all(root.join("private")).unwrap();
        let shared = AppState::new(lore_home::Home::at(&root), root.join("web"), llm, None);
        let fake = Arc::new(Fake::default());
        fake.alive.store(true, Ordering::SeqCst);
        let (f1, f2, f3, f4) = (fake.clone(), fake.clone(), fake.clone(), fake.clone());
        shared.focus.with_link(Link {
            brief: Arc::new(move |_, req| {
                f1.briefs.lock().unwrap().push(req.clone());
                f1.brief.lock().unwrap().clone().unwrap_or(Err((500, "no brief set".into())))
            }),
            turn: Arc::new(move |_, done| {
                f2.turns.lock().unwrap().push(done.clone());
                Ok(())
            }),
            act: Arc::new(move |_, act| {
                f3.acts.lock().unwrap().push(act.clone());
                match f3.act.lock().unwrap().clone() {
                    Some(r) => Err(r),
                    None => Ok(()),
                }
            }),
            alive: Arc::new(move |_| f4.alive.load(Ordering::SeqCst)),
        });
        T { _tmp: tmp, root, shared, fake }
    }

    fn mock(replies: Vec<String>) -> (T, Arc<MockProvider>) {
        let m = Arc::new(MockProvider::new(replies).named("mock:local"));
        (T::new(Llm::with_factory(MockFactory::default().with("local:current", m.clone()))), m)
    }

    async fn raw(&self, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Vec<u8>) {
        let mut req = Request::builder().method(method).uri(uri);
        let body = match body {
            Some(b) => {
                req = req.header("content-type", "application/json");
                Body::from(b.to_string())
            }
            None => Body::empty(),
        };
        let res = le_server::router_isolated(self.shared.clone()).oneshot(req.body(body).unwrap()).await.unwrap();
        let st = res.status();
        (st, res.into_body().collect().await.unwrap().to_bytes().to_vec())
    }

    async fn json(&self, method: &str, uri: &str, body: Option<Value>) -> (StatusCode, Value) {
        let (s, b) = self.raw(method, uri, body).await;
        (s, serde_json::from_slice(&b).unwrap_or(Value::Null))
    }
}

fn report(app: &str) -> Value {
    json!({
        "app": app, "port": 9, "name": "L-Reader", "doc": "paper-1", "title": "A Paper", "state": { "page": 3 },
        "functions": [
            { "id": "translate", "label": "翻譯", "kind": "talk", "needs": "selection" },
            { "id": "ask", "label": "問", "kind": "talk", "typed": true },
            { "id": "page", "label": "改頁", "kind": "mode" }
        ]
    })
}

fn sse(body: &[u8]) -> Vec<(String, Value)> {
    String::from_utf8_lossy(body)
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
        .collect()
}

fn selection(app: &str) -> Value {
    json!({ "request": "r1", "app": app, "port": 9, "doc": "paper-1", "text": "attention", "scope": "段落" })
}

#[tokio::test]
async fn focus_report_is_kept_and_listed() {
    let t = T::new(Llm::none());
    assert_eq!(t.json("GET", "/api/focus", None).await.1, json!({ "open": false }));
    let before = tree(&t.root);
    let (s, b) = t.json("POST", "/api/focus", Some(report("lr"))).await;
    assert_eq!((s, b), (StatusCode::OK, json!({ "ok": true })));
    let (_, g) = t.json("GET", "/api/focus", None).await;
    assert_eq!(g["open"], true);
    assert_eq!((g["app"].as_str(), g["name"].as_str(), g["doc"].as_str(), g["title"].as_str()), (Some("lr"), Some("L-Reader"), Some("paper-1"), Some("A Paper")));
    assert_eq!(g["functions"].as_array().unwrap().len(), 3);
    assert!(g.get("state").is_none() && g.get("port").is_none());
    assert_eq!(t.shared.focus.current().unwrap().app, "lr");
    // nothing on disk
    assert_eq!(tree(&t.root), before);
}

#[tokio::test]
async fn a_second_app_takes_over_and_ends_the_other_apps_selection() {
    let t = T::new(Llm::none());
    t.json("POST", "/api/focus", Some(report("lr"))).await;
    assert_eq!(t.json("POST", "/api/selection", Some(selection("lr"))).await.0, StatusCode::OK);
    assert_eq!(t.json("GET", "/api/selection", None).await.1["open"], true);
    t.json("POST", "/api/focus", Some(report("sc"))).await;
    assert_eq!(t.json("GET", "/api/focus", None).await.1["app"], "sc");
    assert_eq!(t.json("GET", "/api/selection", None).await.1["open"], false);
}

#[tokio::test]
async fn the_same_app_keeps_its_selection() {
    let t = T::new(Llm::none());
    t.json("POST", "/api/focus", Some(report("lr"))).await;
    t.json("POST", "/api/selection", Some(selection("lr"))).await;
    t.json("POST", "/api/focus", Some(report("lr"))).await;
    assert_eq!(t.json("GET", "/api/selection", None).await.1["open"], true);
}

#[tokio::test]
async fn a_dead_app_is_dropped() {
    let t = T::new(Llm::none());
    t.json("POST", "/api/focus", Some(report("lr"))).await;
    assert!(t.shared.focus.current().is_some());
    t.fake.alive.store(false, Ordering::SeqCst);
    assert_eq!(t.json("GET", "/api/focus", None).await.1, json!({ "open": false }));
    assert!(t.shared.focus.current().is_none());
    t.fake.alive.store(true, Ordering::SeqCst);
    assert!(t.shared.focus.current().is_none(), "forgotten for good");
}

#[tokio::test]
async fn bad_reports_are_refused() {
    let t = T::new(Llm::none());
    let with = |f: &dyn Fn(&mut Value)| {
        let mut r = report("lr");
        f(&mut r);
        r
    };
    let many: Vec<Value> = (0..9).map(|i| json!({ "id": format!("f{i}"), "label": "x", "kind": "talk" })).collect();
    let cases = vec![
        with(&|r| r["app"] = json!("Bad App")),
        with(&|r| r["app"] = json!("")),
        with(&|r| r["name"] = json!("")),
        with(&|r| r["name"] = json!("字".repeat(41))),
        with(&|r| r["port"] = json!(0)),
        with(&|r| r["functions"] = json!(many)),
        with(&|r| r["functions"][0]["id"] = json!("Upper")),
        with(&|r| r["functions"][0]["id"] = json!("")),
        with(&|r| r["functions"][0]["id"] = json!("a".repeat(25))),
        with(&|r| r["functions"][0]["label"] = json!("")),
        with(&|r| r["functions"][0]["label"] = json!("字".repeat(13))),
        with(&|r| r["doc"] = json!("d".repeat(1001))),
        with(&|r| r["title"] = json!("t".repeat(1001))),
    ];
    for c in cases {
        let (s, b) = t.json("POST", "/api/focus", Some(c.clone())).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{c}");
        assert!(b["error"].is_string());
    }
    assert!(t.shared.focus.current().is_none());
    // the limits themselves are fine
    let ok = with(&|r| {
        r["name"] = json!("字".repeat(40));
        r["functions"][0]["id"] = json!("a-1".repeat(8));
        r["functions"][0]["label"] = json!("字".repeat(12));
    });
    assert_eq!(t.json("POST", "/api/focus", Some(ok)).await.0, StatusCode::OK);
}

#[tokio::test]
async fn focus_events_send_the_current_app_and_changes() {
    let t = T::new(Llm::none());
    t.json("POST", "/api/focus", Some(report("lr"))).await;
    let req = Request::builder().uri("/api/focus/events").body(Body::empty()).unwrap();
    let res = le_server::router_isolated(t.shared.clone()).oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    assert!(res.headers()["content-type"].to_str().unwrap().starts_with("text/event-stream"));
    let mut body = res.into_body();
    async fn next(body: &mut Body, secs: u64) -> (String, Value) {
        let mut text = String::new();
        loop {
            let f = tokio::time::timeout(Duration::from_secs(secs), body.frame()).await.expect("an event in time").expect("stream open").unwrap();
            if let Ok(d) = f.into_data() {
                text.push_str(&String::from_utf8_lossy(&d));
                if let Some(e) = sse(text.as_bytes()).into_iter().find(|(n, _)| n == "focus") {
                    return e;
                }
            }
        }
    }
    let (name, first) = next(&mut body, 2).await;
    assert_eq!(name, "focus");
    assert_eq!(first["app"], "lr");
    // a change
    t.json("POST", "/api/focus", Some(report("sc"))).await;
    assert_eq!(next(&mut body, 2).await.1["app"], "sc");
    // the app closes: found by the liveness check
    t.fake.alive.store(false, Ordering::SeqCst);
    assert_eq!(next(&mut body, 6).await.1, json!({ "open": false }));
}

#[tokio::test]
async fn act_only_for_mode_functions() {
    let t = T::new(Llm::none());
    let (s, e) = t.json("POST", "/api/focus/act", Some(json!({ "function": "page" }))).await;
    assert_eq!((s, e["error"].as_str()), (StatusCode::CONFLICT, Some("沒有在前面的 App")));
    t.json("POST", "/api/focus", Some(report("lr"))).await;
    assert_eq!(t.json("POST", "/api/focus/act", Some(json!({ "function": "ask" }))).await.0, StatusCode::NOT_FOUND, "a talk function");
    assert_eq!(t.json("POST", "/api/focus/act", Some(json!({ "function": "nope" }))).await.0, StatusCode::NOT_FOUND);
    assert!(t.fake.acts.lock().unwrap().is_empty());
    let (s, b) = t.json("POST", "/api/focus/act", Some(json!({ "function": "page" }))).await;
    assert_eq!((s, b), (StatusCode::OK, json!({ "ok": true })));
    assert_eq!(t.fake.acts.lock().unwrap()[0].function, "page");
}

#[tokio::test]
async fn act_passes_the_apps_refusal_through() {
    let t = T::new(Llm::none());
    t.json("POST", "/api/focus", Some(report("lr"))).await;
    *t.fake.act.lock().unwrap() = Some((409, "沒有開著的頁面".into()));
    let (s, e) = t.json("POST", "/api/focus/act", Some(json!({ "function": "page" }))).await;
    assert_eq!((s, e["error"].as_str()), (StatusCode::CONFLICT, Some("沒有開著的頁面")));
    *t.fake.act.lock().unwrap() = Some((0, "x".into()));
    let (s, e) = t.json("POST", "/api/focus/act", Some(json!({ "function": "page" }))).await;
    assert_eq!((s, e["error"].as_str()), (StatusCode::BAD_GATEWAY, Some("要求的 App 已經關了")));
}

fn brief() -> Brief {
    Brief {
        rules: "只用繁體中文，兩句內。".into(),
        context: "段落：We use attention.".into(),
        message: "解釋這段".into(),
        history: vec![Turn { role: "user".into(), text: "上一題".into() }, Turn { role: "assistant".into(), text: "上一答".into() }],
        persona: false,
        draft: false,
        draft_mark: String::new(),
        draft_record: serde_json::Value::Null,
        record: json!({ "turn": 7 }),
    }
}

fn chat_body(extra: Value) -> Value {
    let mut b = json!({ "messages": [{ "role": "user", "text": "頁面自己的舊問題" }, { "role": "assistant", "text": "頁面自己的舊回答" }, { "role": "user", "text": "請解釋" }], "app": { "function": "ask" } });
    for (k, v) in extra.as_object().unwrap() {
        b[k] = v.clone();
    }
    b
}

#[tokio::test]
async fn app_turn_uses_the_brief_and_hands_the_turn_back() {
    let (t, mock) = T::mock(vec!["這是注意力。".into()]);
    t.json("POST", "/api/focus", Some(report("lr"))).await;
    *t.fake.brief.lock().unwrap() = Some(Ok(brief()));
    let (s, b) = t.raw("POST", "/api/chat", Some(chat_body(json!({})))).await;
    assert_eq!(s, StatusCode::OK);
    let ev = sse(&b);
    assert_eq!(ev.last().unwrap().0, "done");
    let seen = mock.seen.lock().unwrap();
    let req = &seen[0];
    assert_eq!(req.system, "只用繁體中文，兩句內。");
    assert!(!req.system.contains(BREVITY_RULE));
    let texts: Vec<String> = req.messages.iter().map(|m| m.text().to_string()).collect();
    assert_eq!(texts, ["上一題", "上一答", "段落：We use attention.\n\n解釋這段"]);
    // the app was asked with what he typed and where he is
    let asked = t.fake.briefs.lock().unwrap()[0].clone();
    assert_eq!((asked.function.as_str(), asked.doc.as_str(), asked.question.as_str()), ("ask", "paper-1", "請解釋"));
    assert_eq!(asked.state, json!({ "page": 3 }));
    // handed back (after the reply: wait a moment for the spawned call)
    for _ in 0..50 {
        if !t.fake.turns.lock().unwrap().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let turns = t.fake.turns.lock().unwrap();
    assert_eq!(turns.len(), 1);
    let d = &turns[0];
    assert_eq!((d.function.as_str(), d.doc.as_str(), d.answer.as_str(), d.question.as_str()), ("ask", "paper-1", "這是注意力。", "解釋這段"));
    assert_eq!(d.record, json!({ "turn": 7 }));
    assert!(!d.engine.is_empty());
}

#[tokio::test]
async fn app_turn_without_an_app_in_front_is_409() {
    let (t, mock) = T::mock(vec!["x".into()]);
    let (s, e) = t.json("POST", "/api/chat", Some(chat_body(json!({})))).await;
    assert_eq!((s, e["error"].as_str()), (StatusCode::CONFLICT, Some("沒有在前面的 App")));
    assert!(mock.seen.lock().unwrap().is_empty());
}

#[tokio::test]
async fn app_turn_for_an_unknown_function_is_404() {
    let (t, mock) = T::mock(vec!["x".into()]);
    t.json("POST", "/api/focus", Some(report("lr"))).await;
    for f in ["nope", "page"] {
        let (s, e) = t.json("POST", "/api/chat", Some(chat_body(json!({ "app": { "function": f } })))).await;
        assert_eq!((s, e["error"].as_str()), (StatusCode::NOT_FOUND, Some("沒有這個功能")), "{f}");
    }
    assert!(mock.seen.lock().unwrap().is_empty() && t.fake.briefs.lock().unwrap().is_empty());
}

#[tokio::test]
async fn the_apps_refusal_passes_through() {
    let (t, mock) = T::mock(vec!["x".into()]);
    t.json("POST", "/api/focus", Some(report("lr"))).await;
    *t.fake.brief.lock().unwrap() = Some(Err((400, "先選一段文字".into())));
    let (s, e) = t.json("POST", "/api/chat", Some(chat_body(json!({})))).await;
    assert_eq!((s, e["error"].as_str()), (StatusCode::BAD_REQUEST, Some("先選一段文字")));
    *t.fake.brief.lock().unwrap() = Some(Err((0, "x".into())));
    let (s, e) = t.json("POST", "/api/chat", Some(chat_body(json!({})))).await;
    assert_eq!((s, e["error"].as_str()), (StatusCode::BAD_GATEWAY, Some("要求的 App 已經關了")));
    assert!(mock.seen.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_selection_from_another_app_is_not_sent() {
    let (t, _mock) = T::mock(vec!["a".into(), "b".into(), "c".into()]);
    t.json("POST", "/api/focus", Some(report("lr"))).await;
    *t.fake.brief.lock().unwrap() = Some(Ok(brief()));
    let sel = json!({ "text": "attention", "scope": "段落", "context": "ctx" });
    // the open selection is another app's
    t.json("POST", "/api/selection", Some(selection("sc"))).await;
    t.raw("POST", "/api/chat", Some(chat_body(json!({ "selection": sel })))).await;
    assert!(t.fake.briefs.lock().unwrap()[0].selection.is_none());
    // the same app's selection goes on
    t.json("POST", "/api/selection", Some(selection("lr"))).await;
    t.raw("POST", "/api/chat", Some(chat_body(json!({ "selection": sel })))).await;
    let picked = t.fake.briefs.lock().unwrap()[1].selection.clone().unwrap();
    assert_eq!((picked.text.as_str(), picked.scope.as_str(), picked.context.as_str()), ("attention", "段落", "ctx"));
}

#[tokio::test]
async fn a_failed_reply_hands_nothing_back() {
    // no replies left: the mock errors
    let (t, _mock) = T::mock(vec![]);
    t.json("POST", "/api/focus", Some(report("lr"))).await;
    *t.fake.brief.lock().unwrap() = Some(Ok(brief()));
    let (s, b) = t.raw("POST", "/api/chat", Some(chat_body(json!({})))).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(sse(&b).last().unwrap().0, "error");
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert!(t.fake.turns.lock().unwrap().is_empty());
    // a blank reply is not handed back either
    let (t, _mock) = T::mock(vec!["  ".into()]);
    t.json("POST", "/api/focus", Some(report("lr"))).await;
    *t.fake.brief.lock().unwrap() = Some(Ok(brief()));
    t.raw("POST", "/api/chat", Some(chat_body(json!({})))).await;
    tokio::time::sleep(Duration::from_millis(150)).await;
    assert!(t.fake.turns.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_plain_turn_is_unchanged() {
    let (t, mock) = T::mock(vec!["好。".into()]);
    // an app in front does not change a turn without `app`
    t.json("POST", "/api/focus", Some(report("lr"))).await;
    let (s, b) = t.raw("POST", "/api/chat", Some(json!({ "messages": [{ "role": "user", "text": "嗨" }] }))).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(sse(&b).last().unwrap().0, "done");
    assert!(mock.seen.lock().unwrap()[0].system.contains(BREVITY_RULE));
    assert!(t.fake.briefs.lock().unwrap().is_empty() && t.fake.turns.lock().unwrap().is_empty());
    // and an empty message is still refused
    assert_eq!(t.json("POST", "/api/chat", Some(json!({ "messages": [] }))).await.0, StatusCode::BAD_REQUEST);
}

fn draft_brief() -> Brief {
    Brief { draft: true, draft_mark: String::new(), draft_record: serde_json::Value::Null, record: json!({ "note": "n1" }), ..brief() }
}

/// Run a draft turn and return its `done` event.
async fn draft_turn(t: &T) -> Value {
    t.json("POST", "/api/focus", Some(report("lr"))).await;
    *t.fake.brief.lock().unwrap() = Some(Ok(draft_brief()));
    let (s, b) = t.raw("POST", "/api/chat", Some(chat_body(json!({})))).await;
    assert_eq!(s, StatusCode::OK);
    let ev = sse(&b);
    let last = ev.last().unwrap();
    assert_eq!(last.0, "done");
    last.1.clone()
}

#[tokio::test]
async fn a_draft_turn_is_not_handed_back_by_itself() {
    let (t, _) = T::mock(vec!["草稿。".into()]);
    let done = draft_turn(&t).await;
    assert_eq!(done["draft"], json!(true));
    assert_eq!(done["text"], "草稿。");
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(t.fake.turns.lock().unwrap().is_empty());
}

#[tokio::test]
async fn a_plain_app_turn_is_still_handed_back() {
    let (t, _) = T::mock(vec!["答。".into()]);
    t.json("POST", "/api/focus", Some(report("lr"))).await;
    *t.fake.brief.lock().unwrap() = Some(Ok(brief()));
    let (_, b) = t.raw("POST", "/api/chat", Some(chat_body(json!({})))).await;
    let ev = sse(&b);
    assert!(ev.last().unwrap().1.get("draft").is_none());
    for _ in 0..50 {
        if !t.fake.turns.lock().unwrap().is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(t.fake.turns.lock().unwrap().len(), 1);
    assert_eq!(t.json("POST", "/api/focus/keep", Some(json!({ "answer": "x" }))).await.0, StatusCode::CONFLICT);
}

#[tokio::test]
async fn keep_hands_back_what_he_confirmed() {
    let (t, _) = T::mock(vec!["草稿。".into()]);
    draft_turn(&t).await;
    let (s, v) = t.json("POST", "/api/focus/keep", Some(json!({ "answer": "改過的筆記" }))).await;
    assert_eq!((s, v), (StatusCode::OK, json!({ "ok": true })));
    {
        let turns = t.fake.turns.lock().unwrap();
        assert_eq!(turns.len(), 1);
        let d = &turns[0];
        assert_eq!((d.function.as_str(), d.doc.as_str(), d.answer.as_str(), d.question.as_str()), ("ask", "paper-1", "改過的筆記", "解釋這段"));
        assert_eq!(d.record, json!({ "note": "n1" }));
        assert!(!d.engine.is_empty());
    }
    // kept once: nothing pending any more
    assert_eq!(t.json("POST", "/api/focus/keep", Some(json!({ "answer": "x" }))).await.0, StatusCode::CONFLICT);
}

#[tokio::test]
async fn keep_without_a_draft_is_409() {
    let (t, _) = T::mock(vec!["x".into()]);
    t.json("POST", "/api/focus", Some(report("lr"))).await;
    let (s, e) = t.json("POST", "/api/focus/keep", Some(json!({ "answer": "x" }))).await;
    assert_eq!((s, e["error"].as_str()), (StatusCode::CONFLICT, Some("沒有等你確認的草稿")));
    assert!(t.fake.turns.lock().unwrap().is_empty());
}

#[tokio::test]
async fn keep_refuses_blank_and_too_long() {
    let (t, _) = T::mock(vec!["草稿。".into()]);
    draft_turn(&t).await;
    let (s, e) = t.json("POST", "/api/focus/keep", Some(json!({ "answer": "  \n" }))).await;
    assert_eq!((s, e["error"].as_str()), (StatusCode::BAD_REQUEST, Some("內容是空的")));
    let (s, e) = t.json("POST", "/api/focus/keep", Some(json!({ "answer": "字".repeat(8001) }))).await;
    assert_eq!((s, e["error"].as_str()), (StatusCode::BAD_REQUEST, Some("內容太長")));
    assert!(t.fake.turns.lock().unwrap().is_empty());
    // 8000 is allowed, and the draft was still pending
    assert_eq!(t.json("POST", "/api/focus/keep", Some(json!({ "answer": "字".repeat(8000) }))).await.0, StatusCode::OK);
}

#[tokio::test]
async fn the_apps_refusal_to_keep_passes_through() {
    let (t, _) = T::mock(vec!["草稿。".into()]);
    draft_turn(&t).await;
    let mut link = Link { brief: Arc::new(|_, _| Err((500, "no".into()))), turn: Arc::new(|_, _| Err((409, "筆記已經改過".into()))), act: Arc::new(|_, _| Ok(())), alive: Arc::new(|_| true) };
    t.shared.focus.with_link(link.clone());
    let (s, e) = t.json("POST", "/api/focus/keep", Some(json!({ "answer": "x" }))).await;
    assert_eq!((s, e["error"].as_str()), (StatusCode::CONFLICT, Some("筆記已經改過")));
    link.turn = Arc::new(|_, _| Err((0, "gone".into())));
    t.shared.focus.with_link(link.clone());
    let (s, e) = t.json("POST", "/api/focus/keep", Some(json!({ "answer": "x" }))).await;
    assert_eq!((s, e["error"].as_str()), (StatusCode::BAD_GATEWAY, Some("要求的 App 已經關了")));
    // still pending: he can try again
    link.turn = Arc::new(|_, _| Ok(()));
    t.shared.focus.with_link(link);
    assert_eq!(t.json("POST", "/api/focus/keep", Some(json!({ "answer": "x" }))).await.0, StatusCode::OK);
}

#[tokio::test]
async fn a_draft_waits_while_he_looks_at_another_app() {
    let (t, _) = T::mock(vec!["草稿。".into()]);
    draft_turn(&t).await;
    t.json("POST", "/api/focus", Some(report("sc"))).await;
    // not kept into the app he is looking at
    assert_eq!(t.json("POST", "/api/focus/keep", Some(json!({ "answer": "x" }))).await.0, StatusCode::CONFLICT);
    // there again when the first app comes back
    t.json("POST", "/api/focus", Some(report("lr"))).await;
    assert_eq!(t.json("POST", "/api/focus/keep", Some(json!({ "answer": "x" }))).await.0, StatusCode::OK);
    // dropped when the app is gone
    let (t, _) = T::mock(vec!["草稿。".into()]);
    draft_turn(&t).await;
    t.fake.alive.store(false, Ordering::SeqCst);
    assert_eq!(t.json("POST", "/api/focus/keep", Some(json!({ "answer": "x" }))).await.0, StatusCode::CONFLICT);
    t.fake.alive.store(true, Ordering::SeqCst);
    assert_eq!(t.json("POST", "/api/focus/keep", Some(json!({ "answer": "x" }))).await.0, StatusCode::CONFLICT);
    assert!(t.fake.turns.lock().unwrap().is_empty());
}

#[tokio::test]
async fn drop_forgets_the_draft() {
    let (t, _) = T::mock(vec!["草稿。".into()]);
    draft_turn(&t).await;
    assert_eq!(t.json("POST", "/api/focus/drop", None).await, (StatusCode::OK, json!({ "ok": true })));
    assert_eq!(t.json("POST", "/api/focus/keep", Some(json!({ "answer": "x" }))).await.0, StatusCode::CONFLICT);
    // dropping with nothing pending is fine
    assert_eq!(t.json("POST", "/api/focus/drop", None).await.0, StatusCode::OK);
}

/// Every file under `dir` (to show nothing was written).
fn tree(dir: &Path) -> Vec<PathBuf> {
    let mut out = vec![];
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).unwrap().flatten() {
            out.push(e.path());
            if e.path().is_dir() {
                stack.push(e.path());
            }
        }
    }
    out.sort();
    out
}

/// The model decides: a reply that begins with the brief's mark is a draft (he asked, in any
/// words, for something to be kept). The mark is taken off, nothing is handed back by itself, and
/// what he confirms goes back under the brief's `draft_record`. A reply without the mark is an
/// ordinary answer, handed back under `record`.
#[tokio::test]
async fn a_reply_that_begins_with_the_mark_is_a_draft_he_confirms() {
    let marked = || Brief { draft_mark: "〔註記〕".into(), draft_record: json!({ "kind": "note", "page": 3 }), ..brief() };
    let (t, _) = T::mock(vec!["〔註記〕\n文法錯誤".into()]);
    t.json("POST", "/api/focus", Some(report("lr"))).await;
    *t.fake.brief.lock().unwrap() = Some(Ok(marked()));
    let (s, b) = t.raw("POST", "/api/chat", Some(chat_body(json!({})))).await;
    assert_eq!(s, StatusCode::OK);
    let ev = sse(&b);
    let done = &ev.last().unwrap().1;
    assert_eq!((done["draft"].as_bool(), done["text"].as_str()), (Some(true), Some("文法錯誤")), "{done}");
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert!(t.fake.turns.lock().unwrap().is_empty(), "not kept until he confirms");
    let (s, _) = t.json("POST", "/api/focus/keep", Some(json!({ "answer": "文法錯誤" }))).await;
    assert_eq!(s, StatusCode::OK);
    let turns = t.fake.turns.lock().unwrap().clone();
    assert_eq!(turns.len(), 1);
    assert_eq!((turns[0].answer.as_str(), &turns[0].record), ("文法錯誤", &json!({ "kind": "note", "page": 3 })));

    // no mark: an ordinary answer, handed back by itself under the plain record
    let (t, _) = T::mock(vec!["這段在說信心不等於位置。".into()]);
    t.json("POST", "/api/focus", Some(report("lr"))).await;
    *t.fake.brief.lock().unwrap() = Some(Ok(marked()));
    let (_, b) = t.raw("POST", "/api/chat", Some(chat_body(json!({})))).await;
    assert!(sse(&b).last().unwrap().1.get("draft").is_none());
    tokio::time::sleep(Duration::from_millis(200)).await;
    let turns = t.fake.turns.lock().unwrap().clone();
    assert_eq!((turns.len(), &turns[0].record), (1, &json!({ "turn": 7 })));
}

#[tokio::test]
async fn app_turn_carries_short_cross_app_memory_when_switching_apps() {
    let (t, mock) = T::mock(vec!["好的，接續剛剛在 L-Paper 的討論。".into()]);
    t.json("POST", "/api/focus", Some(report("lr"))).await;
    *t.fake.brief.lock().unwrap() = Some(Ok(brief()));
    let body = json!({
        "messages": [
            { "role": "user", "text": "我的摘要第一句太長了", "app": "pc", "app_name": "L-Paper", "doc_title": "Draft 1" },
            { "role": "assistant", "text": "可以先刪掉開頭的鋪陳。", "app": "pc", "app_name": "L-Paper", "doc_title": "Draft 1" },
            { "role": "user", "text": "這篇論文是怎麼寫摘要第一句的？", "app": "lr", "app_name": "L-Reader", "doc_title": "A Paper" }
        ],
        "app": { "function": "ask" }
    });
    let (s, _) = t.raw("POST", "/api/chat", Some(body)).await;
    assert_eq!(s, StatusCode::OK);
    let seen = mock.seen.lock().unwrap();
    let sys = &seen[0].system;
    assert!(sys.contains("跨應用程式脈絡"), "{sys}");
    assert!(sys.contains("L-Paper（Draft 1）"), "{sys}");
    assert!(sys.contains("L-Reader（A Paper）"), "{sys}");
    assert!(sys.contains("可以先刪掉開頭的鋪陳"));
}

#[tokio::test]
async fn invoke_updates_focus_seats_into_room_emits_desktop_event_and_pushes_sse() {
    let tmp = tempfile::tempdir().unwrap();
    let root = tmp.path().to_path_buf();
    copy_dir(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../private-example/LoreEcho"),
        &root.join("private-example/LoreEcho"),
    );
    std::fs::create_dir_all(root.join("private")).unwrap();

    let events_seen: Arc<Mutex<Vec<le_server::DesktopEvent>>> = Arc::default();
    let ev_sink = events_seen.clone();
    let hook: le_server::DesktopHook = Arc::new(move |ev| ev_sink.lock().unwrap().push(ev));
    let shared = AppState::new(lore_home::Home::at(&root), root.join("web"), Llm::none(), Some(hook));
    shared.focus.with_link(Link {
        brief: Arc::new(|_, _| Err((500, "unused".into()))),
        turn: Arc::new(|_, _| Ok(())),
        act: Arc::new(|_, _| Ok(())),
        alive: Arc::new(|_| true),
    });

    // Place window initially over `clear` so invoke must seat it into `room`.
    shared
        .save_window(&le_server::store::WindowPatch {
            x: Some(700.0 + 620.0 - 64.0),
            y: Some(180.0 + 620.0 - 64.0),
            expanded: Some(false),
            w: Some(620.0),
            h: Some(620.0),
        })
        .unwrap();

    let app = le_server::router_isolated(shared.clone());
    // Subscribe to SSE before invoking.
    let sse_res = app
        .clone()
        .oneshot(Request::builder().uri("/api/focus/events").body(Body::empty()).unwrap())
        .await
        .unwrap();
    assert_eq!(sse_res.status(), StatusCode::OK);
    let mut sse_body = sse_res.into_body();

    let invoke_payload = json!({
        "app": "ch",
        "port": 7888,
        "name": "L-Chron",
        "doc": "p_gait",
        "title": "Gait Study",
        "state": { "view": "overview" },
        "functions": [
            { "id": "discuss", "label": "討論排程", "kind": "talk", "typed": true }
        ],
        "function": "discuss",
        "prompt": "幫我排這個專案的里程碑",
        "clear": { "x": 0.0, "y": 0.0, "w": 1000.0, "h": 800.0 },
        "room": { "x": 1000.0, "y": 0.0, "w": 340.0, "h": 800.0 }
    });
    let req = Request::builder()
        .method("POST")
        .uri("/api/invoke")
        .header("content-type", "application/json")
        .body(Body::from(invoke_payload.to_string()))
        .unwrap();
    let res = app.clone().oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::OK);
    let body: Value = serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(body["ok"], true);
    let seq = body["seq"].as_u64().unwrap();
    assert!(seq >= 1);

    // Focus updated via InvokeForward::to_focus_report().
    let cur = shared.focus.current().expect("focus updated");
    assert_eq!((cur.app.as_str(), cur.doc.as_str(), cur.title.as_str()), ("ch", "p_gait", "Gait Study"));

    // Window expanded and seated inside `room` without covering `clear`.
    let win = shared.window();
    assert!(win.expanded);
    let (ww, wh) = win.size();
    let left = win.x.unwrap() + 64.0 - ww;
    assert!(left >= 1000.0 - 1.0, "window seated inside room without covering clear: left={left}, w={ww}, h={wh}");
    assert!(events_seen.lock().unwrap().contains(&le_server::DesktopEvent::Expanded(true)));

    // Pending invoke available via GET /api/invoke and pushed on SSE `invoke`.
    let get_inv = app
        .clone()
        .oneshot(Request::builder().uri("/api/invoke").body(Body::empty()).unwrap())
        .await
        .unwrap();
    let inv_json: Value = serde_json::from_slice(&get_inv.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(inv_json["pending"]["app"], "ch");
    assert_eq!(inv_json["pending"]["function"], "discuss");
    assert_eq!(inv_json["pending"]["prompt"], "幫我排這個專案的里程碑");

    let mut collected = String::new();
    let mut got_invoke = None;
    for _ in 0..8 {
        let frame = tokio::time::timeout(Duration::from_secs(2), sse_body.frame())
            .await
            .expect("sse event in time")
            .expect("stream open")
            .unwrap();
        if let Ok(d) = frame.into_data() {
            collected.push_str(&String::from_utf8_lossy(&d));
            if let Some((_, payload)) = sse(collected.as_bytes()).into_iter().find(|(n, _)| n == "invoke") {
                got_invoke = Some(payload);
                break;
            }
        }
    }
    let got_invoke = got_invoke.expect("received invoke SSE event");
    assert_eq!(got_invoke["seq"], seq);
    assert_eq!(got_invoke["function"], "discuss");
    assert_eq!(got_invoke["prompt"], "幫我排這個專案的里程碑");

    // Acknowledge clears pending invoke.
    let ack_req = Request::builder()
        .method("POST")
        .uri("/api/invoke/ack")
        .header("content-type", "application/json")
        .body(Body::from(json!({ "seq": seq }).to_string()))
        .unwrap();
    let ack_res = app.clone().oneshot(ack_req).await.unwrap();
    assert_eq!(ack_res.status(), StatusCode::OK);
    let after = app
        .clone()
        .oneshot(Request::builder().uri("/api/invoke").body(Body::empty()).unwrap())
        .await
        .unwrap();
    let after_json: Value = serde_json::from_slice(&after.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert!(after_json["pending"].is_null());
}
