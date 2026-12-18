//! What L-Slide offers through L-Echo while it is in front (`lore_shell::focus`):
//!
//! - `page` (`Kind::Mode`): 改這頁 — hands the current slide over to L-Echo's visual page-edit mode.
//! - `notes` (`Kind::Talk`, `draft = true`): 寫講者備註 — reads the current slide's text & tables,
//!   drafts natural speaker notes in L-Echo, and saves them directly into `slide.notes` once confirmed.
//! - `cards` (`Kind::Talk`): 拆成重點 — reads the current slide's content and distills it into
//!   structured key takeaways / study card concepts in chat.
//!
//! The page reports `{doc: deck name, title, state: {slide: uid, n}}` (`LoreShell.focus`).

use std::sync::Arc;

use lore_canvas::{Kind as ObjKind, Op, Slide};
use lore_shell::focus::{Brief, BriefRequest, Function, Fut, Host, Kind, Needs, Refusal, TurnDone};
use serde_json::{Value, json};

use crate::Shared;

const NOTES_RULES: &str = "你正在協助作者撰寫投影片的講者備註（Speaker Notes）。\
根據這頁投影片的文字與結構，寫出自然好唸的口語講稿重點（台灣繁體中文，專有名詞保留英文），\
包含：開場銜接、核心要點說明、以及建議強調的關鍵數據或圖表觀察。3 到 6 句即可，不要加「講者備註：」前言或 Markdown 標題。";

const CARDS_RULES: &str = "你正在協助作者把這頁投影片拆解成清晰的知識重點（方便記憶或做成知識卡）。\
用台灣繁體中文（術語保留英文），挑出這頁最值得記住的 2 到 4 個核心概念，每個概念用一句精準定義加上一句關鍵直覺說明。";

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
}
