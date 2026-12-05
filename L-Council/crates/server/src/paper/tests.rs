//! Tests of J1 against `lore_research::MockHttp` playing L-Paper (synthetic paper from
//! `lc_core::sample`). They check what is returned and what was sent: method, path and body.
//! `MockHttp` answers by URL only, so a save goes out as `wire::SAVE_METHOD` and the mock cannot
//! tell it from a PUT; the missing `Method::Put` is reported, not tested. The last section (J3) is
//! a figure's picture: what is sent to L-Paper's figure route and how its answers are read.

use super::*;
use lc_core::sample;
use lc_core::text::anchor_hash;
use lc_core::Paper;
use lore_research::{Method, MockHttp, Request, Response};
use wire::SAVE_METHOD;

const BASE: &str = "http://127.0.0.1:7878";
const DOC: &str = "street-trees";

fn lp(http: &Arc<MockHttp>) -> LPaper {
    LPaper::new(http.clone(), Arc::new(|| Some(BASE.to_string())))
}

/// L-Paper's `GET /api/papers/{name}`, as far as a meeting reads it.
fn page(doc: &PaperDoc) -> Value {
    json!({
        "sections": doc.sections.iter().map(|s| json!({ "file": s.file, "title": s.title, "paragraphs": s.paragraphs, "tail": "" })).collect::<Vec<_>>(),
        "fields": [{ "field": "title", "index": 0, "value": doc.title }, { "field": "author", "index": 0, "value": "ellrin" }],
        "meta": {},
        "stamp": doc.stamp,
    })
}

fn ok(v: Value) -> Response {
    Response::ok(v.to_string().into_bytes())
}

fn status(code: u16, text: &str) -> Response {
    Response::status(code, text.as_bytes().to_vec())
}

fn body(r: &Request) -> Value {
    serde_json::from_slice(r.body.as_deref().unwrap_or_default()).unwrap_or(Value::Null)
}

fn review(changes: Vec<Value>) -> Value {
    json!({ "schema": "papercomposer.review/1", "tracking": true, "changes": changes, "comments": [], "me": "ellrin" })
}

fn change(id: &str, file: &str, index: usize, before: &str, after: &str) -> Value {
    json!({ "id": id, "author": "ellrin", "at": "2026-12-05T09:00:00Z", "file": file, "index": index, "before": before, "after": after, "place": { "kind": "para", "index": index } })
}

/// An open, checked proposal for paragraph `index` of section `s` of the sample paper.
fn open(doc: &PaperDoc, s: usize, index: usize, after: &str) -> Proposal {
    let sec = &doc.sections[s];
    Proposal {
        id: "pl1".into(),
        seat: "echo".into(),
        anchor: doc.anchor(&sec.file, index).expect("the sample has this paragraph"),
        before: sec.paragraphs[index].clone(),
        after: after.into(),
        ok: true,
        problems: vec![],
        state: ProposalState::Open,
        change: None,
    }
}

fn rewrite(doc: &PaperDoc, s: usize, index: usize, instruction: &str, preset: Preset) -> Rewrite {
    let sec = &doc.sections[s];
    Rewrite { doc: DOC.into(), anchor: doc.anchor(&sec.file, index).expect("the sample has this paragraph"), instruction: instruction.into(), preset, seat: "echo".into() }
}

/// What L-Paper answers a rewrite with (`lore_polish::Proposal`).
fn polished(after: &str, problems: &[&str]) -> Response {
    ok(json!({ "id": "pl1", "passage": "ps1", "after": after, "ok": problems.is_empty(), "problems": problems, "engine": "mock" }))
}

/// What the save answers with: the section as it is on disk, and the stamp.
fn saved(doc: &PaperDoc, s: usize) -> Response {
    let sec = &doc.sections[s];
    ok(json!({ "file": sec.file, "title": sec.title, "paragraphs": sec.paragraphs, "tail": "", "stamp": "s2" }))
}

// ── step 1: the list and a paper ─────────────────────────────────────────────────────────

#[tokio::test]
async fn the_list_and_a_paper_are_read() {
    let doc = sample::paper();
    let http = Arc::new(
        MockHttp::new()
            .on(
                "/api/home/papers",
                ok(json!([
                    { "name": DOC, "modified": 9, "title": doc.title, "phase": null, "thumb": false },
                    { "name": "notes", "modified": 8, "title": null, "phase": "draft", "thumb": false },
                    { "name": "memo", "modified": 7, "title": "備忘", "kind": "docx", "thumb": true },
                    { "name": "scratch", "modified": 6, "title": null, "kind": "txt", "thumb": false },
                    { "name": "textbook", "modified": 5, "title": "教科書", "kind": "book", "thumb": false },
                ])),
            )
            .on("/api/papers/", ok(page(&doc))),
    );
    let l = lp(&http);
    let topics = l.list().await.unwrap();
    assert_eq!(
        topics,
        vec![Topic { app: "pc".into(), doc: DOC.into(), title: doc.title.clone() }, Topic { app: "pc".into(), doc: "notes".into(), title: "notes".into() }]
    );
    let got = l.read(DOC).await.unwrap();
    assert_eq!(got, doc, "sections with file, title and paragraphs, the stamp and the title");
    let sent = http.requests();
    assert_eq!(sent.len(), 2);
    assert!(sent.iter().all(|r| r.method == Method::Get && r.body.is_none()));
    assert_eq!(sent[0].url, format!("{BASE}/api/home/papers"));
    assert_eq!(sent[1].url, format!("{BASE}/api/papers/{DOC}"));
}

