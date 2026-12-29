//! L-Echo focus host (`lore_shell::focus::Host`) for L-Control.
//!
//! Keeps L-Echo aware when the user switches to L-Control (so L-Echo never stays stuck on the
//! previous app) and lets L-Echo explain current model tiers, per-app overrides, theme, and
//! backup status. Strictly read-only: never mutates settings, never triggers backups, and never
//! reads secrets or calls `gh`.

use std::sync::Arc;

use lore_shell::focus::{Brief, BriefRequest, Function, Fut, Host, Kind, Needs, TurnDone};
use serde_json::{Value, json};

use crate::{App, backup, steps};

pub struct ControlHost {
    app: Arc<App>,
}

impl ControlHost {
    pub fn new(app: Arc<App>) -> Arc<Self> {
        Arc::new(Self { app })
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

fn resolve_view(doc: &str, state: &Value) -> (&'static str, Option<&'static str>) {
    let raw_page = state
        .get("page")
        .and_then(Value::as_str)
        .or_else(|| doc.split('/').next())
        .unwrap_or("")
        .trim();
    let page = match raw_page {
        "ai" => "ai",
        "backup" => "backup",
        "look" => "look",
        _ => "apps",
    };

    let raw_app = state
        .get("app")
        .and_then(Value::as_str)
        .or_else(|| doc.strip_prefix("apps/"))
        .map(str::trim)
        .filter(|s| !s.is_empty());
    let app_id = raw_app.and_then(|id| steps::APPS.iter().find(|a| a.id == id).map(|a| a.id));
    (page, app_id)
}

fn page_name(page: &str) -> &'static str {
    match page {
        "ai" => "AI 服務",
        "backup" => "備份",
        "look" => "外觀",
        _ => "各 app",
    }
}

fn tier_label(tier: &str) -> &'static str {
    match tier {
        "fast" => "省時 (fast)",
        "balanced" => "日常 (balanced)",
        "strong" => "困難 (strong)",
        "deep" => "最深 (deep)",
        _ => "其他",
    }
}

fn models_snapshot(app: &App, focus_app: Option<&str>) -> String {
    let es = app.home.engine_settings();
    let table = steps::table();
    let apps = steps::list();
    let mut out = String::new();

    out.push_str("【模型等級（tiers）】\n");
    for tier in ["fast", "balanced", "strong", "deep"] {
        let picked = es.tiers.get(tier).map(String::as_str).unwrap_or("預設（未覆寫）");
        out.push_str(&format!("- {}：{picked}\n", tier_label(tier)));
    }

    out.push_str("\n【已選用服務（唯讀摘要，不含金鑰）】\n");
    let local_model = es
        .engine
        .as_ref()
        .and_then(|e| e.model.as_deref())
        .unwrap_or("未指定");
    out.push_str(&format!("- 本機預設模型：{local_model}\n"));
    if let Some(v) = es.engine.as_ref().and_then(|e| e.vision_model.as_deref()) {
        out.push_str(&format!("- 本機視覺模型：{v}\n"));
    }
    if es.claude.via.is_some() || es.claude.model.is_some() {
        out.push_str(&format!(
            "- Claude：途徑 {}，模型 {}\n",
            es.claude.via.as_deref().unwrap_or("預設"),
            es.claude.model.as_deref().unwrap_or("預設")
        ));
    }
    if let Some(m) = es.google.model.as_deref() {
        out.push_str(&format!("- Antigravity (Google)：{m}\n"));
    }
    if let Some(m) = es.codex.model.as_deref() {
        out.push_str(&format!("- Codex：{m}\n"));
    }
    if es.key.url.is_some() || es.key.model.is_some() {
        out.push_str(&format!(
            "- 自訂 API：{}（模型 {}）\n",
            es.key.url.as_deref().unwrap_or("未設網址"),
            es.key.model.as_deref().unwrap_or("未設模型")
        ));
    }

    if let Some(id) = focus_app
        && let Some(entry) = apps.as_array().into_iter().flatten().find(|a| a["id"].as_str() == Some(id))
    {
        let name = entry["name"].as_str().unwrap_or(id);
        out.push_str(&format!("\n【目前檢視的 App：{name}（{id}）】\n"));
        for s in entry["steps"].as_array().into_iter().flatten() {
            let sid = s["id"].as_str().unwrap_or("");
            let own = s["own"].as_bool().unwrap_or(false);
            let task = table.task.get(sid);
            let label = task.and_then(|t| t.label.as_deref()).unwrap_or(sid);
            let tier = task.and_then(|t| t.tier_id());
            let choice = if own {
                "在 app 裡選（各自保存）".to_string()
            } else if let Some(ov) = es.overrides.get(sid) {
                format!("指定：{ov}")
            } else if let Some(tier) = tier {
                format!("跟隨等級 {}", tier_label(tier))
            } else {
                format!("預設 {}", task.map(|t| t.default.as_str()).unwrap_or("未設定"))
            };
            out.push_str(&format!("- {label}（{sid}）：{choice}\n"));
        }
    } else if !es.overrides.is_empty() {
        out.push_str("\n【已覆寫的個別步驟（overrides）】\n");
        for (sid, val) in &es.overrides {
            let label = table.task.get(sid).and_then(|t| t.label.as_deref()).unwrap_or(sid);
            out.push_str(&format!("- {label}（{sid}）：{val}\n"));
        }
    } else {
        out.push_str("\n【個別步驟覆寫】目前沒有個別覆寫，全部步驟皆跟隨等級（或在各自 app 內設定）。\n");
    }

    out
}

