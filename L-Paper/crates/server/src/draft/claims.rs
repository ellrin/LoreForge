//! The server side of `pc_core::draft::claims`: the card's lines are made once and kept beside
//! the session; each written section is read against them once.

use super::*;
use pc_core::draft::claims::{self as cl, Fixed, Lines};

const FILE: &str = "claim_lines.json";
/// A paragraph problem of this check (replaced by the next one).
const CLAIM: &str = "超過證據：";

fn stored(dir: &Path) -> Option<Lines> {
    serde_json::from_str(&std::fs::read_to_string(dir.join(FILE)).ok()?).ok()
}

fn said(sess: &Session) -> Vec<cl::Said> {
    cl::said(sess.skeleton.as_ref(), &sess.takeaway)
}

/// The lines of the confirmed card as it is now; none before they were made.
fn current(c: &Ctx, sess: &Session) -> Option<Lines> {
    let card = crate::draft::card::confirmed(sess)?;
    stored(&c.draft_dir).filter(|l| l.card == cl::card_key(card, &said(sess)))
}

/// Makes the lines when the card has none yet or has changed; a failure goes to the job's warnings.
// Speed: one call per card, reused until the card changes; sections side by side wait for it.
/// `answered` = the author's own statements count (writing); the planner needs the card's part only.
pub(super) async fn ensure(s: &Shared, c: &Ctx, answered: bool) {
    static ONE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _one = ONE.lock().await;
    let Ok(sess) = load(&c.draft_dir) else { return };
    let Some(card) = crate::draft::card::confirmed(&sess).filter(|x| !x.cards.is_empty()) else { return };
    if current(c, &sess).is_some() {
        return;
    }
    let own = said(&sess);
    // Without reusing stored card lines when only `said` changed (e.g. after why_questions),
    // `ensure` re-sends the entire 40k+ char card to the LLM a second time before writing Results.
    // Carry over existing `en` translations and translate only new non-ASCII statements with a tiny call.
    if let Some(mut existing) = stored(&c.draft_dir).filter(|l| l.of_card == cl::card_key(card, &[])) {
        if !answered {
            return;
        }
        let mut merged = own.clone();
        let mut need_idx = Vec::new();
        for (i, item) in merged.iter_mut().enumerate() {
            if let Some(prev) = existing.said.iter().find(|p| p.basis == item.basis && p.text == item.text && !p.en.trim().is_empty()) {
                item.en = prev.en.clone();
            } else if item.text.is_ascii() {
                item.en = item.text.clone();
            } else {
                need_idx.push(i);
            }
        }
        if !need_idx.is_empty() {
            let missing: Vec<cl::Said> = need_idx.iter().map(|&i| merged[i].clone()).collect();
            let prompt = cl::own_prompt(&missing);
            match engine::structured(&engines(s), cl::LINES_TASK, &prompt, cl::own_schema(), None, |x| cl::parse_own(x, missing.len())).await {
                Ok((translated, _)) => {
                    for (i, en) in need_idx.into_iter().zip(translated) {
                        merged[i].en = en;
                    }
                }
                Err(e) => {
                    keep_warnings(c, vec![format!("作者理由的英文整理沒有完成：{e}")]).await;
                    return;
                }
            }
        }
        existing.said = merged;
        existing.card = cl::card_key(card, &own);
        if let Ok(text) = serde_json::to_string_pretty(&existing) {
            let _ = paper::write_atomic(&c.draft_dir.join(FILE), &text);
        }
        return;
    }
    // the lines go into prompts as they are: made from the paper's names
    let prompt = cl::lines_prompt(&nm::renamed(card), &own);
    let made = engine::structured(&engines(s), cl::LINES_TASK, &prompt, cl::lines_schema(), None, |x| cl::parse_lines(x, card, &own)).await;
    let kept = made.and_then(|(lines, _)| {
        let text = serde_json::to_string_pretty(&lines).map_err(|e| e.to_string())?;
        paper::write_atomic(&c.draft_dir.join(FILE), &text).map_err(|e| e.to_string())
    });
    if let Err(e) = kept {
        keep_warnings(c, vec![format!("各結果的宣稱界線沒有做出來，這次照整份限制寫：{e}")]).await;
    }
}

