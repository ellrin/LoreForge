//! The literature of a piece of research: search, the author picks, the PDFs of the picked ones
//! join the library. The list itself is lore-chron's (`research_http`, `PUT …/papers` = his choice).
//!
//! | route | body → answer |
//! |---|---|
//! | `POST /api/research/{pid}/find` | `{ queries?, per_query? }` → `{ view, queries, found, added, notes }` |
//! | `POST /api/research/{pid}/fetch` | `{ ids? }` → `{ view, added: [{ id, sha }], failed: [{ id, title, error, url }] }` |
//!
//! `find`: every query (default: the research's keywords, at most 8) through [`AppState::finder`],
//! `per_query` papers each (default 25, at most 50); same papers merged; written with
//! `Research::add_papers`, `query` = the words that found it. `found` = papers before the merge with
//! the list, `added` = new in the list. A source that failed is one line in `notes`; every source
//! failing for every query → 502. No queries and no keywords → 400.
//!
//! `fetch`: the picked papers (or `ids` among them) without a copy in L-Reader. One that is in the
//! library already (same DOI, else the same title without case and marks) is taken from there, no
//! download. The others: their open-access PDF, imported like `POST /api/papers/import`; the copy is
//! kept with `Research::set_paper(.., reader)`. A paper without an open copy, a dead link or a file
//! that is no PDF is in `failed` with one line and its page's address; the others go on.
//!
//! Both end with `Research::report(Stage::Literature)`: `items` = the picked papers, done = has a
//! copy here; `text` 「找到 N 篇文獻」 / 「N 篇文獻進了 L-Reader」 when N > 0.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::post;
use axum::{Extension, Json, Router};
use lore_chron::CheckItem;
use lore_chron::research::{Lit, Pick, Report, Research, Stage};
use lore_chron::research_http::{At, Fail};
use lore_research::{Client, Error, Record, dedupe, norm_doi, norm_title};
use lr_core::Library;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::task::JoinSet;

use crate::{AppState, Shared};

type R = Result<Json<Value>, Fail>;

const MAX_QUERIES: usize = 8;
/// Downloads running at once. Size and time of each are the client's (`lore_research::Config`).
const AT_ONCE: usize = 3;

pub fn routes() -> Router<Shared> {
    Router::new().route("/api/research/{pid}/find", post(find)).route("/api/research/{pid}/fetch", post(fetch))
}

// ── find ──────────────────────────────────────────────────────────────

#[derive(Default, Deserialize)]
#[serde(default)]
struct Find {
    queries: Option<Vec<String>>,
    per_query: Option<usize>,
}

/// The given search words, else the research's: trimmed, each once, at most [`MAX_QUERIES`].
fn queries(given: Option<&[String]>, keywords: &[String]) -> Vec<String> {
    let tidy = |list: &[String]| {
        let mut out: Vec<String> = vec![];
        for q in list.iter().map(|q| q.trim()).filter(|q| !q.is_empty()) {
            if out.len() < MAX_QUERIES && !out.iter().any(|x| x.to_lowercase() == q.to_lowercase()) {
                out.push(q.to_string());
            }
        }
        out
    };
    let out = tidy(given.unwrap_or_default());
    if out.is_empty() { tidy(keywords) } else { out }
}

fn finder(s: &AppState) -> Result<Arc<Client>, Fail> {
    if let Some(c) = s.finder.get() {
        return Ok(c.clone());
    }
    if s.isolated {
        return Err(Fail(StatusCode::SERVICE_UNAVAILABLE, "沒有網路，不能找文獻".into()));
    }
    Ok(s.finder.get_or_init(|| Arc::new(Client::new(Default::default()))).clone())
}

/// Only an address a browser or a download can open.
fn web(url: &Option<String>) -> Option<String> {
    url.clone().filter(|u| u.starts_with("https://") || u.starts_with("http://"))
}

fn lit(r: Record, query: String) -> Lit {
    // the list has no open-access flag: `pdf_url` is an open copy or nothing
    let pdf_url = web(&r.pdf_url).filter(|_| r.is_oa);
    Lit { title: r.title, authors: r.authors, year: r.year, venue: r.venue, doi: r.doi, arxiv: r.arxiv, abstract_text: r.abstract_text, url: web(&r.url), pdf_url, citations: r.citations, query, ..Default::default() }
}

