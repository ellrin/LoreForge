//! L-Echo opens the other Lore apps (`le_server::open`): the offer in a chat turn, 「好」 or the button
//! opens it. A recording fake stands for the OS (nothing is ever launched), L-Paper's list and
//! L-Chron's projects are synthetic, the model is the mock.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use axum::body::Body;
use axum::http::{Request, StatusCode};
use http_body_util::BodyExt;
use le_server::focus::Link;
use le_server::llm::Llm;
use le_server::open::Doc;
use le_server::{AppState, Shared};
use lore_chron::Project;
use lore_chron::store::Store;
use lore_llm::MockProvider;
use lore_llm::router::MockFactory;
use lore_shell::focus::Brief;
use serde_json::{Value, json};
use tower::ServiceExt;

type Opened = Arc<Mutex<Vec<(String, Option<String>)>>>;

struct T {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    shared: Shared,
    /// What the fake OS was asked to open: `(application, link)`.
    opened: Opened,
    /// Refuse to open (the app is not installed).
    fail: Arc<Mutex<Option<String>>>,
    /// Which apps were asked for their documents: `(app, a closed one may be started)`.
    asks: Arc<Mutex<Vec<(String, bool)>>>,
    /// Files an app was asked to take in: `(app, path)`.
    imports: Arc<Mutex<Vec<(String, String)>>>,
    /// Briefs the fake app in front was asked for.
    briefs: Arc<AtomicUsize>,
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() { copy_dir(&p, &to.join(e.file_name())) } else { std::fs::copy(&p, to.join(e.file_name())).map(|_| ()).unwrap() }
    }
}

fn papers() -> Vec<Doc> {
    let d = |title: &str, name: &str| Doc::linked(title, name, format!("lore-pc://open?path=%2Ftmp%2Fws%2Fpapers%2F{name}"), true);
    let word = Doc::linked("budget memo", "budget memo", "lore-pc://open?path=%2Ftmp%2Fnotes%2Fbudget+memo.docx", false);
    vec![word, d("Sparse Attention for Long Documents", "sparse-attn"), d("Graph Pooling Revisited", "graph-pool"), d("Graph Contrastive Pretraining", "graph-cl")]
}

