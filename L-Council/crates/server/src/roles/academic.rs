//! Domain-aware academic search over official, non-scraping APIs:
//! - **PubMed E-utilities** (`esearch.fcgi` + `efetch.fcgi` XML) for medicine, clinical, rehabilitation,
//!   biomechanics, and biostatistics papers (returns real PMIDs, titles, journals, years, and full abstracts).
//! - **OpenAlex** (`lore_research::Source::OpenAlex`) across all CS/AI, medicine, statistics, and
//!   engineering venues (returns citations, DOIs, OA PDFs, and abstracts).
//! - **arXiv** (`lore_research::Source::Arxiv`) for CS/AI/CV/ML and statistical methodology preprints.
//!
//! Papers are ranked by domain-appropriate top venues (e.g. NeurIPS/CVPR/ICCV/ICLR/ICML/MICCAI/TMI for
//! AI/CS; NEJM/Lancet/JAMA/BMJ/JBJS/Spine/Radiology for medicine; JASA/Biometrics/Statistics in Medicine
//! for statistics) plus citation count and abstract availability.

use lc_core::{SearchProfile, Source as PageSource};
use lore_research::{Client, Config, Http, Record, Request, Source as ResearchSource, dedupe};
use std::sync::Arc;
use std::time::Duration;

/// Maximum number of papers returned to the search synthesizer per query.
const MAX_PAPERS: usize = 8;
/// Per-API fetch budget so academic search never stalls a meeting turn.
const FETCH_TIMEOUT: Duration = Duration::from_secs(12);

/// Academic domain focus inferred from the question and meeting topic.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Domains {
    pub medical: bool,
    pub cs_ai: bool,
    pub stats: bool,
    pub biomech: bool,
}

impl Domains {
    pub fn detect(text: &str) -> Self {
        let low = text.to_ascii_lowercase();
        let has = |keys: &[&str]| keys.iter().any(|k| low.contains(k));
        let medical = has(&[
            "pubmed", "clinical", "patient", "fracture", "scoliosis", "spine", "orthop", "radiograph",
            "x-ray", "xray", "mri", "ct ", "rehab", "surgery", "postoperative", "implant", "cut-out",
            "cutout", "cobb", "tad", "醫學", "臨床", "骨科", "骨折", "手術", "術後", "病患", "病人",
            "復健", "脊椎", "側彎", "影像", "x光", "穿出", "康復", "診斷", "醫療",
        ]);
        let cs_ai = has(&[
            "deep learning", "neural", "cnn", "transformer", "vision", "keypoint", "pose estimation",
            "segmentation", "registration", "detection", "diffusion", "llm", "agent", "benchmark",
            "cvpr", "iccv", "neurips", "iclr", "icml", "miccai", "arxiv", "pointnet", "gnn", "graph",
            "algorithm", "model", "ai", "深度學習", "類神經", "關鍵點", "姿態", "對位", "演算法",
            "電腦視覺", "資訊", "模型", "人工智慧",
        ]);
        let stats = has(&[
            "statistic", "survival", "cox", "roc", "auc", "sensitivity", "specificity", "icc", "mdc",
            "sem", "imputation", "censor", "hypothesis", "sample size", "bootstrap", "regression",
            "p-value", "confidence interval", "imbalance", "threshold", "calibration", "brier",
            "統計", "生統", "存活分析", "區間設限", "補值", "假設檢定", "樣本數", "閾值", "信賴區間",
            "分布不均", "不平衡", "檢定", "迴歸",
        ]);
        let biomech = has(&[
            "biomechanic", "kinematic", "kinetic", "gait", "fem", "finite element", "stress", "strain",
            "force", "torque", "motion", "力學", "生物力學", "運動力學", "步態", "應力", "有限元素",
            "幾何", "投影",
        ]);
        // Default to medical + CS/AI if nothing specific matched (author's core research focus).
        if !medical && !cs_ai && !stats && !biomech {
            Self { medical: true, cs_ai: true, stats: false, biomech: false }
        } else {
            Self { medical, cs_ai, stats, biomech }
        }
    }
}

