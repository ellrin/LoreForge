//! L-Echo focus host (`docs/echo-focus.md`, `lore_shell::focus::Host`) for L-Council.
//!
//! When an L-Council meeting window is in front (or invokes L-Echo via `POST /api/lore/invoke`),
//! L-Echo displays two native L-Council actions:
//! - `share` (`Kind::Talk`, `draft = true`, `typed = true`): L-Echo organizes what the author
//!   wants to share (including the latest uploaded meeting file context) against the meeting's
//!   context, shows the draft for the author to confirm before anything reaches cloud seats, and
//!   on confirmation delivers it via `POST /api/lore/turn` straight into every KOL's RAG buffer.
//! - `add-file` (`Kind::Mode`): asks the L-Council page to open the file picker + local security
//!   confirmation dialog to share a local PDF/document into the meeting.

use lc_core::{RoleKind, Room, Store};
use lore_shell::focus::{Brief, BriefRequest, Function, Fut, Host, Kind, Needs, TurnDone};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::sync::Arc;

/// Max characters read from the latest uploaded meeting file (carried over from `/api/echo/chat`:
/// without it L-Echo cannot summarize the file just attached to the meeting).
const LATEST_FILE_CHARS: usize = 6_000;

/// Carried over from `/api/echo/chat`: without explicit direct-summary and anti-rhetorical-question
/// rules, L-Echo stalls by asking what to emphasize instead of producing dense structured notes for AI seats.
const SHARE_RULES: &str = "你是這場 L-Council 會議的一員，負責直接幫作者整理資料並傳遞給桌上的 AI 專家席位（背後靈），不是在對人類聽眾演講。\n\
規則：\n\
1. 請用台灣繁體中文（保留英文專有名詞與關鍵數據）直接執行作者要求，一次輸出完整、高密度的結構化整理（實驗設計、量測方法、跨時段對應方式、關鍵數據等），讓各領域專家的背後靈能直接吸收並回答作者的問題；禁止反問作者「你想強調哪一塊」、禁止說教或嫌範圍太廣。\n\
2. 你有權限透過確認草稿把整理好的內容直接傳給全場與會人員，所以不要問「你手邊有資料嗎」或拒絕傳遞，直接整理好交出來即可。\n\
3. 不要加入未確認的推測；若內容含個人隱私或敏感證件資訊，請主動省略。";

pub struct CouncilHost {
    store: Arc<dyn Store>,
    room: Arc<dyn Room>,
    cache: PathBuf,
}

