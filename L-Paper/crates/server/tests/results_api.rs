//! 結果段 from the rule leaves, over HTTP on a temp workspace with synthetic data and scripted
//! replies: the why question, its answer, a call per paragraph and one call for the section.

use serde_json::{json, Value};
use std::path::Path;

async fn call(http: &reqwest::Client, method: reqwest::Method, url: String, body: Value) -> (u16, Value) {
    let mut r = http.request(method, url);
    if !body.is_null() {
        r = r.json(&body);
    }
    let r = r.send().await.unwrap();
    let code = r.status().as_u16();
    let text = r.text().await.unwrap();
    (code, serde_json::from_str(&text).unwrap_or(Value::String(text)))
}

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

fn session() -> Value {
    json!({
        "phase": "plan",
        "record_card": { "confirmed": true, "entries": [{ "kind": "limit", "text": "No claim about other factories.", "sources": [] },
            { "kind": "limit", "text": "A wug-bank-sorted set must never be called scan-verified.", "sources": [] }],
            "cards": [{ "label": "tab:main", "kind": "table", "caption": "Widget accuracy", "claim": "Method A is more accurate.",
                "grid": [["Method", "Accuracy"], ["A", "\"0.91\""]] }] },
        "records": [{ "file": "r.md", "name": "r.md", "bytes": 20, "chars": 20 }],
        "skeleton": { "counters": { "p": 2, "b": 1, "s": 1 }, "sections": [{ "id": "s1", "title": "Results", "role": "results", "blocks": [{ "id": "b1", "paras": [
            { "id": "p1", "kind": "Results key result", "say": "A 比 B 準", "floats": ["tab:main"] },
            { "id": "p2", "kind": "Results secondary", "say": "B 次之", "floats": ["tab:main"] }
        ] }] }] }
    })
}

fn why(options: &[&str]) -> Value {
    let options: Vec<Value> = options.iter().enumerate().map(|(n, t)| json!({ "text": t, "basis": if n == 1 { "data" } else { "conjecture" }, "test": if n == 1 { "0.91 對 0.91" } else { "" } })).collect();
    json!({ "id": "p1", "role": "primary", "data": "200 個樣本，未用於訓練", "models": "A 與 B", "result": "A 0.91", "why": "為什麼？", "options": options })
}

fn verdict(id: &str, offer: bool) -> Value {
    json!({ "id": id, "offer": offer, "produces": true, "tested": true, "limit": false, "supported": !offer && id == "p1.2", "reason": if offer { "" } else { "等於說研究沒意義" } })
}

