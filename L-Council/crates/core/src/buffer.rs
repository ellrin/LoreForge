//! Package D2: a seat's knowledge (docs/l-council.md §0b buffer 的寫法): appended to, counted in
//! estimated tokens, folded only when full and only while the seat is idle. No model in here: the
//! summary text comes from [`crate::Ghost::fold`].
//!
//! Frozen: the four signatures below.

use crate::text::{estimate_tokens, new_id, now};
use crate::types::{BufferPart, BufferSource};

/// A seat is due for folding once what it reads is more than this share of its limit.
pub const DUE_AT: f64 = 0.9;
/// A fold should bring what the seat reads down to at most this share of its limit.
pub const FOLD_TO: f64 = 0.7;
/// A summary is expected to take one eighth of what it replaces ...
const SUMMARY_SHARE: usize = 8;
/// ... but never fewer tokens than this.
const SUMMARY_MIN: usize = 200;

/// A new part for the store to place: fresh id, `tokens` estimated, `seq` 0 and `at` empty.
pub fn part(source: BufferSource, text: &str) -> BufferPart {
    BufferPart { id: new_id("b"), seq: 0, at: String::new(), source, text: text.to_string(), tokens: estimate_tokens(text) }
}

/// Estimated tokens of these parts.
pub fn tokens(parts: &[BufferPart]) -> usize {
    parts.iter().map(|p| p.tokens).sum()
}

/// `ratio` of `limit` as a whole number of tokens, rounded down. The small bias keeps a product
/// such as `0.9 * 40_000` from landing a hair under the whole number it stands for.
fn share(limit: usize, ratio: f64) -> usize {
    (limit as f64 * ratio + 1e-6).floor() as usize
}

/// What a summary of `folded` tokens is expected to take.
fn summary_tokens(folded: usize) -> usize {
    folded.div_ceil(SUMMARY_SHARE).max(SUMMARY_MIN)
}

/// The places of the parts that may be folded (everything but the paper), oldest `seq` first;
/// parts with the same `seq` stay in the order they have in the slice.
fn foldable(parts: &[BufferPart]) -> Vec<usize> {
    let mut at: Vec<usize> = parts.iter().enumerate().filter(|(_, p)| p.source != BufferSource::Paper).map(|(i, _)| i).collect();
    at.sort_by_key(|&i| parts[i].seq);
    at
}

/// How many of the oldest foldable parts to fold now, or `None` when the seat still has room.
/// `stream_tokens` = what the seat reads in all (its buffer and the meeting so far); `limit` =
/// [`crate::SEAT_TOKENS`]. The paper itself is never folded.
///
/// Once `stream_tokens` is over [`DUE_AT`] of `limit`, the answer is the smallest number of parts
/// (at least 2) after which the stream is expected to be at most [`FOLD_TO`] of `limit`, counting
/// the summary as one eighth of what it replaces (at least 200 tokens). When even all foldable
/// parts do not bring it that far, all of them; when fewer than 2 can be folded, `None`.
pub fn due(parts: &[BufferPart], stream_tokens: usize, limit: usize) -> Option<usize> {
    if stream_tokens <= share(limit, DUE_AT) {
        return None;
    }
    let order = foldable(parts);
    if order.len() < 2 {
        return None;
    }
    let target = share(limit, FOLD_TO);
    let mut gone = 0usize;
    for (k, &i) in order.iter().enumerate() {
        gone += parts[i].tokens;
        let n = k + 1;
        if n >= 2 && stream_tokens.saturating_sub(gone) + summary_tokens(gone) <= target {
            return Some(n);
        }
    }
    Some(order.len())
}

