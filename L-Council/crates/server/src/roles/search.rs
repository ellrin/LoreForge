//! Package G1: the search person on the web (`lc-search`, `Models::web_json`): an answer with the
//! pages read; an answer without a page is refused.
//!
//! Frozen: the name [`WebSearcher`], [`WebSearcher::new`], and `impl lc_core::Search for WebSearcher`.

use crate::llm::Models;
use std::sync::Arc;

pub struct WebSearcher {
    #[allow(dead_code)]
    models: Arc<Models>,
}

impl WebSearcher {
    pub fn new(models: Arc<Models>) -> WebSearcher {
        WebSearcher { models }
    }
}
