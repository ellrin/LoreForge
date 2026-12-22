//! From the discussion into the paper: the journal's habits (期刊寫法, docs/long-paper.md §D)
//! in each step's prompt, the abstract drafted like a section, and 放進論文 — the drafted
//! sections written into the paper's own section files (and the abstract into the title block),
//! so 審稿, 待補, 修訂 and the exports all read the same text.

use super::*;
use pc_core::venueprofile::{self as vp, Profile, Submission};

/// The paper's journal: its writing profile (when made for this journal) and its requirements.
#[derive(Default)]
pub(crate) struct Venue {
    pub profile: Option<Profile>,
    pub sub: Option<Submission>,
    /// `[word_limits] abstract`, `[limits] keywords_min / keywords` of the template.
    pub abstract_max: Option<usize>,
    pub keywords: (Option<usize>, Option<usize>),
    /// Task-matched exemplar blueprints from `<workspace>/venues/<tpl>/blueprints/`.
    pub blueprints: String,
}

pub(super) fn venue_of(c: &Ctx) -> Venue {
    let m = meta::read_meta(&c.dir);
    let Some(tpl) = m.journal else { return Venue::default() };
    let Some(j) = pc_core::journal::load(&c.ws.join("publishers"), &tpl) else { return Venue::default() };
    let sub = Submission::from_table(j.meta.submission.as_ref());
    let abstract_max = sub.as_ref().and_then(|s| s.abstract_words).map(|w| w as usize).or(j.meta.word_limits.abstract_);
    let kmin = sub.as_ref().and_then(|s| s.keywords_min).map(|w| w as usize).or(j.meta.limits.keywords_min.map(|x| x as usize));
    let kmax = sub.as_ref().and_then(|s| s.keywords_max).map(|w| w as usize).or(j.meta.limits.keywords.map(|x| x as usize));
    let bp_pack = pc_core::venue_blueprints::load(&c.ws, &tpl);
    let query = format!("{} {}", m.key_value, c.dir.file_name().and_then(|n| n.to_str()).unwrap_or(""));
    let blueprints = pc_core::venue_blueprints::prompt_block(&bp_pack, &query);
    Venue { profile: vp::current(&c.ws, &tpl, j.meta.venue.as_ref()), sub, abstract_max, keywords: (kmin, kmax), blueprints }
}

impl Venue {
    /// For the outline prompt (`pc-draft-outline`).
    pub fn outline(&self) -> String {
        let mut s = match (&self.profile, &self.sub) {
            (Some(p), sub) => format!("\n\n{}", vp::outline_block(p, sub.as_ref())),
            (None, Some(s)) => format!("\n\n{}", vp::submission_lines(s)),
            _ => String::new(),
        };
        if !self.blueprints.is_empty() {
            s.push('\n');
            s.push_str(&self.blueprints);
        }
        s
    }
    /// For one section's paragraphs (`pc-compose-paragraph` in step 7).
    pub fn section(&self, title: &str) -> String {
        self.profile.as_ref().and_then(|p| vp::prompt_block(p, title, self.sub.as_ref())).map(|b| format!("\n{b}\n")).unwrap_or_default()
    }
    /// For 預想選項 (`pc-draft-candidates`): a preference, never a change of the question.
    pub fn emphasis(&self) -> String {
        self.profile.as_ref().map(|p| format!("\n\n{}\n", vp::emphasis_block(p))).unwrap_or_default()
    }
    /// For 審稿 (`pc-draft-audit`): the journal's must-haves the model looks for.
    pub fn checklist(&self) -> String {
        let items = vp::audit_checklist(self.profile.as_ref(), self.sub.as_ref());
        let habits: Vec<String> = items.iter().filter(|i| i.source == "venue").map(|i| format!("- venue:{} — {} ({}/{} of the journal's articles; section: {})", i.id, i.label, i.count, i.of, i.section)).collect();
        if habits.is_empty() {
            return String::new();
        }
        format!(
            "\n\nThe journal's habits (most of its articles do these). Only when the draft does NOT do one, add a finding with kind \"venue\", \
the para where it belongs (or \"\"), and why in Traditional Chinese; never one for what the draft already does:\n{}\n",
            habits.join("\n")
        )
    }
}

// ── 摘要 ─────────────────────────────────────────────────

/// The abstract as one outline paragraph: the key value and the strongest claims, in the
/// order background → aim → methods → results → conclusion.
pub(crate) fn abstract_para(sess: &Session, key_value: &str) -> ds::OutlinePara {
    let mut en: Vec<String> = Vec::new();
    if !key_value.trim().is_empty() {
        en.push(format!("!Direction of the paper (do not quote): {key_value}"));
    }
    for c in &sess.claims {
        let line = if c.en.trim().is_empty() { c.zh.clone() } else { c.en.clone() };
        if !line.trim().is_empty() {
            en.push(format!("{} ({})", line.trim(), c.home));
        }
    }
    // For an in-progress manuscript use the plan only where there is no
    // written paragraph. Never feed a previous abstract back into its own input.
    for o in sess.outline.iter().filter(|o| matches!(o.section.as_str(), "Methods" | "Results" | "Conclusion")) {
        let draft = sess.drafts.iter().find(|d| d.section == o.section && !super::stale(d));
        for p in &o.paras {
            let written = draft.and_then(|d| d.paras.iter().find(|q| !p.id.is_empty() && q.para == p.id))
                .map(|q| q.text.trim()).filter(|t| !t.is_empty());
            if let Some(prose) = written {
                en.push(format!("{} (draft): {prose}", o.section));
            } else if let Some(first) = p.en.first() {
                en.push(format!("{} (plan): {first}", o.section));
            }
        }
    }
    let pending: Vec<String> = sess.pending.iter().filter(|p| p.status == PendingStatus::Waiting).map(|p| p.id.clone()).collect();
    ds::OutlinePara {
        id: "abs".into(),
        kind: "Abstract".into(),
        plan: "background → gap and aim → materials and methods → main results with numbers → conclusion".into(),
        zh: "摘要：背景、目的、方法、主要結果（含數字）、結論，一段，不分小標。".into(),
        en,
        sources: sess.claims.iter().map(|c| c.id.clone()).collect(),
        cites: vec![],
        pending,
        floats: vec![],
        keywords: vec![],
    }
}

/// The abstract's own rules, on top of the paragraph rules.
pub(crate) fn abstract_rules(v: &Venue) -> String {
    let (lo, hi) = abstract_words(v);
    format!(
        "\nThis is the ABSTRACT: one unstructured paragraph of {lo}–{hi} words, no headings, no citations, no equations, \
no figure or table references, every abbreviation spelled out at first use. Background in one or two sentences, then the aim, \
the materials and methods, the main results with their numbers, and the conclusion. Use the current manuscript to distinguish hypotheses, exploratory results and completed evaluations. State which evaluations remain pending in words. Omit unmeasured metrics from this summary and never describe a placeholder as a value.\n"
    )
}