/// One real academic paper retrieved from PubMed / OpenAlex / arXiv.
#[derive(Debug, Clone)]
pub struct PaperHit {
    pub title: String,
    pub authors: String,
    pub year: Option<i32>,
    pub venue: String,
    pub url: String,
    pub pdf_url: Option<String>,
    pub citations: Option<u64>,
    pub abstract_text: String,
    pub source_label: &'static str,
}

/// Build a concise English academic search query from a (possibly Chinese + English) question
/// and optional seat-level English anchors from [`SearchProfile`].
pub fn build_query_with(question: &str, about: &str, profile: Option<&SearchProfile>) -> String {
    let mut terms: Vec<String> = Vec::new();
    fn push_unique(terms: &mut Vec<String>, s: &str) {
        let s = s.trim();
        if s.len() >= 2 && !terms.iter().any(|t| t.eq_ignore_ascii_case(s)) {
            terms.push(s.to_string());
        }
    }

    // 1) Extract ASCII English words/phrases already in the question (drop trivial stopwords).
    const STOP: &[&str] = &[
        "the", "and", "for", "with", "from", "that", "this", "are", "was", "were", "have", "has",
        "can", "how", "what", "which", "who", "why", "when", "where", "into", "about", "using",
        "used", "use", "based", "between", "over", "under", "more", "than", "not", "only", "also",
    ];
    for tok in question.split(|c: char| !c.is_ascii_alphanumeric() && c != '-' && c != '/') {
        let clean = tok.trim_matches(|c: char| c == '-' || c == '/');
        if clean.len() >= 2 && clean.chars().any(|c| c.is_ascii_alphabetic()) && !STOP.contains(&clean.to_ascii_lowercase().as_str()) {
            push_unique(&mut terms, clean);
        }
    }

    // 2) If the seat carries dynamic English domain anchors (from `lc-suggest`), blend them in
    //    when the question has few English terms — works for ANY university department without
    //    hardcoding a dictionary.
    if let Some(p) = profile
        && terms.len() < 4
    {
        for a in &p.anchors {
            push_unique(&mut terms, a);
            if terms.len() >= 6 {
                break;
            }
        }
    }

    // 3) Lightweight fallback map for older meetings without a dynamic SearchProfile.
    const ZH_MAP: &[(&str, &str)] = &[
        ("轉子間骨折", "intertrochanteric fracture"),
        ("股骨", "femur"),
        ("髖關節", "hip"),
        ("螺絲穿出", "lag screw cut-out"),
        ("穿出", "cut-out"),
        ("頭髓內釘", "cephalomedullary nail"),
        ("脊椎側彎", "scoliosis"),
        ("脊柱側彎", "scoliosis"),
        ("側彎", "scoliosis"),
        ("頸椎", "cervical spine"),
        ("胸椎", "thoracic spine"),
        ("腰椎", "lumbar spine"),
        ("骨盆", "pelvic"),
        ("術後", "postoperative"),
        ("術前", "preoperative"),
        ("手術", "surgery"),
        ("骨科", "orthopedic"),
        ("復健", "rehabilitation"),
        ("臨床", "clinical"),
        ("x光", "radiograph"),
        ("X光", "radiograph"),
        ("關鍵點", "keypoint detection"),
        ("姿態", "pose estimation"),
        ("對位", "alignment registration"),
        ("影像對位", "image registration"),
        ("跨時段", "longitudinal"),
        ("縱貫", "longitudinal"),
        ("深度學習", "deep learning"),
        ("分割", "segmentation"),
        ("測度", "measurement"),
        ("量測誤差", "measurement error"),
        ("重複量測", "repeatability"),
        ("存活分析", "survival analysis"),
        ("區間設限", "interval censoring"),
        ("補值", "missing data imputation"),
        ("假設檢定", "hypothesis testing"),
        ("樣本數", "sample size"),
        ("閾值", "threshold"),
        ("預警", "early warning"),
        ("生物力學", "biomechanics"),
        ("運動力學", "kinematics biomechanics"),
        ("有限元素", "finite element"),
        ("投影", "projection"),
    ];
    for (zh, en) in ZH_MAP {
        if question.contains(zh) {
            push_unique(&mut terms, en);
        }
    }
    if terms.len() < 3 {
        for (zh, en) in ZH_MAP {
            if about.contains(zh) {
                push_unique(&mut terms, en);
                if terms.len() >= 5 {
                    break;
                }
            }
        }
    }
    terms.truncate(8);
    if terms.is_empty() {
        question.chars().take(120).collect()
    } else {
        terms.join(" ")
    }
}

