//! What L-Paper offers through L-Echo while it is in front (`lore_shell::focus`):
//!
//! - `ask` (`Kind::Talk`, `typed = true`): 問這篇 — answers writing / structure / phrasing questions
//!   using the selected passage (or the current cursor paragraph / paper metadata) together with the
//!   author's writing profile & style rules, while keeping the L-Echo character's personality.
//! - `diction` (`Kind::Talk`): 用字檢查 — runs `pc_core::check_text` against the selected text or
//!   current paragraph and suggests concrete word-choice / academic-tone improvements.
//! - `polish` (`Kind::Mode`, `Needs::Selection`): 潤飾選段 — opens L-Echo's inline rewrite panel
//!   (or suggests concrete rewrites for read-only fields like title/abstract).
//! - `todeck` (`Kind::Mode`, `Needs::Doc`, papers only): 轉投影片 — opens L-Paper's 做成簡報 flow.
//!
//! The page reports `{doc: "paper:<name>" | "docx:<id>" | "txt:<id>" | "note:<id>", title, state}` (`LoreFocus`).

use std::sync::Arc;

use lore_shell::focus::{Brief, BriefRequest, Function, Fut, Host, Kind, Needs, Refusal, TurnDone};
use pc_core::paper;
use serde_json::{Value, json};

use crate::Shared;

const CONTEXT_CUT: usize = 3000;
const STYLE_CUT: usize = 2200;

const ASK_RULES: &str = "你正在協助作者在 L-Paper 撰寫或修改文稿。回答時保持你的角色口氣，簡明直接、有建設性；\
除非作者要求改寫成特定語言，否則解說用台灣繁體中文，建議的論文改寫句則使用原稿語言。\
不要憑空捏造實驗數據或未提供的文獻引用。";

const DICTION_RULES: &str = "你正在協助作者做 L-Paper 的學術用字與語氣檢查。根據附上的原文、規則檢查結果與作者寫作規範，\
挑出最需要調整的冗詞、口語、模糊表達或違反用字清單的地方，給出「原句／原詞 → 建議改法」與簡短理由。\
如果原文沒有明顯用字問題，直接說明即可，不要硬挑毛病。";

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
    ];
    if doc.starts_with("paper:") {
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

async fn brief_of(s: &Shared, req: BriefRequest) -> Result<Brief, Refusal> {
    if req.doc.trim().is_empty() {
        return Err((400, "目前沒有開啟中的文件".into()));
    }
    let (title, scope, passage) = resolve_passage(s, &req).await;
    let loaded = s.loaded.read().await;
    let style_notes = loaded
        .workspace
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
            if let Some(prof) = loaded.profile.as_ref() {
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
        _ => Err((404, "沒有這個功能".into())),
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

    fn turn(&self, _done: TurnDone) -> Fut<()> {
        // L-Echo keeps the continuous cross-app conversation in memory; L-Paper does not need
        // a separate chat log file per paper.
        Box::pin(async { Ok(()) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn functions_adapt_to_doc_kind() {
        let paper_fns = functions_for("paper:main");
        assert_eq!(paper_fns.len(), 4);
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
            ("todeck", "轉投影片", Kind::Mode, Needs::Doc, false)
        );

        // Non-paper docs (Word / TXT / Notes) omit todeck so there are no broken buttons.
        let docx_fns = functions_for("docx:1");
        assert_eq!(docx_fns.len(), 3);
        assert!(docx_fns.iter().all(|f| f.id != "todeck"));
        assert!(functions_for("").is_empty());
    }
}
