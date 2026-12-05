//! Small text rules every package shares (frozen in W0): the paragraph hash, ids, the time
//! format, the token estimate, sentences, what kind of block a paragraph is.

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

/// What a section read like when a 文案 was written for it ([`crate::Brief::stamp`]): the hash of
/// its title and every block. A rewrite of one paragraph changes it.
pub fn part_stamp(section: &crate::PaperSection) -> String {
    let mut h = Sha256::new();
    h.update(norm(&section.title).as_bytes());
    for p in &section.paragraphs {
        h.update([0u8]);
        h.update(norm(p).as_bytes());
    }
    hex::encode(&h.finalize()[..8])
}

/// The same for the whole paper (the stamp of [`crate::Brief::OVERALL`]).
pub fn paper_stamp(paper: &crate::PaperDoc) -> String {
    let mut h = Sha256::new();
    for s in &paper.sections {
        h.update(part_stamp(s).as_bytes());
    }
    hex::encode(&h.finalize()[..8])
}

/// `{…}` right after `\name` (optional `[…]` skipped), honouring nested braces.
fn argument<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    let mut from = 0;
    while let Some(i) = text[from..].find(name) {
        let after = from + i + name.len();
        from = after;
        let rest = &text[after..];
        // `\caption` must not match `\captionsetup`
        if rest.chars().next().is_some_and(|c| c.is_ascii_alphabetic()) {
            continue;
        }
        let mut rest = rest.trim_start();
        if rest.starts_with('[') {
            let Some(close) = rest.find(']') else { continue };
            rest = rest[close + 1..].trim_start();
        }
        if !rest.starts_with('{') {
            continue;
        }
        let mut depth = 0usize;
        for (j, c) in rest.char_indices() {
            match c {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(&rest[1..j]);
                    }
                }
                _ => {}
            }
        }
    }
    None
}

