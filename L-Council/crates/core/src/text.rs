//! Small text rules every package shares (frozen in W0): the paragraph hash, ids, the time
//! format, the token estimate, sentences.

use sha2::{Digest, Sha256};
use std::sync::atomic::{AtomicU64, Ordering};

/// A paragraph as it is compared: runs of white space are one space, no space at the ends.
pub fn norm(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The hash in an [`crate::Anchor`]: the first 16 hex characters of SHA-256 of [`norm`].
pub fn anchor_hash(text: &str) -> String {
    let d = Sha256::digest(norm(text).as_bytes());
    hex::encode(&d[..8])
}

/// Now, RFC 3339 in UTC to the second (`2026-12-05T09:30:00Z`).
pub fn now() -> String {
    chrono::Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

/// A new id: `prefix` + lowercase letters and digits, unique in this process and sortable by time.
pub fn new_id(prefix: &str) -> String {
    static N: AtomicU64 = AtomicU64::new(0);
    let n = N.fetch_add(1, Ordering::Relaxed) % 1296;
    format!("{prefix}{}{}", base36(lore_jobs::now_ms(), 9), base36(n, 2))
}

fn base36(mut v: u64, width: usize) -> String {
    const D: &[u8; 36] = b"0123456789abcdefghijklmnopqrstuvwxyz";
    let mut out = vec![b'0'; width];
    for slot in out.iter_mut().rev() {
        *slot = D[(v % 36) as usize];
        v /= 36;
    }
    String::from_utf8(out).unwrap_or_default()
}

/// An id is a folder name: lowercase letters, digits and `-`, 1 to 40 long, not starting with `-`.
pub fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 40 && !id.starts_with('-') && id.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// How many tokens a text takes, estimated without a tokenizer: four ASCII characters are one
/// token, every other character is one. It errs on the high side for Chinese on purpose.
pub fn estimate_tokens(text: &str) -> usize {
    let (mut ascii, mut other) = (0usize, 0usize);
    for c in text.chars() {
        if c.is_ascii() {
            ascii += 1;
        } else {
            other += 1;
        }
    }
    ascii.div_ceil(4) + other
}

/// The sentences of a speech. A sentence ends at `。` `！` `？` `!` `?`, or at `.` followed by
/// white space or the end (so `3.5` stays whole); closing quotes and brackets stay with it.
pub fn sentences(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut it = text.char_indices().peekable();
    while let Some((i, c)) = it.next() {
        let ends = match c {
            '。' | '！' | '？' | '!' | '?' => true,
            '.' => it.peek().is_none_or(|(_, n)| n.is_whitespace()),
            _ => false,
        };
        if !ends {
            continue;
        }
        let mut end = i + c.len_utf8();
        while let Some((j, n)) = it.peek().copied() {
            if matches!(n, '」' | '』' | '）' | ')' | '”' | '"' | '’') {
                end = j + n.len_utf8();
                it.next();
            } else {
                break;
            }
        }
        let s = text[start..end].trim();
        if !s.is_empty() {
            out.push(s);
        }
        start = end;
    }
    let rest = text[start..].trim();
    if !rest.is_empty() {
        out.push(rest);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hash_ignores_white_space_only() {
        assert_eq!(anchor_hash("a  b\n c"), anchor_hash(" a b c "));
        assert_ne!(anchor_hash("a b c"), anchor_hash("a b d"));
        assert_eq!(anchor_hash("x").len(), 16);
    }

    #[test]
    fn ids_are_folder_names_and_differ() {
        let (a, b) = (new_id("m"), new_id("m"));
        assert!(valid_id(&a) && valid_id(&b) && a != b, "{a} {b}");
        assert!(valid_id("expert-1") && !valid_id("-x") && !valid_id("A") && !valid_id("") && !valid_id("a/b"));
    }

    #[test]
    fn now_is_utc_to_the_second() {
        let t = now();
        assert!(t.ends_with('Z') && t.len() == 20, "{t}");
    }

    #[test]
    fn tokens_count_chinese_one_each() {
        assert_eq!(estimate_tokens(""), 0);
        assert_eq!(estimate_tokens("abcd"), 1);
        assert_eq!(estimate_tokens("abcde"), 2);
        assert_eq!(estimate_tokens("樹蔭降溫"), 4);
    }

    #[test]
    fn sentences_split_on_both_kinds_of_stops() {
        assert_eq!(sentences("第一句。第二句！Is it 3.5 m? Yes. 他說「好。」然後走了"), vec!["第一句。", "第二句！", "Is it 3.5 m?", "Yes.", "他說「好。」", "然後走了"]);
        assert!(sentences("  ").is_empty());
    }
}
