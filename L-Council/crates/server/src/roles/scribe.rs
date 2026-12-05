//! Package H: the scribe (`lc-scribe`): short items of what was said, not word for word, and the
//! contradictions it can point at (which two utterances).
//!
//! Frozen: the name [`ModelScribe`], [`ModelScribe::new`], and `impl lc_core::Scribe for ModelScribe`.

use crate::llm::Models;
use std::sync::Arc;

pub struct ModelScribe {
    #[allow(dead_code)]
    models: Arc<Models>,
}

impl ModelScribe {
    pub fn new(models: Arc<Models>) -> ModelScribe {
        ModelScribe { models }
    }
}
