//! What of the meeting a seat reads before it answers (owned by the main line, like `prompt`):
//! the scribe's minutes for what is older, the latest utterances word for word. The author's
//! 「每次思考時要去閱讀會議記錄（不然會像失智症）」 and the scribe's 「不要每一個字都紀錄，要整理」
//! are the same thing here: the record a seat reads is the tidied one, and it never outgrows the
//! seat, however long the meeting runs.

use crate::text::estimate_tokens;
use crate::types::{MinuteItem, Minutes, Utterance, MINUTES_TOKENS, RECENT_KEEP, RECENT_TOKENS};

/// The record as one seat reads it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Read {
    /// The scribe's items, oldest first.
    pub minutes: Vec<MinuteItem>,
    /// The latest utterances, oldest first.
    pub recent: Vec<Utterance>,
    /// Utterances the minutes do not cover yet that did not fit either: the scribe is behind.
    /// Never silently: the caller puts it in the meeting's warnings.
    pub unread: usize,
    /// Minute items that did not fit: the minutes are due for tidying ([`tidy_due`]).
    pub minutes_left: usize,
}

fn item_tokens(i: &MinuteItem) -> usize {
    estimate_tokens(&i.text) + 2
}

fn said_tokens(u: &Utterance) -> usize {
    estimate_tokens(&u.text) + 8
}

/// Estimated tokens of the scribe's items.
pub fn minutes_tokens(m: &Minutes) -> usize {
    m.items.iter().map(item_tokens).sum()
}

/// The model's rolling minutes have reached 80% of [`MINUTES_TOKENS`]: the scribe folds and
/// compresses them down to 20% ([`crate::Scribe::tidy`]), repeating whenever they climb back to 80%.
pub fn tidy_due(m: &Minutes) -> bool {
    minutes_tokens(m) >= MINUTES_TOKENS * 4 / 5
}

/// What a seat reads of the meeting.
///
/// Word for word: every utterance the scribe has not read yet (`seq > minutes.upto`) and always
/// the last [`RECENT_KEEP`], newest kept first until [`RECENT_TOKENS`] is full; the newest one
/// is kept whatever its length (it is the question). The minutes: all items, or the newest that
/// fit [`MINUTES_TOKENS`].
pub fn read(minutes: &Minutes, log: &[Utterance]) -> Read {
    let keep_from = log.len().saturating_sub(RECENT_KEEP);
    let mut recent: Vec<Utterance> = Vec::new();
    let (mut used, mut unread) = (0usize, 0usize);
    for (i, u) in log.iter().enumerate().rev() {
        if u.seq <= minutes.upto && i < keep_from {
            continue;
        }
        let t = said_tokens(u);
        if recent.is_empty() || used + t <= RECENT_TOKENS {
            used += t;
            recent.push(u.clone());
        } else if u.seq > minutes.upto {
            unread += 1;
        }
    }
    recent.reverse();
    let mut items: Vec<MinuteItem> = Vec::new();
    let (mut used, mut left) = (0usize, 0usize);
    for i in minutes.items.iter().rev() {
        let t = item_tokens(i);
        if used + t <= MINUTES_TOKENS {
            used += t;
            items.push(i.clone());
        } else {
            left += 1;
        }
    }
    items.reverse();
    Read { minutes: items, recent, unread, minutes_left: left }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::UtteranceKind;

    fn said(seq: u64, chars: usize) -> Utterance {
        Utterance { seq, at: "2026-12-05T09:00:00Z".into(), ..Utterance::new("author", UtteranceKind::Say, "樹".repeat(chars)) }
    }

    fn item(text: &str, refs: &[u64]) -> MinuteItem {
        MinuteItem { at: "2026-12-05T09:00:00Z".into(), text: text.into(), refs: refs.to_vec() }
    }

    #[test]
    fn what_the_scribe_has_read_is_read_as_minutes_and_the_rest_word_for_word() {
        let log: Vec<Utterance> = (1..=10).map(|n| said(n, 20)).collect();
        let minutes = Minutes { items: vec![item("樹冠密度比樹種重要。", &[1, 2, 3])], contradictions: vec![], upto: 4 };
        let r = read(&minutes, &log);
        assert_eq!(r.minutes, minutes.items);
        assert_eq!(r.recent.iter().map(|u| u.seq).collect::<Vec<_>>(), vec![5, 6, 7, 8, 9, 10]);
        assert_eq!((r.unread, r.minutes_left), (0, 0));
    }

    #[test]
    fn the_last_few_are_always_word_for_word() {
        let log: Vec<Utterance> = (1..=10).map(|n| said(n, 20)).collect();
        let minutes = Minutes { items: vec![item("都記了。", &[10])], contradictions: vec![], upto: 10 };
        let r = read(&minutes, &log);
        assert_eq!(r.recent.iter().map(|u| u.seq).collect::<Vec<_>>(), vec![7, 8, 9, 10]);
        assert_eq!(read(&Minutes::default(), &[]), Read::default());
    }

    #[test]
    fn a_long_meeting_never_outgrows_the_seat() {
        // 400 utterances of 200 characters; the scribe has read all but the last 30
        let log: Vec<Utterance> = (1..=400).map(|n| said(n, 200)).collect();
        let items: Vec<MinuteItem> = (0..300).map(|n| item(&"記".repeat(40), &[n])).collect();
        let minutes = Minutes { items, contradictions: vec![], upto: 370 };
        let r = read(&minutes, &log);
        let recent: usize = r.recent.iter().map(said_tokens).sum();
        let held: usize = r.minutes.iter().map(item_tokens).sum();
        assert!(recent <= RECENT_TOKENS && held <= MINUTES_TOKENS, "{recent} {held}");
        // the newest are the ones kept, in order; what did not fit is counted, not hidden
        assert_eq!(r.recent.last().map(|u| u.seq), Some(400));
        assert!(r.recent.windows(2).all(|w| w[0].seq < w[1].seq));
        assert_eq!(r.unread, 30 - r.recent.len());
        assert_eq!(r.minutes_left, 300 - r.minutes.len());
        assert!(r.minutes_left > 0 && tidy_due(&minutes));
        assert!(!tidy_due(&Minutes { items: vec![item("短。", &[1])], contradictions: vec![], upto: 1 }));
    }

    #[test]
    fn the_question_is_read_whole_however_long() {
        let log = vec![said(1, 50), said(2, RECENT_TOKENS * 2)];
        let r = read(&Minutes::default(), &log);
        assert_eq!(r.recent.iter().map(|u| u.seq).collect::<Vec<_>>(), vec![2]);
        assert_eq!(r.unread, 1);
    }
}
