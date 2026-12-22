//! The 寫書 job on lore-jobs (docs/book.md §流程):
//! `source → terms → plan → research → review → write → check`. Every stage reads what it needs
//! from the earlier checkpoints in the job folder, so any one can be redone alone.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use lore_jobs::{Job, Pipeline, StageCx, StageError, StageFuture, StageSpec, status};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use super::Deps;
use super::model::{Ask, TASK_PLAN, TASK_SUGGEST};
use super::plan::{self, Plan, Teach};
use super::research::{self, Research};
use super::source::{self, Extras, Material, Sources};
use super::write::{self, WriteOut};

pub const STAGES: &[StageSpec] = &[
    StageSpec { id: "source", label: "讀論文", model: false, wait: false },
    StageSpec { id: "terms", label: "名詞", model: false, wait: false },
    StageSpec { id: "plan", label: "大綱", model: true, wait: false },
    StageSpec { id: "research", label: "找資料", model: false, wait: false },
    StageSpec { id: "review", label: "微調", model: false, wait: true },
    StageSpec { id: "write", label: "撰寫", model: true, wait: false },
    StageSpec { id: "check", label: "檢查", model: false, wait: false },
];

/// `job.json` → `params`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Params {
    /// Jobs made before the start panel: the one L-Reader paper (see [`Params::starts`]).
    pub sha: String,
    /// The starting points (docs/book.md §統一入口). Paths stay in the job's cache.
    pub sources: Vec<super::setup::Start>,
    /// Terms the author typed.
    pub keywords: Vec<String>,
    /// L-Brain card ids the author chose.
    pub cards: Vec<String>,
    /// notes · review1 · review2 (empty = notes)
    pub format: String,
    /// Make a knowledge card for every term a written chapter taught that has none.
    pub make_cards: bool,
    /// A new book's title ("" = the planner names it).
    pub title: String,
    /// `new` or the opened.toml id of a book.
    pub book: String,
    /// The existing book's folder (resolved when the job was made).
    pub book_path: Option<PathBuf>,
    /// Where a new book goes.
    pub folder: Option<PathBuf>,
    pub length: String,
    pub lang: String,
    /// `b5` · `a4` (a new book; the review window can change it).
    pub page: String,
    pub engine: Option<String>,
    pub extras: Extras,
    /// The piece of research the book is for.
    pub research: Option<String>,
    /// That research's files (L-Chron's data folder), resolved when the job was made.
    pub research_data: Option<PathBuf>,
    /// L-Reader papers the chapters may cite (`Setup::library`).
    pub library: Vec<super::setup::Start>,
}

impl Params {
    /// The starting points, an older job's `sha` read as one L-Reader paper.
    pub fn starts(&self) -> Vec<super::setup::Start> {
        if self.sources.is_empty() && !self.sha.is_empty() {
            return vec![super::setup::Start { kind: "lr".into(), sha: self.sha.clone(), ..Default::default() }];
        }
        self.sources.clone()
    }

    pub fn format(&self) -> &str {
        if self.format.is_empty() { "notes" } else { &self.format }
    }

    /// The job's params from a checked setup (`book_path` / `folder` resolved by the caller).
    pub fn from_setup(s: &super::setup::Setup, book_path: Option<PathBuf>, folder: Option<PathBuf>) -> Params {
        let notes = s.format == "notes";
        Params {
            sha: String::new(),
            sources: s.sources.clone(),
            keywords: s.keywords.clone(),
            cards: s.cards.clone(),
            format: s.format.clone(),
            make_cards: s.make_cards,
            title: s.title.split_whitespace().collect::<Vec<_>>().join(" "),
            book: s.book.clone(),
            book_path,
            folder,
            length: s.length.clone(),
            lang: s.lang.clone(),
            page: if notes { s.page.clone() } else { String::new() },
            engine: s.engine.clone().filter(|e| matches!(e.as_str(), "local" | "subscription" | "api" | "claude")),
            extras: s.extras.clone(),
            research: s.research.clone(),
            research_data: None,
            library: s.library.clone(),
        }
    }
}

pub struct BookJob {
    pub deps: Arc<Deps>,
}

fn params(cx: &StageCx) -> Result<Params, StageError> {
    serde_json::from_value(cx.params()).map_err(|e| StageError::new(400, format!("工作參數無法讀取：{e}")))
}

