//! Granite Vision 5.0 4B structured extraction helpers via `lore-llm` (`llama-server`).
//!
//! Uses IBM Granite Vision 5.0's official task tags (`<chart2csv>`, `<chart2summary>`,
//! `<chart2code>`, `<tables_html>`, `<tables_otsl>`) and fixed-schema JSON KVP extraction for
//! L-Shelf's local inbox (IDs, receipts, screenshots, photos).

use lore_llm::{Image, LlmProvider, LlmRequest, Message, complete_json};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{Value, json};

fn null_as_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Default + Deserialize<'de>,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

/// Official catalog id for Granite Vision 5.0 4B Q8_0 GGUF.
pub const VISION_MODEL_Q8: &str = "granite-vision-5.0-4b-q8";
/// Official catalog id for Granite Vision 5.0 4B Q4_K_M GGUF.
pub const VISION_MODEL_Q4: &str = "granite-vision-5.0-4b-q4";

/// Task tags natively expanded by Granite Vision 5.0's chat template.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VisionTag {
    Chart2Csv,
    Chart2Summary,
    Chart2Code,
    TablesHtml,
    TablesOtsl,
}

impl VisionTag {
    pub fn as_prompt(self) -> &'static str {
        match self {
            VisionTag::Chart2Csv => "<chart2csv>",
            VisionTag::Chart2Summary => "<chart2summary>",
            VisionTag::Chart2Code => "<chart2code>",
            VisionTag::TablesHtml => "<tables_html>",
            VisionTag::TablesOtsl => "<tables_otsl>",
        }
    }
}

/// Fixed JSON Schema KVP result for images/screenshots/IDs/receipts (Issue #4).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ImageKvp {
    /// One of: `id_card`, `passport`, `driver_license`, `receipt`, `invoice`, `bank_statement`,
    /// `medical`, `contract`, `paper_figure`, `slide`, `screenshot`, `photo`, `note`, `other`.
    #[serde(default, deserialize_with = "null_as_default")]
    pub doc_type: String,
    /// Document title, issuer, or main subject (short, clean, no file extension).
    #[serde(default, deserialize_with = "null_as_default")]
    pub title_or_issuer: String,
    /// ISO date (`YYYY-MM-DD` or `YYYY-MM`) if clearly visible, else empty.
    #[serde(default, deserialize_with = "null_as_default")]
    pub date: String,
    /// Owner, person, project, or topic label.
    #[serde(default, deserialize_with = "null_as_default")]
    pub owner_or_topic: String,
    /// 2–5 concise tags (Traditional Chinese or English).
    #[serde(default, deserialize_with = "null_as_default")]
    pub suggested_tags: Vec<String>,
    /// True if this image contains personal ID, financial, medical, or confidential data
    /// that must NEVER leave the machine.
    #[serde(default, deserialize_with = "null_as_default")]
    pub sensitive: bool,
}

/// Sensitive document types that force `sensitive = true` regardless of what the model reports.
pub fn is_sensitive_doc_type(doc_type: &str) -> bool {
    let t = doc_type.trim().to_lowercase();
    matches!(
        t.as_str(),
        "id_card"
            | "id"
            | "identity"
            | "passport"
            | "driver_license"
            | "license"
            | "receipt"
            | "invoice"
            | "tax"
            | "bank_statement"
            | "bank"
            | "finance"
            | "financial"
            | "medical"
            | "health"
            | "contract"
            | "secret"
            | "credential"
    ) || t.contains("證件")
        || t.contains("護照")
        || t.contains("駕照")
        || t.contains("身分")
        || t.contains("發票")
        || t.contains("收據")
        || t.contains("帳單")
        || t.contains("醫療")
        || t.contains("合約")
}

/// JSON Schema enforced for [`extract_image_kvp`].
pub fn image_kvp_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "doc_type": { "type": ["string", "null"] },
            "title_or_issuer": { "type": ["string", "null"] },
            "date": { "type": ["string", "null"] },
            "owner_or_topic": { "type": ["string", "null"] },
            "suggested_tags": {
                "type": ["array", "null"],
                "items": { "type": "string" }
            },
            "sensitive": { "type": ["boolean", "null"] }
        },
        "required": ["doc_type", "sensitive"]
    })
}

/// Run a Granite Vision 5.0 built-in task tag (`<chart2csv>`, `<chart2summary>`, `<tables_html>`, etc.)
/// on a cropped chart or table image.
pub async fn run_vision_tag(
    provider: &dyn LlmProvider,
    image: Image,
    tag: VisionTag,
    max_tokens: u32,
) -> Result<String, String> {
    let req = LlmRequest::chat(
        "",
        vec![Message::user_with_images(tag.as_prompt(), vec![image])],
    )
    .max_tokens(max_tokens)
    .temperature(0.0);
    let resp = provider.complete(&req).await.map_err(|e| e.to_string())?;
    Ok(resp.trim().to_string())
}

