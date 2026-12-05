//! Package M: the minutes of a meeting as Markdown (`GET /api/meetings/{id}/minutes.md`).
//!
//! Frozen: the signature below.

use crate::types::MeetingView;

/// The minutes: the topic and purpose, who sat at the table, the scribe's items, the
/// contradictions (which two utterances), the rewrites and what became of them.
pub fn markdown(_view: &MeetingView) -> String {
    String::new()
}
