//! A course for what the author does not know in a piece of research.
//!
//! | route | answer |
//! |---|---|
//! | `POST /api/research/{pid}/course` | `{ syllabus, searchWords, papers, research, terms, uncovered }` |
//!
//! `course`: the concepts that are not `known` (unknown first, then learning, at most 12) become a course
//! draft through the same steps as `courses.rs`: review papers found with the research's keywords (the
//! first four; no keywords → its question, `in_english`), the best three that can be read, the same model
//! task and checks (`SYLLABUS`, `build`, `validate_syllabus`). The prompt names every concept and what the
//! research needs it for, and asks that each is in some stage's `concepts` under that very name.
//! `terms` = the concepts asked for, `uncovered` = those no stage has (any case), `papers` = the papers
//! used, `research` = `pid`. Nothing left to learn → 400. Nothing is saved.
//!
//! `POST /api/curriculum/approve` takes `research` too: the approved course is linked (`app: "crs"`,
//! `key` = the course id, stage `teach`, `url` = `lore-crs://district/<id>`). A research that cannot be
//! written is a line in the server's log, the course is approved all the same.
//!
//! When a stage of a linked course is finished (`COMPLETE_STAGE`), its concepts that are `unknown` in the
//! research become `learning` (not `by_author`); L-Brain's cards decide `known`.

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::post;
use axum::{Extension, Json, Router};
use chrono::Local;
use crs_core::CourseSyllabus;
use crs_core::frontier::Paper;
use lore_chron::research::{Known, Link, Research, Stage, Topic};
use lore_chron::research_http::{At, Fail};
use serde_json::{Value, json};

use crate::{AppState, courses, papers};

type R = Result<Json<Value>, Fail>;

/// Concepts one course is asked to teach, and papers it is written from.
const CONCEPTS: usize = 12;
const PAPERS: usize = 3;

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/research/{pid}/course", post(course))
}

async fn course(State(st): State<AppState>, Extension(at): Extension<At>, Path(pid): Path<String>) -> R {
    let view = at.open()?.view(&pid)?;
    let wanted = to_learn(&view.topics);
    if wanted.is_empty() {
        return Err(Fail(StatusCode::BAD_REQUEST, "沒有要學的概念。先在 L-Brain 分出懂和不懂的".into()));
    }
    courses::can_outline(&st).await.map_err(shown)?;

    let words: Vec<String> = view.keywords.iter().take(4).cloned().collect();
    let q = match words.join(" ") {
        k if !k.is_empty() => k,
        _ if view.question.trim().is_empty() => return Err(Fail(StatusCode::BAD_REQUEST, "研究還沒有關鍵字。先在 L-Chron 寫下研究問題".into())),
        _ => courses::in_english(&st, view.question.trim()).await.map_err(shown)?,
    };
    let (mut used, mut sources) = (vec![], vec![]);
    for p in reviews(&st, &q, &words, &wanted).await? {
        if let Some((text, _)) = papers::text_of(&st, &p).await {
            used.push(p);
            sources.push(text);
        }
        if used.len() == PAPERS {
            break;
        }
    }
    if sources.is_empty() {
        return Err(Fail(StatusCode::BAD_REQUEST, "這幾篇都拿不到內容，換一篇試試".into()));
    }

    let (syllabus, words) = courses::outline(&st, &view.name, &asked(&view.question, &wanted), &used, &sources).await.map_err(shown)?;
    let terms: Vec<&str> = wanted.iter().map(|t| t.term.as_str()).collect();
    let uncovered: Vec<&str> = terms.iter().copied().filter(|t| !teaches(&syllabus, t)).collect();
    Ok(Json(json!({ "syllabus": syllabus, "searchWords": words, "papers": used, "research": pid, "terms": terms, "uncovered": uncovered })))
}

/// The reviews of all the search words together, else of each word and each concept alone: a new idea
/// has no review of its own, only of its parts. Those that name most of the parts come first; one that
/// names none is left out (a word's most cited review was about dental robots).
async fn reviews(st: &AppState, q: &str, words: &[String], wanted: &[Topic]) -> Result<Vec<Paper>, Fail> {
    match courses::reviews(st, q, q).await {
        Err(f) if f.0 == StatusCode::NOT_FOUND => (),
        r => return r.map_err(shown),
    }
    let mut parts: Vec<String> = vec![];
    for w in words.iter().map(String::as_str).chain(wanted.iter().take(4).map(|t| t.term.as_str())) {
        if w.is_ascii() && !parts.iter().any(|x| same(x, w)) {
            parts.push(w.trim().to_lowercase());
        }
    }
    let mut each = vec![];
    for w in &parts {
        match courses::reviews(st, w, w).await {
            Ok(v) => each.push(v.into_iter()),
            Err(f) if f.0 == StatusCode::NOT_FOUND => (),
            Err(f) => return Err(shown(f)),
        }
    }
    let mut out: Vec<Paper> = vec![];
    while !each.is_empty() {
        each.retain_mut(|v| match v.next() {
            Some(p) => {
                if !out.iter().any(|x| x.id == p.id) {
                    out.push(p);
                }
                true
            }
            None => false,
        });
    }
    let names = |p: &Paper| {
        let (title, text) = (p.title.to_lowercase(), p.text());
        parts.iter().map(|w| usize::from(text.contains(w)) + usize::from(title.contains(w))).sum::<usize>()
    };
    out.retain(|p| names(p) > 0);
    out.sort_by_key(|p| std::cmp::Reverse(names(p)));
    if out.is_empty() { Err(Fail(StatusCode::NOT_FOUND, "找不到回顧論文。到 L-Chron 換一個搜尋用的字".into())) } else { Ok(out) }
}