fn typed<T: DeserializeOwned>(cx: &StageCx, stage: &str) -> Result<T, StageError> {
    serde_json::from_value(cx.output(stage)?).map_err(|e| StageError::new(500, format!("「{stage}」的結果無法讀取：{e}")))
}

/// The `source` checkpoint (one material in older jobs).
fn sources(cx: &StageCx) -> Result<Sources, StageError> {
    Sources::from_value(cx.output("source")?).map_err(|e| StageError::new(500, format!("「source」的結果無法讀取：{e}")))
}

/// One file of the source stage, done (`source.files.json`, keyed by the file's sha256).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct FileDone {
    material: Option<Material>,
    /// `not-paper` · `unreadable` (no material)
    why: String,
}

fn to_value(v: &impl Serialize) -> Result<Value, StageError> {
    serde_json::to_value(v).map_err(|e| StageError::new(500, e.to_string()))
}

fn join_err(e: tokio::task::JoinError) -> StageError {
    StageError::new(500, e.to_string())
}

/// `terms.json`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct TermsOut {
    pub terms: lore_learn::TermsResult,
    /// Not `known`: what the book explains.
    pub teach: Vec<Teach>,
    /// Term pairs (A needs B) from the L-Brain's prerequisite links.
    pub prereq: Vec<(String, String)>,
    /// Known terms (skipped).
    pub known: usize,
}

/// `plan.json`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct PlanOut {
    pub plan: Plan,
    pub suggestions: Vec<Value>,
    /// Terms to teach that no chapter took (shown in the review window).
    pub left_out: Vec<String>,
    pub engine: String,
}

/// `check.json`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct CheckOut {
    pub problems: Vec<Problem>,
    pub compiled: super::tools::Compiled,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Problem {
    /// notation · cite · figure · compile · chapter
    pub kind: String,
    pub message: String,
}

impl Pipeline for BookJob {
    fn stages(&self) -> &'static [StageSpec] {
        STAGES
    }

    fn run<'a>(&'a self, cx: &'a StageCx, stage: &'static str) -> StageFuture<'a> {
        Box::pin(async move {
            match stage {
                "source" => self.source(cx).await,
                "terms" => self.terms(cx).await,
                "plan" => self.plan(cx).await,
                "research" => self.research(cx).await,
                "write" => self.write(cx).await,
                "check" => self.check(cx).await,
                other => Err(StageError::new(500, format!("沒有這個階段：{other}"))),
            }
        })
    }

    fn decorate(&self, job: &Job, snap: &mut Map<String, Value>) {
        let p: Params = serde_json::from_value(job.meta().params).unwrap_or_default();
        let sources: Vec<Value> = p.starts().iter().map(|s| json!({ "kind": s.kind, "label": s.label() })).collect();
        snap.insert(
            "options".into(),
            json!({ "length": p.length, "lang": p.lang, "page": p.page, "book": p.book, "folder": p.folder, "format": p.format(), "make_cards": p.make_cards, "sources": sources, "keywords": p.keywords, "research": p.research }),
        );
        let research: Option<Research> = job.output("research").and_then(|v| serde_json::from_value(v).ok());
        if let Some(r) = &research {
            snap.insert("pending_imports".into(), r.pending_imports.len().into());
        }
        let st = job.status();
        if st == status::REVIEW {
            snap.insert("review".into(), review_view(job, research.as_ref()));
        }
        if st == status::DONE
            && let Some(w) = job.output("write").and_then(|v| serde_json::from_value::<WriteOut>(v).ok())
        {
            let mut c: CheckOut = job.output("check").and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default();
            // 待處理: the symbols two sources use for different things
            c.problems.extend(w.conflicts.iter().map(|m| Problem { kind: "notation".into(), message: m.clone() }));
            snap.insert("book".into(), w.book.clone().into());
            snap.insert(
                "result".into(),
                json!({
                    "book": w.book, "title": w.title, "new": w.new_book,
                    "chapters": w.chapters.iter().map(|c| json!({ "title": c.title, "figures": c.figures.len(), "tables": c.tables, "cites": c.cites, "problems": c.problems })).collect::<Vec<_>>(),
                    "notation": w.notation, "notes": w.notes.iter().chain(research.iter().flat_map(|r| r.notes.iter())).collect::<Vec<_>>(),
                    "cards": w.cards,
                    "problems": c.problems, "pdf": c.compiled.pdf, "pages": c.compiled.pages, "compiled": c.compiled.ok, "compileNote": c.compiled.skipped,
                }),
            );
        }
    }
}

