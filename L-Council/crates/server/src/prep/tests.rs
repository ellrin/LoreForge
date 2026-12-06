//! Tests of 會前閱讀: scripted models, `MockHttp`, the fakes of lc-core and temp folders. Nothing
//! here reaches a model, the network or another app. The stages are called as plain functions
//! (a `StageCx` only exists inside a running job); the last two tests run the whole job.

use super::*;
use crate::llm::{Models, task};
use lc_core::fake::Fakes;
use lc_core::text::estimate_tokens;
use lc_core::{BufferSource, Content, Store, sample};
use lore_jobs::{Jobs, status};
use lore_research::{MockHttp, Pace, Record, Response, Source};
use std::collections::BTreeMap;
use std::sync::Arc;

const MEETING: &str = "m0sample";
const READER: &str = "http://127.0.0.1:7890";

// ── helpers ────────────────────────────────────────────

fn test_cfg() -> Config {
    Config { sources: vec![Source::OpenAlex], pace: Pace::none(), ..Config::default() }
}

fn scripted(items: Vec<(&str, Vec<String>)>) -> Models {
    let refs: Vec<(&str, Vec<&str>)> = items.iter().map(|(t, r)| (*t, r.iter().map(String::as_str).collect())).collect();
    let slices: Vec<(&str, &[&str])> = refs.iter().map(|(t, r)| (*t, r.as_slice())).collect();
    Models::scripted(&slices)
}

/// The prep of the sample meeting over these fakes.
fn prep_over(fakes: &Fakes, models: Arc<Models>, http: Arc<MockHttp>, reader: Option<&str>, downloads: std::path::PathBuf) -> Prep {
    let base = reader.map(String::from);
    let deps = PrepDeps { models, store: fakes.store.clone(), paper: fakes.paper.clone(), ghost: fakes.ghost.clone(), http, reader: Arc::new(move || base.clone()), downloads, fulltext: Arc::new(|_| Err("讀不懂這個 PDF".into())), content_text: Arc::new(|c| Err(format!("讀不到 {}", c.title))) };
    Prep { deps, cfg: test_cfg() }
}

struct Rig {
    /// The meeting the rig holds.
    id: String,
    fakes: Fakes,
    models: Arc<Models>,
    http: Arc<MockHttp>,
    dir: tempfile::TempDir,
    prep: Prep,
}

fn rig(models: Models, http: MockHttp, reader: Option<&str>) -> Rig {
    rig_for(sample::meeting(), models, http, reader)
}

/// The prep of this meeting over fakes. A meeting without a document reads its 議題 through
/// [`lc_core::table::Table`] as the server does; the fake paper alone knows nothing of it.
fn rig_for(meeting: Meeting, models: Models, http: MockHttp, reader: Option<&str>) -> Rig {
    let fakes = Fakes::new();
    fakes.store.create(&meeting).unwrap();
    let (models, http) = (Arc::new(models), Arc::new(http));
    let dir = tempfile::tempdir().unwrap();
    let mut prep = prep_over(&fakes, models.clone(), http.clone(), reader, dir.path().join("prep"));
    prep.deps.paper = Arc::new(lc_core::table::Table::new(fakes.paper.clone(), fakes.store.clone()));
    Rig { id: meeting.id, fakes, models, http, dir, prep }
}

impl Rig {
    fn env(&self) -> Env<'_> {
        Env { deps: &self.prep.deps, cfg: &self.prep.cfg }
    }
    fn asked(&self, task: &str) -> usize {
        self.models.sent().iter().filter(|(t, _)| t == task).count()
    }
    fn buffer(&self, seat: &str) -> Vec<lc_core::BufferPart> {
        self.fakes.store.buffer(&self.id, seat).unwrap()
    }
}

fn noop(_: Value) {}

/// A reply of the search-strings task: `(string, aim)` pairs.
fn queries_reply(list: &[(&str, &str)]) -> String {
    json!({ "queries": list.iter().map(|(q, a)| json!({ "q": q, "aim": a })).collect::<Vec<_>>() }).to_string()
}

/// OpenAlex's `abstract_inverted_index` of a sentence.
fn inverted(text: &str) -> Value {
    let mut m: BTreeMap<String, Vec<usize>> = BTreeMap::new();
    for (i, w) in text.split_whitespace().enumerate() {
        m.entry(w.to_string()).or_default().push(i);
    }
    json!(m)
}

/// One synthetic OpenAlex work.
fn work(n: u32, title: &str, abs: Option<&str>, pdf: Option<&str>, cites: u64) -> Value {
    let mut w = json!({
        "display_name": title,
        "doi": format!("https://doi.org/10.5555/demo.{n}"),
        "publication_year": 2000 + (n % 20) as i64,
        "cited_by_count": cites,
        "authorships": [{"author": {"display_name": "Ellrin Example"}}, {"author": {"display_name": "Daidai Example"}}],
        "open_access": {"is_oa": pdf.is_some()},
        "primary_location": {"source": {"display_name": "Journal of Demo Studies"}, "landing_page_url": format!("https://example.org/landing/{n}")},
    });
    if let Some(p) = pdf {
        w["best_oa_location"] = json!({ "pdf_url": p });
    }
    if let Some(a) = abs {
        w["abstract_inverted_index"] = inverted(a);
    }
    w
}

fn results(works: Vec<Value>) -> Response {
    Response::ok(json!({ "results": works }).to_string())
}

fn pdf(tag: &str) -> Response {
    Response::ok(format!("%PDF-1.4\n% synthetic {tag}\n1 0 obj << >> endobj\n%%EOF\n").into_bytes())
}

fn import_ok() -> Response {
    Response::ok(json!({ "paper": { "sha256": "abc" }, "new": true }).to_string())
}

/// A record for hand-made stage inputs.
fn rec(n: u32, title: &str, pdf: Option<&str>) -> Record {
    Record {
        title: title.into(),
        authors: vec!["Ellrin Example".into(), "Daidai Example".into()],
        year: Some(2000 + n as i32),
        doi: Some(format!("10.5555/demo.{n}")),
        abstract_text: Some(format!("Synthetic abstract number {n}. It reports a made-up number of {n} trees. It names one limit.")),
        is_oa: pdf.is_some(),
        pdf_url: pdf.map(String::from),
        ..Default::default()
    }
}

fn paper(n: u32, title: &str, pdf: Option<&str>) -> Paper {
    Paper { key: format!("p{n}"), record: rec(n, title, pdf) }
}

fn pick(n: u32, kind: Kind) -> Pick {
    Pick { key: format!("p{n}"), kind, reason: String::new() }
}

fn ranked(papers: Vec<Paper>, seats: &[(&str, Vec<Pick>)]) -> RankOut {
    RankOut { papers, seats: seats.iter().map(|(s, p)| SeatPicks { seat: s.to_string(), picks: p.clone() }).collect(), warnings: vec![] }
}

// ── step 1: the stage list, queries ────────────────────

#[test]
fn the_stages_are_in_this_order() {
    let r = rig(Models::scripted(&[]), MockHttp::new(), None);
    let specs = r.prep.stages();
    assert_eq!(specs.iter().map(|s| s.id).collect::<Vec<_>>(), ["queries", "find", "rank", "download", "reader", "notes", "buffer", "briefs"]);
    assert_eq!(specs.iter().map(|s| s.model).collect::<Vec<_>>(), [true, false, true, false, false, true, false, true]);
    assert!(specs.iter().all(|s| !s.wait && !s.label.is_empty()));
    assert_eq!((specs[6].label, specs[7].label), ("交給背後靈", "寫每一節的資料"));
    // the frozen constructor gives the same stages
    let deps = r.prep.deps.clone();
    assert_eq!(pipeline(deps).stages().len(), 8);
}

#[tokio::test]
async fn every_expert_gets_its_own_search_strings() {
    let replies = vec![
        queries_reply(&[("canopy cooling review", "review"), ("canopy cooling theory", "classic"), ("urban canopy survey", "review")]),
        // seven strings with a repeat and an empty one: five are kept
        queries_reply(&[("leaf transpiration review", "review"), ("Leaf Transpiration review", "review"), ("", "review"), ("stomatal control classic", "classic"), ("water use survey", "review"), ("sap flow methods", "classic"), ("tree water balance", "classic"), ("extra string", "classic")]),
        // two strings: kept, with a warning
        queries_reply(&[("street design review", "review"), ("street design classic", "classic")]),
    ];
    let r = rig(scripted(vec![(task::PREP_QUERIES, replies)]), MockHttp::new(), None);
    let out = search::queries(&r.env(), MEETING, &noop).await.unwrap();

    assert_eq!(out.seats.iter().map(|s| s.seat.as_str()).collect::<Vec<_>>(), ["expert-1", "expert-2", "expert-3"], "the experts only");
    let first = &out.seats[0];
    assert_eq!(first.field, "都市微氣候");
    assert_eq!(first.queries.iter().map(|p| (p.q.as_str(), p.aim)).collect::<Vec<_>>(), [("canopy cooling review", Aim::Review), ("canopy cooling theory", Aim::Classic), ("urban canopy survey", Aim::Review)]);
    assert_eq!(out.seats[1].queries.len(), search::QUERIES_MAX);
    assert!(out.seats[1].queries.iter().all(|p| !p.q.is_empty()) && out.seats[1].queries[0].q == "leaf transpiration review");
    assert_eq!(out.seats[2].queries.len(), 2);
    assert!(out.warnings.iter().any(|w| w.contains("多了") && w.contains("植物生理")), "{:?}", out.warnings);
    assert!(out.warnings.iter().any(|w| w.contains("只有 2 條") && w.contains("都市設計")), "{:?}", out.warnings);

    // one request each, with that expert's field, the paper's title and its first paragraph
    let sent = r.models.sent();
    assert_eq!(sent.len(), 3);
    let doc = sample::paper();
    for (i, field) in ["都市微氣候", "植物生理", "都市設計"].iter().enumerate() {
        let (t, ask) = &sent[i];
        assert_eq!(t, task::PREP_QUERIES);
        assert!(ask.schema.is_some());
        assert!(ask.user.contains(field) && ask.user.contains(&doc.title) && ask.user.contains(&doc.sections[0].paragraphs[0]), "{}", ask.user);
        for other in ["都市微氣候", "植物生理", "都市設計"].iter().filter(|o| *o != field) {
            assert!(!ask.user.contains(other), "the request of {field} names {other}");
        }
    }
}

#[tokio::test]
async fn a_failing_model_stops_the_stage_with_a_line_that_says_what_to_do() {
    // no script for the task: the model cannot run
    let r = rig(Models::scripted(&[]), MockHttp::new(), None);
    let e = search::queries(&r.env(), MEETING, &noop).await.unwrap_err();
    assert!(e.message.contains("搜尋用語") && e.message.contains("設定 → 模型") && e.message.contains("繼續"), "{}", e.message);
    // a reply with nothing in it is no answer
    let r = rig(scripted(vec![(task::PREP_QUERIES, vec![queries_reply(&[])])]), MockHttp::new(), None);
    let e = search::queries(&r.env(), MEETING, &noop).await.unwrap_err();
    assert!(e.message.contains("沒有給") && e.message.contains("繼續"), "{}", e.message);
    // an unknown meeting
    let e = search::queries(&r.env(), "nope", &noop).await.unwrap_err();
    assert_eq!(e.status, 404);
    assert!(e.message.contains("重新開會"), "{}", e.message);
}

// ── step 2: find, rank ─────────────────────────────────

fn tree_abstract(n: u32) -> String {
    format!("This synthetic study {n} measures canopy cover and air temperature along street segments.")
}

/// What the three experts search for in the next tests, and what OpenAlex answers.
fn find_fixture() -> (Vec<String>, MockHttp) {
    let replies = vec![
        queries_reply(&[("canopyreview", "review"), ("canopyclassic", "classic")]),
        queries_reply(&[("xylemreview", "review")]),
        queries_reply(&[("designreview", "review")]),
    ];
    // seat 1: reviews 1..=14 by the first string, classics 101..=112 and the first two reviews
    // again (same DOI, another title spelling) by the second; one work has no abstract
    let mut a: Vec<Value> = (1..=14).map(|n| work(n, &format!("Canopy Cooling Review {n}"), Some(&tree_abstract(n)), None, if n == 1 { 1000 } else if n == 2 { 900 } else { 100 - n as u64 })).collect();
    a.push(work(500, "Canopy Study Without Abstract", None, None, 5));
    let mut b: Vec<Value> = (101..=112).map(|n| work(n, &format!("Canopy Classic {n}"), Some(&tree_abstract(n)), None, 300 - n as u64)).collect();
    b.push(work(1, "CANOPY COOLING REVIEW 1.", Some(&tree_abstract(1)), None, 1000));
    b.push(work(2, "Canopy cooling review 2", Some(&tree_abstract(2)), None, 900));
    // seat 2: the first review of seat 1 again, and three of its own
    let mut c: Vec<Value> = vec![work(1, "Canopy Cooling Review 1", Some(&tree_abstract(1)), None, 1000)];
    c.extend((201..=203).map(|n| work(n, &format!("Xylem Study {n}"), Some(&tree_abstract(n)), None, 50 - (n as u64 - 200))));
    let http = MockHttp::new()
        .on("search=canopyreview", results(a))
        .on("search=canopyclassic", results(b))
        .on("search=xylemreview", results(c))
        .on("search=designreview", results(vec![]));
    (replies, http)
}

#[tokio::test]
async fn found_papers_are_deduped_and_at_most_fifteen_a_seat() {
    let (qreplies, http) = find_fixture();
    // seat 1: twelve reviews (one id outside the list), seven classics (one repeated id);
    // seat 2: the shared review and two classics
    let reviews: Vec<Value> = (0..12).map(|i| json!({ "id": i, "reason": "近的" })).chain([json!({ "id": 99 })]).collect();
    let classics: Vec<Value> = [12, 13, 14, 15, 16, 17, 18, 3].iter().map(|i| json!({ "id": i })).collect();
    let rank1 = json!({ "reviews": reviews, "classics": classics });
    let rank2 = json!({ "reviews": [{ "id": 0 }], "classics": [{ "id": 1 }, { "id": 2 }] });
    let models = scripted(vec![(task::PREP_QUERIES, qreplies), (task::PREP_RANK, vec![rank1.to_string(), rank2.to_string()])]);
    let r = rig(models, http, None);

    let q = search::queries(&r.env(), MEETING, &noop).await.unwrap();
    let f = search::find(&r.env(), &q, &noop).await.unwrap();
    assert!(!f.offline);
    // 14 reviews + 12 classics for seat 1 (the two repeated reviews are not counted twice)
    let seat1 = f.seats.iter().find(|s| s.seat == "expert-1").unwrap();
    assert_eq!(seat1.found.len(), 26);
    let mut keys: Vec<&str> = seat1.found.iter().map(|x| x.key.as_str()).collect();
    keys.sort();
    keys.dedup();
    assert_eq!(keys.len(), 26, "one entry for each paper");
    let title_key = |t: &str| f.papers.iter().find(|p| p.record.title == t).map(|p| p.key.clone()).unwrap_or_default();
    let r1 = title_key("Canopy Cooling Review 1");
    assert!(!r1.is_empty());
    // r1 and r2 were found by both strings of seat 1, and r1 by seat 2 as well: one key
    let via = |seat: &str, key: &str| f.seats.iter().find(|s| s.seat == seat).unwrap().found.iter().find(|x| x.key == key).map(|x| x.via.iter().map(|p| p.q.clone()).collect::<Vec<_>>());
    assert_eq!(via("expert-1", &r1), Some(vec!["canopyreview".to_string(), "canopyclassic".to_string()]));
    assert_eq!(via("expert-2", &r1), Some(vec!["xylemreview".to_string()]));
    assert_eq!(f.papers.iter().filter(|p| p.record.title.to_lowercase().trim_end_matches('.') == "canopy cooling review 1").count(), 1);
    assert_eq!(f.seats.iter().find(|s| s.seat == "expert-2").unwrap().found.len(), 4);
    assert!(f.seats.iter().find(|s| s.seat == "expert-3").unwrap().found.is_empty());
    // the paper without an abstract is not listed, and the warning names it
    assert!(f.papers.iter().all(|p| p.record.title != "Canopy Study Without Abstract"));
    assert!(f.warnings.iter().any(|w| w.contains("沒有摘要") && w.contains("Canopy Study Without Abstract")), "{:?}", f.warnings);
    // 26 + 3 papers in all
    assert_eq!(f.papers.len(), 29);

    let out = search::rank(&r.env(), MEETING, &f, &noop).await.unwrap();
    assert_eq!(r.asked(task::PREP_RANK), 2, "nobody to rank for expert-3");
    let s1 = out.seats.iter().find(|s| s.seat == "expert-1").unwrap();
    let reviews = s1.picks.iter().filter(|p| p.kind == Kind::Review).count();
    let classics = s1.picks.iter().filter(|p| p.kind == Kind::Classic).count();
    assert_eq!((reviews, classics, s1.picks.len()), (10, 5, 15), "reviews first, the classics take the rest up to fifteen");
    let mut picked: Vec<&str> = s1.picks.iter().map(|p| p.key.as_str()).collect();
    picked.sort();
    picked.dedup();
    assert_eq!(picked.len(), 15, "no paper twice");
    assert!(s1.picks.iter().all(|p| seat1.found.iter().any(|x| x.key == p.key)), "only papers this seat found");
    assert!(s1.picks.iter().any(|p| p.key == r1 && p.kind == Kind::Review));
    assert!(out.warnings.iter().any(|w| w.contains("不在候選裡或重複") && w.contains("都市微氣候")), "{:?}", out.warnings);
    assert!(out.warnings.iter().any(|w| w.contains("超過上限")), "{:?}", out.warnings);
    // the shared review is one paper that serves two seats
    let s2 = out.seats.iter().find(|s| s.seat == "expert-2").unwrap();
    assert!(s2.picks.iter().any(|p| p.key == r1 && p.kind == Kind::Review));
    assert_eq!(out.papers.iter().filter(|p| p.key == r1).count(), 1);
    assert_eq!(out.papers.len(), 15 + 2, "the seats share the review; the two classics of seat 2 are its own");
    assert!(out.seats.iter().find(|s| s.seat == "expert-3").unwrap().picks.is_empty());
    // the model was shown the numbered candidates of that seat only
    let asks: Vec<_> = r.models.sent().into_iter().filter(|(t, _)| t == task::PREP_RANK).collect();
    assert!(asks[0].1.user.contains("[25]") && !asks[0].1.user.contains("[26]") && asks[0].1.user.contains("都市微氣候"));
    assert!(!asks[1].1.user.contains("Canopy Classic"), "seat 2 never saw seat 1's classics");
}

