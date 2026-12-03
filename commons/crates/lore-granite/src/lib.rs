//! IBM Granite document-specialized local models for LoreForge (Issues #3 & #4).
//!
//! Three complementary Apache-2.0 models living cleanly under `LOCAL_LLM_HOME`:
//!
//! 1. **Granite Vision 5.0 4B** (`vision`): official GGUF running in `lore-llm`'s shared
//!    `llama-server` (`granite-vision-5.0-4b-q8` / `q4`). Handles `<chart2csv>`,
//!    `<chart2summary>`, `<tables_html>`, and fixed-schema JSON KVP extraction for photos,
//!    screenshots, IDs, and receipts.
//! 2. **Granite Docling V2 (500M / 2B)** (`docling`, `doclang`): native Apple Silicon MLX-VLM
//!    sidecar turning PDF pages / images into structured `DocLang` (paragraphs, reading order,
//!    bounding boxes, OTSL tables, LaTeX formulas, figure captions). Coordinates GPU time via
//!    `lore_llm::shared_runtime::SharedRuntime::begin_tool_blocking` and auto-unloads after idle.
//! 3. **Granite Embedding 748M Vision R2** (`embed`): OCR-free visual document retrieval sidecar
//!    paired with a compact SQLite WAL `VisualIndex` (~1.5 KiB/page 768-d fp16 single vector for
//!    instant Rust cosine shortlist + optional MaxSim multi-vector rerank on top-K candidates).

pub mod doclang;
pub mod docling;
pub mod embed;
pub mod vision;

use lore_llm::shared_runtime::{Priority, SharedRuntime};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Folder under `LOCAL_LLM_HOME` holding Granite sidecar venvs and materialized worker scripts.
pub const RUNTIME_DIR: &str = "runtimes/granite";
/// Subfolder under `LOCAL_LLM_HOME` for MLX models (`<home>/mlx/<owner>/<repo>`).
pub const MLX_DIR: &str = "mlx";
/// Subfolder under `LOCAL_LLM_HOME` for HuggingFace PyTorch/Transformers models (`<home>/hf/<owner>/<repo>`).
pub const HF_DIR: &str = "hf";

pub const DOCLING_500M_REPO: &str = "ibm-granite/granite-docling-v2-500m-mlx";
pub const DOCLING_2B_REPO: &str = "ibm-granite/granite-docling-v2-2b-mlx";
pub const EMBED_VISION_REPO: &str = "ibm-granite/granite-embedding-748m-vision-r2";
pub const EMBED_TEXT_REPO: &str = "ibm-granite/granite-embedding-311m-multilingual-r2";

/// Resolved filesystem layout for Granite specialized runtimes & weights under `LOCAL_LLM_HOME`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GraniteLayout {
    pub home: PathBuf,
}

/// Snapshot of which Granite models and Python runtimes are installed on disk.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GraniteStatus {
    pub home: Option<String>,
    pub vision_4b_q8: bool,
    pub vision_4b_q4: bool,
    pub docling_500m: bool,
    pub docling_2b: bool,
    pub docling_venv: bool,
    pub embed_vision: bool,
    pub embed_venv: bool,
}

impl GraniteLayout {
    pub fn new(home: impl Into<PathBuf>) -> Self {
        Self { home: home.into() }
    }

    pub fn from_env_or(fallback: Option<&Path>) -> Option<Self> {
        lore_llm::local::home_or(None, fallback).map(Self::new)
    }

    pub fn runtime_root(&self) -> PathBuf {
        self.home.join(RUNTIME_DIR)
    }

    pub fn scripts_dir(&self) -> PathBuf {
        self.runtime_root().join("scripts")
    }

    pub fn docling_python(&self) -> PathBuf {
        self.runtime_root().join("venv-docling/bin/python")
    }

    pub fn embed_python(&self) -> PathBuf {
        self.runtime_root().join("venv-embed/bin/python")
    }

    pub fn docling_model_dir(&self, variant: docling::DoclingModel) -> PathBuf {
        self.home.join(MLX_DIR).join(variant.repo())
    }

    pub fn embed_model_dir(&self) -> PathBuf {
        self.home.join(HF_DIR).join(EMBED_VISION_REPO)
    }

    pub fn has_docling_model(&self, variant: docling::DoclingModel) -> bool {
        let dir = self.docling_model_dir(variant);
        dir.join("config.json").is_file() && dir.join("model.safetensors").is_file()
    }

    pub fn has_docling_ready(&self, variant: docling::DoclingModel) -> bool {
        self.docling_python().is_file() && self.has_docling_model(variant)
    }

