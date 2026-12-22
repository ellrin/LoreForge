//! Lore vault integration for L-Slide: auto-tag and auto-file exported `.pptx` decks into the
//! shared 3-layer local-only Lore vault (`簡報 / <領域> / <主題> / YYYY-MM-DD_<名稱>.pptx`).
//!
//! | Method | Path | |
//! |---|---|---|
//! | GET | /api/vault/status | `{ root, ready, categories, entry_count }` |
//! | POST | /api/decks/{name}/vault/file | `{ hint? }` → export `.pptx` & file into 3-layer vault |
//! | POST | /api/vault/undo | `{ move_id }` → undo a filing move |

use std::path::PathBuf;
use std::sync::atomic::Ordering;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use lore_canvas::{Deck, Kind, Slide, TextBody};
use lore_llm::LlmRequest;
use lore_vault::index::VaultIndex;
use lore_vault::organize::DocSnippet;
use lore_vault::taxonomy::Taxonomy;
use lore_vault::{Format, VaultError};
use serde::Deserialize;
use serde_json::json;

use crate::{ApiError, R, Shared, bad};

/// Bundled `lore-llm` task id for auto-tagging and 3-layer folder planning.
const TASK_VAULT_ORGANIZE: &str = "lore-vault-organize";

fn organize_plan_schema() -> serde_json::Value {
    json!({
        "type": "object",
        "properties": {
            "tags": { "type": "array", "items": { "type": "string" } },
            "l1": { "type": "string" },
            "l2": { "type": "string" },
            "l3": { "type": "string" },
            "filename": { "type": "string" },
            "confidence": { "type": "number" },
            "reason": { "type": "string" }
        },
        "required": ["tags", "l1", "l2", "l3", "filename"]
    })
}

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/vault/status", get(status))
        .route("/api/decks/{name}/vault/file", post(file_deck))
        .route("/api/vault/undo", post(undo_move))
}

fn vault_err(e: VaultError) -> ApiError {
    let code = match e {
        VaultError::NotFound(_) | VaultError::MoveNotFound(_) => StatusCode::NOT_FOUND,
        VaultError::UnsafeRoot(_) | VaultError::InvalidPath(_) | VaultError::UndoFailed(_) => {
            StatusCode::BAD_REQUEST
        }
        VaultError::Io(_) | VaultError::Format(_) => StatusCode::INTERNAL_SERVER_ERROR,
    };
    ApiError(code, e.to_string())
}

fn resolve_vault_root(s: &Shared) -> PathBuf {
    lore_vault::config::resolve_root(Some(&s.home))
}

fn llm_for(s: &Shared) -> &crate::llm::Llm {
    s.llm.get_or_init(|| {
        if s.real_kb.load(Ordering::Relaxed) {
            crate::llm::Llm::new(s.home.clone())
        } else {
            crate::llm::Llm::none(s.home.clone())
        }
    })
}

/// `GET /api/vault/status` → `{ root, ready, categories, entry_count }`.
async fn status(State(s): State<Shared>) -> R {
    let root = resolve_vault_root(&s);
    let ready = lore_vault::config::validate_root(&root, s.home.root.as_deref()).is_ok();
    let (categories, entry_count) = if ready {
        let tax = Taxonomy::load(&root);
        let idx = VaultIndex::load(&root);
        (tax.categories, idx.entries.len())
    } else {
        (Taxonomy::default().categories, 0)
    };
    Ok(Json(json!({
        "root": root,
        "ready": ready,
        "categories": categories,
        "entry_count": entry_count,
    })))
}

#[derive(Deserialize, Default)]
struct FileDeckReq {
    #[serde(default)]
    hint: Option<String>,
}

