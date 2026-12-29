//! What L-Paper offers through L-Echo while it is in front (`lore_shell::focus`) and
//! Echo→Paper folder dispatch (`POST /api/papers/from-folder`):
//!
//! - `ask` (`Kind::Talk`, `typed = true`): 問這篇 — answers writing / structure / phrasing questions
//!   using the selected passage (or the current cursor paragraph / paper metadata) together with the
//!   author's writing profile & style rules, while keeping the L-Echo character's personality.
//! - `diction` (`Kind::Talk`): 用字檢查 — runs `pc_core::check_text` against the selected text or
//!   current paragraph and suggests concrete word-choice / academic-tone improvements.
//! - `polish` (`Kind::Mode`, `Needs::Selection`): 潤飾選段 — opens L-Echo's inline rewrite panel
//!   (or suggests concrete rewrites for read-only fields like title/abstract).
//! - `note` (`Kind::Talk`, `draft = true`): 記成筆記 — drafts a note/insight in L-Echo and saves it
//!   to `notes/` via `pc_core::notes` (guarded by `guard.rs` + global `notation` check) once confirmed.
//! - `rewrite` (`Kind::Talk`, `draft = true`, papers only): 改寫段落 — drafts a revised LaTeX
//!   paragraph in L-Echo and writes it back to the target section once confirmed, strictly running
//!   English prose through `guard.rs`, blocking on `notation::check` errors, and keeping `notation.tex` intact.
//! - `todeck` (`Kind::Mode`, `Needs::Doc`, papers only): 轉投影片 — opens L-Paper's 做成簡報 flow.
//!
//! Dispatch route (Echo `Shelf -> Paper`, reusing existing native primitives with zero rewrite):
//! - `POST /api/papers/from-folder`: opens an existing LaTeX paper folder in-place (`opened::register`)
//!   or imports a folder of experimental data/notes into a new or existing paper's `draft/records/`.
//!
//! The page reports `{doc: "paper:<name>" | "docx:<id>" | "txt:<id>" | "note:<id>", title, state}` (`LoreFocus`).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::{
    extract::State,
    http::StatusCode,
    response::IntoResponse,
    routing::post,
    Json, Router,
};
use lore_shell::focus::{Brief, BriefRequest, Function, Fut, Host, Kind, Needs, Refusal, TurnDone};
use pc_core::meta::{self, OutlineSection};
use pc_core::notes::{self, Edit as NoteEdit, Error as NoteError, Kind as NoteKind, NewNote};
use pc_core::paper;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::Shared;

const CONTEXT_CUT: usize = 3000;
const STYLE_CUT: usize = 2200;

const ASK_RULES: &str = "你正在協助作者在 L-Paper 撰寫或修改文稿。回答時保持你的角色口氣，簡明直接、有建設性；\
除非作者要求改寫成特定語言，否則解說用台灣繁體中文，建議的論文改寫句則使用原稿語言。\
不要憑空捏造實驗數據或未提供的文獻引用。";

const DICTION_RULES: &str = "你正在協助作者做 L-Paper 的學術用字與語氣檢查。根據附上的原文、規則檢查結果與作者寫作規範，\
挑出最需要調整的冗詞、口語、模糊表達或違反用字清單的地方，給出「原句／原詞 → 建議改法」與簡短理由。\
如果原文沒有明顯用字問題，直接說明即可，不要硬挑毛病。";

const REWRITE_RULES: &str = "你正在協助作者改寫 L-Paper 的 LaTeX 論文段落。請直接輸出可直接貼回論文的單一段落 LaTeX 原文，\
不要加前言、解釋、Markdown 程式碼區塊或額外標記。保留原稿語言、既有的 \\cite{}、\\ref{}、\\eqref{} 與數學符號巨集；\
切勿硬寫「Table 1」或「Figure 2」等純數字編號，也不要憑空捏造實驗數據或未定義的標籤。";

const NOTE_RULES: &str = "你正在協助作者將目前文稿的重點或討論整理成一則 L-Paper 筆記。\
第一行寫簡短標題（不要加 # 或「標題：」），第二行起寫精煉正文（台灣繁體中文，專有名詞或數學保留英文／LaTeX）。\
不要憑空捏造實驗數據或未定義的 \\ref{} 標籤。";

/// Echo→Paper dispatch routes.
pub(crate) fn routes() -> Router<Shared> {
    Router::new().route("/api/papers/from-folder", post(paper_from_folder))
}

/// L-Paper as a [`Host`].
pub struct PaperHost {
    shared: Shared,
}

impl PaperHost {
    pub fn new(shared: Shared) -> Arc<PaperHost> {
        Arc::new(PaperHost { shared })
    }
}

fn clip(s: &str, max: usize) -> String {
    let s = s.trim();
    if s.chars().count() <= max {
        s.to_string()
    } else {
        format!("{}…", s.chars().take(max).collect::<String>())
    }
}

fn functions_for(doc: &str) -> Vec<Function> {
    if doc.trim().is_empty() {
        return Vec::new();
    }
    let mut out = vec![
        Function {
            id: "ask".into(),
            label: "問這篇".into(),
            icon: "chat".into(),
            kind: Kind::Talk,
            needs: Needs::Doc,
            typed: true,
        },
        Function {
            id: "diction".into(),
            label: "用字檢查".into(),
            icon: "check".into(),
            kind: Kind::Talk,
            needs: Needs::Doc,
            typed: false,
        },
        Function {
            id: "polish".into(),
            label: "潤飾選段".into(),
            icon: "polish".into(),
            kind: Kind::Mode,
            needs: Needs::Selection,
            typed: false,
        },
        Function {
            id: "note".into(),
            label: "記成筆記".into(),
            icon: "notebook".into(),
            kind: Kind::Talk,
            needs: Needs::Doc,
            typed: false,
        },
    ];
    if doc.starts_with("paper:") {
        out.push(Function {
            id: "rewrite".into(),
            label: "改寫段落".into(),
            icon: "pen".into(),
            kind: Kind::Talk,
            needs: Needs::Doc,
            typed: false,
        });
        out.push(Function {
            id: "todeck".into(),
            label: "轉投影片".into(),
            icon: "layers".into(),
            kind: Kind::Mode,
            needs: Needs::Doc,
            typed: false,
        });
    }
    out
}