#[tokio::test]
async fn the_ranking_model_sees_at_most_forty_candidates_and_the_cut_is_said() {
    let many: Vec<Value> = (1..=45).map(|n| work(n, &format!("Canopy Cooling Review {n}"), Some(&tree_abstract(n)), None, 500 - n as u64)).collect();
    let http = MockHttp::new().on("search=manyreview", results(many));
    let q = queries_reply(&[("manyreview", "review")]);
    let models = scripted(vec![(task::PREP_QUERIES, vec![q.clone(), q.clone(), q]), (task::PREP_RANK, vec![json!({ "reviews": [{ "id": 0 }], "classics": [] }).to_string()])]);
    let r = rig(models, http, None);
    let queries = search::queries(&r.env(), MEETING, &noop).await.unwrap();
    let f = search::find(&r.env(), &queries, &noop).await.unwrap();
    assert_eq!(f.papers.len(), 45);
    let out = search::rank(&r.env(), MEETING, &f, &noop).await.unwrap();
    let ask = r.models.sent().into_iter().find(|(t, _)| t == task::PREP_RANK).unwrap().1;
    assert!(ask.user.contains("[39]") && !ask.user.contains("[40]"));
    assert!(out.warnings.iter().any(|w| w.contains("45") && w.contains("40")), "{:?}", out.warnings);
    // the best cited paper came first
    assert!(ask.user.contains("[0] Canopy Cooling Review 1 "));
}

#[tokio::test]
async fn without_a_network_nothing_is_found_and_the_job_goes_on() {
    let (qreplies, _) = find_fixture();
    // no route at all: every request is "no network"; and no script for the ranking or the notes
    let r = rig(scripted(vec![(task::PREP_QUERIES, qreplies)]), MockHttp::new(), None);
    let q = search::queries(&r.env(), MEETING, &noop).await.unwrap();
    let f = search::find(&r.env(), &q, &noop).await.expect("no network does not fail the stage");
    assert!(f.offline && f.papers.is_empty());
    assert_eq!(f.seats.len(), 3, "every seat has its (empty) entry");
    assert!(f.seats.iter().all(|s| s.found.is_empty()));
    assert_eq!(r.http.requests().len(), 1, "the first search found out; nobody asked again");

    let ranked = search::rank(&r.env(), MEETING, &f, &noop).await.unwrap();
    assert!(ranked.papers.is_empty() && ranked.seats.len() == 3 && ranked.seats.iter().all(|s| s.picks.is_empty()));
    let d = fetch::download(&r.env(), &ranked, &noop).await;
    let rd = fetch::reader(&r.env(), &d, &ranked, &noop).await;
    let n = read::notes(&r.env(), MEETING, &ranked, &d, &noop).await.unwrap();
    assert!(d.files.is_empty() && d.missing.is_empty() && rd.state == "none" && n.notes.is_empty());
    assert_eq!((r.asked(task::PREP_RANK), r.asked(task::PREP_NOTES)), (0, 0), "no model call without papers");
    assert_eq!(r.http.requests().len(), 1);
}

#[tokio::test]
async fn a_source_that_asks_to_slow_down_is_left_out_and_said() {
    let qr = queries_reply(&[("slowone", "review"), ("slowtwo", "classic")]);
    let http = MockHttp::new().on("search=slowone", Response::status(429, "")).on("search=slowtwo", results(vec![work(1, "Canopy Cooling Review 1", Some(&tree_abstract(1)), None, 10)]));
    let r = rig(scripted(vec![(task::PREP_QUERIES, vec![qr.clone(), qr.clone(), qr])]), http, None);
    let q = search::queries(&r.env(), MEETING, &noop).await.unwrap();
    let f = search::find(&r.env(), &q, &noop).await.unwrap();
    assert!(!f.offline && f.papers.is_empty(), "the only source was dropped after the first search");
    assert!(f.warnings.iter().any(|w| w.contains("OpenAlex")), "{:?}", f.warnings);
    assert!(f.warnings.iter().any(|w| w.contains("沒有再找")), "{:?}", f.warnings);
}

// ── step 3: download, reader ───────────────────────────

fn files_of(d: &DownloadOut) -> Vec<String> {
    d.files.keys().cloned().collect()
}

#[tokio::test]
async fn what_cannot_be_downloaded_is_listed() {
    let http = MockHttp::new()
        .on("example.org/papers/a.pdf", pdf("a"))
        .on("example.org/papers/c.pdf", Response::ok("<html>please log in</html>"))
        .on("example.org/papers/d.pdf", Response::status(404, ""))
        .on("example.org/papers/f.pdf", pdf("f"));
    // the order: a ok, b closed, c html, d 404, e no route (no network), f would be fine but comes after
    let http = http.offline("example.org/papers/e.pdf");
    let r = rig(Models::scripted(&[]), http, None);
    let papers = vec![
        paper(1, "Synthetic Paper A", Some("https://example.org/papers/a.pdf")),
        paper(2, "Synthetic Paper B", None),
        paper(3, "Synthetic Paper C", Some("https://example.org/papers/c.pdf")),
        paper(4, "Synthetic Paper D", Some("https://example.org/papers/d.pdf")),
        paper(5, "Synthetic Paper E", Some("https://example.org/papers/e.pdf")),
        paper(6, "Synthetic Paper F", Some("https://example.org/papers/f.pdf")),
    ];
    // paper 1 is on the list of two seats; it is still fetched once
    let rk = ranked(papers, &[("expert-1", vec![pick(1, Kind::Review), pick(2, Kind::Classic)]), ("expert-2", vec![pick(1, Kind::Review), pick(3, Kind::Classic), pick(4, Kind::Classic), pick(5, Kind::Classic), pick(6, Kind::Classic)])]);
    let seen = std::sync::Mutex::new(Vec::<Value>::new());
    let d = fetch::download(&r.env(), &rk, &|v| seen.lock().unwrap().push(v)).await;

    assert_eq!(files_of(&d), ["p1"]);
    let file = std::path::PathBuf::from(&d.files["p1"]);
    assert!(file.is_file() && file.starts_with(r.dir.path().join("prep")), "{file:?}");
    assert_eq!(r.http.urls().iter().filter(|u| u.ends_with("a.pdf")).count(), 1, "each paper once");
    let missing: Vec<(&str, &str)> = d.missing.iter().map(|m| (m.title.as_str(), m.reason.as_str())).collect();
    assert_eq!(missing.len(), 5);
    assert_eq!(missing[0], ("Synthetic Paper B", "不是開放取用，沒有下載"));
    assert_eq!(missing[1], ("Synthetic Paper C", "下載的不是 PDF"));
    assert!(missing[2].1.contains("404"), "{missing:?}");
    assert_eq!(missing[3], ("Synthetic Paper E", "沒有網路"));
    assert_eq!(missing[4], ("Synthetic Paper F", "沒有網路"), "after the network went, no more tries");
    assert!(!r.http.urls().iter().any(|u| u.ends_with("f.pdf")));
    assert!(d.offline && d.warnings.iter().any(|w| w.contains("沒有網路")));
    assert_eq!(seen.lock().unwrap().last().unwrap(), &json!({ "downloaded": 1, "missing": 5 }));
}

fn two_files(r: &Rig) -> (RankOut, DownloadOut) {
    let rk = ranked(vec![paper(1, "Synthetic Paper A", None), paper(2, "Synthetic Paper B", None)], &[("expert-1", vec![pick(1, Kind::Review), pick(2, Kind::Classic)])]);
    let mut d = DownloadOut::default();
    for (k, tag) in [("p1", "a"), ("p2", "b")] {
        let path = r.dir.path().join(format!("{tag}.pdf"));
        std::fs::write(&path, format!("%PDF-1.4 {tag}")).unwrap();
        d.files.insert(k.into(), path.to_string_lossy().to_string());
    }
    (rk, d)
}

#[tokio::test]
async fn papers_wait_when_l_reader_is_closed() {
    let r = rig(Models::scripted(&[]), MockHttp::new(), None);
    let (rk, d) = two_files(&r);
    let out = fetch::reader(&r.env(), &d, &rk, &noop).await;
    assert_eq!((out.state.as_str(), out.imported), ("waiting", 0));
    assert_eq!(out.waiting.iter().map(|w| w.title.as_str()).collect::<Vec<_>>(), ["Synthetic Paper A", "Synthetic Paper B"]);
    assert!(out.waiting[0].path.ends_with("a.pdf"));
    assert!(out.warnings.iter().any(|w| w.contains("L-Reader 沒有開啟") && w.contains('2')), "{:?}", out.warnings);
    assert!(r.http.requests().is_empty(), "L-Reader was not called");

    // no files at all: nothing to hand over
    let out = fetch::reader(&r.env(), &DownloadOut::default(), &rk, &noop).await;
    assert_eq!((out.state.as_str(), out.waiting.len()), ("none", 0));

    // L-Reader runs at that address but does not answer: the same as closed
    let r = rig(Models::scripted(&[]), MockHttp::new(), Some(READER));
    let (rk, d) = two_files(&r);
    let out = fetch::reader(&r.env(), &d, &rk, &noop).await;
    assert_eq!((out.state.as_str(), out.waiting.len()), ("waiting", 2));
}

#[tokio::test]
async fn papers_go_into_l_reader_when_it_runs() {
    let r = rig(Models::scripted(&[]), MockHttp::new().on("api/papers/import", import_ok()), Some(READER));
    let (rk, d) = two_files(&r);
    let out = fetch::reader(&r.env(), &d, &rk, &noop).await;
    assert_eq!((out.state.as_str(), out.imported, out.waiting.len(), out.refused.len()), ("imported", 2, 0, 0));
    let reqs = r.http.requests();
    assert_eq!(reqs.len(), 2);
    assert_eq!(reqs[0].url, format!("{READER}/api/papers/import"));
    assert!(String::from_utf8_lossy(reqs[0].body.as_deref().unwrap()).contains("a.pdf"));

    // L-Reader says no to a file: it is listed with the reason, the other one goes in
    let refuse = Response::status(400, json!({ "error": "壞掉的檔案" }).to_string());
    let r = rig(Models::scripted(&[]), MockHttp::new().seq("api/papers/import", vec![refuse, import_ok()]), Some(READER));
    let (rk, d) = two_files(&r);
    let out = fetch::reader(&r.env(), &d, &rk, &noop).await;
    assert_eq!((out.imported, out.refused.len()), (1, 1));
    assert_eq!((out.refused[0].title.as_str(), out.refused[0].reason.as_str()), ("Synthetic Paper A", "壞掉的檔案"));
    assert!(out.warnings.iter().any(|w| w.contains("Synthetic Paper A") && w.contains("壞掉的檔案")));
    assert_eq!(out.state, "imported");

    // a file that is gone from the folder is listed too
    let r = rig(Models::scripted(&[]), MockHttp::new().on("api/papers/import", import_ok()), Some(READER));
    let (rk, d) = two_files(&r);
    std::fs::remove_file(r.dir.path().join("b.pdf")).unwrap();
    let out = fetch::reader(&r.env(), &d, &rk, &noop).await;
    assert_eq!((out.imported, out.refused.len()), (1, 1));
    assert_eq!(out.refused[0].title, "Synthetic Paper B");
}

// ── step 4: notes ──────────────────────────────────────

use async_trait::async_trait;
use lc_core::{Brief, BriefIn, BriefOut, Ghost, Link, PaperSection, QueryState, SeatStatus};
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

/// The fake full-text reader: a file's own text is its text; `ERR:why` is a file nobody can read.
fn read_file_text(path: &Path) -> Result<String, String> {
    let t = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
    match t.strip_prefix("ERR:") {
        Some(why) => Err(why.to_string()),
        None => Ok(t),
    }
}

/// From now on the rig's papers are read from their files.
fn read_files(r: &mut Rig) {
    r.prep.deps.fulltext = Arc::new(read_file_text);
}

/// A download list in which each key has a file holding this text.
fn downloaded(r: &Rig, texts: &[(&str, &str)]) -> DownloadOut {
    let mut d = DownloadOut::default();
    for (key, text) in texts {
        let path = r.dir.path().join(format!("{key}.pdf"));
        std::fs::write(&path, text).unwrap();
        d.files.insert(key.to_string(), path.to_string_lossy().to_string());
    }
    d
}

fn missing(key: &str, title: &str, reason: &str) -> Missing {
    Missing { key: key.into(), title: title.into(), reason: reason.into() }
}

/// What the model answers for a paper from its abstract.
fn notes_reply(n: usize) -> String {
    json!({ "claims": [format!("第 {n} 篇的主張")], "numbers": [format!("共 {n} 棵樹")], "methods": [], "limits": ["只有一個城市"] }).to_string()
}

/// What the model answers for a paper read in full.
fn full_reply() -> String {
    json!({
        "claims": ["樹蔭讓街道降溫"],
        "results": ["午後氣溫降低 3.2 度，條件是土壤濕潤"],
        "numbers": ["共量測三條街"],
        "methods": ["以感測器逐時量測"],
        "limits": [],
        "definitions": ["樹冠覆蓋率：樹冠投影面積占街段面積的比例"],
        "figures": ["圖 2：樹冠覆蓋率與氣溫的關係"]
    })
    .to_string()
}

fn requests_about(r: &Rig, title: &str) -> Vec<crate::llm::Ask> {
    r.models.sent().into_iter().filter(|(t, a)| t == task::PREP_NOTES && a.user.contains(title)).map(|(_, a)| a).collect()
}

#[tokio::test]
async fn notes_are_written_from_the_full_text() {
    const ONLY_IN_FULL: &str = "The plane trees were watered every Friday morning during the 2019 trial.";
    let mut r = rig(scripted(vec![(task::PREP_NOTES, vec![full_reply()])]), MockHttp::new(), None);
    read_files(&mut r);
    let rk = ranked(vec![paper(1, "Synthetic Paper A", None), paper(2, "Synthetic Paper B", None)], &[("expert-1", vec![pick(1, Kind::Review), pick(2, Kind::Classic)])]);
    let text = format!("Methods\n\n{ONLY_IN_FULL}\n\nResults and Figure 2");
    let mut d = downloaded(&r, &[("p1", text.as_str())]);
    d.missing.push(missing("p2", "Synthetic Paper B", "不是開放取用，沒有下載"));
    let n = read::notes(&r.env(), MEETING, &rk, &d, &noop).await.unwrap();

    // the request of the paper holds a sentence that is only in its full text, and says so
    let a = requests_about(&r, "Synthetic Paper A");
    assert_eq!(a.len(), 1);
    assert!(a[0].user.contains(ONLY_IN_FULL) && a[0].user.contains("Full text:") && !a[0].user.contains("Abstract:"), "{}", a[0].user);
    assert!(a[0].system.contains("full text") && a[0].system.contains("definitions") && a[0].system.contains("figures"));
    assert!(a[0].cloud.is_none(), "the notes belong to no seat: the task's own model");
    // the paper that was not downloaded is written from its abstract
    let b = requests_about(&r, "Synthetic Paper B");
    assert!(b.len() == 1 && b[0].user.contains("Synthetic abstract number 2") && !b[0].user.contains(ONLY_IN_FULL) && !b[0].user.contains("Full text:"));

    assert_eq!(n.from_full, ["p1"]);
    assert!(n.full_text);
    let (full, abs) = (&n.notes["p1"], &n.notes["p2"]);
    for want in ["主張：樹蔭讓街道降溫", "結果：午後氣溫降低 3.2 度", "數字：共量測三條街", "方法：以感測器逐時量測", "限制：全文沒有提到", "定義：樹冠覆蓋率", "圖表：圖 2"] {
        assert!(full.contains(want), "{want} in {full}");
    }
    assert!(abs.contains("主張：") && abs.contains("限制：摘要沒有提到") && !abs.contains("結果：") && !abs.contains("定義："), "{abs}");
    assert_eq!(n.warnings, ["「Synthetic Paper B」讀不到全文（不是開放取用，沒有下載），筆記只依摘要。"]);
}

