//! Granite Docling V2 (500M / 2B) MLX sidecar runner & idle-unloading daemon client.
//!
//! Mirrors `lore-upscale`'s pattern:
//! - Materializes the embedded `granite_docling_worker.py` under `<LOCAL_LLM_HOME>/runtimes/granite/scripts/`.
//! - Acquires a short `SharedRuntime::begin_tool_blocking("granite-docling", ...)` slot when a
//!   `SharedRuntime` is supplied so GPU bursts never collide with foreground `llama-server` calls.
//! - Supports both persistent idle-unloading HTTP sidecar (`DoclingService`, auto-exits after
//!   180s idle to free RAM) and one-shot CLI execution (`convert_once`).
//! - Offline tests inject a fake executable (`DoclingRunner::with_command`).

use crate::GraniteLayout;
use crate::doclang::{PageDoc, parse_doclang};
use lore_llm::shared_runtime::SharedRuntime;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::Duration;

const WORKER_SCRIPT: &str = include_str!("scripts/granite_docling_worker.py");

/// Which Granite Docling V2 variant to run.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DoclingModel {
    /// 500M (~1.1 GB MLX): ultra-fast with adaptive density router; ideal for L-Shelf background
    /// first-page indexing and bulk document ingestion.
    M500,
    /// 2B (~3.0 GB MLX): highest accuracy on dense 2-column academic papers, tables, and LaTeX
    /// formulas; ideal for L-Reader and L-Slide.
    B2,
}

impl DoclingModel {
    pub fn repo(self) -> &'static str {
        match self {
            DoclingModel::M500 => crate::DOCLING_500M_REPO,
            DoclingModel::B2 => crate::DOCLING_2B_REPO,
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            DoclingModel::M500 => "granite-docling-v2-500m",
            DoclingModel::B2 => "granite-docling-v2-2b",
        }
    }
}

/// Options for converting a PDF or image with Granite Docling V2.
#[derive(Debug, Clone)]
pub struct ConvertOptions {
    pub variant: DoclingModel,
    /// Specific 1-based pages to parse (empty = all or `first_pages`).
    pub pages: Vec<u32>,
    /// Parse only the first N pages (e.g. `Some(2)` for L-Shelf background intake).
    pub first_pages: Option<u32>,
    /// Prompt tag: `"<doclang>"` (full structure), or targeted tags.
    pub prompt_tag: String,
    pub max_tokens: u32,
    pub dpi: u32,
}

impl Default for ConvertOptions {
    fn default() -> Self {
        Self {
            variant: DoclingModel::M500,
            pages: Vec::new(),
            first_pages: None,
            prompt_tag: "<doclang>".into(),
            max_tokens: 8192,
            dpi: 144,
        }
    }
}

/// Result of converting a document with Granite Docling V2.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConvertResult {
    pub model: String,
    pub pages: Vec<PageDoc>,
    pub total_ms: u64,
}

#[derive(Debug, Deserialize)]
struct RawWorkerResponse {
    #[serde(default)]
    model: String,
    #[serde(default)]
    pages: Vec<RawWorkerPage>,
    #[serde(default)]
    total_ms: u64,
    #[serde(default)]
    error: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RawWorkerPage {
    page: u32,
    doclang: String,
}

/// Ensure the embedded `granite_docling_worker.py` is materialized on disk and up to date.
pub fn materialize_worker(scripts_dir: &Path) -> Result<PathBuf, String> {
    std::fs::create_dir_all(scripts_dir).map_err(|e| format!("create scripts dir: {e}"))?;
    let path = scripts_dir.join("granite_docling_worker.py");
    let current = std::fs::read_to_string(&path).ok();
    if current.as_deref() != Some(WORKER_SCRIPT) {
        std::fs::write(&path, WORKER_SCRIPT).map_err(|e| format!("write docling worker: {e}"))?;
    }
    Ok(path)
}

/// One-shot runner (also testable with a fake command).
#[derive(Clone)]
pub struct DoclingRunner {
    pub python: PathBuf,
    pub script: PathBuf,
    pub model_dir: PathBuf,
    pub runtime: Option<Arc<SharedRuntime>>,
}

impl DoclingRunner {
    pub fn from_layout(layout: &GraniteLayout, variant: DoclingModel, runtime: Option<Arc<SharedRuntime>>) -> Result<Self, String> {
        let python = layout.docling_python();
        if !python.is_file() {
            return Err(format!("找不到 Granite Docling Python 環境：{}", python.display()));
        }
        let model_dir = layout.docling_model_dir(variant);
        if !layout.has_docling_model(variant) {
            return Err(format!(
                "還沒下載 {}：hf download {} --local-dir \"{}\"",
                variant.id(),
                variant.repo(),
                model_dir.display()
            ));
        }
        let script = materialize_worker(&layout.scripts_dir())?;
        Ok(Self { python, script, model_dir, runtime })
    }

