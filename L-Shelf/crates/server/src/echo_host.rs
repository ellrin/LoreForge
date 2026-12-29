//! L-Echo focus host (`lore_shell::focus::Host`) for L-Shelf.
//!
//! Lets L-Echo discuss filing targets and Finder tags for the focused item/folder using
//! catalog and filesystem metadata only (**zero file-content reads, zero local LLM calls**),
//! and bring confirmed tag/target suggestions back into L-Shelf via `POST /api/lore/turn`.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use lore_shell::focus::{
    Brief, BriefRequest, Function, Fut, Host, Kind, MAX_HISTORY, Needs, Turn, TurnDone,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::Shared;
use crate::filing_api::{apply_tags_to_path, clean_tag_list, in_managed_scope, load_or_default_settings, top_level_folders};

const DRAFT_MARK: &str = "〔歸檔建議〕";
const MAX_STATE_CHILDREN: usize = 30;
const MAX_ROOT_FOLDERS: usize = 30;

/// Latest confirmed tag / target suggestion brought back from L-Echo for a focused item/folder.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct EchoSuggestion {
    pub doc: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    #[serde(default)]
    pub raw: String,
    #[serde(default)]
    pub updated_at: String,
}

pub struct ShelfEchoHost {
    shared: Shared,
}

impl ShelfEchoHost {
    pub fn new(shared: Shared) -> Arc<Self> {
        Arc::new(Self { shared })
    }
}

fn fn_talk(id: &str, label: &str, icon: &str, typed: bool) -> Function {
    Function {
        id: id.into(),
        label: label.into(),
        icon: icon.into(),
        kind: Kind::Talk,
        needs: Needs::Doc,
        typed,
    }
}

fn state_path_of(state: &Value) -> Option<PathBuf> {
    state
        .get("path")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.contains('\0'))
        .map(PathBuf::from)
}

fn history_key(doc: &str, path: Option<&Path>) -> String {
    if !doc.trim().is_empty() {
        doc.trim().to_string()
    } else if let Some(p) = path {
        format!("path:{}", p.display())
    } else {
        "_shelf".to_string()
    }
}

/// Parses structured `標籤：...` and optional `去向：...` lines from a confirmed L-Echo draft.
pub fn parse_suggestion(answer: &str) -> (Vec<String>, Option<String>) {
    let mut raw_tags: Vec<String> = Vec::new();
    let mut target: Option<String> = None;

    for raw_line in answer.lines() {
        let line = raw_line.trim().trim_start_matches(['-', '*', '•', ' ']);
        if line.is_empty() {
            continue;
        }
        let tag_rest = line
            .strip_prefix("標籤：")
            .or_else(|| line.strip_prefix("標籤:"))
            .or_else(|| line.strip_prefix("Tags:"))
            .or_else(|| line.strip_prefix("tags:"))
            .or_else(|| line.strip_prefix("Tag:"))
            .or_else(|| line.strip_prefix("tag:"));
        if let Some(rest) = tag_rest {
            for part in rest.split([',', '，', '、', ';', '；']) {
                let clean = part.trim().trim_matches(['`', '#', '"', '\'']).trim();
                if !clean.is_empty() {
                    raw_tags.push(clean.to_string());
                }
            }
            continue;
        }

        let target_rest = line
            .strip_prefix("去向：")
            .or_else(|| line.strip_prefix("去向:"))
            .or_else(|| line.strip_prefix("目標：") )
            .or_else(|| line.strip_prefix("目標:"))
            .or_else(|| line.strip_prefix("Target:"))
            .or_else(|| line.strip_prefix("target:"));
        if let Some(rest) = target_rest {
            let clean = rest.trim().trim_matches(['`', '"', '\'']).trim();
            if !clean.is_empty() {
                target = Some(clean.to_string());
            }
        }
    }

    let tags = clean_tag_list(&raw_tags).unwrap_or_default();
    (tags, target)
}