/// What a block of a section is. A figure or a table is a block that opens such an environment
/// (`figure`, `figure*`, `table`, `table*`, `longtable`, `sidewaystable`…); an equation one that
/// opens `equation`, `align`, `gather`, `multline` or `\[`; everything else is prose.
pub fn block(text: &str) -> crate::Block {
    use crate::BlockKind::*;
    let t = text.trim_start();
    let env = t.strip_prefix("\\begin{").and_then(|r| r.split('}').next()).map(|e| e.trim_end_matches('*')).unwrap_or("");
    let kind = match env {
        e if e.ends_with("figure") => Figure,
        e if e.ends_with("table") || e == "tabular" || e == "tabularx" => Table,
        "equation" | "align" | "gather" | "multline" | "eqnarray" => Equation,
        _ if t.starts_with("\\[") || t.starts_with("$$") => Equation,
        _ => Text,
    };
    if kind == Text {
        return crate::Block { kind, caption: String::new(), label: String::new(), image: None };
    }
    crate::Block {
        kind,
        caption: argument(text, "\\caption").map(norm).unwrap_or_default(),
        label: argument(text, "\\label").map(norm).unwrap_or_default(),
        image: if kind == Figure { argument(text, "\\includegraphics").map(|f| f.trim().to_string()).filter(|f| !f.is_empty()) } else { None },
    }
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

/// Whether the `.` between `before` and `after` belongs to a short form, not to the end of a
/// sentence: `Fig. 2`, `et al. 2019`, `e.g. shade`, `vs. 大路`. A speech in Chinese about a paper in
/// English is full of these, and each would count as a sentence of the ten a seat may say.
fn abbreviation(before: &str, after: &str) -> bool {
    const SHORT: [&str; 16] = ["fig", "figs", "eq", "eqs", "tab", "sec", "ref", "refs", "al", "vs", "cf", "e.g", "i.e", "no", "approx", "etc"];
    let word = before.rsplit(|c: char| !(c.is_ascii_alphabetic() || c == '.')).next().unwrap_or("").to_ascii_lowercase();
    let next = after.trim_start().chars().next();
    // `etc.` often ends a sentence: it does when a capital letter follows
    if word == "etc" {
        return next.is_some_and(|c| !c.is_ascii_uppercase());
    }
    SHORT.contains(&word.as_str()) && next.is_some()
}

/// The sentences of a speech. A sentence ends at `。` `！` `？` `!` `?`, or at `.` followed by
/// white space or the end (so `3.5` stays whole) unless the `.` is a short form's (`Fig. 2`,
/// `et al.`); closing quotes and brackets stay with it.
pub fn sentences(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut it = text.char_indices().peekable();
    while let Some((i, c)) = it.next() {
        let ends = match c {
            '。' | '！' | '？' | '!' | '?' => true,
            '.' => it.peek().is_none_or(|(_, n)| n.is_whitespace()) && !abbreviation(&text[start..i], &text[i + 1..]),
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
    fn a_block_is_prose_a_figure_a_table_or_an_equation() {
        use crate::BlockKind::*;
        assert_eq!(block("樹蔭讓街道降溫。").kind, Text);
        let fig = block("\\begin{figure}[t]\n\\centering\n\\includegraphics[width=\\linewidth]{figures/trees.pdf}\n\\caption{樹冠密度與 \\textbf{氣溫} 的關係}\n\\label{fig:canopy}\n\\end{figure}");
        assert_eq!((fig.kind, fig.caption.as_str(), fig.label.as_str(), fig.image.as_deref()), (Figure, "樹冠密度與 \\textbf{氣溫} 的關係", "fig:canopy", Some("figures/trees.pdf")));
        let tab = block("\\begin{table*}\n\\captionsetup{font=small}\n\\caption[短]{三條街的量測}\\label{tab:streets}\n\\begin{tabular}{ll}a&b\\end{tabular}\n\\end{table*}");
        assert_eq!((tab.kind, tab.caption.as_str(), tab.label.as_str(), tab.image), (Table, "三條街的量測", "tab:streets", None));
        assert_eq!(block("\\begin{equation}\nT = T_0 - k c\n\\label{eq:cool}\n\\end{equation}").label, "eq:cool");
        assert_eq!(block("\\[ a = b \\]").kind, Equation);
        // a figure without a caption or a file is still a figure
        let bare = block("\\begin{figure}\\end{figure}");
        assert_eq!((bare.kind, bare.caption.as_str(), bare.image), (Figure, "", None));
    }

    #[test]
    fn a_stamp_changes_when_one_paragraph_does() {
        let sec = |p: &str| crate::PaperSection { file: "a.tex".into(), title: "方法".into(), paragraphs: vec!["第一段。".into(), p.into()] };
        assert_eq!(part_stamp(&sec("第二段。")), part_stamp(&sec(" 第二段。 ")));
        assert_ne!(part_stamp(&sec("第二段。")), part_stamp(&sec("第二段改了。")));
        let doc = |p: &str| crate::PaperDoc { name: "n".into(), title: String::new(), sections: vec![sec(p)], stamp: String::new() };
        assert_ne!(paper_stamp(&doc("第二段。")), paper_stamp(&doc("第二段改了。")));
        assert_eq!(part_stamp(&sec("x")).len(), 16);
    }

    #[test]
    fn sentences_split_on_both_kinds_of_stops() {
        assert_eq!(sentences("第一句。第二句！Is it 3.5 m? Yes. 他說「好。」然後走了"), vec!["第一句。", "第二句！", "Is it 3.5 m?", "Yes.", "他說「好。」", "然後走了"]);
        assert!(sentences("  ").is_empty());
        // a short form's dot is not a sentence's end
        assert_eq!(sentences("如 Fig. 2 所示，Oke et al. 的結果一致。See Eq. 3, e.g. the narrow street vs. 大路。Trees, shrubs, etc. 都算。We end with etc. Then more."), vec!["如 Fig. 2 所示，Oke et al. 的結果一致。", "See Eq. 3, e.g. the narrow street vs. 大路。", "Trees, shrubs, etc. 都算。", "We end with etc.", "Then more."]);
        assert_eq!(sentences("It ends with et al."), vec!["It ends with et al."]);
    }
}