fn shown(f: papers::Fail) -> Fail {
    Fail(f.0, f.1)
}

/// What the course is for: not `known`, unknown before learning, else as the research lists them.
fn to_learn(topics: &[Topic]) -> Vec<Topic> {
    let mut out: Vec<Topic> = topics.iter().filter(|t| t.state != Known::Known).cloned().collect();
    out.sort_by_key(|t| t.state == Known::Learning);
    out.truncate(CONCEPTS);
    out
}

/// What the model is told beside the papers.
fn asked(question: &str, wanted: &[Topic]) -> String {
    let lines: String = wanted
        .iter()
        .map(|t| match t.why.trim() {
            "" => format!("- {}\n", t.term),
            why => format!("- {}：{why}\n", t.term),
        })
        .collect();
    format!("研究問題：{question}\n這門課要補下面的概念（冒號後是研究拿它做什麼）。每一個都要放進某一站的 concepts，名稱照抄，一字不改：\n{lines}\n")
}

fn same(a: &str, b: &str) -> bool {
    a.trim().to_lowercase() == b.trim().to_lowercase()
}

fn teaches(s: &CourseSyllabus, term: &str) -> bool {
    s.stages.iter().any(|x| x.concepts.iter().any(|c| same(c, term)))
}

/// The approved course goes on the research's 教材 stage; a failure is only logged.
pub(crate) async fn link_course(st: &AppState, pid: String, id: String, title: String) {
    let root = st.lore.chron.clone();
    let link = Link { app: "crs".into(), url: format!("lore-crs://district/{id}"), key: id, title, stage: Stage::Teach, added: Local::now().date_naive() };
    let done = tokio::task::spawn_blocking(move || {
        let root = root.filter(|r| r.is_dir()).ok_or_else(|| "找不到 L-Chron 的資料夾".to_string())?;
        Research::at(&root).and_then(|r| r.link(&pid, link)).map_err(|e| e.to_string())
    })
    .await
    .unwrap_or_else(|e| Err(e.to_string()));
    if let Err(e) = done {
        let _ = st.log.append("WARN", &format!("research link: {e}"));
    }
}

/// A finished stage: what it teaches and he did not know is now being learned.
pub(crate) async fn stage_done(st: &AppState, district: &str, stage: &str) {
    let Some(root) = st.lore.chron.clone().filter(|r| r.is_dir()) else { return };
    // only a course with a syllabus of its own can have been made for a research
    let Some(taught) = courses::syllabus_of(st, district).and_then(|s| s.stages.into_iter().find(|x| x.id == stage)).map(|x| x.concepts) else { return };
    let district = district.to_string();
    let done = tokio::task::spawn_blocking(move || learning(&Research::at(&root)?, &district, &taught))
        .await
        .map_err(|e| e.to_string())
        .and_then(|r| r.map_err(|e| e.to_string()));
    if let Err(e) = done {
        let _ = st.log.append("WARN", &format!("research topics: {e}"));
    }
}