impl Host for ShelfEchoHost {
    fn functions(&self, doc: &str, state: &Value) -> Vec<Function> {
        let has_item = (!doc.trim().is_empty() && self.shared.index().get(doc.trim()).is_some())
            || state_path_of(state).is_some();
        if has_item {
            vec![
                fn_talk("discuss", "討論歸檔與標籤", "spark", true),
                fn_talk("suggest-tags", "建議標籤與去向", "tag", false),
            ]
        } else {
            vec![fn_talk("discuss", "整理歸檔建議", "spark", true)]
        }
    }

    fn brief(&self, req: BriefRequest) -> Fut<Brief> {
        let s = self.shared.clone();
        Box::pin(async move {
            let func = req.function.trim();
            if !matches!(func, "" | "discuss" | "suggest-tags") {
                return Err((404u16, format!("未知的功能：{func}")));
            }

            let doc = req.doc.trim().to_string();
            let state_path = state_path_of(&req.state);
            let settings = load_or_default_settings(&s.catalog);
            let idx = s.index();

            let entry = if !doc.is_empty() {
                match idx.get(&doc) {
                    Some(e) => Some(e.clone()),
                    None if state_path.is_none() => {
                        return Err((404u16, "找不到這個檔案或資料夾".to_string()));
                    }
                    None => None,
                }
            } else {
                None
            };

            let mut ctx = String::from("〔L-Shelf 檔案與資料夾中繼資料（未讀取檔案內文）〕\n");
            let mut resolved_path: Option<String> = None;

            if let Some(e) = &entry {
                ctx.push_str(&format!("名稱：{}\n類型：{}", e.item.name, e.item.kind));
                if !e.item.ext.is_empty() {
                    ctx.push_str(&format!(" (.{})", e.item.ext));
                }
                ctx.push('\n');
                if !e.description.is_empty() {
                    ctx.push_str(&format!("摘要：{}\n", e.description));
                }
                if !e.item.categories.is_empty() {
                    ctx.push_str(&format!("分類：{}\n", e.item.categories.join("、")));
                }
                if !e.item.labels.is_empty() {
                    ctx.push_str(&format!("既有標籤：{}\n", e.item.labels.join("、")));
                }
                if e.item.sensitive {
                    ctx.push_str("隱私註記：敏感項目（不傳送檔案路徑與內文）\n");
                } else if let Some(first_path) = e.paths.iter().find(|p| std::fs::symlink_metadata(p).is_ok()).or_else(|| e.paths.first()) {
                    let pb = Path::new(first_path);
                    resolved_path = Some(first_path.clone());
                    if let Some(parent_name) = pb.parent().and_then(|p| p.file_name()).and_then(|n| n.to_str()) {
                        ctx.push_str(&format!("所在資料夾：{parent_name}\n"));
                    }
                    if std::fs::symlink_metadata(pb).is_ok() {
                        let ftags = lore_catalog::tags::read_finder_tags(pb);
                        if !ftags.is_empty() {
                            ctx.push_str(&format!("Finder 標籤：{}\n", ftags.join("、")));
                        }
                    }
                }
            }

            if let Some(sp) = &state_path
                && std::fs::symlink_metadata(sp).is_ok()
                && in_managed_scope(sp, &settings, &idx)
            {
                resolved_path = Some(sp.display().to_string());
                let name = sp.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
                ctx.push_str(&format!("選取路徑名稱：{name}\n"));
                let ftags = lore_catalog::tags::read_finder_tags(sp);
                if !ftags.is_empty() {
                    ctx.push_str(&format!("Finder 標籤：{}\n", ftags.join("、")));
                }
                if sp.is_dir()
                    && let Ok(rd) = std::fs::read_dir(sp)
                {
                    let mut names: Vec<String> = rd
                        .flatten()
                        .map(|de| de.file_name().to_string_lossy().to_string())
                        .filter(|n| n != ".DS_Store" && n != "desktop.ini")
                        .collect();
                    names.sort();
                    if !names.is_empty() {
                        let total = names.len();
                        names.truncate(MAX_STATE_CHILDREN);
                        ctx.push_str(&format!("直接子項目（共 {total} 項）：{}\n", names.join("、")));
                    }
                }
            }

            let root_folders = top_level_folders(&settings.root);
            if !root_folders.is_empty() {
                let list: Vec<String> = root_folders
                    .iter()
                    .take(MAX_ROOT_FOLDERS)
                    .map(|(n, _, tags)| {
                        if tags.is_empty() {
                            n.clone()
                        } else {
                            format!("{n} [{}]", tags.join(", "))
                        }
                    })
                    .collect();
                ctx.push_str(&format!("\n歸位根目錄現有資料夾：{}\n", list.join("、")));
            }
            if !settings.topics.is_empty() {
                let mut topics: Vec<String> = settings
                    .topics
                    .values()
                    .map(|t| crate::filing::sanitize_folder_segment(t))
                    .filter(|t| !t.is_empty() && t != crate::filing::OPEN)
                    .collect();
                topics.sort();
                topics.dedup();
                if !topics.is_empty() {
                    ctx.push_str(&format!("既有研究主題：{}\n", topics.join("、")));
                }
            }

            let key = history_key(&doc, resolved_path.as_deref().map(Path::new));
            let history: Vec<Turn> = s
                .echo_turns
                .lock()
                .ok()
                .and_then(|m| m.get(&key).cloned())
                .unwrap_or_default()
                .into_iter()
                .rev()
                .take(MAX_HISTORY)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect();

            let is_suggest = func == "suggest-tags";
            if is_suggest {
                let msg = if req.question.trim().is_empty() {
                    "請根據這項檔案或資料夾的中繼資料，建議適合的 Finder 標籤與歸位資料夾去向。".into()
                } else {
                    req.question.clone()
                };
                return Ok(Brief {
                    rules: "使用台灣繁體中文，英文術語與英文資料夾路徑保持英文。直接輸出可直接套用的精簡建議，不要前言或結語：\n\
                            第一行：`標籤：tag1, tag2, tag3`（2–5 個精簡標籤，優先沿用既有標籤與主題）；\n\
                            第二行：`去向：<相對於歸位根目錄的英文路徑，不含空白，例如 Projects/MyTopic 或 Research/Topic/Papers>`。"
                        .into(),
                    context: ctx,
                    message: msg,
                    history,
                    persona: false,
                    draft: true,
                    draft_mark: String::new(),
                    draft_record: Value::Null,
                    record: json!({
                        "kind": "apply_tags",
                        "doc": doc,
                        "path": resolved_path,
                    }),
                });
            }

            let msg = if req.question.trim().is_empty() {
                if entry.is_some() || state_path.is_some() {
                    "幫我一起看這個檔案或資料夾適合放哪個資料夾，以及該貼哪些標籤。".into()
                } else {
                    "幫我檢視目前歸位根目錄的資料夾與主題結構，給出整理與標籤建議。".into()
                }
            } else {
                req.question.clone()
            };

            Ok(Brief {
                rules: format!(
                    "使用台灣繁體中文，以簡潔口吻（3 到 6 句）和作者討論這個檔案或資料夾應整包歸位或拆分，以及適合的標籤與目標資料夾（英文路徑、不含空白）。\
                     不可臆測未讀取的檔案內文。只有當作者明確要求套用或儲存標籤／去向建議時，才以「{DRAFT_MARK}」開頭輸出：\n\
                     標籤：tag1, tag2\n\
                     去向：<英文相對路徑>"
                ),
                context: ctx,
                message: msg,
                history,
                persona: true,
                draft: false,
                draft_mark: DRAFT_MARK.into(),
                draft_record: json!({
                    "kind": "apply_tags",
                    "doc": doc,
                    "path": resolved_path,
                }),
                record: json!({
                    "kind": "shelf_chat",
                    "doc": doc,
                    "path": resolved_path,
                }),
            })
        })
    }

