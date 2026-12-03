//! L-Shelf pending inbox proposals (`<catalog>/inbox.json`), naming templates,
//! `sensitive: true` privacy hard-lock, and user-confirmed batch apply (Issue #4).
//!
//! **Safety Iron Law**: nothing in this module ever moves or renames a file automatically.
//! The background watcher only writes proposals into `inbox.json`; files move only when the
//! author confirms a batch via `POST /api/inbox/apply`, delegating to `filing::apply`
//! (rename-only + `filing-journal.jsonl` + full `POST /api/filing/undo` support).

use crate::filing::{self, Row, Settings};
use crate::filing_ai::{self, Guess, Guesses};
use lore_granite::doclang::PageDoc;
use lore_granite::embed::VisualIndex;
use lore_granite::vision::{ImageKvp, is_sensitive_doc_type};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

pub const INBOX_FILE: &str = "inbox.json";

/// Status of one inbox proposal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProposalStatus {
    /// New file awaiting author review.
    Pending,
    /// Identical `sha256` already exists in the catalog (no model woken).
    Duplicate,
    /// Author dismissed/ignored this proposal.
    Dismissed,
    /// Author applied this proposal (moved/renamed via `filing::apply`).
    Applied,
}

impl Default for ProposalStatus {
    fn default() -> Self {
        ProposalStatus::Pending
    }
}

/// One pending organization proposal generated strictly on-device.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct InboxProposal {
    /// Stable identifier (typically `sha256` or path-derived id).
    pub id: String,
    /// Absolute source path (e.g. `~/Downloads/2403.12345v2.pdf`).
    pub from: String,
    /// Original filename (basename).
    pub name: String,
    /// Lowercase extension without dot (`pdf`, `heic`, `png`, ...).
    pub ext: String,
    pub size: u64,
    pub sha256: String,
    pub detected_at: String,
    #[serde(default)]
    pub status: ProposalStatus,
    /// If `status == Duplicate`, an existing path in the catalog with the same `sha256`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duplicate_of: Option<String>,
    /// Classified document type (`paper`, `slide`, `id_card`, `driver_license`, `receipt`, ...).
    #[serde(default)]
    pub doc_type: String,
    /// Proposed readable filename (with original extension preserved).
    #[serde(default)]
    pub suggested_name: String,
    /// Proposed relative target under `filing.json`'s `root` (e.g. `Research/Papers`, `Personal/IDs`).
    #[serde(default)]
    pub suggested_target: String,
    /// Proposed tags (Traditional Chinese / English).
    #[serde(default)]
    pub suggested_tags: Vec<String>,
    /// Short local explanation shown in the inbox drawer.
    #[serde(default)]
    pub summary: String,
    /// Privacy hard-lock: when true, NO app may send this file to any cloud model.
    #[serde(default)]
    pub sensitive: bool,
    /// Which local model/rule produced this proposal (`granite-docling-v2-500m`, `granite-vision-5.0-4b-q8`, `sha256-dedup`, `rules`).
    #[serde(default)]
    pub model_used: String,
    /// Whether Granite Embedding 748M Vision R2 indexed this file's pages locally.
    #[serde(default)]
    pub visual_indexed: bool,
    #[serde(default)]
    pub visual_pages: u32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct InboxStore {
    pub version: u32,
    /// Keyed by source `from` path so each file on disk has at most one active proposal.
    pub items: BTreeMap<String, InboxProposal>,
}

impl InboxStore {
    pub fn file(catalog_dir: &Path) -> PathBuf {
        catalog_dir.join(INBOX_FILE)
    }

    pub fn load(catalog_dir: &Path) -> InboxStore {
        std::fs::read(Self::file(catalog_dir))
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or(InboxStore { version: 1, items: BTreeMap::new() })
    }

    pub fn save(&self, catalog_dir: &Path) -> Result<(), String> {
        let bytes = serde_json::to_vec_pretty(self).map_err(|e| e.to_string())?;
        lore_catalog::store::write_atomic(&Self::file(catalog_dir), &bytes).map_err(|e| e.to_string())
    }