/// Words the abstract should have: the journal's limit (or 250), and 60 % of it below.
pub(crate) fn abstract_words(v: &Venue) -> (usize, usize) {
    let hi = v.abstract_max.unwrap_or(250).clamp(100, 400);
    (hi * 3 / 5, hi)
}

// ── 放進論文 ─────────────────────────────────────────────

/// The section file of the paper that holds the draft's `section` (by role: Methods ↔
/// "Materials and Methods", Conclusion ↔ "Conclusions").
pub(crate) fn paper_section(dir: &Path, section: &str) -> Option<paper::Section> {
    let want = vp::canonical_role(section);
    let all = pc_core::open::sections(dir);
    let role = |s: &paper::Section| vp::canonical_role(&pc_core::text::strip_latex(&s.title));
    all.iter().find(|s| role(s) == want).or_else(|| if want == "methods" { all.iter().find(|s| matches!(role(s), "data" | "experiments")) } else { None }).cloned()
}

/// Role detection also matches topic keywords. Only literal aliases of the
/// parent heading are redundant, so keep descriptive titles in that role.
fn repeats_section_heading(section: &str, title: &str) -> bool {
    let text = pc_core::text::strip_latex(title).replace('&', " and ");
    let title = text.split_whitespace().collect::<Vec<_>>().join(" ").to_ascii_lowercase();
    match title.as_str() {
        "introduction" => section == "introduction",
        "method" | "methods" | "methodology" | "materials and methods" | "patients and methods" | "subjects and methods" => section == "methods",
        "result" | "results" => section == "results",
        "discussion" => section == "discussion",
        "conclusion" | "conclusions" => section == "conclusion",
        _ => false,
    }
}

/// A drafted section as the paragraphs of its paper section, the outline's subsections as
/// `\subsection{…}` (or verbatim `Block.raw_headings` when imported from `.tex`) before their first paragraph.
pub(crate) fn section_paragraphs(sess: &Session, d: &ds::DraftSection, paper: bool) -> Vec<String> {
    let mut out = Vec::new();
    let mut current: Option<String> = None;
    let sec_role = vp::canonical_role(&d.section);

    // Gather ALL skeleton blocks across every skeleton section that maps to `d.section`
    // (handles two skeleton sections mapping to the same `old_section` cleanly without losing labels!)
    let sk_blocks: Vec<&pc_core::draft::skeleton::Block> = sess
        .skeleton
        .as_ref()
        .map(|k| {
            k.sections
                .iter()
                .filter(|s| pc_core::draft::skeleton::old_section(s) == d.section)
                .flat_map(|s| s.blocks.iter())
                .collect()
        })
        .unwrap_or_default();
    let mut emitted_empty_blocks: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    let mut emitted_raw_blocks: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();

    for p in &d.paras {
        // Check if this paragraph belongs to a skeleton block with verbatim `raw_headings`, and first emit
        // any preceding heading-only blocks (e.g., a subsection that held only a table/figure).
        let mut emitted_verbatim = false;
        if let Some(b_idx) = sk_blocks.iter().position(|b| b.paras.iter().any(|x| x.id == p.para)) {
            for prev_b in &sk_blocks[..b_idx] {
                if prev_b.paras.is_empty()
                    && !prev_b.raw_headings.is_empty()
                    && emitted_empty_blocks.insert(prev_b.id.clone())
                {
                    for rh in &prev_b.raw_headings {
                        out.push(rh.clone());
                    }
                }
            }
            let blk = sk_blocks[b_idx];
            if !blk.raw_headings.is_empty() {
                if emitted_raw_blocks.insert(blk.id.clone()) {
                    for rh in &blk.raw_headings {
                        out.push(rh.clone());
                    }
                }
                current = blk.heading.clone();
                emitted_verbatim = true;
            }
        }

        if !emitted_verbatim {
            let sub = sess
                .outline
                .iter()
                .find(|o| o.section == d.section && o.paras.iter().any(|x| x.id == p.para))
                .and_then(|o| o.subsection.clone())
                // Never emit a redundant \subsection{Materials and Methods} inside \section{Method}
                // or \subsection{Conclusions} inside \section{Conclusion}.
                .filter(|s| !repeats_section_heading(sec_role, s))
                // The planner's section title is an author-facing label. A
                // single-block projection can reuse it as a fallback heading.
                // Do not leak that label into English paper text. Leave book
                // chapters, explicit headings and multilingual prose alone.
                .filter(|title| {
                    !(paper && super::autofloats::has_cjk(title)
                        && !super::autofloats::has_cjk(&p.text)
                        && sess.skeleton.as_ref().is_some_and(|k| k.sections.iter().any(|sec| {
                            sec.title == *title && sec.blocks.iter().any(|b| b.paras.iter().any(|x| x.id == p.para))
                        })))
                });
            if sub.is_some() && sub != current {
                out.push(format!("\\subsection{{{}}}", meta::tex_text(sub.as_deref().unwrap_or(""))));
            }
            current = sub;
        }
        out.push(lore_notation::unicode::numeric_pm(p.text.trim()).into_owned());
    }

    // Emit any trailing heading-only blocks (e.g., final table-only subsection in this section)
    for b in &sk_blocks {
        if b.paras.is_empty()
            && !b.raw_headings.is_empty()
            && emitted_empty_blocks.insert(b.id.clone())
        {
            for rh in &b.raw_headings {
                out.push(rh.clone());
            }
        }
    }
    out
}

/// Where a new section goes: after the last paper section of an earlier draft section.
fn after_for(dir: &Path, section: &str) -> Option<String> {
    let at = ds::SECTIONS.iter().position(|s| *s == section)?;
    ds::SECTIONS[..at].iter().rev().find_map(|s| paper_section(dir, s)).map(|s| s.file)
}

/// The journal's title for a section ("Materials and Methods", "Results", "Conclusions").
/// Prefers `[submission].required_sections` when it names a matching role, then the venue profile.
fn venue_title(v: &Venue, section: &str) -> String {
    let role = vp::canonical_role(section);
    if let Some(req) = v
        .sub
        .as_ref()
        .and_then(|s| s.required_sections.iter().find(|r| vp::canonical_role(r) == role))
    {
        let safe = vp::tex_safe_title(req);
        if !safe.is_empty() {
            return safe;
        }
    }
    v.profile
        .as_ref()
        .and_then(|p| p.sections.iter().find(|s| s.role == role))
        .and_then(|s| s.titles.first())
        .map(|t| vp::tex_safe_title(&t.text))
        .filter(|t| !t.is_empty())
        .unwrap_or_else(|| section.to_string())
}

/// Generic template placeholder section titles that should be upgraded to the journal's required title.
fn is_generic_section_title(title: &str) -> bool {
    matches!(
        pc_core::text::strip_latex(title).trim().to_ascii_lowercase().as_str(),
        "introduction" | "method" | "methods" | "result" | "results" | "discussion" | "conclusion" | "conclusions"
    )
}

