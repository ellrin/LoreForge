//! What L-Slide offers through L-Echo while it is in front (`lore_shell::focus`) and
//! Echo→Slide folder dispatch (`POST /api/decks/from-folder`):
//!
//! - `page` (`Kind::Mode`): 改這頁 — hands the current slide over to L-Echo's visual page-edit mode.
//! - `notes` (`Kind::Talk`, `draft = true`): 寫講者備註 — reads the current slide's text & tables,
//!   drafts natural speaker notes in L-Echo, and saves them directly into `slide.notes` once confirmed.
//! - `cards` (`Kind::Talk`): 拆成重點 — reads the current slide's content and distills it into
//!   structured key takeaways / study card concepts in chat.
//!
//! Dispatch route (Echo `Shelf -> Slide`, reusing native primitives with zero rewrite):
//! - `POST /api/decks/from-folder`:
//!   - `.pptx` file (or folder containing `.pptx`) → reuses `ws.open_path` (default `mode: "open"`)
//!     or `ws.import_pptx` (`mode: "import"`).
//!   - LaTeX paper folder (`todeck::source::is_paper`) → reuses `todeck::new_job` (`POST /api/todeck/jobs`).
//!   - `mode: "create"` → reuses `ws.new_deck` (`POST /api/decks`).
//!
//! The page reports `{doc: deck name, title, state: {slide: uid, n}}` (`LoreShell.focus`).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::post;
use axum::{Json, Router};
use lore_canvas::{Kind as ObjKind, Op, Slide};
use lore_shell::focus::{Brief, BriefRequest, Function, Fut, Host, Kind, Needs, Refusal, TurnDone};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::Shared;
use crate::todeck::{MakeBody, Source};

const NOTES_RULES: &str = "你正在協助作者撰寫投影片的講者備註（Speaker Notes）。\
根據這頁投影片的文字與結構，寫出自然好唸的口語講稿重點（台灣繁體中文，專有名詞保留英文），\
包含：開場銜接、核心要點說明、以及建議強調的關鍵數據或圖表觀察。3 到 6 句即可，不要加「講者備註：」前言或 Markdown 標題。";

const CARDS_RULES: &str = "你正在協助作者把這頁投影片拆解成清晰的知識重點（方便記憶或做成知識卡）。\
用台灣繁體中文（術語保留英文），挑出這頁最值得記住的 2 到 4 個核心概念，每個概念用一句精準定義加上一句關鍵直覺說明。";

/// Echo→Slide dispatch routes.
pub(crate) fn routes() -> Router<Shared> {
    Router::new().route("/api/decks/from-folder", post(deck_from_folder))
}

/// L-Slide as a [`Host`]: `page` (Mode), `notes` (Talk + draft), `cards` (Talk).
pub struct SlideHost {
    shared: Shared,
}

impl SlideHost {
    pub fn new(shared: Shared) -> Arc<SlideHost> {
        Arc::new(SlideHost { shared })
    }
}

fn functions_for(doc: &str, state: &Value) -> Vec<Function> {
    let slide = state.get("slide").and_then(Value::as_str).unwrap_or("");
    if doc.is_empty() || slide.is_empty() {
        return Vec::new();
    }
    vec![
        Function { id: "page".into(), label: "改這頁".into(), icon: "pen".into(), kind: Kind::Mode, needs: Needs::Doc, typed: false },
        Function { id: "notes".into(), label: "寫講者備註".into(), icon: "file".into(), kind: Kind::Talk, needs: Needs::Doc, typed: false },
        Function { id: "cards".into(), label: "拆成重點".into(), icon: "layers".into(), kind: Kind::Talk, needs: Needs::Doc, typed: false },
    ]
}

fn slide_text(slide: &Slide) -> String {
    let mut lines: Vec<String> = Vec::new();
    slide.walk(&mut |obj| {
        if obj.hidden || obj.is_empty_slot() || obj.ph.as_deref() == Some("sldNum") {
            return;
        }
        match &obj.kind {
            ObjKind::Text(sp) | ObjKind::Shape(sp) => {
                if let Some(tb) = &sp.text {
                    let t = tb.plain_text();
                    for l in t.lines().map(str::trim).filter(|l| !l.is_empty()) {
                        lines.push(l.to_string());
                    }
                }
            }
            ObjKind::Connector(conn) => {
                if let Some(tb) = &conn.text {
                    let t = tb.plain_text();
                    for l in t.lines().map(str::trim).filter(|l| !l.is_empty()) {
                        lines.push(l.to_string());
                    }
                }
            }
            ObjKind::Table(tbl) => {
                for row in &tbl.rows {
                    let cells: Vec<String> = row
                        .cells
                        .iter()
                        .map(|c| c.text.plain_text().split_whitespace().collect::<Vec<_>>().join(" "))
                        .filter(|s| !s.is_empty())
                        .collect();
                    if !cells.is_empty() {
                        lines.push(cells.join(" | "));
                    }
                }
            }
            _ => {}
        }
    });
    lines.join("\n")
}