    pub fn has_embed_model(&self) -> bool {
        let dir = self.embed_model_dir();
        dir.join("config.json").is_file() && dir.join("model.safetensors").is_file()
    }

    pub fn has_embed_ready(&self) -> bool {
        self.embed_python().is_file() && self.has_embed_model()
    }

    /// Inspect what Granite models & runtimes are currently available on disk.
    pub fn status(&self) -> GraniteStatus {
        let llm_layout = lore_llm::local::Layout::shared(&self.home);
        let cat = lore_llm::Catalog::bundled();
        let has_gguf = |id: &str| {
            cat.get(id)
                .is_some_and(|m| llm_layout.find_model(m).is_some() && llm_layout.find_mmproj(m).is_some())
        };
        GraniteStatus {
            home: Some(self.home.display().to_string()),
            vision_4b_q8: has_gguf(vision::VISION_MODEL_Q8),
            vision_4b_q4: has_gguf(vision::VISION_MODEL_Q4),
            docling_500m: self.has_docling_model(docling::DoclingModel::M500),
            docling_2b: self.has_docling_model(docling::DoclingModel::B2),
            docling_venv: self.docling_python().is_file(),
            embed_vision: self.has_embed_model(),
            embed_venv: self.embed_python().is_file(),
        }
    }
}

/// Returns `true` when any foreground interactive Lore app (`L-Echo`, `L-Paper`, etc.) is actively
/// running or waiting on the local LLM runtime, so background Granite jobs should politely yield.
pub fn foreground_is_busy(rt: &SharedRuntime) -> bool {
    let snap = rt.snapshot_blocking();
    let reg = &snap.registry;
    let active_interactive_lease = reg
        .leases
        .iter()
        .any(|l| l.priority == Priority::Interactive && l.active > 0);
    let interactive_waiter = reg
        .wanting
        .iter()
        .any(|w| w.priority == Priority::Interactive);
    let loading = reg.server.as_ref().is_some_and(|s| s.loading);
    active_interactive_lease || interactive_waiter || loading
}

/// Optional macOS battery guard for background workers: returns `true` when running on battery
/// power below `min_percent` (default 25%). Always returns `false` on AC power or non-macOS.
pub fn is_low_battery(min_percent: u8) -> bool {
    #[cfg(target_os = "macos")]
    {
        let Ok(out) = std::process::Command::new("pmset").args(["-g", "batt"]).output() else {
            return false;
        };
        let text = String::from_utf8_lossy(&out.stdout);
        parse_pmset_low_battery(&text, min_percent)
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = min_percent;
        false
    }
}

/// Pure helper parsing `pmset -g batt` output for offline testing.
pub fn parse_pmset_low_battery(output: &str, min_percent: u8) -> bool {
    if !output.contains("Battery Power") {
        return false;
    }
    for tok in output.split(|c: char| c.is_whitespace() || c == ';') {
        if let Some(num) = tok.strip_suffix('%') {
            if let Ok(pct) = num.parse::<u8>() {
                return pct < min_percent;
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_pmset_battery_state() {
        let on_ac = "Now drawing from 'AC Power'\n -InternalBattery-0\t18%; charging; 1:20 remaining";
        assert!(!parse_pmset_low_battery(on_ac, 25));

        let low_batt = "Now drawing from 'Battery Power'\n -InternalBattery-0\t18%; discharging; 0:45 remaining";
        assert!(parse_pmset_low_battery(low_batt, 25));

        let ok_batt = "Now drawing from 'Battery Power'\n -InternalBattery-0\t72%; discharging; 6:10 remaining";
        assert!(!parse_pmset_low_battery(ok_batt, 25));
    }

    #[test]
    fn detects_layout_files_cleanly() {
        let dir = tempfile::tempdir().unwrap();
        let l = GraniteLayout::new(dir.path());
        assert!(!l.has_docling_ready(docling::DoclingModel::M500));
        assert!(!l.has_embed_ready());

        let m = l.docling_model_dir(docling::DoclingModel::M500);
        std::fs::create_dir_all(&m).unwrap();
        std::fs::write(m.join("config.json"), "{}").unwrap();
        std::fs::write(m.join("model.safetensors"), "x").unwrap();
        assert!(l.has_docling_model(docling::DoclingModel::M500));
        assert!(!l.has_docling_ready(docling::DoclingModel::M500), "venv python missing");

        let py = l.docling_python();
        std::fs::create_dir_all(py.parent().unwrap()).unwrap();
        std::fs::write(&py, "#!/bin/sh\n").unwrap();
        assert!(l.has_docling_ready(docling::DoclingModel::M500));
    }
}