/// `POST /api/decks/{name}/vault/file` `{ hint?: String }`.
async fn file_deck(
    State(s): State<Shared>,
    Path(name): Path<String>,
    body: Option<Json<FileDeckReq>>,
) -> R {
    let hint = body.and_then(|b| b.0.hint);
    let root = resolve_vault_root(&s);
    let cfg = lore_vault::config::load_config(Some(&s.home));
    lore_vault::ops::ensure_vault(&root, s.home.root.as_deref()).map_err(vault_err)?;

    // 1. Render any needed equation fallback PNGs (without holding the session lock), then export
    //    the deck to a staged `.pptx` inside `<vault>/_drafts/slide/` and extract its text snippet.
    let (fallbacks, _warning) = crate::equation_fallbacks(&s, &name).await;
    let sess = crate::session(&s, &name)?;
    let root_for_export = root.clone();
    let deck_name = name.clone();
    let (draft_pptx, snippet) = tokio::task::spawn_blocking(move || -> Result<(PathBuf, DocSnippet), ApiError> {
        let sess = sess.lock().unwrap();
        let bytes = sess.export_bytes_with(&fallbacks)?;
        let snippet = extract_slide_snippet(sess.deck(), &deck_name, hint);
        let draft_path = lore_vault::ops::draft_path(&root_for_export, Format::Slide, None)
            .map_err(vault_err)?;
        std::fs::write(&draft_path, bytes)
            .map_err(|e| vault_err(VaultError::Io(e)))?;
        Ok((draft_path, snippet))
    })
    .await
    .map_err(|e| bad(e.to_string()))??;

    // 2. Scan existing 3-layer folder tree & taxonomy, plan with LLM (`lore-vault-organize`) or
    //    gracefully fall back to deterministic rules when offline/unconfigured, then converge.
    let idx = VaultIndex::load(&root);
    let taxonomy = Taxonomy::load(&root);
    let tree = lore_vault::taxonomy::scan_tree(&root, Some(&idx));
    let known_tags = idx.known_tags(40);

    let prompt = lore_vault::organize::build_prompt(&snippet, &tree, &taxonomy, &known_tags);
    let req = LlmRequest::prompt(prompt.system, prompt.user).json(organize_plan_schema());
    let llm = llm_for(&s);
    let raw_plan = match llm.complete_json(TASK_VAULT_ORGANIZE, req, None).await {
        Ok(ans) => {
            let raw_json = ans.value.to_string();
            lore_vault::organize::parse_llm_plan(&raw_json)
                .unwrap_or_else(|_| lore_vault::organize::fallback_plan(&snippet, &tree, &taxonomy))
        }
        Err(_) => lore_vault::organize::fallback_plan(&snippet, &tree, &taxonomy),
    };
    let plan = lore_vault::organize::converge_plan(raw_plan, Format::Slide, &tree, &taxonomy);
    let used_fallback = plan.used_fallback;

    // 3. Apply plan: create missing 3-layer dirs (`簡報/<L2>/<L3>/`), move `.pptx`, update index + moves.
    let root_for_apply = root.clone();
    let draft_for_apply = draft_pptx.clone();
    let title = snippet.title.clone();
    let date_prefix = cfg.date_prefix;
    let applied = tokio::task::spawn_blocking(move || {
        lore_vault::ops::apply_plan(
            &root_for_apply,
            &draft_for_apply,
            Format::Slide,
            &title,
            &plan,
            date_prefix,
        )
    })
    .await
    .map_err(|e| bad(e.to_string()))?
    .map_err(|e| {
        let _ = std::fs::remove_file(&draft_pptx);
        vault_err(e)
    })?;

    let move_id = applied.move_record.as_ref().map(|r| r.move_id.clone());
    Ok(Json(json!({
        "ok": true,
        "path": applied.abs_path,
        "rel_path": applied.entry.rel_path,
        "l1": applied.entry.l1,
        "l2": applied.entry.l2,
        "l3": applied.entry.l3,
        "tags": applied.entry.tags,
        "created_dirs": applied.created_dirs,
        "move_id": move_id,
        "used_fallback": used_fallback,
    })))
}

#[derive(Deserialize)]
struct UndoReq {
    move_id: String,
}