async fn backup_snapshot(app: &App) -> String {
    let repos = backup::list(&app.home).await;
    let mut out = String::from("【私有資料夾備份狀態（唯讀）】\n");
    let list = repos.as_array().map(Vec::as_slice).unwrap_or(&[]);
    if list.is_empty() {
        out.push_str("- 目前沒有偵測到私有資料夾。\n");
    } else {
        for r in list {
            let name = r["name"].as_str().unwrap_or("");
            let id = r["id"].as_str().unwrap_or("");
            let remote = r["remote"].as_str();
            let waiting = r["waiting"].as_u64().unwrap_or(0);
            let ahead = r["ahead"].as_u64().unwrap_or(0);
            match remote {
                Some(rem) if waiting > 0 || ahead > 0 => {
                    out.push_str(&format!("- {name}（{id}）：已綁定 {rem}，待備份（未提交 {waiting} 個檔案、未推送 {ahead} 筆）\n"));
                }
                Some(rem) => {
                    out.push_str(&format!("- {name}（{id}）：已綁定 {rem}，已同步\n"));
                }
                None => {
                    out.push_str(&format!("- {name}（{id}）：只在這台電腦（尚未設定遠端 repo）\n"));
                }
            }
        }
    }
    out.push_str("（註：L-Echo 資料夾含語音與音樂，依設計不提供雲端備份；備份一律只推向私人 GitHub repo。）\n");
    out
}

impl Host for ControlHost {
    fn functions(&self, _doc: &str, _state: &Value) -> Vec<Function> {
        vec![
            fn_talk("explain", "說明設定狀態", "spark", true),
            fn_talk("models", "模型配置總覽", "gear", false),
            fn_talk("backup", "檢查備份狀態", "cloud", false),
        ]
    }