    /// Active proposals whose source path still exists on disk and haven't been dismissed/applied.
    pub fn active_list(&self) -> Vec<InboxProposal> {
        let mut out: Vec<InboxProposal> = self
            .items
            .values()
            .filter(|p| {
                matches!(p.status, ProposalStatus::Pending | ProposalStatus::Duplicate)
                    && Path::new(&p.from).exists()
            })
            .cloned()
            .collect();
        out.sort_by(|a, b| b.detected_at.cmp(&a.detected_at));
        out
    }

    pub fn pending_count(&self) -> usize {
        self.active_list().len()
    }
}

// ── Naming templates & sanitization ────────────────────────────────────────────────────────

/// Sanitize a proposed filename stem (remove path separators, control chars, collapse spaces).
pub fn sanitize_stem(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    let mut prev_sep = false;
    for ch in raw.trim().chars() {
        if ch.is_control() || matches!(ch, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|') {
            if !prev_sep && !out.is_empty() {
                out.push('_');
                prev_sep = true;
            }
            continue;
        }
        if ch.is_whitespace() {
            if !prev_sep && !out.is_empty() {
                out.push('_');
                prev_sep = true;
            }
            continue;
        }
        out.push(ch);
        prev_sep = ch == '_';
    }
    let trimmed = out.trim_matches(['_', '.', '-']).to_string();
    // Cap length sensibly (by Unicode scalar count) so macOS HFS+/APFS paths stay clean.
    trimmed.chars().take(84).collect()
}

/// Attach the original lowercase extension to a sanitized stem.
pub fn with_ext(stem: &str, ext: &str) -> String {
    let clean_stem = sanitize_stem(stem);
    let ext = ext.trim().trim_start_matches('.').to_lowercase();
    if clean_stem.is_empty() {
        return String::new();
    }
    if ext.is_empty() {
        clean_stem
    } else if clean_stem.to_lowercase().ends_with(&format!(".{ext}")) {
        clean_stem
    } else {
        format!("{clean_stem}.{ext}")
    }
}

/// Extract a 4-digit year (`1990..=2035`) from text or arXiv-style filename (`2403.12345` -> `2024`).
pub fn infer_year(filename: &str, text: &str) -> Option<String> {
    // arXiv ID pattern `YYMM.NNNNN`
    let stem = Path::new(filename).file_stem().and_then(|s| s.to_str()).unwrap_or("");
    let b = stem.as_bytes();
    if b.len() >= 9 && b[0..4].iter().all(u8::is_ascii_digit) && b[4] == b'.' && b[5..9].iter().all(u8::is_ascii_digit) {
        let yy: u32 = stem[0..2].parse().ok()?;
        let mm: u32 = stem[2..4].parse().ok()?;
        if (1..=12).contains(&mm) && yy <= 39 {
            return Some(format!("20{yy:02}"));
        }
    }
    for src in [filename, text] {
        for tok in src.split(|c: char| !c.is_ascii_digit()) {
            if tok.len() == 4
                && let Ok(y) = tok.parse::<u32>()
                && (1990..=2035).contains(&y)
            {
                return Some(tok.to_string());
            }
        }
    }
    None
}

/// Build a concise CamelCase slug from a paper title (max 4 significant words).
fn title_slug(title: &str) -> String {
    const STOP: &[&str] = &[
        "a", "an", "the", "of", "for", "in", "on", "to", "with", "via", "using", "from", "by",
        "and", "or", "toward", "towards", "based", "into", "at", "as",
    ];
    let mut parts: Vec<String> = Vec::new();
    for raw in title.split(|c: char| !c.is_alphanumeric()) {
        if raw.is_empty() {
            continue;
        }
        let low = raw.to_lowercase();
        if STOP.contains(&low.as_str()) {
            continue;
        }
        // Preserve acronyms like MRI / CT / GAN / LLM; otherwise capitalize first letter.
        let tok = if raw.len() <= 5 && raw.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit()) {
            raw.to_string()
        } else {
            let mut cs = raw.chars();
            match cs.next() {
                Some(first) => format!("{}{}", first.to_uppercase(), cs.as_str()),
                None => continue,
            }
        };
        parts.push(tok);
        if parts.len() >= 4 {
            break;
        }
    }
    parts.join("")
}

