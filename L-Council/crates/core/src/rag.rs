//! Fast local BM25 RAG retriever over a seat's `BufferPart` knowledge base.
//!
//! Designed for hybrid cloud+local meetings where a seat's knowledge base holds 20–30+ papers,
//! review articles, search answers, Echo-shared PDFs, and project files (hundreds of thousands of
//! characters), while the local 4B speaking model needs the 6–8 most relevant verbatim passages
//! (< 3,000 tokens) in milliseconds with zero cloud token burn.
//!
//! Key properties:
//! - **CJK bigrams + ASCII words**: works cleanly on mixed Traditional Chinese + English technical
//!   questions without external tokenizer dependencies.
//! - **Automatic sub-chunking**: long `BufferPart`s (e.g. a full shared PDF or long prep note) are
//!   split into ~450-character overlapping passages on paragraph/sentence boundaries before scoring.
//! - **Fresh-literature priority**: `Prep` (review & recent papers), `Search` (live academic API
//!   findings), and `Ghost` (Echo-shared papers) receive a 1.4x relevance boost and a reserved 70%
//!   token quota so old project drafts (`Paper`) never crowd out fresh domain evidence.

use crate::{BufferPart, BufferSource, text};
use std::collections::{HashMap, HashSet};

/// Target chunk size (characters) when splitting long documents into RAG passages.
pub const CHUNK_CHARS: usize = 480;
/// Default token budget for dynamically retrieved RAG passages injected into a local seat's scene.
pub const RAG_TOKENS: usize = 2_800;

/// Split a long text into clean ~[`CHUNK_CHARS`]-character chunks on paragraph/sentence boundaries,
/// preserving an optional `header` prefix (e.g. `【作者分享：paper.pdf】`) on every chunk so
/// citations stay attached no matter which passage is retrieved.
pub fn chunk_text(header: &str, body: &str, max_chars: usize) -> Vec<String> {
    let body = body.trim();
    if body.is_empty() {
        return Vec::new();
    }
    let prefix = if header.trim().is_empty() { String::new() } else { format!("{}\n", header.trim()) };
    let max_body = max_chars.saturating_sub(prefix.chars().count()).max(180);
    let mut chunks = Vec::new();
    let mut cur = String::new();

    for para in body.split("\n\n").map(str::trim).filter(|p| !p.is_empty()) {
        if para.chars().count() <= max_body {
            let add_len = if cur.is_empty() { para.chars().count() } else { cur.chars().count() + 2 + para.chars().count() };
            if !cur.is_empty() && add_len > max_body {
                chunks.push(format!("{prefix}{cur}"));
                cur.clear();
            }
            if !cur.is_empty() {
                cur.push_str("\n\n");
            }
            cur.push_str(para);
        } else {
            if !cur.is_empty() {
                chunks.push(format!("{prefix}{cur}"));
                cur.clear();
            }
            for sent in text::sentences(para) {
                let sent = sent.trim();
                if sent.is_empty() {
                    continue;
                }
                if sent.chars().count() > max_body {
                    if !cur.is_empty() {
                        chunks.push(format!("{prefix}{cur}"));
                        cur.clear();
                    }
                    let mut buf = String::new();
                    for ch in sent.chars() {
                        buf.push(ch);
                        if buf.chars().count() >= max_body {
                            chunks.push(format!("{prefix}{buf}"));
                            buf.clear();
                        }
                    }
                    if !buf.is_empty() {
                        cur = buf;
                    }
                } else {
                    let add_len = if cur.is_empty() { sent.chars().count() } else { cur.chars().count() + 1 + sent.chars().count() };
                    if !cur.is_empty() && add_len > max_body {
                        chunks.push(format!("{prefix}{cur}"));
                        cur.clear();
                    }
                    if !cur.is_empty() {
                        cur.push(' ');
                    }
                    cur.push_str(sent);
                }
            }
        }
    }
    if !cur.is_empty() {
        chunks.push(format!("{prefix}{cur}"));
    }
    chunks
}