/// The review window's material (docs/book.md `review`).
fn review_view(job: &Job, research: Option<&Research>) -> Value {
    let po: PlanOut = job.output("plan").and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default();
    let tr: TermsOut = job.output("terms").and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default();
    let state = |t: &str| tr.teach.iter().find(|x| x.term.eq_ignore_ascii_case(t)).map(|x| x.state.clone()).unwrap_or_else(|| "unknown".into());
    let chapters: Vec<Value> = po
        .plan
        .chapters
        .iter()
        .map(|c| {
            let sources = research.map(|r| r.for_chapter(&c.id).len()).unwrap_or(0);
            let found = research.and_then(|r| r.found.get(&c.id)).cloned().unwrap_or_default();
            json!({ "id": c.id, "title": c.title, "goal": c.goal, "depth": c.depth, "terms": c.terms.iter().map(|t| json!({ "term": t, "state": state(t) })).collect::<Vec<_>>(), "figures": c.figures.len(), "sources": sources, "found": found })
        })
        .collect();
    // 知識卡: how many the written chapters would make (terms with no card)
    let mut no_card: Vec<String> = vec![];
    for t in po.plan.chapters.iter().flat_map(|c| c.terms.iter()) {
        let k = lore_words::phrase_key(t);
        if tr.teach.iter().find(|x| x.term.eq_ignore_ascii_case(t)).is_none_or(|x| x.card.is_none()) && !no_card.contains(&k) {
            no_card.push(k);
        }
    }
    json!({
        "chapters": chapters,
        "prerequisites": tr.prereq,
        "cards": no_card.len(),
        "suggestions": po.suggestions,
        "leftOut": po.left_out,
        "notes": research.map(|r| r.notes.clone()).unwrap_or_default(),
        "license": research.and_then(|r| r.license.clone()),
    })
}

