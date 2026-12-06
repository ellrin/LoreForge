//! What L-Paper offers through L-Echo while it is in front (`lore_shell::focus`): 潤飾選段,
//! which hands the current selection over to L-Echo (`PCWrite.sendSelection()`).
//!
//! The page reports `{doc: "paper:<name>" | "docx:<id>" | "txt:<id>" | "note:<id>", title}` (`LoreFocus`).

use lore_shell::focus::{Brief, BriefRequest, Function, Fut, Host, Kind, Needs, TurnDone};
use serde_json::Value;

/// L-Paper as a [`Host`]: one mode function (`polish`), no talk functions.
pub struct PaperHost;

impl Host for PaperHost {
    fn functions(&self, doc: &str, _state: &Value) -> Vec<Function> {
        if doc.is_empty() {
            return Vec::new();
        }
        vec![Function {
            id: "polish".into(),
            label: "潤飾選段".into(),
            icon: "polish".into(),
            kind: Kind::Mode,
            needs: Needs::Selection,
            typed: false,
        }]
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
    fn polish_function_only_when_doc_is_open() {
        let h = PaperHost;
        let f = h.functions("paper:main", &Value::Null);
        assert_eq!(f.len(), 1);
        assert_eq!(
            (f[0].id.as_str(), f[0].label.as_str(), f[0].icon.as_str(), f[0].kind, f[0].needs, f[0].typed),
            ("polish", "潤飾選段", "polish", Kind::Mode, Needs::Selection, false)
        );
        assert!(!h.functions("docx:1", &json!({})).is_empty());
        assert!(h.functions("", &Value::Null).is_empty());
        assert!(h.functions("", &json!({"x": 1})).is_empty());
    }

    #[test]
    fn no_talk_functions() {
        let h = PaperHost;
        assert!(h.functions("paper:main", &Value::Null).iter().all(|f| f.kind == Kind::Mode));
        let req = BriefRequest {
            function: "polish".into(),
            doc: "paper:main".into(),
            state: Value::Null,
            selection: None,
            question: String::new(),
        };
        assert_eq!(block(h.brief(req)).unwrap_err().0, 404);
        let done = TurnDone {
            function: "polish".into(),
            doc: "paper:main".into(),
            record: Value::Null,
            question: String::new(),
            answer: String::new(),
            engine: String::new(),
        };
        assert_eq!(block(h.turn(done)).unwrap_err().0, 404);
    }

    fn block<T>(f: Fut<T>) -> Result<T, lore_shell::focus::Refusal> {
        tokio::runtime::Builder::new_current_thread().build().unwrap().block_on(f)
    }
}