fn brief_of(s: &Shared, req: BriefRequest) -> Result<Brief, Refusal> {
    if !matches!(req.function.as_str(), "notes" | "cards") {
        return Err((404, "沒有這個功能".into()));
    }
    let slide_uid = req.state.get("slide").and_then(Value::as_str).unwrap_or("").trim();
    if req.doc.trim().is_empty() || slide_uid.is_empty() {
        return Err((400, "目前沒有選取中的投影片".into()));
    }
    let sess = crate::session(s, &req.doc).map_err(|_| (404, "找不到這份簡報".to_string()))?;
    let sess = sess.lock().unwrap();
    let idx = sess
        .editor
        .deck
        .slide_index(slide_uid)
        .ok_or_else(|| (404, "找不到這一頁投影片".to_string()))?;
    let slide = &sess.editor.deck.slides[idx];
    let body = slide_text(slide);
    let existing_notes = slide.notes.trim().to_string();
    let page_no = idx + 1;
    let total = sess.editor.deck.slides.len();

    let mut ctx = format!("〔簡報〕{}（第 {page_no} / {total} 頁）\n", req.doc);
    if !body.is_empty() {
        ctx.push_str(&format!("〔投影片內容〕\n{body}\n"));
    } else {
        ctx.push_str("〔投影片內容〕（此頁目前無文字內容）\n");
    }
    if !existing_notes.is_empty() {
        ctx.push_str(&format!("〔目前講者備註〕\n{existing_notes}\n"));
    }

    match req.function.as_str() {
        "notes" => Ok(Brief {
            rules: NOTES_RULES.into(),
            context: ctx,
            message: if req.question.trim().is_empty() {
                "請為這一頁投影片寫一段自然好唸的講者備註。".into()
            } else {
                req.question.trim().to_string()
            },
            history: Vec::new(),
            persona: false,
            draft: true,
            draft_mark: String::new(),
            draft_record: Value::Null,
            record: json!({ "kind": "notes", "slide": slide_uid }),
        }),
        "cards" => Ok(Brief {
            rules: CARDS_RULES.into(),
            context: ctx,
            message: if req.question.trim().is_empty() {
                "請把這頁投影片拆解成清晰的重點概念。".into()
            } else {
                req.question.trim().to_string()
            },
            history: Vec::new(),
            persona: true,
            draft: false,
            draft_mark: String::new(),
            draft_record: Value::Null,
            record: json!({ "kind": "cards", "slide": slide_uid }),
        }),
        _ => Err((404, "沒有這個功能".into())),
    }
}

fn turn_of(s: &Shared, done: TurnDone) -> Result<(), Refusal> {
    if done.function != "notes" {
        return Ok(());
    }
    let slide_uid = done
        .record
        .get("slide")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim();
    if done.doc.trim().is_empty() || slide_uid.is_empty() {
        return Err((400, "找不到要寫入講者備註的投影片".into()));
    }
    let sess = crate::session(s, &done.doc).map_err(|_| (404, "找不到這份簡報".to_string()))?;
    let mut sess = sess.lock().unwrap();
    sess.editor
        .apply(
            vec![Op::SetSlide {
                slide: slide_uid.to_string(),
                path: "/notes".into(),
                value: json!(done.answer.trim()),
            }],
            "Echo 講者備註",
        )
        .map_err(|e| (400, e.to_string()))?;
    sess.save().map_err(|e| (500, e.to_string()))?;
    Ok(())
}

impl Host for SlideHost {
    fn functions(&self, doc: &str, state: &Value) -> Vec<Function> {
        functions_for(doc, state)
    }

    fn brief(&self, req: BriefRequest) -> Fut<Brief> {
        let s = self.shared.clone();
        Box::pin(async move { brief_of(&s, req) })
    }