impl BookJob {
    async fn source(&self, cx: &StageCx) -> Result<Value, StageError> {
        let p = params(cx)?;
        let d = self.deps.clone();
        let starts = p.starts();
        let mut out = Sources::default();
        // L-Reader papers, as before (the first one carries the card's extras)
        let mut files: Vec<PathBuf> = vec![];
        let mut capped = false;
        for st in &starts {
            match st.kind.as_str() {
                "lr" => {
                    let k = out.materials.iter().filter(|m| m.kind == "lr").count();
                    let (sha, d2) = (st.sha.clone(), d.clone());
                    let (img, scratch) = (cx.dir().join("img"), d.cache.join("docsrc").join(&sha));
                    let extras = if k == 0 { p.extras.clone() } else { Extras::default() };
                    let prefix = if k == 0 { "fig".to_string() } else { format!("p{}fig", k + 1) };
                    let r = tokio::task::spawn_blocking(move || {
                        let r = d2.reader.as_ref().ok_or("找不到 L-Reader 的資料夾")?;
                        source::read_as(r, &sha, d2.extract.as_ref(), &scratch, &img, extras, &prefix)
                    })
                    .await
                    .map_err(join_err)?;
                    match r {
                        Ok(m) => out.materials.push(m),
                        // the only starting point: the job cannot go on
                        Err(e) if starts.len() == 1 && p.keywords.is_empty() && p.cards.is_empty() => return Err(StageError::new(422, e)),
                        Err(e) => out.notes.push(format!("{}：{e}", st.label())),
                    }
                }
                "file" => files.extend(st.path.clone()),
                "folder" => {
                    let Some(dir) = st.path.clone() else { continue };
                    let (found, more) = tokio::task::spawn_blocking(move || source::folder_pdfs(&dir, 4, 300)).await.map_err(join_err)?;
                    capped |= more;
                    for f in found {
                        if !files.contains(&f) {
                            files.push(f);
                        }
                    }
                }
                _ => {}
            }
        }
        // files: one at a time off the runtime, a checkpoint after each (a resumed job skips them)
        out.of = files.len();
        let progress_file = cx.dir().join("source.files.json");
        let mut done: BTreeMap<String, FileDone> = std::fs::read(&progress_file).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let (mut not_paper, mut unreadable) = (0, 0);
        cx.counts(json!({ "files": 0, "of": out.of, "skipped": 0 }));
        for f in &files {
            let f2 = f.clone();
            let Ok(Ok(sha)) = tokio::task::spawn_blocking(move || source::file_sha(&f2)).await else {
                unreadable += 1;
                out.files += 1;
                continue;
            };
            let entry = match done.get(&sha) {
                Some(x) => x.clone(),
                None => {
                    let shelf = self.shelf_paper(&sha).await;
                    let x = if shelf == Some(false) {
                        FileDone { material: None, why: "not-paper".into() }
                    } else {
                        let (f2, d2, scratch) = (f.clone(), d.clone(), d.cache.join("docsrc").join(&sha));
                        let name = super::setup::name_of(f);
                        match tokio::task::spawn_blocking(move || d2.extract.text(&f2, &scratch)).await.map_err(join_err)? {
                            Ok(cat) if shelf == Some(true) || source::paper_rule(&cat) => FileDone { material: Some(source::file_material(&cat, &name)), why: String::new() },
                            Ok(_) => FileDone { material: None, why: "not-paper".into() },
                            Err(_) => FileDone { material: None, why: "unreadable".into() },
                        }
                    };
                    done.insert(sha.clone(), x.clone());
                    let _ = lore_jobs::write_json(&progress_file, &done);
                    x
                }
            };
            out.files += 1;
            match entry.material {
                // the same paper twice (a file that is also in L-Reader, or in two folders): once
                Some(mut m) if !out.materials.iter().any(|x| x.sha == sha) => {
                    m.sha = sha.clone();
                    out.materials.push(m);
                }
                Some(_) => {}
                None if entry.why == "unreadable" => unreadable += 1,
                None => not_paper += 1,
            }
            out.skipped = not_paper + unreadable;
            cx.counts(json!({ "files": out.files, "of": out.of, "skipped": out.skipped }));
        }
        if not_paper > 0 {
            out.notes.push(format!("{not_paper} 份檔案不是論文，沒有讀"));
        }
        if unreadable > 0 {
            out.notes.push(format!("{unreadable} 份檔案讀不出文字"));
        }
        if capped {
            out.notes.push("資料夾裡的 PDF 太多：只讀了前 300 份".into());
        }
        if out.materials.is_empty() && p.keywords.is_empty() && p.cards.is_empty() {
            return Err(StageError::new(422, out.notes.first().cloned().unwrap_or_else(|| "沒有可以讀的論文".into())));
        }
        let title = out.materials.first().map(|m| if m.title.is_empty() { m.label.clone() } else { m.title.clone() }).unwrap_or_else(|| p.keywords.join(", "));
        cx.title(&title);
        let ms = &out.materials;
        cx.counts(json!({
            "papers": ms.len(), "sections": ms.iter().map(|m| m.sections.len()).sum::<usize>(), "fig": ms.iter().map(|m| m.figures.len()).sum::<usize>(),
            "refs": ms.iter().map(|m| m.refs).sum::<usize>(), "questions": out.questions().len(), "read": ms.iter().map(|m| m.understood.len()).sum::<usize>(),
            "files": out.files, "of": out.of, "skipped": out.skipped,
        }));
        to_value(&out)
    }

    /// L-Shelf's word on a file (its item id is the file's sha256): `cloud_ok` while it runs and
    /// knows the file; `None` otherwise (the paper rule decides).
    async fn shelf_paper(&self, sha: &str) -> Option<bool> {
        let url = self.deps.app_url("ls")?;
        let r = self.deps.http.send(lore_research::http::Request::get(format!("{url}/api/files/{sha}"))).await.ok()?;
        if r.status != 200 {
            return None;
        }
        serde_json::from_slice::<Value>(&r.body).ok()?["cloud_ok"].as_bool()
    }

    async fn terms(&self, cx: &StageCx) -> Result<Value, StageError> {
        let p = params(cx)?;
        let src = sources(cx)?;
        let d = self.deps.clone();
        let out = tokio::task::spawn_blocking(move || terms_of(&d, &src, &p)).await.map_err(join_err)?;
        cx.counts(json!({ "terms": out.terms.total, "teach": out.teach.len(), "known": out.known }));
        to_value(&out)
    }