/// Write the abstract into the title block: `\abstract{…}` / `\begin{abstract}`, or the file a
/// `\abstract{\input{sections/01-abstract}}` reads.
pub(crate) fn write_abstract(dir: &Path, text: &str) -> Result<(), String> {
    let main_path = pc_core::open::main_file(dir);
    let main = std::fs::read_to_string(&main_path).map_err(|e| e.to_string())?;
    // an \abstract{…} the reader cannot parse (a bare % inside, a brace missing): never add a second one
    let has_cmd = pc_core::front::masked(&main).contains("\\abstract{") || main.contains("\\begin{abstract}");
    if has_cmd && !pc_core::front::fields(&main).iter().any(|f| f.field == "abstract") {
        return Err("main.tex 的摘要讀不出來（裡面可能有沒跳脫的 % 或少一個大括號）：先在編輯器修好摘要再放進論文".into());
    }
    let out = pc_core::front::set_field_in(dir, &main, "abstract", 0, text)?;
    if out != main {
        paper::write_atomic(&main_path, &out).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// A table, figure or algorithm block (`\begin{table}`, `\begin{figure*}`, …).
fn is_float(p: &str) -> bool {
    let t = p.trim_start();
    ["\\begin{table", "\\begin{figure", "\\begin{algorithm", "\\begin{sidewaystable", "\\begin{sidewaysfigure"].iter().any(|k| t.starts_with(k))
}

/// Extract the first `\label{...}` inside a float block.
fn float_label(tex: &str) -> Option<&str> {
    let i = tex.find("\\label{")?;
    let rest = &tex[i + 7..];
    let end = rest.find('}')?;
    let lbl = rest[..end].trim();
    (!lbl.is_empty()).then_some(lbl)
}

/// A tall diagram cannot occupy a top-only float when its caption pushes
/// the block above the class's top fraction. It then stalls every later
/// figure. Allow a float page without shrinking the diagram or its labels.
/// Never migrate a custom placement or an unrelated author figure.
pub(super) fn flow_placement(block: &str, label: &str) -> String {
    if label.is_empty() || !block.contains(&format!("\\label{{{label}}}"))
        || !block.contains(r"\includegraphics[width=\linewidth]{figures/") {
        return block.into();
    }
    if let Some(body) = block.strip_prefix(r"\begin{figure}[t]") {
        return format!("\\begin{{figure}}[!htbp]{body}");
    }
    block.into()
}

/// Place each float immediately after the first prose paragraph in `paras` that cites its `\label{...}`
/// (preserving order when multiple floats are first cited in the same paragraph). Floats with no
/// matching reference in this section are appended at the end.
pub(crate) fn interleave_floats_near_first_ref(paras: Vec<String>, floats: Vec<String>) -> Vec<String> {
    if floats.is_empty() {
        return paras;
    }
    let mut after: Vec<Vec<String>> = vec![Vec::new(); paras.len()];
    let mut trailing: Vec<String> = Vec::new();
    for fl in floats {
        let target_idx = float_label(&fl).and_then(|lbl| {
            let needle = format!("{{{lbl}}}");
            paras.iter().position(|p| !is_float(p) && p.contains(&needle))
        });
        match target_idx {
            Some(idx) => after[idx].push(fl),
            None => trailing.push(fl),
        }
    }
    let mut out = Vec::with_capacity(paras.len() + trailing.len());
    for (i, p) in paras.into_iter().enumerate() {
        out.push(p);
        out.extend(after[i].drain(..));
    }
    out.extend(trailing);
    out
}

/// Does a section have text of its own (not only `\subsection{…}` headings)?
pub(crate) fn has_prose(s: &paper::Section) -> bool {
    s.paragraphs.iter().any(|p| {
        let t = p.trim();
        !t.is_empty() && !(t.starts_with("\\subsection") && t.lines().count() == 1) && !is_float(t)
    })
}

/// What 放進論文 did, for the window.
#[derive(serde::Serialize, Default)]
pub(crate) struct Placed {
    /// Section → the paper section's title it went into.
    pub sections: Vec<(String, String)>,
    /// Paper sections that had text before (kept in draft/archive/).
    pub replaced: Vec<String>,
    /// Blocking lore-notation warnings (if any) reported after placing a chapter.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notation_warnings: Vec<String>,
}

/// Write the drafted sections (and the abstract) into the paper. Text already there is kept
/// in `draft/archive/<time>/` first; nothing else in the paper changes.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) fn place(dir: &Path, ws_venue: &Venue, sess: &Session, only: Option<&str>) -> Result<Placed, String> {
    place_with_profile(dir, &ds::draft_dir(dir), None, ws_venue, sess, only, &pc_core::draft::skeleton::plan::DocProfile::ResearchPaper)
}

/// Profile-aware placement:
/// - `DocProfile::ResearchPaper`: exact IMRaD section/abstract placement.
/// - `DocProfile::BookChapter`: write chapter prose (`\section` / `\subsection` inside `\chapter`)
///   directly into `target_file` (`chapters/<cid>.tex`), preserving `\chapter{...}` + label +
///   existing floats, running `lore-notation` checks, and marking `"placed"` in `book/outline.json`.
pub(crate) fn place_with_profile(
    dir: &Path,
    draft_dir: &Path,
    ws: Option<&Path>,
    ws_venue: &Venue,
    sess: &Session,
    only: Option<&str>,
    profile: &pc_core::draft::skeleton::plan::DocProfile,
) -> Result<Placed, String> {
    if let pc_core::draft::skeleton::plan::DocProfile::BookChapter {
        chapter_id,
        chapter_title,
        target_file,
        ..
    } = profile
    {
        return place_book_chapter(dir, draft_dir, ws, sess, only, chapter_id, chapter_title, target_file);
    }

    let mut done = Placed::default();
    // main.tex reads sections but none can be read: never add a second set after the back matter
    let main = std::fs::read_to_string(pc_core::open::main_file(dir)).unwrap_or_default();
    if pc_core::open::sections(dir).is_empty() && pc_core::front::masked(&main).contains("\\input{sections/") {
        return Err("讀不到論文的章節（main.tex 可能有沒成對的大括號或沒跳脫的 %）：先修好再放進論文".into());
    }
    let mut archive: Option<PathBuf> = None;
    let mut keep = |name: &str, text: &str| -> Result<(), String> {
        let a = match &archive {
            Some(a) => a.clone(),
            None => {
                let a = ds::new_archive_in(draft_dir)?;
                archive = Some(a.clone());
                a
            }
        };
        std::fs::write(a.join(name), text).map_err(|e| e.to_string())
    };
    for d in sess.drafts.iter().filter(|d| only.is_none_or(|o| o == d.section)) {
        if d.section == "Abstract" {
            let text = pd::strip_marks_to_999(&d.paras.iter().map(|p| p.text.trim()).collect::<Vec<_>>().join("\n\n"));
            let main = std::fs::read_to_string(pc_core::open::main_file(dir)).unwrap_or_default();
            let old = pc_core::front::fields(&main).into_iter().find(|f| f.field == "abstract").map(|f| f.value).unwrap_or_default();
            if !old.trim().is_empty() && !old.contains("\\input") {
                keep("abstract.tex", &old)?;
                done.replaced.push("Abstract".into());
            }
            write_abstract(dir, &lore_notation::unicode::numeric_pm(&text))?;
            done.sections.push((d.section.clone(), "Abstract".into()));
            continue;
        }
        let mut paras = section_paragraphs(sess, d, true);
        let mut target = match paper_section(dir, &d.section) {
            Some(mut s) => {
                // Upgrade generic template headings (e.g. "Method" / "Result" / "Conclusion") to the
                // journal's required heading (e.g. "Materials and Methods" / "Results" / "Conclusions").
                let desired = venue_title(ws_venue, &d.section);
                if is_generic_section_title(&s.title) && !desired.is_empty() && desired != pc_core::text::strip_latex(&s.title).trim() {
                    s.title = desired;
                }
                s
            }
            None => {
                let title = venue_title(ws_venue, &d.section);
                let id = paper::add_section(dir, &title, after_for(dir, &d.section).as_deref())?;
                pc_core::open::read_section(dir, &id).ok_or("新章節讀不到")?
            }
        };
        if has_prose(&target) {
            keep(&target.file.replace('/', "-"), &paper::render_section(&target))?;
            done.replaced.push(pc_core::text::strip_latex(&target.title));
        }
        // tables and figures already in the section (inserted from step 2, 流程圖, 繪圖) stay:
        // the drafted text refers to them with \ref
        let floats: Vec<String> = target.paragraphs.iter().filter(|p| is_float(p) && !paras.contains(p)).cloned().collect();
        // 圖表規劃 + 骨架素材清單: a planned figure, flowchart, or table this section is the first to
        // \ref (or a kept flowchart belonging to Methods) and the paper does not have yet gets
        // materialized (real booktabs table when matching structured ResultTable exists, else a
        // tabular-wrapped / clean figure stand-in with full English caption).
        let journal = meta::read_meta(dir).journal;
        let have = pc_core::open::source_files(dir).iter().filter_map(|f| std::fs::read_to_string(f).ok()).collect::<Vec<_>>().join("\n") + &floats.join("\n");
        let mut stand_ins: Vec<String> = vec![];
        let deferred_warnings = super::deferred::resolve(dir, journal.as_deref(), sess, &have, &mut paras, &mut stand_ins)?;
        done.notation_warnings.extend(deferred_warnings);
        let mut seen_labels: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
        for f in &stand_ins {
            if let Some(i) = f.find("\\label{") {
                let rest = &f[i + 7..];
                if let Some(end) = rest.find('}') {
                    seen_labels.insert(rest[..end].trim().to_string());
                }
            }
        }
        for it in sess.figures.iter().flat_map(|p| p.kept()) {
            if sess.skeleton.as_ref().is_some_and(|s|s.inventory_set && s.inventory.iter().any(|i|i.label==it.label && !i.keep)){continue}
            let lab = format!("\\label{{{}}}", it.label);
            if !have.contains(&lab) && seen_labels.insert(it.label.clone()) && paras.iter().any(|p| p.contains(&format!("{{{}}}", it.label))) {
                if it.kind == "table"
                    && let Some(tbl) = super::autofloats::render_planned_table(dir, journal.as_deref(), sess, &it.label, &it.caption, &it.evidence)
                {
                    stand_ins.push(tbl);
                } else {
                    stand_ins.push(pc_core::draft::figures::placeholder(it));
                }
            }
        }
        if let Some(sk) = sess.skeleton.as_ref().filter(|k| k.exists()) {
            let sec_role = vp::canonical_role(&d.section);
            let mut placed_method_flow = false;

            for inv in sk.inventory.iter().filter(|i| i.keep && !i.label.is_empty() && matches!(i.kind.as_str(), "figure" | "flow" | "table")) {
                let lab = format!("\\label{{{}}}", inv.label);
                let referenced = paras.iter().any(|p| p.contains(&format!("{{{}}}", inv.label)));
                let low = format!("{} {}", inv.label.to_lowercase(), inv.title.to_lowercase());
                let looks_like_flow = inv.kind == "flow"
                    || (inv.kind == "figure"
                        && ["workflow", "pipeline", "arch", "framework", "overview", "system", "diagram", "流程", "架構"].iter().any(|k| low.contains(k)));
                let auto_method = sec_role == "methods" && looks_like_flow && !placed_method_flow;
                // Results must actually discuss the chart. Title keywords alone
                // cannot introduce an unreferenced figure into the paper.
                if !have.contains(&lab) && (referenced || auto_method) && seen_labels.insert(inv.label.clone()) {
                    if auto_method {
                        placed_method_flow = true;
                    }
                    let kind = if inv.kind == "table" { "table" } else { "figure" };
                    let cap = pc_core::draft::figures::best_caption(sess, &inv.label, &inv.title);
                    if kind == "table"
                        && let Some(tbl) = super::autofloats::render_planned_table(dir, journal.as_deref(), sess, &inv.label, &cap, &inv.evidence)
                    {
                        stand_ins.push(tbl);
                    } else {
                        let pf = pc_core::draft::figures::PlannedFloat {
                            id: inv.id.clone(),
                            kind: kind.into(),
                            label: inv.label.clone(),
                            title: inv.title.clone(),
                            caption: cap,
                            ..Default::default()
                        };
                        stand_ins.push(pc_core::draft::figures::placeholder(&pf));
                    }
                }
            }
        }
        let mut all_floats = floats;
        if let Some(plan) = &sess.figures {
            for flow in plan.items.iter().filter(|f| f.tool == "flow") {
                for block in &mut all_floats {
                    if block.contains(&format!("\\label{{{}}}", flow.label)) {
                        *block = flow_placement(block, &flow.label);
                    }
                }
            }
        }
        all_floats.extend(stand_ins);
        target.paragraphs = interleave_floats_near_first_ref(paras, all_floats);
        pc_core::open::write_section(dir, &target)?;
        done.sections.push((d.section.clone(), pc_core::text::strip_latex(&target.title)));
    }
    let _ = super::autofloats::upgrade_existing_captions(dir, sess);
    let main_path = pc_core::open::main_file(dir);
    if let Ok(main_now) = std::fs::read_to_string(&main_path) {
        let cleaned = pc_core::front::clean_unused_bib(dir, &main_now);
        if cleaned != main_now {
            let _ = paper::write_atomic(&main_path, &cleaned);
        }
    }
    Ok(done)
}

#[allow(clippy::too_many_arguments)]
fn place_book_chapter(
    dir: &Path,
    draft_dir: &Path,
    ws: Option<&Path>,
    sess: &Session,
    only: Option<&str>,
    chapter_id: &str,
    chapter_title: &str,
    target_file: &str,
) -> Result<Placed, String> {
    let mut paras: Vec<String> = Vec::new();
    if let Some(k) = sess.skeleton.as_ref().filter(|k| k.exists()) {
        for sec in &k.sections {
            if let Some(o) = only {
                if o != sec.id && o != sec.title && o != pc_core::draft::skeleton::old_section(sec) {
                    continue;
                }
            }
            let written: Vec<String> = sec
                .blocks
                .iter()
                .flat_map(|b| b.paras.iter())
                .map(|p| p.text.trim())
                .filter(|t| !t.is_empty())
                .map(lore_notation::unicode::prose_to_latex)
                .collect();
            if written.is_empty() {
                continue;
            }
            if !sec.title.trim().is_empty() {
                paras.push(format!("\\section{{{}}}", meta::tex_text(sec.title.trim())));
            }
            paras.extend(written);
        }
    } else {
        for d in sess
            .drafts
            .iter()
            .filter(|d| d.section != "Abstract" && only.is_none_or(|o| o == d.section))
        {
            let sec_paras: Vec<String> = section_paragraphs(sess, d, false)
                .into_iter()
                .filter(|t| !t.trim().is_empty())
                .map(|t| lore_notation::unicode::prose_to_latex(&t))
                .collect();
            if sec_paras.is_empty() {
                continue;
            }
            paras.push(format!("\\section{{{}}}", meta::tex_text(&d.section)));
            paras.extend(sec_paras);
        }
    }
    if paras.is_empty() {
        return Err("沒有可以放進章節的文字".into());
    }

    let path = dir.join(target_file);
    let existing = std::fs::read_to_string(&path).ok();
    let mut target = match &existing {
        Some(text) => paper::parse_section(target_file, text),
        None => paper::Section {
            file: target_file.to_string(),
            title: meta::tex_text(chapter_title),
            paragraphs: vec![],
            tail: format!("\\label{{chap:{chapter_id}}}"),
        },
    };
    if target.title.trim().is_empty() {
        target.title = meta::tex_text(chapter_title);
    }
    if target.tail.trim().is_empty() {
        target.tail = format!("\\label{{chap:{chapter_id}}}");
    }

    let mut done = Placed::default();
    if has_prose(&target) {
        let a = ds::new_archive_in(draft_dir)?;
        let prev = existing.unwrap_or_else(|| paper::render_section_with("\\chapter", &target));
        std::fs::write(a.join(target_file.replace('/', "-")), prev).map_err(|e| e.to_string())?;
        done.replaced.push(pc_core::text::strip_latex(&target.title));
    }

    // Preserve existing floats in the chapter so figures/tables survive re-placing.
    let floats: Vec<String> = target
        .paragraphs
        .iter()
        .filter(|p| is_float(p) && !paras.contains(p))
        .cloned()
        .collect();
    let have = pc_core::open::source_files(dir)
        .iter()
        .filter_map(|f| std::fs::read_to_string(f).ok())
        .collect::<Vec<_>>()
        .join("\n")
        + &floats.join("\n");
    let mut stand_ins: Vec<String> = vec![];
    for it in sess.figures.iter().flat_map(|p| p.kept()) {
        let lab = format!("\\label{{{}}}", it.label);
        if !have.contains(&lab) && paras.iter().any(|p| p.contains(&format!("{{{}}}", it.label))) {
            stand_ins.push(pc_core::draft::figures::placeholder(it));
        }
    }

    target.paragraphs = paras;
    target.paragraphs.extend(floats);
    target.paragraphs.extend(stand_ins);

    let rendered = paper::render_section_with("\\chapter", &target);

    // Run lore-notation checks against the effective notation registry before saving.
    let eff = match ws {
        Some(w) => crate::notation::load(w, dir),
        None => lore_notation::Notation::load(&paper::app_dir(dir).join("notation.json")).unwrap_or_default(),
    };
    let opt = lore_notation::CheckOptions::default();
    let checked = crate::notation::check(dir, &eff, &opt, &[], &rendered);
    if !checked.new_symbols.is_empty() {
        let _ = crate::notation::register(dir, &checked.new_symbols);
    }
    done.notation_warnings = checked.blocking;

    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    paper::write_atomic(&path, &rendered).map_err(|e| e.to_string())?;

    // Mark the chapter as "placed" in book/outline.json when present.
    if let Ok(Some(mut outline)) = pc_core::book_outline::load(dir) {
        if let Some(ch) = outline.chapters.iter_mut().find(|c| c.id == chapter_id) {
            ch.status = pc_core::book_outline::STATUS_PLACED.into();
            let _ = pc_core::book_outline::save(dir, &outline);
        }
    }

    done.sections.push((chapter_id.to_string(), pc_core::text::strip_latex(&target.title)));
    Ok(done)
}

/// The journal's naming for an empty paper: when every section file is empty, the sections are
/// laid out again from the 期刊寫法 skeleton (or, without one, left as they are).
pub(crate) fn relayout_if_empty(dir: &Path, v: &Venue) -> Result<bool, String> {
    let Some(p) = &v.profile else { return Ok(false) };
    let skeleton = vp::skeleton(p);
    if skeleton.is_empty() || pc_core::open::is_custom(dir) {
        return Ok(false);
    }
    let now = pc_core::open::sections(dir);
    if now.iter().any(has_prose) {
        return Ok(false);
    }
    let same = now.len() == skeleton.len() && now.iter().zip(&skeleton).all(|(a, b)| pc_core::text::strip_latex(&a.title) == pc_core::text::strip_latex(&b.title));
    if same {
        return Ok(false);
    }
    let mut after: Option<String> = None;
    let mut made = Vec::new();
    for s in &skeleton {
        let id = paper::add_section(dir, &s.title, after.as_deref().or(now.last().map(|x| x.file.as_str())))?;
        let mut sec = pc_core::open::read_section(dir, &id).ok_or("新章節讀不到")?;
        sec.paragraphs = s.subsections.iter().map(|x| format!("\\subsection{{{}}}", x.title)).collect();
        pc_core::open::write_section(dir, &sec)?;
        after = Some(id.clone());
        made.push(id);
    }
    for s in &now {
        paper::delete_section(dir, &s.file)?;
    }
    Ok(true)
}

// ── 審稿：期刊要求（程式檢查） ─────────────────────────────

fn words(t: &str) -> usize {
    // Search text drops command arguments, but styled prose is still printed.
    let mut prose = t.to_owned();
    for cmd in ["emph", "textit", "textbf", "textrm", "textsf", "texttt", "textsc", "underline"] {
        prose = prose.replace(&format!("\\{cmd}{{"), "{");
    }
    pc_core::text::strip_latex(&prose).replace(['{', '}'], "")
        .split_whitespace().filter(|w| w.chars().any(char::is_alphanumeric)).count()
}

pub(super) fn revision_length(section: &str, limit: Option<usize>, text: &str) -> Result<(), &'static str> {
    if section.eq_ignore_ascii_case("Abstract") && limit.is_some_and(|hi| words(text) > hi) {
        return Err("摘要修訂超過期刊字數上限，已保留原文");
    }
    Ok(())
}