/// The lines of the results paragraph `p` speaks of, put by them in its inputs, which are in the
/// paper's names already (as the lines are).
pub(super) fn place(c: &Ctx, sess: &Session, k: &Skeleton, p: &sk::Para, leaf: &str, inputs: &mut rules::Inputs) {
    if let (Some(lines), Some(card)) = (current(c, sess), crate::draft::card::confirmed(sess)) {
        cl::place(&lines, &nm::renamed(card), k, p, leaf == "discussion/limitation", inputs);
    }
}

fn whole(c: &Ctx, sess: &Session) -> String {
    match (current(c, sess), crate::draft::card::confirmed(sess)) {
        (Some(lines), Some(card)) => cl::whole(&lines, &nm::renamed(card)),
        _ => String::new(),
    }
}

/// The lines for the planner: they hold while the card is the same, whatever was answered since.
pub(super) fn for_outline(draft_dir: &Path, sess: &Session) -> String {
    let Some(card) = crate::draft::card::confirmed(sess) else { return String::new() };
    match stored(draft_dir).filter(|l| l.of_card == cl::card_key(card, &[])) {
        Some(lines) => format!("\n## What each result allows\n{}", cl::whole(&lines, &nm::renamed(card))),
        None => String::new(),
    }
}

/// The lines for the Abstract's prompt.
pub(super) fn for_abstract(c: &Ctx, sess: &Session) -> String {
    whole(c, sess)
}

/// The lines for a Conclusion paragraph, which speaks of the whole study; empty for the others.
pub(super) fn for_para(c: &Ctx, sess: &Session, k: &Skeleton, id: &str) -> String {
    if k.section_of(id).is_some_and(|x| x.role == "conclusion") { whole(c, sess) } else { String::new() }
}

/// What the check found in one paragraph: its new text, the marks and the warnings.
struct Read {
    text: String,
    marks: Vec<String>,
    warnings: Vec<String>,
}

// The abstract and opening can contradict each other even when each fact is true.
fn pair_context(k: &sk::Skeleton, abstract_text: &str) -> (String, Vec<String>) {
    let mut context = String::new();
    let mut repeated = Vec::new();
    let normalize = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase();
    let sentences: Vec<_> = pc_core::text::sentences(abstract_text).into_iter()
        .filter(|s| s.split_whitespace().count() >= 6).map(|s| (normalize(&s), s)).collect();
    for p in k.sections.iter().filter(|s| s.role == "introduction").flat_map(|s| &s.blocks).flat_map(|b| &b.paras) {
        let text = p.text.trim();
        if text.is_empty() { continue; }
        context.push_str(&format!("\n{}: {text}", p.id));
        for sentence in pc_core::text::sentences(text) {
            if let Some((_, original)) = sentences.iter().find(|(line, _)| *line == normalize(&sentence)) {
                repeated.push(format!("摘要與前言 {} 整句重複，請核對「{original}」", p.id));
            }
        }
    }
    (context, repeated)
}