/// Resolve the active passage to inspect: selected text first, then the page's reported paragraph,
/// then the paper file on disk at `(si, pi)` if available.
async fn resolve_passage(s: &Shared, req: &BriefRequest) -> (String, String, String) {
    let doc_label = req
        .state
        .get("title")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|x| !x.is_empty())
        .map(String::from)
        .unwrap_or_else(|| {
            req.doc
                .split_once(':')
                .map(|(_, rest)| rest.to_string())
                .unwrap_or_else(|| req.doc.clone())
        });

    let section_state = req
        .state
        .get("section")
        .and_then(Value::as_str)
        .map(str::trim)
        .unwrap_or("")
        .to_string();

    if let Some(sel) = req.selection.as_ref().filter(|p| !p.text.trim().is_empty()) {
        let scope = if !sel.scope.trim().is_empty() {
            sel.scope.trim().to_string()
        } else {
            section_state
        };
        return (doc_label, scope, sel.text.trim().to_string());
    }

    if let Some(p) = req
        .state
        .get("paragraph")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|x| !x.is_empty())
    {
        return (doc_label, section_state, p.to_string());
    }

    if let Some(name) = req.doc.strip_prefix("paper:")
        && let Ok(dir) = crate::paper_dir(s, name).await
    {
        let sections = paper::load_paper(&dir);
        let si = req.state.get("si").and_then(Value::as_u64).map(|n| n as usize);
        let pi = req.state.get("pi").and_then(Value::as_u64).map(|n| n as usize);
        if let (Some(si), Some(pi)) = (si, pi)
            && let Some(sec) = sections.get(si)
            && let Some(para) = sec.paragraphs.get(pi)
            && !para.trim().is_empty()
        {
            return (doc_label, sec.title.clone(), para.trim().to_string());
        }
        // Fall back to the paper outline (section titles) so Echo still knows the manuscript structure.
        if !sections.is_empty() {
            let outline = sections
                .iter()
                .map(|sec| format!("- {}（{} 段）", sec.title, sec.paragraphs.len()))
                .collect::<Vec<_>>()
                .join("\n");
            return (doc_label, "章節大綱".into(), outline);
        }
    }

    (doc_label, section_state, String::new())
}

fn is_protected_tex(file: &str) -> bool {
    let norm = file.replace('\\', "/");
    norm == "notation.tex" || norm.ends_with("/notation.tex")
}