fn learning(r: &Research, district: &str, taught: &[String]) -> lore_chron::Result<()> {
    for pid in r.of("crs", district)? {
        let moved: Vec<Topic> = r
            .view(&pid)?
            .topics
            .into_iter()
            .filter(|t| t.state == Known::Unknown && !t.by_author && taught.iter().any(|c| same(c, &t.term)))
            .map(|t| Topic { term: t.term, state: Known::Learning, ..Default::default() })
            .collect();
        if !moved.is_empty() {
            r.put_topics(&pid, &moved)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::Request;
    use http_body_util::BodyExt;
    use lore_chron::research::New;
    use std::sync::Arc;
    use tempfile::TempDir;
    use tower::ServiceExt;

    fn topic(term: &str, state: Known, by_author: bool) -> Topic {
        Topic { term: term.into(), state, by_author, ..Default::default() }
    }

    /// A state with L-Chron data, one research in it, and no model or paper.
    fn state() -> (TempDir, AppState, Research, String) {
        let d = tempfile::tempdir().unwrap();
        let mut st = AppState::new(d.path().join("course"), d.path().join("packs"), d.path().join("cache/logs"), "ellrin".into(), false);
        let mut lore = crate::Lore::none();
        lore.chron = Some(d.path().join("chron"));
        st.lore = Arc::new(lore);
        std::fs::create_dir_all(d.path().join("chron")).unwrap();
        let r = Research::at(&d.path().join("chron")).unwrap();
        let new = New { name: "街樹降溫".into(), keywords: vec!["street tree".into()], ..Default::default() };
        let pid = r.create(&new, Local::now().date_naive()).unwrap().id;
        (d, st, r, pid)
    }

    async fn ask(st: &AppState, pid: &str) -> (u16, Value) {
        let req = Request::post(format!("/api/research/{pid}/course")).body(Body::empty()).unwrap();
        let res = crate::build_router(st.clone()).oneshot(req).await.unwrap();
        let code = res.status().as_u16();
        (code, serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes()).unwrap_or(Value::Null))
    }

    fn logged(d: &TempDir) -> String {
        std::fs::read_dir(d.path().join("cache/logs")).into_iter().flatten().flatten().filter_map(|f| std::fs::read_to_string(f.path()).ok()).collect()
    }

    #[test]
    fn at_most_twelve_unknown_first_never_a_known_one() {
        let mut t = vec![topic("k", Known::Known, true), topic("l", Known::Learning, false)];
        t.extend((0..14).map(|i| topic(&format!("u{i}"), Known::Unknown, false)));
        let got = to_learn(&t);
        assert_eq!((got.len(), got[0].term.as_str(), got[11].term.as_str()), (12, "u0", "u11"));
        assert_eq!(to_learn(&t[..3]).iter().map(|x| x.term.as_str()).collect::<Vec<_>>(), ["u0", "l"]);
        assert!(to_learn(&t[..1]).is_empty());
    }

    #[tokio::test]
    async fn no_model_or_nothing_to_read_is_an_error_as_for_any_course() {
        let (_d, mut st, r, pid) = state();
        r.put_topics(&pid, &[topic("Albedo", Known::Unknown, false)]).unwrap();
        let (code, v) = ask(&st, &pid).await;
        assert_eq!((code, v["error"].is_string()), (503, true), "{v}");
        st.models = Arc::new(crate::llm::Models::scripted(&[(crate::llm::SYLLABUS, &["{}"][..])]));
        let index = |works: Value| {
            let http = lore_research::MockHttp::new().on("api.openalex.org", lore_research::Response::ok(json!({ "results": works }).to_string()));
            Arc::new(lore_research::Client::with_http(lore_research::Config { pace: lore_research::Pace::none(), ..Default::default() }, Arc::new(http)))
        };
        st.research = index(json!([]));
        let (code, v) = ask(&st, &pid).await;
        assert_eq!((code, v["error"].is_string()), (404, true), "the index finds nothing: {v}");
        // a review that fits, with too little to read
        st.research = index(json!([{ "id": "https://openalex.org/W1", "display_name": "Street tree review", "abstract_inverted_index": { "street": [0], "tree": [1] } }]));
        let (code, v) = ask(&st, &pid).await;
        assert_eq!((code, v["error"].as_str().is_some_and(|e| e.contains("拿不到"))), (400, true), "{v}");
    }

    #[tokio::test]
    async fn a_research_that_cannot_be_written_is_a_log_line() {
        let (d, st, r, pid) = state();
        link_course(&st, "p_nowhere1".into(), "course-a".into(), "甲".into()).await;
        assert!(logged(&d).contains("research link"));
        link_course(&st, pid.clone(), "course-a".into(), "甲".into()).await;
        assert_eq!(r.of("crs", "course-a").unwrap(), [pid]);
    }

    #[tokio::test]
    async fn a_finished_stage_moves_only_its_own_unknown_concepts() {
        let (d, st, r, pid) = state();
        let topics = [topic("Albedo", Known::Unknown, false), topic("Shade", Known::Unknown, true), topic("Canopy", Known::Known, false), topic("Emissivity", Known::Unknown, false)];
        r.put_topics(&pid, &topics).unwrap();
        let stage = json!({ "id": "course-a-01", "title": "t", "ring": "ring0-core-spine", "act": "act1-pain-and-vocab", "prefab": "control-tower", "prerequisites": [], "concepts": ["albedo", "Shade", "Canopy"], "painHook": "p", "observableCheck": "c", "manualBridgeIds": [] });
        let syllabus = json!({ "schema": "lore.course.syllabus/1", "districtId": "course-a", "title": "甲", "archetypes": [], "seedPapers": [], "stages": [stage], "farBridges": [] });
        st.store.write_json("courses/course-a/syllabus.json", &syllabus).unwrap();
        assert!(courses::syllabus_of(&st, "course-a").is_some(), "the fixture reads");
        let states = || r.view(&pid).unwrap().topics.iter().map(|t| t.state).collect::<Vec<_>>();
        stage_done(&st, "course-a", "course-a-01").await;
        assert_eq!(states()[0], Known::Unknown, "a course of no research changes nothing");
        link_course(&st, pid.clone(), "course-a".into(), "甲".into()).await;
        stage_done(&st, "course-a", "course-a-01").await;
        assert_eq!(states(), [Known::Learning, Known::Unknown, Known::Known, Known::Unknown]);
        assert!(!r.view(&pid).unwrap().topics[0].by_author);
        assert_eq!(logged(&d), "");
    }
}