    fn brief(&self, req: BriefRequest) -> Fut<Brief> {
        let app = self.app.clone();
        Box::pin(async move {
            let func = req.function.trim();
            if !matches!(func, "" | "explain" | "models" | "backup") {
                return Err((404, format!("未知的功能：{func}")));
            }
            let (page, focus_app) = resolve_view(&req.doc, &req.state);
            let theme = app.home.theme().unwrap_or(lore_home::theme::DEFAULT);

            let mut context = format!(
                "〔L-Control 控制中心（唯讀狀態快照）〕\n目前分頁：{}\n目前外觀主題：{theme}\n",
                page_name(page)
            );
            if let Some(id) = focus_app
                && let Some(a) = steps::APPS.iter().find(|a| a.id == id)
            {
                context.push_str(&format!("目前焦點 App：{}（{}）\n", a.name, a.id));
            }
            context.push('\n');

            match func {
                "models" => {
                    context.push_str(&models_snapshot(&app, focus_app));
                }
                "backup" => {
                    context.push_str(&backup_snapshot(&app).await);
                }
                _ => {
                    context.push_str(&models_snapshot(&app, focus_app));
                    context.push('\n');
                    context.push_str(&backup_snapshot(&app).await);
                }
            }

            let default_msg = match func {
                "models" => "請簡要說明目前各等級與步驟的模型配置狀態。",
                "backup" => "請簡要說明目前各私有資料夾的備份狀態，哪些需要備份或尚未設定。",
                _ => match page {
                    "backup" => "請說明目前的備份狀態與操作方式。",
                    "ai" => "請說明目前 AI 服務與模型連線設定狀態。",
                    "look" => "請說明目前的外觀主題與設定說明。",
                    _ => "請簡要說明目前 L-Control 的模型與備份狀態。",
                },
            };
            let message = if req.question.trim().is_empty() {
                default_msg.to_string()
            } else {
                req.question.trim().to_string()
            };

            let rules = concat!(
                "你是 L-Echo，正在協助使用者檢視 L-Control 的唯讀設定狀態。請以簡潔、清楚的繁體中文回答。\n",
                "嚴格規則：\n",
                "1. 你只能根據下方提供的唯讀快照說明目前模型等級、步驟覆寫、外觀主題或備份狀態，絕不可捏造未出現的設定。\n",
                "2. 本功能為純唯讀查詢：你不會、也不能替使用者修改任何設定或執行備份；不可宣稱已套用變更。\n",
                "3. 若使用者想修改設定或執行備份，請直接指出 L-Control 對應的分頁（各 app、AI 服務、備份、外觀）讓使用者自行操作。"
            )
            .to_string();

            Ok(Brief {
                rules,
                context,
                message,
                history: vec![],
                persona: true,
                draft: false,
                draft_mark: String::new(),
                draft_record: Value::Null,
                record: json!({ "page": page, "app": focus_app }),
            })
        })
    }

    fn turn(&self, _done: TurnDone) -> Fut<()> {
        // Strictly read-only: L-Echo explanations never mutate L-Control settings or run backups.
        Box::pin(async { Ok(()) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lore_home::Home;

    #[tokio::test]
    async fn functions_and_explain_brief_cover_all_pages_read_only() {
        let d = tempfile::tempdir().unwrap();
        let home = Home::at(d.path());
        home.set_theme("sakuramatcha").unwrap();
        let app = Arc::new(App { home, web: d.path().into(), isolated: true, gh: Default::default() });
        let host = ControlHost::new(app);

        let funcs = host.functions("apps", &json!({ "page": "apps" }));
        let ids: Vec<&str> = funcs.iter().map(|f| f.id.as_str()).collect();
        assert_eq!(ids, vec!["explain", "models", "backup"]);
        assert_eq!(funcs.iter().filter(|f| f.typed).count(), 1);
        assert!(funcs[0].typed);

        let brief = host
            .brief(BriefRequest {
                function: "explain".into(),
                doc: "look".into(),
                state: json!({ "page": "look" }),
                selection: None,
                question: String::new(),
            })
            .await
            .unwrap();
        assert!(!brief.draft);
        assert!(brief.context.contains("外觀"));
        assert!(brief.context.contains("sakuramatcha"));
        assert!(brief.context.contains("模型等級"));
        assert!(brief.context.contains("私有資料夾備份狀態"));
        assert!(brief.rules.contains("唯讀"));
        assert!(brief.message.contains("外觀"));
    }
}