async fn brief_of(s: &Shared, req: BriefRequest) -> Result<Brief, Refusal> {
    if req.doc.trim().is_empty() {
        return Err((400, "目前沒有開啟中的文件".into()));
    }
    let (title, scope, passage) = resolve_passage(s, &req).await;
    let (ws, style_notes, vocab_lines, profile) = {
        let loaded = s.loaded.read().await;
        let ws = loaded.workspace.clone();
        let style_notes = ws
            .as_deref()
            .map(pc_core::draft::style_text)
            .unwrap_or_default();
        let vocab_lines = loaded
            .profile
            .as_ref()
            .map(|p| {
                p.vocabulary
                    .iter()
                    .filter(|v| v.source.is_empty() && !v.avoid.trim().is_empty())
                    .take(40)
                    .map(|v| {
                        if v.prefer.trim().is_empty() {
                            format!("- 避免「{}」", v.avoid.trim())
                        } else {
                            format!("- 避免「{}」→ 改用「{}」", v.avoid.trim(), v.prefer.trim())
                        }
                    })
                    .collect::<Vec<_>>()
                    .join("\n")
            })
            .unwrap_or_default();
        (ws, style_notes, vocab_lines, loaded.profile.clone())
    };

    let mut ctx = format!("〔文稿〕{title}\n");
    if !scope.is_empty() {
        ctx.push_str(&format!("〔位置〕{scope}\n"));
    }
    if !passage.is_empty() {
        let heading = if req.selection.as_ref().is_some_and(|p| !p.text.trim().is_empty()) {
            "選取文字"
        } else if scope == "章節大綱" {
            "論文結構"
        } else {
            "目前段落"
        };
        ctx.push_str(&format!("〔{heading}〕\n{}\n", clip(&passage, CONTEXT_CUT)));
    }
    if let Some(sel) = req.selection.as_ref()
        && !sel.context.trim().is_empty()
        && sel.context.trim() != passage
    {
        ctx.push_str(&format!("〔前後文〕\n{}\n", clip(&sel.context, 1200)));
    }

    match req.function.as_str() {
        "ask" => {
            let mut rules = ASK_RULES.to_string();
            if !style_notes.trim().is_empty() {
                rules.push_str("\n\n作者寫作規範（參考用）：\n");
                rules.push_str(&clip(&style_notes, STYLE_CUT));
            }
            if !vocab_lines.is_empty() {
                rules.push_str("\n\n作者常用詞偏好：\n");
                rules.push_str(&clip(&vocab_lines, 1000));
            }
            let message = if !req.question.trim().is_empty() {
                req.question.trim().to_string()
            } else if !passage.is_empty() {
                "請針對這段內容給我修改或寫作建議。".to_string()
            } else {
                return Err((400, "想問這篇文稿什麼？".into()));
            };
            Ok(Brief {
                rules,
                context: ctx,
                message,
                history: Vec::new(),
                persona: true,
                draft: false,
                draft_mark: String::new(),
                draft_record: Value::Null,
                record: json!({ "kind": "ask", "doc": req.doc }),
            })
        }
        "diction" => {
            if passage.is_empty() || scope == "章節大綱" {
                return Err((400, "請先點選一個段落或反白要檢查的文字".into()));
            }
            if let Some(prof) = profile.as_ref() {
                let canonical = pc_core::patterns::canonical_section(&scope);
                let mut findings: Vec<String> = Vec::new();
                for f in pc_core::check_text(
                    prof,
                    &passage,
                    Some(canonical.as_str()).filter(|x| !x.is_empty()),
                )
                .iter()
                .flat_map(|r| &r.findings)
                {
                    let line = format!("- {}", f.message);
                    if !findings.contains(&line) {
                        findings.push(line);
                    }
                }
                if !findings.is_empty() {
                    ctx.push_str(&format!("\n〔規則自動檢查結果〕\n{}\n", findings.join("\n")));
                }
            }
            let mut rules = DICTION_RULES.to_string();
            if !vocab_lines.is_empty() {
                rules.push_str("\n\n作者用字偏好：\n");
                rules.push_str(&clip(&vocab_lines, 1200));
            }
            if !style_notes.trim().is_empty() {
                rules.push_str("\n\n作者寫作規範：\n");
                rules.push_str(&clip(&style_notes, 1600));
            }
            let message = if req.question.trim().is_empty() {
                "請幫我檢查這段的學術用字、語氣與精簡度，給出具體替換建議。".to_string()
            } else {
                req.question.trim().to_string()
            };
            Ok(Brief {
                rules,
                context: ctx,
                message,
                history: Vec::new(),
                persona: true,
                draft: false,
                draft_mark: String::new(),
                draft_record: Value::Null,
                record: json!({ "kind": "diction", "doc": req.doc }),
            })
        }
        "rewrite" => {
            let Some(name) = req.doc.strip_prefix("paper:").filter(|n| !n.trim().is_empty()) else {
                return Err((400, "改寫段落僅適用於 LaTeX 論文".into()));
            };
            let dir = crate::paper_dir(s, name)
                .await
                .map_err(|_| (404, "找不到這篇論文".to_string()))?;
            let si = req
                .state
                .get("si")
                .and_then(Value::as_u64)
                .map(|n| n as usize)
                .ok_or_else(|| (400, "請先點選要改寫的論文段落".to_string()))?;
            let pi = req
                .state
                .get("pi")
                .and_then(Value::as_u64)
                .map(|n| n as usize)
                .ok_or_else(|| (400, "請先點選要改寫的論文段落".to_string()))?;
            let sections = paper::load_paper(&dir);
            let sec = sections
                .get(si)
                .ok_or_else(|| (404, "找不到這個章節".to_string()))?;
            if is_protected_tex(&sec.file) || !pc_core::open::is_section_file(&dir, &sec.file) {
                return Err((400, "此檔案不支援段落回寫".into()));
            }
            if pi >= sec.paragraphs.len() {
                return Err((404, "找不到這個段落".into()));
            }

            let mut rules = REWRITE_RULES.to_string();
            if let Some(ref w) = ws {
                let not = crate::notation::load(w, &dir);
                let rw = crate::notation::ref_words(w, &dir);
                rules.push_str(&clip(&crate::notation::describe(&not, rw.as_ref()), 2400));
            }
            if !style_notes.trim().is_empty() {
                rules.push_str("\n\n作者寫作規範：\n");
                rules.push_str(&clip(&style_notes, 1400));
            }
            if !vocab_lines.is_empty() {
                rules.push_str("\n\n作者用字偏好：\n");
                rules.push_str(&clip(&vocab_lines, 1000));
            }
            let message = if req.question.trim().is_empty() {
                "請在保留原意與符號一致性的前提下，改寫這段論文文字使其更精煉自然。".into()
            } else {
                req.question.trim().to_string()
            };
            Ok(Brief {
                rules,
                context: ctx,
                message,
                history: Vec::new(),
                persona: false,
                draft: true,
                draft_mark: String::new(),
                draft_record: Value::Null,
                record: json!({
                    "kind": "rewrite",
                    "paper": name,
                    "file": sec.file,
                    "si": si,
                    "pi": pi,
                }),
            })
        }
        "note" => {
            if ws.is_none() {
                return Err((400, "目前沒有開啟工作區，無法儲存筆記".into()));
            }
            let message = if req.question.trim().is_empty() {
                "請將這段內容整理成一則簡短清晰的筆記。".into()
            } else {
                req.question.trim().to_string()
            };
            Ok(Brief {
                rules: NOTE_RULES.into(),
                context: ctx,
                message,
                history: Vec::new(),
                persona: false,
                draft: true,
                draft_mark: String::new(),
                draft_record: Value::Null,
                record: json!({
                    "kind": "note",
                    "doc": req.doc,
                    "title": title,
                }),
            })
        }
        _ => Err((404, "沒有這個功能".into())),
    }
}

