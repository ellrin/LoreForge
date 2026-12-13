//! What L-Slide offers through L-Echo while it is in front (`lore_shell::focus`): 改這頁, which
//! hands the current slide over exactly like the thumbnail menu's 交給 L-Echo (the page does it).
//!
//! The page reports `{doc: deck name, title, state: {slide: uid, n}}` (`LoreShell.focus`).

use lore_shell::focus::{Brief, BriefRequest, Function, Fut, Host, Kind, Needs, TurnDone};
use serde_json::Value;

/// L-Slide as a [`Host`]: mode functions (改這頁, 寫講者備註, 拆成卡片), no talk functions.
pub struct SlideHost;

impl Host for SlideHost {
    fn functions(&self, doc: &str, state: &Value) -> Vec<Function> {
        let slide = state.get("slide").and_then(Value::as_str).unwrap_or("");
        if doc.is_empty() || slide.is_empty() {
            return Vec::new();
        }
        vec![
            Function { id: "page".into(), label: "改這頁".into(), icon: "pen".into(), kind: Kind::Mode, needs: Needs::Doc, typed: false },
            Function { id: "notes".into(), label: "寫講者備註".into(), icon: "file".into(), kind: Kind::Mode, needs: Needs::Doc, typed: false },
            Function { id: "cards".into(), label: "拆成卡片".into(), icon: "layers".into(), kind: Kind::Mode, needs: Needs::Doc, typed: false },
        ]
    }

    fn brief(&self, req: BriefRequest) -> Fut<Brief> {
        let _ = req;
        Box::pin(async { Err((404, "沒有這個功能".to_string())) })
    }

    fn turn(&self, done: TurnDone) -> Fut<()> {
        let _ = done;
        Box::pin(async { Err((404, "沒有這個功能".to_string())) })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn page_function_only_with_a_deck_and_a_slide() {
        let h = SlideHost;
        let f = h.functions("talk", &json!({"slide": "s1", "n": 1}));
        assert_eq!(f.len(), 3);
        assert_eq!((f[0].id.as_str(), f[0].label.as_str(), f[0].icon.as_str(), f[0].kind, f[0].needs, f[0].typed), ("page", "改這頁", "pen", Kind::Mode, Needs::Doc, false));
        assert_eq!((f[1].id.as_str(), f[1].label.as_str(), f[1].icon.as_str(), f[1].kind, f[1].needs, f[1].typed), ("notes", "寫講者備註", "file", Kind::Mode, Needs::Doc, false));
        assert_eq!((f[2].id.as_str(), f[2].label.as_str(), f[2].icon.as_str(), f[2].kind, f[2].needs, f[2].typed), ("cards", "拆成卡片", "layers", Kind::Mode, Needs::Doc, false));
        assert!(h.functions("", &json!({"slide": "s1"})).is_empty());
        assert!(h.functions("talk", &json!({"slide": ""})).is_empty());
        assert!(h.functions("talk", &json!({})).is_empty());
        assert!(h.functions("talk", &Value::Null).is_empty());
    }

    #[test]
    fn no_talk_functions() {
        let h = SlideHost;
        assert!(h.functions("talk", &json!({"slide": "s1"})).iter().all(|f| f.kind == Kind::Mode));
        let req = BriefRequest { function: "page".into(), doc: "talk".into(), state: Value::Null, selection: None, question: String::new() };
        let r = futures_lite_block(h.brief(req));
        assert_eq!(r.unwrap_err().0, 404);
        let done = TurnDone { function: "page".into(), doc: "talk".into(), record: Value::Null, question: String::new(), answer: String::new(), engine: String::new() };
        assert_eq!(futures_lite_block(h.turn(done)).unwrap_err().0, 404);
    }

    fn futures_lite_block<T>(f: Fut<T>) -> Result<T, lore_shell::focus::Refusal> {
        tokio::runtime::Builder::new_current_thread().build().unwrap().block_on(f)
    }
}
