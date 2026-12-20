//! Europe PMC REST API (`ebi.ac.uk/europepmc/webservices/rest`) for Medical Imaging,
//! Biomedical, Cognitive Science & Psychology papers (supports `citedByCount` sorting & JATS XML OA).

use serde_json::Value;

use crate::{Record, Source, norm_doi, str_of};

pub const BASE: &str = "https://www.ebi.ac.uk/europepmc/webservices/rest";

pub fn search_url(query: &str, limit: usize, sort_cited: bool) -> String {
    let q = if sort_cited { format!("({query}) SORT_CITED:y") } else { query.to_string() };
    crate::url_with(
        &format!("{BASE}/search"),
        &[
            ("query", q),
            ("format", "json".into()),
            ("resultType", "core".into()),
            ("pageSize", limit.clamp(1, 50).to_string()),
        ],
    )
}

pub fn fulltext_xml_url(pmcid: &str) -> String {
    format!("{BASE}/{}/fullTextXML", pmcid.trim())
}

pub fn parse(v: &Value) -> Vec<Record> {
    let Some(list) = v.pointer("/resultList/result").and_then(Value::as_array) else { return vec![] };
    list.iter()
        .filter_map(|item| {
            let title = str_of(item.get("title"))?;
            let pmcid = str_of(item.get("pmcid"));
            let is_oa = item.get("isOpenAccess").and_then(Value::as_str) == Some("Y") || pmcid.is_some();
            let pdf_url = pmcid.as_ref().map(|id| format!("https://europepmc.org/backend/ptpmcrender.fcgi?accid={id}&blobtype=pdf"));
            let authors = item
                .pointer("/authorList/author")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .filter_map(|a| str_of(a.get("fullName")))
                .collect();
            Some(Record {
                title,
                authors,
                year: item.get("pubYear").and_then(Value::as_str).and_then(|s| s.parse::<i32>().ok()),
                venue: str_of(item.get("journalTitle")),
                doi: str_of(item.get("doi")).map(|d| norm_doi(&d)),
                arxiv: None,
                abstract_text: str_of(item.get("abstractText")),
                is_oa,
                pdf_url,
                url: pmcid.map(|id| format!("https://europepmc.org/article/PMC/{id}")),
                source: Source::OpenAlex, // normalized record carrier
                sources: vec![],
                citations: item.get("citedByCount").and_then(Value::as_u64),
                license: None,
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_europe_pmc_medical_imaging_record() {
        let v = serde_json::json!({
            "resultList": {
                "result": [{
                    "title": "nnU-Net for Biomedical Image Segmentation",
                    "pmcid": "PMC7890123",
                    "isOpenAccess": "Y",
                    "pubYear": "2021",
                    "journalTitle": "Nature Methods",
                    "doi": "10.1038/s41592-020-01008-z",
                    "citedByCount": 5400,
                    "authorList": { "author": [{ "fullName": "Fabian Isensee" }] }
                }]
            }
        });
        let recs = parse(&v);
        assert_eq!(recs.len(), 1);
        assert!(recs[0].is_oa);
        assert_eq!(recs[0].citations, Some(5400));
        assert!(recs[0].pdf_url.as_deref().unwrap().contains("PMC7890123"));
    }
}