/// Extract a likely first-author surname from the first lines after a paper's title.
fn infer_first_author_surname(doc: &PageDoc) -> Option<String> {
    let title = doc.title.as_deref().unwrap_or("");
    for p in &doc.paragraphs {
        let line = p.trim();
        if line.is_empty() || line == title || line.len() > 200 {
            continue;
        }
        let low = line.to_lowercase();
        if low.starts_with("abstract") || low.starts_with("introduction") || low.contains("university") && !line.contains(',') {
            continue;
        }
        // First author segment before comma / "and" / superscript digits.
        let first = line.split([',', ';', '∗', '*']).next().unwrap_or("").trim();
        let words: Vec<&str> = first
            .split_whitespace()
            .map(|w| w.trim_matches(|c: char| !c.is_alphabetic() && c != '-'))
            .filter(|w| w.len() >= 2 && w.chars().next().is_some_and(char::is_uppercase))
            .collect();
        if (2..=4).contains(&words.len()) {
            let surname = *words.last().unwrap();
            if !matches!(surname.to_lowercase().as_str(), "university" | "institute" | "department" | "abstract" | "keywords") {
                return Some(surname.to_string());
            }
        }
        break;
    }
    None
}

/// Build a structured proposal from Granite Docling V2 500M first-pages output (PDFs).
pub fn propose_from_doclang(
    path: &Path,
    sha256: &str,
    size: u64,
    detected_at: &str,
    pages: &[PageDoc],
    model_used: &str,
) -> InboxProposal {
    let name = path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let ext = path.extension().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_else(|| "pdf".into());
    let first = pages.first();
    let combined_text: String = pages.iter().map(|p| p.plain_text.as_str()).collect::<Vec<_>>().join("\n");
    let low = format!("{} {}", name.to_lowercase(), combined_text.to_lowercase());

    let sensitive = lore_catalog::category::secret_name("file", &name)
        || ["passport", "護照", "身分證", "駕照", "銀行對帳單", "醫療診斷", "診斷證明", "薪資單", "扣繳憑單", "credit card", "bank statement"]
            .iter()
            .any(|k| low.contains(k));

    let is_paper = !sensitive
        && (low.contains("abstract")
            || low.contains("arxiv")
            || low.contains("references")
            || low.contains("introduction") && first.is_some_and(|p| p.title.is_some()));
    let is_finance = ["invoice", "receipt", "statement", "發票", "收據", "帳單", "明細", "對帳單"]
        .iter()
        .any(|k| low.contains(k));
    let is_contract = ["contract", "agreement", "合約", "契約", "聘書", "協議書"]
        .iter()
        .any(|k| low.contains(k));

    let (doc_type, suggested_target, mut tags) = if sensitive && !is_finance && !is_contract {
        ("id_card".to_string(), "Personal/IDs".to_string(), vec!["#證件/身分".to_string()])
    } else if is_finance {
        ("receipt".to_string(), "Personal/Finance".to_string(), vec!["#財務/帳單".to_string()])
    } else if is_contract {
        ("contract".to_string(), "Personal/Contracts".to_string(), vec!["#個人/合約".to_string()])
    } else if is_paper {
        ("paper".to_string(), "Research/Papers".to_string(), vec!["#論文".to_string()])
    } else {
        ("document".to_string(), "Archive".to_string(), vec!["#文件".to_string()])
    };

    let sensitive = sensitive || is_finance || is_contract || is_sensitive_doc_type(&doc_type);
    let year = infer_year(&name, &combined_text);
    let title = first.and_then(|p| p.title.clone()).unwrap_or_default();

    let suggested_name = if doc_type == "paper" && !title.is_empty() {
        let slug = title_slug(&title);
        let author = first.and_then(infer_first_author_surname);
        let mut parts: Vec<String> = Vec::new();
        if let Some(y) = &year {
            parts.push(y.clone());
        }
        if let Some(a) = author {
            parts.push(a);
        }
        if !slug.is_empty() {
            parts.push(slug);
        }
        if parts.is_empty() {
            name.clone()
        } else {
            with_ext(&parts.join("_"), &ext)
        }
    } else if !title.is_empty() {
        let prefix = year.clone().unwrap_or_else(|| detected_at.chars().take(7).collect());
        let label = match doc_type.as_str() {
            "id_card" => "證件",
            "receipt" => "帳單",
            "contract" => "合約",
            _ => "文件",
        };
        with_ext(&format!("{prefix}_{label}_{}", sanitize_stem(&title)), &ext)
    } else {
        name.clone()
    };

    if let Some(y) = &year {
        tags.push(y.clone());
    }
    let summary = if !title.is_empty() {
        format!("首頁解析標題：{title}")
    } else {
        format!("地端首頁解析完成（{} 頁）", pages.len())
    };

    InboxProposal {
        id: sha256.to_string(),
        from: path.display().to_string(),
        name,
        ext,
        size,
        sha256: sha256.to_string(),
        detected_at: detected_at.to_string(),
        status: ProposalStatus::Pending,
        duplicate_of: None,
        doc_type,
        suggested_name,
        suggested_target,
        suggested_tags: tags,
        summary,
        sensitive,
        model_used: model_used.to_string(),
        visual_indexed: false,
        visual_pages: 0,
    }
}