    async fn plan(&self, cx: &StageCx) -> Result<Value, StageError> {
        let p = params(cx)?;
        let m = sources(cx)?;
        let tr: TermsOut = typed(cx, "terms")?;
        if tr.teach.is_empty() {
            return Err(StageError::new(422, "這些名詞你都記得了，沒有要寫的"));
        }
        let existing: Vec<String> = p.book_path.as_ref().map(|b| pc_core::open::sections(b).into_iter().map(|s| s.title).collect()).unwrap_or_default();
        // a paper figure is only offered once research knows the licence; the plan may name one, write checks again
        let (system, user) = plan::prompt(&m, &tr.teach, &tr.prereq, &existing, &p.length, &p.lang, true);
        let on = |n: u64| cx.chars(n);
        let (v, engine) = self.deps.model.json(Ask { task: TASK_PLAN, system, user, schema: plan::schema(), max_tokens: 8000, engine: p.engine.as_deref() }, &on).await?;
        let mut pl = plan::clean(&v, &m, true);
        pl.chapters = plan::order(pl.chapters, &tr.prereq);
        if pl.chapters.is_empty() {
            return Err(StageError::new(502, "模型的大綱沒有章節"));
        }
        let taken: Vec<String> = pl.chapters.iter().flat_map(|c| c.terms.iter().map(|t| t.to_lowercase())).collect();
        let left_out: Vec<String> = tr.teach.iter().filter(|t| !taken.contains(&t.term.to_lowercase())).map(|t| t.term.clone()).collect();
        // 建議: best effort, the characters keep counting
        let base = cx.job.meta().stages.get("plan").and_then(|s| s.chars).unwrap_or(0);
        let on2 = |n: u64| cx.chars(base + n);
        let (ss, us) = plan::suggest_prompt(&pl, &tr.teach, &p.lang);
        let suggestions = match self.deps.model.json(Ask { task: TASK_SUGGEST, system: ss, user: us, schema: plan::suggest_schema(), max_tokens: 3000, engine: p.engine.as_deref() }, &on2).await {
            Ok((v, _)) => plan::clean_suggestions(&v, &pl),
            Err(_) => vec![],
        };
        cx.counts(json!({ "chapters": pl.chapters.len(), "suggestions": suggestions.len() }));
        to_value(&PlanOut { plan: pl, suggestions, left_out, engine })
    }

    async fn research(&self, cx: &StageCx) -> Result<Value, StageError> {
        let m = sources(cx)?;
        let po: PlanOut = typed(cx, "plan")?;
        let d = self.deps.clone();
        let spaces = d.kb_spaces.clone();
        let cards = tokio::task::spawn_blocking(move || crate::kb::load_cards(&spaces)).await.map_err(join_err)?;
        let env = research::Env {
            http: d.http.clone(),
            cfg: d.research.clone(),
            reader: d.reader.as_ref(),
            kb_cards: cards,
            reader_url: &d.reader_url,
            pdf_dir: cx.dir().join("pdf"),
            web: d.web,
            library: params(cx)?.library,
        };
        let counter = cx.counter();
        let mut r = research::research(&m, &po.plan, env, &counter).await;
        // 追一層: the found papers' terms, once (no second search)
        let p = params(cx)?;
        let tr: TermsOut = typed(cx, "terms")?;
        let taught: Vec<String> = po.plan.chapters.iter().flat_map(|c| c.terms.iter().cloned()).chain(tr.teach.iter().map(|t| t.term.clone())).chain(p.keywords.iter().cloned()).chain(written_terms(p.book_path.as_deref())).collect();
        let (d2, r2) = (d.clone(), r.clone());
        r.found = tokio::task::spawn_blocking(move || {
            let kb = lore_learn::load_names(&d2.kb_spaces, &d2.member);
            research::found_terms(&r2, &kb, &d2.filters, &taught, 8)
        })
        .await
        .map_err(join_err)?;
        cx.counts(json!({ "cards": r.cards.len(), "sources": r.sources.len(), "imported": r.imported, "pending": r.pending_imports.len(), "offline": r.offline, "found": r.found.values().map(Vec::len).sum::<usize>() }));
        to_value(&r)
    }

