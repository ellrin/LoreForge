//! L-Paper core: loading a writing profile (phrase bank, vocabulary,
//! rules), validating it, retrieving phrases, and running the "hard" rule checks
//! that need no model.
//!
//! A profile is a folder of plain files that lives in the user's own private
//! repository. Nothing in this crate writes to it except through explicit calls.

pub mod aligned; // rows outside applications aligned to the writing categories (the hub), merged after the author's own
pub mod authors;
pub mod bib;
pub mod book; // 寫書
pub mod book_outline; // 對外發表書籍大綱 (book/outline.json)
pub mod check;
pub mod compose;
pub mod decompose;
pub mod docx; // Word 模式: .docx edited where it is (docs/word-mode.md)
pub mod draft;
pub mod front;
pub mod journal;
pub mod meta;
pub mod notes; // 筆記 (lore-notes)
pub mod open;
pub mod paper;
pub mod patterns; // guide sentence structures (style/patterns.toml), never the author's voice
pub mod table;
pub mod table_compliance; // v17: a confirmed card's table made to fit, no value lost
pub mod table_layout;
pub mod profile;
pub mod retrieve;
pub mod review;
pub mod softcheck;
pub mod stylecheck;
pub mod styleprofile; // 我的風格: derived from the author's own rows only
pub mod thesis; // Key value check
pub mod todos; // 追蹤修訂連動實驗待辦清單 (.papercomposer/todos.json)
pub mod usage; // which wordings the drafts already used
pub mod variants; // 說法: confirmed other wordings and swap words of the patterns
pub mod venue_blueprints; // 多期刊可擴展敘事與圖表藍圖庫 (venues/<id>/blueprints/)
pub mod venueprofile; // 期刊寫法: a journal template's habits from its own open-access articles
pub mod text;
pub mod textable;
pub mod txt; // TXT 模式: plain-text (.txt / .md) files edited in L-Paper

pub use check::{check_text, ParagraphReport, Severity, Finding};
pub use profile::{Expression, Issue, Manifest, Phrase, Profile, Rule, RuleKind, VocabEntry, SCHEMA_VERSION};
pub use retrieve::{search, Hit, Query};