/// `POST /api/vault/undo` `{ move_id }` → `{ ok: true, path: rec.from }`.
async fn undo_move(State(s): State<Shared>, Json(body): Json<UndoReq>) -> R {
    let move_id = body.move_id.trim().to_string();
    if move_id.is_empty() {
        return Err(bad("缺少 move_id"));
    }
    let root = resolve_vault_root(&s);
    let rec = tokio::task::spawn_blocking(move || lore_vault::ops::undo_move(&root, &move_id))
        .await
        .map_err(|e| bad(e.to_string()))?
        .map_err(vault_err)?;

    Ok(Json(json!({
        "ok": true,
        "path": rec.from,
    })))
}

// ── Deck text extraction ────────────────────────────────────────────────────

/// Extract deck title + slide headings/text/notes into a [`DocSnippet`] for `lore-vault`.
pub fn extract_slide_snippet(deck: &Deck, deck_name: &str, hint: Option<String>) -> DocSnippet {
    let cover = deck
        .slides
        .iter()
        .find(|s| !s.hidden)
        .or_else(|| deck.slides.first());
    let title = cover
        .and_then(pick_slide_title)
        .or_else(|| deck.slides.iter().find_map(pick_slide_title));

    let mut sections: Vec<String> = Vec::new();
    for (idx, slide) in deck.slides.iter().enumerate() {
        let mut lines: Vec<String> = Vec::new();
        slide.walk(&mut |obj| {
            if obj.hidden || obj.is_empty_slot() {
                return;
            }
            if obj.ph.as_deref() == Some("sldNum") {
                return;
            }
            match &obj.kind {
                Kind::Text(sp) | Kind::Shape(sp) => {
                    if let Some(tb) = &sp.text {
                        push_body_lines(&mut lines, tb);
                    }
                }
                Kind::Connector(conn) => {
                    if let Some(tb) = &conn.text {
                        push_body_lines(&mut lines, tb);
                    }
                }
                Kind::Table(tbl) => {
                    for row in &tbl.rows {
                        let cells: Vec<String> = row
                            .cells
                            .iter()
                            .map(|c| collapse_ws(&c.text.plain_text()))
                            .filter(|s| !s.is_empty())
                            .collect();
                        if !cells.is_empty() {
                            lines.push(cells.join(" | "));
                        }
                    }
                }
                Kind::Group(_) | Kind::Picture(_) | Kind::Locked(_) => {}
            }
        });

        let notes = collapse_multiline(&slide.notes);
        if !notes.is_empty() {
            lines.push(format!("講者備忘：{notes}"));
        }

        if !lines.is_empty() {
            sections.push(format!("[第 {} 頁]\n{}", idx + 1, lines.join("\n")));
        }
    }

    let clean_name = strip_pptx_ext(deck_name.trim()).to_string();
    let final_title = title
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| {
            if clean_name.is_empty() {
                "簡報".to_string()
            } else {
                clean_name.clone()
            }
        });

    let effective_hint = hint
        .map(|h| h.trim().to_string())
        .filter(|h| !h.is_empty())
        .or_else(|| Some("slide".to_string()));

    DocSnippet {
        format: Format::Slide,
        title: final_title,
        body: sections.join("\n\n"),
        hint: effective_hint,
        existing_tags: Vec::new(),
        current_name: clean_name,
    }
}

fn pick_slide_title(slide: &Slide) -> Option<String> {
    // Score tuple: (priority, max_font_size_x10, negated_y)
    let mut best: Option<((u8, i64, i64), String)> = None;

    slide.walk(&mut |obj| {
        if obj.hidden || obj.is_empty_slot() {
            return;
        }
        if matches!(obj.ph.as_deref(), Some("sldNum" | "dt" | "ftr")) {
            return;
        }
        let Some(sp) = obj.kind.sp() else { return };
        let Some(tb) = &sp.text else { return };
        let text = collapse_ws(&tb.plain_text());
        if text.is_empty() {
            return;
        }

        let is_title_ph = matches!(obj.ph.as_deref(), Some("ctrTitle" | "title"));
        let is_title_slot = matches!(obj.slot.as_deref(), Some("cover-title" | "title"));
        let has_title_tag = tb.paras.iter().any(|p| {
            p.runs
                .iter()
                .any(|r| matches!(r.tag.as_deref(), Some("cover-title" | "title")))
        });
        let has_heading_tag = tb.paras.iter().any(|p| {
            p.runs
                .iter()
                .any(|r| matches!(r.tag.as_deref(), Some("heading")))
        });

        let priority: u8 = if is_title_ph || is_title_slot || has_title_tag {
            3
        } else if has_heading_tag {
            2
        } else {
            1
        };

        let max_sz = tb
            .paras
            .iter()
            .flat_map(|p| p.runs.iter())
            .filter(|r| !r.text.trim().is_empty())
            .map(|r| (r.look.size * 10.0).round() as i64)
            .max()
            .unwrap_or(0);

        let key = (priority, max_sz, -obj.frame.y);
        if best.as_ref().is_none_or(|(k, _)| key > *k) {
            best = Some((key, text));
        }
    });

    best.map(|(_, t)| t)
}