    pub fn with_command(python: PathBuf, script: PathBuf, model_dir: PathBuf) -> Self {
        Self { python, script, model_dir, runtime: None }
    }

    /// Run one-shot conversion synchronously (takes a `SharedRuntime` tool slot if configured).
    pub fn convert_blocking(&self, file: &Path, opts: &ConvertOptions) -> Result<ConvertResult, String> {
        let _ticket = match &self.runtime {
            Some(rt) => Some(rt.begin_tool_blocking("granite-docling", &|| false)?),
            None => None,
        };
        let mut cmd = Command::new(&self.python);
        cmd.arg(&self.script)
            .arg("--model")
            .arg(&self.model_dir)
            .arg("--file")
            .arg(file)
            .arg("--prompt-tag")
            .arg(&opts.prompt_tag)
            .arg("--max-tokens")
            .arg(opts.max_tokens.to_string())
            .arg("--dpi")
            .arg(opts.dpi.to_string());
        if !opts.pages.is_empty() {
            let list = opts.pages.iter().map(u32::to_string).collect::<Vec<_>>().join(",");
            cmd.arg("--pages").arg(list);
        } else if let Some(n) = opts.first_pages {
            cmd.arg("--first-pages").arg(n.to_string());
        }
        let out = cmd.output().map_err(|e| format!("spawn docling worker: {e}"))?;
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr);
            return Err(format!("docling worker exited {}: {}", out.status, stderr.trim()));
        }
        parse_worker_json(&out.stdout)
    }
}

fn parse_worker_json(bytes: &[u8]) -> Result<ConvertResult, String> {
    let raw: RawWorkerResponse =
        serde_json::from_slice(bytes).map_err(|e| format!("invalid docling JSON: {e}"))?;
    if let Some(err) = raw.error {
        return Err(err);
    }
    let pages = raw
        .pages
        .into_iter()
        .map(|p| parse_doclang(p.page, &p.doclang))
        .collect();
    Ok(ConvertResult {
        model: raw.model,
        pages,
        total_ms: raw.total_ms,
    })
}

/// Persistent idle-unloading Granite Docling HTTP sidecar (keeps weights warm across a batch,
/// automatically exits after `idle_secs` of inactivity so RAM returns to 0 MB).
pub struct DoclingService {
    layout: GraniteLayout,
    variant: DoclingModel,
    idle_secs: u64,
    runtime: Option<Arc<SharedRuntime>>,
    inner: Mutex<Option<RunningSidecar>>,
    http: reqwest::Client,
}

struct RunningSidecar {
    port: u16,
    child: Child,
}