/// Apply English prose guard (`guard.rs`) and `notation::check` (`notation.rs`) before writing
/// a confirmed LaTeX paragraph back to disk. Refuses with 422 on blocking notation findings and
/// never touches `notation.tex`.
async fn apply_rewrite_turn(s: &Shared, done: &TurnDone) -> Result<(), Refusal> {
    let answer = done.answer.trim();
    if answer.is_empty() {
        return Err((400, "回寫的段落內容是空的".into()));
    }
    let paper_name = done
        .record
        .get("paper")
        .and_then(Value::as_str)
        .or_else(|| done.doc.strip_prefix("paper:"))
        .map(str::trim)
        .filter(|x| !x.is_empty())
        .ok_or_else(|| (400, "找不到要回寫的論文名稱".to_string()))?;
    let file = done
        .record
        .get("file")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|x| !x.is_empty())
        .ok_or_else(|| (400, "找不到要回寫的章節檔案".to_string()))?;
    let pi = done
        .record
        .get("pi")
        .and_then(Value::as_u64)
        .map(|n| n as usize)
        .ok_or_else(|| (400, "找不到要回寫的段落位置".to_string()))?;

    let dir = crate::paper_dir(s, paper_name)
        .await
        .map_err(|_| (404, "找不到這篇論文".to_string()))?;

    if is_protected_tex(file) || !file.ends_with(".tex") || !pc_core::open::is_section_file(&dir, file) {
        return Err((400, "不可寫入非章節檔案或 notation.tex".into()));
    }

    let (ws, rules) = {
        let l = s.loaded.read().await;
        (
            l.workspace.clone(),
            l.profile.as_ref().map(|p| p.rules.clone()).unwrap_or_default(),
        )
    };

    // 1) English prose punctuation/compound guard (`guard.rs`).
    let guarded = if let Some(ref w) = ws {
        let g = crate::guard::load(w, Some(&dir), &rules);
        let (fixed, _still) = g.finish(answer);
        fixed
    } else {
        answer.to_string()
    };

    // 2) Notation & reference check (`notation.rs`): block `hardcoded_reference` & `ref_undefined`.
    let checked = if let Some(ref w) = ws {
        let n = crate::notation::load(w, &dir);
        let opt = crate::notation::options(w, &dir);
        crate::notation::check(&dir, &n, &opt, &[], &guarded)
    } else {
        let own = lore_notation::Notation::load(&paper::app_dir(&dir).join("notation.json"))
            .unwrap_or_default();
        crate::notation::check(&dir, &own, &lore_notation::CheckOptions::default(), &[], &guarded)
    };
    if !checked.blocking.is_empty() {
        return Err((
            422,
            format!("符號／引用檢查未通過：{}", checked.blocking.join("；")),
        ));
    }

    // 3) Atomic section write + review tracking under REVIEW_LOCK (never modifies notation.tex).
    let _review = crate::REVIEW_LOCK.lock().await;
    let mut sec = pc_core::open::read_section(&dir, file)
        .ok_or_else(|| (404, "找不到這個章節".to_string()))?;
    if pi >= sec.paragraphs.len() {
        return Err((400, "段落索引超出範圍".into()));
    }
    let before = sec.paragraphs.clone();
    sec.paragraphs[pi] = guarded;
    pc_core::open::write_section(&dir, &sec).map_err(|e| (500, e))?;
    let saved = pc_core::open::read_section(&dir, file).unwrap_or(sec);
    crate::review_saved_from(&dir, file, &before, &saved.paragraphs, Some("echo"));
    Ok(())
}

fn split_note_draft(raw: &str, fallback_title: &str) -> (String, String) {
    let lines: Vec<&str> = raw.trim().lines().collect();
    if lines.len() >= 2 {
        let first = lines[0].trim().trim_start_matches('#').trim();
        let rest = lines[1..].join("\n").trim().to_string();
        if !first.is_empty() && first.chars().count() <= 80 && !rest.is_empty() {
            return (first.to_string(), rest);
        }
    }
    let title = if !fallback_title.trim().is_empty() {
        fallback_title.trim().to_string()
    } else {
        "Echo 筆記".to_string()
    };
    (title, raw.trim().to_string())
}

fn map_note_err(e: NoteError) -> Refusal {
    match e {
        NoteError::Blocked(findings) => (422, NoteError::Blocked(findings).to_string()),
        NoteError::NotFound(m) => (404, m),
        NoteError::BadId(m) => (400, m),
        NoteError::Empty => (400, "筆記內容不能為空".into()),
        NoteError::Io(e) => (500, e.to_string()),
    }
}

async fn apply_note_turn(s: &Shared, done: &TurnDone) -> Result<(), Refusal> {
    let raw = done.answer.trim();
    if raw.is_empty() {
        return Err((400, "筆記內容不能為空".into()));
    }
    let (ws, rules) = {
        let l = s.loaded.read().await;
        (
            l.workspace.clone(),
            l.profile.as_ref().map(|p| p.rules.clone()).unwrap_or_default(),
        )
    };
    let ws = ws.ok_or_else(|| (400, "no workspace".to_string()))?;
    let g = crate::guard::load(&ws, None, &rules);
    let (guarded, _) = g.finish(raw);
    let reg = crate::notation::load_global(&ws);
    let store = notes::of(&ws);

    if let Some(id) = done.doc.strip_prefix("note:").map(str::trim).filter(|x| !x.is_empty())
        && let Ok(existing) = store.get(id)
    {
        let body = if existing.body.trim().is_empty() {
            guarded
        } else {
            format!("{}\n\n{}", existing.body.trim_end(), guarded)
        };
        store
            .update(
                id,
                NoteEdit {
                    body: Some(body),
                    ..Default::default()
                },
                &reg,
            )
            .map_err(map_note_err)?;
        return Ok(());
    }

    let fallback_title = done
        .record
        .get("title")
        .and_then(Value::as_str)
        .unwrap_or("Echo 筆記");
    let (title, body) = split_note_draft(&guarded, fallback_title);
    let mut tags = Vec::new();
    if let Some(p) = done.doc.strip_prefix("paper:").map(str::trim).filter(|x| !x.is_empty()) {
        tags.push(p.to_string());
    }
    store
        .create(
            NewNote {
                title,
                body,
                kind: NoteKind::Note,
                tags,
                kb: Vec::new(),
                source: Some("loreecho".into()),
            },
            &reg,
        )
        .map_err(map_note_err)?;
    Ok(())
}

async fn turn_of(s: &Shared, done: TurnDone) -> Result<(), Refusal> {
    match done.function.as_str() {
        "rewrite" => apply_rewrite_turn(s, &done).await,
        "note" => apply_note_turn(s, &done).await,
        // `ask` / `diction`: L-Echo keeps the continuous cross-app conversation in memory.
        _ => Ok(()),
    }
}

impl Host for PaperHost {
    fn functions(&self, doc: &str, _state: &Value) -> Vec<Function> {
        functions_for(doc)
    }

    fn brief(&self, req: BriefRequest) -> Fut<Brief> {
        let s = self.shared.clone();
        Box::pin(async move { brief_of(&s, req).await })
    }

    fn turn(&self, done: TurnDone) -> Fut<()> {
        let s = self.shared.clone();
        Box::pin(async move { turn_of(&s, done).await })
    }
}

// ── Echo → Paper dispatch: POST /api/papers/from-folder ──────────────────────

#[derive(Debug, Deserialize)]
pub struct PaperFromFolderReq {
    /// Local folder (or file) path on disk (supports `~/...`).
    #[serde(alias = "folder", alias = "path")]
    pub folder_path: String,
    /// Optional target paper name (reuses existing paper if found, otherwise creates new).
    #[serde(default)]
    pub paper_name: Option<String>,
    /// Optional title when creating a new paper.
    #[serde(default)]
    pub title: Option<String>,
    /// Optional journal template id when creating a new paper.
    #[serde(default)]
    pub template: Option<String>,
    /// Optional key value statement when creating a new paper.
    #[serde(default)]
    pub key_value: Option<String>,
    /// Optional note text saved into `notes/` (checked via `guard.rs` + global notation).
    #[serde(default)]
    pub note: Option<String>,
}

