//! Granite Embedding 748M Vision R2 sidecar + compact SQLite WAL visual RAG index.
//!
//! Storage layout (Issue #3 §2.3 & §5 Step 3):
//! - Each indexed page stores one L2-normalized 768-dim **f16** vector (**1,536 bytes ≈ 1.5 KiB/page**)
//!   in SQLite (`visual_index.sqlite`, WAL mode).
//! - Stage 1 (Rust): in-memory cosine similarity scan over all stored page vectors (sub-millisecond
//!   for thousands of pages, zero Python overhead for indexing metadata or filtering).
//! - Stage 2 (optional, on-the-fly): sends the top-K shortlist back to the warm Embedding Vision R2
//!   sidecar for **MaxSim multi-vector reranking** (~0.2–0.4s), preserving near-full ColBERT accuracy
//!   without storing 147 KiB/page on disk!
//! - Respects `sensitive: true`: sensitive entries are indexed locally for search (never leaves the
//!   machine) and carry their `sensitive` flag on every hit so callers never leak snippets or paths.

use crate::GraniteLayout;
use lore_llm::shared_runtime::SharedRuntime;
use rusqlite::{Connection, params};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const WORKER_SCRIPT: &str = include_str!("scripts/granite_embed_worker.py");

/// Vector dimension of Granite Embedding 748M Vision R2 single-vector head.
pub const SINGLE_VEC_DIM: usize = 768;

/// One visual page match returned by [`VisualIndex::search_by_vector`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VisualHit {
    pub file_id: String,
    pub path: String,
    pub page: u32,
    pub sha256: String,
    pub score: f32,
    pub sensitive: bool,
}

/// Summary statistics for the visual index.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct VisualStats {
    pub files: usize,
    pub pages: usize,
    pub bytes_on_disk: u64,
}

// ── IEEE-754 binary16 (f16) compact encoding (zero external crate) ─────────────────────────

/// Convert an `f32` to IEEE-754 binary16 (`u16`) with round-to-nearest-even.
pub fn f32_to_f16(val: f32) -> u16 {
    let bits = val.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exp = ((bits >> 23) & 0xff) as i32;
    let frac = bits & 0x007f_ffff;
    if exp == 255 {
        return sign | 0x7c00 | if frac != 0 { 0x0200 } else { 0 };
    }
    let unbiased = exp - 127 + 15;
    if unbiased >= 31 {
        return sign | 0x7c00;
    }
    if unbiased <= 0 {
        if unbiased < -10 {
            return sign;
        }
        let mant = (frac | 0x0080_0000) >> (14 - unbiased);
        return sign | (mant as u16);
    }
    let rounded = (frac + 0x0000_1000) >> 13;
    if rounded >= 0x0400 {
        sign | (((unbiased + 1) as u16) << 10)
    } else {
        sign | ((unbiased as u16) << 10) | (rounded as u16)
    }
}

/// Convert an IEEE-754 binary16 (`u16`) back to `f32`.
pub fn f16_to_f32(h: u16) -> f32 {
    let sign = ((h as u32) & 0x8000) << 16;
    let exp = ((h >> 10) & 0x1f) as u32;
    let frac = (h & 0x03ff) as u32;
    let bits = if exp == 0 {
        if frac == 0 {
            sign
        } else {
            // Subnormal
            let mut f = frac;
            let mut e = 127 - 14;
            while (f & 0x0400) == 0 {
                f <<= 1;
                e -= 1;
            }
            f &= 0x03ff;
            sign | (e << 23) | (f << 13)
        }
    } else if exp == 31 {
        sign | 0x7f80_0000 | (frac << 13)
    } else {
        sign | ((exp + (127 - 15)) << 23) | (frac << 13)
    };
    f32::from_bits(bits)
}

pub fn encode_vec_f16(v: &[f32]) -> Vec<u8> {
    let mut out = Vec::with_capacity(v.len() * 2);
    for &x in v {
        out.extend_from_slice(&f32_to_f16(x).to_le_bytes());
    }
    out
}