#[tokio::test]
async fn the_notes_of_a_full_text_stay_under_the_cap() {
    let long: Vec<String> = (0..400).map(|i| format!("第{i}項很長的結果{}", "字".repeat(20))).collect();
    let huge = json!({ "claims": ["主張"], "results": long, "numbers": [], "methods": [], "limits": [], "definitions": ["定義"], "figures": ["圖 1"] }).to_string();
    let mut r = rig(scripted(vec![(task::PREP_NOTES, vec![huge])]), MockHttp::new(), None);
    read_files(&mut r);
    let rk = ranked(vec![paper(1, "Synthetic Paper A", None)], &[("expert-1", vec![pick(1, Kind::Review)])]);
    let d = downloaded(&r, &[("p1", "A text.")]);
    let n = read::notes(&r.env(), MEETING, &rk, &d, &noop).await.unwrap();
    assert_eq!(read::NOTES_TOKENS, 3_000);
    assert!(estimate_tokens(&n.notes["p1"]) <= read::NOTES_TOKENS && n.notes["p1"].starts_with("主張：主張"), "{}", estimate_tokens(&n.notes["p1"]));
    assert!(n.warnings.iter().any(|w| w.contains("Synthetic Paper A") && w.contains("太長")), "{:?}", n.warnings);
    assert_eq!(n.from_full, ["p1"], "cut notes are still notes of the full text");
}

#[tokio::test]
async fn a_paper_without_full_text_gets_notes_from_its_abstract_and_is_named() {
    let mut r = rig(scripted(vec![(task::PREP_NOTES, vec![notes_reply(1)])]), MockHttp::new(), None);
    read_files(&mut r);
    let mut no_abstract = paper(5, "Synthetic Paper E", None);
    no_abstract.record.abstract_text = None;
    let rk = ranked(
        vec![paper(1, "Synthetic Paper A", None), paper(2, "Synthetic Paper B", None), paper(3, "Synthetic Paper C", None), paper(4, "Synthetic Paper D", None), no_abstract],
        &[("expert-1", vec![pick(1, Kind::Review), pick(2, Kind::Review), pick(3, Kind::Review), pick(4, Kind::Review), pick(5, Kind::Review)])],
    );
    // A: a file nobody can read; B: not downloaded, and said why; C: not in the list at all;
    // D: the file is gone; E: no abstract either
    let mut d = downloaded(&r, &[("p1", "ERR:沒有文字（可能是掃描檔）")]);
    d.files.insert("p4".into(), r.dir.path().join("gone.pdf").to_string_lossy().to_string());
    d.missing.push(missing("p2", "Synthetic Paper B", "沒有網路"));
    let n = read::notes(&r.env(), MEETING, &rk, &d, &noop).await.unwrap();

    assert!(n.from_full.is_empty() && !n.full_text);
    assert_eq!(n.notes.keys().map(String::as_str).collect::<Vec<_>>(), ["p1", "p2", "p3", "p4"]);
    assert_eq!(r.asked(task::PREP_NOTES), 4, "none for the paper with neither an abstract nor a text");
    for w in [
        "「Synthetic Paper A」讀不到全文（沒有文字（可能是掃描檔）），筆記只依摘要。",
        "「Synthetic Paper B」讀不到全文（沒有網路），筆記只依摘要。",
        "「Synthetic Paper C」讀不到全文（沒有下載），筆記只依摘要。",
        "「Synthetic Paper D」讀不到全文（檔案不見了，請重新下載），筆記只依摘要。",
    ] {
        assert!(n.warnings.iter().any(|x| x == w), "{w} in {:?}", n.warnings);
    }
    assert!(n.warnings.iter().any(|w| w.contains("Synthetic Paper E") && w.contains("沒有摘要") && w.contains("沒有下載")), "{:?}", n.warnings);
    assert_eq!(n.warnings.len(), 5);
    // the requests carry the abstract and no text
    for a in r.models.sent().iter().map(|(_, a)| a) {
        assert!(a.user.contains("Abstract:") && !a.user.contains("Full text:"));
    }
}

#[tokio::test]
async fn a_long_full_text_is_cut_at_a_page_and_said() {
    // thirty pages of about 5,000 tokens each: 150,000 in all, 120,000 are given
    let pages: Vec<String> = (0..30).map(|i| format!("頁{i}開始{}頁{i}結束", "樹".repeat(4_990))).collect();
    let text = pages.join("\n\n");
    assert!(estimate_tokens(&text) > read::FULLTEXT_TOKENS);
    let mut r = rig(scripted(vec![(task::PREP_NOTES, vec![full_reply()])]), MockHttp::new(), None);
    read_files(&mut r);
    let rk = ranked(vec![paper(1, "Synthetic Paper A", None)], &[("expert-1", vec![pick(1, Kind::Review)])]);
    let d = downloaded(&r, &[("p1", text.as_str())]);
    let n = read::notes(&r.env(), MEETING, &rk, &d, &noop).await.unwrap();

    let ask = requests_about(&r, "Synthetic Paper A").remove(0);
    let body = ask.user.split("Full text:\n").nth(1).expect("the text is in the request");
    assert!(estimate_tokens(body) <= read::FULLTEXT_TOKENS + 2, "{}", estimate_tokens(body));
    let kept = (0..30).filter(|i| body.contains(&format!("頁{i}開始"))).count();
    assert_eq!(kept, 24, "the most whole pages that fit");
    for i in 0..kept {
        assert!(body.contains(&format!("頁{i}結束")), "page {i} was cut in the middle");
    }
    assert!(!body.contains(&format!("頁{kept}開始")));
    assert!(body.trim_end().ends_with(&format!("頁{}結束", kept - 1)), "the cut is at a page break");
    // said once, naming the paper; the notes are still of the full text
    let said: Vec<&String> = n.warnings.iter().filter(|w| w.contains("Synthetic Paper A") && w.contains("太長")).collect();
    assert_eq!(said.len(), 1, "{:?}", n.warnings);
    assert_eq!(n.from_full, ["p1"]);
}

#[test]
fn cutting_at_a_page_always_holds_the_limit() {
    let limit = 220;
    // under the limit: untouched
    assert_eq!(read::cut_at_page("短短的。", 100), ("短短的。".to_string(), false));
    // ASCII: four characters a token; the last page that fits is the last one kept
    let ascii = format!("{}\n\n{}\n\n{}", "a".repeat(400), "b".repeat(400), "c".repeat(400));
    let (t, cut) = read::cut_at_page(&ascii, limit);
    assert!(cut && t == format!("{}\n\n{}", "a".repeat(400), "b".repeat(400)), "{}", t.len());
    assert!(estimate_tokens(&t) <= limit);
    // no page break at all, or a first page that is too long: cut at a character
    let one = "樹".repeat(5_000);
    let (t, cut) = read::cut_at_page(&one, 1_000);
    assert!(cut && estimate_tokens(&t) == 1_000);
    let (t, cut) = read::cut_at_page(&format!("{one}\n\n{one}"), 1_000);
    assert!(cut && estimate_tokens(&t) == 1_000 && !t.contains('\n'));
    // never inside a character
    let (t, _) = read::cut_at_page(&"é樹x".repeat(4_000), 999);
    assert!(estimate_tokens(&t) <= 999 && !t.is_empty());
}

#[tokio::test]
async fn notes_come_from_the_abstract_and_stay_under_the_cap() {
    let long: Vec<String> = (0..400).map(|i| format!("第{i}項很長的說明{}", "字".repeat(20))).collect();
    let huge = json!({ "claims": long, "numbers": ["n"], "methods": ["m"], "limits": ["l"] }).to_string();
    let r = rig(scripted(vec![(task::PREP_NOTES, vec![notes_reply(1), huge, "not json at all".into()])]), MockHttp::new(), None);
    let mut no_abstract = paper(3, "Synthetic Paper C", None);
    no_abstract.record.abstract_text = None;
    let rk = ranked(vec![paper(1, "Synthetic Paper A", None), paper(2, "Synthetic Paper B", None), no_abstract, paper(4, "Synthetic Paper D", None)], &[("expert-1", vec![pick(1, Kind::Review)])]);
    let n = read::notes(&r.env(), MEETING, &rk, &DownloadOut::default(), &noop).await.unwrap();

    assert!(!n.full_text && n.from_full.is_empty());
    assert!(n.notes["p1"].contains("主張：第 1 篇的主張") && n.notes["p1"].contains("數字：共 1 棵樹") && n.notes["p1"].contains("方法：摘要沒有提到"), "{}", n.notes["p1"]);
    assert!(estimate_tokens(&n.notes["p2"]) <= read::NOTES_TOKENS && n.notes["p2"].starts_with("主張："), "{}", estimate_tokens(&n.notes["p2"]));
    assert!(n.warnings.iter().any(|w| w.contains("Synthetic Paper B") && w.contains("太長")), "{:?}", n.warnings);
    // no abstract and no text: no call, no note, said
    assert!(!n.notes.contains_key("p3") && n.warnings.iter().any(|w| w.contains("Synthetic Paper C") && w.contains("沒有摘要")));
    assert_eq!(r.asked(task::PREP_NOTES), 3, "p1, p2 and p4; none for the paper without an abstract");
    // a call that failed: the abstract itself, and said
    assert!(n.notes["p4"].starts_with("摘要（原文）：") && n.notes["p4"].contains("Synthetic abstract number 4"), "{}", n.notes["p4"]);
    assert!(n.warnings.iter().any(|w| w.contains("Synthetic Paper D") && w.contains("摘要原文")));
    // the request carries that paper's text and nothing of another
    let sent = r.models.sent();
    assert!(sent[0].1.user.contains("Synthetic abstract number 1") && !sent[0].1.user.contains("number 2"));
    assert!(sent[0].1.user.contains(&sample::paper().title));
}

#[tokio::test]
async fn an_empty_notes_reply_gives_the_abstract_and_says_so() {
    let empty = json!({ "claims": [], "numbers": [" "], "methods": [], "limits": [] }).to_string();
    let r = rig(scripted(vec![(task::PREP_NOTES, vec![empty])]), MockHttp::new(), None);
    let rk = ranked(vec![paper(1, "Synthetic Paper A", None)], &[("expert-1", vec![pick(1, Kind::Review)])]);
    let n = read::notes(&r.env(), MEETING, &rk, &DownloadOut::default(), &noop).await.unwrap();
    assert!(n.notes["p1"].starts_with("摘要（原文）：") && !n.notes["p1"].contains("摘要沒有提到"), "{}", n.notes["p1"]);
    assert!(n.warnings.iter().any(|w| w.contains("Synthetic Paper A") && w.contains("沒有給") && w.contains("摘要原文")), "{:?}", n.warnings);
}

#[tokio::test]
async fn when_every_notes_call_fails_the_stage_fails() {
    let r = rig(Models::scripted(&[]), MockHttp::new(), None);
    let rk = ranked(vec![paper(1, "Synthetic Paper A", None)], &[("expert-1", vec![pick(1, Kind::Review)])]);
    let e = read::notes(&r.env(), MEETING, &rk, &DownloadOut::default(), &noop).await.unwrap_err();
    assert!(e.message.contains("設定 → 模型") && e.message.contains("繼續"), "{}", e.message);
    // a text that was read does not make a failed call a success
    let mut r = rig(Models::scripted(&[]), MockHttp::new(), None);
    read_files(&mut r);
    let d = downloaded(&r, &[("p1", "A text.")]);
    assert!(read::notes(&r.env(), MEETING, &rk, &d, &noop).await.is_err());
}

// ── step 5: each expert's material ─────────────────────

fn notes_for(n: u32, text: &str) -> NotesOut {
    NotesOut { notes: (1..=n).map(|i| (format!("p{i}"), text.to_string())).collect(), ..Default::default() }
}

#[tokio::test]
async fn each_expert_s_material_is_its_papers_notes_and_no_paper_part() {
    let r = rig(Models::scripted(&[]), MockHttp::new(), None);
    let rk = ranked(
        vec![paper(1, "Synthetic Paper A", None), paper(2, "Synthetic Paper B", None), paper(3, "Synthetic Paper C", None)],
        &[("expert-1", vec![pick(1, Kind::Review), pick(2, Kind::Classic)]), ("expert-2", vec![pick(2, Kind::Review), pick(3, Kind::Classic)]), ("expert-3", vec![])],
    );
    let notes = NotesOut { notes: [("p1", "主張：甲"), ("p2", "主張：乙"), ("p3", "主張：丙")].iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(), ..Default::default() };
    let out = read::buffer(&r.env(), MEETING, &rk, &notes, &noop).await.unwrap();

    let summary: Vec<(&str, &str, usize)> = out.seats.iter().map(|s| (s.seat.as_str(), s.state.as_str(), s.parts)).collect();
    assert_eq!(summary, [("expert-1", "filled", 2), ("expert-2", "filled", 2), ("expert-3", "filled", 0)], "the experts only");
    let b1 = r.buffer("expert-1");
    assert_eq!(b1.iter().map(|p| p.source).collect::<Vec<_>>(), [BufferSource::Prep, BufferSource::Prep]);
    assert_eq!(b1[0].text, "Ellrin Example, Daidai Example (2001). Synthetic Paper A\n主張：甲");
    assert_eq!(b1[1].text, "Ellrin Example, Daidai Example (2002). Synthetic Paper B\n主張：乙");
    assert_eq!(out.seats[0].tokens, b1.iter().map(|p| p.tokens).sum::<usize>());
    assert!(b1.iter().all(|p| p.tokens == estimate_tokens(&p.text)));
    let b2 = r.buffer("expert-2");
    assert_eq!(b2.iter().map(|p| p.text.lines().next().unwrap().to_string()).collect::<Vec<_>>(), ["Ellrin Example, Daidai Example (2002). Synthetic Paper B", "Ellrin Example, Daidai Example (2003). Synthetic Paper C"]);
    // the paper is not material: the 背後靈 is given the paper itself; and no seat but the experts has any
    for seat in ["scribe", "search", "expert-1", "expert-2", "expert-3", "user", "echo"] {
        assert!(r.buffer(seat).iter().all(|p| p.source != BufferSource::Paper), "{seat}");
    }
    for seat in ["expert-3", "user", "scribe", "search", "echo"] {
        assert!(r.buffer(seat).is_empty(), "{seat}");
    }
    // the store placed them in order
    assert!(b1.windows(2).all(|w| w[0].seq < w[1].seq));
}

#[tokio::test]
async fn material_is_not_doubled_when_the_job_runs_again() {
    let r = rig(Models::scripted(&[]), MockHttp::new(), None);
    // expert-2 already holds its literature (an earlier run, or the author's own doing)
    r.fakes.store.append_part(MEETING, "expert-2", lc_core::buffer::part(BufferSource::Prep, "已經讀過的筆記")).unwrap();
    let rk = ranked(vec![paper(1, "Synthetic Paper A", None)], &[("expert-1", vec![pick(1, Kind::Review)]), ("expert-2", vec![pick(1, Kind::Review)])]);
    let n = notes_for(1, "主張：甲");

    let first = read::buffer(&r.env(), MEETING, &rk, &n, &noop).await.unwrap();
    assert_eq!(first.seats.iter().map(|s| (s.seat.as_str(), s.state.as_str())).collect::<Vec<_>>(), [("expert-1", "filled"), ("expert-2", "kept"), ("expert-3", "filled")]);
    assert_eq!(r.buffer("expert-2").len(), 1, "left alone");
    assert_eq!(r.buffer("expert-2")[0].text, "已經讀過的筆記");
    assert!(first.warnings.iter().any(|w| w.contains("植物") && w.contains("已經有")), "{:?}", first.warnings);
    let lens: Vec<usize> = ["expert-1", "expert-2", "expert-3"].iter().map(|s| r.buffer(s).len()).collect();
    assert_eq!(lens, [1, 1, 0]);

    // a second run writes nothing: the seat that was filled is kept now
    let again = read::buffer(&r.env(), MEETING, &rk, &n, &noop).await.unwrap();
    assert_eq!(again.seats.iter().map(|s| (s.seat.as_str(), s.state.as_str())).collect::<Vec<_>>(), [("expert-1", "kept"), ("expert-2", "kept"), ("expert-3", "filled")]);
    assert!(again.seats.iter().all(|s| s.parts == 0));
    let after: Vec<usize> = ["expert-1", "expert-2", "expert-3"].iter().map(|s| r.buffer(s).len()).collect();
    assert_eq!(after, lens);
}