/// Tokenize mixed Chinese + English text into lowercase ASCII terms and CJK character bigrams.
fn tokenize(s: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut ascii = String::new();
    let mut cjk: Vec<char> = Vec::new();

    let flush_ascii = |buf: &mut String, out: &mut Vec<String>| {
        if buf.len() >= 2 {
            out.push(buf.to_ascii_lowercase());
        }
        buf.clear();
    };
    let flush_cjk = |buf: &mut Vec<char>, out: &mut Vec<String>| {
        if buf.len() == 1 {
            out.push(buf[0].to_string());
        } else if buf.len() >= 2 {
            for w in buf.windows(2) {
                out.push(w.iter().collect());
            }
        }
        buf.clear();
    };

    for ch in s.chars() {
        if ch.is_ascii_alphanumeric() || ch == '-' {
            flush_cjk(&mut cjk, &mut tokens);
            if ch != '-' || !ascii.is_empty() {
                ascii.push(ch);
            }
        } else if ('\u{4e00}'..='\u{9fff}').contains(&ch) || ('\u{3400}'..='\u{4dbf}').contains(&ch) {
            flush_ascii(&mut ascii, &mut tokens);
            cjk.push(ch);
        } else {
            flush_ascii(&mut ascii, &mut tokens);
            flush_cjk(&mut cjk, &mut tokens);
        }
    }
    flush_ascii(&mut ascii, &mut tokens);
    flush_cjk(&mut cjk, &mut tokens);
    tokens
}

struct Candidate {
    source: BufferSource,
    text: String,
    tokens_est: usize,
    terms: HashMap<String, usize>,
    len: usize,
}

fn source_tag(s: BufferSource) -> &'static str {
    match s {
        BufferSource::Prep => "會前文獻",
        BufferSource::Search => "查證文獻",
        BufferSource::Ghost => "分享資料",
        BufferSource::Summary => "整理摘要",
        BufferSource::Paper => "舊稿參考",
    }
}

fn source_weight(s: BufferSource) -> f64 {
    match s {
        BufferSource::Prep | BufferSource::Search | BufferSource::Ghost => 1.4,
        BufferSource::Summary => 1.0,
        BufferSource::Paper => 0.65,
    }
}

fn is_fresh(s: BufferSource) -> bool {
    matches!(s, BufferSource::Prep | BufferSource::Search | BufferSource::Ghost)
}

/// Retrieve the most relevant verbatim passages from a seat's `buffer` for `query` (enriched with
/// optional domain `anchors` from `SearchProfile`), fitting within `budget_tokens`.
///
/// Guarantees that fresh literature (`Prep`, `Search`, `Ghost`) gets priority over old project
/// drafts (`Paper`), reserving at least 70% of the budget for fresh evidence when available.
pub fn retrieve(buffer: &[BufferPart], query: &str, anchors: &[String], budget_tokens: usize) -> Vec<String> {
    if buffer.is_empty() || query.trim().is_empty() || budget_tokens == 0 {
        return Vec::new();
    }

    let mut q_str = query.to_string();
    for a in anchors {
        if !a.trim().is_empty() {
            q_str.push(' ');
            q_str.push_str(a.trim());
        }
    }
    let q_tokens: Vec<String> = tokenize(&q_str);
    if q_tokens.is_empty() {
        return Vec::new();
    }
    let q_set: HashSet<String> = q_tokens.into_iter().collect();

    // Expand BufferParts into ~CHUNK_CHARS candidates (preserving first line as header if long).
    // Author-uploaded project files written by `prep` start with `作者給的檔案：`; treat them as
    // `BufferSource::Paper` (old draft reference, 0.65x weight) so fresh review/recent papers
    // (`BufferSource::Prep`) dominate the retrieved evidence.
    let mut cands: Vec<Candidate> = Vec::new();
    for part in buffer {
        let trimmed = part.text.trim();
        if trimmed.is_empty() {
            continue;
        }
        let eff_source = if part.source == BufferSource::Prep && trimmed.starts_with("作者給的檔案：") {
            BufferSource::Paper
        } else {
            part.source
        };
        let pieces = if trimmed.chars().count() <= CHUNK_CHARS + 120 {
            vec![trimmed.to_string()]
        } else {
            let (first, rest) = trimmed.split_once('\n').unwrap_or(("", trimmed));
            let header = if first.chars().count() <= 80 { first } else { "" };
            let body = if header.is_empty() { trimmed } else { rest };
            chunk_text(header, body, CHUNK_CHARS)
        };
        for piece in pieces {
            let toks = tokenize(&piece);
            let len = toks.len();
            if len == 0 {
                continue;
            }
            let mut terms = HashMap::new();
            for t in toks {
                *terms.entry(t).or_insert(0) += 1;
            }
            let tokens_est = text::estimate_tokens(&piece).max(1);
            cands.push(Candidate { source: eff_source, text: piece, tokens_est, terms, len });
        }
    }
    if cands.is_empty() {
        return Vec::new();
    }

    // BM25 scoring (k1 = 1.5, b = 0.75) + source priority weighting.
    let n = cands.len() as f64;
    let avg_dl = (cands.iter().map(|c| c.len).sum::<usize>() as f64 / n).max(1.0);
    let mut df: HashMap<&str, usize> = HashMap::new();
    for q in &q_set {
        let count = cands.iter().filter(|c| c.terms.contains_key(q)).count();
        if count > 0 {
            df.insert(q.as_str(), count);
        }
    }

    let k1 = 1.5_f64;
    let b = 0.75_f64;
    let mut scored: Vec<(usize, f64)> = cands
        .iter()
        .enumerate()
        .filter_map(|(i, c)| {
            let mut bm25 = 0.0_f64;
            let dl = c.len as f64;
            for (q, &freq) in &df {
                if let Some(&tf_u) = c.terms.get(*q) {
                    let tf = tf_u as f64;
                    let idf = ((n - freq as f64 + 0.5) / (freq as f64 + 0.5) + 1.0).ln();
                    bm25 += idf * (tf * (k1 + 1.0)) / (tf + k1 * (1.0 - b + b * dl / avg_dl));
                }
            }
            if bm25 <= 0.0 {
                return None;
            }
            Some((i, bm25 * source_weight(c.source)))
        })
        .collect();

    scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));

    // Enforce >= 70% fresh-literature quota so old project drafts never drown out new papers.
    let draft_cap = (budget_tokens * 3) / 10;
    let mut used = 0usize;
    let mut used_draft = 0usize;
    let mut picked: Vec<String> = Vec::new();
    let mut seen_norm: HashSet<String> = HashSet::new();

    for (idx, _score) in scored {
        let c = &cands[idx];
        let cost = c.tokens_est + 12;
        if used + cost > budget_tokens {
            continue;
        }
        if !is_fresh(c.source) && used_draft + cost > draft_cap {
            continue;
        }
        let norm: String = c.text.chars().take(80).collect();
        if !seen_norm.insert(norm) {
            continue;
        }
        used += cost;
        if !is_fresh(c.source) {
            used_draft += cost;
        }
        picked.push(format!("（{}）{}", source_tag(c.source), c.text));
        if picked.len() >= 8 {
            break;
        }
    }
    picked
}

