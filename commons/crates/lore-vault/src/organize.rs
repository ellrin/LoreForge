//! Auto-tagging, 3-layer folder planning, convergence, filename sanitization, and offline fallback.

use crate::taxonomy::{FolderTree, Taxonomy};
use crate::Format;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

/// Extracted summary of a document fed into the organizer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocSnippet {
    pub format: Format,
    /// Document title (if known) or current filename stem.
    pub title: String,
    /// Excerpt of document body (caller may pass full text; builder truncates safely).
    pub body: String,
    /// Optional hint from context (e.g. `"paper"`, `"book"`, `"reading-note"`, `"slide"`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
    /// Existing user tags, if any.
    #[serde(default)]
    pub existing_tags: Vec<String>,
    /// Existing filename or folder name (without extension) for context.
    #[serde(default)]
    pub current_name: String,
}

impl DocSnippet {
    /// Character count of title + body (excluding whitespace), used to decide whether a draft has
    /// enough content to auto-organize.
    pub fn content_chars(&self) -> usize {
        self.title.chars().filter(|c| !c.is_whitespace()).count()
            + self.body.chars().filter(|c| !c.is_whitespace()).count()
    }
}

/// Structured result of tagging + 3-layer path + filename planning.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OrganizePlan {
    /// 3 to 6 concise semantic tags (Traditional Chinese or domain English terms).
    pub tags: Vec<String>,
    /// Layer 1: controlled category (e.g. `論文`, `閱讀筆記`, `簡報`, `計畫書`, ...).
    pub l1: String,
    /// Layer 2: domain / broad subject (e.g. `醫學影像`, `深度學習`, `行政事務`).
    pub l2: String,
    /// Layer 3: specific topic / project (e.g. `視網膜分割`, `擴散模型`).
    pub l3: String,
    /// Clean filename stem (without extension and without date prefix; `ops` applies prefix/ext).
    pub filename: String,
    /// Confidence in 0.0..=1.0.
    #[serde(default = "default_conf")]
    pub confidence: f32,
    /// Short Traditional Chinese explanation shown to the user.
    #[serde(default)]
    pub reason: String,
    /// True when produced by rule-based offline fallback rather than an LLM.
    #[serde(default)]
    pub used_fallback: bool,
}

fn default_conf() -> f32 {
    0.8
}

/// System + user prompt pair for the `lore-vault-organize` LLM task.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrganizePrompt {
    pub system: String,
    pub user: String,
}

const MAX_BODY_CHARS: usize = 3200;
const BODY_HEAD_CHARS: usize = 2400;
const BODY_TAIL_CHARS: usize = 600;
const MAX_PROMPT_FOLDERS: usize = 60;
const MAX_PROMPT_TAGS: usize = 40;
const MAX_FOLDER_SEGMENT_CHARS: usize = 32;
const MAX_FILENAME_CHARS: usize = 48;
const MAX_TAGS: usize = 8;

/// Build the structured prompt for `lore-vault-organize`, including the controlled L1 taxonomy,
/// existing 3-layer folders (with their top tags), and known tags so the model converges onto
/// existing folders instead of creating synonym duplicates.
pub fn build_prompt(
    snippet: &DocSnippet,
    tree: &FolderTree,
    taxonomy: &Taxonomy,
    known_tags: &[String],
) -> OrganizePrompt {
    let system = [
        "你是 LoreForge 的本地文件自動歸檔與分類助理。請根據文件內容、現有資料夾樹狀結構與受控分類，規劃最適合的三層資料夾路徑、語意標籤與乾淨檔名。",
        "",
        "【輸出格式要求】",
        "必須只回傳一個合法的 JSON 物件，不可包含 Markdown 程式碼區塊（```）或任何額外說明文字，結構如下：",
        r#"{"tags": ["..."], "l1": "...", "l2": "...", "l3": "...", "filename": "...", "confidence": 0.0-1.0, "reason": "..."}"#,
        "",
        "【欄位規範】",
        "1. tags：3 到 6 個精簡語意標籤（使用繁體中文或常見專業術語），不可加 `#` 前綴，不可重複。",
        "2. l1：必須嚴格從提供的受控第一層分類（L1）清單中選擇一項，不可自行發明清單外的 L1。",
        "3. l2：寬泛的領域／主題（例如：`醫學影像`、`深度學習`、`行政事務`、`個人筆記`）。若所選 L1 下已有語意相同或相近的現有 L2 資料夾，必須強烈優先沿用現有 L2 名稱，避免資料夾碎片化。",
        "4. l3：具體的主題／專案（例如：`視網膜分割`、`擴散模型`）。若所選 L1/L2 下已有語意相同或相近的現有 L3 資料夾，必須強烈優先沿用現有 L3 名稱；唯有現有資料夾皆不適合時，才建立簡潔的新 L3 名稱。",
        r#"5. filename：簡潔清楚的繁體中文或英文檔名主體（不可包含日期前綴、不可包含副檔名、不可包含 `/ \ : * ? " < > |` 等字元，長度不超過 40 字元）。"#,
        "6. 若文件具有實際標題或實質內容，絕不可輸出 `未命名`、`untitled`、`document`、`new file` 等通用佔位名稱。",
        "7. confidence：0.0 到 1.0 之間的浮點數，代表分類把握度。",
        "8. reason：一句簡短的繁體中文說明，解釋分類與命名的理由。",
    ]
    .join("\n");

    let mut user = String::new();

    // Section 1: Document metadata & content
    user.push_str("## 待歸檔文件資訊\n");
    user.push_str(&format!("- 格式：{}\n", snippet.format.as_str()));
    if let Some(hint) = snippet.hint.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        user.push_str(&format!("- 情境提示：{hint}\n"));
    }
    if !snippet.current_name.trim().is_empty() {
        user.push_str(&format!("- 目前名稱：{}\n", snippet.current_name.trim()));
    }
    if !snippet.existing_tags.is_empty() {
        let joined = snippet
            .existing_tags
            .iter()
            .map(|t| t.trim())
            .filter(|t| !t.is_empty())
            .collect::<Vec<_>>()
            .join(", ");
        if !joined.is_empty() {
            user.push_str(&format!("- 現有標籤：{joined}\n"));
        }
    }
    user.push_str(&format!("- 標題：{}\n", snippet.title.trim()));

    let truncated_body = truncate_utf8_body(
        snippet.body.trim(),
        MAX_BODY_CHARS,
        BODY_HEAD_CHARS,
        BODY_TAIL_CHARS,
    );
    user.push_str("\n### 文件內容摘要\n");
    if truncated_body.is_empty() {
        user.push_str("（無內文）\n");
    } else {
        user.push_str(&truncated_body);
        user.push('\n');
    }

    // Section 2: Controlled L1 categories
    user.push_str("\n## 受控第一層分類（L1，必須從中選擇其一）\n");
    if taxonomy.categories.is_empty() {
        user.push_str("論文、閱讀筆記、簡報、寫書、計畫書、工作文件、隨筆筆記\n");
    } else {
        user.push_str(&taxonomy.categories.join("、"));
        user.push('\n');
    }

    // Section 3: Existing 3-layer folder tree (up to 60)
    user.push_str("\n## 現有三層資料夾結構（優先沿用語意相近的既有資料夾）\n");
    if tree.folders.is_empty() {
        user.push_str("（目前尚無既有的三層資料夾）\n");
    } else {
        for folder in tree.folders.iter().take(MAX_PROMPT_FOLDERS) {
            if folder.top_tags.is_empty() {
                user.push_str(&format!("- {} / {} / {}\n", folder.l1, folder.l2, folder.l3));
            } else {
                let tags = folder.top_tags.join(", ");
                user.push_str(&format!(
                    "- {} / {} / {} (標籤: {})\n",
                    folder.l1, folder.l2, folder.l3, tags
                ));
            }
        }
    }

    // Section 4: Known frequently used tags (up to 40)
    user.push_str("\n## 常用標籤參考\n");
    let tags_slice: Vec<&str> = known_tags
        .iter()
        .map(|t| t.trim())
        .filter(|t| !t.is_empty())
        .take(MAX_PROMPT_TAGS)
        .collect();
    if tags_slice.is_empty() {
        user.push_str("（尚無常用標籤）\n");
    } else {
        user.push_str(&tags_slice.join(", "));
        user.push('\n');
    }

    OrganizePrompt { system, user }
}