    fn turn(&self, done: TurnDone) -> Fut<()> {
        let s = self.shared.clone();
        Box::pin(async move { turn_of(&s, done) })
    }
}

// ── Echo → Slide dispatch: POST /api/decks/from-folder ───────────────────────

#[derive(Debug, Deserialize)]
pub struct DeckFromFolderReq {
    /// Local folder or `.pptx` file path (supports `~/...`).
    #[serde(alias = "folder", alias = "path")]
    pub folder_path: String,
    /// Optional deck name override (for import or create).
    #[serde(default)]
    pub name: Option<String>,
    /// Optional style id override.
    #[serde(default)]
    pub style: Option<String>,
    /// `"open"` (default for `.pptx`: bound in-place), `"import"` (copy `.pptx` into workspace),
    /// or `"create"` (create a new blank deck from style).
    #[serde(default)]
    pub mode: Option<String>,
    /// For LaTeX paper or media folders (`todeck`): `"review"` (default) or `"direct"`.
    #[serde(default)]
    pub todeck_mode: Option<String>,
    #[serde(default)]
    pub length: Option<String>,
    #[serde(default)]
    pub lang: Option<String>,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default)]
    pub audience: Option<String>,
    /// Optional presentation brief / intent (string or list of lines).
    #[serde(default)]
    pub brief: Option<Value>,
    /// Optional target slide count (e.g. 20).
    #[serde(default)]
    pub slide_count: Option<u32>,
    /// Optional LLM engine override (`"claude"`, `"local"`, `"claude:opus"`, `"agy:..."`).
    #[serde(default)]
    pub engine: Option<String>,
    /// Optional LLM model override (`"claude:sonnet"`, `"agy:..."`, etc.).
    #[serde(default)]
    pub model: Option<String>,
    /// Optional pre-built structured `Plan` JSON override for deterministic layout-driven builds.
    #[serde(default)]
    pub plan: Option<Value>,
    /// Optional L-Chron project id (`research` param for todeck job).
    #[serde(default)]
    pub research: Option<String>,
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

fn deck_url(name: &str) -> String {
    format!("lore-sc://deck/{}", percent_encode(name))
}

fn job_url(id: &str) -> String {
    format!("lore-sc://job/{}", percent_encode(id))
}

fn expand_local_path(raw: &str) -> Result<PathBuf, (StatusCode, String)> {
    let trimmed = raw.trim().trim_matches(|c| c == '"' || c == '\'').trim();
    if trimmed.is_empty() {
        return Err((StatusCode::BAD_REQUEST, "缺少 folder_path".into()));
    }
    let home = || {
        std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(PathBuf::from)
    };
    let path = if trimmed == "~" {
        home().ok_or((StatusCode::BAD_REQUEST, "找不到家目錄".into()))?
    } else if let Some(rest) = trimmed.strip_prefix("~/") {
        home()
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

fn is_pptx(p: &Path) -> bool {
    p.is_file() && p.extension().is_some_and(|e| e.eq_ignore_ascii_case("pptx"))
}

/// First `.pptx` file in a folder (sorted deterministically, skipping hidden & `~$` lock files).
fn first_pptx_in(dir: &Path) -> Option<PathBuf> {
    let mut hits: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            is_pptx(p)
                && !p
                    .file_name()
                    .and_then(|n| n.to_str())
                    .is_some_and(|n| n.starts_with('.') || n.starts_with("~$"))
        })
        .collect();
    hits.sort();
    hits.into_iter().next()
}

fn err_resp(code: StatusCode, msg: impl Into<String>) -> Response {
    (code, Json(json!({ "error": msg.into() }))).into_response()
}