/// Build a structured proposal from Granite Vision 5.0 4B JSON Schema KVP (photos/screenshots/IDs/receipts).
pub fn propose_from_vision_kvp(
    path: &Path,
    sha256: &str,
    size: u64,
    detected_at: &str,
    kvp: &ImageKvp,
    model_used: &str,
) -> InboxProposal {
    let name = path.file_name().map(|s| s.to_string_lossy().to_string()).unwrap_or_default();
    let ext = path.extension().map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default();
    let sensitive = kvp.sensitive || is_sensitive_doc_type(&kvp.doc_type) || lore_catalog::category::secret_name("file", &name);

    let (target, zh_kind) = match kvp.doc_type.as_str() {
        "id_card" | "passport" | "driver_license" => ("Personal/IDs", "證件"),
        "receipt" | "invoice" | "bank_statement" => ("Personal/Finance", "收據"),
        "medical" => ("Personal/Medical", "醫療"),
        "contract" => ("Personal/Contracts", "合約"),
        "paper_figure" => ("Research/Papers", "圖表"),
        "slide" => ("Research/Slides", "簡報"),
        "screenshot" => ("Media/Photos", "截圖"),
        "photo" => ("Media/Photos", "照片"),
        "note" => ("Archive", "筆記"),
        _ => (if sensitive { "Personal/IDs" } else { "Media/Photos" }, "圖片"),
    };

    let date_prefix = if !kvp.date.trim().is_empty() {
        kvp.date.trim().chars().take(10).collect::<String>()
    } else {
        detected_at.chars().take(7).collect::<String>()
    };
    let subject = if !kvp.title_or_issuer.trim().is_empty() {
        kvp.title_or_issuer.trim()
    } else if !kvp.owner_or_topic.trim().is_empty() {
        kvp.owner_or_topic.trim()
    } else {
        zh_kind
    };
    let stem = if subject == zh_kind {
        format!("{date_prefix}_{zh_kind}")
    } else {
        format!("{date_prefix}_{zh_kind}_{subject}")
    };
    let suggested_name = with_ext(&stem, &ext);

    let mut tags = kvp.suggested_tags.clone();
    if sensitive && !tags.iter().any(|t| t.contains("證件") || t.contains("財務") || t.contains("敏感")) {
        tags.insert(0, format!("#{zh_kind}"));
    }

    let summary = format!(
        "{zh_kind}{}{}",
        if kvp.title_or_issuer.is_empty() { String::new() } else { format!(" · {}", kvp.title_or_issuer) },
        if sensitive { "（🔒 敏感檔案不離機）" } else { "" }
    );

    InboxProposal {
        id: sha256.to_string(),
        from: path.display().to_string(),
        name,
        ext,
        size,
        sha256: sha256.to_string(),
        detected_at: detected_at.to_string(),
        status: ProposalStatus::Pending,
        duplicate_of: None,
        doc_type: kvp.doc_type.clone(),
        suggested_name,
        suggested_target: target.to_string(),
        suggested_tags: tags,
        summary,
        sensitive,
        model_used: model_used.to_string(),
        visual_indexed: false,
        visual_pages: 0,
    }
}