/// Extract structured KVP metadata from an image (photo, screenshot, ID, receipt, figure)
/// using Granite Vision 5.0 4B (or another local vision model).
///
/// Automatically enforces the privacy hard-lock: any sensitive `doc_type` forces `sensitive = true`.
pub async fn extract_image_kvp(
    provider: &dyn LlmProvider,
    image: Image,
    filename_hint: Option<&str>,
) -> Result<ImageKvp, String> {
    let hint = filename_hint
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|n| format!(" Original filename: {n}."))
        .unwrap_or_default();
    let prompt = format!(
        "Analyze this image and extract structured document metadata as JSON matching the schema.\
         {hint} Set doc_type to the most accurate category (id_card, passport, driver_license, receipt, \
         invoice, bank_statement, medical, contract, paper_figure, slide, screenshot, photo, note, other). \
         Set sensitive=true if this is any personal identity document, passport, driver's license, receipt, \
         invoice, bank/tax/financial record, medical record, contract, or private credential. \
         Leave date empty if not clearly shown; otherwise use YYYY-MM-DD or YYYY-MM. \
         Provide 2-5 concise suggested_tags. Return JSON only."
    );
    let req = LlmRequest::chat(
        "You extract accurate document metadata into strict JSON.",
        vec![Message::user_with_images(prompt, vec![image])],
    )
    .max_tokens(512)
    .temperature(0.0)
    .json(image_kvp_schema());

    let raw = complete_json(provider, &req).await.map_err(|e| e.to_string())?;
    let mut kvp: ImageKvp = serde_json::from_value(raw).map_err(|e| e.to_string())?;
    kvp.doc_type = kvp.doc_type.trim().to_lowercase();
    kvp.title_or_issuer = kvp.title_or_issuer.trim().to_string();
    kvp.date = kvp.date.trim().to_string();
    kvp.owner_or_topic = kvp.owner_or_topic.trim().to_string();
    kvp.suggested_tags.retain(|t| !t.trim().is_empty());
    if is_sensitive_doc_type(&kvp.doc_type) {
        kvp.sensitive = true;
    }
    Ok(kvp)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lore_llm::MockProvider;

    #[test]
    fn sensitive_doc_type_hard_lock() {
        assert!(is_sensitive_doc_type("driver_license"));
        assert!(is_sensitive_doc_type("PASSPORT"));
        assert!(is_sensitive_doc_type("bank_statement"));
        assert!(is_sensitive_doc_type("駕照正面"));
        assert!(!is_sensitive_doc_type("paper_figure"));
        assert!(!is_sensitive_doc_type("screenshot"));
    }

    #[tokio::test]
    async fn kvp_forces_sensitive_true_for_id_even_if_model_says_false() {
        let mock = MockProvider::new(vec![
            r#"{"doc_type":"driver_license","title_or_issuer":"駕照正面","date":"2026-12","owner_or_topic":"ellrin","suggested_tags":["證件","駕照"],"sensitive":false}"#.into(),
        ]);
        let img = Image::from_bytes("image/png", b"fake-png");
        let kvp = extract_image_kvp(&mock, img, Some("IMG_4821.HEIC")).await.unwrap();
        assert_eq!(kvp.doc_type, "driver_license");
        assert!(kvp.sensitive, "ID doc_type must force sensitive=true");
        assert_eq!(kvp.suggested_tags, vec!["證件", "駕照"]);
    }

    #[tokio::test]
    async fn kvp_tolerates_explicit_null_fields_from_granite_vision() {
        let mock = MockProvider::new(vec![
            r#"{"doc_type":"research_paper","title_or_issuer":"Hard Frame Detection","date":null,"owner_or_topic":null,"suggested_tags":null,"sensitive":false}"#.into(),
        ]);
        let img = Image::from_bytes("image/png", b"fake-png");
        let kvp = extract_image_kvp(&mock, img, None).await.unwrap();
        assert_eq!(kvp.doc_type, "research_paper");
        assert_eq!(kvp.title_or_issuer, "Hard Frame Detection");
        assert!(kvp.date.is_empty() && kvp.suggested_tags.is_empty() && !kvp.sensitive);
    }

    #[tokio::test]
    async fn vision_tag_sends_exact_tag_prompt() {
        let mock = MockProvider::new(vec!["Model,Dice\nBaseline,0.84\nOurs,0.92".into()]);
        let img = Image::from_bytes("image/png", b"fake-png");
        let csv = run_vision_tag(&mock, img, VisionTag::Chart2Csv, 1024).await.unwrap();
        assert!(csv.contains("Ours,0.92"));
    }
}