async fn deck_from_folder(State(s): State<Shared>, Json(req): Json<DeckFromFolderReq>) -> Response {
    let path = match expand_local_path(&req.folder_path) {
        Ok(p) => p,
        Err((code, msg)) => return err_resp(code, msg),
    };

    let mode = req.mode.as_deref().map(str::trim).unwrap_or("");
    let eff_todeck_mode = req
        .todeck_mode
        .as_deref()
        .map(str::trim)
        .filter(|m| !m.is_empty())
        .or_else(|| matches!(mode, "review" | "direct").then_some(mode));
    let can_todeck = path.is_dir()
        && (crate::todeck::source::is_paper(&path)
            || crate::todeck::source::is_media_folder(&path)
            || req.plan.is_some());
    let force_todeck = can_todeck && (matches!(eff_todeck_mode, Some("review" | "direct")) || req.plan.is_some());

    // Case 1: `.pptx` file directly OR folder containing `.pptx` (unless it's a LaTeX paper folder
    // or caller explicitly asked for `create` / `review` / `direct` / `plan`).
    let pptx_path = if mode.eq_ignore_ascii_case("create") || force_todeck {
        None
    } else if is_pptx(&path) {
        Some(path.clone())
    } else if path.is_dir() && !crate::todeck::source::is_paper(&path) {
        first_pptx_in(&path)
    } else {
        None
    };

    if let Some(pptx) = pptx_path {
        if mode.eq_ignore_ascii_case("import") {
            let bytes = match std::fs::read(&pptx) {
                Ok(b) => b,
                Err(e) => return err_resp(StatusCode::BAD_REQUEST, format!("無法讀取 {}：{e}", pptx.display())),
            };
            let name = req
                .name
                .as_deref()
                .map(str::trim)
                .filter(|x| !x.is_empty())
                .map(String::from)
                .or_else(|| pptx.file_stem().map(|n| n.to_string_lossy().to_string()))
                .unwrap_or_else(|| "imported".into());
            let style = req
                .style
                .clone()
                .filter(|x| !x.trim().is_empty())
                .or_else(|| s.ws.style_ids().into_iter().next());
            return match s.ws.import_pptx(&name, &bytes, style.as_deref()) {
                Ok(deck_name) => Json(json!({
                    "action": "imported_pptx",
                    "name": deck_name,
                    "source_path": pptx,
                    "url": deck_url(&deck_name),
                }))
                .into_response(),
                Err(e) => crate::ApiError::from(e).into_response(),
            };
        }

        let ws = s.ws.clone();
        let target = pptx.clone();
        let opened = tokio::task::spawn_blocking(move || ws.open_path(&target)).await;
        return match opened {
            Ok(Ok(deck_name)) => Json(json!({
                "action": "opened_pptx",
                "name": deck_name,
                "source_path": pptx,
                "url": deck_url(&deck_name),
            }))
            .into_response(),
            Ok(Err(e)) => crate::ApiError::from(e).into_response(),
            Err(e) => err_resp(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()),
        };
    }

    // Case 2: LaTeX paper folder -> start native `todeck` job (`POST /api/todeck/jobs`).
    if crate::todeck::source::is_paper(&path) {
        let direct = eff_todeck_mode == Some("direct");
        let body = MakeBody {
            source: Source {
                kind: "pc".into(),
                path: Some(path.to_string_lossy().to_string()),
                sha: None,
                bundle: None,
            },
            length: req.length,
            lang: req.lang,
            notes: req.notes,
            audience: req.audience,
            style: req.style,
            engine: req.engine,
            model: req.model,
            presenter: None,
            supervisor: None,
            mode: Some(if direct { "direct".into() } else { "review".into() }),
            direct: Some(direct),
            brief: req.brief,
            slide_count: req.slide_count,
            name: req.name,
            plan: req.plan,
            research: req.research,
        };
        return match crate::todeck::new_job(&s, &body, direct) {
            Ok(job) => {
                let mut v = crate::todeck::view_with_id(&s, &job);
                v["action"] = json!("todeck_job");
                v["source_path"] = json!(path);
                v["url"] = json!(job_url(&job.id));
                (StatusCode::CREATED, Json(v)).into_response()
            }
            Err(r) => r,
        };
    }

    // Case 2b: Media/asset folder (`.gif`/`.png`/`.jpg`/`.webp` or explicit `plan`) -> start layout-driven `todeck` job.
    if path.is_dir()
        && !mode.eq_ignore_ascii_case("create")
        && (crate::todeck::source::is_media_folder(&path) || req.plan.is_some())
    {
        let direct = eff_todeck_mode == Some("direct");
        let body = MakeBody {
            source: Source {
                kind: "folder".into(),
                path: Some(path.to_string_lossy().to_string()),
                sha: None,
                bundle: None,
            },
            length: req.length,
            lang: req.lang,
            notes: req.notes,
            audience: req.audience,
            style: req.style,
            engine: req.engine,
            model: req.model,
            presenter: None,
            supervisor: None,
            mode: Some(if direct { "direct".into() } else { "review".into() }),
            direct: Some(direct),
            brief: req.brief,
            slide_count: req.slide_count,
            name: req.name,
            plan: req.plan,
            research: req.research,
        };
        return match crate::todeck::new_job(&s, &body, direct) {
            Ok(job) => {
                let mut v = crate::todeck::view_with_id(&s, &job);
                v["action"] = json!("todeck_job");
                v["source_path"] = json!(path);
                v["url"] = json!(job_url(&job.id));
                (StatusCode::CREATED, Json(v)).into_response()
            }
            Err(r) => r,
        };
    }

    // Case 3: Explicit blank deck creation from style (`POST /api/decks` equivalent).
    if mode.eq_ignore_ascii_case("create") {
        let name = req
            .name
            .as_deref()
            .map(str::trim)
            .filter(|x| !x.is_empty())
            .map(String::from)
            .or_else(|| path.file_name().map(|n| n.to_string_lossy().to_string()))
            .unwrap_or_else(|| "deck".into());
        let style = match req
            .style
            .as_deref()
            .map(str::trim)
            .filter(|x| !x.is_empty())
            .map(String::from)
            .or_else(|| s.ws.style_ids().into_iter().next())
        {
            Some(st) => st,
            None => return err_resp(StatusCode::BAD_REQUEST, "沒有底版"),
        };
        return match s.ws.new_deck(&name, &style) {
            Ok(deck_name) => Json(json!({
                "action": "created_deck",
                "name": deck_name,
                "source_path": path,
                "url": deck_url(&deck_name),
            }))
            .into_response(),
            Err(e) => crate::ApiError::from(e).into_response(),
        };
    }

    err_resp(
        StatusCode::UNPROCESSABLE_ENTITY,
        "資料夾裡找不到 .pptx 簡報檔、LaTeX 論文（main.tex）或圖片／GIF 素材；若要建立空白簡報請傳 mode=\"create\"",
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn page_notes_and_cards_functions_only_with_a_deck_and_a_slide() {
        let f = functions_for("talk", &json!({"slide": "s1", "n": 1}));
        assert_eq!(f.len(), 3);
        assert_eq!((f[0].id.as_str(), f[0].label.as_str(), f[0].icon.as_str(), f[0].kind, f[0].needs, f[0].typed), ("page", "改這頁", "pen", Kind::Mode, Needs::Doc, false));
        assert_eq!((f[1].id.as_str(), f[1].label.as_str(), f[1].icon.as_str(), f[1].kind, f[1].needs, f[1].typed), ("notes", "寫講者備註", "file", Kind::Talk, Needs::Doc, false));
        assert_eq!((f[2].id.as_str(), f[2].label.as_str(), f[2].icon.as_str(), f[2].kind, f[2].needs, f[2].typed), ("cards", "拆成重點", "layers", Kind::Talk, Needs::Doc, false));
        assert!(functions_for("", &json!({"slide": "s1"})).is_empty());
        assert!(functions_for("talk", &json!({"slide": ""})).is_empty());
        assert!(functions_for("talk", &json!({})).is_empty());
        assert!(functions_for("talk", &Value::Null).is_empty());
    }

    #[test]
    fn first_pptx_in_skips_hidden_and_office_temp_files() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("~$temp.pptx"), b"lock").unwrap();
        std::fs::write(d.path().join(".hidden.pptx"), b"hid").unwrap();
        std::fs::write(d.path().join("b.pptx"), b"b").unwrap();
        std::fs::write(d.path().join("a.pptx"), b"a").unwrap();
        assert_eq!(first_pptx_in(d.path()).unwrap().file_name().unwrap(), "a.pptx");
    }

    #[test]
    fn deep_link_urls_percent_encode_and_use_job_host() {
        assert_eq!(deck_url("週報 01"), "lore-sc://deck/%E9%80%B1%E5%A0%B1%2001");
        assert_eq!(job_url("abc-123"), "lore-sc://job/abc-123");
        let a: DeckFromFolderReq = serde_json::from_value(json!({ "folder": "/tmp/x" })).unwrap();
        let b: DeckFromFolderReq = serde_json::from_value(json!({ "path": "/tmp/y" })).unwrap();
        assert_eq!((a.folder_path.as_str(), b.folder_path.as_str()), ("/tmp/x", "/tmp/y"));
    }
}