#[tokio::test]
async fn what_does_not_fit_the_material_is_listed() {
    // notes of 30,000 tokens each: three fit under the 120,000 a 背後靈 may be given, the other five do not
    let r = rig(Models::scripted(&[]), MockHttp::new(), None);
    let papers: Vec<Paper> = (1..=8).map(|i| paper(i, &format!("Synthetic Paper {i}"), None)).collect();
    let picks: Vec<Pick> = (1..=8).map(|i| pick(i, if i <= 4 { Kind::Review } else { Kind::Classic })).collect();
    let rk = ranked(papers, &[("expert-1", picks)]);
    let out = read::buffer(&r.env(), MEETING, &rk, &notes_for(8, &"蔭".repeat(30_000)), &noop).await.unwrap();

    let b = r.buffer("expert-1");
    let held: usize = b.iter().map(|p| p.tokens).sum();
    assert_eq!(b.len(), 3, "{held}");
    assert!(held <= lc_core::LIBRARY_TOKENS && held + b[0].tokens > lc_core::LIBRARY_TOKENS, "{held}");
    let s = out.seats.iter().find(|s| s.seat == "expert-1").unwrap();
    assert_eq!((s.parts, s.tokens), (3, held));
    assert_eq!(s.left_out.len(), 5);
    assert_eq!(s.left_out[0], Left { title: "Synthetic Paper 4".into(), reason: "放不下".into() });
    assert!(s.left_out.iter().all(|l| l.reason == "放不下"));
    assert!(out.warnings.iter().any(|w| w.contains("放不下 5 篇") && w.contains(&lc_core::LIBRARY_TOKENS.to_string()) && w.contains("微氣候")), "{:?}", out.warnings);
    // the seats that read no papers are not touched
    assert!(r.buffer("expert-2").is_empty());
}

#[tokio::test]
async fn a_paper_without_notes_is_listed_not_dropped() {
    let r = rig(Models::scripted(&[]), MockHttp::new(), None);
    let rk = ranked(vec![paper(1, "Synthetic Paper 1", None), paper(2, "Synthetic Paper 2", None)], &[("expert-1", vec![pick(1, Kind::Review), pick(2, Kind::Review)])]);
    let mut n = notes_for(2, "主張：甲");
    n.notes.remove("p1");
    let out = read::buffer(&r.env(), MEETING, &rk, &n, &noop).await.unwrap();
    assert_eq!(r.buffer("expert-1").len(), 1);
    assert_eq!(out.seats[0].left_out, vec![Left { title: "Synthetic Paper 1".into(), reason: "沒有筆記".into() }]);
    assert!(out.warnings.iter().any(|w| w.contains("1 篇沒有筆記")));
}

// ── step 6: every seat's 文案, ahead ───────────────────

const SEATS: [&str; 4] = ["expert-1", "expert-2", "expert-3", "user"];
const FILES: [&str; 5] = ["intro.tex", "method.tex", "results.tex", "discussion.tex", "conclusion.tex"];

type Seen = Mutex<Vec<Value>>;

async fn write_briefs(r: &Rig) -> Result<BriefsOut, lore_jobs::StageError> {
    briefs::briefs(&r.env(), MEETING, &noop).await
}

/// What the stage of the rig has done so far, per seat: `(written, kept, failed)`.
fn counts(out: &BriefsOut) -> Vec<(&str, usize, usize, usize)> {
    out.seats.iter().map(|s| (s.seat.as_str(), s.written, s.kept, s.failed)).collect()
}

fn have(r: &Rig, seat: &str) -> Vec<Brief> {
    r.fakes.store.briefs(MEETING, seat).unwrap()
}

fn latest(r: &Rig, seat: &str, key: &str) -> Option<Brief> {
    have(r, seat).into_iter().find(|b| b.key == key)
}

#[tokio::test]
async fn every_seat_gets_notes_for_every_section_ahead() {
    let r = rig(Models::scripted(&[]), MockHttp::new(), None);
    // expert-1 holds the notes of one paper; the others hold none
    r.fakes.store.append_part(MEETING, "expert-1", lc_core::buffer::part(BufferSource::Prep, "Ellrin Example (2001). Synthetic Paper A\n主張：甲")).unwrap();
    let seen: Seen = Mutex::new(Vec::new());
    let out = briefs::briefs(&r.env(), MEETING, &|v| seen.lock().unwrap().push(v)).await.unwrap();

    let doc = sample::paper();
    assert_eq!(counts(&out), [("expert-1", 5, 0, 0), ("expert-2", 5, 0, 0), ("expert-3", 5, 0, 0), ("user", 5, 0, 0)], "the experts and the user expert; no other seat");
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
    for seat in SEATS {
        let all = have(&r, seat);
        let mut keys: Vec<&str> = all.iter().map(|b| b.key.as_str()).collect();
        keys.sort();
        assert_eq!(keys, ["", "conclusion.tex", "discussion.tex", "intro.tex", "method.tex", "results.tex"], "{seat}: a 文案 for each section and one for the whole paper");
        for s in &doc.sections {
            let b = latest(&r, seat, &s.file).unwrap();
            assert_eq!((b.stamp.clone(), b.version, b.upto), (lc_core::text::part_stamp(s), 1, 0), "{seat} {}", s.file);
            assert!(!b.text.is_empty() && b.tokens == estimate_tokens(&b.text));
        }
        assert_eq!(latest(&r, seat, Brief::OVERALL).unwrap().stamp, lc_core::text::paper_stamp(&doc));
    }
    for seat in ["scribe", "search", "echo"] {
        assert!(have(&r, seat).is_empty(), "{seat}");
    }

    // every call: the whole paper, the seat's own material, the author has said nothing yet
    let calls = r.fakes.ghost.briefs.lock().unwrap().clone();
    assert_eq!(calls.len(), 20);
    for c in &calls {
        assert_eq!(c.paper, doc);
        assert_eq!(c.meeting.id, MEETING);
        assert!(c.exchange.is_empty() && c.log.is_empty() && c.view.is_none() && c.minutes == lc_core::Minutes::default());
        assert_eq!(c.library, r.fakes.store.buffer(MEETING, &c.seat.id).unwrap());
        assert_eq!(c.before, SeatStatus::new(&c.seat.id));
        assert_eq!(c.library.len(), usize::from(c.seat.id == "expert-1"));
        // the figure of the results is looked at; no other section has one
        let figures: Vec<&str> = c.pictures.iter().map(|(f, _)| f.as_str()).collect();
        assert_eq!(figures, if c.part == "results.tex" { vec!["figures/canopy-temperature.pdf"] } else { vec![] }, "{}", c.part);
    }
    // a seat's sections one after another in the paper's order, each call reading what the one before wrote
    let mine: Vec<&BriefIn> = calls.iter().filter(|c| c.seat.id == "expert-1").collect();
    assert_eq!(mine.iter().map(|c| c.part.as_str()).collect::<Vec<_>>(), FILES);
    assert!(mine[0].overall.is_none() && mine[1..].iter().all(|c| c.overall.is_some()) && mine.iter().all(|c| c.brief.is_none()));
    // what the 背後靈 wrote from reached the 文案
    assert!(latest(&r, "expert-1", "intro.tex").unwrap().text.contains("讀了 1 份材料"));
    assert!(latest(&r, "expert-2", "intro.tex").unwrap().text.contains("讀了 0 份材料"));

    // progress after each, from the start
    let seen = seen.lock().unwrap();
    assert_eq!(seen.first(), Some(&json!({ "briefs": 0, "of": 20 })));
    assert_eq!(seen.last(), Some(&json!({ "briefs": 20, "of": 20 })));
    assert_eq!(seen.len(), 21);
}

#[tokio::test]
async fn notes_written_before_the_seat_s_literature_arrived_are_written_again() {
    let r = rig(Models::scripted(&[]), MockHttp::new(), None);
    let doc = sample::paper();
    let stamp = |file: &str| lc_core::text::part_stamp(doc.section(file).unwrap());
    // the author opened the room while the reading was still going and looked at the method:
    // the meeting wrote expert-1's and expert-2's 文案 of it, with nothing read yet
    for seat in ["expert-1", "expert-2"] {
        let early = Brief { at: "2026-12-05T09:00:00Z".into(), ..Brief::new("method.tex", "還沒讀文獻時寫的", stamp("method.tex"), 0) };
        r.fakes.store.put_brief(MEETING, seat, early).unwrap();
    }
    // then expert-1's literature arrived
    let mut part = lc_core::buffer::part(BufferSource::Prep, "Ellrin Example (2001). Synthetic Paper A\n主張：甲");
    part.at = "2026-12-05T09:05:00Z".into();
    r.fakes.store.append_part(MEETING, "expert-1", part).unwrap();

    let out = write_briefs(&r).await.unwrap();
    // expert-1: all five, the early one included; expert-2 holds no literature, its early one stands
    assert_eq!(counts(&out)[..2], [("expert-1", 5, 0, 0), ("expert-2", 4, 1, 0)]);
    let again = latest(&r, "expert-1", "method.tex").unwrap();
    assert_eq!(again.version, 2);
    assert!(again.text.contains("讀了 1 份材料"), "{}", again.text);
    assert_eq!(latest(&r, "expert-2", "method.tex").unwrap().text, "還沒讀文獻時寫的");

    // a second run has nothing to do: what was written with the literature in hand stands
    let second = write_briefs(&r).await.unwrap();
    assert_eq!(counts(&second)[..2], [("expert-1", 0, 5, 0), ("expert-2", 0, 5, 0)]);
}

#[tokio::test]
async fn a_resumed_job_writes_only_what_is_missing() {
    let r = rig(Models::scripted(&[]), MockHttp::new(), None);
    // the first run: the 背後靈 of expert-2 is off
    r.fakes.ghost.link("expert-2", Link::Off);
    let first = write_briefs(&r).await.expect("some calls went through: the job ends and says which did not");
    assert_eq!(counts(&first), [("expert-1", 5, 0, 0), ("expert-2", 0, 0, 5), ("expert-3", 5, 0, 0), ("user", 5, 0, 0)]);
    assert!(have(&r, "expert-2").is_empty());
    assert_eq!(r.fakes.ghost.briefs.lock().unwrap().len(), 20);

    // the second run: only expert-2 is written, the others are found written
    r.fakes.ghost.link("expert-2", Link::Ok);
    let second = write_briefs(&r).await.unwrap();
    assert_eq!(counts(&second), [("expert-1", 0, 5, 0), ("expert-2", 5, 0, 0), ("expert-3", 0, 5, 0), ("user", 0, 5, 0)]);
    assert_eq!(r.fakes.ghost.briefs.lock().unwrap().len(), 25, "five calls, all for expert-2");
    assert!(r.fakes.ghost.briefs.lock().unwrap()[20..].iter().all(|c| c.seat.id == "expert-2"));
    assert_eq!(have(&r, "expert-2").len(), 6);
    assert!(have(&r, "expert-1").iter().all(|b| b.version == 1), "nothing was written twice");

    // a third run has nothing to do
    let third = write_briefs(&r).await.unwrap();
    assert_eq!(counts(&third), [("expert-1", 0, 5, 0), ("expert-2", 0, 5, 0), ("expert-3", 0, 5, 0), ("user", 0, 5, 0)]);
    assert_eq!(r.fakes.ghost.briefs.lock().unwrap().len(), 25);
}

#[tokio::test]
async fn a_section_that_changed_is_written_again() {
    let r = rig(Models::scripted(&[]), MockHttp::new(), None);
    write_briefs(&r).await.unwrap();
    let before = latest(&r, "expert-1", "method.tex").unwrap();
    // the paper changes meanwhile (an agreed rewrite, or the author's own edit)
    r.fakes.paper.edit_outside("method.tex", 1, "把量測站移到街道中央，重新量了一遍。");
    let out = write_briefs(&r).await.unwrap();
    assert_eq!(counts(&out), [("expert-1", 1, 4, 0), ("expert-2", 1, 4, 0), ("expert-3", 1, 4, 0), ("user", 1, 4, 0)]);

    let doc = r.fakes.paper.doc.lock().unwrap().clone();
    let after = latest(&r, "expert-1", "method.tex").unwrap();
    assert_eq!((after.version, after.stamp.clone()), (2, lc_core::text::part_stamp(doc.section("method.tex").unwrap())));
    assert_ne!(after.stamp, before.stamp);
    assert_eq!(latest(&r, "expert-1", "intro.tex").unwrap().version, 1, "the other sections are not written again");
    // the call read the old 文案 of that section, and the new text of the paper
    let calls = r.fakes.ghost.briefs.lock().unwrap().clone();
    let c = calls[20..].iter().find(|c| c.seat.id == "expert-1").unwrap();
    assert_eq!(c.part, "method.tex");
    assert_eq!(c.brief.as_ref().map(|b| b.version), Some(1));
    assert_eq!(c.paper, doc);
}

#[tokio::test]
async fn questions_of_the_ghost_become_open_queries() {
    let r = rig(Models::scripted(&[]), MockHttp::new(), None);
    // one question for each of the first calls of expert-1: the second is the first again, spaced differently
    r.fakes.ghost.ask("expert-1", "What is the sap flow of a plane tree?");
    r.fakes.ghost.ask("expert-1", "  What is the   sap flow of a plane tree? ");
    r.fakes.ghost.ask("expert-1", "How is canopy cover measured?");
    r.fakes.ghost.ask("user", "Which words does the author use for shade?");
    let out = write_briefs(&r).await.unwrap();
    assert_eq!(out.seats.iter().map(|s| s.written).sum::<usize>(), 20);

    let all = r.fakes.store.queries(MEETING).unwrap();
    let of = |seat: &str| all.iter().filter(|q| q.seat == seat).collect::<Vec<_>>();
    assert_eq!(of("expert-1").iter().map(|q| q.question.as_str()).collect::<Vec<_>>(), ["What is the sap flow of a plane tree?", "How is canopy cover measured?"]);
    assert_eq!(of("user").len(), 1);
    assert_eq!(all.len(), 3);
    assert!(all.iter().all(|q| q.state == QueryState::Open && q.answer.is_empty() && q.sources.is_empty() && !q.id.is_empty() && !q.at.is_empty()));
    let ids: std::collections::BTreeSet<&str> = all.iter().map(|q| q.id.as_str()).collect();
    assert_eq!(ids.len(), 3);
    // each later call of the seat knows the questions already asked, so none is asked twice
    let calls = r.fakes.ghost.briefs.lock().unwrap().clone();
    let mine: Vec<&BriefIn> = calls.iter().filter(|c| c.seat.id == "expert-1").collect();
    assert_eq!(mine.iter().map(|c| c.queries.len()).collect::<Vec<_>>(), [0, 1, 1, 2, 2]);
    assert!(calls.iter().filter(|c| c.seat.id == "expert-2").all(|c| c.queries.is_empty()), "a seat's questions are its own");

    // a question that failed before may be asked again
    let q = of("expert-1")[0].clone();
    r.fakes.store.put_query(MEETING, &lc_core::Query { state: QueryState::Failed, ..q }).unwrap();
    r.fakes.paper.edit_outside("intro.tex", 0, "改過的第一段。");
    r.fakes.ghost.ask("expert-1", "What is the sap flow of a plane tree?");
    write_briefs(&r).await.unwrap();
    assert_eq!(r.fakes.store.queries(MEETING).unwrap().iter().filter(|q| q.seat == "expert-1").count(), 3);
}

#[tokio::test]
async fn a_ghost_that_is_off_is_said_and_the_rest_goes_on() {
    let r = rig(Models::scripted(&[]), MockHttp::new(), None);
    r.fakes.ghost.link("expert-2", Link::Off);
    let out = write_briefs(&r).await.expect("the other seats were written: no error");

    assert_eq!(counts(&out), [("expert-1", 5, 0, 0), ("expert-2", 0, 0, 5), ("expert-3", 5, 0, 0), ("user", 5, 0, 0)]);
    assert!(have(&r, "expert-2").is_empty() && have(&r, "expert-1").len() == 6);
    // each section that was not written is named, with the seat and why
    let about: Vec<&String> = out.warnings.iter().filter(|w| w.contains("植物")).collect();
    assert_eq!(about.len(), 5, "{:?}", out.warnings);
    for (w, title) in about.iter().zip(["緒論", "方法", "結果", "討論", "結論"]) {
        assert!(w.contains(&format!("「{title}」")) && w.contains("假的背後靈現在連不上"), "{w}");
    }
    assert_eq!(out.warnings.len(), 5);
}

#[tokio::test]
async fn the_stage_fails_when_every_call_failed() {
    let r = rig(Models::scripted(&[]), MockHttp::new(), None);
    for seat in SEATS {
        r.fakes.ghost.link(seat, Link::Slow);
    }
    let e = write_briefs(&r).await.unwrap_err();
    assert!(e.message.contains("假的背後靈現在連不上") && e.message.contains("設定 → 模型") && e.message.contains("繼續"), "{}", e.message);
    assert!(SEATS.iter().all(|s| have(&r, s).is_empty()));
    // nothing to write (everything is there) is not a failure
    for seat in SEATS {
        r.fakes.ghost.link(seat, Link::Ok);
    }
    write_briefs(&r).await.unwrap();
    for seat in SEATS {
        r.fakes.ghost.link(seat, Link::Off);
    }
    assert!(write_briefs(&r).await.is_ok(), "no call was needed");
}

/// A 背後靈 that answers every call as `f` says.
struct Scripted(Box<dyn Fn(&BriefIn) -> BriefOut + Send + Sync>);

#[async_trait]
impl Ghost for Scripted {
    async fn brief(&self, input: BriefIn) -> BriefOut {
        (self.0)(&input)
    }
}