    async fn write(&self, cx: &StageCx) -> Result<Value, StageError> {
        let p = params(cx)?;
        let m = sources(cx)?;
        let po: PlanOut = typed(cx, "plan")?;
        let tr: TermsOut = typed(cx, "terms")?;
        let r: Research = typed(cx, "research")?;
        let review = cx.output("review").unwrap_or(json!({ "skipped": true }));
        let mut pl = plan::apply_review(&po.plan, &review);
        // a paper's figures only when its licence allows reuse; otherwise a figure of numbers the
        // paper states can still be redrawn as a plot (cited), a diagram is explained in words
        {
            for c in &mut pl.chapters {
                for f in c.figures.iter_mut().filter(|f| f.kind == "paper" && !write::paper_src(&m, &r, &f.paper_fig).is_some_and(|s| write::may_reuse(&r, s))) {
                    f.kind = "plot".into();
                    f.idea = format!("redraw with lore-plot only if the paper's figure shows numbers it states (cite them; skip it if it is a diagram): {}", f.idea);
                    f.paper_fig.clear();
                }
            }
        }
        // only what the write stage can make (an older plan may name other kinds)
        for c in &mut pl.chapters {
            c.figures.retain(|f| matches!(f.kind.as_str(), "plot" | "paper"));
        }
        if pl.chapters.is_empty() {
            return Err(StageError::new(422, "沒有要寫的章節"));
        }
        let d = self.deps.clone();
        let global = d.global();
        let on = |n: u64| cx.chars(n);
        let counter = cx.counter();
        // 知識卡: the job's choice, which the review window may switch
        let make_cards = review["make_cards"].as_bool().unwrap_or(p.make_cards);
        let sink = make_cards.then(|| super::cards::Sink { spaces: d.kb_spaces.clone(), member: d.member.clone(), kb_url: d.app_url("kb"), http: d.http.clone() });
        let ctx = write::Ctx {
            cards: sink.as_ref(),
            model: d.model.as_ref(),
            tools: d.tools.as_ref(),
            ws: d.workspace.as_deref(),
            global: &global,
            plot_styles: &d.plot_styles,
            engine: p.engine.as_deref(),
            length: &p.length,
            lang: &p.lang,
            job_dir: cx.dir(),
            on_chars: &on,
            progress: &counter,
        };
        let scratch = d.cache.join("template");
        let ws = d.workspace.clone();
        let format = p.format().to_string();
        let template = move || crate::books::template(ws.as_deref(), &scratch, &format);
        let target = write::Target {
            existing: p.book_path.as_deref(),
            folder: p.folder.as_deref(),
            template: &template,
            page: Some(p.page.as_str()).filter(|x| !x.is_empty() && p.format() == "notes"),
            books_file: &d.books_file,
            title: &p.title,
        };
        let mut out = write::write(&ctx, target, &m, &pl, &r, &tr.teach).await?;
        out.notes.extend(uncited(d.workspace.as_deref(), &r, std::path::Path::new(&out.book)).await);
        if let Some(pid) = p.research.clone() {
            let (data, book, title) = (p.research_data.clone(), PathBuf::from(&out.book), out.title.clone());
            out.notes.extend(tokio::task::spawn_blocking(move || crate::research::link_book(data.as_deref(), &pid, &book, &title)).await.map_err(join_err)?);
        }
        cx.title(&out.title);
        to_value(&out)
    }

    async fn check(&self, cx: &StageCx) -> Result<Value, StageError> {
        let w: WriteOut = typed(cx, "write")?;
        let book = PathBuf::from(&w.book);
        let d = self.deps.clone();
        let b2 = book.clone();
        let mut problems = tokio::task::spawn_blocking(move || check_files(&b2, &d.global())).await.map_err(join_err)?;
        for c in &w.chapters {
            for pr in &c.problems {
                problems.push(Problem { kind: "chapter".into(), message: format!("{}：{pr}", c.title) });
            }
        }
        cx.counts(json!({ "problems": problems.len() }));
        let compiled = self.deps.tools.compile(&book).await;
        for e in compiled.errors.iter().take(10) {
            problems.push(Problem { kind: "compile".into(), message: e.clone() });
        }
        for k in &compiled.undefined_refs {
            problems.push(Problem { kind: "compile".into(), message: format!("未定義的參照：{k}") });
        }
        cx.counts(json!({ "problems": problems.len(), "pages": compiled.pages }));
        to_value(&CheckOut { problems, compiled })
    }
}