#[tokio::test]
async fn a_name_is_one_encoded_path_segment() {
    let doc = sample::paper();
    let http = Arc::new(MockHttp::new().on("/api/papers/", ok(page(&doc))));
    lp(&http).read("論文 一/二").await.unwrap();
    assert_eq!(http.urls(), vec![format!("{BASE}/api/papers/%E8%AB%96%E6%96%87%20%E4%B8%80%2F%E4%BA%8C")]);
}

#[tokio::test]
async fn a_paper_l_paper_does_not_know_is_not_found_and_odd_answers_are_said() {
    let http = Arc::new(MockHttp::new().on("/api/papers/gone", status(404, "paper not found")).on("/api/papers/odd", ok(json!({ "sections": "none" }))).on("/api/home/papers", ok(json!({}))));
    let l = lp(&http);
    assert!(matches!(l.read("gone").await, Err(Error::NotFound(m)) if m == "論文 gone"));
    assert!(matches!(l.read("odd").await, Err(Error::Unavailable(m)) if m.contains("L-Paper")));
    assert!(matches!(l.list().await, Err(Error::Unavailable(_))));
}

#[tokio::test]
async fn l_paper_that_is_not_running_is_started_and_then_asked() {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    let doc = sample::paper();
    let http = Arc::new(MockHttp::new().on("/api/papers/", ok(page(&doc))));
    // not running until it is opened; the opener starts it and says where it is
    let (up, opened) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicUsize::new(0)));
    let (up2, up3, opened2) = (up.clone(), up.clone(), opened.clone());
    let l = LPaper::new(http.clone(), Arc::new(move || up2.load(Ordering::SeqCst).then(|| BASE.to_string()))).opening(Arc::new(move || {
        opened2.fetch_add(1, Ordering::SeqCst);
        up3.store(true, Ordering::SeqCst);
        Ok(BASE.to_string())
    }));
    assert_eq!(l.read(DOC).await.unwrap().sections.len(), doc.sections.len());
    assert!(http.requests()[0].url.starts_with(BASE));
    // once it runs it is not opened again
    l.read(DOC).await.unwrap();
    assert_eq!(opened.load(Ordering::SeqCst), 1);

    // an app that does not come up: nothing is sent, and the reason is the opener's own
    let none = Arc::new(MockHttp::new());
    let l = LPaper::new(none.clone(), Arc::new(|| None)).opening(Arc::new(|| Err("L-Paper 沒有回應（打開 L-Paper 再試一次）".into())));
    assert!(matches!(l.list().await, Err(Error::Unavailable(m)) if m.contains("開不起來") && m.contains("打開 L-Paper 再試一次")));
    assert!(none.requests().is_empty());
}

#[tokio::test]
async fn without_l_paper_running_it_says_so() {
    let doc = sample::paper();
    let http = Arc::new(MockHttp::new());
    let l = LPaper::new(http.clone(), Arc::new(|| None));
    let p = open(&doc, 0, 1, "x");
    let applied = Proposal { state: ProposalState::Applied, change: None, ..p.clone() };
    let rw = rewrite(&doc, 0, 1, "短一點", Preset::Plain);
    let errs = [l.list().await.err(), l.read(DOC).await.err(), l.propose(&rw).await.err(), l.apply(DOC, &p).await.err(), l.undo(DOC, &applied).await.err()];
    for e in errs {
        assert!(matches!(e, Some(Error::Unavailable(ref m)) if m.contains("打開 L-Paper")), "{e:?}");
    }
    assert!(http.requests().is_empty(), "nothing is sent when L-Paper is not running");
    // running by the address, but nobody answers
    let down = Arc::new(MockHttp::new().offline("/api/"));
    let e = lp(&down).read(DOC).await.err();
    assert!(matches!(e, Some(Error::Unavailable(ref m)) if m.contains("連不上")), "{e:?}");
}

// ── step 2: a rewrite ────────────────────────────────────────────────────────────────────

