//! Package G2: the search person's terms: which technical terms of a text the author does not know
//! yet (L-Brain's cards and the everyday-word filters, read through `lore-learn` / `lore-words`),
//! and a card draft for one term, always from a web search (知識建立一定要上網查).
//!
//! Frozen: the name [`BrainTerms`], [`BrainTerms::new`], and `impl lc_core::Terms for BrainTerms`.

use crate::llm::Models;
use std::sync::Arc;

pub struct BrainTerms {
    #[allow(dead_code)]
    models: Arc<Models>,
    #[allow(dead_code)]
    home: Option<lore_home::Home>,
}

impl BrainTerms {
    /// `home` = where L-Brain's cards are found (`None`: every term is unknown).
    pub fn new(models: Arc<Models>, home: Option<lore_home::Home>) -> BrainTerms {
        BrainTerms { models, home }
    }
}
