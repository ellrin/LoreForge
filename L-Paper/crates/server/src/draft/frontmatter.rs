//! Front matter & Springer Nature / JIIM backmatter declarations generator.
//!
//! Generates a publication-grade paper title, running-header short title,
//! MeSH/domain keywords, and Springer Nature Declarations & Acknowledgements
//! (using real authors from `paper.toml` + `profile/authors.csv`, `999` for
//! missing administrative/IRB/grant numbers, and `\blinded{...}{Removed for
//! blind review.}` when the venue has `anonymous = true`).

use pc_core::authors::{self, Affiliation, Author, PaperAuthor};
use pc_core::compose::{self, Prompt};
use pc_core::draft::pending as pd;
use pc_core::draft::prompts as dp;
use pc_core::draft::session::Session;
use pc_core::front::{self, Declarations};
use pc_core::{journal, meta, open, paper, Profile};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::Path;

/// Structured front matter and backmatter declarations produced by the model.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct FrontMatterPlan {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub short_title: String,
    #[serde(default)]
    pub keywords: Vec<String>,
    #[serde(default)]
    pub acknowledgements: String,
    #[serde(default)]
    pub funding: String,
    #[serde(default)]
    pub competing_interests: String,
    #[serde(default)]
    pub ethics_approval: String,
    #[serde(default)]
    pub consent_to_participate: String,
    #[serde(default)]
    pub consent_to_publish: String,
    #[serde(default)]
    pub data_availability: String,
    #[serde(default)]
    pub code_availability: String,
    #[serde(default)]
    pub author_contributions: String,
}

impl FrontMatterPlan {
    pub fn declarations(&self) -> Declarations {
        Declarations {
            acknowledgements: escape_plain_tex(&self.acknowledgements),
            funding: escape_plain_tex(&self.funding),
            competing_interests: escape_plain_tex(&self.competing_interests),
            ethics_approval: escape_plain_tex(&self.ethics_approval),
            consent_to_participate: escape_plain_tex(&self.consent_to_participate),
            consent_to_publish: escape_plain_tex(&self.consent_to_publish),
            data_availability: escape_plain_tex(&self.data_availability),
            code_availability: escape_plain_tex(&self.code_availability),
            author_contributions: escape_plain_tex(&self.author_contributions),
        }
    }
}

/// Strict JSON schema for [`FrontMatterPlan`].
pub(crate) fn schema() -> Value {
    compose::json_object(&[
        ("title", compose::json_string()),
        ("short_title", compose::json_string()),
        ("keywords", compose::json_array(compose::json_string())),
        ("acknowledgements", compose::json_string()),
        ("funding", compose::json_string()),
        ("competing_interests", compose::json_string()),
        ("ethics_approval", compose::json_string()),
        ("consent_to_participate", compose::json_string()),
        ("consent_to_publish", compose::json_string()),
        ("data_availability", compose::json_string()),
        ("code_availability", compose::json_string()),
        ("author_contributions", compose::json_string()),
    ])
}