pub fn decode_vec_f16(bytes: &[u8]) -> Vec<f32> {
    bytes
        .chunks_exact(2)
        .map(|c| f16_to_f32(u16::from_le_bytes([c[0], c[1]])))
        .collect()
}

pub fn dot_normalized(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b.iter()).map(|(x, y)| x * y).sum()
}

// ── SQLite WAL VisualIndex ─────────────────────────────────────────────────────────────────

/// Compact SQLite WAL index storing 768-d fp16 page embeddings (~1.5 KiB/page).
pub struct VisualIndex {
    path: PathBuf,
}

impl VisualIndex {
    pub fn open(path: impl Into<PathBuf>) -> Result<Self, String> {
        let path = path.into();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("create visual index dir: {e}"))?;
        }
        let idx = Self { path };
        let conn = idx.conn()?;
        conn.execute_batch(
            "PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;
             CREATE TABLE IF NOT EXISTS page_vectors (
                 file_id    TEXT NOT NULL,
                 page       INTEGER NOT NULL,
                 path       TEXT NOT NULL,
                 sha256     TEXT NOT NULL,
                 sensitive  INTEGER NOT NULL DEFAULT 0,
                 dim        INTEGER NOT NULL,
                 vec_f16    BLOB NOT NULL,
                 updated_at TEXT NOT NULL,
                 PRIMARY KEY (file_id, page)
             );
             CREATE INDEX IF NOT EXISTS idx_pv_sha256 ON page_vectors(sha256);
             CREATE INDEX IF NOT EXISTS idx_pv_path ON page_vectors(path);",
        )
        .map_err(|e| format!("init visual_index schema: {e}"))?;
        Ok(idx)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    fn conn(&self) -> Result<Connection, String> {
        let conn = Connection::open(&self.path).map_err(|e| format!("open visual_index: {e}"))?;
        let _ = conn.busy_timeout(Duration::from_secs(5));
        Ok(conn)
    }

    /// Returns `true` if `sha256` already has at least one indexed page.
    pub fn has_sha256(&self, sha256: &str) -> Result<bool, String> {
        let conn = self.conn()?;
        let count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM page_vectors WHERE sha256 = ?1",
                params![sha256],
                |r| r.get(0),
            )
            .map_err(|e| e.to_string())?;
        Ok(count > 0)
    }

    /// Upsert all page vectors for one file (replacing previous pages of the same `file_id`).
    pub fn upsert_file_pages(
        &self,
        file_id: &str,
        path: &str,
        sha256: &str,
        sensitive: bool,
        pages: &[(u32, Vec<f32>)],
    ) -> Result<(), String> {
        let mut conn = self.conn()?;
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        tx.execute("DELETE FROM page_vectors WHERE file_id = ?1", params![file_id])
            .map_err(|e| e.to_string())?;
        let now = chrono::Utc::now().to_rfc3339();
        {
            let mut stmt = tx
                .prepare(
                    "INSERT INTO page_vectors (file_id, page, path, sha256, sensitive, dim, vec_f16, updated_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                )
                .map_err(|e| e.to_string())?;
            for (pno, vec) in pages {
                let blob = encode_vec_f16(vec);
                stmt.execute(params![
                    file_id,
                    *pno as i64,
                    path,
                    sha256,
                    if sensitive { 1i64 } else { 0i64 },
                    vec.len() as i64,
                    blob,
                    &now,
                ])
                .map_err(|e| e.to_string())?;
            }
        }
        tx.commit().map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Mark a file's indexed pages as `sensitive` (privacy hard-lock propagation).
    pub fn set_sensitive(&self, file_id: &str, sensitive: bool) -> Result<(), String> {
        let conn = self.conn()?;
        conn.execute(
            "UPDATE page_vectors SET sensitive = ?2 WHERE file_id = ?1",
            params![file_id, if sensitive { 1i64 } else { 0i64 }],
        )
        .map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Stage 1: fast cosine shortlist in pure Rust over all stored 768-d fp16 page vectors.
    pub fn search_by_vector(&self, query_vec: &[f32], top_k: usize, min_score: f32) -> Result<Vec<VisualHit>, String> {
        let conn = self.conn()?;
        let mut stmt = conn
            .prepare("SELECT file_id, path, page, sha256, sensitive, vec_f16 FROM page_vectors")
            .map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)? as u32,
                    r.get::<_, String>(3)?,
                    r.get::<_, i64>(4)? != 0,
                    r.get::<_, Vec<u8>>(5)?,
                ))
            })
            .map_err(|e| e.to_string())?;

        let mut hits: Vec<VisualHit> = Vec::new();
        for row in rows.flatten() {
            let (file_id, path, page, sha256, sensitive, blob) = row;
            if blob.len() != query_vec.len() * 2 {
                continue;
            }
            let page_vec = decode_vec_f16(&blob);
            let score = dot_normalized(query_vec, &page_vec);
            if score >= min_score {
                hits.push(VisualHit { file_id, path, page, sha256, score, sensitive });
            }
        }
        hits.sort_by(|a, b| b.score.total_cmp(&a.score));
        hits.truncate(top_k);
        Ok(hits)
    }

    pub fn stats(&self) -> Result<VisualStats, String> {
        let conn = self.conn()?;
        let files: i64 = conn
            .query_row("SELECT COUNT(DISTINCT file_id) FROM page_vectors", [], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        let pages: i64 = conn
            .query_row("SELECT COUNT(*) FROM page_vectors", [], |r| r.get(0))
            .map_err(|e| e.to_string())?;
        let bytes_on_disk = std::fs::metadata(&self.path).map(|m| m.len()).unwrap_or(0);
        Ok(VisualStats {
            files: files.max(0) as usize,
            pages: pages.max(0) as usize,
            bytes_on_disk,
        })
    }
}