fn out_of(input: &BriefIn, brief: Option<&str>, why: Option<&str>, notes: &[&str]) -> BriefOut {
    BriefOut { status: SeatStatus::new(&input.seat.id), brief: brief.map(String::from), overall: None, queries: vec![], why: why.map(String::from), notes: notes.iter().map(|s| s.to_string()).collect() }
}

#[tokio::test]
async fn what_the_ghost_left_out_goes_to_the_warnings() {
    let mut r = rig(Models::scripted(&[]), MockHttp::new(), None);
    r.prep.deps.ghost = Arc::new(Scripted(Box::new(|i| match (i.seat.id.as_str(), i.part.as_str()) {
        ("expert-1", "results.tex") => out_of(i, Some("結果的資料"), None, &["圖 figures/canopy-temperature.pdf 是 PDF，模型看不了"]),
        ("expert-2", "method.tex") => out_of(i, None, Some("逾時"), &[]),
        ("expert-3", "intro.tex") => out_of(i, None, None, &[]),
        ("user", "intro.tex") => out_of(i, Some("  \n "), None, &[]),
        _ => out_of(i, Some("資料"), None, &[]),
    })));
    let out = write_briefs(&r).await.unwrap();

    assert_eq!(counts(&out), [("expert-1", 5, 0, 0), ("expert-2", 4, 0, 1), ("expert-3", 4, 0, 1), ("user", 4, 0, 1)]);
    let has = |w: &str| out.warnings.iter().any(|x| x == w);
    assert!(has("「微氣候」的背後靈寫「結果」時：圖 figures/canopy-temperature.pdf 是 PDF，模型看不了"), "{:?}", out.warnings);
    assert!(has("「植物」的背後靈沒有寫成「方法」的資料：逾時"), "{:?}", out.warnings);
    assert!(has("「設計」的背後靈沒有寫成「緒論」的資料：沒有回答"), "{:?}", out.warnings);
    assert!(has("「使用者」的背後靈沒有寫成「緒論」的資料：沒有回答"), "{:?}", out.warnings);
    assert_eq!(out.warnings.len(), 4);
    // the failed section has no 文案, the written ones have
    assert!(latest(&r, "expert-2", "method.tex").is_none() && latest(&r, "expert-2", "results.tex").is_some());
    assert_eq!(latest(&r, "expert-1", "results.tex").unwrap().text, "結果的資料");
}

#[tokio::test]
async fn a_figure_that_cannot_be_had_is_left_out_and_named() {
    let r = rig(Models::scripted(&[]), MockHttp::new(), None);
    r.fakes.paper.doc.lock().unwrap().sections[0].paragraphs.push("\\begin{figure}\n\\includegraphics{pics/missing.png}\n\\caption{缺的圖}\n\\end{figure}".into());
    let out = write_briefs(&r).await.unwrap();
    // said once, not once for each seat
    let said: Vec<&String> = out.warnings.iter().filter(|w| w.contains("pics/missing.png")).collect();
    assert_eq!(said.len(), 1, "{:?}", out.warnings);
    assert!(said[0].contains("緒論") && said[0].contains("讀不到"), "{}", said[0]);
    assert_eq!(out.warnings.len(), 1);
    // the section is written all the same, without that picture
    let calls = r.fakes.ghost.briefs.lock().unwrap().clone();
    assert!(calls.iter().filter(|c| c.part == "intro.tex").all(|c| c.pictures.is_empty()));
    assert!(calls.iter().filter(|c| c.part == "results.tex").all(|c| c.pictures.len() == 1));
    assert_eq!(counts(&out)[0], ("expert-1", 5, 0, 0));
}

#[tokio::test]
async fn a_section_without_blocks_is_skipped_and_a_paper_without_any_is_no_call() {
    let r = rig(Models::scripted(&[]), MockHttp::new(), None);
    r.fakes.paper.doc.lock().unwrap().sections.insert(1, PaperSection { file: "empty.tex".into(), title: "空的".into(), paragraphs: vec![] });
    let out = write_briefs(&r).await.unwrap();
    assert_eq!(counts(&out)[0], ("expert-1", 5, 0, 0));
    assert!(r.fakes.ghost.briefs.lock().unwrap().iter().all(|c| c.part != "empty.tex"));
    assert!(latest(&r, "expert-1", "empty.tex").is_none());

    let r = rig(Models::scripted(&[]), MockHttp::new(), None);
    r.fakes.paper.doc.lock().unwrap().sections.clear();
    let out = write_briefs(&r).await.unwrap();
    assert_eq!(counts(&out), [("expert-1", 0, 0, 0), ("expert-2", 0, 0, 0), ("expert-3", 0, 0, 0), ("user", 0, 0, 0)]);
    assert!(r.fakes.ghost.briefs.lock().unwrap().is_empty());
}

/// A 背後靈 that counts how many calls are in flight, in all and for each seat.
#[derive(Default)]
struct Gauge {
    now: AtomicUsize,
    peak: AtomicUsize,
    by_seat: Mutex<BTreeMap<String, (usize, usize)>>,
    order: Mutex<Vec<(String, String)>>,
}

#[async_trait]
impl Ghost for Gauge {
    async fn brief(&self, input: BriefIn) -> BriefOut {
        self.order.lock().unwrap().push((input.seat.id.clone(), input.part.clone()));
        let now = self.now.fetch_add(1, Ordering::SeqCst) + 1;
        self.peak.fetch_max(now, Ordering::SeqCst);
        {
            let mut m = self.by_seat.lock().unwrap();
            let e = m.entry(input.seat.id.clone()).or_default();
            e.0 += 1;
            e.1 = e.1.max(e.0);
        }
        for _ in 0..4 {
            tokio::task::yield_now().await;
        }
        self.by_seat.lock().unwrap().entry(input.seat.id.clone()).or_default().0 -= 1;
        self.now.fetch_sub(1, Ordering::SeqCst);
        out_of(&input, Some("資料"), None, &[])
    }
}

#[tokio::test]
async fn seats_write_at_the_same_time_and_a_seat_s_sections_one_after_another() {
    let mut r = rig(Models::scripted(&[]), MockHttp::new(), None);
    let gauge = Arc::new(Gauge::default());
    r.prep.deps.ghost = gauge.clone();
    let out = write_briefs(&r).await.unwrap();
    assert_eq!(out.seats.iter().map(|s| s.written).sum::<usize>(), 20);
    assert_eq!(gauge.peak.load(Ordering::SeqCst), 4, "the four seats at the same time");
    assert!(gauge.by_seat.lock().unwrap().values().all(|(_, peak)| *peak == 1), "a seat never has two sections in flight");
    for seat in SEATS {
        let parts: Vec<String> = gauge.order.lock().unwrap().iter().filter(|(s, _)| s == seat).map(|(_, p)| p.clone()).collect();
        assert_eq!(parts, FILES, "{seat}");
    }
}

// ── step 7: the whole job ──────────────────────────────

/// Seat 1 finds three papers (open access, closed, open access); the other seats find none.
fn job_fixture() -> (Vec<String>, MockHttp) {
    let qr = |q: &str| queries_reply(&[(q, "review"), ("jobclassic", "classic"), ("jobother", "classic")]);
    let replies = vec![qr("jobreview"), queries_reply(&[("jobnothing", "review")]), queries_reply(&[("jobnothing", "review")])];
    let works = vec![
        work(1, "Synthetic Paper Alpha", Some(&tree_abstract(1)), Some("https://example.org/papers/alpha.pdf"), 30),
        work(2, "Synthetic Paper Beta", Some(&tree_abstract(2)), None, 20),
        work(3, "Synthetic Paper Gamma", Some(&tree_abstract(3)), Some("https://example.org/papers/gamma.pdf"), 10),
    ];
    let http = MockHttp::new().on("search=jobreview", results(works)).on("search=jobclassic", results(vec![])).on("search=jobother", results(vec![])).on("search=jobnothing", results(vec![]));
    (replies, http)
}

fn download_routes(http: MockHttp) -> MockHttp {
    http.on("example.org/papers/alpha.pdf", pdf("alpha")).on("example.org/papers/gamma.pdf", pdf("gamma")).on("api/papers/import", import_ok())
}

fn rank_reply() -> String {
    json!({ "reviews": [{ "id": 0, "reason": "最相關" }], "classics": [{ "id": 1 }, { "id": 2 }] }).to_string()
}

fn lines_of(v: &Value) -> Vec<&str> {
    v["result"]["lines"].as_array().unwrap().iter().map(|l| l.as_str().unwrap()).collect()
}

#[tokio::test]
async fn a_job_resumes_where_it_stopped() {
    let fakes = Fakes::new();
    fakes.store.create(&sample::meeting()).unwrap();
    let root = tempfile::tempdir().unwrap();
    let downloads = root.path().join("prep");

    // first run: the ranking model is not there, so the job stops at stage three
    let (qreplies, search_http) = job_fixture();
    let models1 = Arc::new(scripted(vec![(task::PREP_QUERIES, qreplies)]));
    let http1 = Arc::new(download_routes(search_http));
    let p1 = prep_over(&fakes, models1.clone(), http1.clone(), Some(READER), downloads.clone());
    let jobs = Jobs::open(root.path().join("jobs"), Arc::new(p1));
    let job = jobs.create(json!({ "meeting": MEETING }), true, "會前閱讀").unwrap();
    job.settled().await;
    assert_eq!(job.status(), status::FAILED);
    let v = jobs.view(&job);
    assert_eq!(v["resumable"], true);
    assert!(v["error"].as_str().unwrap().contains("設定 → 模型"), "{}", v["error"]);
    let states: Vec<&str> = v["stages"].as_array().unwrap().iter().map(|s| s["state"].as_str().unwrap()).collect();
    assert_eq!(states, ["done", "done", "failed", "pending", "pending", "pending", "pending", "pending"]);
    assert_eq!(v["counts"], json!({ "found": 3, "downloaded": 0, "missing": 0, "given": 0, "briefs": 0 }), "a job that stopped still shows what it knows");
    assert_eq!(v["stages"][1]["counts"]["found"], 3);
    assert!(job.checkpoint("queries").is_some() && job.checkpoint("find").is_some() && job.checkpoint("rank").is_none());
    assert_eq!(models1.sent().iter().filter(|(t, _)| t == task::PREP_QUERIES).count(), 3);
    assert!(r_buffers_empty(&fakes));

    // resumed (a new process: the same folder, the models back, a network that only knows the
    // downloads): queries and find are not run again
    let models2 = Arc::new(scripted(vec![(task::PREP_RANK, vec![rank_reply()]), (task::PREP_NOTES, vec![notes_reply(1)])]));
    let http2 = Arc::new(download_routes(MockHttp::new()));
    let p2 = prep_over(&fakes, models2.clone(), http2.clone(), Some(READER), downloads);
    let jobs2 = Jobs::open(root.path().join("jobs"), Arc::new(p2));
    let job2 = jobs2.get(&job.id).expect("the job is on disk");
    assert_eq!(jobs2.view(&job2)["state"], "failed");
    assert!(jobs2.start(&job2));
    job2.settled().await;
    assert_eq!(job2.status(), status::DONE, "{:?}", job2.meta().error);
    assert!(models2.sent().iter().all(|(t, _)| t != task::PREP_QUERIES), "queries came from their checkpoint");
    assert!(http2.urls().iter().all(|u| !u.contains("openalex")), "nothing was searched again: {:?}", http2.urls());
    assert_eq!(models2.sent().iter().filter(|(t, _)| t == task::PREP_RANK).count(), 1);
    assert_eq!(models2.sent().iter().filter(|(t, _)| t == task::PREP_NOTES).count(), 3);

    let v = jobs2.view(&job2);
    assert_eq!(v["state"], "done");
    assert_eq!(v["counts"], json!({ "found": 3, "downloaded": 2, "missing": 1, "given": 0, "briefs": 20 }));
    assert_eq!(v["result"]["missing"], json!([{ "title": "Synthetic Paper Beta", "reason": "不是開放取用，沒有下載" }]));
    assert_eq!(v["result"]["waiting"], json!([]));
    assert_eq!(v["result"]["offline"], false);
    assert_eq!(v["result"]["full_text"], false, "the fake reader of this test reads no PDF");
    let lines = lines_of(&v);
    assert!(lines.iter().any(|l| l.contains("1 篇沒有下載")) && lines.iter().any(|l| l.contains("摘要")), "{lines:?}");
    assert!(lines.contains(&"0 篇依全文寫了筆記，3 篇只有摘要。"), "{lines:?}");
    assert!(lines.iter().any(|l| l.contains("Synthetic Paper Alpha") && l.contains("讀不到全文")), "{lines:?}");
    assert!(!lines.iter().any(|l| l.contains("只讀了論文本身")));
    // L-Reader got the two files
    assert_eq!(http2.urls().iter().filter(|u| u.ends_with("/api/papers/import")).count(), 2);
    // the first expert is handed its three papers (abstract only for the closed one), and no paper part
    let b = fakes.store.buffer(MEETING, "expert-1").unwrap();
    assert_eq!(b.iter().map(|p| p.source).collect::<Vec<_>>(), [BufferSource::Prep, BufferSource::Prep, BufferSource::Prep]);
    assert!(b[0].text.contains("Synthetic Paper Alpha") && b[2].text.contains("Synthetic Paper Gamma"));
    assert!(fakes.store.buffer(MEETING, "expert-2").unwrap().is_empty());
    // every seat has its 文案 for every section, and the 背後靈 of the first expert read its three papers
    for seat in SEATS {
        assert_eq!(fakes.store.briefs(MEETING, seat).unwrap().len(), 6, "{seat}");
    }
    assert!(fakes.store.briefs(MEETING, "expert-1").unwrap().iter().any(|b| b.text.contains("讀了 3 份材料")));
}

fn r_buffers_empty(f: &Fakes) -> bool {
    SEATS.iter().all(|s| f.store.buffer(MEETING, s).unwrap().is_empty() && f.store.briefs(MEETING, s).unwrap().is_empty())
}

#[tokio::test]
async fn the_job_s_lines_say_how_many_papers_were_read_in_full() {
    let fakes = Fakes::new();
    fakes.store.create(&sample::meeting()).unwrap();
    let root = tempfile::tempdir().unwrap();
    let (qreplies, search_http) = job_fixture();
    let models = Arc::new(scripted(vec![(task::PREP_QUERIES, qreplies), (task::PREP_RANK, vec![rank_reply()]), (task::PREP_NOTES, vec![full_reply()])]));
    let mut p = prep_over(&fakes, models.clone(), Arc::new(download_routes(search_http)), Some(READER), root.path().join("prep"));
    p.deps.fulltext = Arc::new(read_file_text);
    let jobs = Jobs::open(root.path().join("jobs"), Arc::new(p));
    let job = jobs.create(json!({ "meeting": MEETING }), true, "會前閱讀").unwrap();
    job.settled().await;

    assert_eq!(job.status(), status::DONE, "{:?}", job.meta().error);
    let v = jobs.view(&job);
    let states: Vec<&str> = v["stages"].as_array().unwrap().iter().map(|s| s["state"].as_str().unwrap()).collect();
    assert_eq!(states, ["done"; 8]);
    assert_eq!(v["stages"][7]["counts"], json!({ "briefs": 20, "of": 20 }));
    assert_eq!(v["counts"]["briefs"], 20);
    assert_eq!(v["result"]["full_text"], true);
    let lines = lines_of(&v);
    assert_eq!(lines.iter().filter(|l| l.contains("篇依全文寫了筆記")).count(), 1, "{lines:?}");
    assert!(lines.contains(&"2 篇依全文寫了筆記，1 篇只有摘要。"), "{lines:?}");
    assert!(lines.contains(&"「Synthetic Paper Beta」讀不到全文（不是開放取用，沒有下載），筆記只依摘要。"), "{lines:?}");
    assert!(!lines.iter().any(|l| l.contains("PDF 的全文現在還讀不了")));
    // the two downloaded papers were written from what the reader gave: the PDF's own text
    let notes: Vec<(String, crate::llm::Ask)> = models.sent().into_iter().filter(|(t, _)| t == task::PREP_NOTES).collect();
    assert_eq!(notes.len(), 3);
    assert_eq!(notes.iter().filter(|(_, a)| a.user.contains("synthetic alpha") || a.user.contains("synthetic gamma")).count(), 2);
    assert_eq!(notes.iter().filter(|(_, a)| a.user.contains("Abstract:")).count(), 1);
}

