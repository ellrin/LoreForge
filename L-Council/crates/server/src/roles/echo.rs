//! Package J2: echo: one rewrite at a time, written into the paper only after the author agrees;
//! 不要 writes nothing; 退回 leaves the paper as it was.
//!
//! Frozen: the name [`Echo`], [`Echo::new`], and `impl lc_core::Editor for Echo`.

use lc_core::Paper;
use std::sync::Arc;

pub struct Echo {
    #[allow(dead_code)]
    paper: Arc<dyn Paper>,
}

impl Echo {
    pub fn new(paper: Arc<dyn Paper>) -> Echo {
        Echo { paper }
    }
}