fn percent_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn paper_open_url(dir: &Path) -> String {
    format!("lore-pc://open?path={}", percent_encode(&dir.to_string_lossy()))
}

fn expand_local_path(raw: &str) -> Result<PathBuf, (StatusCode, String)> {
    let trimmed = raw.trim().trim_matches(|c| c == '"' || c == '\'').trim();
    if trimmed.is_empty() {
        return Err((StatusCode::BAD_REQUEST, "缺少 folder_path".into()));
    }
    let path = if trimmed == "~" {
        dirs::home_dir().ok_or((StatusCode::BAD_REQUEST, "找不到家目錄".into()))?
    } else if let Some(rest) = trimmed.strip_prefix("~/") {
        dirs::home_dir()
            .ok_or((StatusCode::BAD_REQUEST, "找不到家目錄".into()))?
            .join(rest)
    } else {
        PathBuf::from(trimmed)
    };
    if !path.exists() {
        return Err((StatusCode::BAD_REQUEST, format!("找不到路徑：{}", path.display())));
    }
    path.canonicalize()
        .map_err(|e| (StatusCode::BAD_REQUEST, format!("無法讀取路徑：{e}")))
}

fn pick_free_paper_name(ws: &Path, base: &str) -> String {
    let reg = crate::opened::registry();
    let free = |candidate: &str| {
        paper::safe_name(candidate)
            && !ws.join("papers").join(candidate).exists()
            && reg.get(candidate).is_none()
    };
    (1..)
        .map(|k| if k == 1 { base.to_string() } else { format!("{base} {k}") })
        .find(|cand| free(cand))
        .unwrap_or_else(|| "paper".to_string())
}

