//! A piece of research in L-Paper: its review paper from the papers the author picked in L-Reader,
//! and how far each document of it is.
//!
//! | route | body → answer |
//! |---|---|
//! | `POST /api/research/{pid}/review` | `{}` → `{ setup, url, sources, library, missing: [{ id, title }] }` |
//! | `POST /api/research/{pid}/paper` | `{ name, title? }` → the research's `View` |
//! | `POST /api/research/progress` | `{ key }` or `{ name }` → `{ research: [pid], items: [{ text, done }] }` |
//!
//! `review`: a filled-in 寫書 start panel (`book::setup`), format `review1`, the research's keywords,
//! `research: pid`. Of the picked papers with a copy in L-Reader the five most cited are `sources`
//! (starting points, read in full); the rest are `library`: papers the book may cite, offered to every
//! chapter by its terms, never dropped without a note. Picked papers without a copy are `missing`.
//! None with a copy → 400. `url` = `lore-pc://booksetup/<setup>`.
//! The job made from that panel keeps `research` and `library`; when its book is written the document
//! is linked (`app: "pc"`, `key` = the document's path, stage `literature`, `url` =
//! `lore-pc://open?path=…`) and the chapters are reported.
//!
//! The job gets the research's data folder through the `At` layered on `book::routes()`.
//!
//! `paper`: a paper made for the research, by its name in L-Paper, is linked (stage `paper`, `key` = the
//! path of its main file).
//!
//! `progress`: `key` = the document's path, or `name` = its name in L-Paper. Its top sections (the chapters of a book, `\input`s read), in order, become the checklist of its
//! stage (`Research::of`, the link's stage): a section is done when it has at least one paragraph of
//! running text (its subsections count as its own) and no placeholder in it (`TODO`, `TBD`, `\\todo{`, any
//! case, comments left out). `text` = the section's title as printed. The abstract counts (「Abstract」),
//! references, acknowledgements and the appendix do not. A document of no research →
//! `{ research: [], items: [] }`, nothing written. A file that cannot be read → 404.

use std::path::{Path, PathBuf};

use axum::extract::{Path as UrlPath, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use chrono::NaiveDate;
use lore_chron::CheckItem;
use lore_chron::bindings::{AppBinding, Bindings};
use lore_chron::research::{Link, Lit, Report, Research, Stage};
use lore_chron::research_http::{At, Fail};
use lore_docsrc::latex::scan::{find_command, group_text, next_env, remove_command, skip_optionals};
use lore_docsrc::latex::{LatexProject, PlainOpts, to_plain};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::Shared;
use crate::book::setup::{self, Setup, Start};

type R = Result<Json<Value>, Fail>;

/// How many of the picked papers a review reads in full.
const STARTS: usize = 5;

pub(crate) fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/research/{pid}/review", post(review))
        .route("/api/research/{pid}/paper", post(paper))
        .route("/api/research/progress", post(progress))
        .route("/api/chron/projects", get(chron_projects))
        .route("/api/chron/projects/{pid}/bind", post(chron_bind).delete(chron_unbind))
        .route("/api/chron/progress", post(chron_progress))
}