/// The picked papers a chapter was offered that the written book cites nowhere.
async fn uncited(ws: Option<&std::path::Path>, r: &Research, book: &std::path::Path) -> Vec<String> {
    let picked = Research { sources: r.sources.iter().filter(|s| s.picked).cloned().collect(), ..Default::default() };
    if picked.sources.is_empty() {
        return vec![];
    }
    // the library may know a paper under another key than research did
    let keys = match write::file_sources(ws, &picked).await {
        Ok(k) => k,
        Err(e) => return vec![format!("挑的論文有沒有引用到，沒有檢查：{e}")],
    };
    let all: String = pc_core::open::source_files(book).iter().filter_map(|f| std::fs::read_to_string(f).ok()).collect::<Vec<_>>().join("\n");
    let cited = pc_core::bib::cited_keys(&all);
    picked.sources.iter().filter(|s| !cited.contains(keys.get(&s.key).unwrap_or(&s.key))).map(|s| format!("沒有章節引用：《{}》", s.record.title)).collect()
}

/// The terms stage (blocking: reads the L-Brain): every material's terms, the card's red terms,
/// the typed keywords and the chosen cards, against the knowledge base.
pub fn terms_of(d: &Deps, src: &Sources, p: &Params) -> TermsOut {
    let kb = lore_learn::load_names(&d.kb_spaces, &d.member);
    let items: Vec<(String, String)> = src.materials.iter().flat_map(|m| m.term_items()).collect();
    let mut tr = lore_learn::find_terms(&items, &kb, &d.filters);
    let key = |s: &str| lore_words::phrase_key(s);
    // what the author named himself is taught whatever the text counts (kept first below)
    let mut chosen: Vec<String> = vec![];
    // the card's red terms, the typed keywords: added when the text did not give them
    let extra: Vec<(String, usize, &str)> = p.extras.terms.iter().map(|x| (x.term.clone(), x.n.max(1), "reader")).chain(p.keywords.iter().map(|k| (k.clone(), 1, "keyword"))).collect();
    for (term, n, kind) in extra {
        let k = key(&term);
        if k.is_empty() {
            continue;
        }
        if kind == "keyword" {
            chosen.push(k.clone());
        }
        if let Some(t) = tr.terms.iter_mut().find(|t| t.key == k || t.forms.iter().any(|f| key(f) == k)) {
            if kind == "keyword" {
                chosen.push(key(&t.text));
            }
            continue;
        }
        let card = kb.iter().find(|n| key(&n.name) == k);
        let state = card.map(|c| c.state).unwrap_or(lore_learn::Familiar::Unknown);
        tr.terms.push(lore_learn::Term {
            key: card.map(|c| format!("card:{}", c.card)).unwrap_or(k),
            text: term.clone(),
            kind: kind.into(),
            short: None,
            card: card.map(|c| c.card.clone()),
            state,
            label: state.label().into(),
            count: n,
            at: vec![],
            forms: vec![term.clone()],
            understood: false,
        });
    }
    // the chosen cards: their titles
    for id in &p.cards {
        let Some(c) = kb.iter().find(|n| &n.card == id && n.name == n.title) else { continue };
        chosen.push(key(&c.title));
        if tr.terms.iter().any(|t| t.card.as_deref() == Some(id.as_str()) || key(&t.text) == key(&c.title)) {
            continue;
        }
        tr.terms.push(lore_learn::Term {
            key: format!("card:{id}"),
            text: c.title.clone(),
            kind: "card".into(),
            short: None,
            card: Some(id.clone()),
            state: c.state,
            label: c.state.label().into(),
            count: 1,
            at: vec![],
            forms: vec![c.title.clone()],
            understood: false,
        });
    }
    tr.total = tr.terms.len();
    tr.unfamiliar = tr.terms.iter().filter(|t| t.unfamiliar()).count();
    // explained already in this book (加進這本書: only new topics)
    let written: Vec<String> = written_terms(p.book_path.as_deref()).iter().map(|t| key(t)).collect();
    let known = tr.terms.iter().filter(|t| t.state == lore_learn::Familiar::Known).count();
    let mut teach: Vec<Teach> = tr
        .terms
        .iter()
        .filter(|t| t.state != lore_learn::Familiar::Known && !written.contains(&key(&t.text)))
        // citation fragments the PDF text leaves ("Chen et", "et al")
        .filter(|t| { let l = t.text.to_lowercase(); !(l.ends_with(" et") || l.contains(" et al") || l.ends_with(" al")) })
        .map(|t| Teach { term: t.text.clone(), state: if t.state == lore_learn::Familiar::Learning { "learning".into() } else { "unknown".into() }, n: t.count, card: t.card.clone() })
        .collect();
    let first = |t: &Teach| !chosen.contains(&key(&t.term));
    teach.sort_by(|a, b| first(a).cmp(&first(b)).then(b.n.cmp(&a.n)).then(a.term.cmp(&b.term)));
    teach.truncate(150);
    // prerequisite links between cards → between the terms they name
    let title_of: BTreeMap<&str, &str> = teach.iter().filter_map(|t| Some((t.card.as_deref()?, t.term.as_str()))).collect();
    let prereq = lore_learn::prerequisites(&d.kb_spaces)
        .into_iter()
        .filter_map(|(a, b)| Some((title_of.get(a.as_str())?.to_string(), title_of.get(b.as_str())?.to_string())))
        .collect();
    TermsOut { terms: tr, teach, prereq, known }
}