/// Safely truncate a UTF-8 body string by char count: keep first `head_chars` and last `tail_chars`
/// when total char count exceeds `max_chars`.
fn truncate_utf8_body(body: &str, max_chars: usize, head_chars: usize, tail_chars: usize) -> String {
    let total = body.chars().count();
    if total <= max_chars {
        return body.to_string();
    }
    let head: String = body.chars().take(head_chars).collect();
    let skip = total.saturating_sub(tail_chars);
    let tail: String = body.chars().skip(skip).collect();
    format!("{head}\n...\n（中略）\n...\n{tail}")
}

#[derive(Debug, Deserialize)]
struct RawOrganizePlan {
    #[serde(default)]
    tags: Option<Vec<String>>,
    #[serde(default)]
    l1: Option<String>,
    #[serde(default)]
    l2: Option<String>,
    #[serde(default)]
    l3: Option<String>,
    #[serde(default)]
    filename: Option<String>,
    #[serde(default)]
    confidence: Option<f32>,
    #[serde(default)]
    reason: Option<String>,
}

/// Parse the raw JSON (or fenced markdown JSON) returned by the LLM into an `OrganizePlan`.
pub fn parse_llm_plan(raw: &str) -> Result<OrganizePlan, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("LLM 回傳內容為空".to_string());
    }

    // Try candidate JSON slices in order of specificity:
    // 1. Content inside a markdown code fence (```json ... ``` or ``` ... ```)
    // 2. Balanced top-level `{ ... }` object found in the raw string
    // 3. First `{` to last `}` slice
    let mut candidates: Vec<&str> = Vec::new();

    if let Some(fenced) = extract_markdown_fence(trimmed) {
        candidates.extend(extract_balanced_json_objects(fenced));
        candidates.push(fenced);
    }
    candidates.extend(extract_balanced_json_objects(trimmed));
    if let (Some(start), Some(end)) = (trimmed.find('{'), trimmed.rfind('}')) {
        if start < end {
            candidates.push(&trimmed[start..=end]);
        }
    }
    if candidates.is_empty() {
        candidates.push(trimmed);
    }

    let mut last_err = String::new();
    let mut parsed: Option<RawOrganizePlan> = None;
    for candidate in candidates {
        match serde_json::from_str::<RawOrganizePlan>(candidate) {
            Ok(plan) => {
                parsed = Some(plan);
                break;
            }
            Err(e) => {
                last_err = e.to_string();
            }
        }
    }

    let raw_plan = parsed.ok_or_else(|| format!("無法解析 LLM 回傳的 JSON：{last_err}"))?;

    let l1 = raw_plan.l1.unwrap_or_default().trim().to_string();
    let l2 = raw_plan.l2.unwrap_or_default().trim().to_string();
    let l3 = raw_plan.l3.unwrap_or_default().trim().to_string();
    let filename = raw_plan.filename.unwrap_or_default().trim().to_string();

    if l1.is_empty() && filename.is_empty() {
        return Err("LLM JSON 缺少必要的 l1 或 filename 欄位".to_string());
    }

    let tags = raw_plan
        .tags
        .unwrap_or_default()
        .into_iter()
        .map(|t| t.trim().trim_start_matches('#').trim().to_string())
        .filter(|t| !t.is_empty())
        .collect();

    let confidence = match raw_plan.confidence {
        Some(c) if c.is_finite() => c.clamp(0.0, 1.0),
        _ => default_conf(),
    };

    let reason = raw_plan.reason.unwrap_or_default().trim().to_string();

    Ok(OrganizePlan {
        tags,
        l1,
        l2,
        l3,
        filename,
        confidence,
        reason,
        used_fallback: false,
    })
}

/// Extract content inside the first ``` ... ``` fenced code block, if present.
fn extract_markdown_fence(s: &str) -> Option<&str> {
    let start_fence = s.find("```")?;
    let after_open = &s[start_fence + 3..];
    // Skip optional language tag on the opening fence line (e.g. `json`)
    let newline_idx = after_open.find('\n')?;
    let content_start = &after_open[newline_idx + 1..];
    let end_fence = content_start.find("```")?;
    Some(content_start[..end_fence].trim())
}

/// Find all balanced `{ ... }` JSON object candidates respecting string literals and escapes.
fn extract_balanced_json_objects(s: &str) -> Vec<&str> {
    let bytes = s.as_bytes();
    let mut results = Vec::new();
    let mut i = 0usize;

    while i < bytes.len() {
        if bytes[i] != b'{' {
            i += 1;
            continue;
        }
        let start = i;
        let mut depth = 0usize;
        let mut in_string = false;
        let mut escaped = false;
        let mut found_end = None;

        for (offset, &b) in bytes[start..].iter().enumerate() {
            if in_string {
                if escaped {
                    escaped = false;
                } else if b == b'\\' {
                    escaped = true;
                } else if b == b'"' {
                    in_string = false;
                }
                continue;
            }
            match b {
                b'"' => in_string = true,
                b'{' => depth += 1,
                b'}' => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        found_end = Some(start + offset);
                        break;
                    }
                }
                _ => {}
            }
        }

        if let Some(end) = found_end {
            results.push(&s[start..=end]);
            i = end + 1;
        } else {
            i += 1;
        }
    }

    results
}