/// One call over `paras` = (id, text, typed by the author). Err: the check did not run.
async fn read(s: &Shared, c: &Ctx, sess: &Session, paras: &[(String, String, bool)]) -> Result<Vec<Read>, String> {
    let (Some(lines), Some(card)) = (current(c, sess), crate::draft::card::confirmed(sess)) else { return Err("還沒有各結果的宣稱界線".into()) };
    let keys: Vec<String> = material_of(c).0.refs.iter().map(|r| r.key.clone()).filter(|k| paras.iter().any(|p| p.1.contains(k.as_str()))).collect();
    let cited = skeleton::cited_lines(c, &keys);
    let units: Vec<(&str, &str)> = paras.iter().map(|p| (p.0.as_str(), p.1.as_str())).collect();
    // the evidence under the names the text uses
    let mut prompt = cl::check_prompt(&nm::renamed(card), &lines, &cited, &nm::left_in(card, &paras.iter().map(|p| p.1.as_str()).collect::<Vec<_>>().join("\n")), &units);
    if let ([(id, text, _)], Some(k)) = (paras, &sess.skeleton) {
        if id == "abstract" {
            let (context, _) = pair_context(k, text);
            if !context.is_empty() {
                // Keep prose beyond the evidence delimiter so it cannot authorize a correction.
                prompt.system += "\nCompare the abstract with the Introduction for the problem, rationale, strategy, primary comparator, contribution and strength of conclusion. Flag actual contradictions in the abstract only, quoting the conflicting paragraph ID in why. Omission for brevity is fine. The Introduction is context only and supplies no evidence for a fix.";
                prompt.user += &format!("\n## Introduction for comparison only{context}\n");
            }
        }
    }
    let (flags, _) = engine::structured(&engines(s), cl::CHECK_TASK, &prompt, cl::check_schema(), None, cl::parse_flags).await?;
    let rules = s.loaded.read().await.profile.as_ref().map(|p| p.rules.clone()).unwrap_or_default();
    let guard = crate::guard::load(&c.ws, Some(&c.dir), &rules);
    let clean = |x: &str| if guard.active() { guard.finish(x).0 } else { x.to_string() };
    // the text under check is no evidence for itself
    let evidence = prompt.user.split("\n## The section\n").next().unwrap_or_default();
    Ok(paras
        .iter()
        .map(|(id, text, typed)| {
            let mut out = Read { text: text.clone(), marks: vec![], warnings: vec![] };
            for f in flags.iter().filter(|f| f.para == *id) {
                match cl::apply(&out.text, f, *typed, &lines.said, evidence, clean) {
                    Fixed::Replaced(new, was) => {
                        out.warnings.push(format!("改了一句超過證據的話（{}）：「{was}」→「{}」", f.why, f.fix.trim()));
                        out.text = new;
                    }
                    Fixed::Marked(was) => out.marks.push(format!("{CLAIM}{}。這句請你看：「{was}」，建議：「{}」", f.why, f.fix.trim())),
                    Fixed::Authors => eprintln!("宣稱檢查指出作者自己的話，不採用：{}", f.sentence),
                    Fixed::Missing => out.warnings.push(format!("宣稱檢查指出的句子在段落裡找不到（{}）：「{}」", f.why, f.sentence)),
                }
            }
            // what the check left standing is shown, never passed over
            let left = nm::left_in(card, &out.text);
            if !left.is_empty() {
                out.marks.push(format!("{CLAIM}還有實驗室用語：{}", left.join("、")));
            }
            out
        })
        .collect())
}

/// Collects both auto-fix warnings and unresolved marks so no caught claim issue is hidden in `para.problems` only.
// Without including `r.marks` here, unresolved claim errors never reach job warnings or export warnings.
fn section_warnings(role: &str, paras: &[(String, String, bool)], found: &[Read]) -> Vec<String> {
    paras
        .iter()
        .zip(found)
        .flat_map(|((id, _, _), r)| {
            r.warnings
                .iter()
                .cloned()
                .chain(r.marks.iter().map(move |m| format!("{role}（{id}）{m}")))
        })
        .collect()
}

