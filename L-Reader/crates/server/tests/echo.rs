//! L-Reader's L-Echo host (`lr_server::echo::ReaderHost`), offline: a temp library and workspace,
//! a synthetic paper and its synthetic page text. The `Host` methods are called directly.

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use lore_shell::focus::{BriefRequest, Host, Kind, Needs, Picked, TurnDone};
use lr_core::config::{Config, EngineConfig};
use lr_server::Shared;
use lr_server::echo::ReaderHost;
use serde_json::{Value, json};
use tower::ServiceExt;

struct Env {
    _dir: tempfile::TempDir,
    shared: Shared,
    host: std::sync::Arc<ReaderHost>,
    sha: String,
}

fn config(root: &std::path::Path) -> Config {
    Config {
        library: root.join("library"),
        exports: root.join("exports"),
        kb_url: "http://127.0.0.1:1".into(),
        claude_model: None,
        engine: EngineConfig { url: None, model: None },
        app_dir: None,
    }
}

async fn call(app: &axum::Router, method: &str, uri: &str, body: Option<Value>, raw: Option<Vec<u8>>) -> (StatusCode, Value) {
    let mut req = Request::builder().method(method).uri(uri);
    let body = if let Some(b) = body {
        req = req.header("content-type", "application/json");
        Body::from(serde_json::to_vec(&b).unwrap())
    } else if let Some(r) = raw {
        Body::from(r)
    } else {
        Body::empty()
    };
    let res = app.clone().oneshot(req.body(body).unwrap()).await.unwrap();
    let st = res.status();
    let bytes = res.into_body().collect().await.unwrap().to_bytes().to_vec();
    (st, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

/// A paper in a temp library; `read` = the page posted its text and the paragraphs were built.
async fn env(read: bool) -> Env {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_path_buf();
    let shared = lr_server::state(config(&root), root.join("ws"), lr_server::repo_dir().join("web"), true);
    let app = lr_server::router(shared.clone());
    let (s, v) = call(&app, "POST", "/api/papers/import?name=demo.pdf", None, Some(lr_core::synth::demo_paper())).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    let sha = v["paper"]["sha256"].as_str().unwrap().to_string();
    if read {
        let text = serde_json::to_value(lr_core::synth::paper_text(&lr_core::synth::demo_lines())).unwrap();
        let (s, v) = call(&app, "POST", &format!("/api/papers/{sha}/read"), Some(text), None).await;
        assert_eq!(s, StatusCode::OK, "{v}");
        // listing the paragraphs builds them (no model)
        let (s, v) = call(&app, "GET", &format!("/api/papers/{sha}/paragraphs"), None, None).await;
        assert_eq!(s, StatusCode::OK, "{v}");
    }
    Env { host: ReaderHost::new(shared.clone()), shared, _dir: dir, sha }
}

fn req(e: &Env, function: &str, state: Value, selection: Option<Picked>, question: &str) -> BriefRequest {
    BriefRequest { function: function.into(), doc: e.sha.clone(), state, selection, question: question.into() }
}

fn picked(text: &str, scope: &str, context: &str) -> Picked {
    Picked { text: text.into(), scope: scope.into(), context: context.into() }
}

fn title(e: &Env) -> String {
    e.shared.papers.meta(&e.sha).unwrap().unwrap().title
}

/// The first paragraph of the paper (id, page, text).
fn first_paragraph(e: &Env) -> (String, u32, String) {
    let ps = e.shared.paras.lock().unwrap().get(&e.sha).cloned().unwrap();
    let p = ps.iter().find(|p| p.words > 5).unwrap();
    (p.id.clone(), p.page(), p.text.clone())
}

#[tokio::test]
async fn functions_for_a_known_paper_and_none_otherwise() {
    let e = env(false).await;
    let f = e.host.functions(&e.sha, &json!({ "page": 1 }));
    let ids: Vec<&str> = f.iter().map(|f| f.id.as_str()).collect();
    assert_eq!(ids, ["ask", "translate", "explain", "summary", "note"]);
    let labels: Vec<&str> = f.iter().map(|f| f.label.as_str()).collect();
    assert_eq!(labels, ["問問題", "翻譯", "解釋", "摘要", "做註記"]);
    let icons: Vec<&str> = f.iter().map(|f| f.icon.as_str()).collect();
    assert_eq!(icons, ["chat", "languages", "spark", "listUl", "pen"]);
    assert!(f.iter().all(|f| f.kind == Kind::Talk));
    assert_eq!(f.iter().map(|f| f.needs).collect::<Vec<_>>(), [Needs::Doc, Needs::Doc, Needs::Doc, Needs::Doc, Needs::Selection]);
    // at a paragraph a note has its passage without a selection
    assert_eq!(e.host.functions(&e.sha, &json!({ "page": 1, "paragraph": "p1" }))[4].needs, Needs::Doc);
    assert_eq!(f.iter().map(|f| f.typed).collect::<Vec<_>>(), [true, false, false, false, false]);
    assert!(e.host.functions("", &Value::Null).is_empty());
    assert!(e.host.functions("not-a-sha", &Value::Null).is_empty());
    assert!(e.host.functions(&"a".repeat(64), &Value::Null).is_empty(), "a valid sha without metadata");
}

#[tokio::test]
async fn unknown_paper_and_function_are_404() {
    let e = env(false).await;
    let mut r = req(&e, "ask", json!({}), None, "x");
    r.doc = "b".repeat(64);
    assert_eq!(e.host.brief(r).await.unwrap_err(), (404, "沒有這份論文的資料".to_string()));
    let r = req(&e, "dance", json!({}), None, "x");
    assert_eq!(e.host.brief(r).await.unwrap_err(), (404, "沒有這個功能".to_string()));
}

#[tokio::test]
async fn ask_brief_with_a_selection() {
    let e = env(false).await;
    let t = title(&e);
    let long = "x".repeat(2000);
    let sel = picked("boundary loss", "第 3 頁：Methods", &long);
    let b = e.host.brief(req(&e, "ask", json!({ "page": 1 }), Some(sel), "這是什麼？")).await.unwrap();
    assert!(b.persona);
    assert!(b.context.starts_with(&format!("〔論文〕{t}")), "{}", b.context);
    assert!(b.context.contains("〔選取的文字，p. 3〕「boundary loss」"), "{}", b.context);
    let cut = b.context.split("所在段落：").nth(1).unwrap().trim_end();
    assert_eq!(cut.chars().count(), 1500);
    assert_eq!(b.message, "這是什麼？");
    assert!(b.rules.starts_with(&lr_server::llm::chat_system(&t)));
    assert!(b.rules.contains("用完整的句子回答，不要 Markdown 標題或列點；長度以把問題講清楚為準。") && b.rules.contains("〔註記〕"));
    assert!(b.history.is_empty());
    assert_eq!(b.record["kind"], "ask");
    assert_eq!(b.record["attachments"][0]["page"], 3);
    assert_eq!(b.record["attachments"][0]["text"], "boundary loss");
    assert!(b.record["paragraph"].is_null() && b.record["context"].is_null());
    // a blank question over a selection
    let b = e.host.brief(req(&e, "ask", json!({}), Some(picked("loss", "第 2 頁", "loss")), "  ")).await.unwrap();
    assert_eq!(b.message, "這段在說什麼？");
    assert!(!b.context.contains("所在段落"), "the context equals the text");
}

#[tokio::test]
async fn ask_brief_with_a_paragraph_uses_its_context() {
    let e = env(true).await;
    let (pid, _, text) = first_paragraph(&e);
    let b = e.host.brief(req(&e, "ask", json!({ "page": 1, "paragraph": pid }), None, "")).await.unwrap();
    assert_eq!(b.message, lr_server::reading::DEFAULT_QUESTION);
    assert!(b.context.contains(&text), "{}", b.context);
    assert!(b.context.starts_with(&format!("〔論文〕{}", title(&e))));
    assert_eq!(b.record["paragraph"], pid);
    assert_eq!(b.record["context"], b.context);
    assert_eq!(b.record["attachments"], json!([]));
    // with a selection the selection block wins
    let b = e.host.brief(req(&e, "ask", json!({ "paragraph": pid }), Some(picked("pixel", "第 1 頁", "")), "?")).await.unwrap();
    assert!(b.context.contains("〔選取的文字，p. 1〕「pixel」"));
    assert!(b.record["paragraph"].is_null());
    // neither: the place only
    let b = e.host.brief(req(&e, "ask", json!({ "page": 4 }), None, "這篇的貢獻？")).await.unwrap();
    assert!(b.context.ends_with("〔位置〕第 4 頁\n"), "{}", b.context);
}

#[tokio::test]
async fn ask_brief_carries_the_papers_history() {
    let e = env(false).await;
    let mut msgs = vec![];
    for i in 0..12 {
        msgs.push(lr_core::papers::ChatMessage { kind: None, role: "user".into(), text: format!("q{i}"), attachments: vec![], at: lr_core::now(), engine: None, paragraph: None, chip: None, context: None });
        msgs.push(lr_core::papers::ChatMessage { kind: None, role: "assistant".into(), text: format!("a{i}"), attachments: vec![], at: lr_core::now(), engine: Some("m".into()), paragraph: None, chip: None, context: None });
    }
    msgs[22].attachments = vec![lr_core::papers::Attachment { text: "quoted".into(), page: 2, context: "around it".into() }];
    msgs[22].context = None;
    msgs[20].context = Some("〔論文〕T\n〔段落，p.1〕para".into());
    e.shared.papers.push_chat(&e.sha, &msgs).unwrap();
    let b = e.host.brief(req(&e, "ask", json!({}), None, "next?")).await.unwrap();
    assert_eq!(b.history.len(), 20);
    assert_eq!(b.history[0].text, "q2");
    // msgs[20] (q10) carries its stored context, msgs[22] (q11) its attachment
    let q10 = b.history.iter().find(|t| t.text.contains("〔問題〕q10")).unwrap();
    assert!(q10.text.starts_with("〔論文〕T"), "{}", q10.text);
    let q11 = b.history.iter().find(|t| t.text.ends_with("q11")).unwrap();
    assert!(q11.text.starts_with("〔引文，p. 2〕「quoted」\n所在段落：around it"), "{}", q11.text);
    assert_eq!(b.history.last().unwrap().role, "assistant");
    assert_eq!(b.history.last().unwrap().text, "a11");
}

#[tokio::test]
async fn ask_without_anything_to_ask_is_refused() {
    let e = env(false).await;
    let r = e.host.brief(req(&e, "ask", json!({ "page": 2 }), None, "  ")).await.unwrap_err();
    assert_eq!(r, (400, "想問什麼？".to_string()));
}

#[tokio::test]
async fn translate_plain_and_directed() {
    let e = env(false).await;
    let sel = || Some(picked("spectral boundary loss", "第 2 頁：Method", "spectral boundary loss is used here."));
    let b = e.host.brief(req(&e, "translate", json!({}), sel(), "")).await.unwrap();
    assert_eq!(b.rules, lr_server::llm::TRANSLATE_SYSTEM);
    assert_eq!(b.message, "翻譯成繁體中文");
    assert!(!b.persona && b.history.is_empty());
    assert!(b.context.contains("〔選取的文字，p. 2〕「spectral boundary loss」"));
    assert_eq!(b.record["kind"], "translate");
    assert_eq!(b.record["attachments"][0]["page"], 2);
    let b = e.host.brief(req(&e, "translate", json!({}), sel(), "翻譯成英文")).await.unwrap();
    assert!(b.rules.starts_with("依照要求的語言翻譯選取的文字"));
    assert_eq!(b.message, "翻譯成英文");
}

/// Nothing has to be selected: 翻譯 and 解釋 read the paragraph he is at, else the page in view;
/// only a paper whose text the page has not posted is refused.
#[tokio::test]
async fn translate_and_explain_read_where_he_is_without_a_selection() {
    let e = env(true).await;
    let (pid, page, text) = first_paragraph(&e);
    let b = e.host.brief(req(&e, "translate", json!({ "page": page, "paragraph": pid }), None, "")).await.unwrap();
    assert!(b.context.contains(&text) && b.context.contains("〔段落，p."), "{}", b.context);
    assert_eq!(b.message, "翻譯成繁體中文");
    assert_eq!(b.record["paragraph"], pid.as_str());
    let b = e.host.brief(req(&e, "explain", json!({ "page": page }), None, "")).await.unwrap();
    assert!(b.context.contains(&format!("〔第 {page} 頁〕")) && b.context.contains(&text), "{}", b.context);
    assert_eq!(b.message, "解釋這段在說什麼");
    // a blank selection counts as none
    let blank = Some(picked("  ", "第 1 頁", ""));
    assert!(e.host.brief(req(&e, "explain", json!({ "page": page }), blank, "")).await.unwrap().context.contains(&text));
    // no page text at all
    let e = env(false).await;
    assert_eq!(e.host.brief(req(&e, "translate", json!({}), None, "")).await.unwrap_err(), (400, "這一頁的文字還沒讀到".to_string()));
}

#[tokio::test]
async fn explain_brief() {
    let e = env(false).await;
    let t = title(&e);
    let sel = || Some(picked("Dice coefficient", "第 5 頁：Results", "We report the Dice coefficient."));
    let b = e.host.brief(req(&e, "explain", json!({ "page": 1 }), sel(), "")).await.unwrap();
    assert!(b.persona && b.history.is_empty());
    assert!(b.rules.starts_with(&lr_server::llm::chat_system(&t)));
    assert!(b.rules.ends_with("解釋附上的詞或段落在這裡的意思，用作者已掌握的詞來說，3 到 6 句，不要 Markdown。"));
    assert_eq!(b.message, "解釋「Dice coefficient」");
    assert!(b.context.contains("所在段落：We report the Dice coefficient."));
    assert_eq!(b.record["kind"], "explain");
    assert_eq!(b.record["attachments"][0]["page"], 5);
    let b = e.host.brief(req(&e, "explain", json!({}), sel(), "為什麼用它？")).await.unwrap();
    assert_eq!(b.message, "為什麼用它？");
}

#[tokio::test]
async fn summary_prefers_selection_then_paragraph_then_page() {
    let e = env(true).await;
    let (pid, page, text) = first_paragraph(&e);
    // the selection wins
    let b = e.host.brief(req(&e, "summary", json!({ "page": page, "paragraph": pid }), Some(picked("one sentence", "第 1 頁", "")), "")).await.unwrap();
    assert!(b.context.contains("〔選取的文字，p. 1〕「one sentence」") && !b.context.contains(&text));
    assert_eq!(b.message, "摘要這段");
    assert!(!b.persona && b.history.is_empty());
    assert!(b.rules.starts_with("用台灣繁體中文摘要附上的內容"));
    assert_eq!(b.record["kind"], "summary");
    assert_eq!(b.record["attachments"][0]["text"], "one sentence");
    // then the paragraph
    let b = e.host.brief(req(&e, "summary", json!({ "page": page, "paragraph": pid }), None, "重點？")).await.unwrap();
    assert!(b.context.contains(&format!("〔段落，p.{page}〕{text}")), "{}", b.context);
    assert_eq!(b.message, "重點？");
    assert_eq!(b.record["paragraph"], pid);
    assert_eq!(b.record["attachments"], json!([]));
    // then the whole page
    let b = e.host.brief(req(&e, "summary", json!({ "page": page }), None, "")).await.unwrap();
    assert!(b.context.contains(&text), "{}", b.context);
    assert!(b.record["paragraph"].is_null());
    assert!(b.context.chars().count() <= 6000 + 200);
}

#[tokio::test]
async fn summary_without_page_text_is_refused() {
    let e = env(false).await;
    let r = e.host.brief(req(&e, "summary", json!({ "page": 1 }), None, "")).await.unwrap_err();
    assert_eq!(r, (400, "這一頁的文字還沒讀到".to_string()));
    assert!(e.shared.paras.lock().unwrap().is_empty(), "no build was started");
    // a selection needs no paragraphs
    assert!(e.host.brief(req(&e, "summary", json!({}), Some(picked("a b c", "第 1 頁", "")), "")).await.is_ok());
}

#[tokio::test]
async fn a_turn_is_kept_in_the_papers_chat() {
    let e = env(false).await;
    let done = TurnDone {
        function: "translate".into(),
        doc: e.sha.clone(),
        record: json!({ "kind": "translate", "attachments": [{ "text": "boundary loss", "page": 3, "context": "the boundary loss is" }], "paragraph": "p1", "context": null }),
        question: "翻譯成繁體中文".into(),
        answer: "邊界損失".into(),
        engine: "Neon".into(),
    };
    e.host.turn(done).await.unwrap();
    let chat = e.shared.papers.chat(&e.sha).unwrap();
    assert_eq!(chat.len(), 2);
    assert_eq!((chat[0].role.as_str(), chat[0].text.as_str()), ("user", "翻譯成繁體中文"));
    assert_eq!(chat[0].attachments.len(), 1);
    assert_eq!(chat[0].attachments[0].page, 3);
    assert_eq!(chat[0].paragraph.as_deref(), Some("p1"));
    assert!(chat[0].engine.is_none() && !chat[0].at.is_empty());
    assert_eq!((chat[1].role.as_str(), chat[1].text.as_str()), ("assistant", "邊界損失"));
    assert_eq!(chat[1].engine.as_deref(), Some("Neon"));
    assert!(chat[1].attachments.is_empty() && chat[1].context.is_none());
    assert_eq!(chat[1].paragraph.as_deref(), Some("p1"));
    // a record that is not an object is empty
    let done = TurnDone { function: "ask".into(), doc: e.sha.clone(), record: json!("junk"), question: "q".into(), answer: "a".into(), engine: "m".into() };
    e.host.turn(done).await.unwrap();
    let chat = e.shared.papers.chat(&e.sha).unwrap();
    assert_eq!(chat.len(), 4);
    assert!(chat[2].attachments.is_empty() && chat[2].paragraph.is_none() && chat[2].context.is_none());
}

#[tokio::test]
async fn a_turn_for_an_unknown_paper_is_404() {
    let e = env(false).await;
    let done = TurnDone { function: "ask".into(), doc: "c".repeat(64), record: Value::Null, question: "q".into(), answer: "a".into(), engine: "m".into() };
    assert_eq!(e.host.turn(done).await.unwrap_err(), (404, "沒有這份論文的資料".to_string()));
}

#[tokio::test]
async fn a_blank_answer_is_refused() {
    let e = env(false).await;
    let done = TurnDone { function: "ask".into(), doc: e.sha.clone(), record: Value::Null, question: "q".into(), answer: "  ".into(), engine: "m".into() };
    assert_eq!(e.host.turn(done).await.unwrap_err(), (400, "沒有回答".to_string()));
    assert!(e.shared.papers.chat(&e.sha).unwrap().is_empty());
}

fn msg(role: &str, kind: &str, text: &str, att: &[&str], para: Option<&str>) -> lr_core::papers::ChatMessage {
    lr_core::papers::ChatMessage {
        kind: Some(kind.into()),
        role: role.into(),
        text: text.into(),
        attachments: att.iter().map(|t| lr_core::papers::Attachment { text: (*t).into(), page: 1, context: String::new() }).collect(),
        at: "t".into(),
        engine: None,
        paragraph: para.map(String::from),
        chip: None,
        context: None,
    }
}

fn exchange(e: &Env, kind: &str, q: &str, a: &str, att: &[&str], para: Option<&str>) {
    e.shared.papers.push_chat(&e.sha, &[msg("user", kind, q, att, para), msg("assistant", kind, a, &[], para)]).unwrap();
}

#[tokio::test]
async fn note_is_offered_after_summary() {
    let e = env(false).await;
    let f = e.host.functions(&e.sha, &json!({}));
    let n = f.last().unwrap();
    assert_eq!(f[f.len() - 2].id, "summary");
    assert_eq!((n.id.as_str(), n.label.as_str(), n.icon.as_str(), n.kind, n.needs, n.typed), ("note", "做註記", "pen", Kind::Talk, Needs::Selection, false));
}

#[tokio::test]
async fn note_brief_is_a_draft_with_the_passages_discussion() {
    let e = env(false).await;
    exchange(&e, "ask", "第一問", "第一答", &["boundary  loss"], None);
    exchange(&e, "ask", "別的問題", "別的答", &["something else"], None);
    exchange(&e, "translate", "翻譯成繁體中文", "邊界損失", &["boundary loss"], None);
    exchange(&e, "explain", "第二問", &"長".repeat(700), &["boundary loss"], None);
    let anchor = json!({ "page": 3, "quote": { "exact": "boundary loss", "prefix": "the ", "suffix": " is" }, "rects": [[0.1, 0.2, 0.3, 0.25]] });
    let sel = picked("boundary loss", "第 3 頁", "");
    let b = e.host.brief(req(&e, "note", json!({ "page": 3, "anchor": anchor }), Some(sel), "")).await.unwrap();
    assert!(b.draft && !b.persona && b.history.is_empty());
    assert!(b.rules.starts_with("把附上的討論整理成作者自己看的一則註記"));
    assert_eq!(b.message, "整理成註記");
    assert!(b.context.contains("〔選取的文字，p. 3〕「boundary loss」"));
    let talk = &b.context[b.context.find("〔針對這段問過的〕").unwrap()..];
    assert!(talk.contains("問：第一問\n答：第一答") && talk.contains("問：第二問"));
    assert!(talk.find("第一問").unwrap() < talk.find("第二問").unwrap());
    assert!(!talk.contains("別的") && !talk.contains("邊界損失"));
    assert_eq!(talk.matches('長').count(), 600);
    assert_eq!(b.record["kind"], "note");
    assert_eq!(b.record["page"], 3);
    assert!(b.record["paragraph"].is_null());
    assert_eq!(b.record["quote"], "boundary loss");
    assert_eq!(b.record["anchor"]["rects"], json!([[0.1, 0.2, 0.3, 0.25]]));
    assert_eq!(b.record["attachments"][0]["text"], "boundary loss");
    // his own instruction is the message; no discussion = no block
    let b = e.host.brief(req(&e, "note", json!({ "page": 3 }), Some(picked("unrelated", "第 3 頁", "")), "寫短一點")).await.unwrap();
    assert_eq!(b.message, "寫短一點");
    assert!(!b.context.contains("〔針對這段問過的〕"));
}

#[tokio::test]
async fn note_brief_without_a_passage_is_refused() {
    let e = env(true).await;
    let r = e.host.brief(req(&e, "note", json!({ "page": 1 }), None, "")).await.unwrap_err();
    assert_eq!(r, (400, "先選一段文字或一個段落".to_string()));
    let r = e.host.brief(req(&e, "note", json!({ "page": 1, "paragraph": "nope" }), None, "")).await.unwrap_err();
    assert_eq!(r.0, 400);
}

#[tokio::test]
async fn note_brief_uses_the_paragraph_without_a_selection() {
    let e = env(true).await;
    let (pid, page, text) = first_paragraph(&e);
    exchange(&e, "ask", "這段在說什麼", "它在說…", &[], Some(&pid));
    exchange(&e, "ask", "另一段", "另一答", &[], Some("other"));
    let anchor = json!({ "page": page, "quote": { "exact": "stale", "prefix": "", "suffix": "" }, "rects": [[0, 0, 1, 1]] });
    let b = e.host.brief(req(&e, "note", json!({ "page": page, "paragraph": pid, "anchor": anchor }), None, "")).await.unwrap();
    assert!(b.context.contains(&format!("〔段落，p.{page}〕{text}")));
    assert!(b.context.contains("問：這段在說什麼\n答：它在說…") && !b.context.contains("另一"));
    assert_eq!(b.record["paragraph"], pid);
    assert!(b.record["anchor"].is_null(), "no selection, no anchor");
    assert!(b.draft);
}

#[tokio::test]
async fn a_confirmed_note_becomes_an_annotation_on_the_selection() {
    let e = env(false).await;
    let before = e.shared.papers.annotations(&e.sha).unwrap().len();
    let anchor = json!({ "page": 3, "quote": { "exact": "boundary loss", "prefix": "the ", "suffix": " is" }, "rects": [[0.1, 0.2, 0.3, 0.25], [0.1, 0.26, 0.2, 0.3]] });
    let b = e.host.brief(req(&e, "note", json!({ "page": 3, "anchor": anchor }), Some(picked("boundary loss", "第 3 頁", "")), "")).await.unwrap();
    let done = TurnDone { function: "note".into(), doc: e.sha.clone(), record: b.record, question: b.message, answer: "  重點：邊界。\n待查：定義  ".into(), engine: "Neon".into() };
    e.host.turn(done).await.unwrap();
    let list = e.shared.papers.annotations(&e.sha).unwrap();
    assert_eq!(list.len(), before + 1);
    let a = list.last().unwrap();
    assert_eq!((a.kind.as_str(), a.color.as_str(), a.page), ("note", "blue", 3));
    assert_eq!(a.note, "重點：邊界。\n待查：定義");
    assert_eq!((a.quote.exact.as_str(), a.quote.prefix.as_str(), a.quote.suffix.as_str()), ("boundary loss", "the ", " is"));
    assert_eq!(a.rects, vec![[0.1, 0.2, 0.3, 0.25], [0.1, 0.26, 0.2, 0.3]]);
    assert_eq!(a.extra["via"], "loreecho");
    assert!(a.extra.get("paragraph").is_none());
    let chat = e.shared.papers.chat(&e.sha).unwrap();
    assert_eq!(chat.len(), 2);
    assert_eq!(chat[0].kind.as_deref(), Some("note"));
    assert_eq!(chat[0].text, "整理成註記");
    assert_eq!((chat[1].kind.as_deref(), chat[1].text.as_str()), (Some("note"), "  重點：邊界。\n待查：定義  "));
}

#[tokio::test]
async fn a_note_without_an_anchor_is_anchored_by_quote_and_paragraph() {
    let e = env(true).await;
    let (pid, page, _) = first_paragraph(&e);
    let b = e.host.brief(req(&e, "note", json!({ "page": page, "paragraph": pid }), None, "")).await.unwrap();
    let done = TurnDone { function: "note".into(), doc: e.sha.clone(), record: b.record.clone(), question: b.message, answer: "一則註記".into(), engine: "Neon".into() };
    e.host.turn(done).await.unwrap();
    let a = e.shared.papers.annotations(&e.sha).unwrap().pop().unwrap();
    assert_eq!(a.quote.exact, b.record["quote"].as_str().unwrap());
    assert!(!a.quote.exact.is_empty() && a.quote.exact.chars().count() <= 160);
    assert_eq!(a.extra["paragraph"], pid);
    assert_eq!(a.page, page);
    // the paragraph's box, page fractions
    assert!(a.rects.len() <= 1 && a.rects.iter().all(|r| r.iter().all(|x| (0.0..=1.0).contains(x)) && r[0] <= r[2] && r[1] <= r[3]));
    // a selection with no anchor is anchored by its quote alone
    let b = e.host.brief(req(&e, "note", json!({ "page": 3 }), Some(picked("some words here", "第 3 頁", "")), "")).await.unwrap();
    assert!(b.record["anchor"].is_null());
    let done = TurnDone { function: "note".into(), doc: e.sha.clone(), record: b.record, question: b.message, answer: "n".into(), engine: "Neon".into() };
    e.host.turn(done).await.unwrap();
    let a = e.shared.papers.annotations(&e.sha).unwrap().pop().unwrap();
    assert_eq!((a.quote.exact.as_str(), a.page), ("some words here", 3));
    assert!(a.rects.is_empty() && a.extra.get("paragraph").is_none());
}

#[tokio::test]
async fn an_anchor_for_other_text_is_not_used() {
    let e = env(false).await;
    let anchor = json!({ "page": 2, "quote": { "exact": "other text", "prefix": "", "suffix": "" }, "rects": [[0.1, 0.1, 0.2, 0.2]] });
    let b = e.host.brief(req(&e, "note", json!({ "page": 2, "anchor": anchor }), Some(picked("my selection", "第 2 頁", "")), "")).await.unwrap();
    assert!(b.record["anchor"].is_null());
    let done = TurnDone { function: "note".into(), doc: e.sha.clone(), record: b.record, question: b.message, answer: "n".into(), engine: "Neon".into() };
    e.host.turn(done).await.unwrap();
    let a = e.shared.papers.annotations(&e.sha).unwrap().pop().unwrap();
    assert_eq!(a.quote.exact, "my selection");
    assert!(a.rects.is_empty());
}

/// Asked in words (typed or spoken, so through 問問題): 「幫我把這段做個註記」 is 做註記, a draft he
/// confirms; an ordinary question stays a question, and its rules say nothing is saved by talking.
#[tokio::test]
async fn asking_for_a_note_in_words_is_the_note_function() {
    let e = env(true).await;
    let sel = || Some(picked("spectral boundary loss", "第 2 頁：Method", "The spectral boundary loss sharpens edges."));
    let b = e.host.brief(req(&e, "ask", json!({ "page": 2 }), sel(), "幫我把這段做個註記，重點是邊界")).await.unwrap();
    assert!(b.draft, "a draft he confirms");
    assert_eq!(b.record["kind"], "note");
    assert_eq!(b.message, "幫我把這段做個註記，重點是邊界");
    for said in ["記下來", "幫我記一下這個", "Take a note of this"] {
        assert!(e.host.brief(req(&e, "ask", json!({ "page": 2 }), sel(), said)).await.unwrap().draft, "{said}");
    }
    let b = e.host.brief(req(&e, "ask", json!({ "page": 2 }), sel(), "這段在說什麼？")).await.unwrap();
    assert!(!b.draft && b.record["kind"] == "ask");
    assert!(b.rules.contains("不要說你已經存了"), "{}", b.rules);
    // any other wording is the model's to recognise: the question's brief carries the mark a note
    // begins with and where such a note goes
    let b = e.host.brief(req(&e, "ask", json!({ "page": 2 }), sel(), "只加這四個字：文法錯誤")).await.unwrap();
    assert_eq!(b.draft_mark, "〔註記〕");
    assert_eq!((b.draft_record["kind"].as_str(), b.draft_record["page"].as_u64(), b.draft_record["quote"].as_str()), (Some("note"), Some(2), Some("spectral boundary loss")));
    // a note kept under that record becomes an annotation on the passage
    e.host.turn(TurnDone { function: "ask".into(), doc: e.sha.clone(), record: b.draft_record.clone(), question: b.message.clone(), answer: "文法錯誤".into(), engine: "mock".into() }).await.unwrap();
    let anns = e.shared.papers.annotations(&e.sha).unwrap();
    assert!(anns.iter().any(|a| a.kind == "note" && a.note == "文法錯誤" && a.page == 2), "{anns:?}");
}

#[tokio::test]
async fn import_folder_reuses_import_bytes_skips_invalid_and_deduplicates() {
    let e = env(false).await;
    let app = lr_server::router(e.shared.clone());
    let inbox = e._dir.path().join("shelf-papers");
    std::fs::create_dir_all(inbox.join("sub")).unwrap();

    // Write 1 existing PDF (already in library via env()), 1 distinct synthetic PDF, 1 broken PDF, 1 txt
    let pdf1 = lr_core::synth::demo_paper();
    let mut pdf2 = lr_core::synth::demo_paper();
    pdf2.extend_from_slice(b"\n% distinct copy\n");
    std::fs::write(inbox.join("already.pdf"), &pdf1).unwrap();
    std::fs::write(inbox.join("sub/second.pdf"), &pdf2).unwrap();
    std::fs::write(inbox.join("corrupt.pdf"), b"not a real pdf").unwrap();
    std::fs::write(inbox.join("readme.txt"), b"ignored").unwrap();

    let (st, v) = call(
        &app,
        "POST",
        "/api/papers/import-folder",
        Some(json!({ "folder": inbox.to_string_lossy() })),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::OK, "{v}");
    assert_eq!(v["ok"], true);
    assert_eq!(v["imported"], 2);
    assert_eq!(v["created"], 1, "one was already in the library, one is newly created");
    assert_eq!(v["skipped"].as_array().unwrap().len(), 1);
    assert!(v["url"].as_str().unwrap().starts_with("lore-lr://paper/"));

    // Relative path & empty folder are rejected cleanly
    let (st, _) = call(&app, "POST", "/api/papers/import-folder", Some(json!({ "folder": "relative/dir" })), None).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
    let empty = e._dir.path().join("empty");
    std::fs::create_dir_all(&empty).unwrap();
    let (st, _) = call(&app, "POST", "/api/papers/import-folder", Some(json!({ "folder": empty.to_string_lossy() })), None).await;
    assert_eq!(st, StatusCode::BAD_REQUEST);
}

#[tokio::test]
async fn isolated_reverse_invoke_never_launches_echo_and_selection_is_readonly() {
    let e = env(false).await;
    let app = lr_server::router(e.shared.clone());

    // Isolated server must NOT launch real L-Echo: /api/lore/invoke returns 503 cleanly
    let (st, v) = call(
        &app,
        "POST",
        "/api/lore/invoke",
        Some(json!({
            "doc": e.sha,
            "title": title(&e),
            "state": { "page": 1 },
            "function": "ask",
            "prompt": "這篇核心貢獻？"
        })),
        None,
    )
    .await;
    assert_eq!(st, StatusCode::SERVICE_UNAVAILABLE, "{v}");

    // Verify L-Reader web/app.js preserves readonly: true on all selection hand-offs and uses LoreShell.focus.invoke
    let app_js = std::fs::read_to_string(lr_server::repo_dir().join("web/app.js")).unwrap();
    assert!(app_js.contains("LoreShell?.focus?.invoke"), "web/app.js must wire LoreShell.focus.invoke");
    assert!(app_js.contains("readonly: true"), "PDF selections must remain readonly: true");
    assert!(!app_js.contains("readonly: false"), "PDF selections must never allow rewrites");
}
