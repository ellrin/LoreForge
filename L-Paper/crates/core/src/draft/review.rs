//! The shapes the check of one paragraph is passed in: what it has to say, what holds it, what the
//! reader answers, and what the program makes of it.
// One section a call read the whole card (60,000 characters), and a wrong number it found was only marked.

use serde::{Deserialize, Serialize};

/// One line of the evidence, word for word, with where it comes from.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SourceLine {
    pub id: String,
    pub origin: String,
    pub text: String,
}

/// One thing a skeleton point asks the paragraph to say.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Requirement {
    pub id: String,
    pub point_id: String,
    pub text: String,
    pub citation_keys: Vec<String>,
}

/// All that the check of one paragraph may read.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReviewUnit {
    pub para_id: String,
    pub text: String,
    pub requirements: Vec<Requirement>,
    pub sources: Vec<SourceLine>,
    pub limits: Vec<String>,
    pub descriptive_context: Vec<String>,
    pub author_typed: bool,
    pub input_hash: String,
}

/// A source line the reader points at, quoted, and what it is said to support.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Witness {
    pub source_id: String,
    pub quote: String,
    pub supports: String,
}

/// Where the paragraph says what a requirement asks.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Coverage {
    pub requirement_id: String,
    pub quote: String,
    pub witnesses: Vec<Witness>,
}

/// One sentence to replace, with the lines that hold the new one.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Repair {
    pub sentence: String,
    pub fix: String,
    pub why: String,
    pub witnesses: Vec<Witness>,
}

/// The reply of the one call a paragraph.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReviewReply {
    pub coverage: Vec<Coverage>,
    pub repairs: Vec<Repair>,
}

/// What the program makes of a repair.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    Verified,
    Conflict(String),
    Unresolved(String),
}