#[tokio::test]
async fn a_rewrite_goes_through_polish_and_comes_back_open() {
    let doc = sample::paper();
    let http = Arc::new(MockHttp::new().on("/api/polish", polished("改短的一段。", &[])).on("/api/papers/", ok(page(&doc))));
    let rw = rewrite(&doc, 1, 2, "改短一點", Preset::Plain);
    let sec = &doc.sections[1];
    let p = lp(&http).propose(&rw).await.unwrap();
    assert_eq!(
        p,
        Proposal { id: "pl1".into(), seat: "echo".into(), anchor: rw.anchor.clone(), before: sec.paragraphs[2].clone(), after: "改短的一段。".into(), ok: true, problems: vec![], state: ProposalState::Open, change: None }
    );
    let sent = http.requests();
    assert_eq!(sent.len(), 2, "the paper, then the rewrite");
    assert_eq!((sent[0].method, sent[0].url.clone()), (Method::Get, format!("{BASE}/api/papers/{DOC}")));
    assert_eq!((sent[1].method, sent[1].url.clone()), (Method::Post, format!("{BASE}/api/polish")));
    let b = body(&sent[1]);
    assert_eq!(b["doc"], DOC);
    assert_eq!(b["text"], sec.paragraphs[2], "the whole paragraph");
    assert_eq!((b["prefix"].as_str(), b["suffix"].as_str()), (Some(""), Some("")));
    assert_eq!(b["instruction"], "改短一點");
    assert!(b["preset"].is_null());
    assert_eq!(b["scope"], sec.title, "where the paragraph sits: L-Paper's presets read its section from this");
    let ctx = b["context"].as_str().unwrap_or_default();
    assert!(!ctx.is_empty() && !ctx.contains(&sec.paragraphs[2]), "context = neighbours, never the paragraph itself");
}

#[tokio::test]
async fn context_is_the_near_paragraphs_cut_to_their_near_end() {
    let mut doc = sample::paper();
    let long = |mark: &str| format!("{mark}開頭{}{mark}結尾", "字".repeat(900));
    doc.sections[1].paragraphs = ["零號段。".to_string(), long("一號"), "二號段。".into(), "目標段。".into(), "四號段。".into(), long("五號"), "六號段。".into()].to_vec();
    let http = Arc::new(MockHttp::new().on("/api/polish", polished("改短的一段。", &[])).on("/api/papers/", ok(page(&doc))));
    lp(&http).propose(&rewrite(&doc, 1, 3, "改短", Preset::Plain)).await.unwrap();
    let sent = http.requests();
    let b = body(&sent[1]);
    assert_eq!(b["text"], "目標段。");
    let ctx = b["context"].as_str().unwrap_or_default();
    assert!(ctx.contains("一號結尾") && !ctx.contains("一號開頭"), "before the paragraph: its end is kept");
    assert!(ctx.contains("五號開頭") && !ctx.contains("五號結尾"), "after the paragraph: its start is kept");
    assert!(ctx.contains("二號段。") && ctx.contains("四號段。"), "the nearest ones whole");
    assert!(!ctx.contains("零號段") && !ctx.contains("六號段") && !ctx.contains("目標段"), "not the far ones, not itself");
    assert!(ctx.chars().count() <= 1500, "L-Paper's 潤飾 reads at most 1500 characters of context");
    let at = |m: &str| ctx.find(m).unwrap_or(usize::MAX);
    assert!(at("一號結尾") < at("二號段。") && at("二號段。") < at("四號段。") && at("四號段。") < at("五號開頭"), "in paper order");
}

#[tokio::test]
async fn a_failed_check_is_kept_and_cannot_be_applied_later() {
    let doc = sample::paper();
    let http = Arc::new(MockHttp::new().on("/api/polish", polished("改好了。", &["少了 $x$"])).on("/api/papers/", ok(page(&doc))));
    let p = lp(&http).propose(&rewrite(&doc, 0, 0, "改短", Preset::Plain)).await.unwrap();
    assert!(!p.ok && p.problems == vec!["少了 $x$".to_string()] && p.state == ProposalState::Open);
    let before = http.requests().len();
    assert!(matches!(lp(&http).apply(DOC, &p).await, Err(Error::Invalid(_))));
    assert_eq!(http.requests().len(), before, "nothing was sent");
}

#[tokio::test]
async fn my_style_asks_for_that_preset() {
    let doc = sample::paper();
    let http = Arc::new(MockHttp::new().on("/api/polish", polished("照我的寫法。", &[])).on("/api/papers/", ok(page(&doc))));
    let l = lp(&http);
    l.propose(&rewrite(&doc, 0, 3, "", Preset::MyStyle)).await.unwrap();
    l.propose(&rewrite(&doc, 0, 3, "", Preset::Words)).await.unwrap();
    l.propose(&rewrite(&doc, 0, 3, "保留數字", Preset::MyStyle)).await.unwrap();
    let posts: Vec<Value> = http.requests().iter().filter(|r| r.url.ends_with("/api/polish")).map(body).collect();
    assert_eq!(posts.len(), 3);
    assert_eq!((posts[0]["preset"].as_str(), posts[0]["instruction"].as_str()), (Some("voice"), Some("")), "a preset needs no instruction");
    assert_eq!(posts[1]["preset"], "diction");
    assert_eq!((posts[2]["preset"].as_str(), posts[2]["instruction"].as_str()), (Some("voice"), Some("保留數字")));
    assert_eq!(posts[0]["scope"], doc.sections[0].title);
}