/// Build the LLM prompt that generates title, running short title, keywords,
/// and Springer Nature / JIIM declarations grounded in the session and real authors.
pub(crate) fn prompt(
    sess: &Session,
    key_value: &str,
    authors_desc: &str,
    journal_name: &str,
    kmin: usize,
    kmax: usize,
) -> Prompt {
    let kmin = kmin.max(1);
    let kmax = kmax.max(kmin);
    let system = format!(
        "You generate publication-grade front matter and Springer Nature / JIIM backmatter declarations for a \
research manuscript targeting {journal_name}.\n\
Return strict JSON with these fields:\n\
1. `title`: a crisp, accurate English scientific title (at most 18 words), grounded strictly in the actual \
methods and findings below. No hype words, no trailing period, never \"Article Title\".\n\
2. `short_title`: a clean running-header short title (at most 50 characters, no square brackets `[` or `]`).\n\
3. `keywords`: between {kmin} and {kmax} MeSH or medical-imaging-informatics keywords (concise noun phrases, \
no duplicates, never template placeholders like \"keyword1\").\n\
4. Springer Nature Declarations & Acknowledgements (1–3 formal English sentences each):\n\
   - `acknowledgements`: brief acknowledgement of clinical/technical support (or \"Not applicable.\" if none).\n\
   - `funding`: funding statement; use `999` directly for any missing grant number (e.g., \"Grant No. 999\").\n\
   - `competing_interests`: formal conflict-of-interest statement (e.g., \"The authors declare no competing interests.\").\n\
   - `ethics_approval`: IRB / ethics approval statement matching the study design; use `999` directly for any \
missing IRB or protocol approval number (e.g., \"IRB No. 999\").\n\
   - `consent_to_participate`: informed consent or waiver statement consistent with the study design.\n\
   - `consent_to_publish`: consent to publish statement (e.g., \"Not applicable.\" for de-identified retrospective imaging).\n\
   - `data_availability`: concise statement on public/institutional dataset availability.\n\
   - `code_availability`: concise statement on code availability upon publication or reasonable request.\n\
   - `author_contributions`: CRediT-style author contribution statement using the real author initials listed \
in `Authors` below (never invent fictional authors; if no authors are provided, write a concise placeholder \
statement referencing `999`).\n\
Rules:\n\
- Use `999` directly for any missing administrative number (IRB number, grant number, registry ID, or pending count).\n\
- NEVER emit \\pending{{...}}, \\pendingdep{{...}}, `?`, `TBD`, or bracketed placeholders like `[Funding.]`.\n\
- Do NOT wrap text in \\blinded{{...}}; blind-review wrapping is applied automatically in code.\n\
Reply with JSON only."
    );

    let mut user = format!("Target journal: {journal_name}\n");
    if !key_value.trim().is_empty() {
        user += &format!("Key value (core thesis): {}\n", key_value.trim());
    }
    user += &format!("\n## Authors\n{}\n", authors_desc.trim());
    if !sess.record_summary.trim().is_empty() {
        user += &format!("\n## Study Summary\n{}\n", sess.record_summary.trim());
    }
    if !sess.claims.is_empty() {
        user += "\n## Core Claims\n";
        for c in sess.claims.iter().take(10) {
            let line = if !c.en.trim().is_empty() { c.en.trim() } else { c.zh.trim() };
            if !line.is_empty() {
                user += &format!("- [{}] {}", c.home, line);
                if !c.evidence.trim().is_empty() {
                    user += &format!(" (evidence: {})", c.evidence.trim());
                }
                user += "\n";
            }
        }
    }
    if !sess.experiments.is_empty() {
        user += "\n## Experiments\n";
        for e in sess.experiments.iter().take(12) {
            user += &format!("- {}: metrics {}; result {}\n", e.title.trim(), e.metrics.trim(), e.result.trim());
        }
    }
    if let Some(abs) = sess.drafts.iter().find(|d| d.section.eq_ignore_ascii_case("Abstract")) {
        let text: String = abs.paras.iter().map(|p| p.text.trim()).filter(|t| !t.is_empty()).collect::<Vec<_>>().join(" ");
        if !text.is_empty() {
            user += &format!("\n## Drafted Abstract\n{text}\n");
        }
    } else if !sess.outline.is_empty() {
        user += "\n## Outline Highlights\n";
        for sec in sess.outline.iter().take(6) {
            for p in sec.paras.iter().take(2) {
                if let Some(first) = p.en.first() {
                    user += &format!("- {}: {}\n", sec.section, first.trim());
                }
            }
        }
    }
    Prompt { system, user }
}