/// Deterministic offline fallback plan using format hints, keyword rules, and existing folders.
pub fn fallback_plan(
    snippet: &DocSnippet,
    tree: &FolderTree,
    taxonomy: &Taxonomy,
) -> OrganizePlan {
    let hint_lower = snippet
        .hint
        .as_deref()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    let combined = format!(
        "{}\n{}\n{}",
        snippet.title, snippet.current_name, snippet.body
    );
    let combined_lower = combined.to_ascii_lowercase();

    // 1. Determine L1 category from format, hint, and keywords
    let raw_l1 = determine_fallback_l1(snippet.format, &hint_lower, &combined, &combined_lower);
    let l1 = resolve_l1_local(raw_l1, taxonomy)
        .unwrap_or_else(|| default_l1_for_format(snippet.format, taxonomy));

    // 2. Match against existing folders under that L1 by keyword overlap
    let doc_match_text = format!(
        "{}\n{}",
        combined_lower,
        snippet
            .existing_tags
            .iter()
            .map(|t| t.to_ascii_lowercase())
            .collect::<Vec<_>>()
            .join(" ")
    );

    let best_folder = tree
        .folders
        .iter()
        .filter(|f| f.l1 == l1)
        .filter_map(|folder| {
            let score = score_folder_match(folder, &doc_match_text);
            if score >= 1 {
                Some((score, folder.count, folder))
            } else {
                None
            }
        })
        .max_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)));

    let (l2, l3, matched_folder_tags): (String, String, Vec<String>) = match best_folder {
        Some((_, _, folder)) => (
            folder.l2.clone(),
            folder.l3.clone(),
            folder.top_tags.clone(),
        ),
        None => {
            let inferred_l3 = infer_short_topic(&snippet.title)
                .or_else(|| infer_short_topic(&snippet.current_name))
                .unwrap_or_else(|| "未分類".to_string());
            ("一般".to_string(), inferred_l3, Vec::new())
        }
    };

    // 3. Extract 2-5 tags from existing_tags + matched folder tags + simple keyword extraction
    let tags = extract_fallback_tags(
        snippet,
        &doc_match_text,
        &l1,
        &l2,
        &l3,
        &matched_folder_tags,
    );

    // 4. Derive sanitized filename
    let raw_name = choose_fallback_filename(snippet);
    let stripped_name = strip_leading_date_prefix(raw_name);
    let filename = sanitize_segment(stripped_name, MAX_FILENAME_CHARS, "未命名文件");

    OrganizePlan {
        tags,
        l1,
        l2,
        l3,
        filename,
        confidence: 0.55,
        reason: "離線規則自動分類".to_string(),
        used_fallback: true,
    }
}

fn determine_fallback_l1(
    format: Format,
    hint_lower: &str,
    combined: &str,
    combined_lower: &str,
) -> &'static str {
    // Explicit hint takes priority when recognized
    match hint_lower {
        "slide" | "slides" | "deck" | "pptx" | "presentation" | "簡報" => return "簡報",
        "book" | "books" | "寫書" | "書籍" => return "寫書",
        "reading-note" | "reading_note" | "reading" | "reading notes" | "閱讀筆記" | "讀書筆記" => {
            return "閱讀筆記"
        }
        "proposal" | "grant" | "計畫書" | "研究計畫" => return "計畫書",
        "paper" | "papers" | "論文" => return "論文",
        "work" | "report" | "工作文件" => return "工作文件",
        "note" | "notes" | "隨筆筆記" => return "隨筆筆記",
        _ => {}
    }

    if format == Format::Slide {
        return "簡報";
    }

    if combined_lower.contains("\\book")
        || combined_lower.contains("{book}")
        || combined.contains("寫書")
        || combined.contains("章節大綱")
    {
        return "寫書";
    }

    if combined.contains("閱讀筆記")
        || combined.contains("讀書筆記")
        || combined.contains("摘要")
        || combined.contains("心得")
        || combined_lower.contains("paper notes")
        || combined_lower.contains("review")
    {
        return "閱讀筆記";
    }

    if combined.contains("計畫書")
        || combined.contains("研究計畫")
        || combined.contains("國科會")
        || combined_lower.contains("proposal")
        || combined_lower.contains("grant")
        || combined.contains("申請書")
    {
        return "計畫書";
    }

    if format == Format::Latex
        || combined_lower.contains("\\documentclass")
        || combined_lower.contains("\\begin{abstract}")
        || combined_lower.contains("abstract")
        || combined_lower.contains("introduction")
        || combined.contains("論文")
    {
        return "論文";
    }

    if combined.contains("會議記錄")
        || combined.contains("工作")
        || combined.contains("進度報告")
        || combined.contains("週報")
        || combined.contains("報價")
        || combined.contains("合約")
    {
        return "工作文件";
    }

    "隨筆筆記"
}

fn score_folder_match(folder: &crate::taxonomy::FolderNode, doc_lower: &str) -> usize {
    let mut score = 0usize;

    // Match L3 (most specific)
    let l3_lower = folder.l3.trim().to_ascii_lowercase();
    if l3_lower.chars().count() >= 2 && doc_lower.contains(&l3_lower) {
        score += 3;
    } else {
        for tok in split_match_tokens(&l3_lower) {
            if doc_lower.contains(tok) {
                score += 2;
                break;
            }
        }
    }

    // Match L2
    let l2_lower = folder.l2.trim().to_ascii_lowercase();
    if l2_lower.chars().count() >= 2 && doc_lower.contains(&l2_lower) {
        score += 2;
    } else {
        for tok in split_match_tokens(&l2_lower) {
            if doc_lower.contains(tok) {
                score += 1;
                break;
            }
        }
    }

    // Match top_tags
    for tag in &folder.top_tags {
        let t = tag.trim().to_ascii_lowercase();
        if t.chars().count() >= 2 && doc_lower.contains(&t) {
            score += 1;
        }
    }

    score
}

fn split_match_tokens(s: &str) -> Vec<&str> {
    s.split(|c: char| {
        c.is_whitespace() || matches!(c, '-' | '_' | '/' | '、' | '，' | ',' | '：' | ':' | '(' | ')')
    })
    .map(str::trim)
    .filter(|t| t.chars().count() >= 2)
    .collect()
}

fn infer_short_topic(source: &str) -> Option<String> {
    let trimmed = strip_leading_date_prefix(source.trim());
    if trimmed.is_empty() || is_generic_placeholder(trimmed) {
        return None;
    }
    // Prefer the leading meaningful segment before common subtitle separators
    let first_part = trimmed
        .split(|c: char| matches!(c, '：' | ':' | '—' | '|' | '/'))
        .map(str::trim)
        .find(|s| !s.is_empty())
        .unwrap_or(trimmed);
    let cleaned = sanitize_segment(first_part, 16, "");
    if cleaned.is_empty() || is_generic_placeholder(&cleaned) {
        None
    } else {
        Some(cleaned)
    }
}

