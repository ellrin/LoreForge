//! Package D1: a seat that talks (`lc-hand`, `lc-speak`): one line or a pass, and a speech of 3 to 10
//! sentences streamed piece by piece. The request is `llm::Ask::of(&lc_core::prompt::context(..))`,
//! so what a seat has read stays the beginning of what it reads next.
//!
//! Frozen: the name [`ModelSpeaker`], [`ModelSpeaker::new`], and `impl lc_core::Speaker for ModelSpeaker`.

use crate::llm::Models;
use std::sync::Arc;

pub struct ModelSpeaker {
    #[allow(dead_code)]
    models: Arc<Models>,
}

impl ModelSpeaker {
    pub fn new(models: Arc<Models>) -> ModelSpeaker {
        ModelSpeaker { models }
    }
}
