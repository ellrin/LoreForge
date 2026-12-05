//! Tests of 會前閱讀: scripted models, `MockHttp`, the fakes of lc-core and temp folders. Nothing
//! here reaches a model, the network or another app. The stages are called as plain functions
//! (a `StageCx` only exists inside a running job); the last two tests run the whole job.

use super::*;
use crate::llm::{Models, task};
use lc_core::fake::Fakes;
use lc_core::text::estimate_tokens;
use lc_core::{BufferSource, Store, sample};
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
    let deps = PrepDeps { models, store: fakes.store.clone(), paper: fakes.paper.clone(), ghost: fakes.ghost.clone(), http, reader: Arc::new(move || base.clone()), downloads, fulltext: Arc::new(|_| Err("讀不懂這個 PDF".into())) };
    Prep { deps, cfg: test_cfg() }
}

struct Rig {
    fakes: Fakes,
    models: Arc<Models>,
    http: Arc<MockHttp>,
    dir: tempfile::TempDir,
    prep: Prep,
}

fn rig(models: Models, http: MockHttp, reader: Option<&str>) -> Rig {
    let fakes = Fakes::new();
    fakes.store.create(&sample::meeting()).unwrap();
    let (models, http) = (Arc::new(models), Arc::new(http));
    let dir = tempfile::tempdir().unwrap();
    let prep = prep_over(&fakes, models.clone(), http.clone(), reader, dir.path().join("prep"));
    Rig { fakes, models, http, dir, prep }
}

