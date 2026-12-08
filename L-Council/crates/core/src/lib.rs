//! L-Council's meeting, without a model engine or a web server (docs/l-council.md).
//!
//! Frozen in W0 and owned by the main line: [`types`], [`text`], [`prompt`], [`record`], [`traits`],
//! [`fake`], [`sample`], [`table`] and this file. One package each: [`store`] (B1), [`turns`] (B2), [`buffer`] (D2),
//! [`roles`] (K), [`export`] (M).

pub mod buffer;
pub mod export;
pub mod fake;
pub mod prompt;
pub mod rag;
pub mod record;
pub mod roles;
pub mod sample;
pub mod store;
pub mod table;
pub mod text;
pub mod traits;
pub mod turns;
pub mod types;

pub use traits::*;
pub use types::*;

/// What can go wrong; the messages are for the author (Traditional Chinese) and say what to do
/// next when there is something to do.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("找不到：{0}")]
    NotFound(String),
    /// The input cannot be used as it is.
    #[error("{0}")]
    Invalid(String),
    /// Something changed meanwhile, or is already there.
    #[error("{0}")]
    Conflict(String),
    /// A model or another app cannot be used right now.
    #[error("{0}")]
    Unavailable(String),
    /// Another app said no. It is shown as it is; nothing is saved elsewhere instead.
    #[error("{0}")]
    Refused(String),
    #[error("{file} 第 {line} 行讀不懂：{why}")]
    Format { file: String, line: usize, why: String },
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

pub type Result<T> = std::result::Result<T, Error>;