    fn turn(&self, done: TurnDone) -> Fut<()> {
        let s = self.shared.clone();
        Box::pin(async move {
            let answer = done.answer.trim().to_string();
            if answer.is_empty() {
                return Err((502u16, "模型沒有回任何內容，沒有套用；請再試一次".to_string()));
            }
            let kind = done
                .record
                .get("kind")
                .and_then(|v| v.as_str())
                .unwrap_or("shelf_chat");
            let doc = done
                .record
                .get("doc")
                .and_then(|v| v.as_str())
                .filter(|d| !d.trim().is_empty())
                .unwrap_or(done.doc.trim())
                .to_string();
            let rec_path = done
                .record
                .get("path")
                .and_then(|v| v.as_str())
                .map(str::trim)
                .filter(|p| !p.is_empty())
                .map(PathBuf::from);
            let key = history_key(&doc, rec_path.as_deref());

            if let Ok(mut map) = s.echo_turns.lock() {
                let turns = map.entry(key.clone()).or_default();
                if !done.question.trim().is_empty() {
                    turns.push(Turn { role: "user".into(), text: done.question.trim().to_string() });
                }
                turns.push(Turn { role: "assistant".into(), text: answer.clone() });
                let max_keep = MAX_HISTORY * 2;
                if turns.len() > max_keep {
                    turns.drain(..turns.len() - max_keep);
                }
            }

            if kind == "apply_tags" {
                let (tags, target) = parse_suggestion(&answer);
                let s2 = s.clone();
                let doc2 = doc.clone();
                let rec_path2 = rec_path.clone();
                let tags2 = tags.clone();
                let applied_tags = tokio::task::spawn_blocking(move || -> Result<Vec<String>, (u16, String)> {
                    if tags2.is_empty() {
                        return Ok(Vec::new());
                    }
                    let settings = load_or_default_settings(&s2.catalog);
                    let idx = s2.index();
                    let target_path = rec_path2.or_else(|| {
                        idx.get(&doc2)
                            .and_then(|e| e.paths.iter().find(|p| std::fs::symlink_metadata(p).is_ok()).map(PathBuf::from))
                    });
                    if let Some(p) = target_path
                        && std::fs::symlink_metadata(&p).is_ok()
                        && in_managed_scope(&p, &settings, &idx)
                    {
                        let final_tags = apply_tags_to_path(&s2, &p, &tags2)
                            .map_err(|(code, msg)| (code.as_u16(), msg))?;
                        return Ok(final_tags);
                    }
                    if !doc2.is_empty() && idx.get(&doc2).is_some() && s2.catalog.join(".git").exists() {
                        let cat = lore_catalog::Catalog { dir: s2.catalog.clone() };
                        cat.record_edit(&doc2, "tags", json!(tags2))
                            .map_err(|e| (500u16, format!("無法記錄目錄編輯：{e}")))?;
                        s2.invalidate();
                    }
                    Ok(tags2)
                })
                .await
                .map_err(|e| (500u16, e.to_string()))??;

                let suggestion = EchoSuggestion {
                    doc: doc.clone(),
                    path: rec_path.as_ref().map(|p| p.display().to_string()),
                    tags: applied_tags.clone(),
                    target: target.clone(),
                    raw: answer,
                    updated_at: chrono::Utc::now().to_rfc3339(),
                };
                if let Ok(mut map) = s.echo_suggestions.lock() {
                    map.insert(key, suggestion);
                }
                s.acts.send_modify(|v| {
                    *v = (
                        v.0 + 1,
                        json!({
                            "refresh": true,
                            "doc": doc,
                            "tags": applied_tags,
                            "target": target,
                        }),
                    );
                });
            }

            Ok(())
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::body::Body;
    use axum::http::{Request, StatusCode, header};
    use http_body_util::BodyExt;
    use lore_shell::focus::Focus;
    use std::sync::Mutex;
    use tower::ServiceExt;

    struct NoopRunner;
    impl crate::Runner for NoopRunner {
        fn run(&self, _program: &str, _args: &[String]) -> Result<(), String> {
            Ok(())
        }
        fn run_wait(&self, _program: &str, _args: &[String], _t: std::time::Duration) -> Result<(), String> {
            Ok(())
        }
    }

    fn write(p: &Path, b: &[u8]) {
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, b).unwrap();
    }

    struct EchoFx {
        _tmp: tempfile::TempDir,
        downloads: PathBuf,
        root: PathBuf,
        catalog: PathBuf,
        shared: Shared,
        app: axum::Router,
    }

    impl EchoFx {
        fn new() -> Self {
            let tmp = tempfile::tempdir().unwrap();
            let base = tmp.path().canonicalize().unwrap();
            let downloads = base.join("Downloads");
            let root = base.join("Documents/Shelf");
            let catalog = base.join("catalog");
            let cache = base.join("cache");
            let web = base.join("web");
            std::fs::create_dir_all(&downloads).unwrap();
            std::fs::create_dir_all(root.join("Projects/ChestXRay")).unwrap();
            std::fs::create_dir_all(&web).unwrap();

            write(&downloads.join("ellrin_cxr_notes.pdf"), b"%PDF-1.4 ellrin cxr paper");
            write(&downloads.join("daidai_passport.jpg"), b"jpeg bytes");
            write(&downloads.join("batch_raw/scan_01.png"), b"png bytes");

            lore_catalog::scan(&lore_catalog::ScanConfig {
                roots: vec![downloads.clone()],
                catalog_dir: catalog.clone(),
                cache_dir: cache.clone(),
                guard: lore_catalog::Guard { cloud: vec![], forbidden: vec![] },
            })
            .unwrap();

            let mut settings = crate::filing::Settings {
                root: root.clone(),
                sources: vec![downloads.clone()],
                ..Default::default()
            };
            settings.topics.insert("cxr".into(), "ChestXRay".into());
            settings.save(&catalog).unwrap();

            let shared = crate::AppState::new(
                lore_home::Home::at(base.join("lf")),
                web,
                catalog.clone(),
                cache,
                Arc::new(NoopRunner),
            );
            // Isolated test router: never probes or launches real L-Echo!
            let focus = Focus::new("ls", "L-Shelf")
                .with_host(ShelfEchoHost::new(shared.clone()))
                .with_echo(Arc::new(|| None));
            let app = crate::router_with_focus(shared.clone(), focus);
            EchoFx { _tmp: tmp, downloads, root, catalog, shared, app }
        }
    }

    async fn post_json(app: &axum::Router, uri: &str, body: Value) -> (StatusCode, Value) {
        let req = Request::builder()
            .method("POST")
            .uri(uri)
            .header(header::HOST, "127.0.0.1:7900")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
            .unwrap();
        let res = app.clone().oneshot(req).await.unwrap();
        let status = res.status();
        let bytes = res.into_body().collect().await.unwrap().to_bytes();
        let val = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        (status, val)
    }

    #[test]
    fn parse_suggestion_extracts_tags_and_target() {
        let (tags, target) = parse_suggestion("標籤：CXR, 醫學影像、論文\n去向：`Research/ChestXRay/Papers`");
        assert_eq!(tags, vec!["CXR", "醫學影像", "論文"]);
        assert_eq!(target.as_deref(), Some("Research/ChestXRay/Papers"));

        let (tags2, target2) = parse_suggestion("- Tags: #Lab, Dataset\n- Target: Projects/Spine");
        assert_eq!(tags2, vec!["Lab", "Dataset"]);
        assert_eq!(target2.as_deref(), Some("Projects/Spine"));
    }

    #[tokio::test]
    async fn shelf_echo_host_brief_turn_and_isolated_focus_work() {
        let fx = EchoFx::new();
        let idx = fx.shared.index();
        let paper_id = idx
            .entries
            .iter()
            .find(|e| e.item.name == "ellrin_cxr_notes.pdf")
            .unwrap()
            .item
            .id
            .clone();
        let passport_id = idx
            .entries
            .iter()
            .find(|e| e.item.name == "daidai_passport.jpg")
            .unwrap()
            .item
            .id
            .clone();

        // Isolated /api/lore/focus returns echo: false without probing real L-Echo.
        let (st, v) = post_json(&fx.app, "/api/lore/focus", json!({ "doc": paper_id, "title": "ellrin_cxr_notes.pdf", "state": {} })).await;
        assert_eq!((st, v), (StatusCode::OK, json!({ "ok": true, "echo": false })));

        // Isolated /api/lore/invoke returns 503 without launching real L-Echo.
        let (st, v) = post_json(&fx.app, "/api/lore/invoke", json!({ "doc": paper_id, "function": "discuss", "launch": true })).await;
        assert_eq!(st, StatusCode::SERVICE_UNAVAILABLE, "{v}");

        // Functions offered for an indexed item vs empty doc.
        let host = ShelfEchoHost::new(fx.shared.clone());
        let fns_item = host.functions(&paper_id, &json!({}));
        assert_eq!(fns_item.len(), 2);
        assert_eq!(fns_item[0].id, "discuss");
        assert!(fns_item[0].typed);
        assert_eq!(fns_item[1].id, "suggest-tags");
        let fns_empty = host.functions("", &json!({}));
        assert_eq!(fns_empty.len(), 1);
        assert_eq!(fns_empty[0].id, "discuss");

        // Brief for discuss + suggest-tags on indexed item includes metadata, root folders, and topics.
        let (st, brief) = post_json(&fx.app, "/api/lore/brief", json!({ "function": "suggest-tags", "doc": paper_id, "state": {}, "question": "" })).await;
        assert_eq!(st, StatusCode::OK, "{brief}");
        assert_eq!(brief["draft"], true);
        assert_eq!(brief["record"]["kind"], "apply_tags");
        assert!(brief["context"].as_str().unwrap().contains("ellrin_cxr_notes.pdf"));
        assert!(brief["context"].as_str().unwrap().contains("Projects"));
        assert!(brief["context"].as_str().unwrap().contains("ChestXRay"));

        // Brief for a sensitive item never leaks its filesystem path.
        let (st, s_brief) = post_json(&fx.app, "/api/lore/brief", json!({ "function": "discuss", "doc": passport_id, "state": {}, "question": "" })).await;
        assert_eq!(st, StatusCode::OK, "{s_brief}");
        assert!(!s_brief["context"].as_str().unwrap().contains(&fx.downloads.display().to_string()));
        assert!(s_brief["context"].as_str().unwrap().contains("敏感項目"));

        // Unknown doc / unknown function return 404.
        let (st, _) = post_json(&fx.app, "/api/lore/brief", json!({ "function": "discuss", "doc": "missing-id", "state": {}, "question": "" })).await;
        assert_eq!(st, StatusCode::NOT_FOUND);
        let (st, _) = post_json(&fx.app, "/api/lore/brief", json!({ "function": "nope", "doc": paper_id, "state": {}, "question": "" })).await;
        assert_eq!(st, StatusCode::NOT_FOUND);

        // Turn bring-back applies suggested Finder tags + records catalog edit + stores suggestion.
        let (st, res) = post_json(
            &fx.app,
            "/api/lore/turn",
            json!({
                "function": "suggest-tags",
                "doc": paper_id,
                "record": brief["record"],
                "question": "建議標籤",
                "answer": "標籤：ChestXRay, 論文\n去向：Research/ChestXRay/Papers",
                "engine": "local"
            }),
        )
        .await;
        assert_eq!((st, res), (StatusCode::OK, json!({ "ok": true })));

        // Verify catalog edit recorded and suggestion stored.
        let cat = lore_catalog::Catalog { dir: fx.catalog.clone() };
        let edit = cat.edit(&paper_id).expect("tags edit should be recorded");
        let saved_tags: Vec<&str> = edit["tags"].as_array().unwrap().iter().filter_map(|v| v.as_str()).collect();
        assert!(saved_tags.contains(&"ChestXRay"), "{saved_tags:?}");
        assert!(saved_tags.contains(&"論文"), "{saved_tags:?}");
        #[cfg(target_os = "macos")]
        {
            let ftags = lore_catalog::tags::read_finder_tags(&fx.downloads.join("ellrin_cxr_notes.pdf"));
            assert!(ftags.contains(&"ChestXRay".to_string()), "{ftags:?}");
            assert!(ftags.contains(&"論文".to_string()), "{ftags:?}");
        }
        let sug = fx.shared.echo_suggestions.lock().unwrap().get(&paper_id).cloned().expect("suggestion saved");
        assert_eq!(sug.target.as_deref(), Some("Research/ChestXRay/Papers"));

        // Follow-up brief carries conversation history.
        let (st, brief2) = post_json(&fx.app, "/api/lore/brief", json!({ "function": "discuss", "doc": paper_id, "state": {}, "question": "還有其他建議嗎？" })).await;
        assert_eq!(st, StatusCode::OK);
        assert_eq!(brief2["history"].as_array().unwrap().len(), 2);

        // Empty turn answer rejected with 502.
        let (st, _) = post_json(
            &fx.app,
            "/api/lore/turn",
            json!({ "function": "discuss", "doc": paper_id, "record": {}, "question": "hi", "answer": "   ", "engine": "local" }),
        )
        .await;
        assert_eq!(st, StatusCode::BAD_GATEWAY);

        let _ = fx.root;
    }

    #[tokio::test]
    async fn invoke_endpoint_validates_inputs_and_passes_launch_flag_without_probing_real_echo() {
        let fx = EchoFx::new();
        let seen_launch: Arc<Mutex<Vec<bool>>> = Arc::default();
        let sl = seen_launch.clone();
        let focus = Focus::new("ls", "L-Shelf")
            .with_host(ShelfEchoHost::new(fx.shared.clone()))
            .with_echo(Arc::new(|| None))
            .with_invoke_echo(Arc::new(move |launch| {
                sl.lock().unwrap().push(launch);
                Err("測試隔離：不連線真實 L-Echo".into())
            }));
        let app = crate::router_with_focus(fx.shared.clone(), focus);

        let paper_id = fx
            .shared
            .index()
            .entries
            .iter()
            .find(|e| e.item.name == "ellrin_cxr_notes.pdf")
            .unwrap()
            .item
            .id
            .clone();

        // Validation rejects overly long function id before invoking echo.
        let (st, _) = post_json(
            &app,
            "/api/lore/invoke",
            json!({ "doc": paper_id, "function": "a".repeat(129), "launch": true }),
        )
        .await;
        assert_eq!(st, StatusCode::BAD_REQUEST);
        assert!(seen_launch.lock().unwrap().is_empty());

        // Valid invoke passes launch=true and returns 503 cleanly when Echo is absent.
        let (st, res) = post_json(
            &app,
            "/api/lore/invoke",
            json!({ "doc": paper_id, "title": "ellrin_cxr_notes.pdf", "state": {}, "function": "discuss", "launch": true }),
        )
        .await;
        assert_eq!(st, StatusCode::SERVICE_UNAVAILABLE, "{res}");
        assert_eq!(seen_launch.lock().unwrap().as_slice(), &[true]);

        // launch=false is forwarded cleanly too.
        let (st, _) = post_json(
            &app,
            "/api/lore/invoke",
            json!({ "doc": paper_id, "function": "suggest-tags", "launch": false }),
        )
        .await;
        assert_eq!(st, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(seen_launch.lock().unwrap().as_slice(), &[true, false]);
    }
}
