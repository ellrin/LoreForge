//! L-Chron's data layer (docs/l-chron.md), shared like kb-core: L-Chron, L-Echo and the CLI
//! read and write the same files; no app has to be running for another to use them. Files are the source of truth; the index is rebuildable.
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
pub mod ops;
pub mod progress;
pub mod rows;
pub mod store;
pub mod tags;
pub mod today;
pub mod types;

pub use error::{Error, Result};
pub use types::*;