// ── Granite Embedding 748M Vision R2 Sidecar Service ───────────────────────────────────────

pub fn materialize_worker(scripts_dir: &Path) -> Result<PathBuf, String> {
    std::fs::create_dir_all(scripts_dir).map_err(|e| format!("create scripts dir: {e}"))?;
    let path = scripts_dir.join("granite_embed_worker.py");
    let current = std::fs::read_to_string(&path).ok();
    if current.as_deref() != Some(WORKER_SCRIPT) {
        std::fs::write(&path, WORKER_SCRIPT).map_err(|e| format!("write embed worker: {e}"))?;
    }
    Ok(path)
}

#[derive(Debug, Deserialize)]
struct EncodeQueryResp {
    vectors: Vec<Vec<f32>>,
}

#[derive(Debug, Deserialize)]
struct EncodeFileResp {
    pages: Vec<EncodedPage>,
}

#[derive(Debug, Deserialize)]
struct EncodedPage {
    page: u32,
    vector: Vec<f32>,
}

#[derive(Debug, Deserialize)]
struct RerankResp {
    scores: Vec<Option<f32>>,
}

/// Persistent idle-unloading Granite Embedding 748M Vision R2 sidecar.
pub struct EmbedService {
    layout: GraniteLayout,
    idle_secs: u64,
    runtime: Option<Arc<SharedRuntime>>,
    inner: Mutex<Option<RunningEmbed>>,
    http: reqwest::Client,
}

struct RunningEmbed {
    port: u16,
    child: Child,
}