impl Rig {
    fn env(&self) -> Env<'_> {
        Env { deps: &self.prep.deps, cfg: &self.prep.cfg }
    }
    fn asked(&self, task: &str) -> usize {
        self.models.sent().iter().filter(|(t, _)| t == task).count()
    }
    fn buffer(&self, seat: &str) -> Vec<lc_core::BufferPart> {
        self.fakes.store.buffer(MEETING, seat).unwrap()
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
    assert_eq!(specs.iter().map(|s| s.id).collect::<Vec<_>>(), ["queries", "find", "rank", "download", "reader", "notes", "buffer"]);
    assert_eq!(specs.iter().map(|s| s.model).collect::<Vec<_>>(), [true, false, true, false, false, true, false]);
    assert!(specs.iter().all(|s| !s.wait && !s.label.is_empty()));
    // the frozen constructor gives the same stages
    let deps = r.prep.deps.clone();
    assert_eq!(pipeline(deps).stages().len(), 7);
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
    let n = read::notes(&r.env(), MEETING, &ranked, &noop).await.unwrap();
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

// ── step 4: notes, buffer ──────────────────────────────

fn notes_reply(n: usize) -> String {
    json!({ "claims": [format!("第 {n} 篇的主張")], "numbers": [format!("共 {n} 棵樹")], "methods": [], "limits": ["只有一個城市"] }).to_string()
}

#[tokio::test]
async fn notes_come_from_the_abstract_and_stay_under_a_thousand_tokens() {
    let long: Vec<String> = (0..400).map(|i| format!("第{i}項很長的說明{}", "字".repeat(20))).collect();
    let huge = json!({ "claims": long, "numbers": ["n"], "methods": ["m"], "limits": ["l"] }).to_string();
    let r = rig(scripted(vec![(task::PREP_NOTES, vec![notes_reply(1), huge, "not json at all".into()])]), MockHttp::new(), None);
    let mut no_abstract = paper(3, "Synthetic Paper C", None);
    no_abstract.record.abstract_text = None;
    let rk = ranked(vec![paper(1, "Synthetic Paper A", None), paper(2, "Synthetic Paper B", None), no_abstract, paper(4, "Synthetic Paper D", None)], &[("expert-1", vec![pick(1, Kind::Review)])]);
    let n = read::notes(&r.env(), MEETING, &rk, &noop).await.unwrap();

    assert!(!n.full_text);
    assert!(n.notes["p1"].contains("主張：第 1 篇的主張") && n.notes["p1"].contains("數字：共 1 棵樹") && n.notes["p1"].contains("方法：摘要沒有提到"), "{}", n.notes["p1"]);
    assert!(estimate_tokens(&n.notes["p2"]) <= read::NOTES_TOKENS && n.notes["p2"].starts_with("主張："), "{}", estimate_tokens(&n.notes["p2"]));
    assert!(n.warnings.iter().any(|w| w.contains("Synthetic Paper B") && w.contains("太長")), "{:?}", n.warnings);
    // no abstract: no call, no note, said
    assert!(!n.notes.contains_key("p3") && n.warnings.iter().any(|w| w.contains("Synthetic Paper C") && w.contains("沒有摘要")));
    assert_eq!(r.asked(task::PREP_NOTES), 3, "p1, p2 and p4; none for the paper without an abstract");
    // a call that failed: the abstract itself, and said
    assert!(n.notes["p4"].starts_with("摘要（原文）：") && n.notes["p4"].contains("Synthetic abstract number 4"), "{}", n.notes["p4"]);
    assert!(n.warnings.iter().any(|w| w.contains("Synthetic Paper D") && w.contains("摘要原文")));
    assert!(n.warnings.iter().any(|w| w.contains("PDF 的全文現在還讀不了")), "the author is told the notes come from abstracts");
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
    let n = read::notes(&r.env(), MEETING, &rk, &noop).await.unwrap();
    assert!(n.notes["p1"].starts_with("摘要（原文）：") && !n.notes["p1"].contains("摘要沒有提到"), "{}", n.notes["p1"]);
    assert!(n.warnings.iter().any(|w| w.contains("Synthetic Paper A") && w.contains("沒有給") && w.contains("摘要原文")), "{:?}", n.warnings);
}

#[tokio::test]
async fn when_every_notes_call_fails_the_stage_fails() {
    let r = rig(Models::scripted(&[]), MockHttp::new(), None);
    let rk = ranked(vec![paper(1, "Synthetic Paper A", None)], &[("expert-1", vec![pick(1, Kind::Review)])]);
    let e = read::notes(&r.env(), MEETING, &rk, &noop).await.unwrap_err();
    assert!(e.message.contains("設定 → 模型") && e.message.contains("繼續"), "{}", e.message);
}

fn notes_for(n: u32, text: &str) -> NotesOut {
    NotesOut { notes: (1..=n).map(|i| (format!("p{i}"), text.to_string())).collect(), full_text: false, warnings: vec![] }
}

#[tokio::test]
async fn every_expert_reads_the_paper_first_then_its_papers() {
    let r = rig(Models::scripted(&[]), MockHttp::new(), None);
    let rk = ranked(
        vec![paper(1, "Synthetic Paper A", None), paper(2, "Synthetic Paper B", None), paper(3, "Synthetic Paper C", None)],
        &[("expert-1", vec![pick(1, Kind::Review), pick(2, Kind::Classic)]), ("expert-2", vec![pick(2, Kind::Review), pick(3, Kind::Classic)]), ("expert-3", vec![])],
    );
    let notes = NotesOut { notes: [("p1", "主張：甲"), ("p2", "主張：乙"), ("p3", "主張：丙")].iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(), full_text: false, warnings: vec![] };
    let out = read::buffer(&r.env(), MEETING, &rk, &notes, &noop).await.unwrap();

    let doc = sample::paper();
    let summary: Vec<(&str, &str, usize)> = out.seats.iter().map(|s| (s.seat.as_str(), s.state.as_str(), s.parts)).collect();
    assert_eq!(summary, [("expert-1", "filled", 2), ("expert-2", "filled", 2), ("expert-3", "filled", 0), ("user", "filled", 0)]);
    for seat in ["expert-1", "expert-2", "expert-3", "user"] {
        let b = r.buffer(seat);
        assert_eq!(b[0].source, BufferSource::Paper, "{seat}: the paper first");
        for s in &doc.sections {
            assert!(b[0].text.contains(&s.title), "{seat}: section {}", s.title);
            for p in &s.paragraphs {
                assert!(b[0].text.contains(p.as_str()), "{seat}: a paragraph of {} is missing", s.title);
            }
        }
        assert!(b[0].text.contains(&doc.title));
        assert_eq!(b[0].tokens, estimate_tokens(&b[0].text));
    }
    let b1 = r.buffer("expert-1");
    assert_eq!(b1.iter().map(|p| p.source).collect::<Vec<_>>(), [BufferSource::Paper, BufferSource::Prep, BufferSource::Prep]);
    assert_eq!(b1[1].text, "Ellrin Example, Daidai Example (2001). Synthetic Paper A\n主張：甲");
    assert_eq!(b1[2].text, "Ellrin Example, Daidai Example (2002). Synthetic Paper B\n主張：乙");
    let b2 = r.buffer("expert-2");
    assert_eq!(b2.iter().skip(1).map(|p| p.text.lines().next().unwrap().to_string()).collect::<Vec<_>>(), ["Ellrin Example, Daidai Example (2002). Synthetic Paper B", "Ellrin Example, Daidai Example (2003). Synthetic Paper C"]);
    assert_eq!(r.buffer("expert-3").len(), 1);
    assert_eq!(r.buffer("user").len(), 1, "the user expert reads the paper, no papers of its own");
    for seat in ["scribe", "search", "echo"] {
        assert!(r.buffer(seat).is_empty(), "{seat}");
    }
    // the store placed them in order
    assert!(b1.windows(2).all(|w| w[0].seq < w[1].seq));
}

#[tokio::test]
async fn a_seat_never_holds_more_than_its_share() {
    // a paper that fits whole and notes of 2,000 each: only some of them fit
    let r = rig(Models::scripted(&[]), MockHttp::new(), None);
    r.fakes.paper.doc.lock().unwrap().sections[0].paragraphs.push("樹".repeat(4_000));
    let papers: Vec<Paper> = (1..=8).map(|i| paper(i, &format!("Synthetic Paper {i}"), None)).collect();
    let picks: Vec<Pick> = (1..=8).map(|i| pick(i, if i <= 4 { Kind::Review } else { Kind::Classic })).collect();
    let rk = ranked(papers, &[("expert-1", picks)]);
    let out = read::buffer(&r.env(), MEETING, &rk, &notes_for(8, &"蔭".repeat(2_000)), &noop).await.unwrap();
    assert!(out.warnings.iter().all(|w| !w.contains("每段只留")), "the paper is whole: {:?}", out.warnings);

    let b = r.buffer("expert-1");
    let held: usize = b.iter().map(|p| p.tokens).sum();
    let fit = (read::SEAT_PREP_TOKENS - b[0].tokens) / b[1].tokens;
    assert!((2..=5).contains(&fit), "the test is only meaningful when some but not all fit: {fit}");
    assert!(held <= read::SEAT_PREP_TOKENS && held + b[1].tokens > read::SEAT_PREP_TOKENS, "{held}");
    let s = out.seats.iter().find(|s| s.seat == "expert-1").unwrap();
    assert_eq!((s.parts, b.len()), (fit, fit + 1), "{s:?}");
    assert_eq!(s.tokens, held);
    assert_eq!(s.left_out.len(), 8 - fit);
    assert_eq!(s.left_out[0], Left { title: format!("Synthetic Paper {}", fit + 1), reason: "放不下".into() });
    assert!(out.warnings.iter().any(|w| w.contains(&format!("放不下 {} 篇", 8 - fit)) && w.contains(&read::SEAT_PREP_TOKENS.to_string())), "{:?}", out.warnings);
    // the seats that read no papers are not touched by the cap
    assert_eq!(r.buffer("expert-2").len(), 1);

    // a paper that cannot be shortened to its share (one endless sentence): it is given as it
    // is, that is said, and no notes come with it
    let r = rig(Models::scripted(&[]), MockHttp::new(), None);
    r.fakes.paper.doc.lock().unwrap().sections[0].paragraphs.push("樹".repeat(35_000));
    let rk = ranked(vec![paper(1, "Synthetic Paper 1", None)], &[("expert-1", vec![pick(1, Kind::Review)])]);
    let out = read::buffer(&r.env(), MEETING, &rk, &notes_for(1, "主張：甲"), &noop).await.unwrap();
    assert_eq!(r.buffer("expert-1").len(), 1);
    assert!(out.warnings.iter().any(|w| w.contains("光是論文就超過")) && out.warnings.iter().any(|w| w.contains("只留第一句還是放不下")), "{:?}", out.warnings);
    assert_eq!(out.seats[0].left_out.len(), 1);
}

#[tokio::test]
async fn a_long_paper_keeps_the_opening_sentences_of_every_paragraph() {
    // 100 paragraphs of ten sentences, each sentence 30 tokens and marked by its place
    const MARK: [&str; 10] = ["甲", "乙", "丙", "丁", "戊", "己", "庚", "辛", "壬", "癸"];
    let sentence = |s: usize| format!("{}{}。", MARK[s], "樹".repeat(28));
    let long = lc_core::PaperDoc {
        name: "long".into(),
        title: "很長的論文".into(),
        sections: vec![lc_core::PaperSection { file: "all.tex".into(), title: "全文".into(), paragraphs: (0..100).map(|_| (0..10).map(sentence).collect::<String>()).collect() }],
        stamp: String::new(),
    };
    assert_eq!(estimate_tokens(&sentence(0)), 30);
    let limit = read::PAPER_TOKENS;
    assert_eq!(limit, 12_000, "the arithmetic below is for this share");
    let (text, kept) = read::paper_text(&long, limit);
    // the most sentences that fit: three (100 × 3 × 30 = 9,000 and a little), four would be 12,000 and a little
    assert_eq!(kept, Some(3));
    assert!(estimate_tokens(&text) <= limit && estimate_tokens(&text) > 9_000, "{}", estimate_tokens(&text));
    assert_eq!((text.matches("丙").count(), text.matches("丁").count(), text.matches("…").count()), (100, 0, 100));
    assert!(text.contains("很長的論文") && text.contains("## 全文"));
    // a paper that fits is not touched
    let (whole, kept) = read::paper_text(&sample::paper(), limit);
    assert_eq!(kept, None);
    assert!(sample::paper().sections.iter().flat_map(|s| &s.paragraphs).all(|p| whole.contains(p.as_str())));

    // the seats get the shortened paper, and the job says so
    let r = rig(Models::scripted(&[]), MockHttp::new(), None);
    *r.fakes.paper.doc.lock().unwrap() = lc_core::PaperDoc { name: sample::paper().name, ..long };
    let out = read::buffer(&r.env(), MEETING, &ranked(vec![], &[]), &notes_for(0, ""), &noop).await.unwrap();
    assert!(out.warnings.iter().any(|w| w.contains("每段只留開頭 3 句")), "{:?}", out.warnings);
    assert_eq!(r.buffer("expert-1")[0].text, text);
    assert!(r.buffer("expert-1")[0].tokens <= limit);
}

#[tokio::test]
async fn a_paper_without_notes_is_listed_not_dropped() {
    let r = rig(Models::scripted(&[]), MockHttp::new(), None);
    let rk = ranked(vec![paper(1, "Synthetic Paper 1", None), paper(2, "Synthetic Paper 2", None)], &[("expert-1", vec![pick(1, Kind::Review), pick(2, Kind::Review)])]);
    let mut n = notes_for(2, "主張：甲");
    n.notes.remove("p1");
    let out = read::buffer(&r.env(), MEETING, &rk, &n, &noop).await.unwrap();
    assert_eq!(r.buffer("expert-1").len(), 2);
    assert_eq!(out.seats[0].left_out, vec![Left { title: "Synthetic Paper 1".into(), reason: "沒有筆記".into() }]);
    assert!(out.warnings.iter().any(|w| w.contains("1 篇沒有筆記")));
}

#[tokio::test]
async fn a_buffer_is_not_filled_twice() {
    let r = rig(Models::scripted(&[]), MockHttp::new(), None);
    // expert-2 already holds the paper (an earlier run, or the author's own doing)
    r.fakes.store.append_part(MEETING, "expert-2", lc_core::buffer::part(BufferSource::Paper, "已經讀過的論文")).unwrap();
    let rk = ranked(vec![paper(1, "Synthetic Paper A", None)], &[("expert-1", vec![pick(1, Kind::Review)]), ("expert-2", vec![pick(1, Kind::Review)])]);
    let n = notes_for(1, "主張：甲");

    let first = read::buffer(&r.env(), MEETING, &rk, &n, &noop).await.unwrap();
    assert_eq!(first.seats.iter().map(|s| (s.seat.as_str(), s.state.as_str())).collect::<Vec<_>>(), [("expert-1", "filled"), ("expert-2", "kept"), ("expert-3", "filled"), ("user", "filled")]);
    assert_eq!(r.buffer("expert-2").len(), 1, "left alone");
    assert_eq!(r.buffer("expert-2")[0].text, "已經讀過的論文");
    assert!(first.warnings.iter().any(|w| w.contains("植物") && w.contains("已經有論文")), "{:?}", first.warnings);
    let lens: Vec<usize> = ["expert-1", "expert-2", "expert-3", "user"].iter().map(|s| r.buffer(s).len()).collect();
    assert_eq!(lens, [2, 1, 1, 1]);

    // a second run writes nothing
    let again = read::buffer(&r.env(), MEETING, &rk, &n, &noop).await.unwrap();
    assert!(again.seats.iter().all(|s| s.state == "kept" && s.parts == 0));
    let after: Vec<usize> = ["expert-1", "expert-2", "expert-3", "user"].iter().map(|s| r.buffer(s).len()).collect();
    assert_eq!(after, lens);
}

// ── step 5: the whole job ──────────────────────────────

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
    assert_eq!(states, ["done", "done", "failed", "pending", "pending", "pending", "pending"]);
    assert_eq!(v["counts"], json!({ "found": 3, "downloaded": 0, "missing": 0 }), "a job that stopped still shows what it knows");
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
    assert_eq!(v["counts"], json!({ "found": 3, "downloaded": 2, "missing": 1 }));
    assert_eq!(v["result"]["missing"], json!([{ "title": "Synthetic Paper Beta", "reason": "不是開放取用，沒有下載" }]));
    assert_eq!(v["result"]["waiting"], json!([]));
    assert_eq!(v["result"]["offline"], false);
    assert_eq!(v["result"]["full_text"], false);
    let lines: Vec<&str> = v["result"]["lines"].as_array().unwrap().iter().map(|l| l.as_str().unwrap()).collect();
    assert!(lines.iter().any(|l| l.contains("1 篇沒有下載")) && lines.iter().any(|l| l.contains("摘要")), "{lines:?}");
    assert!(!lines.iter().any(|l| l.contains("只讀了論文本身")));
    // L-Reader got the two files
    assert_eq!(http2.urls().iter().filter(|u| u.ends_with("/api/papers/import")).count(), 2);
    // the first expert reads the paper, then its three papers (abstract only for the closed one)
    let b = fakes.store.buffer(MEETING, "expert-1").unwrap();
    assert_eq!(b.iter().map(|p| p.source).collect::<Vec<_>>(), [BufferSource::Paper, BufferSource::Prep, BufferSource::Prep, BufferSource::Prep]);
    assert!(b[1].text.contains("Synthetic Paper Alpha") && b[3].text.contains("Synthetic Paper Gamma"));
    assert_eq!(fakes.store.buffer(MEETING, "expert-2").unwrap().len(), 1);
}