fn is_generic_placeholder(s: &str) -> bool {
    let lower = s.trim().to_ascii_lowercase();
    matches!(
        lower.as_str(),
        "" | "未命名"
            | "未命名文件"
            | "新文件"
            | "untitled"
            | "document"
            | "new document"
            | "draft"
            | "草稿"
    )
}

fn choose_fallback_filename(snippet: &DocSnippet) -> &str {
    let title = snippet.title.trim();
    let current = snippet.current_name.trim();
    if !title.is_empty() && !is_generic_placeholder(title) {
        title
    } else if !current.is_empty() && !is_generic_placeholder(current) {
        current
    } else if !title.is_empty() {
        title
    } else if !current.is_empty() {
        current
    } else {
        "未命名文件"
    }
}

fn extract_fallback_tags(
    snippet: &DocSnippet,
    doc_lower: &str,
    l1: &str,
    l2: &str,
    l3: &str,
    matched_folder_tags: &[String],
) -> Vec<String> {
    let mut tags: Vec<String> = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    // 1. Existing user tags
    for t in &snippet.existing_tags {
        push_fallback_tag(&mut tags, &mut seen, t);
    }

    // 2. Folder top_tags that appear in the document
    for t in matched_folder_tags {
        let lower = t.trim().to_ascii_lowercase();
        if lower.chars().count() >= 2 && doc_lower.contains(&lower) {
            push_fallback_tag(&mut tags, &mut seen, t);
        }
    }

    // 3. Common domain keywords found in the document
    const DOMAIN_KEYWORDS: &[(&str, &str)] = &[
        ("醫學影像", "醫學影像"),
        ("視網膜", "視網膜"),
        ("眼底", "眼底"),
        ("分割", "影像分割"),
        ("深度學習", "深度學習"),
        ("機器學習", "機器學習"),
        ("擴散模型", "擴散模型"),
        ("強化學習", "強化學習"),
        ("自然語言", "自然語言處理"),
        ("大型語言模型", "LLM"),
        ("國科會", "國科會"),
        ("研究計畫", "研究計畫"),
        ("會議記錄", "會議記錄"),
        ("進度報告", "進度報告"),
        ("週報", "週報"),
        ("閱讀筆記", "閱讀筆記"),
        ("讀書筆記", "閱讀筆記"),
        ("報價", "報價"),
        ("合約", "合約"),
        ("transformer", "Transformer"),
        ("diffusion", "Diffusion"),
        ("unet", "UNet"),
        ("u-net", "UNet"),
        ("segmentation", "Segmentation"),
        ("retinal", "Retinal"),
        ("medical imaging", "醫學影像"),
        ("llm", "LLM"),
        ("rag", "RAG"),
        ("rust", "Rust"),
        ("python", "Python"),
        ("latex", "LaTeX"),
    ];

    for (needle, label) in DOMAIN_KEYWORDS {
        if doc_lower.contains(needle) {
            push_fallback_tag(&mut tags, &mut seen, label);
        }
    }

    // 4. Title segments
    if tags.len() < 4 {
        for seg in snippet
            .title
            .split(|c: char| {
                c.is_whitespace()
                    || matches!(
                        c,
                        '：' | ':' | '、' | '，' | ',' | '-' | '_' | '|' | '/' | '(' | ')' | '（' | '）' | '—'
                    )
            })
            .map(str::trim)
        {
            if tags.len() >= 5 {
                break;
            }
            push_fallback_tag(&mut tags, &mut seen, seg);
        }
    }

    // 5. Ensure at least 2 tags by using non-generic folder/category labels
    if tags.len() < 2 && l2 != "一般" {
        push_fallback_tag(&mut tags, &mut seen, l2);
    }
    if tags.len() < 2 && l3 != "未分類" && l3 != "綜合" {
        push_fallback_tag(&mut tags, &mut seen, l3);
    }
    if tags.len() < 2 {
        push_fallback_tag(&mut tags, &mut seen, l1);
    }
    if tags.len() < 2 {
        push_fallback_tag(&mut tags, &mut seen, snippet.format.as_str());
    }

    tags
}

fn push_fallback_tag(tags: &mut Vec<String>, seen: &mut HashSet<String>, raw: &str) {
    if tags.len() >= 5 {
        return;
    }
    let cleaned = raw.trim().trim_start_matches('#').trim();
    let len = cleaned.chars().count();
    if len < 2 || len > 20 || is_generic_placeholder(cleaned) {
        return;
    }
    let key = cleaned.to_ascii_lowercase();
    if is_stop_tag(&key) {
        return;
    }
    if seen.insert(key) {
        tags.push(cleaned.to_string());
    }
}

fn is_stop_tag(lower: &str) -> bool {
    matches!(
        lower,
        "the"
            | "and"
            | "for"
            | "with"
            | "from"
            | "this"
            | "that"
            | "into"
            | "about"
            | "using"
            | "based"
            | "study"
            | "notes"
            | "note"
            | "file"
            | "一般"
            | "未分類"
            | "綜合"
    )
}