impl EmbedService {
    pub fn new(layout: GraniteLayout, idle_secs: u64, runtime: Option<Arc<SharedRuntime>>) -> Self {
        Self {
            layout,
            idle_secs,
            runtime,
            inner: Mutex::new(None),
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(180))
                .build()
                .expect("reqwest client"),
        }
    }

    fn ensure_started(&self) -> Result<u16, String> {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(s) = guard.as_mut() {
            if matches!(s.child.try_wait(), Ok(None)) {
                return Ok(s.port);
            }
            *guard = None;
        }
        let python = self.layout.embed_python();
        if !python.is_file() {
            return Err(format!("找不到 Granite Embedding Python 環境：{}", python.display()));
        }
        let model_dir = self.layout.embed_model_dir();
        if !self.layout.has_embed_model() {
            return Err(format!(
                "還沒下載 Granite Embedding Vision R2：hf download {} --local-dir \"{}\"",
                crate::EMBED_VISION_REPO,
                model_dir.display()
            ));
        }
        let script = materialize_worker(&self.layout.scripts_dir())?;
        let mut child = Command::new(&python)
            .arg(&script)
            .arg("--model")
            .arg(&model_dir)
            .arg("--serve")
            .arg("--port")
            .arg("0")
            .arg("--idle-secs")
            .arg(self.idle_secs.to_string())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("spawn embed service: {e}"))?;

        let stdout = child.stdout.take().ok_or("no stdout on embed service")?;
        let mut line = String::new();
        BufReader::new(stdout)
            .read_line(&mut line)
            .map_err(|e| format!("read embed ready line: {e}"))?;
        let v: serde_json::Value =
            serde_json::from_str(&line).map_err(|e| format!("invalid embed ready line '{line}': {e}"))?;
        let port = v["port"]
            .as_u64()
            .and_then(|p| u16::try_from(p).ok())
            .ok_or("embed ready line missing port")?;

        *guard = Some(RunningEmbed { port, child });
        Ok(port)
    }

    async fn with_tool_slot<F, Fut, T>(&self, f: F) -> Result<T, String>
    where
        F: FnOnce(u16) -> Fut,
        Fut: std::future::Future<Output = Result<T, String>>,
    {
        let _ticket = if let Some(rt) = &self.runtime {
            let rt = rt.clone();
            Some(
                tokio::task::spawn_blocking(move || rt.begin_tool_blocking("granite-embed", &|| false))
                    .await
                    .map_err(|e| e.to_string())??,
            )
        } else {
            None
        };
        let port = self.ensure_started()?;
        f(port).await
    }

    /// Encode one text query (any language, including zh-TW querying English PDFs) into a 768-d vector.
    pub async fn encode_query(&self, query: &str) -> Result<Vec<f32>, String> {
        let q = query.to_string();
        self.with_tool_slot(|port| async move {
            let resp = self
                .http
                .post(format!("http://127.0.0.1:{port}/encode_query"))
                .json(&json!({ "queries": [q] }))
                .send()
                .await
                .map_err(|e| format!("embed query HTTP: {e}"))?;
            if !resp.status().is_success() {
                return Err(format!("embed query HTTP {}", resp.status()));
            }
            let data: EncodeQueryResp = resp.json().await.map_err(|e| e.to_string())?;
            data.vectors.into_iter().next().ok_or_else(|| "empty embedding".into())
        })
        .await
    }

    /// Encode pages of a PDF or image file into `(page_num, 768-d vector)` pairs.
    pub async fn encode_file(&self, file: &Path, max_pages: Option<u32>, dpi: u32) -> Result<Vec<(u32, Vec<f32>)>, String> {
        let path_str = file.display().to_string();
        self.with_tool_slot(|port| async move {
            let resp = self
                .http
                .post(format!("http://127.0.0.1:{port}/encode_file"))
                .json(&json!({ "path": path_str, "max_pages": max_pages, "dpi": dpi }))
                .send()
                .await
                .map_err(|e| format!("embed file HTTP: {e}"))?;
            if !resp.status().is_success() {
                return Err(format!("embed file HTTP {}", resp.status()));
            }
            let data: EncodeFileResp = resp.json().await.map_err(|e| e.to_string())?;
            Ok(data.pages.into_iter().map(|p| (p.page, p.vector)).collect())
        })
        .await
    }

    /// Full 2-stage search: 1.5 KiB/page single-vector shortlist + optional MaxSim multi-vector rerank.
    pub async fn search_with_rerank(
        &self,
        index: &VisualIndex,
        query: &str,
        top_k: usize,
        rerank_top_n: usize,
    ) -> Result<Vec<VisualHit>, String> {
        let qvec = self.encode_query(query).await?;
        let mut hits = index.search_by_vector(&qvec, rerank_top_n.max(top_k), 0.15)?;
        if hits.is_empty() || rerank_top_n == 0 {
            hits.truncate(top_k);
            return Ok(hits);
        }
        let candidates: Vec<serde_json::Value> = hits
            .iter()
            .take(rerank_top_n)
            .map(|h| json!({ "path": h.path, "page": h.page }))
            .collect();
        let q = query.to_string();
        let scores: Vec<Option<f32>> = self
            .with_tool_slot(|port| async move {
                let resp = self
                    .http
                    .post(format!("http://127.0.0.1:{port}/rerank"))
                    .json(&json!({ "query": q, "candidates": candidates }))
                    .send()
                    .await
                    .map_err(|e| format!("embed rerank HTTP: {e}"))?;
                if !resp.status().is_success() {
                    return Err(format!("embed rerank HTTP {}", resp.status()));
                }
                let data: RerankResp = resp.json().await.map_err(|e| e.to_string())?;
                Ok(data.scores)
            })
            .await?;

        for (hit, maybe_sc) in hits.iter_mut().zip(scores.into_iter()) {
            if let Some(sc) = maybe_sc {
                hit.score = sc;
            }
        }
        hits.sort_by(|a, b| b.score.total_cmp(&a.score));
        hits.truncate(top_k);
        Ok(hits)
    }

    pub fn stop(&self) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(mut s) = guard.take() {
            let _ = s.child.kill();
            let _ = s.child.wait();
        }
    }
}