pub fn build_query(question: &str, about: &str) -> String {
    build_query_with(question, about, None)
}

/// Venue prestige score for ranking papers within the active domain(s).
fn venue_bonus(venue: &str, d: Domains) -> u64 {
    let v = venue.to_ascii_lowercase();
    if v.is_empty() {
        return 0;
    }
    let cs_top = [
        "neurips", "neural information processing", "cvpr", "computer vision and pattern recognition",
        "iccv", "eccv", "iclr", "learning representations", "icml", "machine learning", "aaai",
        "miccai", "medical image computing", "medical image analysis", "transactions on medical imaging",
        "pattern analysis and machine intelligence", "nature machine intelligence", "nature medicine",
        "lancet digital health", "npj digital medicine",
    ];
    let med_top = [
        "new england journal", "lancet", "jama", "bmj", "bone and joint surgery", "jbjs",
        "spine", "spine deformity", "european spine", "skeletal radiology", "radiology",
        "clinical orthopaedics", "orthopaedic trauma", "bone & joint", "physical medicine and rehabilitation",
        "journal of orthopaedic research", "injury", "acta orthopaedica",
    ];
    let stat_top = [
        "statistics in medicine", "biometrics", "biostatistics", "biometrika",
        "american statistical association", "jasa", "annals of statistics",
        "clinical epidemiology", "statistical methods in medical research", "royal statistical society",
        "journal of statistical software",
    ];
    let bio_top = [
        "journal of biomechanics", "clinical biomechanics", "gait & posture", "gait and posture",
        "annals of biomedical engineering", "biomedical engineering", "human movement science",
    ];
    let mut bonus = 0;
    if d.cs_ai && cs_top.iter().any(|k| v.contains(k)) {
        bonus += 500;
    }
    if d.medical && med_top.iter().any(|k| v.contains(k)) {
        bonus += 500;
    }
    if d.stats && stat_top.iter().any(|k| v.contains(k)) {
        bonus += 500;
    }
    if d.biomech && bio_top.iter().any(|k| v.contains(k)) {
        bonus += 450;
    }
    bonus
}

fn url_encode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Extract text between `<tag...>` and `</tag>` in PubMed XML.
fn xml_tag(s: &str, tag: &str) -> Option<String> {
    let open = format!("<{tag}");
    let start = s.find(&open)?;
    let after = s[start + open.len()..].find('>')?;
    let body_start = start + open.len() + after + 1;
    let close = format!("</{tag}>");
    let end = s[body_start..].find(&close)?;
    Some(strip_xml(&s[body_start..body_start + end]))
}

fn xml_all(s: &str, tag: &str) -> Vec<String> {
    let mut out = Vec::new();
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    let mut rest = s;
    while let Some(start) = rest.find(&open) {
        let tail = &rest[start + open.len()..];
        let Some(gt) = tail.find('>') else { break };
        let body = &tail[gt + 1..];
        let Some(end) = body.find(&close) else { break };
        let text = strip_xml(&body[..end]);
        if !text.is_empty() {
            out.push(text);
        }
        rest = &body[end + close.len()..];
    }
    out
}