async fn blocking(f: impl FnOnce() -> R + Send + 'static) -> R {
    tokio::task::spawn_blocking(f).await.map_err(|e| Fail(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
}

async fn review(Extension(at): Extension<At>, UrlPath(pid): UrlPath<String>, Json(_b): Json<Value>) -> R {
    blocking(move || {
        let view = at.open()?.view(&pid)?;
        let (starts, library, missing) = split(view.papers);
        if starts.is_empty() {
            return Err(Fail(StatusCode::BAD_REQUEST, "還沒有挑到有 PDF 的論文：先在 L-Reader 挑選並下載".into()));
        }
        let mut s = Setup {
            sources: starts.clone(),
            library: library.clone(),
            keywords: view.keywords,
            format: "review1".into(),
            research: Some(pid),
            folder: crate::books::next_folder(),
            ..Default::default()
        };
        s.tidy();
        let id = setup::put_new(s);
        Ok(Json(json!({ "setup": id, "url": format!("lore-pc://booksetup/{id}"), "sources": starts, "library": library, "missing": missing })))
    })
    .await
}

/// The picked papers: the most cited with a copy (read in full), the other ones with a copy (may be
/// cited), and those without. Equal or unknown counts keep the list's order.
fn split(papers: Vec<Lit>) -> (Vec<Start>, Vec<Start>, Vec<Value>) {
    let mut picked: Vec<Lit> = papers.into_iter().filter(|p| p.pick == lore_chron::research::Pick::Picked).collect();
    picked.sort_by_key(|p| std::cmp::Reverse(p.citations.unwrap_or(0)));
    let (mut with, mut missing) = (Vec::<Start>::new(), vec![]);
    for p in picked {
        match p.reader.filter(|s| lore_learn::reader::valid_sha(s)) {
            Some(sha) if with.iter().any(|x| x.sha == sha) => {}
            Some(sha) => with.push(Start { kind: "lr".into(), sha, title: p.title, path: None }),
            None => missing.push(json!({ "id": p.id, "title": p.title })),
        }
    }
    let library = with.split_off(with.len().min(STARTS));
    (with, library, missing)
}

/// The main file of the paper `name`, as a link's key.
async fn main_of(s: &Shared, name: &str) -> Result<String, Fail> {
    let dir = crate::paper_dir(s, name).await.map_err(|_| Fail(StatusCode::NOT_FOUND, "找不到這篇論文".into()))?;
    Ok(pc_core::open::main_file(&dir).to_string_lossy().into_owned())
}

/// N-017: when multiple papers belong to the same research/project with the same title,
/// append a short distinguishing subtitle (paper slug/folder or MM/DD date).
fn disambiguate_paper_title(existing: &[Link], key: &str, title: &str, slug: &str, added: NaiveDate) -> String {
    let dup = existing
        .iter()
        .any(|l| l.app == "pc" && l.key != key && (l.title == title || l.title.starts_with(&format!("{title} · "))));
    if !dup {
        return title.to_string();
    }
    let sub = short_subtitle(title, slug, added);
    format!("{title} · {sub}")
}

fn short_subtitle(title: &str, slug: &str, added: NaiveDate) -> String {
    let s = slug.trim();
    if !s.is_empty() && s != title.trim() {
        s.to_string()
    } else {
        added.format("%m/%d").to_string()
    }
}

async fn paper(State(s): State<Shared>, Extension(at): Extension<At>, UrlPath(pid): UrlPath<String>, Json(b): Json<Value>) -> R {
    let name = b["name"].as_str().unwrap_or_default().to_string();
    let key = main_of(&s, &name).await?;
    let raw_title = b["title"].as_str().map(str::trim).filter(|t| !t.is_empty()).unwrap_or(&name).to_string();
    blocking(move || {
        let r = at.open()?;
        let added: NaiveDate = today().parse().unwrap_or_default();
        let existing: Vec<Link> = r
            .view(&pid)
            .ok()
            .map(|v| v.stages.into_iter().filter(|st| st.stage == Stage::Paper).flat_map(|st| st.links).collect())
            .unwrap_or_default();
        let title = disambiguate_paper_title(&existing, &key, &raw_title, &name, added);
        let url = format!("lore-pc://open?path={}", encode(&key));
        let link = Link { app: "pc".into(), key, title, stage: Stage::Paper, url, added };
        Ok(Json(serde_json::to_value(r.link(&pid, link)?).unwrap_or_default()))
    })
    .await
}

async fn progress(State(s): State<Shared>, Extension(at): Extension<At>, Json(b): Json<Value>) -> R {
    let paper_name = b["name"].as_str().map(str::trim).filter(|n| !n.is_empty()).map(ToString::to_string);
    let key = match (b["key"].as_str(), paper_name.as_deref()) {
        (Some(k), _) if !k.is_empty() => k.to_string(),
        (_, Some(n)) => main_of(&s, n).await?,
        _ => return Err(Fail(StatusCode::BAD_REQUEST, "要有文件的路徑 key".into())),
    };
    blocking(move || {
        let key = key.as_str();
        // read first: a file that is not there is an error whatever it belongs to
        let items = sections(Path::new(key))?;
        let r = at.open()?;
        let pids = r.of("pc", key)?;
        if !pids.is_empty() && !items.is_empty() {
            for pid in &pids {
                let stages = r.view(pid)?.stages;
                for s in stages.iter().filter(|s| s.links.iter().any(|l| l.app == "pc" && l.key == key)) {
                    r.report(pid, s.stage, &Report { app: "pc".into(), items: Some(items.clone()), ..Default::default() }, today().parse().unwrap_or_default())?;
                }
            }
        }
        // Also report concise progress milestones to any general L-Chron projects bound in bindings.json.
        let mut chron_pids = Vec::new();
        if let Some(ref name) = paper_name {
            if !items.is_empty() {
                let bindings = open_bindings(r.store())?;
                chron_pids = report_general_chron_progress(&bindings, name, &items, &pids)?;
            }
        }
        if pids.is_empty() && chron_pids.is_empty() {
            return Ok(Json(json!({ "research": [], "projects": [], "items": [] })));
        }
        Ok(Json(json!({ "research": pids, "projects": chron_pids, "items": items })))
    })
    .await
}

// ───────────────────────────── General L-Chron bindings (any project) ─────────────────────────────
// Uses `lore_chron::bindings::Bindings` (`projects/<pid>/bindings.json`).
// Machine-local paths (e.g. `/Users/...`) are strictly forbidden in `bindings.json`.

fn open_bindings(store: &lore_chron::store::Store) -> Result<Bindings, Fail> {
    let local = if cfg!(test) {
        std::env::temp_dir().join(format!("lorechron-pc-test-{}.json", std::process::id()))
    } else {
        lore_chron::bindings::default_local_bindings_path()
            .unwrap_or_else(|| std::env::temp_dir().join("lorechron-local-bindings.json"))
    };
    Bindings::at(store.root(), local).map_err(Fail::from)
}

fn validate_portable_key(key: &str) -> Result<(), Fail> {
    let k = key.trim();
    if k.is_empty() || k.starts_with('/') || k.starts_with("~/") || k.contains("/Users/") || k.contains('\\') || k.contains("..") {
        return Err(Fail(StatusCode::BAD_REQUEST, "論文名稱不可為本機絕對路徑".into()));
    }
    Ok(())
}

fn upsert_paper_binding(bindings: &Bindings, pid: &str, name: &str, title: &str, added: NaiveDate) -> Result<AppBinding, Fail> {
    validate_portable_key(name)?;
    let rec = AppBinding {
        app: "pc".into(),
        key: name.to_string(),
        title: title.to_string(),
        subtitle: Some(short_subtitle(title, name, added)),
        url: format!("lore-pc://open?name={}", encode(name)),
        added,
    };
    bindings.upsert_app(pid, rec).map_err(Fail::from)
}

fn remove_paper_binding(bindings: &Bindings, pid: &str, name: &str) -> Result<(), Fail> {
    validate_portable_key(name)?;
    bindings.remove_app(pid, "pc", name).map_err(Fail::from)?;
    Ok(())
}

/// Write a concise, idempotent progress milestone entry to each bound general L-Chron project.
fn report_general_chron_progress(
    bindings: &Bindings,
    name: &str,
    items: &[CheckItem],
    skip_pids: &[String],
) -> Result<Vec<String>, Fail> {
    let projects = bindings.projects_for_app("pc", name).map_err(Fail::from)?;
    if projects.is_empty() {
        return Ok(vec![]);
    }
    let done = items.iter().filter(|i| i.done).count();
    let total = items.len();
    let done_names: Vec<&str> = items.iter().filter(|i| i.done).map(|i| i.text.as_str()).take(3).collect();
    let day: NaiveDate = today().parse().unwrap_or_default();
    let mut updated = Vec::new();

    for p in projects {
        if skip_pids.iter().any(|x| x == &p.id) {
            updated.push(p.id);
            continue;
        }
        let rec = bindings
            .get(&p.id)
            .ok()
            .and_then(|b| b.apps.into_iter().find(|a| a.app == "pc" && a.key == name));
        let title = rec.as_ref().map(|a| a.title.as_str()).unwrap_or(name);
        let url = rec
            .as_ref()
            .map(|a| a.url.clone())
            .unwrap_or_else(|| format!("lore-pc://open?name={}", encode(name)));
        let suffix = if done_names.is_empty() {
            String::new()
        } else {
            format!("（{}）", done_names.join("、"))
        };
        let text = format!("【L-Paper】{title} · 完成 {done}/{total} 節{suffix}");
        bindings
            .report_app_progress(&p.id, "pc", &text, vec![url], vec!["paper".into()], day)
            .map_err(Fail::from)?;
        updated.push(p.id);
    }
    Ok(updated)
}

#[derive(Deserialize)]
struct ChronQuery {
    #[serde(default)]
    name: Option<String>,
}

async fn chron_projects(Extension(at): Extension<At>, Query(q): Query<ChronQuery>) -> R {
    blocking(move || {
        let r = at.open()?;
        let bindings = open_bindings(r.store())?;
        let name = q.name.as_deref().map(str::trim).filter(|n| !n.is_empty());
        let mut list = Vec::new();
        for (p, view) in bindings.list_projects_with_bindings().map_err(Fail::from)? {
            let is_research = p.tags.iter().any(|t| t == lore_chron::research::TAG);
            let bound = name
                .map(|n| view.apps.iter().any(|a| a.app == "pc" && a.key == n))
                .unwrap_or(false);
            list.push(json!({
                "id": p.id,
                "name": p.name,
                "description": p.description,
                "tags": p.tags,
                "is_research": is_research,
                "bound": bound,
            }));
        }
        Ok(Json(json!({ "projects": list })))
    })
    .await
}

async fn chron_bind(State(s): State<Shared>, Extension(at): Extension<At>, UrlPath(pid): UrlPath<String>, Json(b): Json<Value>) -> R {
    let name = b["name"].as_str().unwrap_or_default().trim().to_string();
    validate_portable_key(&name)?;
    let key_path = main_of(&s, &name).await.ok();
    let title = b["title"].as_str().map(str::trim).filter(|t| !t.is_empty()).unwrap_or(&name).to_string();
    blocking(move || {
        let r = at.open()?;
        let bindings = open_bindings(r.store())?;
        let added: NaiveDate = today().parse().unwrap_or_default();
        let rec = upsert_paper_binding(&bindings, &pid, &name, &title, added)?;
        // If this project is also a kind:research project and we have the paper path, keep Research::link in sync.
        if let (Some(key), Ok(view)) = (key_path, r.view(&pid)) {
            let existing: Vec<Link> = view.stages.into_iter().filter(|st| st.stage == Stage::Paper).flat_map(|st| st.links).collect();
            let display = disambiguate_paper_title(&existing, &key, &title, &name, added);
            let url = format!("lore-pc://open?path={}", encode(&key));
            let _ = r.link(&pid, Link { app: "pc".into(), key, title: display, stage: Stage::Paper, url, added });
        }
        Ok(Json(json!({ "ok": true, "project_id": pid, "binding": rec })))
    })
    .await
}

async fn chron_unbind(Extension(at): Extension<At>, UrlPath(pid): UrlPath<String>, Query(q): Query<ChronQuery>) -> R {
    let name = q.name.unwrap_or_default().trim().to_string();
    validate_portable_key(&name)?;
    blocking(move || {
        let r = at.open()?;
        let bindings = open_bindings(r.store())?;
        remove_paper_binding(&bindings, &pid, &name)?;
        Ok(Json(json!({ "ok": true, "project_id": pid })))
    })
    .await
}

async fn chron_progress(State(s): State<Shared>, Extension(at): Extension<At>, Json(b): Json<Value>) -> R {
    progress(State(s), Extension(at), Json(b)).await
}

/// `YYYY-MM-DD`, local time.
fn today() -> String {
    lore_know::types::now().chars().take(10).collect()
}

fn plain(tex: &str) -> String {
    to_plain(tex, &PlainOpts { keep_math: true, labels: None }).trim().to_string()
}

/// The checklist of a .tex document: the abstract, then its chapters (its sections when it has no
/// chapter), `\input` files read in place and comments left out.
fn sections(path: &Path) -> Result<Vec<CheckItem>, Fail> {
    if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("tex")) {
        return Err(Fail(StatusCode::UNPROCESSABLE_ENTITY, "只看得懂 .tex 檔的章節".into()));
    }
    let unread = || Fail(StatusCode::NOT_FOUND, "讀不到這個檔案".into());
    let (Some(dir), Some(name)) = (path.parent().filter(|_| path.is_absolute()), path.file_name().and_then(|n| n.to_str())) else {
        return Err(unread());
    };
    let doc = LatexProject::open_main(dir, name).map_err(|_| unread())?;
    let text = doc.text.as_str();
    let mut body = text.find("\\begin{document}").map_or(text, |i| &text[i + "\\begin{document}".len()..]);
    let ends = ["appendix", "backmatter", "bmhead"].iter().filter_map(|c| find_command(body, c, 0).map(|x| x.0));
    let ends = ends.chain(["\\begin{appendices}", "\\end{document}"].iter().filter_map(|m| body.rfind(m)));
    body = &body[..ends.min().unwrap_or(body.len())];

    let mut items = vec![];
    let summary = next_env(text, 0, &|n| n == "abstract")
        .map(|e| e.body(text))
        .or_else(|| find_command(text, "abstract", 0).and_then(|(_, after, _)| group_text(text, skip_optionals(text, after))).map(|g| g.0));
    if let Some(a) = summary {
        items.push(CheckItem { text: "Abstract".into(), done: written(a) });
    }
    let level = if find_command(body, "chapter", 0).is_some() { "chapter" } else { "section" };
    let mut heads = vec![];
    let mut at = 0;
    while let Some((start, after, _)) = find_command(body, level, at) {
        let q = skip_optionals(body, after);
        match group_text(body, q) {
            Some((title, end)) => {
                heads.push((start, end, plain(title)));
                at = end;
            }
            None => at = after,
        }
    }
    for (i, (_, from, title)) in heads.iter().enumerate() {
        let chunk = &body[*from..heads.get(i + 1).map_or(body.len(), |h| h.0)];
        let low = title.to_lowercase();
        let skipped = ["acknowledg", "appendix", "appendices", "致謝", "誌謝", "參考文獻", "附錄"].iter().any(|x| low.starts_with(x))
            || matches!(low.as_str(), "references" | "bibliography")
            || (low == "abstract" && summary.is_some());
        if !skipped {
            items.push(CheckItem { text: title.clone(), done: written(chunk) && !placeholder(title) });
        }
    }
    Ok(items)
}

/// Running text (headings, floats and formulas are none) and no placeholder.
fn written(tex: &str) -> bool {
    if placeholder(tex) {
        return false;
    }
    let mut t = tex.to_string();
    for (cmd, args) in [("subsection", 1), ("subsubsection", 1), ("paragraph", 1), ("subparagraph", 1), ("section", 1), ("addcontentsline", 3)] {
        t = remove_command(&t, cmd, args);
    }
    to_plain(&t, &PlainOpts { keep_math: false, labels: None }).chars().any(char::is_alphabetic)
}

/// `TODO`, `TBD` or `\todo{` as a word of its own, any case, or a result still to come (`\pending`).
fn placeholder(tex: &str) -> bool {
    tex.contains("\\pending") || tex.split(|c: char| !c.is_ascii_alphanumeric()).any(|w| w.eq_ignore_ascii_case("todo") || w.eq_ignore_ascii_case("tbd"))
}

/// The written book joins its research: the link in 文獻 and its chapters as the stage's checklist.
/// `Some` = why it did not, for the job's warnings.
pub(crate) fn link_book(data: Option<&Path>, pid: &str, book: &Path, title: &str) -> Option<String> {
    let join = || -> Result<(), String> {
        let r = Research::at(data.ok_or("找不到 L-Chron 的資料夾")?).map_err(|e| e.to_string())?;
        let main: PathBuf = pc_core::open::main_file(book);
        let key = main.to_string_lossy().to_string();
        let url = format!("lore-pc://open?path={}", encode(&key));
        let day = today();
        let link = Link { app: "pc".into(), key, title: title.into(), stage: Stage::Literature, url: url.clone(), added: day.parse().unwrap_or_default() };
        r.link(pid, link).map_err(|e| e.to_string())?;
        let items: Vec<CheckItem> = pc_core::open::sections(book).iter().map(|s| CheckItem { text: plain(&s.title), done: true }).collect();
        let report = Report { app: "pc".into(), text: format!("寫好 review：{title}"), refs: vec![url], items: (!items.is_empty()).then_some(items), pct: None };
        r.report(pid, Stage::Literature, &report, day.parse().unwrap_or_default()).map_err(|e| e.to_string())?;
        Ok(())
    };
    join().err().map(|e| format!("這本書沒有連到研究：{e}"))
}

fn encode(s: &str) -> String {
    s.bytes().map(|b| if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') { (b as char).to_string() } else { format!("%{b:02X}") }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use lore_chron::research::Pick;

    #[test]
    fn picks_are_split_by_citations_in_a_stable_order() {
        let p = |n: u8, citations: Option<u64>, copy: bool| Lit { id: format!("i{n}"), title: format!("P{n}"), citations, pick: Pick::Picked, reader: copy.then(|| format!("{n:064x}")), ..Default::default() };
        let mut list = vec![p(1, None, true), p(2, Some(5), true), p(3, Some(5), true), p(4, None, true), p(5, Some(9), true), p(6, Some(0), true), p(7, Some(99), false)];
        list.push(Lit { pick: Pick::Found, ..p(8, Some(100), true) });
        list.push(Lit { reader: Some("x".into()), ..p(9, None, false) });
        let (starts, library, missing) = split(list);
        let titles = |v: &[Start]| v.iter().map(|s| s.title.clone()).collect::<Vec<_>>();
        assert_eq!(titles(&starts), ["P5", "P2", "P3", "P1", "P4"]);
        assert_eq!(titles(&library), ["P6"]);
        assert_eq!(missing.iter().map(|m| m["id"].as_str().unwrap()).collect::<Vec<_>>(), ["i7", "i9"]);
        assert!(split(vec![]).0.is_empty());
    }

    fn read(files: &[(&str, &str)]) -> Vec<(String, bool)> {
        let d = tempfile::tempdir().unwrap();
        for (name, text) in files {
            std::fs::write(d.path().join(name), text).unwrap();
        }
        let items = sections(&d.path().join(files[0].0)).map_err(|e| e.1).unwrap();
        items.into_iter().map(|i| (i.text, i.done)).collect()
    }

    fn want(v: &[(&str, bool)]) -> Vec<(String, bool)> {
        v.iter().map(|(t, d)| (t.to_string(), *d)).collect()
    }

    #[test]
    fn chapters_and_inputs_are_read() {
        let main = "\\documentclass{book}\n\\begin{document}\n\\chapter{One}\n\\input{one}\n\\chapter[short]{Two \\& three}\\label{c2}\n\\section{Only a heading}\n\\begin{figure}\\caption{A caption}\\end{figure}\n\\begin{equation}x = y\\end{equation}\n\\chapter{Three}\n這一章寫好了。\n\\chapter{Four}\nText.\\todo[inline]{check}\n\\chapter*{References}\n\\end{document}\n";
        assert_eq!(read(&[("main.tex", main), ("one.tex", "\\section{Part}\nRunning text, todos included.\n")]), want(&[("One", true), ("Two & three", false), ("Three", true), ("Four", false)]));
        let sn = "\\begin{document}\n\\abstract{tbd}\n\\section{A}\nText.\n\\backmatter\n\\section*{Declarations}\nNone.\n\\end{document}";
        assert_eq!(read(&[("main.tex", sn)]), want(&[("Abstract", false), ("A", true)]));
    }

    #[test]
    fn what_cannot_be_read_is_an_error() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("a.docx"), "x").unwrap();
        let code = |p: &Path| sections(p).err().map(|e| e.0);
        assert_eq!(code(&d.path().join("a.docx")), Some(StatusCode::UNPROCESSABLE_ENTITY));
        assert_eq!(code(&d.path().join("none.tex")), Some(StatusCode::NOT_FOUND));
        assert_eq!(code(Path::new("main.tex")), Some(StatusCode::NOT_FOUND));
    }

    #[test]
    fn a_book_without_a_data_folder_says_so() {
        assert!(link_book(None, "p_1", Path::new("/tmp/book"), "t").is_some_and(|w| w.contains("沒有連到研究")));
        assert_eq!(encode("/a b/é.tex"), "%2Fa%20b%2F%C3%A9.tex");
    }

    #[test]
    fn general_chron_bindings_reject_local_paths_and_report_concise_progress() {
        let dir = tempfile::tempdir().unwrap();
        let chron_dir = dir.path().join("chron");
        let bindings = Bindings::at(&chron_dir, dir.path().join("local-bindings.json")).unwrap();
        let store = bindings.store();
        let pid = lore_chron::ids::new(lore_chron::ids::PROJECT);
        let day = NaiveDate::from_ymd_opt(2026, 12, 29).unwrap();
        store
            .put_project(&lore_chron::types::Project {
                id: pid.clone(),
                name: "一般寫作專案".into(),
                description: String::new(),
                tags: vec![],
                created: day,
                archived: false,
                order: 0,
                anchors: vec![],
                layout: None,
                starter: None,
                intake: None,
            })
            .unwrap();

        // Machine-local paths must never be written into bindings.json.
        assert!(upsert_paper_binding(&bindings, &pid, "/Users/ellrin/paper/main.tex", "My Paper", day).is_err());

        // Portable logical paper name succeeds and records distinguishing subtitle (N-017).
        let rec = upsert_paper_binding(&bindings, &pid, "seg-draft-v2", "Boundary Segmentation", day).map_err(|f| f.1).unwrap();
        assert_eq!(rec.subtitle.as_deref(), Some("seg-draft-v2"));
        assert!(!rec.url.contains("/Users/"));

        // Duplicate paper titles in Research::link get disambiguated (N-017).
        let first = Link { app: "pc".into(), key: "/a/main.tex".into(), title: "Boundary Segmentation".into(), stage: Stage::Paper, url: "lore-pc://open?path=a".into(), added: day };
        assert_eq!(disambiguate_paper_title(&[], "/a/main.tex", "Boundary Segmentation", "v1", day), "Boundary Segmentation");
        assert_eq!(disambiguate_paper_title(&[first], "/b/main.tex", "Boundary Segmentation", "seg-draft-v2", day), "Boundary Segmentation · seg-draft-v2");

        // Progress report writes an idempotent concise entry to the bound general project.
        let items = vec![
            CheckItem { text: "Abstract".into(), done: true },
            CheckItem { text: "Introduction".into(), done: true },
            CheckItem { text: "Method".into(), done: false },
        ];
        let pids = report_general_chron_progress(&bindings, "seg-draft-v2", &items, &[]).map_err(|f| f.1).unwrap();
        assert_eq!(pids, vec![pid.clone()]);
        let today_d: NaiveDate = today().parse().unwrap_or_default();
        let entries = store.entries(&pid, today_d, today_d).unwrap();
        assert_eq!(entries.len(), 1);
        assert!(entries[0].text.contains("完成 2/3 節"));
        assert_eq!(entries[0].origin, lore_chron::types::Origin::App);

        // Second report on the same day updates idempotently (still 1 entry).
        report_general_chron_progress(&bindings, "seg-draft-v2", &items, &[]).map_err(|f| f.1).unwrap();
        assert_eq!(store.entries(&pid, today_d, today_d).unwrap().len(), 1);

        // Unbind removes it cleanly.
        remove_paper_binding(&bindings, &pid, "seg-draft-v2").map_err(|f| f.1).unwrap();
        assert!(bindings.projects_for_app("pc", "seg-draft-v2").unwrap().is_empty());
    }
}