/// The journal's requirements the code can check in the paper itself: the abstract's length,
/// the number of keywords, the required statements. Kind `venue`, in the author's words.
pub(crate) fn requirement_findings(dir: &Path, v: &Venue, sess: &Session) -> Vec<ds::Finding> {
    let mut out = Vec::new();
    let finding = |para: &str, why: String| ds::Finding { id: String::new(), kind: "venue".into(), para: para.into(), why, ..Default::default() };
    let main_path = pc_core::open::main_file(dir);
    let main = std::fs::read_to_string(&main_path).unwrap_or_default();
    let fields = pc_core::front::fields(&main);
    // the abstract: the paper's own (or its input file), else the drafted one
    let mut abs = fields.iter().find(|f| f.field == "abstract").map(|f| f.value.clone()).unwrap_or_default();
    if let Some(f) = abs.trim().strip_prefix("\\input{").and_then(|r| r.strip_suffix('}')) {
        let rel = if f.ends_with(".tex") { f.to_string() } else { format!("{f}.tex") };
        abs = std::fs::read_to_string(dir.join(rel)).unwrap_or_default();
    }
    if words(&abs) < 20 {
        if let Some(d) = sess.drafts.iter().find(|d| d.section == "Abstract") {
            abs = d.paras.iter().map(|p| p.text.as_str()).collect::<Vec<_>>().join(" ");
        }
    }
    let (lo, hi) = abstract_words(v);
    let n = words(&abs);
    if n < 20 {
        out.push(finding("", "摘要還沒寫：到「草稿」生成 Abstract，再放進論文。".into()));
    } else if v.abstract_max.is_some() && (n > hi || n < lo) {
        // Link the finding only when it is about this exact editable draft.
        // A manually edited title block must never select a stale paragraph.
        let target = sess.drafts.iter().find(|d| d.section == "Abstract")
            .filter(|d| d.paras.len() == 1).and_then(|d| d.paras.first())
            .filter(|p| p.text.split_whitespace().eq(abs.split_whitespace()))
            .map_or("", |p| p.para.as_str());
        out.push(finding(target, format!("摘要 {n} 字；這本期刊要 {lo}–{hi} 字。")));
    }
    // a paper made by 新論文 starts with its folder name as the title
    let folder = dir.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default();
    let title = fields.iter().find(|f| f.field == "title").map(|f| pc_core::text::strip_latex(&f.value)).unwrap_or_default();
    if title.trim().is_empty() || title.trim() == folder || title.trim() == "Article Title" {
        out.push(finding("", "還沒有標題（現在是資料夾名稱）：在論文上方的標題區改。".into()));
    }
    if fields.iter().any(|f| (f.field == "keywords" || f.field == "abstract") && pc_core::front::is_sample_text(&f.value)) {
        out.push(finding("", "摘要或關鍵字還是範本的示範文字。".into()));
    }
    if let (kmin, Some(kmax)) = v.keywords {
        let k = fields.iter().find(|f| f.field == "keywords").map(|f| f.value.split([',', ';']).filter(|x| !x.trim().is_empty()).count()).unwrap_or(0);
        let kmin = kmin.unwrap_or(1);
        if k < kmin || k > kmax {
            out.push(finding("", format!("關鍵字 {k} 個；這本期刊要 {kmin}–{kmax} 個。")));
        }
    }
    // placeholders left in the back matter: `[Funding.]`, `[Public datasets used …]`
    if let Some(at) = main.find("\\backmatter") {
        let back = &main[at..];
        let mut left: Vec<String> = Vec::new();
        let mut rest = back;
        while let Some(i) = rest.find('[') {
            let tail = &rest[i + 1..];
            let Some(j) = tail.find(']') else { break };
            let inner = &tail[..j];
            if inner.chars().count() >= 4 && inner.chars().next().is_some_and(|c| c.is_ascii_uppercase()) && !inner.contains('\\') {
                left.push(inner.chars().take(40).collect());
            }
            rest = &tail[j + 1..];
        }
        if !left.is_empty() {
            out.push(finding("", format!("聲明還是預留文字（{} 處）：{}", left.len(), left.iter().take(4).cloned().collect::<Vec<_>>().join("、"))));
        }
    }
    if let Some(sub) = &v.sub {
        let all = pc_core::open::source_files(dir).iter().filter_map(|p| std::fs::read_to_string(p).ok()).collect::<Vec<_>>().join("\n").to_lowercase();
        for st in &sub.required_statements {
            // the statement's heading words ("Ethics approval" → "ethic")
            let key: String = st.to_lowercase().split_whitespace().next().unwrap_or("").chars().take(5).collect();
            if !key.is_empty() && !all.contains(&key) {
                out.push(finding("", format!("投稿要求的聲明「{st}」還沒有。")));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use pc_core::draft::session::{DraftPara, DraftSection, OutlinePara, OutlineSection};

    fn paper_dir(tag: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("pc-topaper-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(d.join("sections")).unwrap();
        std::fs::write(d.join("main.tex"), "\\documentclass{sn-jnl}\n\\begin{document}\n\\abstract{\\input{sections/01-abstract}}\n\\keywords{a, b}\n\\maketitle\n\\input{sections/02-introduction}\n\\input{sections/03-materials-and-methods}\n\\input{sections/04-results}\n\\backmatter\n\\bmhead{Funding}\n[Funding.]\n\\end{document}\n").unwrap();
        std::fs::write(d.join("sections/01-abstract.tex"), "Old abstract.\n").unwrap();
        std::fs::write(d.join("sections/02-introduction.tex"), "\\section{Introduction}\n").unwrap();
        std::fs::write(d.join("sections/03-materials-and-methods.tex"), "\\section{Materials and Methods}\n").unwrap();
        std::fs::write(d.join("sections/04-results.tex"), "\\section{Results}\nAn old sentence.\n\n\\begin{table}\n\\caption{Main.}\\label{tab:main}\n\\begin{tabular}{l}x\\end{tabular}\n\\end{table}\n").unwrap();
        d
    }

    fn draft(sec: &str, texts: &[&str]) -> DraftSection {
        DraftSection { section: sec.into(), paras: texts.iter().enumerate().map(|(i, t)| DraftPara { para: format!("{sec}{i}"), text: (*t).into(), ..Default::default() }).collect(), ..Default::default() }
    }

    #[test]
    fn descriptive_headings_survive_even_when_they_share_the_parent_role() {
        for (section, title, keep) in [
            ("Methods", "Materials and Methods", false),
            ("Methods", "METHOD", false),
            ("Methods", "Design of the Sampling Grid", true),
            ("Methods", "Model Selection Criteria", true),
            ("Results", "Results by Region", true),
            ("Discussion", "Discussion of Seasonal Variation", true),
            ("Conclusion", "Conclusions", false),
        ] {
            let mut s = Session::default();
            s.outline.push(OutlineSection {
                section: section.into(), subsection: Some(title.into()),
                paras: vec![OutlinePara { id: format!("{section}0"), ..Default::default() }], confirmed: true,
            });
            let out = section_paragraphs(&s, &draft(section, &["Text."]), true);
            assert_eq!(out.contains(&format!(r"\subsection{{{title}}}")), keep, "{title}");
            assert_eq!(out.last().unwrap(), "Text.");
        }
    }

    #[test]
    fn english_paper_skips_skeleton_labels_without_merging_results_text() {
        use pc_core::draft::skeleton::{Block, Para, Section};
        let mut s = Session::default();
        for (i, title) in ["結果分析", "Evaluation"].iter().enumerate() {
            let id = format!("Results{i}");
            s.skeleton.get_or_insert_with(Default::default).sections.push(Section {
                title: title.to_string(),
                blocks: vec![Block { paras: vec![Para { id: id.clone(), ..Default::default() }], ..Default::default() }],
                ..Default::default()
            });
            s.outline.push(OutlineSection {
                section: "Results".into(), subsection: Some(title.to_string()),
                paras: vec![OutlinePara { id, ..Default::default() }], confirmed: true,
            });
        }
        let d = draft("Results", &["First.", "Second."]);
        assert_eq!(section_paragraphs(&s, &draft("Results", &[r"2 \pm 1"]), true).last().unwrap(), r"2 \ensuremath{\pm} 1");
        assert_eq!(section_paragraphs(&s, &d, true), ["First.", "\\subsection{Evaluation}", "Second."]);
        assert_eq!(section_paragraphs(&s, &d, false)[0], "\\subsection{結果分析}");
        assert_eq!(section_paragraphs(&s, &draft("Results", &["第一組。"]), true)[0], "\\subsection{結果分析}");
        s.skeleton = None;
        assert_eq!(section_paragraphs(&s, &d, true)[0], "\\subsection{結果分析}");
    }

    #[test]
    fn drafts_go_into_the_paper_by_role_and_the_abstract_into_its_file() {
        let d = paper_dir("place");
        let mut s = Session::default();
        s.outline.push(OutlineSection { section: "Methods".into(), subsection: Some("Datasets".into()), paras: vec![OutlinePara { id: "Methods0".into(), ..Default::default() }], confirmed: false });
        s.drafts = vec![draft("Methods", &["We used two datasets."]), draft("Results", &["Table~\\ref{tab:main} shows it."]), draft("Conclusion", &["It works."]), draft("Abstract", &["We weight labels."])];
        let done = place(&d, &Venue::default(), &s, None).unwrap();
        assert_eq!(done.sections.iter().map(|(a, b)| format!("{a}>{b}")).collect::<Vec<_>>(), ["Methods>Materials and Methods", "Results>Results", "Conclusion>Conclusion", "Abstract>Abstract"]);
        let m = std::fs::read_to_string(d.join("sections/03-materials-and-methods.tex")).unwrap();
        assert!(m.contains("\\subsection{Datasets}") && m.contains("We used two datasets."), "{m}");
        let r = std::fs::read_to_string(d.join("sections/04-results.tex")).unwrap();
        assert!(r.contains("Table~\\ref{tab:main} shows it.") && r.contains("\\label{tab:main}") && !r.contains("An old sentence"), "the table stays: {r}");
        assert_eq!(done.replaced, ["Results"], "the old text was archived");
        // the abstract goes into the file \abstract reads; main.tex keeps its layout
        assert_eq!(std::fs::read_to_string(d.join("sections/01-abstract.tex")).unwrap().trim(), "We weight labels.");
        let main = std::fs::read_to_string(d.join("main.tex")).unwrap();
        assert!(main.contains("\\abstract{\\input{sections/01-abstract}}") && main.contains("\\input{sections/conclusion}"), "{main}");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn a_planned_figure_gets_a_stand_in_with_its_label_once() {
        use pc_core::draft::figures::{FigurePlan, PlannedFloat, Status};
        let d = paper_dir("planned");
        let mut s = Session::default();
        let fl = |id: &str, label: &str, st: Status| PlannedFloat { id: id.into(), kind: "figure".into(), label: label.into(), title: "t".into(), caption: "AUROC per finding.".into(), options: vec!["bars".into()], status: st, ..Default::default() };
        s.figures = Some(FigurePlan { items: vec![fl("F1", "fig:auc", Status::Kept), fl("F2", "fig:gone", Status::Removed), fl("F3", "fig:later", Status::Proposed)], ..Default::default() });
        s.drafts = vec![draft("Results", &["Fig.~\\ref{fig:auc} and Table~\\ref{tab:main} show it."])];
        place(&d, &Venue::default(), &s, None).unwrap();
        let r = std::fs::read_to_string(d.join("sections/04-results.tex")).unwrap();
        assert_eq!(r.matches("\\label{fig:auc}").count(), 1, "{r}");
        assert!(r.contains("\\caption{AUROC per finding.}") && !r.contains("fig:gone") && !r.contains("fig:later"), "only what the section refers to: {r}");
        assert_eq!(r.matches("\\label{tab:main}").count(), 1, "the paper's own table is not stood in for");
        // placed again: the stand-in is already there, not twice
        place(&d, &Venue::default(), &s, None).unwrap();
        assert_eq!(std::fs::read_to_string(d.join("sections/04-results.tex")).unwrap().matches("\\label{fig:auc}").count(), 1);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn revision_length_uses_the_venue_limit_only_for_abstracts() {
        let x = r"one \emph{two} three";
        assert_eq!(words(r"\textbf{one \emph{two}} \cite{key} three"), 3);
        assert!(revision_length("Abstract", Some(3), x).is_ok());
        assert!(revision_length("Abstract", Some(2), x).is_err());
        assert!(revision_length("Abstract", None, x).is_ok());
        assert!(revision_length("Results", Some(2), x).is_ok());
    }

    #[test]
    fn the_journal_requirements_the_code_checks() {
        let d = paper_dir("req");
        let v = Venue { sub: Some(Submission { required_statements: vec!["Funding".into(), "Ethics approval".into()], ..Default::default() }), abstract_max: Some(250), keywords: (Some(4), Some(6)), ..Default::default() };
        let why: Vec<String> = requirement_findings(&d, &v, &Session::default()).into_iter().map(|f| f.why).collect();
        assert!(why.iter().any(|w| w.contains("摘要") && w.contains("還沒寫") || w.contains("摘要 2 字")), "{why:?}");
        assert!(why.iter().any(|w| w.contains("關鍵字 2 個")), "{why:?}");
        assert!(why.iter().any(|w| w.contains("Ethics approval")), "{why:?}");
        assert!(!why.iter().any(|w| w.contains("「Funding」")), "Funding is there: {why:?}");
        assert!(why.iter().any(|w| w.contains("預留文字")), "{why:?}");
        assert!(why.iter().any(|w| w.contains("還沒有標題")), "{why:?}");
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn book_chapter_place_writes_chapter_preserves_floats_passes_notation_and_marks_placed() {
        use pc_core::book_outline::{self, BookOutline, STATUS_PLACED};
        use pc_core::draft::session::DraftScope;
        use pc_core::draft::skeleton::{self as sk, plan::DocProfile, Block, Para, Section, Skeleton};

        let root = std::env::temp_dir().join(format!("pc-topaper-bookch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();

        let (book_dir, outline) = book_outline::create_publish_book(
            &root,
            BookOutline {
                title: "Foundations of Synthetic Signals".into(),
                premise: "A rigorous guide to synthetic signal analysis.".into(),
                key_value: "Unify signal filtering and error bounds".into(),
                audience: "Researchers".into(),
                ..Default::default()
            },
        )
        .unwrap();
        assert_eq!(outline.chapters[0].id, "ch01");

        // Pre-seed ch01 with an existing figure that must be preserved on place.
        let ch01_path = book_dir.join("chapters/ch01.tex");
        std::fs::write(
            &ch01_path,
            "\\chapter{Introduction and Motivation}\\label{chap:ch01}\n\nOld placeholder prose.\n\n\\begin{figure}\n\\caption{Overview.}\n\\label{fig:overview}\n\\end{figure}\n",
        )
        .unwrap();

        // Build a scoped chapter session in draft/chapters/ch01/ with a skeleton.
        let scope_dir = DraftScope::Chapter("ch01".into()).dir(&book_dir);
        let mut sess = Session::default();
        let mut skel = Skeleton::default();
        skel.sections = vec![Section {
            id: "s1".into(),
            title: "Problem Formulation".into(),
            role: "introduction".into(),
            blocks: vec![Block {
                id: "b1".into(),
                title: "動機".into(),
                heading: None,
                raw_headings: vec![],
                purpose: "Set up problem".into(),
                of: None,
                paras: vec![Para {
                    id: "p1".into(),
                    say: "Introduce problem and preview Chapter 2".into(),
                    text: "As shown in Fig.~\\ref{fig:overview} and detailed in Chapter~\\ref{chap:ch02}, the bound holds for α ≤ 1.".into(),
                    state: sk::State::Text,
                    ..Default::default()
                }],
            }],
        }];
        sess.skeleton = Some(skel);
        sess.save_in(&scope_dir).unwrap();

        let profile = DocProfile::BookChapter {
            book_title: outline.title.clone(),
            book_premise: outline.premise.clone(),
            chapter_id: "ch01".into(),
            chapter_title: outline.chapters[0].title.clone(),
            chapter_goal: outline.chapters[0].goal.clone(),
            prior_chapters: vec![],
            target_file: "chapters/ch01.tex".into(),
        };

        let placed = place_with_profile(&book_dir, &scope_dir, None, &Venue::default(), &sess, None, &profile).unwrap();
        assert_eq!(placed.sections.len(), 1);
        assert_eq!(placed.sections[0].0, "ch01");
        assert_eq!(placed.replaced, ["Introduction and Motivation"]);
        assert!(placed.notation_warnings.is_empty(), "{:?}", placed.notation_warnings);

        let written = std::fs::read_to_string(&ch01_path).unwrap();
        assert!(written.starts_with("\\chapter{Introduction and Motivation}\\label{chap:ch01}"), "{written}");
        assert!(written.contains("\\section{Problem Formulation}"), "{written}");
        assert!(written.contains("Fig.~\\ref{fig:overview}"), "{written}");
        assert!(written.contains("Chapter~\\ref{chap:ch02}"), "{written}");
        assert!(written.contains("\\label{fig:overview}"), "existing figure preserved: {written}");
        assert!(!written.contains("Old placeholder prose"), "{written}");
        assert!(!written.contains('≤'), "unicode math escaped via prose_to_latex: {written}");

        // Status updated to "placed" in book/outline.json.
        let updated = book_outline::load(&book_dir).unwrap().unwrap();
        assert_eq!(updated.chapters[0].status, STATUS_PLACED);
        assert_eq!(updated.chapters[1].status, book_outline::STATUS_OUTLINE);

        // Full-book lore-notation check passes cleanly.
        let files: Vec<(String, String)> = pc_core::open::source_files(&book_dir)
            .into_iter()
            .map(|p| {
                let rel = p.strip_prefix(&book_dir).unwrap().to_string_lossy().replace('\\', "/");
                (rel, std::fs::read_to_string(&p).unwrap())
            })
            .collect();
        let issues = lore_notation::check_document(
            lore_notation::Document::from_files(&files),
            &lore_notation::Notation::default(),
            &lore_notation::CheckOptions::default(),
        )
        .issues;
        assert!(
            !issues.iter().any(|i| i.code.starts_with("ref_") || i.code.starts_with("label_") || i.code.starts_with("hardcoded_")),
            "unexpected notation issues: {:?}",
            issues.iter().map(|i| (&i.code, &i.message)).collect::<Vec<_>>()
        );

        let _ = std::fs::remove_dir_all(&root);
    }
}

#[cfg(test)]
#[test]
fn generated_flow_allows_float_pages_without_changing_manual_placement() {
    let diagram = lore_plot::figure::figure_block("figures/diagram.pdf", "Workflow", "fig:x", false);
    let changed = flow_placement(&diagram, "fig:x");
    assert_eq!(changed, diagram.replacen("[t]", "[!htbp]", 1));
    assert_eq!(flow_placement(&changed, "fig:x"), changed);
    assert_eq!(flow_placement(&diagram, "fig:y"), diagram);
    let manual = diagram.replace("[t]", "[H]");
    assert_eq!(flow_placement(&manual, "fig:x"), manual);
}

#[cfg(test)]
#[test]
fn summary_reads_written_comparisons_and_falls_back_only_for_unwritten_plans() {
    let mut session = Session::default();
    let point = |id: &str| ds::OutlinePara { id: id.into(), en: vec![format!("planned {id}")], ..Default::default() };
    session.outline.push(ds::OutlineSection {
        section: "Results".into(), paras: vec![point("p1"), point("p2")], ..Default::default()
    });
    session.drafts.push(ds::DraftSection {
        section: "Results".into(),
        paras: vec![ds::DraftPara { para: "p1".into(), text: "Actual observation".into(), ..Default::default() }],
        ..Default::default()
    });
    let points = abstract_para(&session, "").en.join(" ");
    assert!(points.contains("Actual observation") && points.contains("planned p2") && !points.contains("planned p1"));
}
