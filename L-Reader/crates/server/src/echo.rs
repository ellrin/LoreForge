//! What L-Reader offers through L-Echo (`lore_shell::focus`, `docs/echo-focus.md`): the small
//! model work on an open paper goes through L-Echo (翻譯, 解釋, 摘要, 問這篇); L-Reader supplies
//! the context and keeps the record (`chat.json`, the same file 問這篇 shows). The large jobs
//! (做成簡報, 寫 review) stay in the app.
//!
//! The page reports `{doc: sha, title, state: {page, paragraph?}}` (`LoreShell.focus`).

use std::sync::Arc;

use lore_shell::focus::{Brief, BriefRequest, Function, Fut, Host, TurnDone};
use serde_json::Value;

use crate::Shared;

/// L-Reader as a [`Host`].
pub struct ReaderHost {
    pub(crate) shared: Shared,
}

impl ReaderHost {
    pub fn new(shared: Shared) -> Arc<ReaderHost> {
        Arc::new(ReaderHost { shared })
    }
}

impl Host for ReaderHost {
    fn functions(&self, doc: &str, state: &Value) -> Vec<Function> {
        // STUB (frozen seam): the package "L-Reader host" writes it.
        let _ = (&self.shared, doc, state);
        Vec::new()
    }

    fn brief(&self, req: BriefRequest) -> Fut<Brief> {
        // STUB (frozen seam)
        let _ = req;
        Box::pin(async { Err((404, "尚未實作".to_string())) })
    }

    fn turn(&self, done: TurnDone) -> Fut<()> {
        // STUB (frozen seam)
        let _ = done;
        Box::pin(async { Err((404, "尚未實作".to_string())) })
    }
}
