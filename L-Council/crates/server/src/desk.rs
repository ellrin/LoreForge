//! Package B5: the desk: everything in a meeting that is not turn taking. Each function does one
//! thing through the seams of [`lc_core::Ctx`], stores what it made and tells the pages
//! (`cx.emit`). The conductor (`crate::conductor`) calls these; nothing here calls it.
//!
//! Frozen: the eight signatures below.

use lc_core::{Ctx, Decision, Error, Hand, ParkedAction, Result, SeatId};

fn todo<T>() -> Result<T> {
    Err(Error::Unavailable("這個功能還沒做好".into()))
}

/// The scribe reads what is new in the log: the minutes grow (`minute` event). Returns the
/// scribe's hand when it found a contradiction (the line names the two utterances).
pub async fn note(_cx: &Ctx, _meeting: &str) -> Result<Option<Hand>> {
    todo()
}

/// Terms of utterance `seq` the author does not know yet go to the 暫存區 (at most 8) and the
/// pages are told (`parked` event). Returns the terms that did not fit, for the meeting's warnings.
pub async fn spot(_cx: &Ctx, _meeting: &str, _seq: u64) -> Result<Vec<String>> {
    todo()
}

/// The author asks the search person: the question and the answer go into the log (`Ask`,
/// `Answer`), the answer with its pages onto the second screen.
pub async fn ask_search(_cx: &Ctx, _meeting: &str, _question: &str) -> Result<()> {
    todo()
}

/// Every open query request of a seat is answered by the search person; an answer becomes a
/// `Search` part of the buffer of the seat that asked. Returns the seats whose knowledge grew (the
/// conductor then updates them and sends their status; nothing is sent from here).
pub async fn run_queries(_cx: &Ctx, _meeting: &str) -> Result<Vec<SeatId>> {
    todo()
}

/// `seat` (echo or the user expert) proposes a rewrite of the paragraph under discussion; echo
/// follows `instruction`. The proposal is stored and shown on the second screen.
pub async fn propose(_cx: &Ctx, _meeting: &str, _seat: &str, _instruction: &str) -> Result<()> {
    todo()
}

/// 同意／不要／退回 for one proposal.
pub async fn decide(_cx: &Ctx, _meeting: &str, _proposal: &str, _d: Decision) -> Result<()> {
    todo()
}

/// A parked term: draft its card from a web search, save the draft as a pending card, or drop it.
pub async fn parked(_cx: &Ctx, _meeting: &str, _term: &str, _a: ParkedAction) -> Result<()> {
    todo()
}

/// The discussion moves to a paragraph: a `Focus` utterance in the log and the paragraph on the
/// main projection.
pub async fn focus(_cx: &Ctx, _meeting: &str, _file: &str, _index: usize) -> Result<()> {
    todo()
}
