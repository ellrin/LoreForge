//! Unpaywall v2 legal Open-Access PDF waterfall resolver (`api.unpaywall.org/v2/{doi}`).
//! Used as fallback when OpenAlex / Semantic Scholar OA PDF URLs fail or 403.

use serde_json::Value;

use crate::{norm_doi, str_of};

pub const BASE: &str = "https://api.unpaywall.org/v2";

pub fn lookup_url(doi: &str, email: &str) -> String {
    crate::url_with(&format!("{BASE}/{}", norm_doi(doi)), &[("email", email.trim().to_string())])
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OaResolution {
    pub is_oa: bool,
    pub pdf_url: Option<String>,
    pub license: Option<String>,
    pub version: Option<String>,
}

pub fn parse(v: &Value) -> OaResolution {
    let is_oa = v.get("is_oa").and_then(Value::as_bool).unwrap_or(false);
    let best = v.get("best_oa_location");
    let pdf_url = best.and_then(|b| str_of(b.get("url_for_pdf")));
    let license = best.and_then(|b| str_of(b.get("license")));
    let version = best.and_then(|b| str_of(b.get("version")));
    OaResolution { is_oa, pdf_url, license, version }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_best_oa_pdf_location() {
        let v = serde_json::json!({
            "is_oa": true,
            "best_oa_location": {
                "url_for_pdf": "https://example.org/paper.pdf",
                "license": "cc-by",
                "version": "publishedVersion"
            }
        });
        let r = parse(&v);
        assert!(r.is_oa);
        assert_eq!(r.pdf_url.as_deref(), Some("https://example.org/paper.pdf"));
        assert_eq!(r.license.as_deref(), Some("cc-by"));
    }
}
