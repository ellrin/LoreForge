//! L-Chron's data layer (docs/l-chron.md), shared like kb-core: L-Chron, L-Echo and the CLI
//! read and write the same files, so no app has to be running for another to use them. Files
//! are the source of truth; the SQLite index is rebuildable. There is no network and no model
//! call here: the LLM tasks are prompt builders and parsers only, and Lore (L-Brain, L-Reader,
//! L-Shelf) is read through the [`lore::LoreRead`] trait.

pub mod aggregate;
pub mod anchors;
pub mod bindings;
pub mod error;
pub mod ids;
pub mod index;
pub mod layout;
pub mod llm;
pub mod lore;
pub mod ops;
pub mod progress;
pub mod research;
#[cfg(feature = "http")]
pub mod research_http;
pub mod rows;
pub mod starter;
pub mod store;
pub mod tags;
pub mod today;
pub mod types;

pub use error::{Error, Result};
pub use types::*;
