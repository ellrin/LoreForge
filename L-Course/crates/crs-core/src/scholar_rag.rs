//! Embedded Scholar RAG (`M09`) — Pure Rust `rusqlite` WAL + Dual FTS5
//! (`porter unicode61` for English technical terms + `trigram` for CJK/Japanese)
//! + Quantized `int8` Cosine Vector Search + Reciprocal Rank Fusion (RRF, k=60).
//!
//! Designed strictly for 32 GB Apple Silicon UMA coexistence with the shared single
//! `llama-server`: zero external vector DB daemon, < 50 MB RAM even at 50 scholars
//! (60,000 chunks), and supports `fastembed` CPU (384d) or Gemini Embedding 2 MRL (768d).

use std::collections::HashMap;
use std::path::Path;

use rusqlite::{Connection, params};

use crate::dialogue::RetrievedChunk;

#[derive(Debug, Clone)]
pub struct NewPaperChunk {
    pub scholar_id: String,
    pub paper_sha256: String,
    pub paper_title: String,
    pub year: i32,
    pub era: String, // "classic" | "recent"
    pub page_num: u32,
    pub doc_total_pages: u32,
    pub section_path: String,
    pub content: String,
    /// Optional L2-normalized embedding quantized to `i8` (`[-127, 127]`).
    pub embedding_i8: Option<Vec<i8>>,
}

/// Quantizes an arbitrary `f32` embedding into L2-normalized `i8` (`[-127, 127]`), 4x smaller than f32.
pub fn quantize_l2_i8(vec: &[f32]) -> Vec<i8> {
    let norm: f32 = vec.iter().filter(|v| v.is_finite()).map(|v| v * v).sum::<f32>().sqrt();
    if norm <= 1e-12 {
        return vec![0i8; vec.len()];
    }
    vec.iter()
        .map(|&v| {
            let u = if v.is_finite() { (v / norm).clamp(-1.0, 1.0) } else { 0.0 };
            (u * 127.0).round().clamp(-127.0, 127.0) as i8
        })
        .collect()
}

/// Cosine similarity between two `i8` quantized vectors, strictly clamped in `[-1.0, 1.0]`.
pub fn cosine_i8(a: &[i8], b: &[i8]) -> f64 {
    if a.len() != b.len() || a.is_empty() {
        return 0.0;
    }
    let mut dot: i64 = 0;
    let mut na: i64 = 0;
    let mut nb: i64 = 0;
    for (&x, &y) in a.iter().zip(b.iter()) {
        let xi = i64::from(x);
        let yi = i64::from(y);
        dot += xi * yi;
        na += xi * xi;
        nb += yi * yi;
    }
    let denom = ((na as f64).sqrt()) * ((nb as f64).sqrt());
    if denom <= 1e-12 {
        0.0
    } else {
        ((dot as f64) / denom).clamp(-1.0, 1.0)
    }
}

pub struct ScholarRagDb {
    conn: Connection,
}