/// Format initials for CRediT statements (e.g., `"Shang-Lin"`, `"Chung"` → `"S.-L.C."`).
fn author_initials(given: &str, family: &str) -> String {
    let mut out = String::new();
    for part in given.split_whitespace() {
        let hyph: Vec<String> = part
            .split('-')
            .filter_map(|seg| seg.chars().find(|c| c.is_alphabetic()))
            .map(|c| format!("{}.", c.to_uppercase()))
            .collect();
        if !hyph.is_empty() {
            out.push_str(&hyph.join("-"));
        }
    }
    if let Some(c) = family.trim().chars().find(|c| c.is_alphabetic()) {
        out.push_str(&format!("{}.", c.to_uppercase()));
    }
    out
}

/// Build a concise human-readable description of the paper's real authors from
/// `paper.toml`, `profile/authors.csv`, `profile/affiliations.csv`, and (as fallback) `main.tex`.
pub(crate) fn describe_authors_from(
    chosen: &[PaperAuthor],
    authors: &[Author],
    affils: &[Affiliation],
    main: &str,
) -> String {
    let effective: Vec<PaperAuthor> = if !chosen.is_empty() {
        chosen.to_vec()
    } else if !authors.is_empty() {
        authors::match_block(main, authors)
    } else {
        Vec::new()
    };

    let mut lines = Vec::new();
    for (idx, pa) in effective.iter().enumerate() {
        let Some(a) = authors.iter().find(|x| x.id == pa.id) else {
            continue;
        };
        let full = a.name();
        let init = author_initials(&a.given, &a.family);
        let mut tags = Vec::new();
        if idx == 0 {
            tags.push("first author".to_string());
        }
        if pa.corresponding {
            tags.push("corresponding author".to_string());
        }
        if pa.equal {
            tags.push("equal contribution".to_string());
        }
        if !a.role.trim().is_empty() {
            tags.push(format!("role: {}", a.role.trim()));
        }
        if !a.note.trim().is_empty() {
            tags.push(a.note.trim().to_string());
        }
        let aff_list: Vec<String> = a
            .affiliations
            .iter()
            .filter_map(|fid| affils.iter().find(|f| &f.id == fid))
            .map(|f| {
                [&f.department, &f.organization, &f.city, &f.country]
                    .iter()
                    .map(|s| s.trim())
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .filter(|s| !s.is_empty())
            .collect();
        let mut line = format!("- {full} ({init})");
        if !tags.is_empty() {
            line += &format!(" [{}]", tags.join("; "));
        }
        if !aff_list.is_empty() {
            line += &format!(" — {}", aff_list.join(" / "));
        }
        lines.push(line);
    }

    if lines.is_empty() {
        for name in authors::names_in_block(main) {
            let parts: Vec<&str> = name.split_whitespace().collect();
            let (given, family) = if parts.len() >= 2 {
                (parts[..parts.len() - 1].join(" "), parts[parts.len() - 1].to_string())
            } else {
                (String::new(), name.clone())
            };
            let init = author_initials(&given, &family);
            lines.push(format!("- {name} ({init})"));
        }
    }

    if lines.is_empty() {
        "(No authors configured yet in paper.toml or main.tex)".to_string()
    } else {
        lines.join("\n")
    }
}

/// Escape bare LaTeX special characters (`&`, `%`, `$`, `#`, `_`) without double-escaping
/// ones that are already escaped with `\`.
fn escape_plain_tex(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut prev_backslash = false;
    for c in s.trim().chars() {
        if matches!(c, '&' | '%' | '$' | '#' | '_') && !prev_backslash {
            out.push('\\');
        }
        out.push(c);
        prev_backslash = c == '\\' && !prev_backslash;
    }
    out
}

/// Parse and sanitize a model JSON reply into a [`FrontMatterPlan`].
pub(crate) fn parse_plan(reply: &str) -> Result<FrontMatterPlan, String> {
    let mut p: FrontMatterPlan = dp::json_in(reply)?;
    let clean = |s: &str| pd::strip_marks_to_999(s).trim().to_string();
    p.title = clean(&p.title).trim_end_matches('.').trim().to_string();
    if p.title.is_empty() || front::is_sample_text(&p.title) {
        return Err("生成的標題是空的或仍是範本文字".into());
    }
    p.short_title = clean(&p.short_title).replace('[', "(").replace(']', ")");
    if p.short_title.is_empty() || front::is_sample_text(&p.short_title) || p.short_title.chars().count() > 55 {
        p.short_title = front::derive_short_title(
            if !p.short_title.is_empty() && !front::is_sample_text(&p.short_title) {
                &p.short_title
            } else {
                &p.title
            },
            50,
        );
    }
    let mut dedup_kw = Vec::new();
    for k in p.keywords.drain(..) {
        let k = clean(&k);
        if k.is_empty() || front::is_sample_text(&k) {
            continue;
        }
        if !dedup_kw.iter().any(|x: &String| x.eq_ignore_ascii_case(&k)) {
            dedup_kw.push(k);
        }
    }
    p.keywords = dedup_kw;
    p.acknowledgements = clean(&p.acknowledgements);
    p.funding = clean(&p.funding);
    p.competing_interests = clean(&p.competing_interests);
    p.ethics_approval = clean(&p.ethics_approval);
    p.consent_to_participate = clean(&p.consent_to_participate);
    p.consent_to_publish = clean(&p.consent_to_publish);
    p.data_availability = clean(&p.data_availability);
    p.code_availability = clean(&p.code_availability);
    p.author_contributions = clean(&p.author_contributions);
    Ok(p)
}

/// Apply a [`FrontMatterPlan`] to `main.tex` text (pure helper for title, short title,
/// keywords, Springer Nature declarations, and unused `sn-bibliography` cleanup).
pub(crate) fn apply_plan_to_main(
    dir: &Path,
    main: &str,
    plan: &FrontMatterPlan,
    kmin: usize,
    anonymous: bool,
    force: bool,
) -> String {
    let mut out = main.to_string();
    let current = front::fields(&out);
    let folder = dir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();

    // 1. Title + running header short title
    let cur_title = current
        .iter()
        .find(|f| f.field == "title")
        .map(|f| pc_core::text::strip_latex(&f.value))
        .unwrap_or_default();
    let title_needs = cur_title.trim().is_empty()
        || cur_title.trim() == folder
        || front::is_sample_text(&cur_title);
    if !plan.title.is_empty() && (force || title_needs) {
        let safe_title = escape_plain_tex(&plan.title);
        let safe_short = escape_plain_tex(&plan.short_title);
        if let Ok(updated) = front::set_title(&out, &safe_title, Some(&safe_short)) {
            out = updated;
        }
    }

    // 2. Keywords
    let cur_kw = current
        .iter()
        .find(|f| f.field == "keywords")
        .map(|f| f.value.clone())
        .unwrap_or_default();
    let cur_kw_count = cur_kw.split([',', ';']).filter(|x| !x.trim().is_empty()).count();
    let kw_needs = cur_kw.trim().is_empty() || front::is_sample_text(&cur_kw) || cur_kw_count < kmin;
    if !plan.keywords.is_empty() && (force || kw_needs) {
        let safe_kws: Vec<String> = plan.keywords.iter().map(|k| escape_plain_tex(k)).collect();
        if let Ok(updated) = front::set_keywords(&out, &safe_kws) {
            out = updated;
        }
    }

    // 3. Springer Nature Declarations & Acknowledgements
    let decl = plan.declarations();
    out = front::apply_declarations(&out, &decl, anonymous, force);

    // 4. Drop missing sn-bibliography stem when another .bib (e.g. pc-refs) is present
    front::clean_unused_bib(dir, &out)
}

/// Generate title, short running title, keywords, and Springer Nature / JIIM declarations
/// via `pc-outline` and atomically apply them to the paper's `main.tex`.
pub(super) async fn generate_and_apply(
    s: &crate::Shared,
    c: &super::Ctx,
    sess: &Session,
    venue: &super::topaper::Venue,
    model: Option<&str>,
    force: bool,
) -> Result<FrontMatterPlan, String> {
    let main_path = open::main_file(&c.dir);
    let main_before = std::fs::read_to_string(&main_path).map_err(|e| e.to_string())?;
    let paper_meta = meta::read_meta(&c.dir);

    // Snapshot profile authors & affiliations without holding the lock across the LLM call.
    let (prof_authors, prof_affils) = {
        let loaded = s.loaded.read().await;
        if let Some(p) = &loaded.profile {
            (p.authors.clone(), p.affiliations.clone())
        } else if let Ok((p, _)) = Profile::load(&c.ws.join("profile")) {
            (p.authors, p.affiliations)
        } else {
            (Vec::new(), Vec::new())
        }
    };
    let authors_desc = describe_authors_from(&paper_meta.authors, &prof_authors, &prof_affils, &main_before);

    let journal_opt = paper_meta
        .journal
        .as_deref()
        .and_then(|tpl| journal::load(&c.ws.join("publishers"), tpl));
    let anonymous = journal_opt.as_ref().is_some_and(|j| j.meta.limits.anonymous);
    let journal_name = journal_opt
        .as_ref()
        .map(|j| j.meta.name.trim().to_string())
        .filter(|n| !n.is_empty())
        .or_else(|| {
            venue
                .profile
                .as_ref()
                .map(|p| p.venue.trim().to_string())
                .filter(|n| !n.is_empty())
        })
        .unwrap_or_else(|| "Journal of Imaging Informatics in Medicine (JIIM)".to_string());

    let kmin = venue.keywords.0.unwrap_or(4).max(1);
    let kmax = venue.keywords.1.unwrap_or(6).max(kmin);

    let p = prompt(sess, &c.key_value, &authors_desc, &journal_name, kmin, kmax);
    let (reply, _used) = super::engine::raw(&super::engines(s), "pc-outline", model, &p, None, schema()).await?;
    let mut plan = parse_plan(&reply)?;
    plan.keywords.truncate(kmax);

    // Re-read main.tex fresh before writing so concurrent edits are preserved.
    let fresh_main = std::fs::read_to_string(&main_path).map_err(|e| e.to_string())?;
    let updated = apply_plan_to_main(&c.dir, &fresh_main, &plan, kmin, anonymous, force);
    if updated != fresh_main {
        paper::write_atomic(&main_path, &updated).map_err(|e| e.to_string())?;
    }
    Ok(plan)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schema_is_strict_and_contains_all_fields() {
        let s = schema();
        assert_eq!(s["type"], "object");
        assert_eq!(s["additionalProperties"], false);
        for key in [
            "title",
            "short_title",
            "keywords",
            "acknowledgements",
            "funding",
            "competing_interests",
            "ethics_approval",
            "consent_to_participate",
            "consent_to_publish",
            "data_availability",
            "code_availability",
            "author_contributions",
        ] {
            assert!(s["properties"].get(key).is_some(), "missing {key}");
        }
    }

    #[test]
    fn describes_real_authors_with_initials_and_roles() {
        let authors = vec![
            Author {
                id: "A001".into(),
                given: "Shang-Lin".into(),
                family: "Chung".into(),
                affiliations: vec!["F001".into()],
                role: "me".into(),
                ..Default::default()
            },
            Author {
                id: "A002".into(),
                given: "Mei".into(),
                family: "Lin".into(),
                affiliations: vec!["F002".into()],
                role: "clinician".into(),
                ..Default::default()
            },
        ];
        let affils = vec![
            Affiliation {
                id: "F001".into(),
                department: "Dept. of CS".into(),
                organization: "National U".into(),
                city: "Taipei".into(),
                country: "Taiwan".into(),
            },
            Affiliation {
                id: "F002".into(),
                department: String::new(),
                organization: "City Hospital".into(),
                city: String::new(),
                country: "Taiwan".into(),
            },
        ];
        let chosen = vec![
            PaperAuthor { id: "A001".into(), corresponding: true, equal: false },
            PaperAuthor { id: "A002".into(), corresponding: false, equal: false },
        ];
        let desc = describe_authors_from(&chosen, &authors, &affils, "");
        assert!(desc.contains("Shang-Lin Chung (S.-L.C.)"), "{desc}");
        assert!(desc.contains("corresponding author"), "{desc}");
        assert!(desc.contains("Mei Lin (M.L.)"), "{desc}");
        assert!(desc.contains("City Hospital, Taiwan"), "{desc}");
    }

    #[test]
    fn parse_and_apply_plan_updates_sn_jnl_main() {
        let dir = std::env::temp_dir().join(format!("pc-frontmatter-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let reply = r#"```json
{
  "title": "Uncertainty-Aware Hip Fracture Detection on Pelvic Radiographs.",
  "short_title": "Uncertainty-Aware Fracture Detection",
  "keywords": ["Pelvic radiography", "Hip fracture", "Deep learning", "Uncertainty estimation", "hip fracture"],
  "acknowledgements": "We thank the radiology department staff.",
  "funding": "Supported by Grant No. \\pending{P1}{grant}.",
  "competing_interests": "The authors declare no competing interests.",
  "ethics_approval": "Approved by the Institutional Review Board (IRB No. 999).",
  "consent_to_participate": "Informed consent was waived for this retrospective study.",
  "consent_to_publish": "Not applicable.",
  "data_availability": "The dataset from Chang Gung Memorial Hospital is available upon request.",
  "code_availability": "Code will be released upon publication.",
  "author_contributions": "S.-L.C. developed the model; M.L. performed clinical evaluation."
}
```"#;
        let plan = parse_plan(reply).unwrap();
        assert_eq!(plan.title, "Uncertainty-Aware Hip Fracture Detection on Pelvic Radiographs");
        assert_eq!(plan.keywords.len(), 4, "deduplicated case-insensitively");
        assert_eq!(plan.funding, "Supported by Grant No. 999.");

        let sn = "\\documentclass[sn-vancouver-num]{sn-jnl}\n\\begin{document}\n\\title[Article Title]{Article Title}\n\\keywords{keyword1, Keyword2}\n\\maketitle\n\\input{sections/01-intro}\n\\backmatter\n\n\\bmhead{Acknowledgements}\n\\blinded{[Acknowledgements.]}{Removed for blind review.}\n\n\\section*{Declarations}\n\n\\bmhead{Funding}\n\\blinded{[Funding.]}{Removed for blind review.}\n\n\\bmhead{Competing Interests}\n[Competing Interests.]\n\n\\bmhead{Ethics Approval}\n\\blinded{[Ethics Approval.]}{Removed for blind review.}\n\n\\bmhead{Consent to Participate}\n[Consent to Participate.]\n\n\\bmhead{Consent to Publish}\n[Consent to Publish.]\n\n\\bmhead{Author Contributions}\n\\blinded{[Author Contributions.]}{Removed for blind review.}\n\n\\bibliography{sn-bibliography,pc-refs}\n\\end{document}\n";

        let out = apply_plan_to_main(&dir, sn, &plan, 4, true, false);
        assert!(out.contains("\\title[Uncertainty-Aware Fracture Detection]{Uncertainty-Aware Hip Fracture Detection on Pelvic Radiographs}"), "{out}");
        assert!(out.contains("\\keywords{Pelvic radiography, Hip fracture, Deep learning, Uncertainty estimation}"), "{out}");
        assert!(out.contains("\\bmhead{Funding}\n\\blinded{Supported by Grant No. 999.}{Removed for blind review.}"), "{out}");
        assert!(out.contains("\\bmhead{Data Availability}\n\\blinded{The dataset from Chang Gung Memorial Hospital"), "{out}");
        assert!(out.contains("\\bmhead{Code Availability}\nCode will be released upon publication."), "{out}");
        assert!(out.contains("\\bibliography{pc-refs}"), "{out}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