#[tokio::test]
async fn without_a_network_the_paper_alone_is_read_and_the_job_says_so() {
    let (qreplies, _) = job_fixture();
    // no route: no network; only the search strings can be written
    let models = Arc::new(scripted(vec![(task::PREP_QUERIES, qreplies)]));
    let http = Arc::new(MockHttp::new());
    let fakes = Fakes::new();
    fakes.store.create(&sample::meeting()).unwrap();
    let root = tempfile::tempdir().unwrap();
    let p = prep_over(&fakes, models.clone(), http.clone(), None, root.path().join("prep"));
    let jobs = Jobs::open(root.path().join("jobs"), Arc::new(p));
    let job = jobs.create(json!({ "meeting": MEETING }), true, "會前閱讀").unwrap();
    job.settled().await;

    assert_eq!(job.status(), status::DONE, "{:?}", job.meta().error);
    let v = jobs.view(&job);
    assert_eq!(v["counts"], json!({ "found": 0, "downloaded": 0, "missing": 0, "given": 0, "briefs": 20 }));
    assert_eq!(v["result"]["offline"], true);
    let lines = lines_of(&v);
    assert_eq!(lines.iter().filter(|l| l.contains("只讀了論文本身")).count(), 1, "{lines:?}");
    assert!(lines.contains(&"沒有網路：背後靈只讀了論文本身。"));
    assert!(!lines.iter().any(|l| l.contains("篇依全文寫了筆記")), "no notes: no line about them");
    // three calls, all of them for the search strings: nothing to rank, nothing to take notes of
    assert!(models.sent().iter().all(|(t, _)| t == task::PREP_QUERIES) && models.sent().len() == 3);
    // no seat holds material (the paper is not material), and every one of them has its 文案
    for seat in SEATS {
        assert!(fakes.store.buffer(MEETING, seat).unwrap().is_empty(), "{seat}");
        assert_eq!(fakes.store.briefs(MEETING, seat).unwrap().len(), 6, "{seat}");
    }
    assert!(!root.path().join("prep").exists() || std::fs::read_dir(root.path().join("prep")).unwrap().next().is_none());
}

/// A 背後靈 that is still writing about one section when the meeting, already open, writes its own
/// 文案 of that section and of the whole paper (a seat just spoke).
struct OvertakenGhost {
    inner: Arc<lc_core::fake::QuietGhost>,
    store: Arc<lc_core::fake::MemStore>,
}

#[async_trait]
impl Ghost for OvertakenGhost {
    async fn brief(&self, input: BriefIn) -> BriefOut {
        if input.seat.id == "expert-1" && input.part == "results.tex" {
            let doc = sample::paper();
            let sec = doc.sections.iter().find(|s| s.file == "results.tex").unwrap();
            self.store.put_brief(MEETING, "expert-1", Brief::new("results.tex", "會議裡問答之後寫的", lc_core::text::part_stamp(sec), 1012)).unwrap();
            self.store.put_brief(MEETING, "expert-1", Brief::new(Brief::OVERALL, "會議裡寫的全篇", lc_core::text::paper_stamp(&doc), 1012)).unwrap();
        }
        self.inner.brief(input).await
    }
}

#[tokio::test]
async fn what_the_meeting_wrote_meanwhile_is_not_covered_by_the_reading() {
    let mut r = rig(Models::scripted(&[]), MockHttp::new(), None);
    r.prep.deps.ghost = Arc::new(OvertakenGhost { inner: r.fakes.ghost.clone(), store: r.fakes.store.clone() });
    write_briefs(&r).await.unwrap();
    // the section the meeting wrote about keeps the meeting's 文案, and so does the whole paper
    let results = latest(&r, "expert-1", "results.tex").unwrap();
    assert_eq!((results.text.as_str(), results.upto), ("會議裡問答之後寫的", 1012));
    let overall = latest(&r, "expert-1", Brief::OVERALL).unwrap();
    assert_eq!(overall.text, "會議裡寫的全篇", "a later section's call started from it and wrote no other");
    // every other section of that seat, and every other seat, has the reading's
    for file in FILES.iter().filter(|f| **f != "results.tex") {
        assert_eq!(latest(&r, "expert-1", file).unwrap().upto, 0, "{file}");
    }
    assert_eq!(latest(&r, "expert-2", "results.tex").unwrap().upto, 0);
}

// ── the author's files, and a meeting without a document ──

/// The system prompts of a meeting about a paper, as they were before the author's files and
/// the meetings without a document: written out here, so that a change to them shows.
const PAPER_QUERIES_SYSTEM: &str = "You help a domain expert prepare for a meeting about a paper. \
You write search strings for scholarly databases (OpenAlex, arXiv, Semantic Scholar) that find what the expert's field has published on the paper's topic. \
Reply with JSON only: {\"queries\": [{\"q\": \"...\", \"aim\": \"review\"}]} with 3 to 5 entries. \
Each q is a short English keyword string of 3 to 8 words (translate the field and the topic into English when they are not), no boolean operators, no quotes. \
aim is \"review\" for a string that should find review or survey papers (use words such as review, survey, overview), or \"classic\" for a string that should find the foundational, much cited papers of the field (theory, methods). \
Use both aims, and make the strings different from each other.";

const PAPER_RANK_SYSTEM: &str = "You choose what a domain expert reads before a meeting about a paper. \
Choose only from the numbered candidates; never add, rename or invent a paper. \
Pick review or survey papers of the expert's field (\"reviews\", at most 10) and the foundational, much cited papers of the field (\"classics\", at most 10), best first; \
a candidate is in one list only, and in all at most 15. Prefer papers that bear on the paper under discussion. \
Reply with JSON only: {\"reviews\": [{\"id\": 0, \"reason\": \"...\"}], \"classics\": [{\"id\": 1, \"reason\": \"...\"}]}. \
reason is one short sentence in Traditional Chinese (繁體中文) on why the expert should read it.";

#[tokio::test]
async fn a_paper_meeting_reads_as_before() {
    let (qreplies, search_http) = job_fixture();
    let mut r = rig(scripted(vec![(task::PREP_QUERIES, qreplies), (task::PREP_RANK, vec![rank_reply()]), (task::PREP_NOTES, vec![full_reply()])]), search_http, None);
    read_files(&mut r);
    let q = search::queries(&r.env(), MEETING, &noop).await.unwrap();
    let f = search::find(&r.env(), &q, &noop).await.unwrap();
    let rk = search::rank(&r.env(), MEETING, &f, &noop).await.unwrap();
    // the first paper is read in full, the others from their abstracts
    let d = downloaded(&r, &[("p1", "Methods\n\nThe plane trees were watered every Friday.")]);
    read::notes(&r.env(), MEETING, &rk, &d, &noop).await.unwrap();

    let doc = sample::paper();
    let sent = r.models.sent();
    let of = |t: &str| sent.iter().filter(|(task, _)| task == t).map(|(_, a)| a.clone()).collect::<Vec<_>>();

    // search strings: the paper's title, the purpose, the section titles, its first paragraphs, the field
    let asks = of(task::PREP_QUERIES);
    assert_eq!(asks.len(), 3);
    let first = &doc.sections[0].paragraphs[..3];
    assert!(first.iter().map(|p| p.chars().count()).sum::<usize>() < 1_500, "the sample's first paragraphs fit whole");
    for (ask, field) in asks.iter().zip(["都市微氣候", "植物生理", "都市設計"]) {
        assert_eq!(ask.system, PAPER_QUERIES_SYSTEM);
        let want = format!("Paper under discussion: 行道樹對街道氣溫的影響\nPurpose of the meeting: 投稿前把論點與用詞再檢查一次\nSections: 緒論 / 方法 / 結果 / 討論 / 結論\nFirst paragraphs:\n{}\n{}\n{}\n\nThe expert's field: {field}\n", first[0], first[1], first[2]);
        assert_eq!(ask.user, want);
    }

    // the ranking
    let rank = of(task::PREP_RANK).remove(0);
    assert_eq!(rank.system, PAPER_RANK_SYSTEM);
    let line = |i: usize, title: &str, year: u32, cites: u32, abs: u32| format!("[{i}] {title} (Ellrin Example, Daidai Example; {year}; Journal of Demo Studies; cited {cites}; found by a review search)\n    This synthetic study {abs} measures canopy cover and air temperature along street segments.\n");
    let want = format!("The expert's field: 都市微氣候\nPaper under discussion: 行道樹對街道氣溫的影響\n\nCandidates:\n{}{}{}", line(0, "Synthetic Paper Alpha", 2001, 30, 1), line(1, "Synthetic Paper Beta", 2002, 20, 2), line(2, "Synthetic Paper Gamma", 2003, 10, 3));
    assert_eq!(rank.user, want);

    // the notes: from the full text (the first), from abstracts (the others)
    let notes = of(task::PREP_NOTES);
    assert_eq!(notes.len(), 3);
    let head = |title: &str, year: u32| format!("Paper under discussion in the meeting: 行道樹對街道氣溫的影響\n\nTitle: {title}\nAuthors: Ellrin Example, Daidai Example\nYear: {year}\nVenue: Journal of Demo Studies\n\n");
    let full = notes.iter().find(|a| a.user.contains("Full text:")).unwrap();
    assert_eq!(full.user, format!("{}Full text:\nMethods\n\nThe plane trees were watered every Friday.\n", head("Synthetic Paper Alpha", 2001)));
    assert!(full.system.starts_with("You write notes of a paper for the cloud-side assistant of a domain expert who will discuss it in a meeting. "));
    let abs = notes.iter().find(|a| a.user.contains("Synthetic Paper Beta")).unwrap();
    assert_eq!(abs.user, format!("{}Abstract:\n{}\n", head("Synthetic Paper Beta", 2002), tree_abstract(2)));
    assert!(abs.system.starts_with("You write notes for a domain expert who will speak about a paper in a meeting. "));
}

// ── step 1 to 4: the author's files ────────────────────

const TALK: &str = "m0talk";

/// A file the author gave; `chars` 0 is one without text.
fn given_file(n: usize, title: &str, chars: usize) -> Content {
    Content {
        id: format!("c{:010x}", n * 0x1111),
        path: format!("street-trees/{title}"),
        title: title.into(),
        kind: "pdf".into(),
        pages: 3,
        chars,
        note: if chars == 0 { "沒有文字（可能是掃描檔）".into() } else { String::new() },
    }
}

fn paper_meeting_with(contents: Vec<Content>) -> Meeting {
    Meeting { contents, ..sample::meeting() }
}

/// The text of a file: one sentence that only this file has.
fn text_of(c: &Content) -> String {
    format!("Only {} says the plane trees were watered every Friday.", c.title)
}

/// From now on every file of the rig reads as its own sentence.
fn read_contents(r: &mut Rig) {
    r.prep.deps.content_text = Arc::new(|c| Ok(text_of(c)));
}

/// What the model answers for any notes task: every list of every kind of notes.
fn union_reply() -> String {
    json!({
        "what": ["一份行道樹量測報告"], "points": ["樹蔭讓街道降溫"], "claims": ["樹蔭讓街道降溫"], "results": ["午後氣溫降低 3.2 度"],
        "numbers": ["共量測三條街"], "methods": ["以感測器逐時量測"], "limits": [], "definitions": [], "figures": []
    })
    .to_string()
}

fn given_asks(r: &Rig, title: &str) -> Vec<crate::llm::Ask> {
    r.models.sent().into_iter().filter(|(t, a)| t == task::PREP_NOTES && a.user.contains(title)).map(|(_, a)| a).collect()
}

#[tokio::test]
async fn the_author_s_files_are_read_whole_and_reach_every_expert() {
    let files = vec![given_file(1, "Street tree survey 2019.pdf", 61_200), given_file(2, "volunteer-notes.md", 4_200)];
    let mut r = rig_for(paper_meeting_with(files.clone()), scripted(vec![(task::PREP_NOTES, vec![union_reply()])]), MockHttp::new(), None);
    read_contents(&mut r);
    // the downloads' reader must never be asked for a file of the author's
    let asked = Arc::new(AtomicUsize::new(0));
    let counter = asked.clone();
    r.prep.deps.fulltext = Arc::new(move |_| {
        counter.fetch_add(1, Ordering::SeqCst);
        Err("讀不懂這個 PDF".into())
    });
    // one paper of the literature, picked by the first expert only
    let rk = ranked(vec![paper(1, "Synthetic Paper A", None)], &[("expert-1", vec![pick(1, Kind::Review)])]);
    let n = read::notes(&r.env(), MEETING, &rk, &DownloadOut::default(), &noop).await.unwrap();

    assert_eq!(n.given, [files[0].id.clone(), files[1].id.clone()], "the meeting's order");
    assert!(n.from_full.is_empty() && !n.full_text, "the files are not literature read in full");
    assert_eq!(n.notes.keys().cloned().collect::<Vec<_>>(), [files[0].id.clone(), files[1].id.clone(), "p1".to_string()]);
    assert!(n.warnings.iter().all(|w| w.contains("Synthetic Paper A")), "only the paper's own line: {:?}", n.warnings);
    assert_eq!(asked.load(Ordering::SeqCst), 0, "not through the downloads");
    assert_eq!(r.asked(task::PREP_NOTES), 3);

    // each file: its whole text, by its title, from the task's own model, as a file and not a paper
    let first = given_asks(&r, "Street tree survey 2019.pdf");
    assert_eq!(first.len(), 1);
    let a = &first[0];
    assert_eq!(a.user, format!("Paper under discussion in the meeting: 行道樹對街道氣溫的影響\n\nFile the author gave: Street tree survey 2019.pdf\n\nFull text:\n{}\n", text_of(&files[0])));
    assert!(a.system.starts_with("You write notes of a file the author gave for a meeting") && a.system.contains("may be a paper") && a.system.contains("what this file is"), "{}", a.system);
    let mut fields: Vec<&String> = a.schema.as_ref().unwrap()["properties"].as_object().unwrap().keys().collect();
    fields.sort();
    assert!(a.cloud.is_none() && fields == ["methods", "numbers", "points", "what"], "{fields:?}");
    assert!(!a.user.contains(&text_of(&files[1])), "a request carries one file");
    let note = &n.notes[&files[0].id];
    for want in ["是什麼：一份行道樹量測報告", "重點：樹蔭讓街道降溫", "數字：共量測三條街", "方法：以感測器逐時量測"] {
        assert!(note.contains(want), "{want} in {note}");
    }
    assert!(!note.contains("限制") && !note.contains("結果"), "{note}");

    // every expert reads them, after the literature (the newest parts); the others read nothing here
    let out = read::buffer(&r.env(), MEETING, &rk, &n, &noop).await.unwrap();
    assert!(out.warnings.is_empty(), "{:?}", out.warnings);
    assert_eq!(out.seats.iter().map(|s| (s.seat.as_str(), s.parts, s.given)).collect::<Vec<_>>(), [("expert-1", 3, 2), ("expert-2", 2, 2), ("expert-3", 2, 2)]);
    for seat in ["expert-1", "expert-2", "expert-3"] {
        let b = r.buffer(seat);
        assert!(b.iter().all(|p| p.source == BufferSource::Prep && p.tokens == estimate_tokens(&p.text)), "{seat}");
        let at = b.len() - 2;
        assert_eq!(b[at].text, format!("作者給的檔案：{}\n{}", files[0].title, n.notes[&files[0].id]), "{seat}: the title, then the notes");
        assert_eq!(b[at + 1].text, format!("作者給的檔案：{}\n{}", files[1].title, n.notes[&files[1].id]), "{seat}");
        assert_eq!(b.len(), if seat == "expert-1" { 3 } else { 2 });
    }
    assert!(r.buffer("expert-1")[0].text.starts_with("Ellrin Example, Daidai Example (2001). Synthetic Paper A\n"), "the literature before the files");
    for seat in ["user", "scribe", "search", "echo"] {
        assert!(r.buffer(seat).is_empty(), "{seat}");
    }
}

#[tokio::test]
async fn a_long_file_is_cut_at_a_page_and_said() {
    let long = given_file(1, "Long report.pdf", 1_000_000);
    let mut r = rig_for(paper_meeting_with(vec![long]), scripted(vec![(task::PREP_NOTES, vec![union_reply()])]), MockHttp::new(), None);
    // thirty pages of about 5,000 tokens each: 120,000 are given
    let pages: Vec<String> = (0..30).map(|i| format!("頁{i}開始{}頁{i}結束", "樹".repeat(4_990))).collect();
    let text = pages.join("\n\n");
    r.prep.deps.content_text = Arc::new(move |_| Ok(text.clone()));
    let n = read::notes(&r.env(), MEETING, &ranked(vec![], &[]), &DownloadOut::default(), &noop).await.unwrap();
    let body = given_asks(&r, "Long report.pdf").remove(0).user;
    let body = body.split("Full text:\n").nth(1).unwrap().to_string();
    assert!(estimate_tokens(&body) <= read::FULLTEXT_TOKENS + 2 && body.contains("頁0開始") && !body.contains("頁29開始"));
    assert_eq!(n.warnings.iter().filter(|w| w.contains("Long report.pdf") && w.contains("太長")).count(), 1, "{:?}", n.warnings);
    assert_eq!(n.given.len(), 1);
}

