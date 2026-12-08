//! L-Echo focus host (`docs/echo-focus.md`, `lore_shell::focus::Host`) for L-Council.
//!
//! When an L-Council meeting window is in front, L-Echo displays two native L-Council actions:
//! - `share` (`Kind::Talk`, `draft = true`, `typed = true`): L-Echo organizes what the author
//!   wants to share (from a file, L-Brain card, or note) against the meeting's context, shows the
//!   draft for the author to confirm before anything reaches cloud seats, and on confirmation
//!   delivers it via `POST /api/lore/turn` straight into every KOL's RAG buffer.
//! - `add-file` (`Kind::Mode`): asks the L-Council page to open the file picker + local security
//!   confirmation dialog to share a local PDF/document into the meeting.

use lc_core::{RoleKind, Room, Store};
use lore_shell::focus::{Brief, BriefRequest, Function, Fut, Host, Kind, Needs, TurnDone};
use serde_json::{Value, json};
use std::sync::Arc;

pub struct CouncilHost {
    store: Arc<dyn Store>,
    room: Arc<dyn Room>,
}

pub fn host(store: Arc<dyn Store>, room: Arc<dyn Room>) -> Arc<dyn Host> {
    Arc::new(CouncilHost { store, room })
}

impl Host for CouncilHost {
    fn functions(&self, doc: &str, _state: &Value) -> Vec<Function> {
        if doc.trim().is_empty() {
            return Vec::new();
        }
        vec![
            Function {
                id: "share".into(),
                label: "分享給會議".into(),
                icon: "share".into(),
                kind: Kind::Talk,
                needs: Needs::Doc,
                typed: true,
            },
            Function {
                id: "add-file".into(),
                label: "傳檔案給會議".into(),
                icon: "file".into(),
                kind: Kind::Mode,
                needs: Needs::Doc,
                typed: false,
            },
        ]
    }

    fn brief(&self, req: BriefRequest) -> Fut<Brief> {
        let store = self.store.clone();
        Box::pin(async move {
            if req.function != "share" {
                return Err((404, format!("L-Council 沒有這個功能：{}", req.function)));
            }
            let id = req.doc.trim();
            if id.is_empty() {
                return Err((400, "目前沒有開啟中的會議。".into()));
            }
            let meeting = store.meeting(id).map_err(|e| (404, e.to_string()))?;
            let minutes = store.model_minutes(id).unwrap_or_default();
            let experts: Vec<String> = meeting
                .seats
                .iter()
                .filter(|s| s.role.kind == RoleKind::Expert)
                .map(|s| if s.field.is_empty() { s.role.name.clone() } else { format!("{}（{}）", s.role.name, s.field) })
                .collect();
            let mut ctx = format!("會議議題：{}\n與會專家：{}\n", meeting.purpose.trim(), experts.join("、"));
            if !minutes.items.is_empty() {
                ctx.push_str("\n近期會議重點：\n");
                for it in minutes.items.iter().rev().take(8).rev() {
                    ctx.push_str(&format!("- {}\n", it.text.trim()));
                }
            }
            let message = if req.question.trim().is_empty() {
                "請幫我把剛才整理的資料或筆記，整理成一段精簡、可直接分享給這場會議所有專家閱讀的背景重點。".to_string()
            } else {
                req.question.trim().to_string()
            };
            Ok(Brief {
                rules: "你是協助作者把資料傳遞給 L-Council 會議專家的助手。請用台灣繁體中文整理成精簡的條列重點（保留英文專有名詞與關鍵數據），讓各領域專家的背後靈能直接吸收並回答作者的問題。不要加入未確認的推測；若內容含個人隱私或敏感證件資訊，請主動省略。".into(),
                context: ctx,
                message,
                history: Vec::new(),
                persona: true,
                // Always show L-Echo's confirmation draft UI before sending anything to cloud seats.
                draft: true,
                draft_mark: String::new(),
                draft_record: Value::Null,
                record: json!({ "kind": "share", "meeting": id }),
            })
        })
    }

    fn turn(&self, done: TurnDone) -> Fut<()> {
        let room = self.room.clone();
        Box::pin(async move {
            let id = done.doc.trim();
            if id.is_empty() {
                return Err((400, "沒有指定要分享的會議。".into()));
            }
            let title = if done.question.trim().is_empty() {
                "Echo 分享".to_string()
            } else {
                let q: String = done.question.trim().chars().take(24).collect();
                format!("Echo：{q}")
            };
            room.share(id, &title, &done.answer, None).await.map_err(|e| (400, e.to_string()))
        })
    }
}