/// The terms a book already explains (its `\\term{…}`s).
pub fn written_terms(book: Option<&std::path::Path>) -> Vec<String> {
    book.map(|b| pc_core::open::source_files(b).iter().filter_map(|f| std::fs::read_to_string(f).ok()).flat_map(|t| t.match_indices("\\term{").map(|(i, _)| t[i + 6..].split('}').next().unwrap_or("").to_string()).collect::<Vec<_>>()).collect()).unwrap_or_default()
}

/// The registry's checks over the whole book, every `\cite` has an entry, every figure file is there.
pub fn check_files(book: &std::path::Path, global: &lore_notation::Notation) -> Vec<Problem> {
    let mut out = vec![];
    let rel = |p: &std::path::Path| p.strip_prefix(book).unwrap_or(p).to_string_lossy().replace('\\', "/");
    let files: Vec<(String, String)> = pc_core::open::source_files(book).iter().filter_map(|p| Some((rel(p), std::fs::read_to_string(p).ok()?))).collect();
    let doc = lore_notation::Notation::load(&pc_core::paper::app_dir(book).join("notation.json")).unwrap_or_default();
    let eff = lore_notation::Notation::effective(global, &doc);
    let report = lore_notation::check_document(lore_notation::Document::from_files(&files), &eff, &lore_notation::CheckOptions::default());
    for i in report.issues.iter().filter(|i| ["hardcoded_reference", "ref_undefined", "label_"].iter().any(|c| i.code.starts_with(c))) {
        out.push(Problem { kind: "notation".into(), message: i.message.clone() });
    }
    let main = files.first().map(|(_, t)| t.clone()).unwrap_or_default();
    let keys: Vec<String> = crate::bib_files(&main).iter().filter_map(|f| std::fs::read_to_string(book.join(f)).ok()).flat_map(|t| pc_core::bib::parse(&t).0.into_iter().map(|e| e.key)).collect();
    let all: String = files.iter().map(|(_, t)| t.as_str()).collect::<Vec<_>>().join("\n");
    for k in pc_core::bib::cited_keys(&all) {
        if !keys.contains(&k) {
            out.push(Problem { kind: "cite".into(), message: format!("引用沒有文獻條目：{k}") });
        }
    }
    let mut rest = all.as_str();
    while let Some(i) = rest.find("\\includegraphics") {
        rest = &rest[i + 16..];
        let Some(o) = rest.find('{') else { break };
        let Some(c) = rest[o..].find('}') else { break };
        let path = rest[o + 1..o + c].trim().to_string();
        let found = ["", ".pdf", ".png", ".jpg"].iter().any(|ext| book.join(format!("{path}{ext}")).is_file());
        if !found {
            out.push(Problem { kind: "figure".into(), message: format!("找不到圖檔：{path}") });
        }
        rest = &rest[o + c..];
    }
    out
}
