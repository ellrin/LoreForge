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

use axum::extract::{Path as UrlPath, State};
use axum::http::StatusCode;
use axum::routing::post;
use axum::{Extension, Json, Router};
use lore_chron::CheckItem;
use lore_chron::research::{Link, Lit, Report, Research, Stage};
use lore_chron::research_http::{At, Fail};
use lore_docsrc::latex::scan::{find_command, group_text, next_env, remove_command, skip_optionals};
use lore_docsrc::latex::{LatexProject, PlainOpts, to_plain};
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

async fn paper(State(s): State<Shared>, Extension(at): Extension<At>, UrlPath(pid): UrlPath<String>, Json(b): Json<Value>) -> R {
    let name = b["name"].as_str().unwrap_or_default().to_string();
    let key = main_of(&s, &name).await?;
    let title = b["title"].as_str().map(str::trim).filter(|t| !t.is_empty()).unwrap_or(&name).to_string();
    blocking(move || {
        let url = format!("lore-pc://open?path={}", encode(&key));
        let link = Link { app: "pc".into(), key, title, stage: Stage::Paper, url, added: today().parse().unwrap_or_default() };
        Ok(Json(serde_json::to_value(at.open()?.link(&pid, link)?).unwrap_or_default()))
    })
    .await
}

async fn progress(State(s): State<Shared>, Extension(at): Extension<At>, Json(b): Json<Value>) -> R {
    let key = match (b["key"].as_str(), b["name"].as_str()) {
        (Some(k), _) if !k.is_empty() => k.to_string(),
        (_, Some(n)) if !n.is_empty() => main_of(&s, n).await?,
        _ => return Err(Fail(StatusCode::BAD_REQUEST, "要有文件的路徑 key".into())),
    };
    blocking(move || {
        let key = key.as_str();
        // read first: a file that is not there is an error whatever it belongs to
        let items = sections(Path::new(key))?;
        let r = at.open()?;
        let pids = r.of("pc", key)?;
        if pids.is_empty() {
            return Ok(Json(json!({ "research": [], "items": [] })));
        }
        if !items.is_empty() {
            for pid in &pids {
                let stages = r.view(pid)?.stages;
                for s in stages.iter().filter(|s| s.links.iter().any(|l| l.app == "pc" && l.key == key)) {
                    r.report(pid, s.stage, &Report { app: "pc".into(), items: Some(items.clone()), ..Default::default() }, today().parse().unwrap_or_default())?;
                }
            }
        }
        Ok(Json(json!({ "research": pids, "items": items })))
    })
    .await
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
}