async fn find(State(s): State<Shared>, Extension(at): Extension<At>, Path(pid): Path<String>, Json(b): Json<Find>) -> R {
    let research = at.open()?;
    let queries = queries(b.queries.as_deref(), &research.view(&pid)?.keywords);
    if queries.is_empty() {
        return Err(Fail(StatusCode::BAD_REQUEST, "沒有搜尋詞，先替這個研究加關鍵字".into()));
    }
    let per_query = b.per_query.unwrap_or(25).clamp(1, 50);
    let client = finder(&s)?;
    let (mut all, mut notes, mut failed, mut resting, mut answered) = (vec![], Vec::<String>::new(), vec![], vec![], false);
    for q in &queries {
        let got = client.search_without(&resting, q, per_query).await;
        answered |= got.errors.len() + resting.len() < client.config().sources.len();
        for (source, e) in got.errors {
            if matches!(e, Error::RateLimited(_) | Error::Quota(..)) {
                resting.push(source);
            }
            if !failed.contains(&source) {
                failed.push(source);
                let (label, e) = (source.label(), e.to_string());
                notes.push(if e.starts_with(label) { e } else { format!("{label}：{e}") });
            }
        }
        all.extend(got.records.into_iter().map(|r| (q, r)));
    }
    if !answered {
        return Err(Fail(StatusCode::BAD_GATEWAY, format!("找不了文獻（{}）", notes.join("；"))));
    }
    let papers: Vec<Lit> = dedupe(all.iter().map(|(_, r)| r.clone()).collect())
        .into_iter()
        .map(|m| {
            // a merged record keeps the title of the first one, so its query is the first that found it
            let q = all.iter().find(|(_, r)| r.title == m.title && (r.doi.is_none() || r.doi == m.doi)).map(|(q, _)| q.to_string());
            lit(m, q.unwrap_or_default())
        })
        .collect();
    let added = research.add_papers(&pid, &papers)?;
    let found = papers.len();
    report(&s, &research, &pid, if found > 0 { format!("找到 {found} 篇文獻") } else { String::new() })?;
    Ok(Json(json!({ "view": research.view(&pid)?, "queries": queries, "found": found, "added": added, "notes": notes })))
}

/// Does L-Reader have the PDF of this paper of the list?
fn here(library: &Result<Library, String>, p: &Lit) -> bool {
    library.as_ref().is_ok_and(|l| p.reader.as_deref().is_some_and(|sha| l.has(sha)))
}

/// The literature stage: one item per picked paper, done once its PDF is here.
fn report(s: &AppState, research: &Research, pid: &str, text: String) -> Result<(), Fail> {
    let items = research.picked(pid)?.iter().map(|p| CheckItem { text: p.title.clone(), done: here(&s.library, p) }).collect();
    let today = lr_core::now()[..10].parse().map_err(|_| Fail(StatusCode::INTERNAL_SERVER_ERROR, "讀不到今天的日期".into()))?;
    research.report(pid, Stage::Literature, &Report { app: "lr".into(), text, items: Some(items), ..Default::default() }, today)?;
    Ok(())
}

// ── fetch ─────────────────────────────────────────────────────────────

#[derive(Default, Deserialize)]
#[serde(default)]
struct Fetch {
    ids: Option<Vec<String>>,
}

/// A folder of its own for one download (two papers may have the same file), removed when dropped.
struct Scratch(PathBuf);

