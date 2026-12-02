//! L-Chron core (docs/l-chron.md). Files are the source of truth; the index is rebuildable.
//! No network and no model calls here: the LLM tasks are prompt builders and parsers only.
//!
//! Package ownership (docs/l-chron.md §13):
//! - P1 `store`, `index`
//! - P2 `progress`, `aggregate`, `anchors`
//! - P3 `tags`, `lore`
//! - P5 `llm`
//! - P6 `layout`
//! `types`, `ids`, `error` are frozen (main model).

pub mod aggregate;
pub mod anchors;
pub mod error;
pub mod ids;
pub mod index;
pub mod layout;
pub mod llm;
pub mod lore;
pub mod progress;
pub mod store;
pub mod tags;
pub mod types;

pub use error::{Error, Result};
pub use types::*;