pub fn host(store: Arc<dyn Store>, room: Arc<dyn Room>, cache: PathBuf) -> Arc<dyn Host> {
    Arc::new(CouncilHost { store, room, cache })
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
        let cache = self.cache.clone();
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
            if let Some(speech) = req.state.get("speech").and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) {
                let recent: String = speech.chars().take(300).collect();
                ctx.push_str(&format!("\n目前會議剛講到：{recent}\n"));
            }
            if !minutes.items.is_empty() {
                ctx.push_str("\n近期會議重點：\n");
                for it in minutes.items.iter().rev().take(8).rev() {
                    ctx.push_str(&format!("- {}\n", it.text.trim()));
                }
            }
            // Carry over echo_chat's latest-file rule: inject the first 6,000 chars of the latest
            // uploaded meeting file so L-Echo can summarize it directly for AI specialist seats.
            if let Some(last_file) = meeting.contents.last().cloned() {
                let title = last_file.title.clone();
                let text = tokio::task::spawn_blocking(move || crate::contents::text(&cache, &last_file))
                    .await
                    .ok()
                    .and_then(Result::ok);
                if let Some(full) = text {
                    let snippet: String = full.trim().chars().take(LATEST_FILE_CHARS).collect();
                    if !snippet.is_empty() {
                        ctx.push_str(&format!("\n目前會議最新加入的檔案《{title}》內容節錄：\n{snippet}\n"));
                    }
                }
            }
            let message = if req.question.trim().is_empty() {
                "請幫我把剛才整理的資料或筆記，整理成一段精簡、可直接分享給這場會議所有專家閱讀的背景重點。".to_string()
            } else {
                req.question.trim().to_string()
            };
            Ok(Brief {
                rules: SHARE_RULES.into(),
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
            let id = if !done.doc.trim().is_empty() {
                done.doc.trim().to_string()
            } else {
                done.record.get("meeting").and_then(Value::as_str).unwrap_or("").trim().to_string()
            };
            if id.is_empty() {
                return Err((400, "沒有指定要分享的會議。".into()));
            }
            let title = if done.question.trim().is_empty() {
                "Echo 分享".to_string()
            } else {
                let q: String = done.question.trim().chars().take(24).collect();
                format!("Echo：{q}")
            };
            room.share(&id, &title, &done.answer, None).await.map_err(|e| (400, e.to_string()))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::{Kit, call};
    use axum::http::StatusCode;
    use lc_core::Content;

    #[test]
    fn functions_require_an_open_meeting() {
        let kit = Kit::new();
        let h = CouncilHost {
            store: kit.shared.cx.store.clone(),
            room: kit.shared.room.clone(),
            cache: kit.shared.cache.clone(),
        };
        assert!(h.functions("", &Value::Null).is_empty());
        assert!(h.functions("   ", &Value::Null).is_empty());
        let fns = h.functions("m0sample", &Value::Null);
        assert_eq!(fns.len(), 2);
        assert_eq!((fns[0].id.as_str(), fns[0].kind, fns[0].typed), ("share", Kind::Talk, true));
        assert_eq!((fns[1].id.as_str(), fns[1].kind, fns[1].typed), ("add-file", Kind::Mode, false));
    }

    #[tokio::test]
    async fn brief_injects_latest_file_up_to_6000_chars_and_anti_rhetorical_rules() {
        let kit = Kit::new();
        let mid = kit.fakes.store.meetings().unwrap()[0].id.clone();
        // Write a real temp file longer than 6,000 chars and attach it as meeting.contents.last().
        let file_path = kit.dir.path().join("experiment-notes.txt");
        let long_body = format!("HEAD-MARKER-{}-TAIL-OVERFLOW", "測".repeat(6_500));
        std::fs::write(&file_path, &long_body).unwrap();
        let content = crate::contents::add(&kit.shared.cache, &file_path);
        let mut meeting = kit.shared.cx.store.meeting(&mid).unwrap();
        meeting.contents.push(Content {
            id: "c0000000001".into(),
            path: "/nonexistent/earlier.txt".into(),
            title: "earlier.txt".into(),
            kind: "text".into(),
            pages: 0,
            chars: 10,
            note: String::new(),
        });
        meeting.contents.push(content);
        kit.shared.cx.store.update_meeting(&meeting).unwrap();

        let app = kit.app();
        let (status, v) = call(
            &app,
            "POST",
            "/api/lore/brief",
            Some(json!({
                "function": "share",
                "doc": mid,
                "state": { "speech": "剛才專家提到跨時段對照的方法" },
                "question": "整理這份檔案給全場專家"
            })),
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        let brief: Brief = serde_json::from_value(v).unwrap();
        assert!(brief.draft, "share always uses confirmation draft");
        assert!(brief.rules.contains("禁止反問作者"));
        assert!(brief.rules.contains("高密度的結構化整理"));
        assert!(brief.rules.contains("AI 專家席位"));
        assert!(brief.context.contains("剛才專家提到跨時段對照的方法"));
        assert!(brief.context.contains("目前會議最新加入的檔案《experiment-notes.txt》內容節錄："));
        assert!(brief.context.contains("HEAD-MARKER-"));
        assert!(!brief.context.contains("TAIL-OVERFLOW"), "file snippet must be capped at 6,000 chars");
    }

    #[tokio::test]
    async fn turn_delivers_confirmed_draft_to_room_and_isolated_invoke_never_launches_echo() {
        let kit = Kit::new();
        let mid = kit.fakes.store.meetings().unwrap()[0].id.clone();
        let app = kit.app();

        // Old ad-hoc /api/echo/chat is gone (converged into Focus + CouncilHost).
        assert!(!crate::api_routes().1.iter().any(|(_, p)| *p == "/api/echo/chat"));
        let (st_old, _) = call(&app, "POST", "/api/echo/chat", Some(json!({ "messages": [] }))).await;
        assert!(matches!(st_old, StatusCode::NOT_FOUND | StatusCode::METHOD_NOT_ALLOWED), "unexpected status: {st_old}");

        // Confirmed draft delivered via POST /api/lore/turn calls room.share cleanly.
        let (st_turn, body_turn) = call(
            &app,
            "POST",
            "/api/lore/turn",
            Some(json!({
                "function": "share",
                "doc": mid,
                "record": { "kind": "share", "meeting": mid },
                "question": "整理實驗數據",
                "answer": "實驗設計與關鍵數據摘要",
                "engine": "echo"
            })),
        )
        .await;
        assert_eq!((st_turn, body_turn), (StatusCode::OK, json!({ "ok": true })));

        // Isolated server returns 503 on invoke without ever touching real L-Echo.
        let (st_inv, _) = call(
            &app,
            "POST",
            "/api/lore/invoke",
            Some(json!({ "doc": mid, "title": "會議", "function": "share", "launch": true })),
        )
        .await;
        assert_eq!(st_inv, StatusCode::SERVICE_UNAVAILABLE);
    }
}