/// The buffer after folding: the `take` oldest foldable parts become one `Summary` part with
/// `summary` as its text, at the place (and with the `seq`) of the last part it replaces.
///
/// Every other part stays as it is, in its order. A `take` of 0 changes nothing; a `take` above
/// the number of foldable parts folds all of them.
pub fn folded(parts: &[BufferPart], take: usize, summary: &str) -> Vec<BufferPart> {
    let order = foldable(parts);
    let chosen = &order[..take.min(order.len())];
    let Some(&last) = chosen.last() else {
        return parts.to_vec();
    };
    let mut gone = vec![false; parts.len()];
    for &i in chosen {
        gone[i] = true;
    }
    let mut out = Vec::with_capacity(parts.len() - chosen.len() + 1);
    for (i, p) in parts.iter().enumerate() {
        if i == last {
            out.push(BufferPart { id: new_id("b"), seq: p.seq, at: now(), source: BufferSource::Summary, text: summary.to_string(), tokens: estimate_tokens(summary) });
        } else if !gone[i] {
            out.push(p.clone());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::prompt::{items, stream, stream_tokens};
    use crate::sample;
    use crate::types::SEAT_TOKENS;

    /// A part of exactly `tokens` estimated tokens (CJK characters count one each).
    fn placed(source: BufferSource, seq: u64, tokens: usize) -> BufferPart {
        BufferPart { seq, at: "2026-12-05T08:50:00Z".into(), ..part(source, &"樹".repeat(tokens)) }
    }

    /// A summary text of exactly `tokens` estimated tokens, made of the sample's sentences.
    fn summary_of(tokens: usize) -> String {
        sample::text("summary", 400).chars().take(tokens).collect()
    }

    #[test]
    fn a_new_part_is_counted_and_not_yet_placed() {
        let (a, b) = (part(BufferSource::Ghost, "abcdefgh"), part(BufferSource::Search, "樹蔭降溫"));
        assert_eq!((a.seq, a.at.as_str(), a.source, a.tokens), (0, "", BufferSource::Ghost, 2));
        assert_eq!((b.seq, b.at.as_str(), b.source, b.tokens), (0, "", BufferSource::Search, 4));
        assert_eq!((a.text.as_str(), b.text.as_str()), ("abcdefgh", "樹蔭降溫"));
        assert!(crate::text::valid_id(&a.id) && a.id.starts_with('b') && a.id != b.id);
        assert_eq!(tokens(&[a.clone(), b.clone()]), 6);
        assert_eq!(tokens(&[]), 0);
        // the same shape as the sample's part, apart from the fresh id
        assert_eq!(BufferPart { id: String::new(), ..a }, BufferPart { id: String::new(), ..sample::part(BufferSource::Ghost, "abcdefgh") });
        let buf = sample::buffer("expert-1", 5_000);
        assert_eq!(tokens(&buf), buf.iter().map(|p| estimate_tokens(&p.text)).sum::<usize>());
    }

    #[test]
    fn appending_never_changes_what_a_seat_already_read() {
        let m = sample::meeting();
        let log = sample::log(&m, 12);
        let mut parts = sample::buffer("expert-1", 2_000);
        let before = stream(&items(&parts, &log), &m);
        let first_free = log.last().map(|u| u.seq).unwrap_or(0) + 1;
        let mut last = before.clone();
        for (seq, (source, text)) in (first_free..).zip([(BufferSource::Ghost, "後來補上的一段。"), (BufferSource::Search, "查到的一段，附上讀過的頁面。")]) {
            let mut p = part(source, text);
            p.seq = seq;
            let had = tokens(&parts);
            parts.push(p.clone());
            assert_eq!(tokens(&parts), had + p.tokens);
            let now_read = stream(&items(&parts, &log), &m);
            assert!(now_read.starts_with(&last) && now_read.len() > last.len());
            assert!(now_read.starts_with(&before) && now_read.contains(text));
            last = now_read;
        }
    }

    #[test]
    fn nothing_is_due_while_there_is_room() {
        let parts = sample::buffer("expert-1", 20_000);
        let m = sample::meeting();
        let read = stream_tokens(&items(&parts, &sample::log(&m, 40)), &m);
        assert!(read < SEAT_TOKENS * 9 / 10, "{read}");
        assert_eq!(due(&parts, read, SEAT_TOKENS), None);
        assert_eq!(due(&parts, 0, SEAT_TOKENS), None);
        // exactly at the line is still room; one more token is not
        assert_eq!(due(&parts, 36_000, SEAT_TOKENS), None);
        assert!(due(&parts, 36_001, SEAT_TOKENS).is_some());
        assert_eq!(due(&parts, 90, 100), None);
        assert!(due(&parts, 91, 100).is_some());
    }

    #[test]
    fn the_paper_is_never_counted_as_foldable() {
        // the paper takes most of the room, but only one other part could be folded
        let one = [placed(BufferSource::Paper, 1, 30_000), placed(BufferSource::Prep, 2, 6_000)];
        assert_eq!(due(&one, 37_000, SEAT_TOKENS), None);
        // with two, only those two are named, never the paper
        let two = [placed(BufferSource::Paper, 1, 30_000), placed(BufferSource::Prep, 2, 3_000), placed(BufferSource::Ghost, 3, 3_000)];
        assert_eq!(due(&two, 37_000, SEAT_TOKENS), Some(2));
        let after = folded(&two, 2, "整理");
        assert_eq!(after.len(), 2);
        assert_eq!((after[0].source, after[0].tokens), (BufferSource::Paper, 30_000));
        // a paper in the middle of the seqs is skipped too
        let mixed = [placed(BufferSource::Prep, 1, 1_000), placed(BufferSource::Paper, 2, 30_000), placed(BufferSource::Prep, 3, 1_000), placed(BufferSource::Prep, 4, 1_000)];
        let after = folded(&mixed, 2, "整理");
        assert_eq!(after.iter().map(|p| (p.source, p.seq)).collect::<Vec<_>>(), vec![(BufferSource::Paper, 2), (BufferSource::Summary, 3), (BufferSource::Prep, 4)]);
        assert_eq!(due(&[placed(BufferSource::Paper, 1, 39_000)], 39_000, SEAT_TOKENS), None);
    }

    #[test]
    fn due_names_enough_parts_to_come_under_the_limit() {
        let parts = sample::buffer("expert-1", 39_000);
        let read = tokens(&parts);
        let n = due(&parts, read, SEAT_TOKENS).expect("a buffer this full is due");
        let target = (SEAT_TOKENS as f64 * FOLD_TO) as usize;
        let after = |n: usize| {
            let gone: usize = parts[1..=n].iter().map(|p| p.tokens).sum(); // parts[0] is the paper
            read - gone + gone.div_ceil(8).max(200)
        };
        assert!(n >= 2 && after(n) <= target, "{n} {} {target}", after(n));
        assert!(n == 2 || after(n - 1) > target, "{n} is more than needed");
        // the oldest ones, not the paper
        assert_eq!(parts[0].source, BufferSource::Paper);
        // more in the stream (the meeting so far) needs more folded
        let more = due(&parts, read + 6_000, SEAT_TOKENS).expect("due");
        assert!(more > n);
        // a few big parts: the least number, two
        let big = [placed(BufferSource::Paper, 1, 10_000), placed(BufferSource::Prep, 2, 15_000), placed(BufferSource::Prep, 3, 15_000), placed(BufferSource::Ghost, 4, 1_000)];
        assert_eq!(due(&big, 41_000, SEAT_TOKENS), Some(2));
        // not enough even with everything: all of them
        let small = [placed(BufferSource::Prep, 1, 100), placed(BufferSource::Prep, 2, 100), placed(BufferSource::Prep, 3, 100)];
        assert_eq!(due(&small, 39_000, SEAT_TOKENS), Some(3));
        // the oldest by seq are meant, wherever they stand in the slice
        let shuffled = [placed(BufferSource::Ghost, 9, 14_000), placed(BufferSource::Prep, 2, 14_000), placed(BufferSource::Prep, 5, 14_000)];
        assert_eq!(due(&shuffled, 42_000, SEAT_TOKENS), Some(2));
        let after = folded(&shuffled, 2, "整理");
        assert_eq!(after.iter().map(|p| (p.source, p.seq)).collect::<Vec<_>>(), vec![(BufferSource::Ghost, 9), (BufferSource::Summary, 5)]);
    }

    #[test]
    fn a_fold_keeps_the_order_and_takes_the_seq_of_the_last_part() {
        let parts = sample::buffer("expert-1", 12_000);
        let text = summary_of(300);
        let out = folded(&parts, 3, &text);
        assert_eq!(out.len(), parts.len() - 2);
        assert_eq!(out[0], parts[0]);
        let s = &out[1];
        assert_eq!((s.source, s.seq, s.text.as_str(), s.tokens), (BufferSource::Summary, parts[3].seq, text.as_str(), 300));
        assert!(s.at.ends_with('Z') && s.at.len() == 20 && s.at != parts[3].at, "{}", s.at);
        assert!(crate::text::valid_id(&s.id) && parts.iter().all(|p| p.id != s.id));
        assert_eq!(&out[2..], &parts[4..]);
        assert!(out.windows(2).all(|w| w[0].seq < w[1].seq));
        // take 0 changes nothing; too many takes what there is and leaves the paper
        assert_eq!(folded(&parts, 0, "x"), parts);
        let all = folded(&parts, 1_000, "全部");
        assert_eq!(all.iter().map(|p| p.source).collect::<Vec<_>>(), vec![BufferSource::Paper, BufferSource::Summary]);
        assert_eq!(all[1].seq, parts.last().map(|p| p.seq).unwrap_or(0));
        assert_eq!(folded(&[], 2, "x"), vec![]);
        let only_paper = [placed(BufferSource::Paper, 1, 10)];
        assert_eq!(folded(&only_paper, 2, "x"), only_paper);
        // what the seat reads afterwards still takes later parts at its end
        let m = sample::meeting();
        let log = sample::log(&m, 12);
        let read = stream(&items(&out, &log), &m);
        let mut more = out.clone();
        let mut p = part(BufferSource::Ghost, "整理後補上的一段。");
        p.seq = log.last().map(|u| u.seq).unwrap_or(0) + 1;
        more.push(p);
        assert!(stream(&items(&more, &log), &m).starts_with(&read));
        assert!(read.contains("〔資料・先前的整理〕"));
    }

    #[test]
    fn folding_as_due_says_brings_the_stream_under_the_limit() {
        let m = sample::meeting();
        let log = sample::log(&m, 40);
        let parts = sample::buffer("expert-1", 39_000);
        let read = stream_tokens(&items(&parts, &log), &m);
        assert!(read > 39_000, "{read}");
        let n = due(&parts, read, SEAT_TOKENS).expect("due");
        // the summary the model would write: one eighth of what it replaces
        let gone: usize = parts[1..=n].iter().map(|p| p.tokens).sum();
        let out = folded(&parts, n, &summary_of(gone.div_ceil(8).max(200)));
        assert_eq!(out.len(), parts.len() - n + 1);
        let now_read = stream_tokens(&items(&out, &log), &m);
        assert!(now_read <= (SEAT_TOKENS as f64 * FOLD_TO) as usize, "{now_read}");
        assert_eq!(due(&out, now_read, SEAT_TOKENS), None);
        assert!(tokens(&out) < tokens(&parts));
    }

    #[test]
    fn an_earlier_summary_can_be_folded_again() {
        let mut parts = vec![placed(BufferSource::Paper, 1, 5_000)];
        for seq in 2..=8 {
            parts.push(placed(BufferSource::Prep, seq, 4_000));
        }
        let once = folded(&parts, 3, &summary_of(1_500));
        let first = once[1].clone();
        assert_eq!((first.source, first.seq), (BufferSource::Summary, 4));
        // new knowledge arrives behind it, then the seat is full again
        let mut then = once.clone();
        for seq in 9..=12 {
            then.push(placed(BufferSource::Search, seq, 4_000));
        }
        let read = tokens(&then);
        assert!(read > 36_000, "{read}");
        let n = due(&then, read, SEAT_TOKENS).expect("due");
        assert!(n >= 2);
        // the old summary is the oldest foldable part, so it goes first
        let twice = folded(&then, n, &summary_of(900));
        assert_eq!(twice.iter().filter(|p| p.source == BufferSource::Summary).count(), 1);
        assert!(twice.iter().all(|p| p.id != first.id));
        assert_eq!(twice[0].source, BufferSource::Paper);
        assert_eq!(twice[1].source, BufferSource::Summary);
        assert_eq!(twice[1].text, summary_of(900));
        assert_eq!(twice[1].seq, then[n].seq);
        assert!(twice.windows(2).all(|w| w[0].seq < w[1].seq));
        // and a lone summary with one more part is itself foldable
        let pair = [placed(BufferSource::Paper, 1, 30_000), first, placed(BufferSource::Ghost, 5, 4_000)];
        assert_eq!(due(&pair, 37_000, SEAT_TOKENS), Some(2));
    }
}