impl T {
    fn new(llm: Llm) -> T {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().to_path_buf();
        copy_dir(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../private-example/LoreEcho"), &root.join("private-example/LoreEcho"));
        std::fs::create_dir_all(root.join("private")).unwrap();
        let shared = AppState::new(lore_home::Home::at(&root), root.join("web"), llm, None);
        shared.chron.pin(root.join("chron-cache"), chrono::NaiveDate::from_ymd_opt(2026, 12, 2).unwrap());
        let opened: Opened = Arc::default();
        let fail: Arc<Mutex<Option<String>>> = Arc::default();
        let (o, f) = (opened.clone(), fail.clone());
        let asked: Arc<Mutex<Vec<(String, bool)>>> = Arc::default();
        let asks = asked.clone();
        shared.opening.with(
            Arc::new(move |name, url| {
                if let Some(e) = f.lock().unwrap().clone() {
                    return Err(e);
                }
                o.lock().unwrap().push((name.to_string(), url.map(str::to_string)));
                Ok(())
            }),
            Arc::new(move |app, start| {
                asked.lock().unwrap().push((app.to_string(), start));
                let docs = match app {
                    "pc" => papers(),
                    "sc" => vec![Doc::linked("group meeting", "group meeting", "lore-sc://deck/group%20meeting", true)],
                    "lr" => vec![Doc::linked("Sparse Attention for Long Documents", "sa", "lore-lr://paper/ab12", true)],
                    _ => vec![],
                };
                Box::pin(async move { docs })
            }),
        );
        // taking a file in: recorded, never a real app
        let imports: Arc<Mutex<Vec<(String, String)>>> = Arc::default();
        let im = imports.clone();
        shared.opening.with_import(Arc::new(move |app, path| {
            im.lock().unwrap().push((app.to_string(), path.to_string()));
            let url = match app {
                "pc" => "lore-pc://open?path=%2Ftmp%2Fx.tex".to_string(),
                "sc" => "lore-sc://deck/quarterly%20review".to_string(),
                _ => "lore-lr://paper/cd34".to_string(),
            };
            Box::pin(async move { Ok(url) })
        }));
        let briefs = Arc::new(AtomicUsize::new(0));
        let b = briefs.clone();
        shared.focus.with_link(Link {
            brief: Arc::new(move |_, _| {
                b.fetch_add(1, Ordering::SeqCst);
                Ok(Brief { rules: "兩句內。".into(), message: "問題".into(), ..Default::default() })
            }),
            turn: Arc::new(|_, _| Ok(())),
            act: Arc::new(|_, _| Ok(())),
            alive: Arc::new(|_| true),
        });
        T { _tmp: tmp, root, shared, opened, fail, briefs, asks, imports }
    }

    fn mock(replies: &[&str]) -> (T, Arc<MockProvider>) {
        let m = Arc::new(MockProvider::new(replies.iter().map(|s| s.to_string()).collect()).named("mock:local"));
        (T::new(Llm::with_factory(MockFactory::default().with("local:current", m.clone()))), m)
    }

    async fn raw(&self, uri: &str, body: Value) -> (StatusCode, Vec<u8>) {
        let req = Request::builder().method("POST").uri(uri).header("content-type", "application/json").body(Body::from(body.to_string())).unwrap();
        let res = le_server::router_isolated(self.shared.clone()).oneshot(req).await.unwrap();
        let st = res.status();
        (st, res.into_body().collect().await.unwrap().to_bytes().to_vec())
    }

    async fn json(&self, uri: &str, body: Value) -> (StatusCode, Value) {
        let (s, b) = self.raw(uri, body).await;
        (s, serde_json::from_slice(&b).unwrap_or(Value::Null))
    }

    /// A chat turn: its events.
    async fn say(&self, text: &str, extra: Value) -> Vec<(String, Value)> {
        let mut b = json!({ "messages": [{ "role": "user", "text": text }] });
        for (k, v) in extra.as_object().unwrap() {
            b[k] = v.clone();
        }
        let (s, body) = self.raw("/api/chat", b).await;
        assert_eq!(s, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
        sse(&body)
    }

    fn opened(&self) -> Vec<(String, Option<String>)> {
        self.opened.lock().unwrap().clone()
    }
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

fn of<'a>(ev: &'a [(String, Value)], name: &str) -> Option<&'a Value> {
    ev.iter().find(|(n, _)| n == name).map(|(_, v)| v)
}

fn front(app: &str, name: &str) -> Value {
    json!({ "app": app, "port": 9, "name": name, "doc": "d", "title": "t", "state": {}, "functions": [{ "id": "ask", "label": "問", "kind": "talk", "typed": true }] })
}

#[tokio::test]
async fn open_offer_is_asked_by_the_model_and_nothing_opens() {
    let (t, mock) = T::mock(&["要不要我幫你把 L-Paper 打開呀？"]);
    let ev = t.say("我想改一下論文", json!({})).await;
    assert_eq!(of(&ev, "open").unwrap(), &json!({ "app": "pc", "name": "L-Paper", "choices": [], "ask": "要開 L-Paper 嗎？" }));
    assert_eq!(of(&ev, "done").unwrap()["text"], "要不要我幫你把 L-Paper 打開呀？", "the model's own words");
    assert!(of(&ev, "cards").is_none() && of(&ev, "files").is_none(), "the turn is about the app only");
    let seen = mock.seen.lock().unwrap();
    assert!(seen[0].system.contains("原樣寫成「L-Paper」") && seen[0].system.contains("一句話問他要不要現在打開"), "{}", seen[0].system);
    assert!(t.opened().is_empty(), "asking opens nothing");
}

#[tokio::test]
async fn open_offer_reply_without_the_exact_name_becomes_the_fixed_question() {
    let (t, _) = T::mock(&["要不要打開論文編輯器？"]);
    let ev = t.say("我想改一下論文", json!({})).await;
    assert_eq!(of(&ev, "done").unwrap()["text"], "要開 L-Paper 嗎？");
}

#[tokio::test]
async fn open_offer_reply_without_the_exact_title_becomes_the_fixed_question() {
    let (t, _) = T::mock(&["要開 L-Paper 的那篇注意力論文嗎？"]);
    let ev = t.say("我想改 sparse attention 那篇論文", json!({})).await;
    assert_eq!(of(&ev, "done").unwrap()["text"], "要開 L-Paper 的《Sparse Attention for Long Documents》嗎？");
}

#[tokio::test]
async fn open_offer_without_a_model_is_the_fixed_question() {
    let t = T::new(Llm::none());
    let ev = t.say("我想改一下論文", json!({})).await;
    assert_eq!(of(&ev, "open").unwrap()["name"], "L-Paper");
    assert_eq!(of(&ev, "done").unwrap()["text"], "要開 L-Paper 嗎？");
    // an ordinary sentence still has no model to answer it
    let (s, _) = t.raw("/api/chat", json!({ "messages": [{ "role": "user", "text": "你好" }] })).await;
    assert_eq!(s, StatusCode::SERVICE_UNAVAILABLE);
}

#[tokio::test]
async fn open_yes_opens_and_anything_else_does_not() {
    let (t, mock) = T::mock(&["好喔，那先這樣。", "這是另一個回答。"]);
    let pending = json!({ "open": { "app": "pc" } });
    // another sentence: the offer is dropped, the model answers as usual
    let ev = t.say("先等一下，我去倒水", pending.clone()).await;
    assert!(of(&ev, "opened").is_none() && of(&ev, "open").is_none());
    assert_eq!(of(&ev, "done").unwrap()["text"], "好喔，那先這樣。");
    let ev = t.say("不用", pending.clone()).await;
    assert!(of(&ev, "opened").is_none());
    assert!(t.opened().is_empty());
    // 「好」: opened, no model
    let ev = t.say("好", pending).await;
    assert_eq!(of(&ev, "opened").unwrap(), &json!({ "app": "pc", "name": "L-Paper" }));
    assert_eq!(of(&ev, "done").unwrap()["text"], "L-Paper 開了。");
    assert_eq!(t.opened(), [("L-Paper".to_string(), None)]);
    assert_eq!(mock.seen.lock().unwrap().len(), 2, "the yes turn asked no model");
    // 「好」 with no offer on the page is an ordinary sentence
    let (t, _) = T::mock(&["嗯嗯。"]);
    let ev = t.say("好", json!({})).await;
    assert!(of(&ev, "opened").is_none() && t.opened().is_empty());
}

#[tokio::test]
async fn open_names_the_paper_and_opens_that_one() {
    let (t, mock) = T::mock(&["要打開 L-Paper 的《Sparse Attention for Long Documents》嗎？", "要開 L-Paper 的哪一篇？"]);
    let ev = t.say("我想改 sparse attention 那篇論文", json!({})).await;
    let o = of(&ev, "open").unwrap();
    assert_eq!((o["title"].as_str(), o["url"].as_str()), (Some("Sparse Attention for Long Documents"), Some("lore-pc://open?path=%2Ftmp%2Fws%2Fpapers%2Fsparse-attn")));
    assert!(mock.seen.lock().unwrap()[0].system.contains("《Sparse Attention for Long Documents》"));
    assert_eq!(of(&ev, "done").unwrap()["text"], "要打開 L-Paper 的《Sparse Attention for Long Documents》嗎？");
    let ev = t.say("好", json!({ "open": { "app": "pc", "url": o["url"] } })).await;
    assert!(of(&ev, "opened").is_some());
    assert_eq!(t.opened(), [("L-Paper".to_string(), Some("lore-pc://open?path=%2Ftmp%2Fws%2Fpapers%2Fsparse-attn".to_string()))]);
    // two papers fit: he chooses, nothing has a single link
    let ev = t.say("改 graph 那篇論文", json!({})).await;
    let o = of(&ev, "open").unwrap();
    assert!(o.get("url").is_none() && o.get("title").is_none());
    assert_eq!(o["choices"].as_array().unwrap().iter().map(|c| c["title"].as_str().unwrap()).collect::<Vec<_>>(), ["Graph Pooling Revisited", "Graph Contrastive Pretraining"]);
    assert!(mock.seen.lock().unwrap()[1].system.contains("《Graph Pooling Revisited》、《Graph Contrastive Pretraining》"));
}

#[tokio::test]
async fn open_names_a_deck_or_a_paper_to_read() {
    let t = T::new(Llm::none());
    let ev = t.say("我想改 group meeting 的簡報", json!({})).await;
    let o = of(&ev, "open").unwrap();
    assert_eq!((o["name"].as_str(), o["title"].as_str(), o["url"].as_str()), (Some("L-Slide"), Some("group meeting"), Some("lore-sc://deck/group%20meeting")));
    let ev = t.say("我想讀 sparse attention 那篇論文", json!({})).await;
    let o = of(&ev, "open").unwrap();
    assert_eq!((o["name"].as_str(), o["url"].as_str()), (Some("L-Reader"), Some("lore-lr://paper/ab12")));
    assert_eq!(of(&ev, "done").unwrap()["text"], "要開 L-Reader 的《Sparse Attention for Long Documents》嗎？");
    assert!(t.opened().is_empty());
}

#[tokio::test]
async fn open_a_file_by_name_finds_the_app_that_has_it() {
    let t = T::new(Llm::none());
    // he says it is a file: the three apps are asked, closed ones may be started
    let ev = t.say("我最近開了一個 group meeting 的檔案，能幫我打開嗎", json!({})).await;
    let o = of(&ev, "open").unwrap();
    assert_eq!((o["name"].as_str(), o["url"].as_str()), (Some("L-Slide"), Some("lore-sc://deck/group%20meeting")));
    assert_eq!(*t.asks.lock().unwrap(), [("pc".to_string(), true), ("sc".to_string(), true), ("lr".to_string(), true)]);
    // no 檔案: only running apps are asked
    t.asks.lock().unwrap().clear();
    let ev = t.say("幫我打開 graph-pool", json!({})).await;
    assert_eq!((of(&ev, "open").unwrap()["name"].as_str(), of(&ev, "open").unwrap()["title"].as_str()), (Some("L-Paper"), Some("Graph Pooling Revisited")));
    assert!(t.asks.lock().unwrap().iter().all(|(_, start)| !start));
    // a file nobody has, and no catalog here: 檔案 is still L-Shelf's word
    let ev = t.say("幫我打開 budget-plan 那個檔案", json!({})).await;
    assert_eq!(of(&ev, "open").unwrap(), &json!({ "app": "ls", "name": "L-Shelf", "choices": [], "ask": "要開 L-Shelf 嗎？" }));
    // nothing to open in the sentence: nobody is asked
    t.asks.lock().unwrap().clear();
    let (s, _) = t.raw("/api/chat", json!({ "messages": [{ "role": "user", "text": "group meeting 是什麼時候" }] })).await;
    assert_eq!(s, StatusCode::SERVICE_UNAVAILABLE, "an ordinary sentence, and no model here");
    assert!(t.asks.lock().unwrap().is_empty() && t.opened().is_empty());
}

/// A synthetic L-Shelf catalog (no L-Shelf running): `(id, name)` files that exist in a temp folder.
fn catalog(t: &T, files: &[(&str, &str)]) -> PathBuf {
    let (data, cat) = (t.root.join("files"), t.root.join("catalog"));
    for d in [data.clone(), cat.join("files"), cat.join("edits")] {
        std::fs::create_dir_all(d).unwrap();
    }
    for (id, name) in files {
        let path = data.join(name);
        std::fs::write(&path, "x").unwrap();
        let rec = json!({ "sha256": id, "size": 1, "kind": "document", "names": [name], "seen_at": [{ "path": path.to_string_lossy(), "first_seen": "2026-11-01T00:00:00Z", "last_seen": "2026-11-02T00:00:00Z" }], "times": [{ "axis": "fs_modified", "value": "2026-11-02T10:00:00Z", "source": "fs" }] });
        std::fs::write(cat.join("files").join(format!("{id}.json")), rec.to_string()).unwrap();
    }
    t.shared.find.pin_catalog(&cat);
    data
}

#[tokio::test]
async fn open_a_file_no_app_has_yet_is_found_in_the_catalog_and_taken_in() {
    let (t, mock) = T::mock(&["不該被問到"]);
    let data = catalog(&t, &[("aa11", "quarterly review.pptx"), ("bb22", "quarterly numbers.csv"), ("cc33", "reading list.pdf"), ("dd44", "reading notes.tex")]);
    // one file fits: the app its kind belongs to, no link yet, no model sees the name
    let ev = t.say("我最近開了一個 quarterly review 的檔案，能幫我打開嗎", json!({})).await;
    let o = of(&ev, "open").unwrap();
    assert_eq!((o["name"].as_str(), o["title"].as_str(), o["file"].as_str(), o.get("url")), (Some("L-Slide"), Some("quarterly review.pptx"), Some("aa11"), None));
    assert_eq!(of(&ev, "done").unwrap()["text"], "要用 L-Slide 開《quarterly review.pptx》嗎？");
    assert!(mock.seen.lock().unwrap().is_empty() && t.imports.lock().unwrap().is_empty() && t.opened().is_empty(), "asking takes nothing in");
    // 「好」: L-Slide takes the file in (found again by its id), then opens what it made of it
    let ev = t.say("好", json!({ "open": { "app": "sc", "file": "aa11" } })).await;
    assert_eq!(of(&ev, "done").unwrap()["text"], "L-Slide 開了。");
    assert_eq!(*t.imports.lock().unwrap(), [("sc".to_string(), data.join("quarterly review.pptx").to_string_lossy().to_string())]);
    assert_eq!(t.opened(), [("L-Slide".to_string(), Some("lore-sc://deck/quarterly%20review".to_string()))]);
    // two kinds fit: he chooses, each with its own app; a kind no app opens (csv) is not offered
    let ev = t.say("幫我打開 reading 那個檔案", json!({})).await;
    let o = of(&ev, "open").unwrap();
    let mut got: Vec<(String, String)> = o["choices"].as_array().unwrap().iter().map(|c| (c["title"].as_str().unwrap().to_string(), c["app"].as_str().unwrap().to_string())).collect();
    got.sort();
    assert_eq!(got, [("reading list.pdf".to_string(), "lr".to_string()), ("reading notes.tex".to_string(), "pc".to_string())]);
    assert_eq!(of(&ev, "done").unwrap()["text"], "要開哪一個？");
    // the button: the file's own kind decides the app, whatever the page says
    assert_eq!(t.json("/api/open", json!({ "app": "pc", "file": "cc33" })).await, (StatusCode::OK, json!({ "ok": true, "name": "L-Reader" })));
    assert_eq!(t.imports.lock().unwrap().last().unwrap().0, "lr");
    // a file that is gone, or an id that is none
    std::fs::remove_file(data.join("reading notes.tex")).unwrap();
    assert_eq!(t.json("/api/open", json!({ "app": "pc", "file": "dd44" })).await, (StatusCode::INTERNAL_SERVER_ERROR, json!({ "error": "這個檔案已經不在原處" })));
    assert_eq!(t.json("/api/open", json!({ "app": "pc", "file": "../../etc" })).await.0, StatusCode::INTERNAL_SERVER_ERROR);
    // 「xxx.pptx」 with the kind said: L-Slide has no such deck, the catalog has the file
    let ev = t.say("幫我打開 quarterly review 那個 pptx", json!({})).await;
    assert_eq!(of(&ev, "open").unwrap()["file"], "aa11");
    // nothing fits: L-Shelf is offered, as before
    let ev = t.say("幫我打開 holiday 那個檔案", json!({})).await;
    assert_eq!(of(&ev, "open").unwrap()["app"], "ls");
}

#[tokio::test]
async fn open_chron_answers_progress_first_and_goes_to_the_project() {
    let (t, mock) = T::mock(&["今天還沒記喔。要打開 L-Chron 的《日語》嗎？"]);
    let store = Store::open(&t.root.join("private/LoreChron")).unwrap();
    let day = chrono::NaiveDate::from_ymd_opt(2026, 12, 2).unwrap();
    let project = |id: &str, name: &str, archived: bool| Project { id: id.into(), name: name.into(), description: String::new(), tags: vec![], created: day, archived, order: 0, anchors: vec![], layout: None, starter: None, intake: None };
    store.put_project(&project("p_jp", "日語", false)).unwrap();
    store.put_project(&project("p_old", "日語檢定", true)).unwrap();
    let ev = t.say("我要確認一下日語的時程", json!({})).await;
    let o = of(&ev, "open").unwrap();
    assert_eq!((o["name"].as_str(), o["title"].as_str(), o["url"].as_str()), (Some("L-Chron"), Some("日語"), Some("lore-ch://project/p_jp")));
    let seen = mock.seen.lock().unwrap();
    assert!(seen[0].system.contains("今天已記 0 筆"), "today's numbers although the sentence has none of their words: {}", seen[0].system);
    assert!(seen[0].system.contains("先照上面的狀況回答他，再"));
    assert_eq!(of(&ev, "done").unwrap()["text"], "今天還沒記喔。要打開 L-Chron 的《日語》嗎？");
}

#[tokio::test]
async fn open_chron_adding_only_asks_and_today_alone_is_not_progress() {
    let (t, mock) = T::mock(&["要打開 L-Chron 嗎？", "要打開 L-Paper 嗎？", "今天沒有快到期的。"]);
    // 「新增」: no progress first, although L-Chron is the app
    let ev = t.say("幫我新增一個跑步時程", json!({})).await;
    assert_eq!(of(&ev, "open").unwrap()["app"], "ch");
    // 「今天」 with another app: today's numbers may be in the prompt, the offer does not answer from them
    let ev = t.say("今天想改一下論文", json!({})).await;
    assert_eq!(of(&ev, "open").unwrap()["app"], "pc");
    let seen = mock.seen.lock().unwrap();
    assert!(!seen[0].system.contains("先照上面的狀況回答他") && !seen[0].system.contains("今天已記"), "{}", seen[0].system);
    assert!(!seen[1].system.contains("先照上面的狀況回答他"), "{}", seen[1].system);
    drop(seen);
    // a progress turn whose reply lost the name keeps its answer and gets the question added
    let ev = t.say("確認一下時程", json!({})).await;
    assert_eq!(of(&ev, "done").unwrap()["text"], "今天沒有快到期的。\n要開 L-Chron 嗎？");
}

#[tokio::test]
async fn open_turns_about_a_selection_or_a_quiz_are_left_alone() {
    let (t, mock) = T::mock(&["改寫好了。", "答對了。", "要開 L-Paper 嗎？"]);
    let ev = t.say("幫我改寫這段論文", json!({ "selection": { "text": "We propose a method.", "scope": "段落", "context": "" } })).await;
    assert!(of(&ev, "open").is_none());
    assert_eq!(of(&ev, "done").unwrap()["text"], "改寫好了。");
    assert!(mock.seen.lock().unwrap()[0].messages.last().unwrap().text().contains("We propose a method."));
    let ev = t.say("是用來改論文的工具", json!({ "kb": { "quiz": "card-1", "cited": [] } })).await;
    assert!(of(&ev, "open").is_none(), "the answer to a quiz is not a request");
    // the app's name still counts
    let ev = t.say("幫我開 L-Paper", json!({ "selection": { "text": "We propose a method.", "scope": "", "context": "" } })).await;
    assert_eq!(of(&ev, "open").unwrap()["app"], "pc");
}

#[tokio::test]
async fn open_a_word_files_name_goes_to_no_model() {
    let (t, mock) = T::mock(&["不該被問到"]);
    let ev = t.say("幫我打開 budget memo 那個檔案", json!({})).await;
    let o = of(&ev, "open").unwrap();
    assert_eq!((o["name"].as_str(), o["title"].as_str()), (Some("L-Paper"), Some("budget memo")));
    assert_eq!(of(&ev, "done").unwrap()["text"], "要開 L-Paper 的《budget memo》嗎？");
    assert!(mock.seen.lock().unwrap().is_empty(), "no model saw the name");
    assert!(o.get("private").is_none() && o.get("progress").is_none());
}

#[tokio::test]
async fn open_app_in_front_is_not_offered_again() {
    let (t, _) = T::mock(&["好啊，要改哪裡？", "要開 L-Paper 的《Graph Pooling Revisited》嗎？"]);
    assert_eq!(t.json("/api/focus", front("pc", "L-Paper")).await.0, StatusCode::OK);
    let ev = t.say("我想改一下論文", json!({})).await;
    assert!(of(&ev, "open").is_none());
    assert_eq!(of(&ev, "done").unwrap()["text"], "好啊，要改哪裡？");
    // another paper by name is still offered
    let ev = t.say("我想改 graph pooling 那篇論文", json!({})).await;
    assert_eq!(of(&ev, "open").unwrap()["title"], "Graph Pooling Revisited");
}

#[tokio::test]
async fn open_sentence_for_the_app_in_front_needs_the_apps_name() {
    let (t, mock) = T::mock(&["它改了損失函數。", "要開 L-Paper 嗎？"]);
    assert_eq!(t.json("/api/focus", front("lr", "L-Reader")).await.0, StatusCode::OK);
    let app = json!({ "app": { "function": "ask" } });
    // a question about the paper he reads: the app's turn, no offer
    let ev = t.say("這篇論文改了什麼方法", app.clone()).await;
    assert!(of(&ev, "open").is_none());
    assert_eq!(t.briefs.load(Ordering::SeqCst), 1);
    assert_eq!(mock.seen.lock().unwrap()[0].system, "兩句內。");
    // the app's name: offered, and the turn is not handed to the app in front
    let ev = t.say("幫我開 L-Paper", app).await;
    assert_eq!(of(&ev, "open").unwrap()["app"], "pc");
    assert_eq!(t.briefs.load(Ordering::SeqCst), 1, "no brief for the offer turn");
}

#[tokio::test]
async fn open_button_opens_only_what_is_offered_here() {
    let t = T::new(Llm::none());
    assert_eq!(t.json("/api/open", json!({ "app": "sc" })).await, (StatusCode::OK, json!({ "ok": true, "name": "L-Slide" })));
    assert_eq!(t.json("/api/open", json!({ "app": "ch", "url": "lore-ch://project/p_jp" })).await.0, StatusCode::OK);
    assert_eq!(t.opened(), [("L-Slide".to_string(), None), ("L-Chron".to_string(), Some("lore-ch://project/p_jp".to_string()))]);
    for bad in [json!({ "app": "le" }), json!({ "app": "L-Deck" }), json!({}), json!({ "app": "pc", "url": "lore-sc://deck/a" }), json!({ "app": "pc", "url": "file:///etc/hosts" })] {
        let (s, v) = t.json("/api/open", bad.clone()).await;
        assert_eq!(s, StatusCode::BAD_REQUEST, "{bad}");
        assert!(v["error"].is_string());
    }
    assert_eq!(t.opened().len(), 2);
    // it did not open: he is told what to do
    *t.fail.lock().unwrap() = Some("找不到 L-Brain，先安裝：scripts/install-apps.sh L-Brain".into());
    assert_eq!(t.json("/api/open", json!({ "app": "kb" })).await, (StatusCode::INTERNAL_SERVER_ERROR, json!({ "error": "找不到 L-Brain，先安裝：scripts/install-apps.sh L-Brain" })));
    let (s, v) = t.json("/api/chat", json!({ "messages": [{ "role": "user", "text": "好" }], "open": { "app": "kb" } })).await;
    assert_eq!((s, v["error"].as_str()), (StatusCode::INTERNAL_SERVER_ERROR, Some("找不到 L-Brain，先安裝：scripts/install-apps.sh L-Brain")));
}

#[tokio::test]
async fn open_never_launches_without_the_fake() {
    // the plain test state has no opener at all: an offer is still made, opening is refused
    let tmp = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(tmp.path().join("private")).unwrap();
    let s = AppState::new(lore_home::Home::at(tmp.path()), tmp.path().join("web"), Llm::none(), None);
    let req = Request::builder().method("POST").uri("/api/open").header("content-type", "application/json").body(Body::from(json!({ "app": "pc" }).to_string())).unwrap();
    let res = le_server::router_isolated(s).oneshot(req).await.unwrap();
    assert_eq!(res.status(), StatusCode::INTERNAL_SERVER_ERROR);
}