impl Drop for EmbedService {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unit_vec(dim: usize, hot: usize) -> Vec<f32> {
        let mut v = vec![0.0f32; dim];
        v[hot] = 1.0;
        v
    }

    #[test]
    fn f16_roundtrip_preserves_cosine_accuracy() {
        let mut a: Vec<f32> = (0..768).map(|i| ((i as f32) * 0.013).sin()).collect();
        let norm: f32 = a.iter().map(|x| x * x).sum::<f32>().sqrt();
        for x in &mut a {
            *x /= norm;
        }
        let encoded = encode_vec_f16(&a);
        assert_eq!(encoded.len(), 1536, "768-d fp16 must be exactly 1.5 KiB per page");
        let decoded = decode_vec_f16(&encoded);
        let sim = dot_normalized(&a, &decoded);
        assert!(sim > 0.9999, "cosine self-similarity after fp16 quantization: {sim}");
    }

    #[test]
    fn visual_index_upsert_search_and_sensitive_flag() {
        let dir = tempfile::tempdir().unwrap();
        let idx = VisualIndex::open(dir.path().join("visual_index.sqlite")).unwrap();

        idx.upsert_file_pages(
            "f_paper",
            "/tmp/paper.pdf",
            "sha_paper",
            false,
            &[(1, unit_vec(8, 0)), (2, unit_vec(8, 1))],
        )
        .unwrap();
        idx.upsert_file_pages(
            "f_id",
            "/tmp/id_scan.png",
            "sha_id",
            true,
            &[(1, unit_vec(8, 2))],
        )
        .unwrap();

        assert!(idx.has_sha256("sha_paper").unwrap());
        assert!(!idx.has_sha256("sha_missing").unwrap());

        let hits = idx.search_by_vector(&unit_vec(8, 1), 5, 0.5).unwrap();
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].file_id, "f_paper");
        assert_eq!(hits[0].page, 2);
        assert!(!hits[0].sensitive);

        let id_hits = idx.search_by_vector(&unit_vec(8, 2), 5, 0.5).unwrap();
        assert_eq!(id_hits.len(), 1);
        assert!(id_hits[0].sensitive);

        let stats = idx.stats().unwrap();
        assert_eq!(stats.files, 2);
        assert_eq!(stats.pages, 3);
    }
}