fn r_buffers_empty(f: &Fakes) -> bool {
    ["expert-1", "expert-2", "expert-3", "user"].iter().all(|s| f.store.buffer(MEETING, s).unwrap().is_empty())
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
    assert_eq!(v["counts"], json!({ "found": 0, "downloaded": 0, "missing": 0 }));
    assert_eq!(v["result"]["offline"], true);
    let lines: Vec<&str> = v["result"]["lines"].as_array().unwrap().iter().map(|l| l.as_str().unwrap()).collect();
    assert_eq!(lines.iter().filter(|l| l.contains("只讀了論文本身")).count(), 1, "{lines:?}");
    assert!(lines.contains(&"沒有網路：專家只讀了論文本身。"));
    // three calls, all of them for the search strings: nothing to rank, nothing to take notes of
    assert!(models.sent().iter().all(|(t, _)| t == task::PREP_QUERIES) && models.sent().len() == 3);
    // every expert and the user expert hold the paper and nothing else
    for seat in ["expert-1", "expert-2", "expert-3", "user"] {
        let b = fakes.store.buffer(MEETING, seat).unwrap();
        assert_eq!(b.iter().map(|p| p.source).collect::<Vec<_>>(), [BufferSource::Paper], "{seat}");
    }
    assert!(!root.path().join("prep").exists() || std::fs::read_dir(root.path().join("prep")).unwrap().next().is_none());
}