impl DoclingService {
    pub fn new(layout: GraniteLayout, variant: DoclingModel, idle_secs: u64, runtime: Option<Arc<SharedRuntime>>) -> Self {
        Self {
            layout,
            variant,
            idle_secs,
            runtime,
            inner: Mutex::new(None),
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(300))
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
        let python = self.layout.docling_python();
        if !python.is_file() {
            return Err(format!("找不到 Granite Docling Python 環境：{}", python.display()));
        }
        let model_dir = self.layout.docling_model_dir(self.variant);
        if !self.layout.has_docling_model(self.variant) {
            return Err(format!("還沒下載 {}", self.variant.id()));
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
            .map_err(|e| format!("spawn docling service: {e}"))?;

        let stdout = child.stdout.take().ok_or("no stdout on docling service")?;
        let mut line = String::new();
        BufReader::new(stdout)
            .read_line(&mut line)
            .map_err(|e| format!("read docling ready line: {e}"))?;
        let v: serde_json::Value =
            serde_json::from_str(&line).map_err(|e| format!("invalid ready line '{line}': {e}"))?;
        let port = v["port"]
            .as_u64()
            .and_then(|p| u16::try_from(p).ok())
            .ok_or("docling ready line missing port")?;

        *guard = Some(RunningSidecar { port, child });
        Ok(port)
    }

    /// Convert a file through the warm idle-unloading sidecar.
    pub async fn convert(&self, file: &Path, opts: &ConvertOptions) -> Result<ConvertResult, String> {
        let _ticket = if let Some(rt) = &self.runtime {
            let rt = rt.clone();
            Some(
                tokio::task::spawn_blocking(move || rt.begin_tool_blocking("granite-docling", &|| false))
                    .await
                    .map_err(|e| e.to_string())??,
            )
        } else {
            None
        };

        let port = self.ensure_started()?;
        let body = json!({
            "path": file.display().to_string(),
            "pages": if opts.pages.is_empty() { serde_json::Value::Null } else { json!(opts.pages) },
            "first_pages": opts.first_pages,
            "prompt_tag": opts.prompt_tag,
            "max_tokens": opts.max_tokens,
            "dpi": opts.dpi,
        });
        let resp = self
            .http
            .post(format!("http://127.0.0.1:{port}/convert"))
            .json(&body)
            .send()
            .await
            .map_err(|e| format!("docling HTTP request failed: {e}"))?;
        let status = resp.status();
        let bytes = resp.bytes().await.map_err(|e| e.to_string())?;
        if !status.is_success() {
            return Err(format!("docling HTTP {status}: {}", String::from_utf8_lossy(&bytes)));
        }
        parse_worker_json(&bytes)
    }

    /// Explicitly unload the sidecar now.
    pub fn stop(&self) {
        let mut guard = self.inner.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(mut s) = guard.take() {
            let _ = s.child.kill();
            let _ = s.child.wait();
        }
    }
}

impl Drop for DoclingService {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fake_worker_roundtrip_parses_doclang() {
        let dir = tempfile::tempdir().unwrap();
        let fake_py = dir.path().join("fake_py.sh");
        let fake_script = dir.path().join("worker.py");
        let fake_pdf = dir.path().join("sample.pdf");
        std::fs::write(&fake_script, "").unwrap();
        std::fs::write(&fake_pdf, b"%PDF-1.4").unwrap();
        std::fs::write(
            &fake_py,
            r#"#!/bin/sh
printf '{"model":"granite-docling-v2-500m","total_ms":42,"pages":[{"page":1,"doclang":"<doclang><title><loc_32><loc_32><loc_480><loc_64>Synthetic Study on Medical Segmentation</title><formula><loc_64><loc_128><loc_448><loc_160>E = mc^2</formula></doclang>"}]}'
"#,
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mut perms = std::fs::metadata(&fake_py).unwrap().permissions();
            perms.set_mode(0o755);
            std::fs::set_permissions(&fake_py, perms).unwrap();
        }

        let runner = DoclingRunner::with_command(fake_py, fake_script, dir.path().to_path_buf());
        let res = runner
            .convert_blocking(&fake_pdf, &ConvertOptions { first_pages: Some(1), ..Default::default() })
            .unwrap();
        assert_eq!(res.pages.len(), 1);
        assert_eq!(res.pages[0].title.as_deref(), Some("Synthetic Study on Medical Segmentation"));
        assert_eq!(res.pages[0].formulas.len(), 1);
        assert_eq!(res.pages[0].formulas[0].content, "E = mc^2");
    }
}