impl Scratch {
    fn new() -> Scratch {
        static N: AtomicU64 = AtomicU64::new(0);
        let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        Scratch(std::env::temp_dir().join(format!("lorereader-fetch-{}-{nanos}-{}", std::process::id(), N.fetch_add(1, Ordering::Relaxed))))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The library's copy of each paper: same DOI, else the same title without case and marks.
fn owned(s: &AppState, library: &Library, papers: &[Lit]) -> Result<Vec<Option<String>>, lr_core::Error> {
    let have: Vec<_> = s.papers.list()?.into_iter().filter(|m| library.has(&m.sha256)).collect();
    let doi = |d: &Option<String>| d.as_deref().map(norm_doi).filter(|d| !d.is_empty());
    Ok(papers
        .iter()
        .map(|p| {
            let (d, t) = (doi(&p.doi), norm_title(&p.title));
            let by_doi = have.iter().find(|m| d.is_some() && doi(&m.doi) == d);
            by_doi.or_else(|| have.iter().find(|m| !t.is_empty() && norm_title(&m.title) == t)).map(|m| m.sha256.clone())
        })
        .collect())
}

/// One line for the author.
fn why(e: &Error) -> String {
    match e {
        Error::NotOpenAccess => "沒有開放取用的 PDF".into(),
        Error::Offline(_) => "連不上下載網址".into(),
        Error::Status { status, .. } => format!("下載連結失效（{status}）"),
        Error::TooLarge { limit } => format!("檔案超過 {} MB", limit / (1024 * 1024)),
        e => e.to_string().split_whitespace().collect::<Vec<_>>().join(" "),
    }
}

/// The open copy of `p` into its own scratch folder.
async fn download(client: Arc<Client>, p: Lit) -> Result<(Scratch, PathBuf), String> {
    let pdf_url = web(&p.pdf_url);
    let record = Record { arxiv: p.arxiv, is_oa: pdf_url.is_some(), pdf_url, ..Default::default() };
    let dir = Scratch::new();
    let got = client.download(&record, &dir.0).await.map_err(|e| why(&e))?;
    Ok((dir, got.path))
}

/// Into the library like `POST /api/papers/import`; a new paper gets the title of the list.
fn keep(s: &AppState, file: &std::path::Path, title: &str) -> Result<String, String> {
    let bytes = std::fs::read(file).map_err(|e| format!("讀不了下載的檔案：{e}"))?;
    let line = |e: crate::ApiError| e.1["error"].as_str().unwrap_or("匯入失敗").split_whitespace().collect::<Vec<_>>().join(" ");
    let Json(v) = crate::import_bytes(s, &bytes, &format!("{}.pdf", lr_core::safe_stem(title)), None).map_err(line)?;
    let sha = v["paper"]["sha256"].as_str().ok_or("匯入失敗")?.to_string();
    // a PDF's own /Title is often a file name or a template's: the index's title is the better one
    if v["new"] == true && v["from_export"] != true {
        let _g = s.write.lock().unwrap();
        s.papers.set_title_from(&sha, title, "pdf").map_err(|e| e.to_string())?;
    }
    Ok(sha)
}

async fn fetch(State(s): State<Shared>, Extension(at): Extension<At>, Path(pid): Path<String>, Json(b): Json<Fetch>) -> R {
    let research = at.open()?;
    let view = research.view(&pid)?;
    let library = s.library.as_ref().map_err(|e| Fail(StatusCode::CONFLICT, e.clone()))?;
    let todo: Vec<Lit> = view.papers.into_iter().filter(|p| p.pick == Pick::Picked && !here(&s.library, p) && b.ids.as_ref().is_none_or(|ids| ids.contains(&p.id))).collect();

    let mine = owned(&s, library, &todo).map_err(|e| Fail(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    let mut got: Vec<Option<Result<String, String>>> = mine.into_iter().map(|sha| sha.map(Ok)).collect();
    let mut waiting: Vec<usize> = (0..todo.len()).filter(|&i| got[i].is_none()).rev().collect();
    let client = if waiting.is_empty() { None } else { Some(finder(&s)?) };
    if let Some(client) = client {
        let mut running = JoinSet::new();
        loop {
            while running.len() < AT_ONCE {
                let Some(i) = waiting.pop() else { break };
                let (client, p) = (client.clone(), todo[i].clone());
                running.spawn(async move { (i, download(client, p).await) });
            }
            let Some(done) = running.join_next().await else { break };
            // a task that died leaves its paper without an answer: said below
            let Ok((i, file)) = done else { continue };
            got[i] = Some(match file {
                Ok((dir, file)) => {
                    let (s, title) = (s.clone(), todo[i].title.clone());
                    tokio::task::spawn_blocking(move || {
                        let _dir = dir;
                        keep(&s, &file, &title)
                    })
                    .await
                    .unwrap_or_else(|_| Err("匯入中斷".into()))
                }
                Err(e) => Err(e),
            });
        }
    }

    let (mut added, mut failed) = (vec![], vec![]);
    for (p, result) in todo.iter().zip(got) {
        let result = result.unwrap_or_else(|| Err("下載中斷".into()));
        match result.and_then(|sha| research.set_paper(&pid, &p.id, None, Some(&sha)).map(|()| sha).map_err(|e| e.to_string())) {
            Ok(sha) => added.push(json!({ "id": p.id, "sha": sha })),
            Err(error) => failed.push(json!({ "id": p.id, "title": p.title, "error": error, "url": page(p) })),
        }
    }
    let n = added.len();
    report(&s, &research, &pid, if n > 0 { format!("{n} 篇文獻進了 L-Reader") } else { String::new() })?;
    Ok(Json(json!({ "view": research.view(&pid)?, "added": added, "failed": failed })))
}

/// The page to open for a paper that could not be fetched.
fn page(p: &Lit) -> Option<String> {
    web(&p.url)
        .or_else(|| p.doi.as_deref().map(norm_doi).filter(|d| !d.is_empty()).map(|d| format!("https://doi.org/{d}")))
        .or_else(|| p.arxiv.as_ref().map(|a| format!("https://arxiv.org/abs/{a}")))
        .or_else(|| web(&p.pdf_url))
}

#[cfg(test)]
mod tests {
    use axum::body::Body;
    use axum::http::Request;
    use http_body_util::BodyExt;
    use lore_chron::research::New;
    use lore_research::{Config as Search, MockHttp, Pace, Response as Web, Source};
    use lr_core::config::{Config, EngineConfig};
    use tower::ServiceExt;

    use super::*;

    struct T {
        dir: tempfile::TempDir,
        shared: Shared,
        http: Arc<MockHttp>,
        pid: String,
    }

    impl T {
        fn new(sources: Vec<Source>, http: MockHttp) -> T {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path().to_path_buf();
            let config = Config { library: root.join("library"), exports: root.join("exports"), kb_url: "http://127.0.0.1:9".into(), claude_model: None, engine: EngineConfig { url: None, model: None }, app_dir: None };
            let shared = crate::state(config, root.join("ws"), crate::repo_dir().join("web"), true);
            let http = Arc::new(http);
            let cfg = Search { sources, pace: Pace::none(), retries: 0, ..Default::default() };
            assert!(shared.finder.set(Arc::new(Client::with_http(cfg, http.clone()))).is_ok());
            let new = New { name: "街樹降溫".into(), keywords: vec!["street tree".into()], ..Default::default() };
            let pid = Research::at(&root.join("chron")).unwrap().create(&new, lr_core::now()[..10].parse().unwrap()).unwrap().id;
            T { dir, shared, http, pid }
        }
        fn research(&self) -> Research {
            Research::at(&self.dir.path().join("chron")).unwrap()
        }
        /// Papers put on the list and picked.
        fn pick(&self, papers: &[Lit]) {
            let r = self.research();
            r.add_papers(&self.pid, papers).unwrap();
            for p in r.view(&self.pid).unwrap().papers {
                r.set_paper(&self.pid, &p.id, Some(Pick::Picked), None).unwrap();
            }
        }
        async fn post(&self, tail: &str, body: Value) -> (StatusCode, Value) {
            let app: Router = routes().layer(Extension(At::dir(self.dir.path().join("chron")))).with_state(self.shared.clone());
            let uri = format!("/api/research/{}{tail}", self.pid);
            let req = Request::builder().method("POST").uri(uri).header("content-type", "application/json").body(Body::from(body.to_string())).unwrap();
            let res = app.oneshot(req).await.unwrap();
            let st = res.status();
            (st, serde_json::from_slice(&res.into_body().collect().await.unwrap().to_bytes()).unwrap_or(Value::Null))
        }
        /// The lines this app wrote in the project's log.
        fn log(&self) -> Vec<String> {
            let today = lr_core::now()[..10].to_string();
            self.research().store().entries(&self.pid, today.parse().unwrap(), today.parse().unwrap()).unwrap().into_iter().map(|e| e.text).collect()
        }
    }

    fn paper(title: &str, doi: &str, pdf: Option<&str>) -> Lit {
        Lit { title: title.into(), doi: Some(doi.into()), pdf_url: pdf.map(Into::into), ..Default::default() }
    }

    #[test]
    fn search_words_are_trimmed_once_each_and_at_most_eight() {
        let s = |l: &[&str]| l.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert_eq!(queries(Some(&s(&[" Shade ", "shade", "", "albedo"])), &s(&["tree"])), ["Shade", "albedo"]);
        assert_eq!(queries(Some(&s(&["  "])), &s(&["tree"])), ["tree"], "nothing given: the keywords");
        assert!(queries(None, &[]).is_empty());
        let many: Vec<String> = (0..12).map(|i| format!("q{i}")).collect();
        assert_eq!(queries(Some(&many), &[]).len(), 8);
    }

    #[tokio::test]
    async fn a_failing_source_is_one_line_however_many_words_and_nothing_found_writes_no_line() {
        let http = MockHttp::new().on("api.openalex.org", Web::ok(r#"{"results":[]}"#)).on("semanticscholar", Web::status(500, ""));
        let t = T::new(vec![Source::OpenAlex, Source::SemanticScholar], http);
        let (st, v) = t.post("/find", json!({ "queries": ["a", "b"], "per_query": 500 })).await;
        assert_eq!(st, StatusCode::OK, "{v}");
        assert_eq!((&v["found"], &v["notes"]), (&json!(0), &json!(["Semantic Scholar 回應 500"])));
        assert!(t.http.urls()[0].contains("per-page=50"), "{:?}", t.http.urls());
        assert!(t.log().is_empty());
    }

    #[tokio::test]
    async fn a_dead_link_stops_no_other_and_one_file_may_serve_two_papers() {
        let pdf = lr_core::synth::numbered_pdf(1, "SAME");
        let http = MockHttp::new().on("/gone.pdf", Web::status(404, "")).on("/same", Web::ok(pdf));
        let t = T::new(vec![Source::OpenAlex], http);
        t.pick(&[
            paper("Gone for good", "10.1/a", Some("https://files.example.org/gone.pdf")),
            paper("Offline host", "10.1/b", Some("https://nowhere.example.org/x.pdf")),
            paper("Not a web address", "10.1/c", Some("file:///etc/x.pdf")),
            paper("First of the twins", "10.1/d", Some("https://files.example.org/same1.pdf")),
            paper("Second of the twins", "10.1/e", Some("https://files.example.org/same2.pdf")),
        ]);
        let (st, v) = t.post("/fetch", json!({})).await;
        assert_eq!(st, StatusCode::OK, "{v}");
        let failed: Vec<_> = v["failed"].as_array().unwrap().iter().map(|f| (f["error"].as_str().unwrap(), f["url"].as_str().unwrap())).collect();
        assert_eq!(failed, [("下載連結失效（404）", "https://doi.org/10.1/a"), ("連不上下載網址", "https://doi.org/10.1/b"), ("沒有開放取用的 PDF", "https://doi.org/10.1/c")]);
        assert_eq!(v["added"].as_array().map(Vec::len), Some(2), "{v}");
        assert_eq!(v["added"][0]["sha"], v["added"][1]["sha"]);
        assert!(!t.http.urls().iter().any(|u| u.starts_with("file:")));
        assert_eq!(t.log(), ["2 篇文獻進了 L-Reader"]);
    }

    #[tokio::test]
    async fn only_the_asked_ones_the_doi_finds_his_copy_and_a_lost_copy_is_fetched_again() {
        let http = MockHttp::new().on("/new.pdf", Web::ok(lr_core::synth::numbered_pdf(1, "NEW")));
        let t = T::new(vec![Source::OpenAlex], http);
        let mine = crate::import_bytes(&t.shared, &lr_core::synth::numbered_pdf(1, "MINE"), "mine.pdf", None).ok().unwrap().0;
        let sha = mine["paper"]["sha256"].as_str().unwrap().to_string();
        t.shared.papers.update_meta(&sha, |m| m.doi = Some("10.1/MINE".into())).unwrap();
        t.pick(&[paper("Another name", "10.1/mine", None), paper("Lost copy", "10.1/lost", Some("https://files.example.org/new.pdf")), paper("Left alone", "10.1/left", None)]);
        t.research().set_paper(&t.pid, "doi:10.1/lost", None, Some(&"0".repeat(64))).unwrap();
        let (_, v) = t.post("/fetch", json!({ "ids": ["doi:10.1/mine", "doi:10.1/lost", "doi:nowhere"] })).await;
        assert_eq!((&v["added"][0]["sha"], v["added"].as_array().map(Vec::len), &v["failed"]), (&json!(sha), Some(2), &json!([])), "{v}");
        assert_ne!(v["added"][1]["sha"], json!("0".repeat(64)));
        // nothing asked for: nothing done, no line
        let (_, v) = t.post("/fetch", json!({ "ids": [] })).await;
        assert_eq!((&v["added"], &v["failed"]), (&json!([]), &json!([])));
        assert_eq!(t.log().len(), 1);
    }
}