#[tokio::test]
async fn the_author_s_files_come_first_when_a_library_is_too_large() {
    // eight papers of 30,000 tokens each, and two small files: a seat holds the files and three papers
    let files = vec![given_file(1, "Street tree survey 2019.pdf", 61_200), given_file(2, "volunteer-notes.md", 4_200)];
    let r = rig_for(paper_meeting_with(files.clone()), Models::scripted(&[]), MockHttp::new(), None);
    let papers: Vec<Paper> = (1..=8).map(|i| paper(i, &format!("Synthetic Paper {i}"), None)).collect();
    let picks: Vec<Pick> = (1..=8).map(|i| pick(i, Kind::Review)).collect();
    let rk = ranked(papers, &[("expert-1", picks)]);
    let mut n = notes_for(8, &"蔭".repeat(30_000));
    n.notes.insert(files[0].id.clone(), "是什麼：一份報告".into());
    n.notes.insert(files[1].id.clone(), "是什麼：一份筆記".into());
    n.given = files.iter().map(|c| c.id.clone()).collect();
    let out = read::buffer(&r.env(), MEETING, &rk, &n, &noop).await.unwrap();

    let b = r.buffer("expert-1");
    let titles: Vec<&str> = b.iter().map(|p| p.text.lines().next().unwrap()).collect();
    // picked first, so none of them is left out; written last, so they are the newest parts
    assert_eq!(&titles[3..], ["作者給的檔案：Street tree survey 2019.pdf", "作者給的檔案：volunteer-notes.md"]);
    assert_eq!(b.len(), 5, "{titles:?}");
    assert!(titles[..3].iter().all(|t| t.contains("Synthetic Paper")));
    let s = out.seats.iter().find(|s| s.seat == "expert-1").unwrap();
    assert_eq!((s.parts, s.given, s.left_out.len()), (5, 2, 5));
    assert!(s.left_out.iter().all(|l| l.title.starts_with("Synthetic Paper") && l.reason == "放不下"), "no file of the author's was left out: {:?}", s.left_out);
    assert!(out.warnings.iter().any(|w| w.contains("放不下 5 篇")) && !out.warnings.iter().any(|w| w.contains("份你給的檔案")), "{:?}", out.warnings);
    // the experts who picked nothing still hold the files
    assert_eq!(r.buffer("expert-2").len(), 2);

    // files that are too many themselves: the first ones stay, the rest is said as files
    let many: Vec<Content> = (1..=5).map(|i| given_file(i, &format!("Report {i}.pdf"), 90_000)).collect();
    let r = rig_for(paper_meeting_with(many.clone()), Models::scripted(&[]), MockHttp::new(), None);
    let mut n = notes_for(0, "");
    for c in &many {
        n.notes.insert(c.id.clone(), "蔭".repeat(30_000));
    }
    let rk = ranked(vec![paper(1, "Synthetic Paper 1", None)], &[("expert-1", vec![pick(1, Kind::Review)])]);
    n.notes.insert("p1".into(), "主張：甲".into());
    let out = read::buffer(&r.env(), MEETING, &rk, &n, &noop).await.unwrap();
    let titles: Vec<String> = r.buffer("expert-1").iter().map(|p| p.text.lines().next().unwrap().to_string()).collect();
    assert_eq!(titles, ["作者給的檔案：Report 1.pdf", "作者給的檔案：Report 2.pdf", "作者給的檔案：Report 3.pdf"]);
    assert!(out.warnings.iter().any(|w| w.contains("微氣候") && w.contains("放不下 2 份你給的檔案")), "{:?}", out.warnings);
    assert!(out.warnings.iter().any(|w| w.contains("微氣候") && w.contains("放不下 1 篇")), "{:?}", out.warnings);
}

#[tokio::test]
async fn a_file_without_text_is_said_and_the_rest_goes_on() {
    let mut scan = given_file(2, "scan.pdf", 0);
    let mut bare = given_file(3, "blank.pdf", 0);
    bare.note = String::new();
    scan.note = "沒有文字（可能是掃描檔）".into();
    let files = vec![given_file(1, "report.pdf", 5_000), scan, bare, given_file(4, "notes.md", 800)];
    let mut r = rig_for(paper_meeting_with(files.clone()), scripted(vec![(task::PREP_NOTES, vec![union_reply()])]), MockHttp::new(), None);
    let opened = Arc::new(Mutex::new(Vec::<String>::new()));
    let seen = opened.clone();
    r.prep.deps.content_text = Arc::new(move |c| {
        seen.lock().unwrap().push(c.title.clone());
        Ok(text_of(c))
    });
    let n = read::notes(&r.env(), MEETING, &ranked(vec![], &[]), &DownloadOut::default(), &noop).await.unwrap();

    assert_eq!(n.warnings, ["「scan.pdf」沒有文字可讀：沒有文字（可能是掃描檔）", "「blank.pdf」沒有文字可讀。"]);
    assert_eq!(n.given, [files[0].id.clone(), files[3].id.clone()]);
    let mut opened = opened.lock().unwrap().clone();
    opened.sort();
    assert_eq!(opened, ["notes.md", "report.pdf"], "a file without text is not read again (the files are read at the same time, in no set order)");
    assert_eq!(r.asked(task::PREP_NOTES), 2, "and no model is asked about it");

    // it is not picked, so it is not a left-out part either: the seats hold the two others
    let out = read::buffer(&r.env(), MEETING, &ranked(vec![], &[]), &n, &noop).await.unwrap();
    assert!(out.warnings.is_empty() && out.seats.iter().all(|s| s.parts == 2 && s.given == 2 && s.left_out.is_empty()), "{out:?}");
}

#[tokio::test]
async fn a_file_that_cannot_be_read_now_is_said() {
    let files = vec![given_file(1, "report.pdf", 5_000), given_file(2, "moved.pdf", 5_000), given_file(3, "empty-now.pdf", 5_000)];
    let mut r = rig_for(paper_meeting_with(files.clone()), scripted(vec![(task::PREP_NOTES, vec![union_reply()])]), MockHttp::new(), None);
    r.prep.deps.content_text = Arc::new(|c| match c.title.as_str() {
        "moved.pdf" => Err("檔案不在原來的位置了：請把它放回去，或從這場會議拿掉。".into()),
        "empty-now.pdf" => Ok("  \n ".into()),
        _ => Ok(text_of(c)),
    });
    let n = read::notes(&r.env(), MEETING, &ranked(vec![], &[]), &DownloadOut::default(), &noop).await.unwrap();

    assert_eq!(n.given, [files[0].id.clone()]);
    assert!(!n.notes.contains_key(&files[1].id) && !n.notes.contains_key(&files[2].id), "no note for what could not be read");
    assert_eq!(r.asked(task::PREP_NOTES), 1, "no model call for them");
    assert_eq!(n.warnings.len(), 2, "{:?}", n.warnings);
    let moved = n.warnings.iter().find(|w| w.contains("moved.pdf")).unwrap();
    assert!(moved.contains("讀不到：") && moved.contains("檔案不在原來的位置了：請把它放回去"), "{moved}");
    let empty = n.warnings.iter().find(|w| w.contains("empty-now.pdf")).unwrap();
    assert!(empty.contains("讀不到：") && empty.contains("沒有文字（可能是掃描檔）"), "{empty}");

    // the seats hold what was read, and the buffer says what it did not get
    let out = read::buffer(&r.env(), MEETING, &ranked(vec![], &[]), &n, &noop).await.unwrap();
    let s = &out.seats[0];
    assert_eq!((s.parts, s.given), (1, 1));
    assert_eq!(s.left_out.iter().map(|l| (l.title.as_str(), l.reason.as_str())).collect::<Vec<_>>(), [("moved.pdf", "沒有筆記"), ("empty-now.pdf", "沒有筆記")]);
    assert!(out.warnings.iter().any(|w| w.contains("微氣候") && w.contains("2 份你給的檔案沒有筆記")), "{:?}", out.warnings);

    // a model that gives nothing for a file: said, and the file has no notes (it has no abstract to fall back on)
    let empty = json!({ "what": [], "points": [" "], "numbers": [], "methods": [] }).to_string();
    let mut r = rig_for(paper_meeting_with(files[..1].to_vec()), scripted(vec![(task::PREP_NOTES, vec![empty])]), MockHttp::new(), None);
    read_contents(&mut r);
    let n = read::notes(&r.env(), MEETING, &ranked(vec![], &[]), &DownloadOut::default(), &noop).await.unwrap();
    assert!(n.notes.is_empty() && n.given.is_empty());
    assert_eq!(n.warnings, ["模型沒有給「report.pdf」任何筆記。"]);

    // a model that cannot run: the stage fails, and says what to do
    let mut r = rig_for(paper_meeting_with(files[..1].to_vec()), Models::scripted(&[]), MockHttp::new(), None);
    read_contents(&mut r);
    let e = read::notes(&r.env(), MEETING, &ranked(vec![], &[]), &DownloadOut::default(), &noop).await.unwrap_err();
    assert!(e.message.contains("檔案") && e.message.contains("設定 → 模型") && e.message.contains("繼續"), "{}", e.message);
}

/// A job over a meeting about a paper that has these files, on the job fixture's literature
/// (three papers, two of them downloaded; L-Reader is open). `read_files`: what the files read as.
async fn paper_job(files: Vec<Content>, read_files: impl Fn(&Content) -> Result<String, String> + Send + Sync + 'static) -> (Value, Arc<MockHttp>, Vec<(String, Option<Value>)>, Arc<Models>) {
    let fakes = Fakes::new();
    fakes.store.create(&paper_meeting_with(files)).unwrap();
    let root = tempfile::tempdir().unwrap();
    let (qreplies, search_http) = job_fixture();
    let models = Arc::new(scripted(vec![(task::PREP_QUERIES, qreplies), (task::PREP_RANK, vec![rank_reply()]), (task::PREP_NOTES, vec![union_reply()])]));
    let http = Arc::new(download_routes(search_http));
    let mut p = prep_over(&fakes, models.clone(), http.clone(), Some(READER), root.path().join("prep"));
    p.deps.content_text = Arc::new(read_files);
    let jobs = Jobs::open(root.path().join("jobs"), Arc::new(p));
    let job = jobs.create(json!({ "meeting": MEETING }), true, "會前閱讀").unwrap();
    job.settled().await;
    assert_eq!(job.status(), status::DONE, "{:?}", job.meta().error);
    let outputs = ["rank", "download", "reader", "notes"].iter().map(|s| (s.to_string(), job.output(s))).collect();
    (jobs.view(&job), http, outputs, models)
}

#[tokio::test]
async fn the_author_s_files_are_not_handed_to_l_reader() {
    let files = vec![given_file(1, "Street tree survey 2019.pdf", 61_200), given_file(2, "volunteer-notes.md", 4_200)];
    let (v, http, outputs, _) = paper_job(files.clone(), |c| Ok(text_of(c))).await;
    let out = |s: &str| outputs.iter().find(|(k, _)| k == s).unwrap().1.clone().unwrap();

    // L-Reader got the two downloaded papers and nothing of the author's
    let imports: Vec<_> = http.requests().into_iter().filter(|r| r.url.ends_with("/api/papers/import")).collect();
    assert_eq!(imports.len(), 2);
    for req in &imports {
        let body = String::from_utf8_lossy(req.body.as_deref().unwrap()).to_string();
        assert!(!body.contains("survey") && !body.contains("volunteer") && !body.contains(&files[0].id), "{body}");
    }
    let reader = out("reader");
    assert_eq!((reader["imported"].clone(), reader["waiting"].clone(), reader["refused"].clone()), (json!(2), json!([]), json!([])));
    // the checkpoints of the literature stages never held them; the notes did
    for stage in ["rank", "download"] {
        let text = out(stage).to_string();
        assert!(files.iter().all(|c| !text.contains(&c.id)), "{stage}: {text}");
    }
    assert_eq!(out("notes")["given"], json!([files[0].id, files[1].id]));
    assert_eq!(v["result"]["waiting"], json!([]));
}

#[tokio::test]
async fn the_job_counts_the_author_s_files() {
    // two files that read, one without text, one that cannot be read now
    let files = vec![given_file(1, "report.pdf", 5_000), given_file(2, "scan.pdf", 0), given_file(3, "moved.pdf", 5_000), given_file(4, "notes.md", 800)];
    let (v, _, _, models) = paper_job(files, |c| if c.title == "moved.pdf" { Err("檔案不在原來的位置了".into()) } else { Ok(text_of(c)) }).await;

    assert_eq!(v["counts"], json!({ "found": 3, "downloaded": 2, "missing": 1, "given": 2, "briefs": 20 }));
    let lines = lines_of(&v);
    assert!(lines.contains(&"「scan.pdf」沒有文字可讀：沒有文字（可能是掃描檔）"), "{lines:?}");
    assert!(lines.iter().any(|l| l.contains("moved.pdf") && l.contains("讀不到：檔案不在原來的位置了")), "{lines:?}");
    // the three papers are told as before: the files are not among the ones read from an abstract
    assert!(lines.contains(&"0 篇依全文寫了筆記，3 篇只有摘要。"), "{lines:?}");
    // five notes calls: three papers and two files
    assert_eq!(models.sent().iter().filter(|(t, _)| t == task::PREP_NOTES).count(), 5);
    // a paper meeting that had literature says nothing about reading the paper alone
    assert!(!lines.iter().any(|l| l.contains("只讀了")), "{lines:?}");
}

#[test]
fn old_checkpoints_still_read() {
    // written before the author's files: no `given`, no `files`, no `no_document`
    let n: NotesOut = serde_json::from_value(json!({ "notes": { "p1": "主張：甲" }, "full_text": true, "from_full": ["p1"], "warnings": [] })).unwrap();
    assert!(n.given.is_empty() && n.from_full == ["p1"]);
    let b: BufferOut = serde_json::from_value(json!({ "seats": [{ "seat": "expert-1", "state": "filled", "parts": 1, "tokens": 10, "left_out": [] }], "warnings": [] })).unwrap();
    assert_eq!((b.no_document, b.files, b.seats[0].given), (false, 0, 0));
    let rk: RankOut = serde_json::from_value(json!({ "papers": [], "seats": [{ "seat": "expert-1", "picks": [{ "key": "p1", "kind": "review" }, { "key": "p2", "kind": "classic" }] }] })).unwrap();
    assert_eq!(rk.seats[0].picks.iter().map(|p| p.kind).collect::<Vec<_>>(), [Kind::Review, Kind::Classic]);
    assert_eq!(serde_json::to_value(Kind::Given).unwrap(), json!("given"));
}

// ── step 3: a meeting without a document ───────────────

#[tokio::test]
async fn a_meeting_without_a_paper_searches_from_its_topic_and_its_files() {
    let m = sample::talk();
    let (qreplies, search_http) = job_fixture();
    let r = rig_for(m.clone(), scripted(vec![(task::PREP_QUERIES, qreplies), (task::PREP_RANK, vec![rank_reply()])]), search_http, None);
    let q = search::queries(&r.env(), TALK, &noop).await.unwrap();
    assert_eq!(q.seats.iter().map(|s| s.seat.as_str()).collect::<Vec<_>>(), ["expert-1", "expert-2", "expert-3"]);

    // the 議題 in his words and every file's title (a long one cut), and nothing of a paper
    assert!(m.contents[0].title.chars().count() > 120, "the sample has a title that is cut");
    let titles: String = m.contents.iter().map(|c| format!("- {}\n", c.title.chars().take(120).collect::<String>())).collect();
    let asks: Vec<crate::llm::Ask> = r.models.sent().into_iter().map(|(_, a)| a).collect();
    assert_eq!(asks.len(), 3);
    let doc = sample::paper();
    for (ask, field) in asks.iter().zip(["都市微氣候", "植物生理", "都市設計"]) {
        assert_eq!(ask.user, format!("Topic of the meeting (the author's own words):\n{}\nFiles the author gave:\n{titles}\nThe expert's field: {field}\n", m.purpose));
        assert!(ask.system.starts_with("You help a domain expert prepare for a meeting about a topic. ") && ask.system.contains("on the topic of the meeting"), "{}", ask.system);
        for gone in ["about a paper", "paper's topic", "Paper under discussion", "First paragraphs", "Sections:", doc.title.as_str(), doc.sections[0].paragraphs[0].as_str()] {
            assert!(!ask.system.contains(gone) && !ask.user.contains(gone), "{gone}");
        }
    }
    assert!(asks[0].user.contains("颱風季倒樹統計與樹種別分析.pdf"), "a file without text still says what the meeting is about");

    // the ranking is told the 議題, not a paper
    let f = search::find(&r.env(), &q, &noop).await.unwrap();
    search::rank(&r.env(), TALK, &f, &noop).await.unwrap();
    let ask = r.models.sent().into_iter().find(|(t, _)| t == task::PREP_RANK).unwrap().1;
    assert!(ask.system.starts_with("You choose what a domain expert reads before a meeting about a topic. ") && ask.system.contains("bear on the topic of the meeting"), "{}", ask.system);
    assert!(!ask.system.contains("paper under discussion") && !ask.system.contains("about a paper"));
    assert!(ask.user.starts_with(&format!("The expert's field: 都市微氣候\nTopic of the meeting: {}\n\nCandidates:\n[0] ", m.purpose)), "{}", ask.user);
    assert!(!ask.user.contains("Paper under discussion"));

    // many files: the first twenty titles, then how many more
    let many: Vec<Content> = (1..=25).map(|i| given_file(i, &format!("Report {i}.pdf"), 1_000)).collect();
    let r = rig_for(Meeting { contents: many, ..m.clone() }, scripted(vec![(task::PREP_QUERIES, vec![queries_reply(&[("a", "review"), ("b", "classic"), ("c", "review")])])]), MockHttp::new(), None);
    search::queries(&r.env(), TALK, &noop).await.unwrap();
    let user = r.models.sent()[0].1.user.clone();
    assert!(user.contains("- Report 20.pdf\n(and 5 more)\n") && !user.contains("Report 21.pdf"), "{user}");

    // no files: the 議題 alone
    let r = rig_for(Meeting { contents: vec![], ..m.clone() }, scripted(vec![(task::PREP_QUERIES, vec![queries_reply(&[("a", "review"), ("b", "classic"), ("c", "review")])])]), MockHttp::new(), None);
    search::queries(&r.env(), TALK, &noop).await.unwrap();
    assert_eq!(r.models.sent()[0].1.user, format!("Topic of the meeting (the author's own words):\n{}\n\nThe expert's field: 都市微氣候\n", m.purpose));
}