/// Converge an `OrganizePlan` onto the vault's taxonomy and existing 3-layer folder tree:
/// - snaps `l1` to a canonical category in `taxonomy` (via exact/alias match, fallback by format)
/// - snaps `l2` and `l3` to existing folders when case-insensitive/normalized/substring-equivalent
/// - sanitizes `l1`, `l2`, `l3`, and `filename` (no path separators, control chars, or leading dots)
/// - deduplicates & trims `tags`
pub fn converge_plan(
    plan: OrganizePlan,
    format: Format,
    tree: &FolderTree,
    taxonomy: &Taxonomy,
) -> OrganizePlan {
    // 1. Canonicalize L1
    let resolved_l1 = resolve_l1_local(&plan.l1, taxonomy)
        .unwrap_or_else(|| default_l1_for_format(format, taxonomy));
    let l1 = sanitize_segment(&resolved_l1, MAX_FOLDER_SEGMENT_CHARS, "隨筆筆記");

    // 2. Converge L2 against existing L2 folders under L1
    let raw_l2 = sanitize_segment(&plan.l2, MAX_FOLDER_SEGMENT_CHARS, "");
    let snapped_l2 = if raw_l2.is_empty() {
        String::new()
    } else if let Some(existing_l2s) = tree.l2_by_l1.get(&l1) {
        snap_to_existing(&raw_l2, existing_l2s).unwrap_or(raw_l2)
    } else {
        raw_l2
    };
    let l2 = sanitize_segment(&snapped_l2, MAX_FOLDER_SEGMENT_CHARS, "一般");

    // 3. Converge L3 against existing L3 folders under L1/L2
    let raw_l3 = sanitize_segment(&plan.l3, MAX_FOLDER_SEGMENT_CHARS, "");
    let l1_l2_key = format!("{l1}/{l2}");
    let snapped_l3 = if raw_l3.is_empty() {
        String::new()
    } else if let Some(existing_l3s) = tree.l3_by_l1_l2.get(&l1_l2_key) {
        snap_to_existing(&raw_l3, existing_l3s).unwrap_or(raw_l3)
    } else {
        raw_l3
    };
    let l3 = sanitize_segment(&snapped_l3, MAX_FOLDER_SEGMENT_CHARS, "綜合");

    // 4. Sanitize filename & strip redundant leading YYYY-MM-DD_ prefix
    let stripped_filename = strip_leading_date_prefix(&plan.filename);
    let filename = sanitize_segment(stripped_filename, MAX_FILENAME_CHARS, "文件");

    // 5. Deduplicate, trim, strip leading `#`, drop empties, cap at 8
    let mut tags = Vec::new();
    let mut seen = HashSet::new();
    for tag in plan.tags {
        let cleaned = tag.trim().trim_start_matches('#').trim();
        if cleaned.is_empty() {
            continue;
        }
        let key = cleaned.to_lowercase();
        if seen.insert(key) {
            tags.push(cleaned.to_string());
            if tags.len() >= MAX_TAGS {
                break;
            }
        }
    }

    let confidence = if plan.confidence.is_finite() {
        plan.confidence.clamp(0.0, 1.0)
    } else {
        default_conf()
    };

    OrganizePlan {
        tags,
        l1,
        l2,
        l3,
        filename,
        confidence,
        reason: plan.reason.trim().to_string(),
        used_fallback: plan.used_fallback,
    }
}

/// Resolve a proposed L1 name using `taxonomy.categories` and `taxonomy.aliases` directly
/// (case-insensitive trimmed).
fn resolve_l1_local(raw: &str, taxonomy: &Taxonomy) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    // Exact match in categories
    if let Some(cat) = taxonomy.categories.iter().find(|c| c.as_str() == trimmed) {
        return Some(cat.clone());
    }

    let lower = trimmed.to_lowercase();

    // Case-insensitive match in categories
    if let Some(cat) = taxonomy
        .categories
        .iter()
        .find(|c| c.trim().to_lowercase() == lower)
    {
        return Some(cat.clone());
    }

    // Exact or case-insensitive match in aliases
    let alias_target = taxonomy.aliases.get(trimmed).or_else(|| {
        taxonomy
            .aliases
            .iter()
            .find(|(k, _)| k.trim().to_lowercase() == lower)
            .map(|(_, v)| v)
    });

    if let Some(target) = alias_target {
        let target_trimmed = target.trim();
        if let Some(cat) = taxonomy
            .categories
            .iter()
            .find(|c| c.as_str() == target_trimmed)
        {
            return Some(cat.clone());
        }
        let target_lower = target_trimmed.to_lowercase();
        if let Some(cat) = taxonomy
            .categories
            .iter()
            .find(|c| c.trim().to_lowercase() == target_lower)
        {
            return Some(cat.clone());
        }
        if taxonomy.categories.is_empty() && !target_trimmed.is_empty() {
            return Some(target_trimmed.to_string());
        }
    }

    None
}

fn default_l1_for_format(format: Format, taxonomy: &Taxonomy) -> String {
    let preferred = match format {
        Format::Slide => "簡報",
        Format::Latex => "論文",
        Format::Word => "工作文件",
        Format::Txt => "隨筆筆記",
    };

    if let Some(canon) = resolve_l1_local(preferred, taxonomy) {
        return canon;
    }

    taxonomy
        .categories
        .first()
        .cloned()
        .unwrap_or_else(|| preferred.to_string())
}

/// Normalize a folder name for equivalence comparison: lowercase, strip whitespace, hyphens, underscores.
fn normalize_folder_key(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_whitespace() && !matches!(c, '-' | '_' | '–' | '—'))
        .flat_map(char::to_lowercase)
        .collect()
}

/// Snap `candidate` to an existing folder name if normalized-equal or if one contains the other
/// (both having normalized length >= 2).
fn snap_to_existing(candidate: &str, existing: &[String]) -> Option<String> {
    let cand_norm = normalize_folder_key(candidate);
    if cand_norm.is_empty() {
        return None;
    }

    // Pass 1: exact normalized match
    for ex in existing {
        if normalize_folder_key(ex) == cand_norm {
            return Some(ex.clone());
        }
    }

    // Pass 2: containment match when both have length >= 2 chars
    let cand_len = cand_norm.chars().count();
    if cand_len < 2 {
        return None;
    }

    let mut best: Option<(usize, &String)> = None;
    for ex in existing {
        let ex_norm = normalize_folder_key(ex);
        let ex_len = ex_norm.chars().count();
        if ex_len < 2 {
            continue;
        }
        if ex_norm.contains(&cand_norm) || cand_norm.contains(&ex_norm) {
            let diff = ex_len.abs_diff(cand_len);
            if best.is_none_or(|(best_diff, _)| diff < best_diff) {
                best = Some((diff, ex));
            }
        }
    }

    best.map(|(_, ex)| ex.clone())
}

/// Strip one or more redundant leading `YYYY-MM-DD_` date prefixes from a filename stem.
fn strip_leading_date_prefix(raw: &str) -> &str {
    let mut s = raw.trim();
    while s.len() >= 11 {
        let b = s.as_bytes();
        let is_date_prefix = b[0].is_ascii_digit()
            && b[1].is_ascii_digit()
            && b[2].is_ascii_digit()
            && b[3].is_ascii_digit()
            && b[4] == b'-'
            && b[5].is_ascii_digit()
            && b[6].is_ascii_digit()
            && b[7] == b'-'
            && b[8].is_ascii_digit()
            && b[9].is_ascii_digit()
            && b[10] == b'_';
        if is_date_prefix {
            s = s[11..].trim_start();
        } else {
            break;
        }
    }
    s
}

/// Sanitize a single path segment (folder name or filename stem) so it is safe on macOS/Linux/Windows.
pub fn sanitize_segment(raw: &str, max_chars: usize, fallback: &str) -> String {
    if max_chars == 0 {
        return fallback.to_string();
    }

    let mut collapsed = String::with_capacity(raw.len());
    let mut last_was_space = false;

    for c in raw.chars() {
        let forbidden = c.is_control()
            || matches!(c, '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|');
        if forbidden || c.is_whitespace() {
            if !last_was_space {
                collapsed.push(' ');
                last_was_space = true;
            }
        } else {
            collapsed.push(c);
            last_was_space = false;
        }
    }

    let trimmed = collapsed.trim_matches(|c: char| c == '.' || c.is_whitespace());
    if trimmed.is_empty() || trimmed == "." || trimmed == ".." {
        return fallback.to_string();
    }

    let truncated: String = trimmed.chars().take(max_chars).collect();
    let final_str = truncated.trim_matches(|c: char| c == '.' || c.is_whitespace());

    if final_str.is_empty() || final_str == "." || final_str == ".." {
        fallback.to_string()
    } else {
        final_str.to_string()
    }
}