#[cfg(test)]
mod tests {
    use super::*;

    fn part(source: BufferSource, text: &str) -> BufferPart {
        BufferPart { id: "p1".into(), seq: 1, at: String::new(), source, text: text.into(), tokens: text::estimate_tokens(text) }
    }

    #[test]
    fn retrieves_relevant_fresh_papers_ahead_of_old_drafts() {
        let buf = vec![
            part(BufferSource::Paper, "舊計畫草稿：去年被拒的計畫寫到股骨轉子間骨折與 TAD 25mm，僅做簡單線性迴歸。"),
            part(BufferSource::Prep, "[PubMed] Pepke et al. (2019) Spine: 對 81 位青少年側彎患者進行術前與術後兩年配對 X 光對位，使用解剖標記點跨時段量測頸椎前凸角。"),
            part(BufferSource::Search, "[arXiv] DARK sub-pixel keypoint decoding (CVPR 2020): 解決熱圖 argmax 量化誤差，大幅降低 2D radiograph 關鍵點定位誤差。"),
            part(BufferSource::Prep, "完全無關的天氣預報資料：明日台北市降雨機率 30%。"),
        ];
        let got = retrieve(&buf, "請問跨時段 X 光關鍵點對位怎麼減少量化誤差？", &["keypoint".into(), "radiograph".into()], 2000);
        assert!(got.len() >= 2, "{got:?}");
        assert!(got[0].contains("DARK") || got[0].contains("Pepke"), "fresh paper should rank first: {got:?}");
        assert!(!got.iter().any(|x| x.contains("天氣預報")), "irrelevant chunk excluded");
    }

    #[test]
    fn chunks_long_document_with_header_preserved() {
        let body = (0..20).map(|i| format!("第 {i} 段：這是測試用的醫學影像關鍵點偵測與跨時段對位實驗說明。")).collect::<Vec<_>>().join("\n\n");
        let chunks = chunk_text("【作者分享：paper.pdf】", &body, 300);
        assert!(chunks.len() >= 3, "got {} chunks", chunks.len());
        assert!(chunks.iter().all(|c| c.starts_with("【作者分享：paper.pdf】")));
    }
}