async fn paper_from_folder(
    State(s): State<Shared>,
    Json(req): Json<PaperFromFolderReq>,
) -> impl IntoResponse {
    let path = match expand_local_path(&req.folder_path) {
        Ok(p) => p,
        Err((code, msg)) => return (code, Json(json!({ "error": msg }))).into_response(),
    };

    let explicit_name = req
        .paper_name
        .as_deref()
        .map(str::trim)
        .filter(|x| !x.is_empty())
        .map(String::from);

    // Case 1: Existing LaTeX paper folder (when caller did not target a different existing paper) ->
    // open in-place reusing `pc_core::open` + `opened::register` (zero rewrite, notation.tex untouched).
    if path.is_dir() && explicit_name.is_none() {
        let is_ready_paper = pc_core::open::is_paper(&path);
        let plan_dir = path.clone();
        let planned = if is_ready_paper {
            None
        } else {
            tokio::task::spawn_blocking(move || pc_core::open::plan(&plan_dir))
                .await
                .ok()
                .and_then(|r| r.ok())
                .flatten()
        };
        if is_ready_paper || planned.is_some() {
            if let Some(plan) = planned {
                let apply_dir = path.clone();
                if let Err(e) = tokio::task::spawn_blocking(move || {
                    pc_core::open::apply(&apply_dir, &plan.stamp, false)
                })
                .await
                .map_err(|e| e.to_string())
                .and_then(|r| r)
                {
                    return (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response();
                }
            }
            return match crate::opened::register(&s, &path).await {
                Ok(id) => Json(json!({
                    "action": "opened_latex",
                    "paper": id,
                    "created": false,
                    "path": path,
                    "source_path": path,
                    "records_added": [],
                    "skipped": [],
                    "url": paper_open_url(&path),
                }))
                .into_response(),
                Err(e) => (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response(),
            };
        }
    }

    // Case 2: Experimental data / notes folder (or explicit target paper) ->
    // reuse existing paper or create a new workspace paper, then ingest records into `draft/records/`.
    let (ws, rules) = {
        let l = s.loaded.read().await;
        (
            l.workspace.clone(),
            l.profile.as_ref().map(|p| p.rules.clone()).unwrap_or_default(),
        )
    };

    let (target_name, created, target_dir) = if let Some(ref name) = explicit_name
        && let Ok(dir) = crate::paper_dir(&s, name).await
    {
        (name.clone(), false, dir)
    } else {
        let Some(ref ws_dir) = ws else {
            return (StatusCode::BAD_REQUEST, Json(json!({ "error": "no workspace" }))).into_response();
        };
        let target = if let Some(name) = explicit_name {
            if !paper::safe_name(&name) {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({ "error": "名稱只能有字母、數字、空格與 - _ ." })),
                )
                    .into_response();
            }
            if crate::name_taken_outside(&name).is_some() {
                return (
                    StatusCode::BAD_REQUEST,
                    Json(json!({ "error": format!("已經有一篇叫 {name} 的論文") })),
                )
                    .into_response();
            }
            name
        } else {
            let stem = path
                .file_stem()
                .or_else(|| path.file_name())
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| "paper".to_string());
            let base = crate::opened::id_from(&stem);
            pick_free_paper_name(ws_dir, &base)
        };

        let key_value = match req.key_value.as_deref().map(str::trim).filter(|x| !x.is_empty()) {
            Some(kv) => match meta::check_key_value(kv) {
                Ok(k) => k,
                Err(e) => return (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response(),
            },
            None => String::new(),
        };

        let blank: Vec<OutlineSection>;
        let outline = if req.template.as_deref().is_some_and(|t| !t.trim().is_empty()) {
            blank = ["Introduction", "Related work", "Method", "Result", "Discussion", "Conclusion"]
                .iter()
                .map(|t| OutlineSection { title: (*t).into(), ..Default::default() })
                .collect();
            Some(blank.as_slice())
        } else {
            None
        };

        let made = match req.template.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
            Some(t) if !paper::safe_name(t) => {
                return (StatusCode::BAD_REQUEST, Json(json!({ "error": "invalid template" }))).into_response();
            }
            Some(t) => paper::create_paper_from_template_with(
                &ws_dir.join("papers"),
                &target,
                &ws_dir.join("publishers").join(t),
                outline,
            ),
            None => paper::create_paper_with(&ws_dir.join("papers"), &target, outline),
        };
        let dir = match made {
            Ok(d) => d,
            Err(e) => return (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response(),
        };
        if let Err(e) = crate::finish_paper(&dir, &key_value, req.title.as_deref(), &[], None) {
            let _ = std::fs::remove_dir_all(&dir);
            return (StatusCode::BAD_REQUEST, Json(json!({ "error": e }))).into_response();
        }
        if let Some(t) = req.template.as_deref().map(str::trim).filter(|t| !t.is_empty()) {
            let mut m = meta::read_meta(&dir);
            m.journal = Some(t.to_string());
            let _ = meta::write_meta(&dir, &m);
        }
        (target, true, dir)
    };

    let (records_added, skipped) = match crate::draft::ingest_folder_records(&s, &target_name, &path).await {
        Ok(res) => res,
        Err(e) => return (StatusCode::UNPROCESSABLE_ENTITY, Json(json!({ "error": e }))).into_response(),
    };

    let mut note_id: Option<String> = None;
    if let Some(raw_note) = req.note.as_deref().map(str::trim).filter(|x| !x.is_empty()) {
        let Some(ref ws_dir) = ws else {
            return (StatusCode::BAD_REQUEST, Json(json!({ "error": "no workspace" }))).into_response();
        };
        let g = crate::guard::load(ws_dir, Some(&target_dir), &rules);
        let (guarded, _) = g.finish(raw_note);
        let reg = crate::notation::load_global(ws_dir);
        let (ntitle, nbody) = split_note_draft(&guarded, req.title.as_deref().unwrap_or(&target_name));
        match notes::of(ws_dir).create(
            NewNote {
                title: ntitle,
                body: nbody,
                kind: NoteKind::Note,
                tags: vec![target_name.clone()],
                kb: Vec::new(),
                source: Some("loreecho".into()),
            },
            &reg,
        ) {
            Ok(saved) => note_id = Some(saved.id),
            Err(e) => {
                let (code, msg) = map_note_err(e);
                return (
                    StatusCode::from_u16(code).unwrap_or(StatusCode::UNPROCESSABLE_ENTITY),
                    Json(json!({ "error": msg })),
                )
                    .into_response();
            }
        }
    }

    Json(json!({
        "action": "imported_records",
        "paper": target_name,
        "created": created,
        "path": target_dir,
        "source_path": path,
        "records_added": records_added,
        "skipped": skipped,
        "note_id": note_id,
        "url": paper_open_url(&target_dir),
    }))
    .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_state(ws: &Path) -> Shared {
        let tasks = crate::llm::Llm::task_table(None).unwrap();
        let layout = lore_llm::local::Layout::shared(&ws.join("models"));
        let llm = crate::llm::Llm::new(
            lore_llm::catalog::Catalog::bundled(),
            tasks,
            None,
            layout,
            crate::llm::EngineConfig { url: None, model: None },
            None,
        );
        let loaded = crate::Loaded {
            profile: None,
            issues: vec![],
            error: None,
            path: ws.join("profile"),
            workspace: Some(ws.to_path_buf()),
            demo: false,
        };
        Arc::new(crate::AppState {
            loaded: tokio::sync::RwLock::new(loaded),
            llm: Arc::new(llm),
            models: Arc::new(Default::default()),
            paths: crate::Paths::from_repo(),
            soft_cache: Default::default(),
            template_cache: Default::default(),
            venue_summary_cache: Default::default(),
            cancel_tokens: Default::default(),
        })
    }

    async fn resp_json(resp: axum::response::Response) -> (u16, Value) {
        let code = resp.status().as_u16();
        let bytes = axum::body::to_bytes(resp.into_body(), usize::MAX).await.unwrap();
        let v = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        (code, v)
    }

    #[test]
    fn functions_adapt_to_doc_kind() {
        let paper_fns = functions_for("paper:main");
        assert_eq!(paper_fns.len(), 6);
        assert_eq!(
            (paper_fns[0].id.as_str(), paper_fns[0].label.as_str(), paper_fns[0].kind, paper_fns[0].needs, paper_fns[0].typed),
            ("ask", "問這篇", Kind::Talk, Needs::Doc, true)
        );
        assert_eq!(
            (paper_fns[1].id.as_str(), paper_fns[1].label.as_str(), paper_fns[1].kind, paper_fns[1].needs, paper_fns[1].typed),
            ("diction", "用字檢查", Kind::Talk, Needs::Doc, false)
        );
        assert_eq!(
            (paper_fns[2].id.as_str(), paper_fns[2].label.as_str(), paper_fns[2].kind, paper_fns[2].needs, paper_fns[2].typed),
            ("polish", "潤飾選段", Kind::Mode, Needs::Selection, false)
        );
        assert_eq!(
            (paper_fns[3].id.as_str(), paper_fns[3].label.as_str(), paper_fns[3].kind, paper_fns[3].needs, paper_fns[3].typed),
            ("note", "記成筆記", Kind::Talk, Needs::Doc, false)
        );
        assert_eq!(
            (paper_fns[4].id.as_str(), paper_fns[4].label.as_str(), paper_fns[4].kind, paper_fns[4].needs, paper_fns[4].typed),
            ("rewrite", "改寫段落", Kind::Talk, Needs::Doc, false)
        );
        assert_eq!(
            (paper_fns[5].id.as_str(), paper_fns[5].label.as_str(), paper_fns[5].kind, paper_fns[5].needs, paper_fns[5].typed),
            ("todeck", "轉投影片", Kind::Mode, Needs::Doc, false)
        );

        // Non-paper docs (Word / TXT / Notes) omit rewrite & todeck so there are no broken buttons.
        let docx_fns = functions_for("docx:1");
        assert_eq!(docx_fns.len(), 4);
        assert!(docx_fns.iter().all(|f| f.id != "todeck" && f.id != "rewrite"));
        assert!(docx_fns.iter().any(|f| f.id == "note"));
        assert!(functions_for("").is_empty());
    }

    #[test]
    fn protected_tex_rejects_notation_tex() {
        assert!(is_protected_tex("notation.tex"));
        assert!(is_protected_tex("sub/notation.tex"));
        assert!(is_protected_tex("sub\\notation.tex"));
        assert!(!is_protected_tex("sections/01-intro.tex"));
    }

    #[test]
    fn split_note_draft_extracts_heading_or_falls_back() {
        let (t, b) = split_note_draft("# Loss Ablation\nUsing \\eqref{eq:loss} improves AUC.", "Fallback");
        assert_eq!(t, "Loss Ablation");
        assert_eq!(b, "Using \\eqref{eq:loss} improves AUC.");

        let (t2, b2) = split_note_draft("Single line note only.", "Paper Title");
        assert_eq!(t2, "Paper Title");
        assert_eq!(b2, "Single line note only.");
    }

    #[tokio::test]
    async fn rewrite_and_note_bringback_enforce_notation_guard_and_keep_notation_tex() {
        let root = tempfile::tempdir().unwrap();
        let ws = root.path().join("ws");
        std::fs::create_dir_all(ws.join("profile")).unwrap();
        std::fs::create_dir_all(ws.join("style")).unwrap();
        std::fs::create_dir_all(ws.join("papers/demo/sections")).unwrap();

        std::fs::write(
            ws.join("style/checks.toml"),
            "[punctuation]\nallowed = [\".\", \",\"]\nhyphen_whitelist = [\"X-ray\"]\n",
        )
        .unwrap();

        let notation_tex = "% generated by lore-notation\n\\newcommand{\\vw}{\\mathbf{w}}\n";
        std::fs::write(ws.join("papers/demo/notation.tex"), notation_tex).unwrap();
        std::fs::write(
            ws.join("papers/demo/main.tex"),
            "\\documentclass{article}\n\\input{notation}\n\\begin{document}\n\\input{sections/01-results}\n\\end{document}\n",
        )
        .unwrap();
        std::fs::write(
            ws.join("papers/demo/sections/01-results.tex"),
            "\\section{Results}\nInitial paragraph about the baseline.\n\n\\begin{table}\n\\caption{Main results.}\n\\label{tab:main}\n\\end{table}\n",
        )
        .unwrap();

        let s = test_state(&ws);
        let host = PaperHost::new(s.clone());

        // 1. Brief for `rewrite` returns draft=true and exact section/paragraph record.
        let brief = host
            .brief(BriefRequest {
                function: "rewrite".into(),
                doc: "paper:demo".into(),
                state: json!({ "title": "Demo", "section": "Results", "si": 0, "pi": 0, "paragraph": "Initial paragraph about the baseline." }),
                selection: None,
                question: "Tighten this.".into(),
            })
            .await
            .unwrap();
        assert!(brief.draft);
        assert_eq!(brief.record["paper"], "demo");
        assert_eq!(brief.record["file"], "01-results.tex");
        assert_eq!(brief.record["pi"], 0);

        // 2. Hardcoded reference ("Table 1") is BLOCKED (422) and disk stays untouched.
        let err = host
            .turn(TurnDone {
                function: "rewrite".into(),
                doc: "paper:demo".into(),
                record: brief.record.clone(),
                question: String::new(),
                answer: "As shown in Table 1, our model wins.".into(),
                engine: "test".into(),
            })
            .await
            .unwrap_err();
        assert_eq!(err.0, 422, "{err:?}");
        assert!(err.1.contains("符號／引用檢查未通過"));
        let disk = std::fs::read_to_string(ws.join("papers/demo/sections/01-results.tex")).unwrap();
        assert!(disk.contains("Initial paragraph about the baseline."));

        // 3. Undefined \ref{tab:missing} is BLOCKED (422).
        let err = host
            .turn(TurnDone {
                function: "rewrite".into(),
                doc: "paper:demo".into(),
                record: brief.record.clone(),
                question: String::new(),
                answer: "As shown in Table~\\ref{tab:missing}, our model wins.".into(),
                engine: "test".into(),
            })
            .await
            .unwrap_err();
        assert_eq!(err.0, 422, "{err:?}");

        // 4. Targeting `notation.tex` is REFUSED (400) and `notation.tex` stays byte-for-byte intact.
        let err = host
            .turn(TurnDone {
                function: "rewrite".into(),
                doc: "paper:demo".into(),
                record: json!({ "kind": "rewrite", "paper": "demo", "file": "notation.tex", "pi": 0 }),
                question: String::new(),
                answer: "Safe prose.".into(),
                engine: "test".into(),
            })
            .await
            .unwrap_err();
        assert_eq!(err.0, 400, "{err:?}");
        assert_eq!(std::fs::read_to_string(ws.join("papers/demo/notation.tex")).unwrap(), notation_tex);

        // 5. Valid LaTeX passes English prose through `guard.rs`, keeps `X-ray`, updates section, keeps `notation.tex`.
        host.turn(TurnDone {
            function: "rewrite".into(),
            doc: "paper:demo".into(),
            record: brief.record.clone(),
            question: String::new(),
            answer: "The data-driven X-ray model improves AUC: see Table~\\ref{tab:main} — strongly.".into(),
            engine: "test".into(),
        })
        .await
        .unwrap();
        let disk = std::fs::read_to_string(ws.join("papers/demo/sections/01-results.tex")).unwrap();
        assert!(disk.contains("data driven X-ray model"), "{disk}");
        assert!(!disk.contains('—') && !disk.contains(": see"), "{disk}");
        assert!(disk.contains("Table~\\ref{tab:main}"), "{disk}");
        assert_eq!(std::fs::read_to_string(ws.join("papers/demo/notation.tex")).unwrap(), notation_tex);

        // 6. `note` Bring-back blocks hardcoded ref (422) and writes guarded note on valid text.
        let err = host
            .turn(TurnDone {
                function: "note".into(),
                doc: "paper:demo".into(),
                record: json!({ "kind": "note", "doc": "paper:demo", "title": "Demo" }),
                question: String::new(),
                answer: "Bad Note\nSee Table 1 for details.".into(),
                engine: "test".into(),
            })
            .await
            .unwrap_err();
        assert_eq!(err.0, 422, "{err:?}");

        host.turn(TurnDone {
            function: "note".into(),
            doc: "paper:demo".into(),
            record: json!({ "kind": "note", "doc": "paper:demo", "title": "Demo" }),
            question: String::new(),
            answer: "Ablation Idea\nTest a data-driven X-ray head next week.".into(),
            engine: "test".into(),
        })
        .await
        .unwrap();
        let saved_notes = notes::of(&ws).list();
        assert_eq!(saved_notes.len(), 1);
        assert_eq!(saved_notes[0].title, "Ablation Idea");
        assert!(saved_notes[0].body.contains("data driven X-ray"));
    }

    #[tokio::test]
    async fn paper_from_folder_dispatches_records_and_latex_papers_cleanly() {
        let root = tempfile::tempdir().unwrap();
        let ws = root.path().join("ws");
        std::fs::create_dir_all(ws.join("profile")).unwrap();
        std::fs::create_dir_all(ws.join("style")).unwrap();
        std::fs::create_dir_all(ws.join("papers/demo/sections")).unwrap();
        let notation_tex = "% generated by lore-notation\n\\newcommand{\\vw}{\\mathbf{w}}\n";
        std::fs::write(ws.join("papers/demo/notation.tex"), notation_tex).unwrap();
        std::fs::write(
            ws.join("papers/demo/main.tex"),
            "\\documentclass{article}\n\\input{notation}\n\\begin{document}\n\\input{sections/01-intro}\n\\end{document}\n",
        )
        .unwrap();
        std::fs::write(ws.join("papers/demo/sections/01-intro.tex"), "\\section{Intro}\nHello.\n").unwrap();

        // Shelf folder with experimental data files.
        let exp_dir = root.path().join("shelf/exp-run-1");
        std::fs::create_dir_all(&exp_dir).unwrap();
        std::fs::write(exp_dir.join("metrics.csv"), "model,auc\nbaseline,0.81\nproposed,0.89\n").unwrap();
        std::fs::write(exp_dir.join("notes.md"), "# Run 1\nProposed model achieves 0.89.\n").unwrap();

        let s = test_state(&ws);

        // 1. Folder of experimental records -> creates new paper + ingests draft records + optional note.
        let (code, v) = resp_json(
            paper_from_folder(
                State(s.clone()),
                Json(PaperFromFolderReq {
                    folder_path: exp_dir.to_string_lossy().to_string(),
                    paper_name: None,
                    title: Some("Shelf Experiment Paper".into()),
                    template: None,
                    key_value: None,
                    note: Some("Run Note\nImported cleanly from Shelf.".into()),
                }),
            )
            .await
            .into_response(),
        )
        .await;
        assert_eq!(code, 200, "{v}");
        assert_eq!(v["action"], "imported_records");
        assert_eq!(v["created"], true);
        let new_paper = v["paper"].as_str().unwrap().to_string();
        assert_eq!(v["records_added"].as_array().unwrap().len(), 2);
        assert!(v["note_id"].as_str().is_some());
        assert_eq!(v["url"], paper_open_url(&ws.join("papers").join(&new_paper)));
        assert!(v["url"].as_str().unwrap().starts_with("lore-pc://open?path="));
        let sess = pc_core::draft::session::Session::load(&ws.join("papers").join(&new_paper)).unwrap();
        assert_eq!(sess.records.len(), 2);

        // 2. Folder into existing paper `demo` -> appends records without touching `notation.tex`.
        let (code, v) = resp_json(
            paper_from_folder(
                State(s.clone()),
                Json(PaperFromFolderReq {
                    folder_path: exp_dir.to_string_lossy().to_string(),
                    paper_name: Some("demo".into()),
                    title: None,
                    template: None,
                    key_value: None,
                    note: None,
                }),
            )
            .await
            .into_response(),
        )
        .await;
        assert_eq!(code, 200, "{v}");
        assert_eq!(v["paper"], "demo");
        assert_eq!(v["created"], false);
        assert_eq!(v["records_added"].as_array().unwrap().len(), 2);
        assert_eq!(std::fs::read_to_string(ws.join("papers/demo/notation.tex")).unwrap(), notation_tex);

        // 3. Existing LaTeX paper folder -> opens in-place without modifying `notation.tex`.
        let (code, v) = resp_json(
            paper_from_folder(
                State(s.clone()),
                Json(PaperFromFolderReq {
                    folder_path: ws.join("papers/demo").to_string_lossy().to_string(),
                    paper_name: None,
                    title: None,
                    template: None,
                    key_value: None,
                    note: None,
                }),
            )
            .await
            .into_response(),
        )
        .await;
        assert_eq!(code, 200, "{v}");
        assert_eq!(v["action"], "opened_latex");
        assert_eq!(v["paper"], "demo");
        assert_eq!(v["created"], false);
        assert_eq!(v["url"], paper_open_url(&ws.join("papers/demo").canonicalize().unwrap()));
        assert_eq!(std::fs::read_to_string(ws.join("papers/demo/notation.tex")).unwrap(), notation_tex);

        // Verify `folder` / `path` serde aliases work too.
        let alias_req: PaperFromFolderReq = serde_json::from_value(json!({ "folder": "/tmp/a" })).unwrap();
        assert_eq!(alias_req.folder_path, "/tmp/a");
        let alias_req2: PaperFromFolderReq = serde_json::from_value(json!({ "path": "/tmp/b" })).unwrap();
        assert_eq!(alias_req2.folder_path, "/tmp/b");

        // 4. Missing folder -> 400 error.
        let (code, _) = resp_json(
            paper_from_folder(
                State(s),
                Json(PaperFromFolderReq {
                    folder_path: root.path().join("does-not-exist").to_string_lossy().to_string(),
                    paper_name: None,
                    title: None,
                    template: None,
                    key_value: None,
                    note: None,
                }),
            )
            .await
            .into_response(),
        )
        .await;
        assert_eq!(code, 400);
    }
}