#[tokio::test]
async fn a_stale_anchor_is_a_conflict_before_anything_is_asked() {
    let doc = sample::paper();
    let http = Arc::new(MockHttp::new().on("/api/polish", polished("不該被問到。", &[])).on("/api/papers/", ok(page(&doc))));
    let l = lp(&http);
    let mut rw = rewrite(&doc, 0, 2, "改短", Preset::Plain);
    rw.anchor.hash = anchor_hash("another text");
    assert!(matches!(l.propose(&rw).await, Err(Error::Conflict(m)) if m.contains("要改寫請再問一次")));
    let mut rw = rewrite(&doc, 0, 2, "改短", Preset::Plain);
    rw.anchor.index = 99;
    assert!(matches!(l.propose(&rw).await, Err(Error::Conflict(_))));
    let mut rw = rewrite(&doc, 0, 2, "改短", Preset::Plain);
    rw.anchor.file = "gone.tex".into();
    assert!(matches!(l.propose(&rw).await, Err(Error::Conflict(_))));
    assert!(http.requests().iter().all(|r| r.method == Method::Get), "only the paper was read; polish was never asked");
}

#[tokio::test]
async fn a_plain_rewrite_needs_words_and_asks_nothing_without_them() {
    let doc = sample::paper();
    let http = Arc::new(MockHttp::new());
    let e = lp(&http).propose(&rewrite(&doc, 0, 0, "  ", Preset::Plain)).await.err();
    assert!(matches!(e, Some(Error::Invalid(_))), "{e:?}");
    assert!(http.requests().is_empty());
}

