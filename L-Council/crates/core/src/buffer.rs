//! A seat's material: parts appended to a buffer, counted in estimated tokens. No model in here.

use crate::text::{estimate_tokens, new_id};
use crate::types::{BufferPart, BufferSource};

/// A new part for the store to place: fresh id, `tokens` estimated, `seq` 0 and `at` empty.
pub fn part(source: BufferSource, text: &str) -> BufferPart {
    BufferPart { id: new_id("b"), seq: 0, at: String::new(), source, text: text.to_string(), tokens: estimate_tokens(text) }
}

/// Estimated tokens of these parts.
pub fn tokens(parts: &[BufferPart]) -> usize {
    parts.iter().map(|p| p.tokens).sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sample;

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
}