/// The whole job of the sample meeting without a document, with these files (all read as their
/// own sentence), search strings and network. Returns what the job's page shows, the models (to
/// see what they were sent) and the fakes.
async fn talk_job(contents: Vec<Content>, queries: Vec<String>, http: MockHttp) -> (Fakes, Arc<Models>, Value) {
    let fakes = Fakes::new();
    fakes.store.create(&Meeting { contents, ..sample::talk() }).unwrap();
    let root = tempfile::tempdir().unwrap();
    let models = Arc::new(scripted(vec![(task::PREP_QUERIES, queries), (task::PREP_RANK, vec![rank_reply()]), (task::PREP_NOTES, vec![union_reply()])]));
    let mut p = prep_over(&fakes, models.clone(), Arc::new(http), Some(READER), root.path().join("prep"));
    p.deps.paper = Arc::new(lc_core::table::Table::new(fakes.paper.clone(), fakes.store.clone()));
    p.deps.content_text = Arc::new(|c| Ok(text_of(c)));
    let jobs = Jobs::open(root.path().join("jobs"), Arc::new(p));
    let job = jobs.create(json!({ "meeting": TALK }), true, "會前閱讀").unwrap();
    job.settled().await;
    assert_eq!(job.status(), status::DONE, "{:?}", job.meta().error);
    let v = jobs.view(&job);
    (fakes, models, v)
}

fn three_queries() -> Vec<String> {
    let q = queries_reply(&[("jobnothing", "review"), ("jobnothing2", "classic"), ("jobnothing3", "review")]);
    vec![q.clone(), q.clone(), q]
}

/// Nothing a model was sent and nothing the job says calls the 議題 a paper (論文), and every
/// request of a seat's reading names the 議題 where a paper would have been.
fn assert_never_a_paper(models: &Models, v: &Value) {
    let lines = lines_of(v);
    for l in &lines {
        assert!(!l.contains("論文"), "{l}");
    }
    let sent = models.sent();
    assert!(!sent.is_empty());
    for (t, a) in &sent {
        assert!(!a.system.contains("論文") && !a.user.contains("論文"), "{t}: {}{}", a.system, a.user);
        let own = t == task::PREP_QUERIES || t == task::PREP_RANK || a.system.starts_with("You write notes of a file");
        if own {
            for gone in ["Paper under discussion", "about a paper", "paper's topic", "the paper under discussion"] {
                assert!(!a.system.contains(gone) && !a.user.contains(gone), "{t}: {gone}");
            }
        } else {
            // the notes of a paper of the literature: the paper itself is described as before
            assert!(a.user.starts_with("Topic of the meeting: ") && !a.user.contains("Paper under discussion"), "{}", a.user);
        }
    }
}

#[tokio::test]
async fn a_meeting_without_a_paper_never_speaks_of_a_paper() {
    let files = sample::contents();
    // 1. the lines that name literature fire: too few search strings, the network going while
    // searching and while downloading
    let works = vec![
        work(1, "Synthetic Paper Alpha", Some(&tree_abstract(1)), Some("https://example.org/papers/alpha.pdf"), 30),
        work(2, "Synthetic Paper Beta", Some(&tree_abstract(2)), None, 20),
        work(3, "Synthetic Paper Gamma", Some(&tree_abstract(3)), Some("https://example.org/papers/gamma.pdf"), 10),
    ];
    let http = MockHttp::new().on("search=jobreview", results(works)).offline("search=jobdrop").on("example.org/papers/alpha.pdf", pdf("alpha")).offline("example.org/papers/gamma.pdf").on("api/papers/import", import_ok());
    let mut queries = three_queries();
    queries[0] = queries_reply(&[("jobreview", "review"), ("jobdrop", "classic")]);
    let (fakes, models, v) = talk_job(files.clone(), queries, http).await;
    let lines = lines_of(&v);
    for want in ["搜尋到一半沒有網路，只找到一部分文獻。", "下載到一半沒有網路，後面的文獻沒有下載。", "「颱風季倒樹統計與樹種別分析.pdf」沒有文字可讀：沒有文字（可能是掃描檔）"] {
        assert!(lines.contains(&want), "{want} in {lines:?}");
    }
    assert!(lines.iter().any(|l| l.contains("只有 2 條搜尋用語") && l.contains("找到的文獻可能比較少")), "{lines:?}");
    assert!(!lines.iter().any(|l| l.contains("只讀了")), "literature reached the seats: {lines:?}");
    assert_eq!(v["counts"], json!({ "found": 3, "downloaded": 1, "missing": 2, "given": 9, "briefs": 4 }));
    assert_never_a_paper(&models, &v);
    // the literature's notes and the ranking were told the 議題; the files' notes too
    let sent = models.sent();
    let purpose = sample::talk().purpose;
    assert!(sent.iter().filter(|(t, _)| t == task::PREP_RANK).all(|(_, a)| a.user.contains(&format!("Topic of the meeting: {purpose}\n"))));
    assert_eq!(sent.iter().filter(|(t, a)| t == task::PREP_NOTES && a.user.starts_with(&format!("Topic of the meeting: {purpose}\n\nFile the author gave: "))).count(), 9);
    assert_eq!(sent.iter().filter(|(t, a)| t == task::PREP_NOTES && a.user.starts_with(&format!("Topic of the meeting: {purpose}\n\nTitle: "))).count(), 3);
    // each seat holds the literature it picked and then the nine files, the newest parts; every
    // seat has the 議題's 文案
    let b = fakes.store.buffer(TALK, "expert-1").unwrap();
    assert_eq!(b.len(), 3 + 9);
    assert!(b[3..].iter().zip(files.iter().filter(|c| c.chars > 0)).all(|(p, c)| p.text.starts_with(&format!("作者給的檔案：{}\n", c.title))));
    assert_eq!(fakes.store.buffer(TALK, "expert-2").unwrap().len(), 9);
    for seat in SEATS {
        let mut keys: Vec<String> = fakes.store.briefs(TALK, seat).unwrap().into_iter().map(|b| b.key).collect();
        keys.sort();
        assert_eq!(keys, ["", lc_core::Topic::TALK_FILE], "{seat}");
    }
    assert!(fakes.ghost.briefs.lock().unwrap().iter().all(|c| c.paper.sections.len() == 1 && c.paper.sections[0].title == "議題"));

    // 2. no network at all: the 背後靈 read the 議題 and the files
    let (_, models, v) = talk_job(files.clone(), three_queries(), MockHttp::new()).await;
    let lines = lines_of(&v);
    assert_eq!(lines.iter().filter(|l| l.contains("只讀了")).count(), 1, "{lines:?}");
    assert!(lines.contains(&"沒有網路：背後靈只讀了議題與你給的檔案。"), "{lines:?}");
    assert_eq!(v["counts"]["given"], 9);
    assert_never_a_paper(&models, &v);

    // 3. the network is there and finds nothing
    let none = MockHttp::new().on("search=jobnothing", results(vec![]));
    let (_, models, v) = talk_job(files, three_queries(), none).await;
    assert!(lines_of(&v).contains(&"沒有可讀的文獻：背後靈只讀了議題與你給的檔案。"), "{:?}", lines_of(&v));
    assert_never_a_paper(&models, &v);

    // 4. no files at all: the 議題 alone
    let (fakes, models, v) = talk_job(vec![], three_queries(), MockHttp::new()).await;
    let lines = lines_of(&v);
    assert!(lines.contains(&"沒有網路：背後靈只讀了議題。"), "{lines:?}");
    assert!(!lines.iter().any(|l| l.contains("你給的檔案")));
    assert_eq!(v["counts"], json!({ "found": 0, "downloaded": 0, "missing": 0, "given": 0, "briefs": 4 }));
    assert_never_a_paper(&models, &v);
    assert!(fakes.store.buffer(TALK, "expert-1").unwrap().is_empty());
}

/// A paper that cannot be had, as when L-Paper is not there.
struct Gone;

fn gone<T>() -> lc_core::Result<T> {
    Err(lc_core::Error::Unavailable("連不上".into()))
}

#[async_trait]
impl lc_core::Paper for Gone {
    async fn list(&self) -> lc_core::Result<Vec<lc_core::Topic>> {
        gone()
    }
    async fn read(&self, _: &str) -> lc_core::Result<lc_core::PaperDoc> {
        gone()
    }
    async fn propose(&self, _: &lc_core::Rewrite) -> lc_core::Result<lc_core::Proposal> {
        gone()
    }
    async fn apply(&self, _: &str, _: &lc_core::Proposal) -> lc_core::Result<lc_core::Proposal> {
        gone()
    }
    async fn undo(&self, _: &str, _: &lc_core::Proposal) -> lc_core::Result<lc_core::Proposal> {
        gone()
    }
    async fn figure(&self, _: &str, _: &str) -> lc_core::Result<lc_core::Picture> {
        gone()
    }
}

#[tokio::test]
async fn a_meeting_without_a_document_never_sends_the_author_to_l_paper() {
    let mut r = rig_for(sample::talk(), Models::scripted(&[]), MockHttp::new(), None);
    r.prep.deps.paper = Arc::new(Gone);
    let e = briefs::briefs(&r.env(), TALK, &noop).await.unwrap_err();
    assert!(e.message.contains("讀不到這場會議的議題") && e.message.contains("重新開會"), "{}", e.message);
    assert!(!e.message.contains("L-Paper") && !e.message.contains("論文"), "{}", e.message);
    // the search strings come from the meeting itself: they do not wait for a paper
    let r2 = rig_for(sample::talk(), scripted(vec![(task::PREP_QUERIES, vec![queries_reply(&[("a", "review"), ("b", "classic"), ("c", "review")])])]), MockHttp::new(), None);
    let mut r2 = r2;
    r2.prep.deps.paper = Arc::new(Gone);
    assert!(search::queries(&r2.env(), TALK, &noop).await.is_ok());

    // a meeting about a paper is told, as before, to open L-Paper
    let mut r = rig(Models::scripted(&[]), MockHttp::new(), None);
    r.prep.deps.paper = Arc::new(Gone);
    let e = briefs::briefs(&r.env(), MEETING, &noop).await.unwrap_err();
    assert_eq!(e.message, "讀不到論文「street-trees」（連不上）：請先打開 L-Paper，再按繼續。");
    let e = search::queries(&r.env(), MEETING, &noop).await.unwrap_err();
    assert_eq!(e.message, "讀不到論文「street-trees」（連不上）：請先打開 L-Paper，再按繼續。");
}

// ── what the 背後靈 reads of the seat's material ───────

/// What the real 背後靈 (`roles::ghost`, on a scripted model) is sent when it briefs `seat` of this
/// meeting without a document on the material the store holds for it now: its whole request,
/// and what it said it left out.
async fn ghost_request(r: &Rig, m: &Meeting, seat: &str) -> (String, Vec<String>) {
    let models = Arc::new(Models::scripted(&[(task::GHOST, &[r#"{"brief": "資料", "overall": null, "queries": []}"#][..])]));
    let ghost = crate::roles::ghost::CloudGhost::new(models.clone());
    let input = BriefIn {
        meeting: m.clone(),
        seat: m.seat(seat).unwrap().clone(),
        paper: lc_core::table::talk_doc(m),
        part: lc_core::Topic::TALK_FILE.into(),
        view: None,
        library: r.buffer(seat),
        pictures: vec![],
        brief: None,
        overall: None,
        minutes: lc_core::Minutes::default(),
        log: vec![],
        exchange: vec![],
        queries: vec![],
        before: SeatStatus::new(seat),
    };
    let out = ghost.brief(input).await;
    assert!(out.brief.is_some(), "{:?}", out.why);
    let ask = models.sent().into_iter().find(|(t, _)| t == task::GHOST).expect("the 背後靈 asked").1;
    // the seat's material is the stable part of the request (`system`), what changes is in `user`
    (format!("{}\n{}", ask.system, ask.user), out.notes)
}

#[tokio::test]
async fn the_note_of_an_added_file_names_its_title() {
    // the sample's ten files: titles that are long, in Chinese, and one without text
    let m = sample::talk();
    let readable: Vec<&Content> = m.contents.iter().filter(|c| c.chars > 0).collect();
    let mut r = rig_for(m.clone(), scripted(vec![(task::PREP_NOTES, vec![union_reply()])]), MockHttp::new(), None);
    read_contents(&mut r);
    let rk = ranked(vec![], &[]);
    let n = read::notes(&r.env(), TALK, &rk, &DownloadOut::default(), &noop).await.unwrap();
    read::buffer(&r.env(), TALK, &rk, &n, &noop).await.unwrap();

    // each part says which file it is of on its first line, by the whole title, then the notes
    let b = r.buffer("expert-1");
    assert_eq!(b.len(), readable.len());
    for (p, c) in b.iter().zip(&readable) {
        assert_eq!(p.text, format!("作者給的檔案：{}\n{}", c.title, n.notes[&c.id]));
    }
    assert!(readable.iter().any(|c| c.title.chars().count() > 120), "a long title is not cut");

    // the 背後靈 is shown each part only under the heading of every 會前閱讀 part; the title is
    // right below it
    let (user, _) = ghost_request(&r, &m, "expert-1").await;
    for c in &readable {
        assert!(user.contains(&format!("〔材料・會前閱讀〕\n作者給的檔案：{}\n是什麼：", c.title)), "{}", c.title);
    }
    assert!(!user.contains("沒有文字（可能是掃描檔）\n是什麼"), "the file without text has no part");

    // a part of the literature still begins with its citation
    let r = rig_for(sample::meeting(), Models::scripted(&[]), MockHttp::new(), None);
    let rk = ranked(vec![paper(1, "Synthetic Paper A", None)], &[("expert-1", vec![pick(1, Kind::Review)])]);
    read::buffer(&r.env(), MEETING, &rk, &notes_for(1, "主張：甲"), &noop).await.unwrap();
    assert!(r.buffer("expert-1")[0].text.starts_with("Ellrin Example, Daidai Example (2001). Synthetic Paper A\n"));
}

#[tokio::test]
async fn the_authors_files_are_the_last_to_be_dropped_from_a_full_library() {
    // three papers of 30,000 tokens and three files: all fit the job's own limit (about 93,000)
    let files: Vec<Content> = (1..=3).map(|i| given_file(i, &format!("Report {i}.pdf"), 90_000)).collect();
    let m = Meeting { contents: files.clone(), ..sample::talk() };
    let r = rig_for(m.clone(), Models::scripted(&[]), MockHttp::new(), None);
    let papers: Vec<Paper> = (1..=3).map(|i| paper(i, &format!("Synthetic Paper {i}"), None)).collect();
    let rk = ranked(papers, &[("expert-1", (1..=3).map(|i| pick(i, Kind::Review)).collect())]);
    let mut n = notes_for(3, &"蔭".repeat(30_000));
    for c in &files {
        n.notes.insert(c.id.clone(), format!("是什麼：一份報告\n{}", "樹".repeat(1_000)));
    }
    let out = read::buffer(&r.env(), TALK, &rk, &n, &noop).await.unwrap();
    assert!(out.warnings.is_empty() && out.seats[0].parts == 6, "{out:?}");

    // every file was placed after every paper, so a 背後靈 that leaves the oldest out first
    // leaves the papers out first
    let b = r.buffer("expert-1");
    let (papers_seq, files_seq): (Vec<u64>, Vec<u64>) = (b[..3].iter().map(|p| p.seq).collect(), b[3..].iter().map(|p| p.seq).collect());
    assert!(b[..3].iter().all(|p| !p.text.starts_with("作者給的檔案：")) && b[3..].iter().all(|p| p.text.starts_with("作者給的檔案：")));
    assert!(papers_seq.iter().max() < files_seq.iter().min(), "{papers_seq:?} {files_seq:?}");

    // the seat also gets a search answer later in the meeting: the material is now too much for the
    // 背後靈 (it counts the headings and every part, whatever its source)
    r.fakes.store.append_part(TALK, "expert-1", lc_core::buffer::part(BufferSource::Search, &"蔭".repeat(40_000))).unwrap();
    let (user, notes) = ghost_request(&r, &m, "expert-1").await;
    assert!(notes.iter().any(|n| n.contains("最舊的 1 份")), "{notes:?}");
    assert!(!user.contains("Synthetic Paper 1") && user.contains("Synthetic Paper 2") && user.contains("Synthetic Paper 3"), "the oldest paper went");
    for c in &files {
        assert!(user.contains(&format!("作者給的檔案：{}\n是什麼：一份報告", c.title)), "{} was left out", c.title);
    }
}