fn strip_xml(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut in_tag = false;
    for c in s.chars() {
        match c {
            '<' => in_tag = true,
            '>' => in_tag = false,
            _ if !in_tag => out.push(c),
            _ => {}
        }
    }
    out.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Parse PubMed `efetch.fcgi?retmode=xml` response into [`PaperHit`] entries.
pub fn parse_pubmed_xml(xml: &str) -> Vec<PaperHit> {
    let mut out = Vec::new();
    let mut rest = xml;
    while let Some(start) = rest.find("<PubmedArticle>") {
        let body = &rest[start + "<PubmedArticle>".len()..];
        let Some(end) = body.find("</PubmedArticle>") else { break };
        let art = &body[..end];
        rest = &body[end + "</PubmedArticle>".len()..];

        let Some(pmid) = xml_tag(art, "PMID").filter(|x| !x.is_empty()) else { continue };
        let Some(title) = xml_tag(art, "ArticleTitle").filter(|x| !x.is_empty()) else { continue };
        let venue = xml_tag(art, "Title").or_else(|| xml_tag(art, "ISOAbbreviation")).unwrap_or_default();
        let year = xml_tag(art, "PubDate").and_then(|pd| pd.split_whitespace().find_map(|w| w.parse::<i32>().ok())).or_else(|| xml_tag(art, "Year").and_then(|y| y.parse::<i32>().ok()));
        let abstracts = xml_all(art, "AbstractText");
        let abstract_text = abstracts.join(" ");
        let authors: Vec<String> = xml_all(art, "LastName").into_iter().take(3).collect();
        let authors = if authors.is_empty() { String::new() } else { authors.join(", ") };
        out.push(PaperHit {
            title,
            authors,
            year,
            venue,
            url: format!("https://pubmed.ncbi.nlm.nih.gov/{pmid}/"),
            pdf_url: None,
            citations: None,
            abstract_text,
            source_label: "PubMed",
        });
    }
    out
}

/// Query PubMed E-utilities (`esearch` → `efetch` XML) for real medical/clinical/biostat papers.
async fn search_pubmed(http: &Arc<dyn Http>, query: &str, limit: usize) -> Vec<PaperHit> {
    let esearch = format!(
        "https://eutils.ncbi.nlm.nih.gov/entrez/eutils/esearch.fcgi?db=pubmed&retmode=json&sort=relevance&retmax={limit}&term={}",
        url_encode(query)
    );
    let Ok(res) = http.send(Request::get(esearch)).await else { return Vec::new() };
    if res.status >= 400 {
        return Vec::new();
    }
    let Ok(v) = serde_json::from_slice::<serde_json::Value>(&res.body) else { return Vec::new() };
    let ids: Vec<&str> = v["esearchresult"]["idlist"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|x| x.as_str())
        .collect();
    if ids.is_empty() {
        return Vec::new();
    }
    let efetch = format!(
        "https://eutils.ncbi.nlm.nih.gov/entrez/eutils/efetch.fcgi?db=pubmed&retmode=xml&id={}",
        ids.join(",")
    );
    let Ok(res2) = http.send(Request::get(efetch)).await else { return Vec::new() };
    if res2.status >= 400 {
        return Vec::new();
    }
    parse_pubmed_xml(&res2.text())
}

fn from_record(r: Record) -> Option<PaperHit> {
    let url = r
        .url
        .or_else(|| r.doi.as_ref().map(|d| format!("https://doi.org/{d}")))
        .or_else(|| r.arxiv.as_ref().map(|a| format!("https://arxiv.org/abs/{a}")))?;
    let authors = r.authors.into_iter().take(3).collect::<Vec<_>>().join(", ");
    let source_label = match r.source {
        ResearchSource::Arxiv => "arXiv",
        ResearchSource::SemanticScholar => "Semantic Scholar",
        ResearchSource::OpenAlex => "OpenAlex",
    };
    Some(PaperHit {
        title: r.title,
        authors,
        year: r.year,
        venue: r.venue.unwrap_or_default(),
        url,
        pdf_url: r.pdf_url,
        citations: r.citations,
        abstract_text: r.abstract_text.unwrap_or_default(),
        source_label,
    })
}

/// Run profile-driven academic search across the 4 universal engines (`pubmed`, `openalex`,
/// `arxiv`, `web`). Uses the seat's dynamic [`SearchProfile`] when present, falling back to
/// domain detection for older meetings.
pub async fn search_with_profile(http: Arc<dyn Http>, question: &str, about: &str, profile: Option<&SearchProfile>) -> (Vec<PaperHit>, Vec<PageSource>) {
    let profile = profile.filter(|p| !p.is_empty());
    let domains = Domains::detect(&format!("{question}\n{about}"));
    let query = build_query_with(question, about, profile);
    if query.trim().is_empty() {
        return (Vec::new(), Vec::new());
    }

    let (use_pubmed, use_openalex, use_arxiv) = if let Some(p) = profile
        && !p.apis.is_empty()
    {
        (
            p.apis.iter().any(|a| a == "pubmed"),
            p.apis.iter().any(|a| a == "openalex"),
            p.apis.iter().any(|a| a == "arxiv"),
        )
    } else {
        (domains.medical || domains.biomech || domains.stats, true, domains.cs_ai || domains.stats)
    };
    // Pure-web profiles (e.g. graphic design / practical guidelines) skip academic APIs cleanly.
    if !use_pubmed && !use_openalex && !use_arxiv {
        return (Vec::new(), Vec::new());
    }

    let mut oa_sources = Vec::new();
    if use_openalex {
        oa_sources.push(ResearchSource::OpenAlex);
    }
    if use_arxiv {
        oa_sources.push(ResearchSource::Arxiv);
    }

    let oa_fut = async {
        if oa_sources.is_empty() {
            return None;
        }
        let mut cfg = Config::default();
        cfg.sources = oa_sources;
        let client = Client::with_http(cfg, http.clone());
        tokio::time::timeout(FETCH_TIMEOUT, client.search(&query, 8)).await.ok()
    };
    let pm_fut = async {
        if use_pubmed {
            tokio::time::timeout(FETCH_TIMEOUT, search_pubmed(&http, &query, 6)).await.unwrap_or_default()
        } else {
            Vec::new()
        }
    };
    let (oa_res, pm_hits) = tokio::join!(oa_fut, pm_fut);

    let mut hits: Vec<PaperHit> = pm_hits;
    if let Some(found) = oa_res {
        for r in dedupe(found.records) {
            if let Some(h) = from_record(r) {
                let norm = h.title.to_ascii_lowercase();
                if !hits.iter().any(|x| x.title.to_ascii_lowercase() == norm) {
                    hits.push(h);
                }
            }
        }
    }

    let custom_venues: Vec<String> = profile.map(|p| p.venues.iter().map(|v| v.to_ascii_lowercase()).collect()).unwrap_or_default();
    hits.sort_by_key(|h| {
        let vlow = h.venue.to_ascii_lowercase();
        let dyn_bonus: u64 = if !vlow.is_empty() && custom_venues.iter().any(|cv| vlow.contains(cv.as_str()) || cv.contains(vlow.as_str())) {
            700
        } else {
            venue_bonus(&h.venue, domains)
        };
        let has_abs: u64 = if h.abstract_text.len() >= 80 { 200 } else { 0 };
        let cites = h.citations.unwrap_or(0).min(400);
        let recent: u64 = if h.year.unwrap_or(0) >= 2020 { 60 } else { 0 };
        std::cmp::Reverse(dyn_bonus + has_abs + cites + recent)
    });
    hits.truncate(MAX_PAPERS);

    let sources: Vec<PageSource> = hits
        .iter()
        .map(|h| PageSource { url: h.url.clone(), title: format!("[{}] {}", h.source_label, h.title) })
        .collect();
    (hits, sources)
}

/// Format retrieved academic papers (plus any dynamic venue hints for web search) into a block
/// for the search synthesizer.
pub fn format_hits_with_profile(hits: &[PaperHit], profile: Option<&SearchProfile>) -> String {
    let mut s = String::new();
    if let Some(p) = profile
        && !p.venues.is_empty()
    {
        s.push_str(&format!("\n\n〔此席位優先參考的領域期刊／頂會／權威來源〕{}\n", p.venues.join("、")));
    }
    if hits.is_empty() {
        return s;
    }
    s.push_str("\n〔已透過官方學術 API（PubMed / OpenAlex / arXiv）檢索到的真實論文〕\n請優先根據下列論文的標題、出處與摘要回答，明確列出值得作者下載全文的論文標題、年份、期刊／會議、關鍵方法與結論：\n");
    for (i, h) in hits.iter().enumerate() {
        s.push_str(&format!("\n{}. [{}] {}", i + 1, h.source_label, h.title));
        if let Some(y) = h.year {
            s.push_str(&format!(" ({y})"));
        }
        if !h.venue.is_empty() {
            s.push_str(&format!(" — {}", h.venue));
        }
        if let Some(c) = h.citations {
            s.push_str(&format!(" [引用 {c}]"));
        }
        s.push('\n');
        if !h.authors.is_empty() {
            s.push_str(&format!("   作者：{}\n", h.authors));
        }
        s.push_str(&format!("   連結：{}\n", h.url));
        if let Some(pdf) = &h.pdf_url {
            s.push_str(&format!("   OA PDF：{pdf}\n"));
        }
        if !h.abstract_text.is_empty() {
            let abs: String = h.abstract_text.chars().take(700).collect();
            s.push_str(&format!("   摘要：{abs}\n"));
        }
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn domains_detect_medical_cs_stats() {
        let d = Domains::detect("青少年脊椎側彎術後 X光 keypoint detection 與存活分析");
        assert!(d.medical && d.cs_ai && d.stats);
        let ai = Domains::detect("CVPR pose estimation transformer benchmark");
        assert!(ai.cs_ai && !ai.medical);
        let st = Domains::detect("小樣本存活分析與補值假設檢定");
        assert!(st.stats);
    }

    #[test]
    fn build_query_maps_chinese_and_keeps_english() {
        let q = build_query("轉子間骨折 術後 X光 keypoint detection 與存活分析", "");
        assert!(q.contains("keypoint") && q.contains("intertrochanteric fracture") && q.contains("survival analysis"), "{q}");
    }

    #[test]
    fn parses_pubmed_xml_with_abstract() {
        let xml = r#"<PubmedArticleSet><PubmedArticle><MedlineCitation><PMID>12345678</PMID><Article><Journal><Title>Spine</Title><JournalIssue><PubDate><Year>2025</Year></PubDate></JournalIssue></Journal><ArticleTitle>Longitudinal X-ray Alignment in Scoliosis</ArticleTitle><Abstract><AbstractText>We evaluated 81 patients pre- and post-operatively.</AbstractText></Abstract><AuthorList><Author><LastName>Lin</LastName></Author></AuthorList></Article></MedlineCitation></PubmedArticle></PubmedArticleSet>"#;
        let hits = parse_pubmed_xml(xml);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].title, "Longitudinal X-ray Alignment in Scoliosis");
        assert_eq!(hits[0].year, Some(2025));
        assert_eq!(hits[0].venue, "Spine");
        assert_eq!(hits[0].url, "https://pubmed.ncbi.nlm.nih.gov/12345678/");
        assert!(hits[0].abstract_text.contains("81 patients"));
    }
}