/// Reads a written section once, all its paragraphs: a sentence that claims more than the
/// evidence is replaced alone, or marked when that would touch a fact or the author typed it.
pub(super) async fn check(s: &Shared, c: &Ctx, sec: &str, written: &[String]) {
    if written.is_empty() {
        return;
    }
    let Ok(sess) = load(&c.draft_dir) else { return };
    if crate::draft::card::confirmed(&sess).is_none_or(|x| x.cards.is_empty()) {
        return;
    }
    let Some(section) = sess.skeleton.as_ref().and_then(|k| k.sections.iter().find(|x| x.id == sec)) else { return };
    if !matches!(section.role.as_str(), "introduction" | "methods" | "results" | "discussion" | "conclusion") {
        return;
    }
    // only what this job wrote: a paragraph nobody asked to change stays as it is
    let paras: Vec<(String, String, bool)> = section.blocks.iter().flat_map(|b| &b.paras).filter(|p| written.contains(&p.id) && !p.text.trim().is_empty()).map(|p| (p.id.clone(), p.text.clone(), p.hand)).collect();
    let found = match read(s, c, &sess, &paras).await {
        Ok(f) => f,
        Err(e) => return keep_warnings(c, vec![format!("{} 沒有做超過證據的檢查：{e}", section.role)]).await,
    };
    let warnings = section_warnings(&section.role, &paras, &found);
    let _ = with_sk(&c.draft_dir, |sess| {
        let Some(k) = sess.skeleton.as_mut() else { return Ok(()) };
        for ((id, was, _), r) in paras.iter().zip(found) {
            // edited meanwhile: the author's text stays
            if let Some(x) = k.para_mut(id).filter(|x| x.text == *was) {
                x.text = r.text;
                x.problems.retain(|p| !p.starts_with(CLAIM));
                x.problems.extend(r.marks);
            }
        }
        Ok(())
    })
    .await;
    if !warnings.is_empty() {
        keep_warnings(c, warnings).await;
    }
}

