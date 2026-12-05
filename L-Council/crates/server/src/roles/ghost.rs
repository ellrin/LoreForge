//! Package E: a seat's 背後靈 (`lc-ghost`): from the seat's knowledge and the last exchange, what to
//! append and what to ask the search person; too slow is `Link::Slow`, a failure `Link::Off`. No
//! conversation is kept. Also 整理 (`fold`).
//!
//! Frozen: the name [`CloudGhost`], [`CloudGhost::new`], and `impl lc_core::Ghost for CloudGhost`.

use crate::llm::Models;
use std::sync::Arc;

pub struct CloudGhost {
    #[allow(dead_code)]
    models: Arc<Models>,
}

impl CloudGhost {
    pub fn new(models: Arc<Models>) -> CloudGhost {
        CloudGhost { models }
    }
}