impl ScholarRagDb {
    pub fn open(path: &Path) -> Result<Self, rusqlite::Error> {
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let conn = Connection::open(path)?;
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             PRAGMA mmap_size = 268435456;
             CREATE TABLE IF NOT EXISTS paper_chunks (
               chunk_id        INTEGER PRIMARY KEY AUTOINCREMENT,
               scholar_id      TEXT NOT NULL,
               paper_sha256    TEXT NOT NULL,
               paper_title     TEXT NOT NULL,
               year            INTEGER NOT NULL,
               era             TEXT NOT NULL CHECK (era IN ('classic', 'recent')),
               page_num        INTEGER NOT NULL CHECK (page_num >= 1),
               doc_total_pages INTEGER NOT NULL DEFAULT 0,
               section_path    TEXT NOT NULL,
               content         TEXT NOT NULL,
               embedding_i8    BLOB
             );
             CREATE INDEX IF NOT EXISTS idx_chunks_scholar ON paper_chunks(scholar_id, era);
             CREATE VIRTUAL TABLE IF NOT EXISTS chunks_fts_en USING fts5(
               content, content='paper_chunks', content_rowid='chunk_id', tokenize='porter unicode61'
             );
             CREATE VIRTUAL TABLE IF NOT EXISTS chunks_fts_cjk USING fts5(
               content, content='paper_chunks', content_rowid='chunk_id', tokenize='trigram'
             );
             CREATE TRIGGER IF NOT EXISTS trg_chunks_ai AFTER INSERT ON paper_chunks BEGIN
               INSERT INTO chunks_fts_en(rowid, content) VALUES (new.chunk_id, new.content);
               INSERT INTO chunks_fts_cjk(rowid, content) VALUES (new.chunk_id, new.content);
             END;
             CREATE TRIGGER IF NOT EXISTS trg_chunks_ad AFTER DELETE ON paper_chunks BEGIN
               INSERT INTO chunks_fts_en(chunks_fts_en, rowid, content) VALUES('delete', old.chunk_id, old.content);
               INSERT INTO chunks_fts_cjk(chunks_fts_cjk, rowid, content) VALUES('delete', old.chunk_id, old.content);
             END;",
        )?;
        Ok(Self { conn })
    }

    pub fn open_in_memory() -> Result<Self, rusqlite::Error> {
        Self::open(Path::new(":memory:"))
    }

    pub fn insert_chunk(&self, c: &NewPaperChunk) -> Result<i64, rusqlite::Error> {
        let era = if c.era == "recent" { "recent" } else { "classic" };
        let page = c.page_num.max(1);
        let blob: Option<Vec<u8>> = c.embedding_i8.as_ref().map(|v| v.iter().map(|&x| x as u8).collect());
        self.conn.execute(
            "INSERT INTO paper_chunks
             (scholar_id, paper_sha256, paper_title, year, era, page_num, doc_total_pages, section_path, content, embedding_i8)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                c.scholar_id,
                c.paper_sha256,
                c.paper_title,
                c.year,
                era,
                page,
                c.doc_total_pages,
                c.section_path,
                c.content,
                blob
            ],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Hybrid RRF search (`k=60`) combining English FTS5, CJK trigram FTS5, and partitioned `i8` vector KNN.
    /// When `boost_recent` is true, `era = 'recent'` papers receive a 1.25x RRF boost.
    pub fn search_hybrid(
        &self,
        scholar_id: &str,
        query: &str,
        query_embedding_i8: Option<&[i8]>,
        boost_recent: bool,
        top_k: usize,
    ) -> Result<Vec<RetrievedChunk>, rusqlite::Error> {
        let mut rrf_scores: HashMap<i64, f64> = HashMap::new();
        let k_const = 60.0;

        // 1. English FTS5 lexical match
        let en_terms: Vec<String> = query
            .split(|c: char| !c.is_ascii_alphanumeric())
            .filter(|w| w.len() >= 2)
            .map(|w| format!("\"{w}\""))
            .collect();
        if !en_terms.is_empty() {
            let fts_q = en_terms.join(" OR ");
            let mut stmt = self.conn.prepare(
                "SELECT p.chunk_id FROM chunks_fts_en f
                 JOIN paper_chunks p ON p.chunk_id = f.rowid
                 WHERE p.scholar_id = ?1 AND chunks_fts_en MATCH ?2
                 ORDER BY bm25(chunks_fts_en) LIMIT 30",
            )?;
            if let Ok(rows) = stmt.query_map(params![scholar_id, fts_q], |r| r.get::<_, i64>(0)) {
                for (rank, cid) in rows.flatten().enumerate() {
                    *rrf_scores.entry(cid).or_default() += 1.0 / (k_const + (rank as f64) + 1.0);
                }
            }
        }

        // 2. CJK / Japanese trigram FTS5 (triggers when >= 3 chars exist)
        let clean_cjk: String = query.chars().filter(|c| !c.is_whitespace() && !c.is_ascii_punctuation()).collect();
        if clean_cjk.chars().count() >= 3 {
            let safe_q = format!("\"{}\"", clean_cjk.replace('"', ""));
            let mut stmt = self.conn.prepare(
                "SELECT p.chunk_id FROM chunks_fts_cjk f
                 JOIN paper_chunks p ON p.chunk_id = f.rowid
                 WHERE p.scholar_id = ?1 AND chunks_fts_cjk MATCH ?2
                 ORDER BY bm25(chunks_fts_cjk) LIMIT 30",
            )?;
            if let Ok(rows) = stmt.query_map(params![scholar_id, safe_q], |r| r.get::<_, i64>(0)) {
                for (rank, cid) in rows.flatten().enumerate() {
                    *rrf_scores.entry(cid).or_default() += 1.0 / (k_const + (rank as f64) + 1.0);
                }
            }
        }

        // 3. Partitioned `i8` vector KNN scan (fast single-scholar scan, < 0.5 ms for ~1,500 chunks)
        if let Some(qvec) = query_embedding_i8 {
            let mut stmt = self.conn.prepare(
                "SELECT chunk_id, embedding_i8 FROM paper_chunks WHERE scholar_id = ?1 AND embedding_i8 IS NOT NULL",
            )?;
            let mut vec_hits: Vec<(i64, f64)> = stmt
                .query_map(params![scholar_id], |r| {
                    let cid: i64 = r.get(0)?;
                    let blob: Vec<u8> = r.get(1)?;
                    Ok((cid, blob))
                })?
                .flatten()
                .map(|(cid, blob)| {
                    let emb: Vec<i8> = blob.into_iter().map(|b| b as i8).collect();
                    (cid, cosine_i8(qvec, &emb))
                })
                .filter(|(_, sim)| *sim > 0.0)
                .collect();
            vec_hits.sort_by(|a, b| b.1.total_cmp(&a.1));
            for (rank, (cid, _)) in vec_hits.into_iter().take(30).enumerate() {
                *rrf_scores.entry(cid).or_default() += 1.0 / (k_const + (rank as f64) + 1.0);
            }
        }

        if rrf_scores.is_empty() {
            return Ok(vec![]);
        }

        // Fetch metadata & apply optional recency boost
        let mut results: Vec<(f64, RetrievedChunk)> = Vec::new();
        let mut stmt = self.conn.prepare(
            "SELECT chunk_id, paper_title, year, paper_sha256, page_num, doc_total_pages, content, era
             FROM paper_chunks WHERE chunk_id = ?1",
        )?;
        for (cid, base_score) in rrf_scores {
            if let Ok((score, chunk)) = stmt.query_row(params![cid], |r| {
                let era: String = r.get(7)?;
                let mult = if boost_recent && era == "recent" { 1.25 } else { 1.0 };
                Ok((
                    base_score * mult,
                    RetrievedChunk {
                        chunk_id: r.get(0)?,
                        paper_title: r.get(1)?,
                        year: r.get(2)?,
                        paper_sha256: r.get(3)?,
                        page: r.get::<_, u32>(4)?,
                        doc_total_pages: r.get::<_, u32>(5)?,
                        snippet: r.get(6)?,
                    },
                ))
            }) {
                results.push((score, chunk));
            }
        }
        results.sort_by(|a, b| b.0.total_cmp(&a.0));
        Ok(results.into_iter().take(top_k).map(|(_, c)| c).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hybrid_en_cjk_and_i8_vector_retrieval_with_recency_boost() {
        let db = ScholarRagDb::open_in_memory().unwrap();
        let v_classic = quantize_l2_i8(&[1.0, 0.2, 0.0, 0.0]);
        let v_recent = quantize_l2_i8(&[0.9, 0.4, 0.0, 0.0]);
        assert!(cosine_i8(&v_classic, &v_recent) >= -1.0 && cosine_i8(&v_classic, &v_recent) <= 1.0);

        let c1 = db
            .insert_chunk(&NewPaperChunk {
                scholar_id: "hinton".into(),
                paper_sha256: "sha_classic".into(),
                paper_title: "Learning Representations by Back-Propagating Errors".into(),
                year: 1986,
                era: "classic".into(),
                page_num: 2,
                doc_total_pages: 4,
                section_path: "1".into(),
                content: "Backpropagation adjusts weights via chain rule 反向傳播演算法".into(),
                embedding_i8: Some(v_classic),
            })
            .unwrap();
        let c2 = db
            .insert_chunk(&NewPaperChunk {
                scholar_id: "hinton".into(),
                paper_sha256: "sha_recent".into(),
                paper_title: "The Forward-Forward Algorithm".into(),
                year: 2022,
                era: "recent".into(),
                page_num: 5,
                doc_total_pages: 14,
                section_path: "2.1".into(),
                content: "Forward-Forward replaces backpropagation with two forward passes 局部良度函數".into(),
                embedding_i8: Some(v_recent.clone()),
            })
            .unwrap();
        assert_ne!(c1, c2);

        // CJK trigram search
        let cjk = db.search_hybrid("hinton", "局部良度函數", None, false, 5).unwrap();
        assert_eq!(cjk.len(), 1);
        assert_eq!(cjk[0].chunk_id, c2);
        assert_eq!(cjk[0].page, 5);

        // Vector + English + recency boost ranks recent Forward-Forward #1
        let hybrid = db.search_hybrid("hinton", "backpropagation", Some(&v_recent), true, 5).unwrap();
        assert!(!hybrid.is_empty());
        assert_eq!(hybrid[0].chunk_id, c2);
    }
}