async fn until(http: &reqwest::Client, url: String) -> Value {
    for _ in 0..200 {
        let (_, v) = call(http, reqwest::Method::GET, url.clone(), Value::Null).await;
        if v["job"].is_null() {
            return v;
        }
        assert_eq!(v["job"]["error"], "", "{v}");
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    panic!("timed out");
}

/// The first thread once it is no longer being read.
async fn settled(http: &reqwest::Client, url: String, status: &str) -> Value {
    for _ in 0..200 {
        let (_, v) = call(http, reqwest::Method::GET, url.clone(), Value::Null).await;
        if v["threads"][0]["status"] == status {
            return v;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    panic!("timed out");
}

#[tokio::test]
async fn results_are_asked_about_and_written_from_the_leaves() {
    let root = std::env::temp_dir().join(format!("pc-results-api-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    for d in ["ws", "home", "private/shared"] {
        std::fs::create_dir_all(root.join(d)).unwrap();
    }
    let ws = root.join("ws");
    copy_dir(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../private-example/PaperComposer/profile"), &ws.join("profile"));
    let dir = ws.join("papers/demo");
    std::fs::create_dir_all(dir.join("sections")).unwrap();
    std::fs::create_dir_all(dir.join("draft/records")).unwrap();
    std::fs::write(dir.join("main.tex"), "\\documentclass{article}\n\\begin{document}\n\\input{sections/results}\n\\end{document}\n").unwrap();
    std::fs::write(dir.join("sections/results.tex"), "\\section{Results}\n\\begin{table}\\caption{Widgets}\\label{tab:main}\\end{table}\n").unwrap();
    std::fs::write(dir.join("draft/records/r.md"), "# Run\nAccuracy 0.91\n").unwrap();
    let mut sess = session();
    sess["record_card"]["built_from"] = json!([pc_core::draft::session::content_hash(b"# Run\nAccuracy 0.91\n")]);
    std::fs::write(dir.join("draft/session.json"), sess.to_string()).unwrap();
    let one = "Method A reached an accuracy of 0.91 on the internal test set, as Table~\\ref{tab:main} shows. ".repeat(4);
    let said = |t: &str| json!({ "sentences": [{ "text": t, "phrase_id": null }] });
    let (first, second, fourth) = ("Alpha widgets held their shape under load in every trial of the bench, and the clamp stayed closed. ".repeat(2), "Gamma widgets cracked along the weld after the second winter outdoors on the north wall. ".repeat(2), "Delta widgets floated.");
    let redone = format!("{}{}", fourth, " Nothing else sank that day.");
    let other = "The second method came next, and its own runs are laid out in Table~\\ref{tab:main} for the reader. ".repeat(4);
    let script = json!({
        "_when": {
            // the paragraph sent back first: it repeats the sentence of the one before
            "pc-compose-paragraph": [
                { "has": ["This paragraph: 丁段", "repeat an earlier sentence"], "reply": said(&redone) },
                // the two paragraphs of the first paper say different things
                { "has": "This paragraph: B 次之", "reply": said(other.trim()) },
                { "has": "This paragraph: 甲段", "ms": 900, "reply": said(first.trim()) },
                { "has": "This paragraph: 乙段", "ms": 300, "fail": "引擎壞了" },
                { "has": "This paragraph: 丙段", "ms": 600, "reply": said(second.trim()) },
                { "has": "This paragraph: 丁段", "reply": said(&format!("{} {}", second.trim(), fourth)) }
            ],
            "pc-odd-words": [{ "has": "## Names found", "ms": 400, "reply": { "names": [{ "long": "wug-bank-sorted set", "plain": "set of sorted wugs", "many": "sets of sorted wugs", "thing": "s" }] } }]
        },
        "pc-draft-why": [
            { "questions": [why(&["樣本較多", "研究沒有意義", "只是雜訊"])] },
            { "questions": [why(&["樣本較多", "先驗較強"])] },
            { "questions": [why(&["訓練資料不同", "先驗較強"])] }
        ],
        "pc-draft-why-check": [
            { "verdicts": [verdict("p1.1", true), verdict("p1.2", false), verdict("p1.3", false)] },
            { "verdicts": [verdict("p1.1", true), verdict("p1.2", true)] },
            { "verdicts": [verdict("p1.1", true), verdict("p1.2", true)] }
        ],
        "pc-draft-reply": [{ "answer": false, "pick": 0 }, { "answer": true, "pick": 0 }, { "answer": false, "pick": 0 }],
        "pc-draft-takeaway": [{ "study": "200 個樣本，A 對 B", "options": [{ "text": "甲", "support": "s", "risk": "r" }, { "text": "乙", "support": "s", "risk": "r" }, { "text": "丙", "support": "s", "risk": "r" }] }],
        "pc-compose-paragraph": [{ "sentences": [{ "text": one.trim(), "phrase_id": null }] }],
        "pc-draft-results": [{ "p1": one.trim(), "p2": other.trim() }],
        "pc-odd-words": [{ "names": [{ "long": "wug-bank-sorted set", "plain": "set of sorted wugs", "many": "sets of sorted wugs", "thing": "s" }] }],
        "pc-draft-skeleton-repair": [{ "paras": [], "blocks": [], "jumps": [] }]
    });
    std::fs::write(root.join("script.json"), script.to_string()).unwrap();
    // SAFETY: set before the server starts, in a test binary with this one test.
    unsafe {
        std::env::set_var("PAPERCOMPOSER_WORKSPACE", &ws);
        std::env::set_var("PAPERCOMPOSER_OPENED", root.join("home/opened.toml"));
        std::env::set_var("LOREFORGE_PRIVATE", root.join("private"));
        std::env::set_var("PAPERCOMPOSER_ENGINES_ISOLATED", "1");
        std::env::set_var("HOME", root.join("home"));
        std::env::set_var("PAPERCOMPOSER_LLM_MOCK", root.join("script.json"));
    }
    let (addr, serve) = pc_server::bind(pc_server::Paths::from_repo(), 0).await.unwrap();
    tokio::spawn(serve);
    let http = reqwest::Client::new();
    let url = |p: &str| format!("http://{addr}/api/papers/demo/draft/skeleton{p}");
    use reqwest::Method as M;

    let (code, v) = call(&http, M::POST, url("/why"), json!({})).await;
    assert_eq!(code, 200, "{v}");
    let t = v["threads"][0].clone();
    assert_eq!((t["kind"].as_str(), t["anchor"].as_str(), v["threads"].as_array().unwrap().len()), (Some("choice"), Some("p1"), 2), "main results only, and the limitation: {v}");
    assert!(t["question"].as_str().unwrap().starts_with("主要比較\n資料：200 個樣本"), "{t}");
    let shown = |t: &Value| t["options"].as_array().unwrap().iter().map(|o| o["text"].as_str().unwrap().to_string()).collect::<Vec<_>>();
    // two of three went: drafted once more
    assert_eq!(shown(&t), ["樣本較多（建議・推測）", "先驗較強（數據撐得住）", "只描述，不解釋"]);
    // the removed option marked as data does not vanish; the other one does
    let note = &v["threads"][1];
    assert_eq!((note["anchor"].as_str(), note["status"].as_str()), (Some("p1"), Some("done")), "{note}");
    assert!(note["conclusion"].as_str().unwrap().contains("可考慮寫成限制：研究沒有意義"), "{note}");
    assert!(!v.to_string().contains("只是雜訊"), "{v}");
    let (_, again) = call(&http, M::POST, url("/why"), json!({})).await;
    assert_eq!(again["threads"].as_array().unwrap().len(), 2, "asked once");

    // a question back: asked again, still open
    let (code, v) = call(&http, M::POST, url("/answer"), json!({ "thread": t["id"], "text": "我看不懂" })).await;
    assert_eq!(code, 200, "{v}");
    let v = settled(&http, url(""), "open").await;
    assert_eq!(shown(&v["threads"][0])[0], "訓練資料不同（建議・推測）", "{v}");
    let said: Vec<&str> = v["threads"][0]["messages"].as_array().unwrap().iter().filter(|m| m["who"] == "me").map(|m| m["text"].as_str().unwrap()).collect();
    assert_eq!(said, ["我看不懂"]);
    assert!(v["sections"][0]["blocks"][0]["paras"][0]["result_reason"].is_null());

    // words that answer are kept as typed
    let (code, v) = call(&http, M::POST, url("/answer"), json!({ "thread": t["id"], "text": "我認為是先驗" })).await;
    assert_eq!(code, 200, "{v}");
    let v = settled(&http, url(""), "done").await;
    assert_eq!(v["sections"][0]["blocks"][0]["paras"][0]["result_reason"], json!({ "text": "我認為是先驗", "basis": "conjecture" }));

    let asked = |tasks: Value, task: &str| tasks.as_array().unwrap().iter().filter(|a| a[0] == task).map(|a| a[1].as_str().unwrap().to_string()).collect::<Vec<_>>();
    let log = format!("http://{addr}/api/draft/mock-asked");
    let (code, v) = call(&http, M::POST, url("/write"), json!({ "id": "all" })).await;
    assert_eq!(code, 200, "{v}");
    let v = until(&http, url("")).await;
    let text = |v: &Value, k: usize| v["sections"][0]["blocks"][0]["paras"][k]["text"].as_str().unwrap().to_string();
    assert!(text(&v, 0).contains("0.91") && text(&v, 1).starts_with("The second method"), "{v}");
    let (_, seen) = call(&http, M::GET, log.clone(), Value::Null).await;
    let each = asked(seen, "pc-compose-paragraph");
    assert!(each.len() == 2 && each[0].contains("我認為是先驗") && each[0].contains("No claim about other factories"), "{each:?}");
    // the record stays out; the author's patterns come along, or the rules path would ignore his phrase bank
    assert!(!each[0].contains("Study record") && each[0].contains("Author's patterns"), "{}", each[0]);
    // the plain name reaches every prompt, the limit sentence whole; the sheet is made once
    assert!(each.iter().all(|x| x.contains("A set of sorted wugs must never be called scan-verified.") && !x.contains("wug-bank-sorted")), "{}", each[0]);
    assert!(each.iter().all(|x| x.matches("4 to 5 sentences, 75 to 115 words").count() == 1 && !x.contains("60 to 160")), "{}", each[0]);
    let calls = each.len();

    let (code, v) = call(&http, M::POST, url("/write"), json!({ "ids": ["p1", "p2"], "results": "section" })).await;
    assert_eq!(code, 200, "{v}");
    let v = until(&http, url("")).await;
    assert!(text(&v, 0).contains("0.91") && text(&v, 1).starts_with("The second method"), "{v}");
    let (_, seen) = call(&http, M::GET, log, Value::Null).await;
    let whole = asked(seen.clone(), "pc-draft-results");
    // (the same task also checks the written words: only the sheet's prompts are counted)
    assert_eq!(asked(seen.clone(), "pc-odd-words").iter().filter(|x| x.starts_with("## Names found")).count(), 1, "one sheet per card");
    assert!(asked(seen.clone(), "pc-draft-why").iter().all(|x| !x.contains("wug-bank-sorted")), "the why question too");
    let (_, marked) = call(&http, M::GET, format!("http://{addr}/api/papers/demo/coined"), Value::Null).await;
    assert!(marked["words"].as_array().unwrap().iter().any(|w| w == "set of sorted wugs"), "{marked}");
    assert_eq!(whole.len(), 1);
    assert!(whole[0].contains("### p1") && whole[0].contains("### p2"));
    assert_eq!(asked(seen, "pc-compose-paragraph").len(), calls, "the section came in one call");

    // the take-home question on a paper not planned yet: words that are no answer, then a skip
    let other = ws.join("papers/other");
    std::fs::create_dir_all(other.join("draft/records")).unwrap();
    std::fs::write(other.join("main.tex"), "\\documentclass{article}\n\\begin{document}\n\\end{document}\n").unwrap();
    std::fs::copy(dir.join("draft/records/r.md"), other.join("draft/records/r.md")).unwrap();
    let mut fresh = sess.clone();
    fresh.as_object_mut().unwrap().remove("skeleton");
    std::fs::write(other.join("draft/session.json"), fresh.to_string()).unwrap();
    let url = |p: &str| format!("http://{addr}/api/papers/other/draft/skeleton{p}");
    let (code, v) = call(&http, M::POST, url("/plan"), json!({})).await;
    assert_eq!(code, 200, "{v}");
    let v = until(&http, url("")).await;
    assert_eq!(v["exists"], false, "{v}");
    let id = v["threads"][0]["id"].clone();
    let (code, v) = call(&http, M::POST, url("/answer"), json!({ "thread": id, "text": "重新問我" })).await;
    assert_eq!(code, 200, "{v}");
    let v = settled(&http, url(""), "open").await;
    assert_eq!((v["exists"].as_bool(), v["threads"].as_array().unwrap().len()), (Some(false), 1), "{v}");
    let (_, stored) = call(&http, M::GET, format!("http://{addr}/api/papers/other/draft"), Value::Null).await;
    assert!(stored["session"]["takeaway"].is_null(), "{stored}");
    let (code, v) = call(&http, M::POST, url("/answer"), json!({ "thread": id, "skip": true })).await;
    assert_eq!(code, 200, "{v}");
    assert_eq!((v["threads"][0]["status"].as_str(), v["job"]["kind"].as_str()), (Some("skipped"), Some("plan")), "{v}");
    // paragraphs side by side, on a paper whose card is confirmed just before writing
    let par = ws.join("papers/par");
    std::fs::create_dir_all(par.join("draft/records")).unwrap();
    std::fs::copy(dir.join("main.tex"), par.join("main.tex")).unwrap();
    std::fs::create_dir_all(par.join("sections")).unwrap();
    std::fs::copy(dir.join("sections/results.tex"), par.join("sections/results.tex")).unwrap();
    std::fs::copy(dir.join("draft/records/r.md"), par.join("draft/records/r.md")).unwrap();
    let mut s = sess.clone();
    s["record_card"]["confirmed"] = json!(false);
    let four: Vec<Value> = ["甲段", "乙段", "丙段", "丁段"].iter().enumerate().map(|(n, say)| json!({ "id": format!("p{}", n + 1), "kind": "Results secondary", "say": say })).collect();
    s["skeleton"] = json!({ "counters": { "p": 4, "b": 1, "s": 1 }, "sections": [{ "id": "s1", "title": "Results", "role": "results", "blocks": [{ "id": "b1", "paras": four }] }] });
    std::fs::write(par.join("draft/session.json"), s.to_string()).unwrap();
    let log = format!("http://{addr}/api/draft/mock-asked");
    let sheets = |seen: &Value| asked(seen.clone(), "pc-odd-words").iter().filter(|x| x.starts_with("## Names found")).count();
    let before = sheets(&call(&http, M::GET, log.clone(), Value::Null).await.1);
    let (code, v) = call(&http, M::POST, format!("http://{addr}/api/papers/par/draft/card/confirm"), json!({})).await;
    assert_eq!(code, 200, "{v}");
    let url = |p: &str| format!("http://{addr}/api/papers/par/draft/skeleton{p}");
    let (code, v) = call(&http, M::POST, url("/write"), json!({ "id": "all" })).await;
    assert_eq!(code, 200, "{v}");
    // typed while the first paragraph is still being written
    tokio::time::sleep(std::time::Duration::from_millis(700)).await;
    let (code, v) = call(&http, M::POST, url("/ops"), json!({ "ops": [{ "op": "edit", "id": "p1", "fields": { "text": "My own words." } }] })).await;
    assert_eq!(code, 200, "{v}");
    let mut v = Value::Null;
    for _ in 0..200 {
        v = call(&http, M::GET, url(""), Value::Null).await.1;
        if v["job"].is_null() || v["job"]["error"] != "" {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    let ps = v["sections"][0]["blocks"][0]["paras"].as_array().unwrap().clone();
    let text = |k: usize| ps[k]["text"].as_str().unwrap().to_string();
    assert_eq!(text(0), "My own words.", "{v}");
    assert!(text(1).is_empty() && ps[1]["problems"][0].as_str().unwrap().contains("引擎壞了"), "one failure does not lose the others: {v}");
    assert!(text(2).starts_with("Gamma"), "each in its own place: {v}");
    assert_eq!(text(3), redone, "only the repeating paragraph was written again: {v}");
    assert!(v["job"]["error"].as_str().unwrap().contains("p2"), "{v}");
    let (_, seen) = call(&http, M::GET, log, Value::Null).await;
    assert_eq!(sheets(&seen), before + 1, "made once while confirmation and writing overlap");
    let gamma = asked(seen.clone(), "pc-compose-paragraph").iter().filter(|x| x.contains("This paragraph: 丙段")).count();
    assert_eq!(gamma, 1, "the others are not written twice");
    let _ = std::fs::remove_dir_all(&root);
}