#[tokio::test]
async fn what_polish_says_no_to_is_shown_as_it_is() {
    let doc = sample::paper();
    let rw = rewrite(&doc, 0, 0, "改短", Preset::Plain);
    let long = Arc::new(MockHttp::new().on("/api/polish", status(400, r#"{"error":"選取的文字太長了（一次一段）"}"#)).on("/api/papers/", ok(page(&doc))));
    assert!(matches!(lp(&long).propose(&rw).await, Err(Error::Refused(m)) if m.contains("選取的文字太長了（一次一段）")));
    let model = Arc::new(MockHttp::new().on("/api/polish", status(502, r#"{"error":"模型沒有回答：逾時"}"#)).on("/api/papers/", ok(page(&doc))));
    assert!(matches!(lp(&model).propose(&rw).await, Err(Error::Unavailable(m)) if m == "模型沒有回答：逾時"));
    let odd = Arc::new(MockHttp::new().on("/api/polish", ok(json!({ "id": "x" }))).on("/api/papers/", ok(page(&doc))));
    assert!(matches!(lp(&odd).propose(&rw).await, Err(Error::Unavailable(_))));
}

// ── step 3: apply ────────────────────────────────────────────────────────────────────────

/// A mock that answers like L-Paper while a save goes through (the first match wins, so the
/// narrow patterns come first).
fn saving(doc: &PaperDoc, changes: Vec<Value>) -> Arc<MockHttp> {
    Arc::new(
        MockHttp::new()
            .on("/api/polish/applied", ok(json!({ "applied": true })))
            .on("/review", ok(review(changes)))
            .on("/sections/", saved(doc, 1))
            .on("/api/papers/", ok(page(doc))),
    )
}

#[tokio::test]
async fn apply_sends_base_and_source_and_returns_the_change() {
    let doc = sample::paper();
    let p = open(&doc, 1, 2, "改好的一段。");
    let others = change("c0", "intro.tex", 2, "舊", "新");
    let mine = change("c7", &p.anchor.file, 2, &p.before, "改好的一段。");
    let http = saving(&doc, vec![others, mine]);
    let got = lp(&http).apply(DOC, &p).await.unwrap();
    assert_eq!(got, Proposal { state: ProposalState::Applied, change: Some("c7".into()), ..p.clone() });
    let sent = http.requests();
    let seen: Vec<(Method, String)> = sent.iter().map(|r| (r.method, r.url.clone())).collect();
    assert_eq!(
        seen,
        vec![
            (Method::Get, format!("{BASE}/api/papers/{DOC}")),
            (SAVE_METHOD, format!("{BASE}/api/papers/{DOC}/sections/{}", p.anchor.file)),
            (Method::Post, format!("{BASE}/api/polish/applied")),
            (Method::Get, format!("{BASE}/api/papers/{DOC}/review")),
        ],
        "read again, save, tell 潤飾, find the change"
    );
    let sec = &doc.sections[1];
    let mut written = sec.paragraphs.clone();
    written[2] = "改好的一段。".into();
    assert_eq!(
        body(&sent[1]),
        json!({ "title": sec.title, "paragraphs": written, "base": { "title": sec.title, "paragraphs": sec.paragraphs }, "source": "lc" }),
        "the one paragraph replaced, base = the section as just read, source lc"
    );
    assert!(sent[1].headers.iter().any(|(k, v)| k == "content-type" && v == "application/json"));
    assert_eq!(body(&sent[2]), json!({ "doc": DOC, "id": "pl1" }));
}

#[tokio::test]
async fn without_tracked_changes_there_is_no_change() {
    let doc = sample::paper();
    let p = open(&doc, 1, 2, "改好的一段。");
    // tracking off: review.json holds no change for this save
    let got = lp(&saving(&doc, vec![])).apply(DOC, &p).await.unwrap();
    assert_eq!((got.state, got.change), (ProposalState::Applied, None));
    // a change of the same file and place that is not this rewrite's (another `before`: the save
    // was merged into an older change of the author) is never taken: rejecting it would undo the
    // author's own earlier edit too
    let merged = change("c1", &p.anchor.file, 2, "the author's earlier original", "改好的一段。");
    let got = lp(&saving(&doc, vec![merged])).apply(DOC, &p).await.unwrap();
    assert_eq!((got.state, got.change), (ProposalState::Applied, None));
    // the same text at another place, or in another file, is not this one either
    let elsewhere = vec![change("c2", &p.anchor.file, 4, &p.before, "改好的一段。"), change("c3", "intro.tex", 2, &p.before, "改好的一段。")];
    let got = lp(&saving(&doc, elsewhere)).apply(DOC, &p).await.unwrap();
    assert_eq!(got.change, None);
}

#[tokio::test]
async fn a_reflowed_change_is_still_found_by_its_words() {
    let doc = sample::paper();
    let p = open(&doc, 1, 2, "第一句。 第二句。");
    // L-Paper saves one sentence per line
    let mine = change("c9", &p.anchor.file, 2, &p.before, "第一句。\n第二句。");
    let got = lp(&saving(&doc, vec![mine])).apply(DOC, &p).await.unwrap();
    assert_eq!(got.change.as_deref(), Some("c9"));
}

#[tokio::test]
async fn after_the_save_nothing_turns_into_an_error() {
    let doc = sample::paper();
    let p = open(&doc, 1, 2, "改好的一段。");
    // 潤飾 cannot be told and the review cannot be read: the paper is written all the same
    let http = Arc::new(MockHttp::new().offline("/api/polish/applied").offline("/review").on("/sections/", saved(&doc, 1)).on("/api/papers/", ok(page(&doc))));
    let got = lp(&http).apply(DOC, &p).await.unwrap();
    assert_eq!((got.state, got.change), (ProposalState::Applied, None));
}

#[tokio::test]
async fn a_409_is_a_conflict() {
    let doc = sample::paper();
    let p = open(&doc, 1, 2, "改好的一段。");
    let answer = json!({ "conflict": true, "section": { "file": p.anchor.file, "title": "新標題", "paragraphs": ["別處改的"], "tail": "" } });
    let http = Arc::new(MockHttp::new().on("/sections/", status(409, &answer.to_string())).on("/api/papers/", ok(page(&doc))));
    let e = lp(&http).apply(DOC, &p).await.err();
    assert!(matches!(e, Some(Error::Conflict(ref m)) if m.contains("什麼都沒寫入")), "{e:?}");
    assert_eq!(http.requests().len(), 2, "the paper and the save; 潤飾 was not told, the review not read");
}

#[tokio::test]
async fn a_paragraph_changed_since_the_proposal_is_not_written() {
    let doc = sample::paper();
    let p = open(&doc, 1, 2, "改好的一段。");
    let mut now = doc.clone();
    now.sections[1].paragraphs[2] = "作者剛剛自己改過這一段。".into();
    let http = saving(&now, vec![]);
    let e = lp(&http).apply(DOC, &p).await.err();
    assert!(matches!(e, Some(Error::Conflict(ref m)) if m.contains("要改寫請再問一次")), "{e:?}");
    assert!(http.requests().iter().all(|r| r.method == Method::Get), "no write, nothing told to 潤飾");
    // the paragraph moved (one was inserted above it): the place no longer holds it
    let mut moved = doc.clone();
    moved.sections[1].paragraphs.insert(0, "新增的一段。".into());
    let http = saving(&moved, vec![]);
    assert!(matches!(lp(&http).apply(DOC, &p).await, Err(Error::Conflict(_))));
    assert_eq!(http.requests().len(), 1);
    // the section is gone
    let mut gone = doc.clone();
    gone.sections.remove(1);
    let http = saving(&gone, vec![]);
    assert!(matches!(lp(&http).apply(DOC, &p).await, Err(Error::Conflict(_))));
    assert_eq!(http.requests().len(), 1);
}

#[tokio::test]
async fn a_paragraph_only_reflowed_still_takes_the_rewrite() {
    let mut doc = sample::paper();
    doc.sections[1].paragraphs[2] = "第一句。 第二句。".into();
    let p = open(&doc, 1, 2, "改好的一段。");
    // L-Paper keeps one sentence per line: the same words, other white space
    let mut now = doc.clone();
    now.sections[1].paragraphs[2] = "第一句。\n第二句。".into();
    let http = saving(&now, vec![]);
    let got = lp(&http).apply(DOC, &p).await.unwrap();
    assert_eq!(got.state, ProposalState::Applied);
    let save = http.requests().into_iter().find(|r| r.url.contains("/sections/")).expect("a save was sent");
    assert_eq!(body(&save)["base"]["paragraphs"][2], "第一句。\n第二句。", "base = the section exactly as it was read");
}

#[tokio::test]
async fn a_refusal_is_shown_as_it_is() {
    let doc = sample::paper();
    let p = open(&doc, 1, 2, "改好的一段。");
    for (code, text, shown) in [(400, "invalid section file", "invalid section file"), (500, "", "L-Paper 回應 500"), (405, "", "L-Paper 回應 405"), (500, r#"{"error":"磁碟已滿"}"#, "磁碟已滿"), (404, "paper not found", "paper not found"), (502, "bad gateway", "bad gateway")] {
        let http = Arc::new(MockHttp::new().on("/sections/", status(code, text)).on("/api/papers/", ok(page(&doc))));
        let e = lp(&http).apply(DOC, &p).await.err();
        assert!(matches!(e, Some(Error::Refused(ref m)) if m.contains(shown) && m.starts_with("L-Paper 拒絕：")), "{code}: {e:?}");
        // nothing was saved anywhere else: the paper and the one save, no second try
        let sent = http.requests();
        assert_eq!(sent.len(), 2, "{code}");
        assert_eq!(sent.iter().filter(|r| r.url.contains("/sections/")).count(), 1, "{code}");
    }
}

#[tokio::test]
async fn a_rewrite_that_would_not_stay_one_paragraph_is_not_written() {
    let doc = sample::paper();
    let http = saving(&doc, vec![]);
    for after in ["", "  \n", "第一段。\n\n第二段。", "第一段。\n \t\n第二段。"] {
        let e = lp(&http).apply(DOC, &open(&doc, 1, 2, after)).await.err();
        assert!(matches!(e, Some(Error::Invalid(_))), "{after:?}: {e:?}");
    }
    assert!(http.requests().is_empty(), "refused before anything was read or written");
    // a blank line inside an environment does not split a paragraph in L-Paper
    let table = "\\begin{table}\n甲\n\n乙\n\\end{table}";
    assert!(lp(&http).apply(DOC, &open(&doc, 1, 2, table)).await.is_ok());
}

#[tokio::test]
async fn only_an_open_checked_proposal_is_applied() {
    let doc = sample::paper();
    let http = saving(&doc, vec![]);
    let l = lp(&http);
    for state in [ProposalState::Applied, ProposalState::Rejected, ProposalState::Undone, ProposalState::Stale] {
        let p = Proposal { state, ..open(&doc, 1, 2, "x。") };
        assert!(matches!(l.apply(DOC, &p).await, Err(Error::Invalid(_))), "{state:?}");
    }
    let unchecked = Proposal { ok: false, problems: vec!["少了 $x$".into()], ..open(&doc, 1, 2, "x。") };
    assert!(matches!(l.apply(DOC, &unchecked).await, Err(Error::Invalid(_))));
    assert!(http.requests().is_empty());
}

// ── step 4: undo ─────────────────────────────────────────────────────────────────────────

fn applied(doc: &PaperDoc, change: Option<&str>) -> Proposal {
    Proposal { state: ProposalState::Applied, change: change.map(str::to_string), ..open(doc, 1, 2, "改好的一段。") }
}

#[tokio::test]
async fn undo_rejects_the_review_change() {
    let doc = sample::paper();
    let http = Arc::new(MockHttp::new().on("/review/changes/", ok(json!({ "review": review(vec![]), "stamp": "s3", "sections": [], "issues": [] }))));
    let p = applied(&doc, Some("c7"));
    let got = lp(&http).undo(DOC, &p).await.unwrap();
    assert_eq!(got, Proposal { state: ProposalState::Undone, ..p.clone() });
    let sent = http.requests();
    assert_eq!(sent.len(), 1, "only the review's own 退回; no write of ours");
    assert_eq!((sent[0].method, sent[0].url.clone()), (Method::Post, format!("{BASE}/api/papers/{DOC}/review/changes/c7")));
    assert_eq!(body(&sent[0]), json!({ "action": "reject" }));
}

#[tokio::test]
async fn undo_that_l_paper_refuses_is_shown_as_it_is() {
    let doc = sample::paper();
    let http = Arc::new(MockHttp::new().on("/review/changes/", status(400, "這一段已經不是修改後的文字，不能退回")));
    let e = lp(&http).undo(DOC, &applied(&doc, Some("c7"))).await.err();
    assert!(matches!(e, Some(Error::Refused(ref m)) if m.contains("這一段已經不是修改後的文字，不能退回")), "{e:?}");
    assert_eq!(http.requests().len(), 1, "no second way of writing it back");
}

#[tokio::test]
async fn undo_without_a_change_writes_the_old_text_back() {
    let doc = sample::paper();
    let p = applied(&doc, None);
    // the paper as it reads after the rewrite went in
    let mut now = doc.clone();
    now.sections[1].paragraphs[2] = "改好的一段。".into();
    let http = saving(&now, vec![]);
    let got = lp(&http).undo(DOC, &p).await.unwrap();
    assert_eq!(got, Proposal { state: ProposalState::Undone, ..p.clone() });
    let sent = http.requests();
    assert_eq!(sent.len(), 2, "read, then the save; 潤飾 is not told again");
    assert_eq!((sent[1].method, sent[1].url.clone()), (SAVE_METHOD, format!("{BASE}/api/papers/{DOC}/sections/{}", p.anchor.file)));
    let sec = &now.sections[1];
    assert_eq!(
        body(&sent[1]),
        json!({ "title": sec.title, "paragraphs": doc.sections[1].paragraphs, "base": { "title": sec.title, "paragraphs": sec.paragraphs }, "source": "lc" }),
        "p.before back in its place; base = the section as it reads now"
    );
}

#[tokio::test]
async fn undo_over_a_paragraph_changed_since_is_a_conflict_and_writes_nothing() {
    let doc = sample::paper();
    let p = applied(&doc, None);
    let mut now = doc.clone();
    now.sections[1].paragraphs[2] = "作者在改寫之後又自己改了。".into();
    let http = saving(&now, vec![]);
    let e = lp(&http).undo(DOC, &p).await.err();
    assert!(matches!(e, Some(Error::Conflict(_))), "{e:?}");
    assert!(http.requests().iter().all(|r| r.method == Method::Get));
}

#[tokio::test]
async fn only_an_applied_proposal_is_undone() {
    let doc = sample::paper();
    let http = Arc::new(MockHttp::new());
    for state in [ProposalState::Open, ProposalState::Rejected, ProposalState::Undone, ProposalState::Stale] {
        let p = Proposal { state, change: Some("c7".into()), ..open(&doc, 1, 2, "x。") };
        assert!(matches!(lp(&http).undo(DOC, &p).await, Err(Error::Invalid(_))), "{state:?}");
    }
    assert!(http.requests().is_empty());
}

// ── a figure as a picture (`GET /api/papers/{name}/figure?path=&w=`) ──────────────────────────

use lc_core::fake::ONE_PIXEL;
use lc_core::Picture;
use wire::MAX_PICTURE;

/// L-Paper's answer to a figure: the bytes and their `content-type`.
fn file(bytes: &[u8], mime: &str) -> Response {
    Response::ok(bytes.to_vec()).with_header("Content-Type", mime)
}

#[tokio::test]
async fn a_figure_is_fetched_as_a_picture() {
    // the figure route is listed before the paper route: the first pattern that fits answers
    let http = Arc::new(MockHttp::new().on("/figure", file(ONE_PIXEL, "image/png")).on("/api/papers/", ok(json!({}))));
    let pic = lp(&http).figure(DOC, "figures/trees.pdf").await.unwrap();
    assert_eq!(pic, Picture { mime: "image/png".into(), bytes: ONE_PIXEL.to_vec() });
    let sent = http.requests();
    assert_eq!(sent.len(), 1);
    assert_eq!((sent[0].method, sent[0].body.as_ref()), (Method::Get, None));
    // the name and the file are each one encoded value; 1536 px wide at most (a PDF page is turned into a PNG that wide)
    assert_eq!(sent[0].url, format!("{BASE}/api/papers/{DOC}/figure?path=figures%2Ftrees.pdf&w=1536"));
    assert_eq!(sent[0].max_body, Some(20 * 1024 * 1024), "L-Paper's answer is cut off at 20 MB");
}

#[tokio::test]
async fn a_name_and_a_file_are_encoded_as_values() {
    let http = Arc::new(MockHttp::new().on("/figure", file(ONE_PIXEL, "image/png")));
    lp(&http).figure("論文 一/二", "figures/a b&c.png").await.unwrap();
    assert_eq!(http.urls(), vec![format!("{BASE}/api/papers/%E8%AB%96%E6%96%87%20%E4%B8%80%2F%E4%BA%8C/figure?path=figures%2Fa%20b%26c.png&w=1536")]);
}

#[tokio::test]
async fn a_media_type_is_its_own_or_what_the_bytes_say() {
    let jpeg = [0xff, 0xd8, 0xff, 0xe0, 0, 0];
    let webp = *b"RIFF\x04\0\0\0WEBPVP8 ";
    let cases: Vec<(Response, &str)> = vec![
        (file(ONE_PIXEL, "image/png; charset=binary"), "image/png"),
        (file(&jpeg, "IMAGE/JPEG"), "image/jpeg"),
        (file(b"%PDF-1.4 x", "application/pdf"), "application/pdf"),
        // no usable header: the first bytes decide
        (Response::ok(ONE_PIXEL.to_vec()), "image/png"),
        (file(&jpeg, "application/octet-stream"), "image/jpeg"),
        (file(&webp, "text/plain"), "image/webp"),
        (file(b"GIF89a....", "application/octet-stream"), "image/gif"),
        (file(b"%PDF-1.7 x", ""), "application/pdf"),
    ];
    for (res, want) in cases {
        let http = Arc::new(MockHttp::new().on("/figure", res));
        assert_eq!(lp(&http).figure(DOC, "figures/x").await.unwrap().mime, want);
    }
    // neither a header nor bytes that say what it is, or nothing at all
    for res in [Response::ok(b"<html></html>".to_vec()), file(b"", "image/png")] {
        let http = Arc::new(MockHttp::new().on("/figure", res));
        assert!(matches!(lp(&http).figure(DOC, "figures/x").await, Err(Error::Unavailable(m)) if m.contains("L-Paper")));
    }
}

#[tokio::test]
async fn a_missing_figure_is_not_found() {
    let http = Arc::new(MockHttp::new().on("/figure", status(404, "no such figure")));
    let e = lp(&http).figure(DOC, "figures/none.pdf").await.err();
    assert!(matches!(&e, Some(Error::NotFound(m)) if m == "圖 figures/none.pdf"), "{e:?}");
    assert_eq!(e.map(|e| e.to_string()), Some("找不到：圖 figures/none.pdf".to_string()));
}

#[tokio::test]
async fn no_l_paper_no_figure() {
    let http = Arc::new(MockHttp::new());
    let off = LPaper::new(http.clone(), Arc::new(|| None));
    assert!(matches!(off.figure(DOC, "figures/trees.pdf").await, Err(Error::Unavailable(m)) if m.contains("沒有開著")));
    assert!(http.requests().is_empty(), "no address, nothing sent");
    // an address that does not answer
    let down = Arc::new(MockHttp::new().offline("/figure"));
    assert!(matches!(lp(&down).figure(DOC, "figures/trees.pdf").await, Err(Error::Unavailable(m)) if m.contains("連不上")));
}

#[tokio::test]
async fn a_figure_that_is_too_large_is_refused() {
    // one byte past 20 MB is refused while it is read; the limit itself is still taken
    let big = file(&vec![0u8; MAX_PICTURE as usize + 1], "image/png");
    let http = Arc::new(MockHttp::new().on("/figure", big));
    let e = lp(&http).figure(DOC, "figures/huge.png").await.err();
    assert!(matches!(&e, Some(Error::Invalid(m)) if m == "這張圖太大"), "{e:?}");
    let exact = file(&vec![0u8; MAX_PICTURE as usize], "image/png");
    let http = Arc::new(MockHttp::new().on("/figure", exact));
    assert_eq!(lp(&http).figure(DOC, "figures/huge.png").await.unwrap().bytes.len(), MAX_PICTURE as usize);
}

#[tokio::test]
async fn a_name_outside_the_paper_is_never_sent() {
    let http = Arc::new(MockHttp::new().on("/figure", file(ONE_PIXEL, "image/png")));
    let l = lp(&http);
    for name in ["", "  ", "/etc/trees.png", "../trees.png", "figures/../../trees.png", ".papercomposer/trees.png", "figures/.hidden/trees.png", "./figures/trees.png", "figures//trees.png", "figures\\trees.png", "figures/"] {
        let e = l.figure(DOC, name).await.err();
        assert!(matches!(&e, Some(Error::Invalid(m)) if m.starts_with("圖的路徑不對")), "{name:?}: {e:?}");
    }
    assert!(http.requests().is_empty());
    // the name as the paper writes it, with its folders and without an extension, goes
    l.figure(DOC, " figures/sub/trees ").await.unwrap();
    assert_eq!(http.urls(), vec![format!("{BASE}/api/papers/{DOC}/figure?path=figures%2Fsub%2Ftrees&w=1536")]);
}

#[tokio::test]
async fn what_l_paper_says_no_to_is_said_with_what_to_do() {
    let say = |code, text: &str| {
        let text = text.to_string();
        async move {
            let http = Arc::new(MockHttp::new().on("/figure", status(code, &text)));
            lp(&http).figure(DOC, "figures/trees.pdf").await.err()
        }
    };
    // 400: a name L-Paper does not take
    assert!(matches!(say(400, "invalid paper name").await, Some(Error::Invalid(m)) if m.contains("figures/trees.pdf")));
    // 415: a PDF or EPS it has no tool to turn into a picture; the way out is a PNG
    let e = say(415, "cannot show this figure").await;
    assert!(matches!(&e, Some(Error::Invalid(m)) if m.contains("PNG") && m.contains("figures/trees.pdf") && !m.contains("cannot")), "{e:?}");
    // its model or a tool failing is L-Paper not answering; anything else is L-Paper saying no
    assert!(matches!(say(502, r#"{"error":"轉檔逾時"}"#).await, Some(Error::Unavailable(m)) if m == "轉檔逾時"));
    assert!(matches!(say(500, "disk full").await, Some(Error::Refused(m)) if m == "L-Paper 拒絕：disk full"));
}
