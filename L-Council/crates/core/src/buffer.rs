//! Package D2: a seat's knowledge (docs/l-council.md §0b buffer 的寫法): appended to, counted in
//! estimated tokens, folded only when full and only while the seat is idle. No model in here: the
//! summary text comes from [`crate::Ghost::fold`].
//!
//! Frozen: the four signatures below.

use crate::types::{BufferPart, BufferSource};

/// A new part for the store to place: fresh id, `tokens` estimated, `seq` 0 and `at` empty.
pub fn part(source: BufferSource, text: &str) -> BufferPart {
    crate::sample::part(source, text)
}

/// Estimated tokens of these parts.
pub fn tokens(parts: &[BufferPart]) -> usize {
    parts.iter().map(|p| p.tokens).sum()
}

/// How many of the oldest foldable parts to fold now, or `None` when the seat still has room.
/// `stream_tokens` = what the seat reads in all (its buffer and the meeting so far); `limit` =
/// [`crate::SEAT_TOKENS`]. The paper itself is never folded.
pub fn due(_parts: &[BufferPart], _stream_tokens: usize, _limit: usize) -> Option<usize> {
    None
}

/// The buffer after folding: the `take` oldest foldable parts become one `Summary` part with
/// `summary` as its text, at the place (and with the `seq`) of the last part it replaces.
pub fn folded(parts: &[BufferPart], _take: usize, _summary: &str) -> Vec<BufferPart> {
    parts.to_vec()
}