/// Format a final filename (or LaTeX folder name) with optional `YYYY-MM-DD_` date prefix and
/// extension, avoiding collisions inside `dest_dir` by appending `-2`, `-3`, ...
pub fn resolve_free_target(
    dest_dir: &Path,
    stem: &str,
    format: Format,
    ext_override: Option<&str>,
    date_prefix: Option<&str>,
    current_path: Option<&Path>,
) -> PathBuf {
    let clean_stem = sanitize_segment(stem, MAX_FILENAME_CHARS, "文件");

    let base = match date_prefix.map(str::trim).filter(|d| !d.is_empty()) {
        Some(d) => {
            let safe_prefix = sanitize_segment(d, 16, "");
            if safe_prefix.is_empty() {
                clean_stem
            } else {
                let prefix_with_sep = format!("{safe_prefix}_");
                if clean_stem.starts_with(&prefix_with_sep) {
                    clean_stem
                } else {
                    format!("{prefix_with_sep}{clean_stem}")
                }
            }
        }
        None => clean_stem,
    };

    let ext: Option<String> = if format.is_package() {
        None
    } else {
        ext_override
            .map(|e| e.trim().trim_start_matches('.'))
            .filter(|e| !e.is_empty())
            .or_else(|| format.default_ext())
            .map(|e| e.to_string())
    };

    let make_candidate = |suffix: Option<usize>| -> PathBuf {
        let name = match (suffix, ext.as_deref()) {
            (None, Some(e)) => format!("{base}.{e}"),
            (None, None) => base.clone(),
            (Some(n), Some(e)) => format!("{base}-{n}.{e}"),
            (Some(n), None) => format!("{base}-{n}"),
        };
        dest_dir.join(name)
    };

    let first = make_candidate(None);
    if is_path_free_or_same(&first, current_path) {
        return first;
    }

    let mut n = 2usize;
    loop {
        let candidate = make_candidate(Some(n));
        if is_path_free_or_same(&candidate, current_path) {
            return candidate;
        }
        n += 1;
    }
}

