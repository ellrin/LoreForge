//! lore-vault — LoreForge's local-only document library and auto-filing engine.
//!
//! Shared by L-Paper (LaTeX / Word / TXT), L-Slide (Slide / .pptx), and future apps.
//! The vault root lives outside any git repository (default `~/Documents/Lore`, configurable via
//! `private/shared/vault.toml` or `LORE_VAULT_HOME`), guarded by `.lore-local-only`.
//!
//! Documents are organized into a 3-layer folder tree (`L1 / L2 / L3`) with automatic tagging,
//! folder convergence (reusing existing folders before creating new ones), safe naming, atomic
//! moves, and an undo log (`.lore-vault/moves.jsonl`).

pub mod config;
pub mod index;
pub mod ops;
pub mod organize;
pub mod taxonomy;

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Marker file placed at the vault root so `lore-gitsync` and guards refuse git sync.
pub const LOCAL_ONLY_MARKER: &str = ".lore-local-only";

/// Hidden metadata folder inside the vault root.
pub const META_DIR: &str = ".lore-vault";

/// Draft staging folder for newly created documents before first auto-filing.
pub const DRAFTS_DIR: &str = "_drafts";

/// Fallback inbox folder when offline and rules cannot classify a document.
pub const INBOX_DIR: &str = "_inbox";

/// Supported document formats stored in the Lore vault.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Format {
    Latex,
    Word,
    Txt,
    Slide,
}

impl Format {
    pub fn as_str(self) -> &'static str {
        match self {
            Format::Latex => "latex",
            Format::Word => "word",
            Format::Txt => "txt",
            Format::Slide => "slide",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "latex" | "tex" | "paper" => Some(Format::Latex),
            "word" | "docx" => Some(Format::Word),
            "txt" | "text" | "md" => Some(Format::Txt),
            "slide" | "pptx" | "deck" => Some(Format::Slide),
            _ => None,
        }
    }

    /// True when the document is stored as a project directory rather than a single file.
    pub fn is_package(self) -> bool {
        matches!(self, Format::Latex)
    }

    /// Default file extension for single-file formats.
    pub fn default_ext(self) -> Option<&'static str> {
        match self {
            Format::Latex => None,
            Format::Word => Some("docx"),
            Format::Txt => Some("txt"),
            Format::Slide => Some("pptx"),
        }
    }
}

/// Errors produced by `lore-vault`.
#[derive(Debug, thiserror::Error)]
pub enum VaultError {
    #[error("不允許將 Lore 文件庫設在此位置：{0}")]
    UnsafeRoot(String),
    #[error("找不到來源檔案或資料夾：{0}")]
    NotFound(PathBuf),
    #[error("無效的分類路徑或檔名：{0}")]
    InvalidPath(String),
    #[error("找不到搬移紀錄：{0}")]
    MoveNotFound(String),
    #[error("無法復原搬移：{0}")]
    UndoFailed(String),
    #[error("檔案系統錯誤：{0}")]
    Io(#[from] std::io::Error),
    #[error("資料格式錯誤：{0}")]
    Format(String),
}

pub type Result<T> = std::result::Result<T, VaultError>;