/// Enforce the `sensitive: true` hard-lock across L-Shelf's persistent metadata (`filing-ai.json`
/// and `visual_index.sqlite`) so NO app can ever route this file to a cloud model.
pub fn enforce_sensitive_lock(catalog_dir: &Path, proposal: &InboxProposal) {
    if !proposal.sensitive || proposal.sha256.is_empty() {
        return;
    }
    let mut guesses = Guesses::load(catalog_dir);
    let entry = guesses.guesses.entry(proposal.sha256.clone()).or_insert_with(|| Guess {
        target: proposal.suggested_target.clone(),
        topic: String::new(),
        labels: proposal.suggested_tags.clone(),
        by: "local".into(),
        personal: true,
        reviewed_local: true,
    });
    entry.personal = true;
    entry.reviewed_local = true;
    for tag in &proposal.suggested_tags {
        if !entry.labels.contains(tag) {
            entry.labels.push(tag.clone());
        }
    }
    let _ = guesses.save(catalog_dir);

    if let Ok(vidx) = VisualIndex::open(catalog_dir.join("visual_index.sqlite")) {
        let _ = vidx.set_sensitive(&proposal.sha256, true);
    }
}

/// One user-confirmed apply item from the L-Shelf inbox drawer.
#[derive(Debug, Clone, Deserialize)]
pub struct ApplyItem {
    pub from: String,
    pub target: String,
    #[serde(default)]
    pub rename: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub sensitive: Option<bool>,
}

/// Execute user-confirmed inbox proposals through L-Shelf's existing `filing::apply`
/// (rename-only + journal + undo) and update `inbox.json` + `filing-ai.json`.
pub fn apply_confirmed(
    catalog_dir: &Path,
    settings: &Settings,
    items: &[ApplyItem],
    now: &str,
) -> Result<(filing::Batch, Vec<String>), String> {
    if settings.root.as_os_str().is_empty() {
        return Err("尚未設定歸位根資料夾".into());
    }
    let mut store = InboxStore::load(catalog_dir);
    let mut guesses = Guesses::load(catalog_dir);
    let mut rows: Vec<Row> = Vec::with_capacity(items.len());

    for it in items {
        let from_path = Path::new(&it.from);
        if !from_path.exists() {
            continue;
        }
        let target = filing_ai::normalize_target(&it.target).trim().trim_matches('/').to_string();
        if target.is_empty() || target.contains("..") || target.contains('?') {
            return Err(format!("無效的目標路徑：{}", it.target));
        }
        let rename = it
            .rename
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(|r| {
                if r.contains('/') || r.contains('\\') || r.contains("..") {
                    sanitize_stem(r)
                } else {
                    r.to_string()
                }
            });

        rows.push(Row {
            from: it.from.clone(),
            kind: if from_path.is_dir() { "folder" } else { "file" }.into(),
            files: 1,
            target: Some(target.clone()),
            rename,
            ..Row::default()
        });

        if let Some(prop) = store.items.get_mut(&it.from) {
            if let Some(sens) = it.sensitive {
                prop.sensitive = prop.sensitive || sens; // once sensitive, never silently downgraded
            }
            if !it.tags.is_empty() {
                prop.suggested_tags = it.tags.clone();
            }
            prop.suggested_target = target.clone();
            if let Some(g) = (!prop.sha256.is_empty()).then(|| guesses.guesses.entry(prop.sha256.clone()).or_default()) {
                g.target = target;
                g.by = "local".into();
                g.reviewed_local = true;
                if prop.sensitive {
                    g.personal = true;
                }
                for t in &prop.suggested_tags {
                    if !g.labels.contains(t) {
                        g.labels.push(t.clone());
                    }
                }
            }
        }
    }

    let (batch, skipped) = filing::apply(&rows, &settings.root, &catalog_dir.join(filing::JOURNAL), now);
    if !batch.moves.is_empty() {
        filing::record_moves_in_catalog(catalog_dir, &batch.moves, now);
        for mv in &batch.moves {
            if let Some(prop) = store.items.get_mut(&mv.from) {
                prop.status = ProposalStatus::Applied;
            }
        }
    }
    let _ = guesses.save(catalog_dir);
    let _ = store.save(catalog_dir);
    Ok((batch, skipped))
}

#[cfg(test)]
mod tests {
    use super::*;
    use lore_granite::doclang::parse_doclang;

