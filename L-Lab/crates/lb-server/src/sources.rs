//! Native LoreForge ecosystem bridges for L-Lab:
//! - L-Echo live focus host (`lore_shell::focus::Host`): discuss a new study or active study
//!   directly with L-Echo and receive confirmed Markdown drafts back via `/api/lore/turn`.
//! - L-Council read-only meeting importer (`private/LoreCouncil/meetings/`).
//! - L-Chron read-only project list (`private/LoreChron/`).
//! - Whitelisted sibling app launcher (`L-Echo`, `L-Council`, `L-Chron`).

use std::path::Path;
use std::sync::Arc;

use lb_core::stats::summarize_study;
use lb_core::types::PlanVersion;
use lore_shell::focus::{
    Brief, BriefRequest, Function, Fut, Host, Kind, MAX_HISTORY, Needs, Turn, TurnDone,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::Shared;

pub const NEW_STUDY_DOC: &str = "new-study";
const DRAFT_MARK: &str = "〔研究草案〕";
const NOTE_MARK: &str = "〔筆記更新〕";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EchoDraftState {
    pub topic: String,
    pub turns: Vec<Turn>,
    pub draft_markdown: Option<String>,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CouncilMeetingSummary {
    pub id: String,
    pub title: String,
    pub scene: String,
    pub scene_name: String,
    pub purpose: String,
    pub created: String,
    pub item_count: usize,
    pub closing_items: Vec<String>,
    pub markdown: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChronProjectSummary {
    pub id: String,
    pub name: String,
    pub description: String,
    pub tags: Vec<String>,
    pub created: String,
}

// ───────────────────────────── L-Echo Focus Host ─────────────────────────────

pub struct LabEchoHost {
    shared: Shared,
}

impl LabEchoHost {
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

fn wants_study_draft(q: &str) -> bool {
    let low = q.to_lowercase();
    [
        "整理成研究",
        "整理成草案",
        "整理成計畫",
        "收斂成研究",
        "收斂成計畫",
        "寫成研究計畫",
        "建立研究草案",
        "幫我整理",
        "產出草案",
        "draft study",
    ]
    .iter()
    .any(|w| low.contains(w))
}

impl Host for LabEchoHost {
    fn functions(&self, doc: &str, _state: &Value) -> Vec<Function> {
        if doc == NEW_STUDY_DOC {
            return vec![
                fn_talk("discuss", "討論新研究", "spark", true),
                fn_talk("draft", "整理成研究草案", "file", false),
            ];
        }
        if !doc.trim().is_empty() && self.shared.store.load_study(doc).is_ok() {
            return vec![
                fn_talk("discuss", "討論此研究", "spark", true),
                fn_talk("append-note", "整理進研究筆記", "pen", false),
            ];
        }
        vec![fn_talk("discuss", "討論新研究", "spark", true)]
    }

    fn brief(&self, req: BriefRequest) -> Fut<Brief> {
        let s = self.shared.clone();
        Box::pin(async move {
            let hosts = s.store.list_hosts().unwrap_or_default();
            let datasets = s.store.list_datasets().unwrap_or_default();
            let env_ctx = format!(
                "可用主機：{}\n已登記資料集：{}",
                if hosts.is_empty() {
                    "本機 Mac".into()
                } else {
                    hosts
                        .iter()
                        .map(|h| h.name.as_str())
                        .collect::<Vec<_>>()
                        .join("、")
                },
                if datasets.is_empty() {
                    "尚未登記".into()
                } else {
                    datasets
                        .iter()
                        .map(|d| format!("{} (${})", d.name, d.default_env_var))
                        .collect::<Vec<_>>()
                        .join("、")
                }
            );

            // 1. New study brainstorming / drafting mode
            if req.doc.is_empty() || req.doc == NEW_STUDY_DOC {
                let draft_state = s
                    .echo_draft
                    .lock()
                    .map(|g| g.clone())
                    .unwrap_or_default();
                let history: Vec<Turn> = draft_state
                    .turns
                    .iter()
                    .rev()
                    .take(MAX_HISTORY)
                    .cloned()
                    .collect::<Vec<_>>()
                    .into_iter()
                    .rev()
                    .collect();

                let mut ctx = format!("〔L-Lab 新研究發想〕\n{env_ctx}\n");
                if !draft_state.topic.trim().is_empty() {
                    ctx.push_str(&format!("作者想探討的起點：{}\n", draft_state.topic.trim()));
                }
                if let Some(prev) = &draft_state.draft_markdown {
                    ctx.push_str(&format!("\n目前草案：\n{prev}\n"));
                }

                let is_draft = req.function == "draft" || wants_study_draft(&req.question);
                if is_draft {
                    let msg = if req.question.trim().is_empty() {
                        "請把我們剛才的討論整理成一份可以直接建立 L-Lab 研究的 Markdown 草案。".into()
                    } else {
                        req.question.clone()
                    };
                    return Ok(Brief {
                        rules: "使用台灣繁體中文，術語保留英文。直接輸出乾淨的 Markdown 研究草案，不要前言或結語：\n\
                                第一行用 `# 研究名稱`（精簡明確）；\n\
                                接著 `## 研究假說`（1–2 句）；\n\
                                接著 `## 預計實驗`（用 `- E1：...`、`- E2：...` 條列對照組與改進組）；\n\
                                接著 `## 評測指標與資料`（條列主要指標與所需資料來源）。"
                            .into(),
                        context: ctx,
                        message: msg,
                        history,
                        persona: false,
                        draft: true,
                        draft_mark: String::new(),
                        draft_record: Value::Null,
                        record: json!({ "kind": "new_study_draft" }),
                    });
                }

                let msg = if req.question.trim().is_empty() {
                    if draft_state.topic.trim().is_empty() {
                        "我想開始一個新的實驗研究，幫我從問題、資料與對照實驗一起發想。".into()
                    } else {
                        format!("我想針對「{}」設計一個新研究，幫我一起釐清方向、資料與對照實驗。", draft_state.topic.trim())
                    }
                } else {
                    req.question.clone()
                };

                return Ok(Brief {
                    rules: format!(
                        "使用台灣繁體中文，以研究夥伴口吻簡潔討論（3 到 6 句，每次最多提 1–2 個關鍵釐清問題），協助收斂研究問題、資料切分、基準實驗（E1）與改進組（E2）。\
                         只有當作者明確要求整理成草案或建立研究時，才以「{DRAFT_MARK}」開頭直接輸出 Markdown 草案（# 研究名稱、## 研究假說、## 預計實驗 - E1 / - E2、## 評測指標），不要假稱已存檔。"
                    ),
                    context: ctx,
                    message: msg,
                    history,
                    persona: true,
                    draft: false,
                    draft_mark: DRAFT_MARK.into(),
                    draft_record: json!({ "kind": "new_study_draft" }),
                    record: json!({ "kind": "new_study_chat" }),
                });
            }

            // 2. Existing study discussion / note update
            let bundle = s
                .store
                .load_study(&req.doc)
                .map_err(|_| (404u16, "找不到這項研究".to_string()))?;
            let stats = summarize_study(&bundle, None);
            let latest_md = bundle
                .plans
                .last()
                .map(|p| p.markdown.as_str())
                .unwrap_or("");
            let exp_lines: String = stats
                .experiments
                .iter()
                .map(|e| format!("- {} {}：{}", e.exp_id, e.title, e.primary_display))
                .collect::<Vec<_>>()
                .join("\n");
            let ctx = format!(
                "〔L-Lab 研究：{}〕\n摘要：{}\n{env_ctx}\n\n實驗進度：\n{}\n\n目前研究筆記：\n{}",
                bundle.study.name,
                bundle.study.summary,
                if exp_lines.is_empty() { "尚無實驗" } else { &exp_lines },
                latest_md.chars().take(4000).collect::<String>()
            );

            let is_note = req.function == "append-note";
            if is_note {
                return Ok(Brief {
                    rules: "使用台灣繁體中文，術語保留英文。將討論收斂為一份可直接更新到 L-Lab 研究筆記的精簡 Markdown（保留既有重要脈絡，補上新結論與下一步實驗），不要前言。".into(),
                    context: ctx,
                    message: if req.question.trim().is_empty() {
                        "整理成最新研究筆記。".into()
                    } else {
                        req.question.clone()
                    },
                    history: vec![],
                    persona: false,
                    draft: true,
                    draft_mark: String::new(),
                    draft_record: Value::Null,
                    record: json!({ "kind": "study_note_draft", "study_id": bundle.study.id }),
                });
            }

            Ok(Brief {
                rules: format!(
                    "使用台灣繁體中文與研究者討論這項實驗的結果、誤差分析或下一組改進方向（3 到 6 句）。\
                     當作者要求記進研究筆記時，以「{NOTE_MARK}」開頭直接輸出要存進筆記的 Markdown 內容。"
                ),
                context: ctx,
                message: if req.question.trim().is_empty() {
                    "幫我檢視目前實驗進度與下一步建議。".into()
                } else {
                    req.question.clone()
                },
                history: vec![],
                persona: true,
                draft: false,
                draft_mark: NOTE_MARK.into(),
                draft_record: json!({ "kind": "study_note_draft", "study_id": bundle.study.id }),
                record: json!({ "kind": "study_chat", "study_id": bundle.study.id }),
            })
        })
    }

    fn turn(&self, done: TurnDone) -> Fut<()> {
        let s = self.shared.clone();
        Box::pin(async move {
            if done.answer.trim().is_empty() {
                return Err((502u16, "模型沒有回任何內容，沒有儲存；請再試一次".to_string()));
            }
            let kind = done
                .record
                .get("kind")
                .and_then(|v| v.as_str())
                .unwrap_or("new_study_chat");
            let now = chrono::Utc::now().to_rfc3339();

            match kind {
                "new_study_draft" => {
                    if let Ok(mut g) = s.echo_draft.lock() {
                        if !done.question.trim().is_empty() {
                            g.turns.push(Turn {
                                role: "user".into(),
                                text: done.question.trim().to_string(),
                            });
                        }
                        g.turns.push(Turn {
                            role: "assistant".into(),
                            text: done.answer.trim().to_string(),
                        });
                        g.draft_markdown = Some(done.answer.trim().to_string());
                        g.updated_at = now;
                    }
                }
                "new_study_chat" => {
                    if let Ok(mut g) = s.echo_draft.lock() {
                        if !done.question.trim().is_empty() {
                            g.turns.push(Turn {
                                role: "user".into(),
                                text: done.question.trim().to_string(),
                            });
                        }
                        g.turns.push(Turn {
                            role: "assistant".into(),
                            text: done.answer.trim().to_string(),
                        });
                        g.updated_at = now;
                    }
                }
                "study_note_draft" => {
                    let _lock = crate::research::WRITE.lock().await;
                    let sid = done
                        .record
                        .get("study_id")
                        .and_then(|v| v.as_str())
                        .unwrap_or(done.doc.as_str());
                    let mut bundle = s
                        .store
                        .load_study(sid)
                        .map_err(|_| (404u16, "找不到對應的研究".to_string()))?;
                    let next_ver = bundle.plans.last().map(|p| p.version + 1).unwrap_or(1);
                    let prev_hyp = bundle
                        .plans
                        .last()
                        .map(|p| p.hypothesis.clone())
                        .unwrap_or_else(|| bundle.study.summary.clone());
                    let prev_vars = bundle
                        .plans
                        .last()
                        .map(|p| p.variables.clone())
                        .unwrap_or_default();
                    let prev_metrics = bundle
                        .plans
                        .last()
                        .map(|p| p.metrics_plan.clone())
                        .unwrap_or_default();
                    bundle.plans.push(PlanVersion {
                        version: next_ver,
                        created_at: now.clone(),
                        title: format!("{} 筆記 v{next_ver}", bundle.study.name),
                        hypothesis: prev_hyp,
                        variables: prev_vars,
                        metrics_plan: prev_metrics,
                        markdown: done.answer.trim().to_string(),
                        synced_hosts: vec![],
                    });
                    bundle.study.updated_at = now;
                    s.store
                        .save_study(&bundle)
                        .map_err(|e| (500u16, e.to_string()))?;
                }
                _ => {}
            }
            Ok(())
        })
    }
}

// ───────────────────────────── L-Council Reader ─────────────────────────────

#[derive(Deserialize, Default)]
struct RawCouncilTopic {
    #[serde(default)]
    app: String,
    #[serde(default)]
    doc: String,
    #[serde(default)]
    title: String,
}

#[derive(Deserialize, Default)]
struct RawCouncilMeeting {
    #[serde(default)]
    id: String,
    #[serde(default)]
    topic: RawCouncilTopic,
    #[serde(default)]
    purpose: String,
    #[serde(default)]
    created: String,
    #[serde(default)]
    scene: String,
}

#[derive(Deserialize, Default)]
struct RawMinuteItem {
    #[serde(default)]
    at: String,
    #[serde(default)]
    text: String,
}

#[derive(Deserialize, Default)]
struct RawMinutes {
    #[serde(default)]
    items: Vec<RawMinuteItem>,
}

fn council_scene_label(scene: &str, app: &str) -> (&'static str, &'static str) {
    match scene {
        "idea" => ("idea", "研究發想"),
        "project" => ("project", "專案"),
        "talk" => ("talk", "討論"),
        "plan" => ("plan", "寫計劃書"),
        "revise" => ("revise", "改論文"),
        _ => {
            if app == "lc" || app.is_empty() {
                ("talk", "討論")
            } else {
                ("revise", "改論文")
            }
        }
    }
}

pub fn read_council_meetings_dir(council_dir: &Path) -> Result<Vec<CouncilMeetingSummary>, String> {
    let meetings_dir = council_dir.join("meetings");
    let rd = match std::fs::read_dir(&meetings_dir) {
        Ok(rd) => rd,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(format!("讀不到 L-Council 的會議：{e}。請檢查資料夾權限")),
    };
    let mut out = Vec::new();
    for entry in rd.flatten() {
        let dir = entry.path();
        if !dir.is_dir() {
            continue;
        }
        let mt_path = dir.join("meeting.toml");
        let Ok(raw_toml) = std::fs::read_to_string(&mt_path) else {
            continue;
        };
        let Ok(m) = toml::from_str::<RawCouncilMeeting>(&raw_toml) else {
            continue;
        };
        let id = if m.id.trim().is_empty() {
            entry.file_name().to_string_lossy().into_owned()
        } else {
            m.id.trim().to_string()
        };
        let title = if !m.topic.title.trim().is_empty() {
            m.topic.title.trim().to_string()
        } else if !m.purpose.trim().is_empty() {
            m.purpose
                .lines()
                .map(str::trim)
                .find(|l| !l.is_empty())
                .unwrap_or(&id)
                .chars()
                .take(48)
                .collect()
        } else if !m.topic.doc.trim().is_empty() {
            m.topic.doc.trim().to_string()
        } else {
            id.clone()
        };

        let minutes: RawMinutes = std::fs::read_to_string(dir.join("minutes.json"))
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();

        let closing_items: Vec<String> = minutes
            .items
            .iter()
            .filter_map(|i| {
                let t = i.text.trim();
                t.strip_prefix("【整理】")
                    .map(|rest| rest.trim().to_string())
            })
            .filter(|s| !s.is_empty())
            .collect();

        let (scene_id, scene_name) = council_scene_label(m.scene.trim(), m.topic.app.trim());

        let mut md = format!("# {title}\n\n");
        if !m.purpose.trim().is_empty() {
            md.push_str(&format!("## 研究方向與目的\n{}\n\n", m.purpose.trim()));
        }
        if !closing_items.is_empty() {
            md.push_str("## L-Council 圓桌結論\n");
            for item in &closing_items {
                md.push_str(&format!("- {item}\n"));
            }
            md.push('\n');
        } else if !minutes.items.is_empty() {
            md.push_str("## L-Council 討論重點\n");
            for item in minutes.items.iter().take(12) {
                let t = item.text.trim();
                if !t.is_empty() {
                    let prefix = if item.at.len() >= 16 { &item.at[11..16] } else { "" };
                    if prefix.is_empty() {
                        md.push_str(&format!("- {t}\n"));
                    } else {
                        md.push_str(&format!("- [{prefix}] {t}\n"));
                    }
                }
            }
            md.push('\n');
        }

        out.push(CouncilMeetingSummary {
            id,
            title,
            scene: scene_id.into(),
            scene_name: scene_name.into(),
            purpose: m.purpose.trim().to_string(),
            created: m.created.trim().to_string(),
            item_count: minutes.items.len(),
            closing_items,
            markdown: md.trim_end().to_string(),
        });
    }
    out.sort_by(|a, b| b.created.cmp(&a.created));
    Ok(out)
}

pub fn list_council_meetings(
    home: Option<&lore_home::Home>,
    mock_mode: bool,
) -> Result<Vec<CouncilMeetingSummary>, String> {
    if mock_mode {
        return Ok(vec![
            CouncilMeetingSummary {
                id: "m-demo-boundary".into(),
                title: "輕量多尺度分割模型：邊界誤差消融討論".into(),
                scene: "idea".into(),
                scene_name: "研究發想".into(),
                purpose: "討論在細長邊界樣本上結合 Boundary Loss 與跨中心外部驗證的實驗設計。".into(),
                created: "2026-12-20T14:30:00Z".into(),
                item_count: 6,
                closing_items: vec![
                    "結論：固定三組隨機種子 (42, 43, 44) 做配對檢定，避免單次結果波動。".into(),
                    "待辦：先跑標準 U-Net 基準 (E1)，再疊加 Boundary Loss λ=0.3 (E2)。".into(),
                ],
                markdown: "# 輕量多尺度分割模型：邊界誤差消融討論\n\n## 研究方向與目的\n討論在細長邊界樣本上結合 Boundary Loss 與跨中心外部驗證的實驗設計。\n\n## L-Council 圓桌結論\n- 結論：固定三組隨機種子 (42, 43, 44) 做配對檢定，避免單次結果波動。\n- 待辦：先跑標準 U-Net 基準 (E1)，再疊加 Boundary Loss λ=0.3 (E2)。".into(),
            },
            CouncilMeetingSummary {
                id: "m-demo-robot".into(),
                title: "機械臂視覺抓取策略：Sim2Real 領域隨機化".into(),
                scene: "project".into(),
                scene_name: "專案".into(),
                purpose: "規劃仿真到實體機械臂的光照與摩擦係數隨機化對照實驗。".into(),
                created: "2026-12-18T09:15:00Z".into(),
                item_count: 4,
                closing_items: vec![
                    "決定：先驗證純光照隨機化 (E1)，再加入接觸摩擦與延遲擾動 (E2)。".into(),
                ],
                markdown: "# 機械臂視覺抓取策略：Sim2Real 領域隨機化\n\n## 研究方向與目的\n規劃仿真到實體機械臂的光照與摩擦係數隨機化對照實驗。\n\n## L-Council 圓桌結論\n- 決定：先驗證純光照隨機化 (E1)，再加入接觸摩擦與延遲擾動 (E2)。".into(),
            },
        ]);
    }
    let Some(dir) = home.and_then(|h| h.app_dir("LoreCouncil")) else {
        return Ok(vec![]);
    };
    read_council_meetings_dir(&dir)
}

// ───────────────────────────── L-Chron Reader ─────────────────────────────

pub fn list_chron_projects(
    chron_dir: Option<&Path>,
    mock_mode: bool,
) -> Result<Vec<ChronProjectSummary>, String> {
    if mock_mode {
        return Ok(vec![
            ChronProjectSummary {
                id: "p_demo_seg".into(),
                name: "多尺度邊界分割論文投稿".into(),
                description: "完成 E1–E3 實驗與外部泛化表格後整理送審稿。".into(),
                tags: vec!["研究".into(), "論文".into()],
                created: "2026-12-01".into(),
            },
            ChronProjectSummary {
                id: "p_demo_robot".into(),
                name: "機械臂抓取控制原型".into(),
                description: "整合 JAX 策略訓練與實體機測試紀錄。".into(),
                tags: vec!["機器人".into()],
                created: "2026-12-10".into(),
            },
        ]);
    }
    let Some(dir) = chron_dir else {
        return Ok(vec![]);
    };
    let fail = |e: lore_chron::Error| format!("讀不到 L-Chron 的專案：{e}。請開 L-Chron 檢查");
    let projects = lore_chron::store::Store::open(dir).map_err(fail)?.projects().map_err(fail)?;
    Ok(projects
        .into_iter()
        .filter(|p| !p.archived)
        .map(|p| ChronProjectSummary {
            id: p.id,
            name: p.name,
            description: p.description,
            tags: p.tags,
            created: p.created.to_string(),
        })
        .collect())
}

// ───────────────────────────── Sibling App Launcher ─────────────────────────────

pub fn open_sibling_app(app_id: &str, isolated: bool) -> Result<String, String> {
    let app_name = match app_id {
        "le" => "L-Echo",
        "lc" => "L-Council",
        "ch" => "L-Chron",
        _ => return Err("只允許開啟 L-Echo、L-Council 或 L-Chron".into()),
    };
    if isolated {
        return Ok(format!("範例模式：模擬開啟 {app_name}"));
    }
    #[cfg(target_os = "macos")]
    {
        let status = std::process::Command::new("open")
            .args(["-a", app_name])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .map_err(|e| format!("無法開啟 {app_name}：{e}"))?;
        if status.success() {
            Ok(format!("已開啟 {app_name}"))
        } else {
            Err(format!("找不到 {app_name}.app，請先安裝該應用程式"))
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        Err(format!("請手動開啟 {app_name}"))
    }
}

#[cfg(test)]
mod tests {
    #[tokio::test]
    async fn a_study_note_waits_for_the_study_being_written() {
        let dir = tempfile::tempdir().unwrap();
        let d = dir.path();
        let shared = crate::mock_state(None, d.join("p"), d.join("l"), d.join("w"), None).unwrap();
        let host = super::LabEchoHost::new(shared);
        let done = serde_json::from_value(serde_json::json!({ "function": "f", "answer": "note", "record": { "kind": "study_note_draft", "study_id": "study_seg_bench" } })).unwrap();
        let lock = crate::research::WRITE.lock().await;
        let turn = lore_shell::focus::Host::turn(&*host, done);
        tokio::pin!(turn);
        assert!(tokio::time::timeout(std::time::Duration::from_millis(100), &mut turn).await.is_err());
        drop(lock);
        assert!(turn.await.is_ok());
    }

    use super::*;

    #[test]
    fn reads_council_meetings_and_extracts_closing_minutes() {
        let dir = tempfile::tempdir().unwrap();
        let mdir = dir.path().join("meetings").join("m-test-1");
        std::fs::create_dir_all(&mdir).unwrap();
        std::fs::write(
            mdir.join("meeting.toml"),
            r#"
id = "m-test-1"
purpose = "驗證輕量架構在跨資料集的穩定性"
created = "2026-12-21T10:00:00Z"
scene = "idea"

[topic]
app = "lc"
doc = "m-test-1"
title = "輕量架構發想會議"
"#,
        )
        .unwrap();
        std::fs::write(
            mdir.join("minutes.json"),
            r#"{
  "items": [
    { "at": "2026-12-21T10:05:00Z", "text": "討論模型參數量上限" },
    { "at": "2026-12-21T10:20:00Z", "text": "【整理】結論：採用三組種子配對 t 檢定" }
  ]
}"#,
        )
        .unwrap();

        let list = read_council_meetings_dir(dir.path()).unwrap();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].title, "輕量架構發想會議");
        assert_eq!(list[0].scene_name, "研究發想");
        assert_eq!(list[0].closing_items.len(), 1);
        assert!(list[0].markdown.contains("三組種子配對 t 檢定"));
    }

    #[test]
    fn a_list_that_cannot_be_read_is_not_an_empty_one() {
        let dir = tempfile::tempdir().unwrap();
        assert!(read_council_meetings_dir(dir.path()).unwrap().is_empty());
        std::fs::write(dir.path().join("meetings"), "a file, not a folder").unwrap();
        assert!(read_council_meetings_dir(dir.path()).is_err());
        assert!(list_chron_projects(Some(&dir.path().join("meetings")), false).is_err());
    }
}