fn push_body_lines(lines: &mut Vec<String>, tb: &TextBody) {
    for p in &tb.paras {
        let raw: String = p
            .runs
            .iter()
            .filter(|r| r.kind != "field" || r.field.as_deref() != Some("slidenum"))
            .map(|r| r.text.as_str())
            .collect();
        let line = collapse_ws(&raw);
        if !line.is_empty() {
            lines.push(line);
        }
    }
}

fn collapse_ws(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn collapse_multiline(s: &str) -> String {
    s.lines()
        .map(collapse_ws)
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join(" / ")
}

fn strip_pptx_ext(name: &str) -> &str {
    if name.len() >= 5 && name[name.len() - 5..].eq_ignore_ascii_case(".pptx") {
        &name[..name.len() - 5]
    } else {
        name
    }
}

#[cfg(test)]
#[allow(dead_code)]
#[path = "../../../../commons/crates/lore-ooxml/tests/common/mod.rs"]
mod ooxml_fixture;

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::Request;
    use http_body_util::BodyExt;
    use lore_canvas::{Cell, Frame, Geom, Look, Object, Paint, Para, Row, Run, SpObj, TableObj};
    use lore_llm::router::MockFactory;
    use lore_llm::MockProvider;
    use serde_json::Value;
    use std::path::Path;
    use std::sync::{Arc, Mutex};
    use tower::ServiceExt;

    static ENV_LOCK: Mutex<()> = Mutex::new(());

    struct EnvGuard {
        key: &'static str,
        prev: Option<std::ffi::OsString>,
    }

    impl EnvGuard {
        fn set(key: &'static str, val: Option<&Path>) -> Self {
            let prev = std::env::var_os(key);
            // SAFETY: serialized via ENV_LOCK across tests in this module.
            unsafe {
                match val {
                    Some(v) => std::env::set_var(key, v),
                    None => std::env::remove_var(key),
                }
            }
            Self { key, prev }
        }
    }

    impl Drop for EnvGuard {
        fn drop(&mut self) {
            // SAFETY: serialized via ENV_LOCK across tests in this module.
            unsafe {
                match &self.prev {
                    Some(v) => std::env::set_var(self.key, v),
                    None => std::env::remove_var(self.key),
                }
            }
        }
    }

    const TEST_STYLE: &str = r#"
[pack]
id = "test"
name = "Test"
slide_cx = 9144000
slide_cy = 5143500
[tags.title]
font = "Calibri"
size = 24.0
bold = true
[tags.body]
font = "Calibri"
size = 14.0
[palette.colors]
black = "000000"
red = "FF0000"
[emphasis.key]
color = "FF0000"
bold = true
[ghost]
picture_alpha = 0.2
line_alpha = 0.2
text_color = "A6A6A6"
"#;

    fn text_obj(
        id: u32,
        y: i64,
        ph: Option<&str>,
        tag: &str,
        size: f64,
        text: &str,
    ) -> Object {
        let mut look = Look::default();
        look.size = size;
        let mut tb = TextBody::default();
        tb.paras.push(Para::new(vec![Run::text(text, tag, look)]));
        Object {
            id,
            name: format!("Box {id}"),
            frame: Frame {
                x: 100_000,
                y,
                w: 8_000_000,
                h: 600_000,
                rot: 0.0,
                flip_h: false,
                flip_v: false,
            },
            hidden: false,
            ph: ph.map(String::from),
            slot: None,
            kind: Kind::Text(SpObj {
                geom: Geom::preset("rect"),
                fill: Paint::default(),
                line: None,
                text: Some(tb),
                equation: false,
            }),
            src: None,
        }
    }

    fn setup_server(
        ws_dir: &Path,
        home_dir: &Path,
        llm: Option<crate::llm::Llm>,
    ) -> (Shared, axum::Router) {
        std::fs::create_dir_all(ws_dir.join("styles/test")).unwrap();
        std::fs::write(ws_dir.join("styles/test/style.toml"), TEST_STYLE).unwrap();
        let ws = sc_core::Workspace::new(ws_dir, None);
        let web = crate::repo_dir().join("web");
        let home = lore_home::Home::at(home_dir);
        let st = crate::state_at(ws, web, home.clone());
        let _ = st.llm.set(llm.unwrap_or_else(|| crate::llm::Llm::none(home)));
        let app = crate::router_isolated(st.clone());
        (st, app)
    }

    async fn call(
        app: &axum::Router,
        method: &str,
        uri: &str,
        body: Option<Value>,
        raw: Option<Vec<u8>>,
    ) -> (StatusCode, Value) {
        let mut req = Request::builder().method(method).uri(uri);
        let body = if let Some(b) = body {
            req = req.header("content-type", "application/json");
            Body::from(serde_json::to_vec(&b).unwrap())
        } else if let Some(r) = raw {
            Body::from(r)
        } else {
            Body::empty()
        };
        let res = app.clone().oneshot(req.body(body).unwrap()).await.unwrap();
        let st = res.status();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        let v = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        (st, v)
    }

    #[test]
    fn extract_slide_snippet_collects_title_headings_tables_and_notes() {
        let mut deck = Deck::new(9_144_000, 5_143_500, Some("test".into()));

        // Slide 1: cover with title placeholder + subtitle + hidden object + empty slot
        let mut s1 = Slide::new("s1".into(), Some("Title Slide".into()));
        s1.objects.push(text_obj(
            2,
            1_800_000,
            Some("subTitle"),
            "subtitle",
            18.0,
            "醫學影像實驗室週報",
        ));
        s1.objects.push(text_obj(
            3,
            800_000,
            Some("ctrTitle"),
            "cover-title",
            36.0,
            "視網膜 OCT 血管分割進展",
        ));
        let mut hidden_obj = text_obj(4, 100_000, None, "body", 48.0, "不應出現的隱藏標題");
        hidden_obj.hidden = true;
        s1.objects.push(hidden_obj);

        let mut empty_slot = text_obj(5, 2_400_000, None, "body", 14.0, "   ");
        empty_slot.slot = Some("photo".into());
        s1.objects.push(empty_slot);
        deck.slides.push(s1);

        // Slide 2: heading, body, table, speaker notes
        let mut s2 = Slide::new("s2".into(), Some("Content".into()));
        s2.objects.push(text_obj(
            10,
            200_000,
            Some("title"),
            "title",
            24.0,
            "實驗結果比較",
        ));
        s2.objects.push(text_obj(
            11,
            900_000,
            None,
            "body",
            14.0,
            "UNet 結合注意力機制提升 Dice 分數",
        ));

        let make_cell = |t: &str| {
            let mut tb = TextBody::default();
            tb.paras
                .push(Para::new(vec![Run::text(t, "table", Look::default())]));
            Cell {
                text: tb,
                span: 1,
                rspan: 1,
                hmerge: false,
                vmerge: false,
                fill: None,
                borders: [None, None, None, None],
                src: None,
            }
        };
        s2.objects.push(Object {
            id: 12,
            name: "Table 1".into(),
            frame: Frame {
                x: 100_000,
                y: 2_000_000,
                w: 5_000_000,
                h: 1_000_000,
                rot: 0.0,
                flip_h: false,
                flip_v: false,
            },
            hidden: false,
            ph: None,
            slot: None,
            kind: Kind::Table(TableObj {
                cols: vec![2_500_000, 2_500_000],
                rows: vec![Row {
                    h: 400_000,
                    cells: vec![make_cell("模型"), make_cell("Dice 0.92")],
                    src: None,
                }],
                style_id: None,
                first_row: true,
                band_row: false,
            }),
            src: None,
        });
        s2.notes = "記得強調跨院資料集驗證結果".into();
        deck.slides.push(s2);

        let snippet = extract_slide_snippet(&deck, "retinal-talk.pptx", None);
        assert_eq!(snippet.format, Format::Slide);
        assert_eq!(snippet.hint.as_deref(), Some("slide"));
        assert_eq!(snippet.title, "視網膜 OCT 血管分割進展");
        assert_eq!(snippet.current_name, "retinal-talk");
        assert!(snippet.body.contains("實驗結果比較"));
        assert!(snippet.body.contains("UNet 結合注意力機制提升 Dice 分數"));
        assert!(snippet.body.contains("模型 | Dice 0.92"));
        assert!(snippet.body.contains("記得強調跨院資料集驗證結果"));
        assert!(!snippet.body.contains("不應出現的隱藏標題"));

        // Empty deck falls back to stripped deck_name and preserves explicit hint
        let empty = Deck::new(9_144_000, 5_143_500, None);
        let fallback_snip = extract_slide_snippet(&empty, "weekly-sync.pptx", Some("簡報".into()));
        assert_eq!(fallback_snip.title, "weekly-sync");
        assert_eq!(fallback_snip.hint.as_deref(), Some("簡報"));
    }

    #[tokio::test]
    async fn file_synthetic_deck_offline_and_undo_cleans_up() {
        let _env_lock = ENV_LOCK.lock().unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let ws_dir = tmp.path().join("ws");
        let home_dir = tmp.path().join("lf-home");
        let vault_root = tmp.path().join("LoreVault");
        std::fs::create_dir_all(&ws_dir).unwrap();
        std::fs::create_dir_all(&home_dir).unwrap();

        let _guard = EnvGuard::set("LORE_VAULT_HOME", Some(&vault_root));

        let (_, app) = setup_server(&ws_dir, &home_dir, None);

        // 1. Check status before filing
        let (st, status_v) = call(&app, "GET", "/api/vault/status", None, None).await;
        assert_eq!(st, StatusCode::OK, "{status_v}");
        assert_eq!(status_v["ready"], true);
        assert_eq!(status_v["entry_count"], 0);
        assert!(
            status_v["categories"]
                .as_array()
                .unwrap()
                .iter()
                .any(|c| c == "簡報")
        );

        // 2. Import synthetic `.pptx` deck
        let (st, imp) = call(
            &app,
            "POST",
            "/api/decks/import?name=demo&style=test",
            None,
            Some(ooxml_fixture::synthetic_deck()),
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{imp}");

        // 3. File the deck into the temp Lore vault (offline fallback)
        let (st, filed) = call(
            &app,
            "POST",
            "/api/decks/demo/vault/file",
            Some(json!({})),
            None,
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{filed}");
        assert_eq!(filed["ok"], true);
        assert_eq!(filed["l1"], "簡報");
        assert_eq!(filed["used_fallback"], true);

        let l2 = filed["l2"].as_str().unwrap();
        let l3 = filed["l3"].as_str().unwrap();
        let rel_path = filed["rel_path"].as_str().unwrap();
        let abs_path = PathBuf::from(filed["path"].as_str().unwrap());
        let move_id = filed["move_id"].as_str().unwrap();

        assert!(!l2.is_empty());
        assert!(!l3.is_empty());
        assert!(rel_path.starts_with(&format!("簡報/{l2}/{l3}/")), "{rel_path}");
        assert!(rel_path.ends_with(".pptx"), "{rel_path}");
        assert!(abs_path.is_file(), "filed pptx must exist at {}", abs_path.display());

        // Verify exported `.pptx` is valid OOXML
        let bytes = std::fs::read(&abs_path).unwrap();
        let parsed = lore_ooxml::Deck::from_bytes(&bytes).expect("valid exported pptx");
        assert_eq!(parsed.slides.len(), 2);

        // Verify `.lore-local-only`, 3-layer created dirs, and `index.json` entry
        assert!(vault_root.join(lore_vault::LOCAL_ONLY_MARKER).is_file());
        assert_eq!(filed["created_dirs"].as_array().unwrap().len(), 3);

        let idx = VaultIndex::load(&vault_root);
        assert_eq!(idx.entries.len(), 1);
        assert_eq!(idx.entries[0].format, Format::Slide);
        assert_eq!(idx.entries[0].l1, "簡報");
        assert_eq!(idx.entries[0].rel_path, rel_path);
        assert!(!idx.entries[0].tags.is_empty());

        // Status reflects 1 entry
        let (st, status_after) = call(&app, "GET", "/api/vault/status", None, None).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(status_after["entry_count"], 1);

        // 4. Undo the move and verify cleanup
        let (st, undone) = call(
            &app,
            "POST",
            "/api/vault/undo",
            Some(json!({ "move_id": move_id })),
            None,
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{undone}");
        assert_eq!(undone["ok"], true);
        let restored = PathBuf::from(undone["path"].as_str().unwrap());
        assert!(restored.is_file(), "restored draft must exist");
        assert!(!abs_path.exists(), "filed pptx should be moved back");
        assert!(
            !vault_root.join("簡報").exists(),
            "empty 3-layer directories created by move should be cleaned up"
        );

        let idx_after_undo = VaultIndex::load(&vault_root);
        assert!(idx_after_undo.entries.is_empty());
    }

    #[tokio::test]
    async fn file_synthetic_deck_with_llm_converges_onto_existing_folders() {
        let _env_lock = ENV_LOCK.lock().unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let ws_dir = tmp.path().join("ws");
        let home_dir = tmp.path().join("lf-home");
        let vault_root = tmp.path().join("LoreVault");
        std::fs::create_dir_all(&ws_dir).unwrap();
        std::fs::create_dir_all(&home_dir).unwrap();

        let _guard = EnvGuard::set("LORE_VAULT_HOME", Some(&vault_root));

        // Pre-seed an existing 3-layer folder so convergence reuses it
        lore_vault::ops::ensure_vault(&vault_root, None).unwrap();
        std::fs::create_dir_all(vault_root.join("簡報/醫學影像/視網膜分割")).unwrap();

        let mock_resp = json!({
            "tags": ["醫學影像", "視網膜", "簡報"],
            "l1": "slides",
            "l2": "醫學影像",
            "l3": "視網膜分割",
            "filename": "視網膜分割實驗報告",
            "confidence": 0.94,
            "reason": "歸入既有醫學影像視網膜分割資料夾"
        })
        .to_string();

        let provider: Arc<dyn lore_llm::LlmProvider> =
            Arc::new(MockProvider::new(vec![mock_resp]).named("mock:vault"));
        let factory = MockFactory::default()
            .with("local:current", provider.clone())
            .with("claude:selected", provider.clone())
            .with("local:qwen3.5-9b-q8", provider.clone())
            .with("claude:haiku", provider);
        let llm = crate::llm::Llm::with_factory(lore_home::Home::at(&home_dir), factory);

        let (_, app) = setup_server(&ws_dir, &home_dir, Some(llm));

        let (st, imp) = call(
            &app,
            "POST",
            "/api/decks/import?name=retinal&style=test",
            None,
            Some(ooxml_fixture::synthetic_deck()),
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{imp}");

        let (st, filed) = call(
            &app,
            "POST",
            "/api/decks/retinal/vault/file",
            Some(json!({ "hint": "slide" })),
            None,
        )
        .await;
        assert_eq!(st, StatusCode::OK, "{filed}");
        assert_eq!(filed["ok"], true);
        assert_eq!(filed["used_fallback"], false);
        assert_eq!(filed["l1"], "簡報");
        assert_eq!(filed["l2"], "醫學影像");
        assert_eq!(filed["l3"], "視網膜分割");
        assert!(filed["created_dirs"].as_array().unwrap().is_empty());
        assert!(
            filed["rel_path"]
                .as_str()
                .unwrap()
                .ends_with("_視網膜分割實驗報告.pptx"),
            "{filed}"
        );
    }
}