/// The same check on the Abstract, before it is placed.
pub(super) async fn check_abstract(s: &Shared, c: &Ctx, para: &mut pc_core::draft::session::DraftPara) {
    let Ok(sess) = load(&c.draft_dir) else { return };
    if crate::draft::card::confirmed(&sess).is_none_or(|x| x.cards.is_empty()) {
        return;
    }
    let mut notes: Vec<String> = match read(s, c, &sess, &[("abstract".into(), para.text.clone(), false)]).await {
        Ok(found) => found
            .into_iter()
            .flat_map(|r| {
                para.text = r.text;
                para.problems.extend(r.marks.clone());
                r.warnings.into_iter().chain(r.marks.into_iter().map(|m| format!("Abstract {m}")))
            })
            .collect(),
        Err(e) => vec![format!("Abstract 沒有做超過證據的檢查：{e}")],
    };
    if let Some(k) = &sess.skeleton {
        let (_, repeated) = pair_context(k, &para.text);
        para.problems.extend(repeated.clone());
        notes.extend(repeated);
    }
    keep_warnings(c, notes).await;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_abstract_pair_check_names_only_copied_intro_sentences() {
        let k: sk::Skeleton = serde_json::from_value(serde_json::json!({"sections":[
            {"id":"s1","role":"introduction","title":"Intro","blocks":[{"id":"b1","paras":[
                {"id":"p1","text":"The signal can be missed during normal operation."},
                {"id":"p2","text":"We compared two types of signals."}
            ]}]},
            {"id":"s2","role":"results","title":"Results","blocks":[{"id":"b2","paras":[{"id":"p3","text":"Output rose."}]}]}
        ]})).unwrap();
        let (context, warnings) = pair_context(&k, "The signal can be missed during normal operation. We compared three types of signals.");
        assert!(context.contains("p2") && !context.contains("Output rose"));
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].contains("p1"));
    }

    #[test]
    fn section_warnings_surface_unresolved_claim_marks() {
        let paras = vec![("p1".into(), "text".into(), false)];
        let found = vec![Read {
            text: "text".into(),
            marks: vec![format!("{CLAIM}數字不符。這句請你看：「A was 0.50.」，建議：「A was 0.60.」")],
            warnings: vec![],
        }];
        let out = section_warnings("results", &paras, &found);
        assert_eq!(out.len(), 1);
        assert!(out[0].contains("results（p1）超過證據："), "{out:?}");
    }

    #[tokio::test]
    async fn ensure_reuses_stored_card_lines_when_only_said_changes() {
        let root = tempfile::tempdir().unwrap();
        let draft_dir = root.path().join("draft");
        std::fs::create_dir_all(&draft_dir).unwrap();
        let rc = pc_core::draft::card::RecordCard {
            confirmed: true,
            cards: vec![pc_core::draft::card::Card {
                label: "tab:one".into(),
                kind: "table".into(),
                caption: "Demo".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let sess = Session {
            record_card: Some(rc.clone()),
            takeaway: "Updated author takeaway".into(),
            ..Default::default()
        };
        sess.save_in(&draft_dir).unwrap();

        // Pre-store claim_lines.json from outline stage (same of_card, empty said).
        let stored_lines = Lines {
            card: cl::card_key(&rc, &[]),
            of_card: cl::card_key(&rc, &[]),
            results: vec![pc_core::draft::claims::Line {
                label: "tab:one".into(),
                kind: "primary".into(),
                may: "report AUROC".into(),
                may_not: "claim superiority".into(),
                limits: vec![],
            }],
            said: vec![],
        };
        std::fs::write(draft_dir.join(FILE), serde_json::to_string(&stored_lines).unwrap()).unwrap();

        let s = crate::draft::autofloats::tests::shared("{}");
        let c = Ctx {
            dir: root.path().to_path_buf(),
            draft_dir: draft_dir.clone(),
            scope: ds::DraftScope::Paper,
            ws: root.path().to_path_buf(),
            key_value: String::new(),
        };
        ensure(&s, &c, true).await;
        // Must NOT call the LLM again; must update `card` and `said` in place.
        assert!(s.llm.mock.as_ref().unwrap().asked.lock().unwrap().is_empty(), "must reuse stored card lines without LLM call");
        let after = stored(&draft_dir).unwrap();
        assert_eq!(after.results.len(), 1);
        assert_eq!(after.card, cl::card_key(&rc, &said(&sess)));
        assert_eq!(after.said[0].en, "Updated author takeaway");
    }

    #[tokio::test]
    async fn ensure_translates_new_chinese_said_without_resending_card() {
        let root = tempfile::tempdir().unwrap();
        let draft_dir = root.path().join("draft");
        std::fs::create_dir_all(&draft_dir).unwrap();
        let rc = pc_core::draft::card::RecordCard {
            confirmed: true,
            cards: vec![pc_core::draft::card::Card {
                label: "tab:one".into(),
                kind: "table".into(),
                caption: "UniqueCardCaptionSentinel".into(),
                ..Default::default()
            }],
            ..Default::default()
        };
        let sess = Session {
            record_card: Some(rc.clone()),
            takeaway: "這項方法在低資源情境下可能較具優勢".into(),
            ..Default::default()
        };
        sess.save_in(&draft_dir).unwrap();

        let stored_lines = Lines {
            card: cl::card_key(&rc, &[]),
            of_card: cl::card_key(&rc, &[]),
            results: vec![pc_core::draft::claims::Line {
                label: "tab:one".into(),
                kind: "primary".into(),
                may: "report score".into(),
                may_not: "claim superiority".into(),
                limits: vec![],
            }],
            said: vec![],
        };
        std::fs::write(draft_dir.join(FILE), serde_json::to_string(&stored_lines).unwrap()).unwrap();

        let s = crate::draft::autofloats::tests::shared(r#"{"pc-claim-lines":[{"own":["This method may be advantageous in low-resource settings."]}]}"#);
        let c = Ctx {
            dir: root.path().to_path_buf(),
            draft_dir: draft_dir.clone(),
            scope: ds::DraftScope::Paper,
            ws: root.path().to_path_buf(),
            key_value: String::new(),
        };
        ensure(&s, &c, true).await;
        let after = stored(&draft_dir).unwrap();
        assert_eq!(after.said[0].en, "This method may be advantageous in low-resource settings.");
        assert!(cl::whole(&after, &rc).contains("This method may be advantageous in low-resource settings."));
        let asked = crate::draft::autofloats::tests::asked(&s, cl::LINES_TASK);
        assert_eq!(asked.len(), 1, "should make only the tiny translation call");
        assert!(!asked[0].contains("UniqueCardCaptionSentinel"), "must not re-send the full card: {}", asked[0]);
    }
}
