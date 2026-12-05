//! Package J1: L-Paper through its routes (docs/l-council.md §3): the list of papers, reading
//! one, a rewrite by its 潤飾 (`POST /api/polish`), writing a paragraph (`PUT
//! /api/papers/{name}/sections/{file}` with `base` and `source`), and 退回 through its review
//! record. A refusal of L-Paper is shown; nothing is ever saved somewhere else instead.
//!
//! Frozen: the name [`LPaper`], [`LPaper::new`], and `impl lc_core::Paper for LPaper`.

use std::sync::Arc;

/// L-Paper's address while it runs (`http://127.0.0.1:<port>`), or `None`.
pub type Base = Arc<dyn Fn() -> Option<String> + Send + Sync>;

pub struct LPaper {
    #[allow(dead_code)]
    http: Arc<dyn lore_research::Http>,
    #[allow(dead_code)]
    base: Base,
}

impl LPaper {
    /// Tests give `lore_research::MockHttp` and a fixed address.
    pub fn new(http: Arc<dyn lore_research::Http>, base: Base) -> LPaper {
        LPaper { http, base }
    }
}