    #[test]
    fn paper_naming_template_matches_arxiv_style() {
        let doc = parse_doclang(
            1,
            r#"<doclang>
<title><loc_32><loc_32><loc_480><loc_64>Diffusion MRI Reconstruction via Latent Priors</title>
<text><loc_32><loc_72><loc_480><loc_96>Jane Smith, Alex Chen</text>
<text><loc_32><loc_120><loc_480><loc_200>Abstract: We present a diffusion model for MRI reconstruction.</text>
</doclang>"#,
        );
        let p = propose_from_doclang(
            Path::new("/tmp/Downloads/2403.12345v2.pdf"),
            "sha_arxiv",
            1024,
            "2026-12-03T10:00:00Z",
            &[doc],
            "granite-docling-v2-500m",
        );
        assert_eq!(p.doc_type, "paper");
        assert!(!p.sensitive);
        assert_eq!(p.suggested_target, "Research/Papers");
        assert!(p.suggested_name.starts_with("2024_Smith_DiffusionMRI"), "got {}", p.suggested_name);
        assert!(p.suggested_name.ends_with(".pdf"));
    }

    #[test]
    fn vision_kvp_enforces_sensitive_lock_and_naming() {
        let kvp = ImageKvp {
            doc_type: "driver_license".into(),
            title_or_issuer: "駕照正面".into(),
            date: "2026-12".into(),
            owner_or_topic: "ellrin".into(),
            suggested_tags: vec!["#證件/身分".into()],
            sensitive: false, // even if model forgets, hard-lock forces true
        };
        let p = propose_from_vision_kvp(
            Path::new("/tmp/Downloads/IMG_4821.HEIC"),
            "sha_dl",
            2048,
            "2026-12-03T10:00:00Z",
            &kvp,
            "granite-vision-5.0-4b-q8",
        );
        assert!(p.sensitive, "driver_license must enforce sensitive=true");
        assert_eq!(p.suggested_target, "Personal/IDs");
        assert_eq!(p.suggested_name, "2026-12_證件_駕照正面.heic");

        let dir = tempfile::tempdir().unwrap();
        enforce_sensitive_lock(dir.path(), &p);
        let guesses = Guesses::load(dir.path());
        let g = guesses.guesses.get("sha_dl").expect("saved in filing-ai.json");
        assert!(g.personal && g.reviewed_local);
    }

    #[test]
    fn apply_confirmed_renames_moves_journals_and_undoes() {
        let dir = tempfile::tempdir().unwrap();
        let downloads = dir.path().join("Downloads");
        let root = dir.path().join("ShelfRoot");
        let catalog = dir.path().join("catalog");
        std::fs::create_dir_all(&downloads).unwrap();
        std::fs::create_dir_all(&catalog).unwrap();

        let src = downloads.join("IMG_4821.heic");
        std::fs::write(&src, b"synthetic-id-bytes").unwrap();

        let mut store = InboxStore { version: 1, items: BTreeMap::new() };
        store.items.insert(
            src.display().to_string(),
            InboxProposal {
                id: "sha_1".into(),
                from: src.display().to_string(),
                name: "IMG_4821.heic".into(),
                ext: "heic".into(),
                size: 18,
                sha256: "sha_1".into(),
                detected_at: "2026-12-03T10:00:00Z".into(),
                status: ProposalStatus::Pending,
                suggested_name: "2026-12_證件_駕照正面.heic".into(),
                suggested_target: "Personal/IDs".into(),
                suggested_tags: vec!["#證件/身分".into()],
                sensitive: true,
                ..Default::default()
            },
        );
        store.save(&catalog).unwrap();

        let settings = Settings {
            root: root.clone(),
            sources: vec![downloads.clone()],
            ..Default::default()
        };
        let (batch, skipped) = apply_confirmed(
            &catalog,
            &settings,
            &[ApplyItem {
                from: src.display().to_string(),
                target: "Personal/IDs".into(),
                rename: Some("2026-12_證件_駕照正面.heic".into()),
                tags: vec!["#證件/身分".into()],
                sensitive: Some(true),
            }],
            "2026-12-03T10:01:00Z",
        )
        .unwrap();

        assert_eq!((batch.moves.len(), skipped.len()), (1, 0));
        let dest = root.join("Personal/IDs/2026-12_證件_駕照正面.heic");
        assert!(dest.exists(), "file moved and renamed to {}", dest.display());
        assert!(!src.exists());

        // Undo restores original filename and path cleanly.
        let (restored, _) = filing::undo(&catalog.join(filing::JOURNAL)).unwrap();
        assert_eq!(restored, 1);
        assert!(src.exists() && !dest.exists());
    }
}