fn is_path_free_or_same(candidate: &Path, current_path: Option<&Path>) -> bool {
    if let Some(cur) = current_path {
        if candidate == cur {
            return true;
        }
        if let (Ok(c1), Ok(c2)) = (std::fs::canonicalize(candidate), std::fs::canonicalize(cur)) {
            if c1 == c2 {
                return true;
            }
        }
    }
    !candidate.exists() && candidate.symlink_metadata().is_err()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::taxonomy::FolderNode;
    use std::collections::BTreeMap;

    fn sample_tree() -> FolderTree {
        let folders = vec![
            FolderNode {
                l1: "論文".to_string(),
                l2: "醫學影像".to_string(),
                l3: "視網膜分割".to_string(),
                count: 4,
                top_tags: vec!["分割".to_string(), "眼底".to_string(), "UNet".to_string()],
            },
            FolderNode {
                l1: "閱讀筆記".to_string(),
                l2: "深度學習".to_string(),
                l3: "擴散模型".to_string(),
                count: 2,
                top_tags: vec!["Diffusion".to_string(), "生成模型".to_string()],
            },
            FolderNode {
                l1: "工作文件".to_string(),
                l2: "行政事務".to_string(),
                l3: "週報".to_string(),
                count: 5,
                top_tags: vec!["週報".to_string(), "進度".to_string()],
            },
        ];

        let mut l2_by_l1 = BTreeMap::new();
        l2_by_l1.insert("論文".to_string(), vec!["醫學影像".to_string()]);
        l2_by_l1.insert("閱讀筆記".to_string(), vec!["深度學習".to_string()]);
        l2_by_l1.insert("工作文件".to_string(), vec!["行政事務".to_string()]);

        let mut l3_by_l1_l2 = BTreeMap::new();
        l3_by_l1_l2.insert("論文/醫學影像".to_string(), vec!["視網膜分割".to_string()]);
        l3_by_l1_l2.insert("閱讀筆記/深度學習".to_string(), vec!["擴散模型".to_string()]);
        l3_by_l1_l2.insert("工作文件/行政事務".to_string(), vec!["週報".to_string()]);

        FolderTree {
            folders,
            l2_by_l1,
            l3_by_l1_l2,
        }
    }

    #[test]
    fn build_prompt_includes_folders_tags_and_truncates_utf8_cjk_safely() {
        let long_cjk_body = format!(
            "{}{}{}",
            "視".repeat(2500),
            "網".repeat(1500),
            "膜".repeat(800)
        );
        let snippet = DocSnippet {
            format: Format::Latex,
            title: "眼底視網膜血管分割研究".to_string(),
            body: long_cjk_body,
            hint: Some("paper".to_string()),
            existing_tags: vec!["醫學影像".to_string()],
            current_name: "retinal_draft".to_string(),
        };
        let tree = sample_tree();
        let taxonomy = Taxonomy::default();
        let known_tags = vec![
            "UNet".to_string(),
            "視網膜分割".to_string(),
            "深度學習".to_string(),
        ];

        let prompt = build_prompt(&snippet, &tree, &taxonomy, &known_tags);

        assert!(prompt.system.contains("LoreForge"));
        assert!(prompt.system.contains("JSON"));
        assert!(prompt.user.contains("latex"));
        assert!(prompt.user.contains("paper"));
        assert!(prompt
            .user
            .contains("- 論文 / 醫學影像 / 視網膜分割 (標籤: 分割, 眼底, UNet)"));
        assert!(prompt.user.contains("UNet, 視網膜分割, 深度學習"));
        assert!(prompt.user.contains("論文、閱讀筆記、簡報"));
        assert!(prompt.user.contains("（中略）"));
        // Verify head and tail are preserved without panicking on UTF-8 boundaries
        assert!(prompt.user.contains(&"視".repeat(100)));
        assert!(prompt.user.contains(&"膜".repeat(100)));

        // Verify folder cap (60) and tag cap (40)
        let mut big_tree = FolderTree::default();
        for i in 0..75 {
            big_tree.folders.push(FolderNode {
                l1: "論文".to_string(),
                l2: "領域".to_string(),
                l3: format!("主題_{i:02}"),
                count: 1,
                top_tags: vec![],
            });
        }
        let many_tags: Vec<String> = (0..55).map(|i| format!("標籤_{i:02}")).collect();
        let capped_prompt = build_prompt(&snippet, &big_tree, &taxonomy, &many_tags);
        assert!(capped_prompt.user.contains("主題_59"));
        assert!(!capped_prompt.user.contains("主題_60"));
        assert!(capped_prompt.user.contains("標籤_39"));
        assert!(!capped_prompt.user.contains("標籤_40"));
    }

    #[test]
    fn parse_llm_plan_handles_raw_fenced_prose_and_invalid_json() {
        // 1. Raw JSON
        let raw = r##"{"tags":["#眼底","UNet","眼底"],"l1":"論文","l2":"醫學影像","l3":"視網膜分割","filename":"眼底血管分割","confidence":1.4,"reason":"  論文主題明確  "}"##;
        let plan = parse_llm_plan(raw).expect("should parse raw JSON");
        assert_eq!(plan.l1, "論文");
        assert_eq!(plan.l2, "醫學影像");
        assert_eq!(plan.l3, "視網膜分割");
        assert_eq!(plan.filename, "眼底血管分割");
        assert_eq!(plan.confidence, 1.0);
        assert_eq!(plan.reason, "論文主題明確");
        assert!(!plan.used_fallback);

        // 2. Markdown ```json fenced block
        let fenced = "```json\n{\n  \"tags\": [\"擴散模型\"],\n  \"l1\": \"閱讀筆記\",\n  \"l2\": \"深度學習\",\n  \"l3\": \"擴散模型\",\n  \"filename\": \"DDPM 筆記\",\n  \"confidence\": -0.5,\n  \"reason\": \"閱讀論文筆記\"\n}\n```";
        let plan2 = parse_llm_plan(fenced).expect("should parse fenced JSON");
        assert_eq!(plan2.l1, "閱讀筆記");
        assert_eq!(plan2.filename, "DDPM 筆記");
        assert_eq!(plan2.confidence, 0.0);
        assert!(!plan2.used_fallback);

        // 3. Prose-wrapped JSON (including stray braces before the real JSON)
        let prose = "好的 {備註}，這是分類結果：\n{\"tags\":[\"簡報\"],\"l1\":\"簡報\",\"l2\":\"技術分享\",\"l3\":\"Rust\",\"filename\":\"Rust 分享\",\"confidence\":0.85,\"reason\":\"簡報內容\"}\n希望有幫助！";
        let plan3 = parse_llm_plan(prose).expect("should parse prose-wrapped JSON");
        assert_eq!(plan3.l1, "簡報");
        assert_eq!(plan3.filename, "Rust 分享");

        // 4. Invalid JSON / missing required fields
        assert!(parse_llm_plan("").is_err());
        assert!(parse_llm_plan("not json at all").is_err());
        assert!(parse_llm_plan(r#"{"tags":["a"],"l2":"b"}"#).is_err());
    }

    #[test]
    fn converge_plan_snaps_aliases_existing_folders_and_cleans_fields() {
        let tree = sample_tree();
        let taxonomy = Taxonomy::default();

        // Alias L1 ("paper" -> "論文"), containment L2 ("醫學影像處理" -> "醫學影像"),
        // containment L3 ("視網膜分割模型" -> "視網膜分割"), date prefix & illegal chars, duplicate tags
        let plan = OrganizePlan {
            tags: vec![
                "#UNet".to_string(),
                "unet".to_string(),
                "  眼底  ".to_string(),
                "".to_string(),
                "#".to_string(),
                "分割".to_string(),
            ],
            l1: "  Paper ".to_string(),
            l2: "醫學影像處理".to_string(),
            l3: "視網膜分割模型".to_string(),
            filename: "2026-04-01_眼底/血管:分割*實驗?.tex".to_string(),
            confidence: 0.92,
            reason: "  測試收斂  ".to_string(),
            used_fallback: false,
        };

        let converged = converge_plan(plan, Format::Latex, &tree, &taxonomy);
        assert_eq!(converged.l1, "論文");
        assert_eq!(converged.l2, "醫學影像");
        assert_eq!(converged.l3, "視網膜分割");
        assert_eq!(converged.filename, "眼底 血管 分割 實驗 .tex");
        assert_eq!(converged.tags, vec!["UNet", "眼底", "分割"]);
        assert_eq!(converged.reason, "測試收斂");

        // Alias L1 ("讀書筆記" -> "閱讀筆記") and normalized L2/L3 match ("深度_學習" -> "深度學習")
        let plan2 = OrganizePlan {
            tags: (0..12).map(|i| format!("tag{i}")).collect(),
            l1: "讀書筆記".to_string(),
            l2: "深度_學習".to_string(),
            l3: "擴散-模型".to_string(),
            filename: "2025-12-31_DDPM 導讀".to_string(),
            confidence: 0.8,
            reason: String::new(),
            used_fallback: false,
        };
        let converged2 = converge_plan(plan2, Format::Txt, &tree, &taxonomy);
        assert_eq!(converged2.l1, "閱讀筆記");
        assert_eq!(converged2.l2, "深度學習");
        assert_eq!(converged2.l3, "擴散模型");
        assert_eq!(converged2.filename, "DDPM 導讀");
        assert_eq!(converged2.tags.len(), 8);

        // Unknown L1 falls back by format
        let plan3 = OrganizePlan {
            tags: vec![],
            l1: "未知分類".to_string(),
            l2: "...".to_string(),
            l3: "".to_string(),
            filename: "   ".to_string(),
            confidence: f32::NAN,
            reason: String::new(),
            used_fallback: false,
        };
        let converged3 = converge_plan(plan3, Format::Slide, &tree, &taxonomy);
        assert_eq!(converged3.l1, "簡報");
        assert_eq!(converged3.l2, "一般");
        assert_eq!(converged3.l3, "綜合");
        assert_eq!(converged3.filename, "文件");
        assert_eq!(converged3.confidence, 0.8);
    }

    #[test]
    fn fallback_plan_classifies_all_categories_and_reuses_existing_folders() {
        let tree = sample_tree();
        let taxonomy = Taxonomy::default();

        // 1. Paper matching existing folder 論文 / 醫學影像 / 視網膜分割
        let paper = DocSnippet {
            format: Format::Latex,
            title: "Retinal Vessel Segmentation with UNet".to_string(),
            body: r"\documentclass{article}\begin{abstract}We study 眼底 視網膜分割 using UNet.\end{abstract}".to_string(),
            hint: None,
            existing_tags: vec!["UNet".to_string()],
            current_name: "draft_01".to_string(),
        };
        let p_plan = fallback_plan(&paper, &tree, &taxonomy);
        assert_eq!(p_plan.l1, "論文");
        assert_eq!(p_plan.l2, "醫學影像");
        assert_eq!(p_plan.l3, "視網膜分割");
        assert!(p_plan.used_fallback);
        assert!((p_plan.confidence - 0.55).abs() < f32::EPSILON);
        assert!(p_plan.tags.len() >= 2 && p_plan.tags.len() <= 5);

        // 2. Reading note matching existing folder 閱讀筆記 / 深度學習 / 擴散模型
        let reading = DocSnippet {
            format: Format::Txt,
            title: "DDPM 讀書筆記".to_string(),
            body: "這是一篇關於擴散模型 Diffusion 的論文摘要與心得。".to_string(),
            hint: None,
            existing_tags: vec![],
            current_name: String::new(),
        };
        let r_plan = fallback_plan(&reading, &tree, &taxonomy);
        assert_eq!(r_plan.l1, "閱讀筆記");
        assert_eq!(r_plan.l2, "深度學習");
        assert_eq!(r_plan.l3, "擴散模型");

        // 3. Proposal
        let proposal = DocSnippet {
            format: Format::Word,
            title: "115年度國科會研究計畫書".to_string(),
            body: "本申請書提出基於深度學習之影像分析計畫。".to_string(),
            hint: None,
            existing_tags: vec![],
            current_name: String::new(),
        };
        let prop_plan = fallback_plan(&proposal, &tree, &taxonomy);
        assert_eq!(prop_plan.l1, "計畫書");
        assert_eq!(prop_plan.l2, "一般");
        assert_eq!(prop_plan.filename, "115年度國科會研究計畫書");

        // 4. Slide
        let slide = DocSnippet {
            format: Format::Slide,
            title: "Q3 產品路線圖".to_string(),
            body: "Slide 1: Overview".to_string(),
            hint: None,
            existing_tags: vec![],
            current_name: String::new(),
        };
        let s_plan = fallback_plan(&slide, &tree, &taxonomy);
        assert_eq!(s_plan.l1, "簡報");

        // 5. Work report matching existing folder 工作文件 / 行政事務 / 週報
        let work = DocSnippet {
            format: Format::Word,
            title: "2026-04-01_本週進度報告".to_string(),
            body: "本週週報與會議記錄整理。".to_string(),
            hint: None,
            existing_tags: vec![],
            current_name: String::new(),
        };
        let w_plan = fallback_plan(&work, &tree, &taxonomy);
        assert_eq!(w_plan.l1, "工作文件");
        assert_eq!(w_plan.l2, "行政事務");
        assert_eq!(w_plan.l3, "週報");
        assert_eq!(w_plan.filename, "本週進度報告");

        // 6. General note
        let note = DocSnippet {
            format: Format::Txt,
            title: "週末採買清單".to_string(),
            body: "牛奶、麵包、咖啡豆。".to_string(),
            hint: None,
            existing_tags: vec![],
            current_name: String::new(),
        };
        let n_plan = fallback_plan(&note, &tree, &taxonomy);
        assert_eq!(n_plan.l1, "隨筆筆記");
        assert_eq!(n_plan.l2, "一般");
        assert_eq!(n_plan.l3, "週末採買清單");

        // 7. Book
        let book = DocSnippet {
            format: Format::Latex,
            title: "Rust 系統程式設計實戰".to_string(),
            body: "寫書章節大綱：第一章 記憶體安全。".to_string(),
            hint: Some("book".to_string()),
            existing_tags: vec![],
            current_name: String::new(),
        };
        let b_plan = fallback_plan(&book, &tree, &taxonomy);
        assert_eq!(b_plan.l1, "寫書");
        assert_eq!(b_plan.filename, "Rust 系統程式設計實戰");
    }

    #[test]
    fn sanitize_segment_handles_cjk_forbidden_chars_dots_and_truncation() {
        assert_eq!(
            sanitize_segment("視網膜/血管:分割*實驗?\"<>|\\測試", 32, "文件"),
            "視網膜 血管 分割 實驗 測試"
        );
        assert_eq!(sanitize_segment("...", 32, "一般"), "一般");
        assert_eq!(sanitize_segment("..hidden..", 32, "一般"), "hidden");
        assert_eq!(sanitize_segment("   \n\t\0  ", 32, "綜合"), "綜合");
        assert_eq!(sanitize_segment("一二三四五六七八", 5, "文件"), "一二三四五");
        assert_eq!(sanitize_segment("abc def", 4, "文件"), "abc");
    }

    #[test]
    fn resolve_free_target_handles_prefixes_collisions_latex_and_same_path() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let dir = tmp.path();

        // Single-file format with date prefix & default ext
        let target1 = resolve_free_target(
            dir,
            "研究筆記",
            Format::Word,
            None,
            Some("2026-04-01"),
            None,
        );
        assert_eq!(target1, dir.join("2026-04-01_研究筆記.docx"));

        // Stem already has same date prefix -> don't double-prefix
        let target_dup_prefix = resolve_free_target(
            dir,
            "2026-04-01_研究筆記",
            Format::Word,
            None,
            Some("2026-04-01"),
            None,
        );
        assert_eq!(target_dup_prefix, dir.join("2026-04-01_研究筆記.docx"));

        // Create target1 -> next call collides and gets -2
        std::fs::write(&target1, b"first").unwrap();
        let target2 = resolve_free_target(
            dir,
            "研究筆記",
            Format::Word,
            None,
            Some("2026-04-01"),
            None,
        );
        assert_eq!(target2, dir.join("2026-04-01_研究筆記-2.docx"));

        // Same current_path -> no collision, returns target1 itself
        let same = resolve_free_target(
            dir,
            "研究筆記",
            Format::Word,
            None,
            Some("2026-04-01"),
            Some(&target1),
        );
        assert_eq!(same, target1);

        // Create target2 -> next call gets -3
        std::fs::write(&target2, b"second").unwrap();
        let target3 = resolve_free_target(
            dir,
            "研究筆記",
            Format::Word,
            None,
            Some("2026-04-01"),
            None,
        );
        assert_eq!(target3, dir.join("2026-04-01_研究筆記-3.docx"));

        // Extension override on Txt
        let md_target = resolve_free_target(dir, "讀書心得", Format::Txt, Some(".md"), None, None);
        assert_eq!(md_target, dir.join("讀書心得.md"));

        // LaTeX package format -> directory with no extension, collision adds -2
        let tex1 = resolve_free_target(
            dir,
            "視網膜論文",
            Format::Latex,
            Some("tex"), // ignored for package format
            Some("2026-04-01"),
            None,
        );
        assert_eq!(tex1, dir.join("2026-04-01_視網膜論文"));
        std::fs::create_dir(&tex1).unwrap();

        let tex2 = resolve_free_target(
            dir,
            "視網膜論文",
            Format::Latex,
            None,
            Some("2026-04-01"),
            None,
        );
        assert_eq!(tex2, dir.join("2026-04-01_視網膜論文-2"));
    }
}
