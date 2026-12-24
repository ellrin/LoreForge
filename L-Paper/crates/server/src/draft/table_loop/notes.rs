//! What a table's notes hand to the running text (amend8 §3, §4). The table is laid out and placed in
//! full; the writer of a fitting paragraph is told what to state; after writing and after every
//! correction the text in the paper is read, and only what it really states leaves the notes. A note
//! comes back when the text stops saying it. Prose is only read, and only a table that is still as this
//! program wrote it changes.

use super::*;
use pc_core::draft::skeleton::{Para, Skeleton};
use pc_core::table_compliance::{NoteCoverage, NoteFact, NoteKind};

/// The table as laid out in full, and what its notes say that the text could take over.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct NoteState {
    full: Candidate,
    full_latex: String,
    full_chosen: Option<String>,
    facts: Vec<NoteFact>,
    /// The proofs behind the table as it stands in the paper now; empty: every note is at the table.
    #[serde(default)]
    coverage: Vec<NoteCoverage>,
}

static CHOSEN: LazyLock<Mutex<HashMap<(PathBuf, String), NoteState>>> = LazyLock::new(Default::default);

/// Keep the chosen layout whole, so that it can be shortened later and put back.
pub(super) fn remember(paper: &Path, w: &Work, d: &TableDecision) {
    let chosen = d.chosen.as_ref().and_then(|id| w.renders.iter().find(|r| &r.id == id));
    let full = chosen.and_then(|r| w.candidates.iter().find(|c| c.id == r.candidate_id));
    let (Some(full), Some(latex), Ok(mut kept)) = (full, &d.latex, CHOSEN.lock()) else { return };
    let facts = tc::note_facts(&w.source, full);
    let key = (paper.to_path_buf(), d.label.clone());
    if facts.is_empty() {
        kept.remove(&key);
    } else {
        kept.insert(key, NoteState { full: full.clone(), full_latex: latex.clone(), full_chosen: d.chosen.clone(), facts, coverage: vec![] });
    }
}

pub(super) fn remembered(paper: &Path, d: &TableDecision) -> Option<NoteState> {
    let kept = CHOSEN.lock().ok()?;
    kept.get(&(paper.to_path_buf(), d.label.clone())).filter(|n| d.latex.as_deref() == Some(n.full_latex.as_str())).cloned()
}

/// The facts of a stored table, read again from the layout kept whole.
// An older run's facts have other ids and no fields to compose from: nothing would be told or leave.
fn facts_of(draft_dir: &Path, sess: &Session, ws: Option<&Path>, d: &TableDecision, state: &NoteState) -> Option<Vec<NoteFact>> {
    let source = tc::snapshot(confirmed_card(sess)?, &d.label, table_limits(ws), d.type_policy).ok().filter(|s| s.source_hash == d.source_hash)?;
    let mut facts = tc::note_facts(&source, &state.full);
    mark_methods(&mut facts, draft_dir, sess);
    Some(facts)
}

/// Marks the interval notes a general sentence may stand for, by the study's own evidence of its methods.
// Without it `All intervals were …` never removes a note `for rates`, though one method made them all.
fn mark_methods(facts: &mut [NoteFact], draft_dir: &Path, sess: &Session) {
    if let (Some(rc), Some(methods)) = (confirmed_card(sess), super::super::skeleton::reported_methods(draft_dir, sess)) {
        tc::mark_universal_methods(facts, rc, &methods);
    }
}

/// Section 5's record of one table's notes.
pub(super) fn record(source: &TableSnapshot, candidate: &Candidate, measured: Option<&MeasuredLayout>, coverage: &[NoteCoverage]) -> Value {
    let facts = tc::note_facts(source, candidate);
    let body = measured.map(|m| m.body_pt);
    let note = measured.and_then(|m| m.note_pt);
    json!({
        "body_pt": body, "note_pt": note, "difference_pt": body.zip(note).map(|(b, n)| b - n),
        "count": candidate.notes.len(), "lines": measured.and_then(|m| m.note_lines), "superscripts": candidate.notes.iter().map(|n| n.anchors.len()).sum::<usize>(),
        "open": facts.iter().filter(|f| !coverage.iter().any(|c| c.fact_id == f.id)).map(|f| json!({"fact": f.id, "kind": f.kind, "para": f.target_para})).collect::<Vec<_>>(),
        "moved_to_text": coverage.iter().map(|c| json!({"fact": c.fact_id, "paragraph": c.paragraph_id, "matched": c.matched_text})).collect::<Vec<_>>(),
    })
}

// ── what the writer is told ──────────────────────────────

/// The proof that `paragraph` states `fact`, a sentence also counting in the number forms every written
/// paragraph is put into.
// A range with a dash becomes `X to Y` after writing, and the sentence would never be found again.
fn proven(fact: &NoteFact, id: &str, paragraph: &str) -> Option<NoteCoverage> {
    if let Some(found) = tc::verify_note_coverage(fact, id, paragraph) {
        return Some(found);
    }
    if !fact.values.is_empty() {
        return None;
    }
    let formed = NoteFact { full_text: crate::guard::number_forms(&fact.full_text), ..fact.clone() };
    tc::verify_note_coverage(&formed, id, &crate::guard::number_forms(paragraph))?;
    // told in the note's own words, which is what `without_covered_notes` reads again
    let told = tc::verify_note_coverage(fact, id, &fact.full_text)?;
    Some(NoteCoverage { paragraph_hash: content_hash(paragraph.as_bytes()), ..told })
}

/// The words of a description that tell it from another: not those that say how any model was made.
fn key_words(text: &str) -> BTreeSet<String> {
    const PLAIN: [&str; 10] = ["the", "and", "for", "with", "from", "using", "used", "our", "that", "this"];
    const MADE: [&str; 11] = ["model", "network", "classifier", "method", "weight", "pre", "train", "pretrain", "initial", "fine", "tune"];
    tc::canonical_fact_text(text)
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.len() > 2 && !PLAIN.contains(w) && !MADE.iter().any(|m| w.strip_prefix(m).is_some_and(|rest| matches!(rest, "" | "s" | "d" | "ed" | "ing" | "ised" | "ized" | "isation" | "ization"))))
        .map(|w| w.strip_suffix('s').unwrap_or(w).to_string())
        .collect()
}

/// Whether `paragraph` introduces a model's short name in brackets: the words before it hold every key
/// word of its own description and none of another model's.
// `pretraining on X (short name)` never holds the note's sentence word for word, and two such can be swapped.
fn in_brackets(fact: &NoteFact, others: &[NoteFact], paragraph: &str) -> bool {
    if fact.kind != NoteKind::Name || fact.target_para != "models" || fact.subject.is_empty() || tc::contradicts_fact(fact, paragraph) {
        return false;
    }
    let own = key_words(&fact.identity);
    let foreign: BTreeSet<String> = others.iter().filter(|o| o.kind == NoteKind::Name && o.target_para == "models" && o.id != fact.id).flat_map(|o| key_words(&o.identity)).filter(|w| !own.contains(w)).collect();
    let name = tc::canonical_fact_text(&fact.subject);
    // `(Zorp net)`, `(hereafter the Zorp net model)`, `(Zorp net, …`
    let is_name = |inside: &str| {
        let inside = ["hereafter ", "henceforth ", "called ", "termed ", "here "].iter().find_map(|x| inside.strip_prefix(x)).unwrap_or(inside);
        let inside = inside.strip_prefix("the ").unwrap_or(inside);
        inside.strip_prefix(&name).is_some_and(|rest| {
            let rest = [" model", " network", " classifier", " method", " group", " cohort"].iter().find_map(|x| rest.strip_prefix(x)).map_or(rest, |x| x.strip_prefix('s').unwrap_or(x));
            rest.starts_with([')', ',', ';'])
        })
    };
    let text = tc::canonical_fact_text(paragraph);
    text.split(". ").any(|sentence| {
        !sentence.split_whitespace().any(|w| ["not", "no", "never", "neither"].contains(&w.to_lowercase().as_str()))
            && sentence.match_indices('(').any(|(at, _)| {
                // what stands since the bracket before belongs to this one
                let before = sentence[..at].rsplit([')', ';']).next().unwrap_or_default();
                let said = key_words(before);
                is_name(&sentence[at + 1..]) && !own.is_empty() && own.is_subset(&said) && said.is_disjoint(&foreign)
            })
    })
}

/// [`proven`], or a short name of `fact` introduced in brackets among the `others` of its tables.
fn stated(fact: &NoteFact, others: &[NoteFact], id: &str, paragraph: &str) -> Option<NoteCoverage> {
    proven(fact, id, paragraph).or_else(|| {
        if !in_brackets(fact, others, paragraph) {
            return None;
        }
        // told in the note's own words, which is what `without_covered_notes` reads again
        let told = tc::verify_note_coverage(fact, id, &fact.full_text)?;
        Some(NoteCoverage { paragraph_hash: content_hash(paragraph.as_bytes()), ..told })
    })
}

/// Fact groups one paragraph is handed at most; the rest stays in the notes.
// A paragraph made to hold more reads as the notes' list again.
const GROUPS: usize = 4;

/// The words that tell which paragraph's duty a kind of fact belongs to.
const DUTIES: [(&str, &[&str]); 4] = [
    ("statistics", &["statist", "analysis", "interval", "bootstrap", "統計", "區間"]),
    ("models", &["model", "architecture", "network", "baseline", "模型", "架構"]),
    ("evaluation", &["evaluat", "metric", "評估", "指標"]),
    ("endpoint", &["endpoint", "outcome", "reference standard", "annotation", "終點", "參考標準", "標註"]),
];
/// How a paragraph speaks of the study's own models, and of those it is only held against.
const OWN_MODELS: [&str; 4] = ["primary", "main model", "主要", "主模型"];
const COMPARATORS: [&str; 3] = ["secondary", "comparator", "次要"];

/// The paragraphs of the skeleton that may state `fact`, the best first; none: the note stays.
// A paragraph about the measures that mentions a model is no paragraph about the models.
fn paragraphs_for(k: &Skeleton, fact: &NoteFact) -> Vec<String> {
    let words = |duty: &str| DUTIES.iter().find(|d| d.0 == duty).map_or(&[][..], |d| d.1);
    let has = |text: &str, words: &[&str]| words.iter().any(|w| text.contains(w));
    // (claim on the study's own models, fit of the duty, speaks of comparators, paragraph)
    let mut found: Vec<(u8, usize, bool, &Para)> = vec![];
    for section in k.sections.iter().filter(|x| x.role == fact.target_section) {
        for block in &section.blocks {
            let heading = format!("{} {}", block.title, block.heading.as_deref().unwrap_or_default()).to_lowercase();
            for p in block.paras.iter().filter(|p| p.pending.is_empty()) {
                let own = format!("{} {}", p.say, p.points.iter().map(|x| x.text.as_str()).collect::<Vec<_>>().join(" ")).to_lowercase();
                // a result is said where its table is read; a method where the paragraph or its heading is about it
                let score = if fact.target_section == "results" {
                    usize::from(p.floats.iter().any(|f| fact.table_labels.contains(f)))
                } else {
                    let mine = has(&own, words(&fact.target_para));
                    let others = DUTIES.iter().any(|d| d.0 != fact.target_para && has(&own, d.1));
                    if others && !mine { 0 } else { 2 * usize::from(mine) + usize::from(has(&heading, words(&fact.target_para))) }
                };
                if score == 0 {
                    continue;
                }
                let spoken = format!("{own} {}", p.text.to_lowercase());
                let compared = has(&spoken, &COMPARATORS);
                let main = if has(&spoken, &OWN_MODELS) { 1 + u8::from(!compared) } else { 0 };
                found.push((main, score, compared, p));
            }
        }
    }
    let model = fact.kind == NoteKind::Name && fact.target_para == "models";
    // the study's own models stand in several tables, a comparator in the one that compares it
    // A secondary comparator can occur in several tables. An explicit model in a
    // planned point is stronger evidence than how often the short name is printed.
    if model {
        let name = fact.subject.to_ascii_lowercase();
        let key = name.strip_suffix(" baseline").unwrap_or(&name);
        if key.len() >= 3 && key.is_ascii() {
            let exact = |p: &Para| p.points.iter().any(|pt| {
                let text = format!("{} {}", pt.text, pt.detail).to_ascii_lowercase();
                let part = |c: char| c.is_ascii_alphanumeric() || c == '-';
                text.match_indices(key).any(|(i, _)|
                    !text[..i].ends_with(part) && !text[i + key.len()..].starts_with(part))
            });
            let hits: Vec<_> = found.iter().filter(|x| exact(x.3)).collect();
            if hits.len() == 1 { return vec![hits[0].3.id.clone()]; }
        }
    }
    let own_model = model && fact.table_labels.len() > 1;
    if model && !own_model && found.iter().any(|x| x.2) {
        found.retain(|x| x.2);
    }
    // stable: of equals the earlier paragraph
    found.sort_by_key(|x| std::cmp::Reverse((if own_model { x.0 } else { 0 }, x.1)));
    found.into_iter().map(|x| x.3.id.clone()).collect()
}

/// The facts the card's tables hold at their feet. The layouts are the program's own; no model is asked.
async fn table_facts(s: &Shared, c: &Ctx, sess: &Session) -> Vec<NoteFact> {
    let Some(rc) = confirmed_card(sess) else { return vec![] };
    let labels: Vec<String> = rc.cards.iter().map(|x| x.label.clone()).filter(|l| card_table(rc, l)).collect();
    let store = read_store(&c.dir).ok().flatten().map(|x| x.tables).unwrap_or_default();
    // a table already placed tells what it was placed with
    let placed = |l: &String| store.get(l).and_then(|x| x.notes.as_ref().and_then(|n| facts_of(&c.draft_dir, sess, Some(&c.ws), &x.decision, n)));
    let (known, unknown): (Vec<String>, Vec<String>) = labels.into_iter().partition(|l| placed(l).is_some());
    let mut facts: Vec<NoteFact> = known.iter().filter_map(placed).flatten().collect();
    if let Ok(decisions) = lay_out(s, c, sess, &unknown, false).await {
        let mut laid: Vec<NoteFact> = unknown.iter().filter_map(|l| decisions.get(l)).filter_map(|d| remembered(&c.dir, d)).flat_map(|n| n.facts).collect();
        mark_methods(&mut laid, &c.draft_dir, sess);
        facts.extend(laid);
    }
    facts
}

/// Each fact of the tables once, and whether its name is one the paper shares.
fn read_facts(k: &Skeleton, facts: Vec<NoteFact>) -> Vec<NoteFact> {
    let mut facts = read_names(facts);
    let later: Vec<String> = k
        .sections
        .iter()
        .filter(|x| x.role == "results" || x.role == "discussion")
        .flat_map(|x| x.blocks.iter().flat_map(|b| &b.paras))
        .map(|p| format!("{} {} {}", p.say, p.points.iter().map(|x| x.text.as_str()).collect::<Vec<_>>().join(" "), p.text))
        .collect();
    tc::mark_shared_names(&mut facts, &later.join("\n"));
    facts
}

/// A short name the paper shares: it is the writer's from the start and nothing is written again for it
/// after.
fn shared_name(fact: &NoteFact) -> bool {
    fact.kind == NoteKind::Name && fact.shared && !fact.subject.is_empty()
}

/// What the text still has to say for the card's tables after it is written: paragraph id → facts, each
/// once in the paper, only what no paragraph already proves, and no more than [`GROUPS`] a paragraph.
/// Interval facts are one group: a shared method is told once with what each variant applies to.
pub(in crate::draft) async fn facts_for_writing(s: &Shared, c: &Ctx, sess: &Session) -> BTreeMap<String, Vec<NoteFact>> {
    let Some(k) = sess.skeleton.as_ref() else { return BTreeMap::new() };
    let mut facts = read_facts(k, table_facts(s, c, sess).await);
    facts.retain(|f| !shared_name(f));
    allocate(k, facts)
}

/// a name is a model when most tables list it so: heading a column of one, it read as a measure
fn read_names(facts: Vec<NoteFact>) -> Vec<NoteFact> {
    let mut read: BTreeMap<tc::FactId, i32> = BTreeMap::new();
    for fact in facts.iter().filter(|f| f.kind == NoteKind::Name) {
        *read.entry(fact.id).or_default() += if fact.target_para == "models" { 1 } else { -1 };
    }
    let mut facts = tc::merge_facts(facts);
    for fact in facts.iter_mut().filter(|f| f.kind == NoteKind::Name) {
        fact.target_para = if read.get(&fact.id).is_some_and(|n| *n >= 0) { "models" } else { "evaluation" }.into();
    }
    facts
}

/// Which paragraph is handed which of the tables' facts, the facts of the most tables first. A
/// paragraph takes only what its duty is and no more than [`GROUPS`]; what does not fit goes to another
/// paragraph of the same duty or stays under its table.
// Two primary models' names went to the metrics paragraph once the models paragraph held four.
fn allocate(k: &Skeleton, facts: Vec<NoteFact>) -> BTreeMap<String, Vec<NoteFact>> {
    let mut facts = read_names(facts);
    facts.sort_by_key(|f| std::cmp::Reverse(f.table_labels.len()));

    let all = facts.clone();
    let mut out: BTreeMap<String, Vec<NoteFact>> = BTreeMap::new();
    let role = |id: &str| k.section_of(id).map(|s| s.role.clone()).unwrap_or_default();
    for fact in facts {
        // what the natural text already says is not asked for, and takes no room
        if k.paras().any(|p| role(&p.id) == fact.target_section && stated(&fact, &all, &p.id, &p.text).is_some()) {
            continue;
        }
        let room = |id: &String| {
            let taken = out.get(id).map(Vec::as_slice).unwrap_or_default();
            let shared = fact.kind == NoteKind::Interval && taken.iter().any(|f| f.kind == NoteKind::Interval);
            let groups = taken.iter().filter(|f| f.kind != NoteKind::Interval).count() + usize::from(taken.iter().any(|f| f.kind == NoteKind::Interval));
            shared || groups < GROUPS
        };
        if let Some(at) = paragraphs_for(k, &fact).into_iter().find(room) {
            out.entry(at).or_default().push(fact);
        }
    }
    out
}

// ── the names told at first writing ──────────────────────

const NAMES: &str = "table-names.json";

/// Before the Methods are written: each name the paper shares goes to the paragraph that introduces what
/// it stands for, unless a paragraph this job leaves alone already does.
// Results and five tables used two short names the Methods never introduced.
pub(in crate::draft) async fn brief_names(s: &Shared, c: &Ctx, sess: &Session, batch: &[String]) {
    let Some(k) = sess.skeleton.as_ref() else { return };
    let all = read_facts(k, table_facts(s, c, sess).await);
    let mut out: BTreeMap<String, Vec<NoteFact>> = BTreeMap::new();
    for fact in all.iter().filter(|f| shared_name(f)) {
        let told = |p: &Para| k.section_of(&p.id).is_some_and(|x| x.role == fact.target_section) && !batch.contains(&p.id) && stated(fact, &all, &p.id, &p.text).is_some();
        if k.paras().any(told) {
            continue;
        }
        if let Some(at) = paragraphs_for(k, fact).into_iter().next() {
            out.entry(at).or_default().push(fact.clone());
        }
    }
    // Give the initial statistics paragraph the scopes it will have to prove.
    // The final note-removal check still requires independent coverage in the actual text.
    let intervals = all.into_iter().filter(|f| f.kind == NoteKind::Interval && f.values.is_empty()
        && f.target_section == "methods" && !f.identity.is_empty()).collect();
    for (id, facts) in allocate(k, intervals) {
        if batch.contains(&id) { out.entry(id).or_default().extend(facts); }
    }
    let path = c.draft_dir.join(NAMES);
    if out.is_empty() {
        let _ = std::fs::remove_file(path);
    } else if let Err(e) = serde_json::to_string_pretty(&out).map_err(|e| e.to_string()).and_then(|t| pc_core::paper::write_atomic(&path, &t).map_err(|e| e.to_string())) {
        eprintln!("要介紹的短名沒有存下來：{e}");
    }
}

/// The short names paragraph `id` is to introduce.
pub(in crate::draft) fn names_of(draft_dir: &Path, id: &str) -> Vec<NoteFact> {
    let kept: Option<BTreeMap<String, Vec<NoteFact>>> = std::fs::read_to_string(draft_dir.join(NAMES)).ok().and_then(|t| serde_json::from_str(&t).ok());
    kept.and_then(|mut all| all.remove(id)).unwrap_or_default()
}

/// What the writer of that paragraph is told; empty when it introduces none.
pub(in crate::draft) fn name_brief(facts: &[NoteFact]) -> String {
    let (intervals, names): (Vec<_>, Vec<_>) = facts.iter().cloned().partition(|f| f.kind == NoteKind::Interval);
    let mut brief = String::new();
    if !intervals.is_empty() {
        brief += "\nReport the interval method, resampling unit, count and scope together where given. Keep paired differences separate from rates. Do not broaden a method to all outcomes.\n";
        brief += &fact_lines(&intervals);
    }
    if names.is_empty() { return brief; }
    brief + &format!(
        "\nThis paragraph introduces these short names, which the tables and the later sections use. At the first mention of what each stands for, give its description and then the short name in brackets, as in `a network trained on wugs (Zorp net)`. Keep the key words of each description and write each name exactly as given. Two compared side by side may share one sentence, each with its own brackets. Never write `X denotes Y`.\n{}",
        fact_lines(&names)
    )
}

/// The short names `paragraph` does not yet give with their own descriptions.
pub(in crate::draft) fn names_missing(facts: &[NoteFact], paragraph: &str) -> Vec<String> {
    facts.iter().filter(|f| f.kind == NoteKind::Name && stated(f, facts, "", paragraph).is_none()).map(|f| f.subject.clone()).collect()
}

/// A full rewrite to add a short name undid a correction to the strength of a claim.
/// Only insert brackets after a unique, verbatim description in ordinary prose.
pub(in crate::draft) fn add_names(facts: &[NoteFact], text: &str) -> String {
    let mut current = text.to_owned();
    for f in facts {
        let (name, description) = (f.subject.trim(), f.identity.trim());
        if f.kind != NoteKind::Name || f.target_para != "models" || name.is_empty()
            || !name.chars().all(|c| c.is_alphanumeric() || " -.".contains(c))
            || description.is_empty() || description.contains(['{', '}', '\\', '$', '\n'])
            || current.contains(&format!("({name})")) || stated(f, facts, "", &current).is_some() {
            continue;
        }
        let mut hits = current.match_indices(description);
        let Some((start, _)) = hits.next() else { continue };
        let end = start + description.len();
        let before = &current[..start];
        let after = &current[end..];
        if hits.next().is_some() || before.chars().last().is_some_and(|c| !c.is_whitespace())
            || after.starts_with(|c: char| !c.is_whitespace() && !",.;:".contains(c))
            || after.trim_start().starts_with('(') || before.matches('{').count() != before.matches('}').count()
            || before.matches('$').count() % 2 != 0 || before.rsplit_once("\\(").is_some_and(|(_, t)| !t.contains("\\)")) {
            continue;
        }
        let mut candidate = current.clone();
        candidate.insert_str(end, &format!(" ({name})"));
        if stated(f, facts, "", &candidate).is_some() { current = candidate; }
    }
    current
}

/// The facts as lines of data: the writer composes the sentences.
// A sentence handed over whole reads like a note pasted into the Methods.
fn fact_lines(facts: &[NoteFact]) -> String {
    let mut out = String::new();
    let part = |name: &str, x: &str| if x.is_empty() { String::new() } else { format!("{name} = {x}; ") };
    for fact in facts {
        let what = fact.identity.as_str();
        if !fact.values.is_empty() {
            for v in &fact.values {
                let unit = if v.unit.is_empty() || v.raw.ends_with(&v.unit) { String::new() } else { format!(" {}", v.unit) };
                out += &format!("- result: {}{}row = {}; measure = {}; value = {}{unit}\n", part("operating point", &fact.operating_point), part("group", v.group.as_deref().unwrap_or_default()), v.row, v.measure, v.raw);
            }
        } else if fact.kind == NoteKind::Interval {
            let scope = if fact.scope.is_empty() { String::new() } else { format!("; applies to = {}", fact.scope) };
            out += &format!("- interval method: {what}{scope}\n");
        } else {
            let of = match fact.target_para.as_str() {
                "evaluation" => "measure",
                "models" => "model",
                _ => "definition",
            };
            out += &format!("- {of}: {}{}\n", part("name", &fact.subject), if fact.subject.is_empty() { what.to_string() } else { format!("what it is = {what}") });
        }
    }
    out
}

/// What the writer of a paragraph is told when it is to hold `facts` as well as what `clean`, the
/// paragraph as written, already says; `last` is the attempt that did not.
pub(in crate::draft) fn handover_note(clean: &str, facts: &[NoteFact], last: Option<&str>) -> String {
    let mut note = format!(
        "\nThis paragraph is written:\n<<<\n{clean}\n>>>\nWrite it again so that it also says the facts below, which stand under a table now. Keep its sentences and their order and change one only where a fact belongs in it. The facts are data: compose the wording yourself, with shared verbs, lists and appositions, and keep every name, number, sign and condition. Say a shared method once and then what each variant applies to; never join two different methods. Every sentence has a verb. Do not write several \"X is Y\" sentences in a row, and do not add the facts as a list or as sentences at the end.\n{}",
        fact_lines(facts)
    );
    if let Some(last) = last {
        note += &format!("The last attempt left a fact out or said it under another condition:\n<<<\n{last}\n>>>\n");
    }
    note
}

/// More than two "X denotes Y" sentences in a row.
// Nine of them stood in one Methods paragraph.
fn listing(text: &str) -> bool {
    let mut run = 0;
    pc_core::text::sentences(text).iter().any(|x| {
        run = if x.contains(" denotes ") { run + 1 } else { 0 };
        run > 2
    })
}

/// Whether a missing `fact` is worth writing a paragraph again for.
// amend11: a long name that only spells out its label cost a rewrite and a check for nothing.
pub(in crate::draft) fn worth_a_rewrite(fact: &NoteFact) -> bool {
    !(fact.kind == NoteKind::Name && fact.label_covered)
}

/// The facts `now` states that make it worth keeping in place of `clean`, each proven on its own.
/// None: it says nothing new, speaks against one of them or reads as a list, and `clean` stays.
// Three facts written well were thrown away for the fourth.
pub(in crate::draft) fn handover_proved(facts: &[NoteFact], id: &str, clean: &str, now: &str) -> Vec<tc::FactId> {
    if facts.iter().any(|f| tc::contradicts_fact(f, now)) || (listing(now) && !listing(clean)) {
        return vec![];
    }
    facts.iter().filter(|f| stated(f, facts, id, now).is_some()).map(|f| f.id).collect()
}

const FACTS: &str = "table-facts.json";

/// Keep what became of one paragraph's hand-over: which facts the text now states, and why when it was
/// taken back.
pub(in crate::draft) fn record_handover(draft_dir: &Path, id: &str, facts: &[NoteFact], stated: &[tc::FactId], why: Option<&str>) {
    let path = draft_dir.join(FACTS);
    let mut all: BTreeMap<String, Value> = std::fs::read_to_string(&path).ok().and_then(|t| serde_json::from_str(&t).ok()).unwrap_or_default();
    let result = if why.is_some() { "restored" } else if facts.iter().all(|f| stated.contains(&f.id)) { "kept" } else { "partly" };
    all.insert(id.to_string(), json!({"facts": facts.iter().map(|f| json!({"fact": f.id, "kind": f.kind, "tables": f.table_labels, "stated": stated.contains(&f.id)})).collect::<Vec<_>>(), "result": result, "why": why}));
    if let Err(e) = serde_json::to_string_pretty(&all).map_err(|e| e.to_string()).and_then(|t| pc_core::paper::write_atomic(&path, &t).map_err(|e| e.to_string())) {
        eprintln!("表註移交紀錄沒有存下來：{e}");
    }
}

// ── the text as it stands in the paper ───────────────────

/// A prose paragraph of the paper, in its Methods or its Results.
struct Prose {
    id: String,
    section: &'static str,
    text: String,
}

/// The paragraphs of the Methods and the Results: no floats, no comments, nothing a table itself says.
fn prose(paper: &Path) -> Vec<Prose> {
    let mut out = vec![];
    for path in pc_core::open::source_files(paper) {
        let Ok(text) = std::fs::read_to_string(&path) else { continue };
        let bare = without_floats(&uncommented_text(&text));
        let file = path.strip_prefix(paper).unwrap_or(&path).display().to_string();
        let (mut section, mut held) = (None, String::new());
        for line in bare.lines().chain(std::iter::once("")) {
            let head = line.trim_start();
            if head.is_empty() || head.starts_with("\\section") || head.starts_with("\\chapter") || head.starts_with("\\subsection") {
                if let (Some(section), false) = (section, held.trim().is_empty()) {
                    out.push(Prose { id: format!("{file}#{}", out.len()), section, text: held.trim().to_string() });
                }
                held.clear();
                if head.starts_with("\\section") {
                    let title = head.to_lowercase();
                    section = if title.contains("method") || title.contains("material") { Some("methods") } else if title.contains("result") { Some("results") } else { None };
                } else if head.starts_with("\\chapter") {
                    section = None;
                }
            } else {
                held.push_str(line);
                held.push('\n');
            }
        }
    }
    out
}

/// `text` with every table and figure environment left out, so that no note proves itself.
fn without_floats(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    loop {
        let next = ["table", "table*", "sidewaystable", "sidewaystable*", "figure", "figure*"]
            .iter()
            .filter_map(|env| rest.find(&format!("\\begin{{{env}}}")).map(|at| (at, *env)))
            .min();
        let Some((at, env)) = next else { break };
        out.push_str(&rest[..at]);
        out.push_str("\n\n");
        let close = format!("\\end{{{env}}}");
        // a float left open hides the rest: nothing after it can be told to be prose
        rest = rest[at..].find(&close).map_or("", |end| &rest[at + end + close.len()..]);
    }
    out + rest
}

/// `text` without its comments.
pub(super) fn uncommented_text(text: &str) -> String {
    text.lines().map(uncommented).collect::<Vec<_>>().join("\n")
}

fn uncommented(line: &str) -> &str {
    let mut escaped = false;
    for (i, c) in line.char_indices() {
        if c == '%' && !escaped {
            return &line[..i];
        }
        escaped = c == '\\' && !escaped;
    }
    line
}

fn proofs(facts: &[NoteFact], text: &[Prose], kept: &Quotes) -> Vec<NoteCoverage> {
    facts
        .iter()
        .filter_map(|f| {
            let there = || text.iter().filter(|p| p.section == f.target_section);
            there().find_map(|p| stated(f, facts, &p.id, &p.text)).or_else(|| there().find_map(|p| quoted(f, p, kept)))
        })
        .collect()
}

fn same_facts(a: &[NoteCoverage], b: &[NoteCoverage]) -> bool {
    a.iter().map(|c| c.fact_id).collect::<BTreeSet<_>>() == b.iter().map(|c| c.fact_id).collect::<BTreeSet<_>>()
}

/// One table's new print: its LaTeX, the layout's id, its measurement and packages.
struct Shortened {
    latex: String,
    chosen: String,
    measured: MeasuredLayout,
    packages: Vec<String>,
    report: ComplianceReport,
    candidate: Candidate,
}

/// The layout without what `coverage` proves the text to say, set and measured again; none when the
/// proofs take nothing out.
async fn shorten_notes(paper: &Path, ws: Option<&Path>, sess: &Session, d: &TableDecision, state: &NoteState, coverage: &[NoteCoverage]) -> Result<Option<Shortened>, String> {
    let rc = confirmed_card(sess).ok_or("卡片還沒確認")?;
    let source = tc::snapshot(rc, &d.label, table_limits(ws), d.type_policy).map_err(|e| e.to_string())?;
    if source.source_hash != d.source_hash {
        return Err("卡片改過了".into());
    }
    // in this order: proven facts leave, repeats merge, then the print is measured and checked
    let candidate = tc::consolidate_notes(&source, &tc::without_covered_notes(&source, &state.full, coverage));
    if candidate == state.full {
        return Ok(None);
    }
    let t = tools();
    let main = std::fs::read_to_string(pc_core::open::main_file(paper)).map_err(|_| "論文沒有主檔".to_string())?;
    let base = base_table(paper, pc_core::meta::read_meta(paper).journal.as_deref(), &source, &d.label);
    let geometry = DocGeometry::from_main_tex(&main);
    let fit = |m: &MeasuredLayout| (t.fits)(&MeasuredLayout { upright: true, ..m.clone() }, &d.type_policy) && (m.upright || d.type_policy.allow_rotation);
    // every way to set `candidate` that stands, the best first; `like`: only where that layout is set
    let able = async |candidate: &Candidate, like: Option<&RenderCandidate>| -> Result<Vec<(RenderCandidate, MeasuredLayout, ComplianceReport)>, String> {
        let mut renders = (t.render)(candidate, &base, &geometry, &d.type_policy)?;
        // moving a note out never widens the table to the page, turns it or shrinks its type
        renders.retain(|r| like.is_none_or(|x| r.table.env == x.table.env && r.font_pt + 0.05 >= x.font_pt));
        let measured = (t.measure)(paper.to_path_buf(), renders.clone()).await?;
        let mut able: Vec<_> = renders
            .into_iter()
            .filter_map(|r| measured.iter().find(|m| m.id == r.id).map(|m| (r, m.clone())))
            // a table that stands upright is not turned for having shorter notes
            .filter(|(_, m)| fit(m) && (m.upright || d.status != DecisionStatus::Passed))
            .map(|(r, m)| {
                let report = counted(tc::inspect_with(&source, candidate, m.available_pt, &state.facts, coverage), candidate, &m);
                (r, m, report)
            })
            .filter(|x| x.2.failures.is_empty())
            .collect();
        able.sort_by_key(|(r, m, _)| (!m.upright, -(r.font_pt * 100.0) as i64, r.table.env == "table*", -note_size(r), -(r.colsep_pt * 100.0) as i64));
        Ok(able)
    };
    let print = |candidate: Candidate, (r, m, report): (RenderCandidate, MeasuredLayout, ComplianceReport)| -> Result<Shortened, String> {
        let latex = textable::render(&r.table).trim_end().to_string();
        gate(paper, ws, &d.label, &latex)?;
        Ok(Shortened { latex, chosen: r.id, measured: m, packages: r.packages, report, candidate })
    };
    let stands = able(&candidate, None).await?.into_iter().next().ok_or("短的版本放不下或資料核對沒過")?;
    // a unit or a level alone under the table may fit a heading or the caption now that the longer notes
    // left; where neither does, what stands is printed and the hand-over to the text is not undone for it
    let (was, at) = (&stands.0, &stands.1);
    let mut found = vec![];
    for moved in tc::fold_into_heads(&source, &candidate).into_iter().chain(tc::caption_moves(&source, &candidate)) {
        let less = |m: &MeasuredLayout| moved.notes.len() < candidate.notes.len() || m.note_lines.zip(at.note_lines).is_some_and(|(new, old)| new < old);
        let no_smaller = |m: &MeasuredLayout| m.note_pt.zip(at.note_pt).is_none_or(|(new, old)| new + 0.05 >= old);
        let better = able(&moved, Some(was)).await.unwrap_or_default().into_iter().find(|(_, m, _)| m.upright && less(m) && no_smaller(m));
        found.extend(better.map(|x| (moved, x)));
    }
    let worded: Vec<(&TexTable, &RenderCandidate)> = found.iter().filter(|x| x.0.caption != candidate.caption).map(|x| (&base, &x.1.0)).collect();
    let mut holds = captions_hold(paper, &worded).await.into_iter();
    found.retain(|x| x.0.caption == candidate.caption || holds.next() == Some(true));
    // fewest notes, then fewest lines; of equals the heading before the caption
    found.sort_by_key(|(moved, x)| (moved.notes.len(), x.1.note_lines));
    if let Some(printed) = found.into_iter().find_map(|(moved, x)| print(moved, x).ok()) {
        return Ok(Some(printed));
    }
    print(candidate, stands).map(Some)
}

/// Put `latex` where the table stands now, when it still is what was read.
fn replace_table(paper: &Path, label: &str, was: &str, latex: &str) -> Result<(), String> {
    for file in pc_core::open::source_files(paper) {
        let Ok(text) = std::fs::read_to_string(&file) else { continue };
        if text.contains(was) {
            return pc_core::paper::write_atomic(&file, &text.replacen(was, latex, 1)).map_err(|e| e.to_string());
        }
    }
    Err(format!("{label} · 表格剛被改過，這次沒有動它"))
}

/// After writing, and after every correction: read the paper's Methods and Results, and let each table
/// drop from its notes what they now state, or take back what they no longer do. No model call, no
/// change to any prose, and a table edited by hand is left as it is. Returns what to tell the author.
/// The caller holds no lock.
pub(crate) async fn finalize_table_notes(paper: &Path, ws: Option<&Path>) -> Vec<String> {
    static ONE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _one = ONE.lock().await;
    let Ok(Some(store)) = read_store(paper) else { return vec![] };
    let sessions = card_sessions(paper);
    let text = prose(paper);
    let kept_quotes = quotes(paper);
    let mut said = vec![];
    for (label, kept) in &store.tables {
        let (Some(state), true) = (&kept.notes, kept.placed) else { continue };
        let Some(now) = written_table(paper, label) else { continue };
        let d = &kept.decision;
        let (dir, sess) = session_of(&sessions, ws, d);
        let mut state = state.clone();
        if let Some(facts) = facts_of(dir, sess, ws, d, &state) {
            state.facts = facts;
        }
        let state = &state;
        let coverage = proofs(&state.facts, &text, &kept_quotes);
        if Some(content_hash(now.as_bytes())) != kept.rendered_hash {
            if !state.coverage.iter().all(|c| coverage.iter().any(|n| n.fact_id == c.fact_id)) {
                said.push(format!("{label} · Unverified：表改過了，移到內文的表註內文已經找不到，沒有自動改回"));
            }
            continue;
        }
        let mut applied = coverage.clone();
        let new = if same_facts(&coverage, &state.coverage) {
            None
        } else {
            let short = if coverage.is_empty() { Ok(None) } else { shorten_notes(paper, ws, sess, d, state, &coverage).await };
            match short {
                Ok(Some(x)) => Some(x),
                other => {
                    if let Err(why) = other {
                        said.push(format!("{label} · 內文已寫到，但表註這次沒有縮短（{why}）"));
                    }
                    applied = vec![];
                    None
                }
            }
        };
        if same_facts(&applied, &state.coverage) {
            if applied != state.coverage {
                update(paper, label, &kept.rendered_hash, |k| if let Some(n) = k.notes.as_mut() { (n.coverage, n.facts) = (applied, state.facts.clone()) }).await;
            }
            continue;
        }
        let latex = new.as_ref().map_or_else(|| state.full_latex.clone(), |x| x.latex.clone());
        let printed = new.as_ref().map(|x| x.candidate.clone());
        {
            let _g = super::super::LOCK.lock().await;
            if written_table(paper, label).as_deref() != Some(now.as_str()) {
                continue;
            }
            if let Err(e) = replace_table(paper, label, &now, latex.trim()) {
                said.push(e);
                continue;
            }
        }
        if applied.is_empty() {
            said.push(format!("{label} · 內文不再寫到移過去的表註，完整表註放回表下"));
        }
        let hash = written_table(paper, label).map(|t| content_hash(t.as_bytes()));
        if let Some(x) = &new {
            said.extend(pc_core::paper::ensure_packages(paper, &x.packages).err().map(|e| format!("{label} · 表格需要的套件沒有補進主檔：{e}")));
        }
        update(paper, label, &kept.rendered_hash, |k| {
            k.rendered_hash = hash;
            k.decision.latex = Some(latex);
            k.decision.warnings.retain(|w| !quality_lines(label, &k.decision.report).contains(w));
            match new {
                Some(x) => {
                    k.decision.chosen = Some(x.chosen);
                    k.decision.measurements.retain(|m| m.id != x.measured.id);
                    k.decision.measurements.push(x.measured);
                    k.decision.report = x.report;
                }
                None => {
                    k.decision.chosen = k.notes.as_ref().and_then(|n| n.full_chosen.clone());
                    if let (Some(n), Some(rc)) = (&k.notes, confirmed_card(sess)) {
                        if let Ok(source) = tc::snapshot(rc, label, table_limits(ws), k.decision.type_policy) {
                            let width = k.decision.measurements.iter().find(|m| Some(&m.id) == n.full_chosen.as_ref()).map_or(0.0, |m| m.available_pt);
                            k.decision.report = tc::inspect(&source, &n.full, width);
                        }
                    }
                }
            }
            k.decision.warnings.extend(quality_lines(label, &k.decision.report));
            if let Some(n) = k.notes.as_mut() {
                (n.coverage, n.facts) = (applied.clone(), state.facts.clone());
            }
        })
        .await;
        record_again(paper, ws, sess, label, printed.as_ref());
    }
    said
}

/// The session whose card made this decision, and the draft folder it keeps its records in.
fn session_of<'a>(sessions: &'a [(PathBuf, Session)], ws: Option<&Path>, d: &TableDecision) -> (&'a Path, &'a Session) {
    static NONE: LazyLock<Session> = LazyLock::new(Session::default);
    let made = |s: &&(PathBuf, Session)| confirmed_card(&s.1).and_then(|rc| tc::snapshot(rc, &d.label, table_limits(ws), d.type_policy).ok()).is_some_and(|x| x.source_hash == d.source_hash);
    sessions.iter().find(made).map_or((Path::new(""), &*NONE), |x| (x.0.as_path(), &x.1))
}

/// Change one table's stored entry, when nothing else placed it meanwhile.
async fn update(paper: &Path, label: &str, was: &Option<String>, f: impl FnOnce(&mut StoredDecision)) {
    let _g = super::super::LOCK.lock().await;
    let Ok(Some(mut store)) = read_store(paper) else { return };
    let Some(kept) = store.tables.get_mut(label).filter(|k| &k.rendered_hash == was) else { return };
    f(kept);
    if let Ok(text) = serde_json::to_string_pretty(&store) {
        let _ = pc_core::paper::write_atomic(&store_path(paper), &text);
    }
}

/// The notes record of `table-layout.json` follows the table.
fn record_again(paper: &Path, ws: Option<&Path>, sess: &Session, label: &str, printed: Option<&Candidate>) {
    let Ok(Some(store)) = read_store(paper) else { return };
    let (Some(kept), Some(rc)) = (store.tables.get(label), confirmed_card(sess)) else { return };
    let Some(state) = &kept.notes else { return };
    let Ok(source) = tc::snapshot(rc, label, table_limits(ws), kept.decision.type_policy) else { return };
    // the chapter's own record when the card is a chapter's
    let chapters = std::fs::read_dir(ds::draft_dir(paper).join("chapters")).into_iter().flatten().flatten().map(|e| e.path());
    let holds = |d: &PathBuf| std::fs::read_to_string(d.join("table-layout.json")).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()).is_some_and(|v| v["tables"][label].is_object());
    let Some(dir) = std::iter::once(ds::draft_dir(paper)).chain(chapters).find(holds) else { return };
    let path = dir.join("table-layout.json");
    let Some(mut all) = std::fs::read_to_string(&path).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok()) else { return };
    if !all["tables"][label].is_object() {
        return;
    }
    // nothing printed anew means the table stands in full again
    let candidate = printed.unwrap_or(&state.full);
    let measured = kept.decision.measurements.iter().find(|m| Some(&m.id) == kept.decision.chosen.as_ref());
    let mut entry = record(&source, candidate, measured, &state.coverage);
    entry["open"] = json!(state.facts.iter().filter(|f| !state.coverage.iter().any(|c| c.fact_id == f.id)).map(|f| json!({"fact": f.id, "kind": f.kind, "para": f.target_para})).collect::<Vec<_>>());
    all["tables"][label]["notes"] = entry;
    if let Ok(text) = serde_json::to_string_pretty(&all) {
        let _ = pc_core::paper::write_atomic(&path, &text);
    }
}

// ── what a small model quotes ────────────────────────────

const EVIDENCE: &str = "table-evidence.json";
const EVIDENCE_TASK: &str = "pc-table-evidence";
/// Raised with the verifier, so that an answer to an older question is not read as one to this.
const VERIFIER: &str = "1";
// A question a paragraph and four a paper: seven rewrites had moved no note at all.
const QUESTIONS: usize = 4;
// One paragraph and its facts, never a section or a record.
const QUESTION_CHARS: usize = 6_000;
const EVIDENCE_SYSTEM: &str = "You check which facts one paragraph of a paper states. For each fact copy the words of the paragraph that state it, exactly, from at most two adjacent sentences. Never rewrite, join or complete a quote. status: supported when the paragraph states the whole fact, missing when it does not, conflict when it says otherwise, ambiguous when you cannot tell what a method or a number belongs to. scope: the measures or groups it holds for, as the paragraph names them. Answer with the JSON only.";

/// What was quoted of one paragraph for the facts asked about it.
#[derive(serde::Serialize, serde::Deserialize)]
struct Answer {
    paragraph: String,
    facts: Vec<String>,
    evidence: Vec<tc::FactEvidence>,
}

/// By verifier, paragraph and facts asked.
type Quotes = BTreeMap<String, Answer>;

fn quotes(paper: &Path) -> Quotes {
    std::fs::read_to_string(pc_core::paper::app_dir(paper).join(EVIDENCE)).ok().and_then(|t| serde_json::from_str::<Quotes>(&t).ok()).unwrap_or_default().into_iter().filter(|(k, _)| k.starts_with(&format!("{VERIFIER}:"))).collect()
}

/// The proof a kept quote still gives: the program reads it against the paragraph again, no model.
fn quoted(fact: &NoteFact, paragraph: &Prose, kept: &Quotes) -> Option<NoteCoverage> {
    let (hash, id) = (content_hash(paragraph.text.as_bytes()), fact.id.to_string());
    kept.values().filter(|a| a.paragraph == hash).flat_map(|a| &a.evidence).filter(|e| e.fact_id == id).find_map(|e| tc::verify_quoted_evidence(fact, e, &paragraph.id, &paragraph.text).ok())
}

/// The paragraph of the fact's section that uses most of its words, at least two of them.
fn speaks_of(fact: &NoteFact, text: &[Prose]) -> Option<usize> {
    let full = tc::canonical_fact_text(&fact.full_text);
    let words: BTreeSet<&str> = full.split(|c: char| !(c.is_alphanumeric() || c == '%')).filter(|w| w.len() > 3).collect();
    let score = |p: &Prose| {
        let said = tc::canonical_fact_text(&p.text);
        words.iter().filter(|w| said.contains(**w)).count()
    };
    // of equals the earlier paragraph
    text.iter().enumerate().filter(|(_, p)| p.section == fact.target_section).map(|(at, p)| (at, score(p))).filter(|x| x.1 >= 2).max_by_key(|x| (x.1, std::cmp::Reverse(x.0))).map(|x| x.0)
}

fn evidence_schema() -> Value {
    let words = json!({"type": "array", "items": {"type": "string"}});
    let fact = json!({"type": "object", "additionalProperties": false, "required": ["fact_id", "quotes", "scope", "status"], "properties": {"fact_id": {"type": "string"}, "quotes": words, "scope": words, "status": {"type": "string", "enum": ["supported", "missing", "conflict", "ambiguous"]}}});
    json!({"type": "object", "additionalProperties": false, "required": ["facts"], "properties": {"facts": {"type": "array", "items": fact}}})
}

fn parse_evidence(reply: &str) -> Result<Vec<tc::FactEvidence>, String> {
    #[derive(serde::Deserialize)]
    struct Reply {
        facts: Vec<tc::FactEvidence>,
    }
    let json = reply.find('{').zip(reply.rfind('}')).and_then(|(a, b)| reply.get(a..=b)).ok_or("沒有 JSON")?;
    serde_json::from_str::<Reply>(json).map(|x| x.facts).map_err(|e| e.to_string())
}

/// The question about `paragraph` and as many of `facts` as fit; the facts asked. None: none fit.
fn question(paragraph: &str, facts: &[NoteFact]) -> Option<(Prompt, Vec<String>)> {
    let room = QUESTION_CHARS.saturating_sub(EVIDENCE_SYSTEM.chars().count() + evidence_schema().to_string().chars().count());
    let mut user = format!("## Paragraph\n{paragraph}\n\n## Facts\n");
    let mut asked = vec![];
    for f in facts {
        let measures = if f.metrics.is_empty() { String::new() } else { format!("; measures = {}", f.metrics.join(", ")) };
        let line = format!("- fact_id = {}; fact = {}{measures}\n", f.id, f.full_text);
        if user.chars().count() + line.chars().count() > room {
            break;
        }
        user += &line;
        asked.push(f.id.to_string());
    }
    (!asked.is_empty()).then(|| (Prompt { system: EVIDENCE_SYSTEM.into(), user }, asked))
}

/// For the facts of the placed tables that no rule proves, ask once a paragraph what it states, and
/// keep the quotes. [`finalize_table_notes`] reads them again against the paper. Returns what to tell.
pub(crate) async fn ask_evidence(s: &Shared, paper: &Path, ws: Option<&Path>) -> Vec<String> {
    let Ok(Some(store)) = read_store(paper) else { return vec![] };
    let sessions = card_sessions(paper);
    let text = prose(paper);
    let mut kept = quotes(paper);
    let mut open = vec![];
    for table in store.tables.values().filter(|k| k.placed) {
        let Some(state) = &table.notes else { continue };
        let (dir, sess) = session_of(&sessions, ws, &table.decision);
        let facts = facts_of(dir, sess, ws, &table.decision, state).unwrap_or_else(|| state.facts.clone());
        let done = proofs(&facts, &text, &kept);
        open.extend(facts.into_iter().filter(|f| !done.iter().any(|c| c.fact_id == f.id)));
    }
    let mut by_paragraph: BTreeMap<usize, Vec<NoteFact>> = BTreeMap::new();
    for fact in tc::merge_facts(open) {
        let Some(at) = speaks_of(&fact, &text) else { continue };
        let (hash, id) = (content_hash(text[at].text.as_bytes()), fact.id.to_string());
        if !kept.values().any(|a| a.paragraph == hash && a.facts.contains(&id)) {
            by_paragraph.entry(at).or_default().push(fact);
        }
    }
    let mut order: Vec<(usize, Vec<NoteFact>)> = by_paragraph.into_iter().collect();
    order.sort_by_key(|x| std::cmp::Reverse(x.1.len()));
    let (mut said, mut learnt) = (vec![], false);
    for (at, facts) in order.into_iter().take(QUESTIONS) {
        let Some((prompt, asked)) = question(&text[at].text, &facts) else { continue };
        if !s.llm.limit.take_question() {
            said.push("表註核對沒有做完（呼叫次數用完），表註留在表下".to_string());
            break;
        }
        match engine::structured(&engines(s), EVIDENCE_TASK, &prompt, evidence_schema(), None, parse_evidence).await {
            Ok((evidence, _)) => {
                let paragraph = content_hash(text[at].text.as_bytes());
                kept.insert(format!("{VERIFIER}:{paragraph}:{}", content_hash(asked.join(",").as_bytes())), Answer { paragraph, facts: asked, evidence });
                learnt = true;
            }
            Err(e) => said.push(format!("表註核對沒有完成（{}），表註留在表下", e.chars().take(120).collect::<String>())),
        }
    }
    if learnt {
        let path = pc_core::paper::app_dir(paper).join(EVIDENCE);
        if let Err(e) = serde_json::to_string_pretty(&kept).map_err(|e| e.to_string()).and_then(|t| pc_core::paper::write_atomic(&path, &t).map_err(|e| e.to_string())) {
            said.push(format!("表註核對的引文沒有存下來：{e}"));
        }
    }
    said
}

/// The export's own look: a table printed short whose proof the paper no longer holds.
pub(super) fn unproven(paper: &Path) -> Vec<String> {
    let Ok(Some(store)) = read_store(paper) else { return vec![] };
    let (text, kept) = (prose(paper), quotes(paper));
    let lost = |k: &StoredDecision| k.notes.as_ref().is_some_and(|n| k.placed && !n.coverage.is_empty() && !n.coverage.iter().all(|c| proofs(&n.facts, &text, &kept).iter().any(|p| p.fact_id == c.fact_id)));
    store.tables.iter().filter(|(label, k)| lost(k) && written_table(paper, label).is_some()).map(|(label, _)| format!("{label} · 成品檢查 Unverified：移到內文的表註在內文找不到")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use pc_core::table_compliance::NoteValue;

    const RESAMPLED: &str = "95 percent percentile bootstrap with 1000 patient resamples.";

    fn fact(kind: NoteKind, full: &str, values: Vec<NoteValue>) -> NoteFact {
        NoteFact { id: 7, table_labels: vec!["tab:notes".into()], kind, target_section: "methods".into(), target_para: "statistics".into(), full_text: full.into(), short_text: String::new(), source_ids: vec![], required_terms: vec![], values, ..Default::default() }
    }

    fn name(id: u32, text: &str) -> NoteFact {
        NoteFact { id, target_para: "models".into(), ..fact(NoteKind::Name, text, vec![]) }
    }

    fn named(id: u32, para: &str, tables: &[&str]) -> NoteFact {
        NoteFact { id, kind: NoteKind::Name, target_section: "methods".into(), target_para: para.into(), subject: format!("Zorp {id}"), identity: format!("network trained on wugs {id}"), full_text: format!("Zorp {id}, network trained on wugs {id}."), table_labels: tables.iter().map(|t| t.to_string()).collect(), ..Default::default() }
    }

    fn methods_of(paras: &[(&str, &str, &str, &str)]) -> Skeleton {
        use pc_core::draft::skeleton::{Block, Section};
        let blocks = paras.iter().map(|(id, heading, say, text)| Block { id: format!("b-{id}"), title: heading.to_string(), paras: vec![Para { id: id.to_string(), say: say.to_string(), text: text.to_string(), ..Default::default() }], ..Default::default() }).collect();
        Skeleton { sections: vec![Section { id: "s1".into(), title: "Methods".into(), role: "methods".into(), blocks }], ..Default::default() }
    }

    fn ids(out: &BTreeMap<String, Vec<NoteFact>>, para: &str) -> Vec<u32> {
        out.get(para).into_iter().flatten().map(|f| f.id).collect()
    }

    // a model that heads a column in one table read as a measure there, and its name went to the metrics
    #[test]
    fn explicit_comparator_in_a_point_beats_table_frequency_without_partial_matches() {
        let mut k = methods_of(&[("m1", "Models", "主要模型", ""), ("m2", "Models", "次要比較模型", "")]);
        for (id, detail) in [("m1", "使用 Zorp-1234"), ("m2", "比較 Zorp-123。")] {
            k.para_mut(id).unwrap().points.push(pc_core::draft::skeleton::Point { detail: detail.into(), ..Default::default() });
        }
        let f = NoteFact { subject: "Zorp-123 baseline".into(), ..named(1, "models", &["tab:a","tab:b"]) };
        assert_eq!(paragraphs_for(&k, &f), ["m2"]);
        let rates = NoteFact { identity: "Wilson intervals".into(), scope: "rates".into(),
            ..fact(NoteKind::Interval, "Wilson intervals for rates.", vec![]) };
        let brief = name_brief(std::slice::from_ref(&rates));
        assert!(brief.contains("applies to = rates") && !brief.contains("short names"));
        assert!(names_missing(&[rates], "").is_empty());
    }

    #[test]
    fn full_models_paragraph_never_spills_into_evaluation() {
        let k = methods_of(&[
            ("m1", "比較模型", "主要與次要比較模型", "Two primary and five secondary networks were compared."),
            ("m2", "比較模型", "微調訓練設定", "Both primary networks were trained alike."),
            ("e1", "評估指標", "指標定義與模型辨識度", "Models were judged by several measures."),
        ]);
        // the study's own two networks stand in several tables, the comparators in one
        let mut facts: Vec<NoteFact> = (3..8).map(|i| named(i, "models", &["tab:other"])).collect();
        facts.push(named(1, "evaluation", &["tab:main"]));
        for table in ["tab:turned", "tab:cases"] {
            facts.extend([named(1, "models", &[table]), named(2, "models", &[table])]);
        }
        facts.push(named(9, "evaluation", &["tab:other"]));
        let out = allocate(&k, facts);
        assert_eq!(ids(&out, "e1"), [9], "a measure's definition alone: {out:?}");
        assert_eq!(ids(&out, "m2"), [1, 2], "the study's own networks where they are spoken of, apart from the comparators");
        assert_eq!(ids(&out, "m1"), [3, 4, 5, 6], "four a paragraph, and the fifth waits at its table");
        assert_eq!(out.values().map(Vec::len).sum::<usize>(), 7);
    }

    #[test]
    fn a_paragraph_is_kept_for_the_facts_it_states() {
        let said = |id: u32, name: &str, what: &str| NoteFact { id, kind: NoteKind::Name, subject: name.into(), identity: what.into(), full_text: format!("{name}, {what}."), ..Default::default() };
        let facts = [said(1, "Zorp net", "network trained on wugs"), said(2, "Wug net", "network trained on zorps")];
        let clean = "Two networks were compared.";
        assert_eq!(handover_proved(&facts, "m1", clean, "We compared Zorp net, network trained on wugs, with a second one."), [1]);
        assert!(handover_proved(&facts, "m1", clean, clean).is_empty());
        let listed = "Zorp net denotes network trained on wugs. Wug net denotes network trained on zorps. Gizmo denotes a measure.";
        assert!(handover_proved(&facts, "m1", clean, listed).is_empty());
    }

    // a long name that only spells out its label is read from the text as it is, never written in
    #[test]
    fn only_something_new_is_worth_a_rewrite() {
        let spelled = NoteFact { label_covered: true, ..name(1, "Zorp net, network trained on wugs.") };
        assert!(!worth_a_rewrite(&spelled));
        assert!(worth_a_rewrite(&name(2, "Gizmo, share of wugs found.")));
        assert!(worth_a_rewrite(&NoteFact { kind: NoteKind::Interval, label_covered: true, ..spelled }));
    }

    // a paragraph of the same duty takes what the first one has no room for
    #[test]
    fn a_full_paragraph_hands_on_to_one_of_the_same_duty() {
        let k = methods_of(&[("m1", "比較模型", "比較模型", ""), ("m2", "比較模型", "其他模型", ""), ("e1", "評估指標", "指標定義", "")]);
        let out = allocate(&k, (1..7).map(|i| named(i, "models", &["tab:other"])).collect());
        assert_eq!((ids(&out, "m1"), ids(&out, "m2"), ids(&out, "e1")), (vec![1, 2, 3, 4], vec![5, 6], vec![]));
    }

    // two names in one sentence: each stands at its own description, or it is not introduced
    #[test]
    fn a_name_repair_cannot_rewrite_the_claim_or_guess_the_description() {
        let facts = [NoteFact { subject: "Dax net".into(), identity: "model pretrained on public wug scans".into(),
            ..name(1, "Dax net, model pretrained on public wug scans.") }];
        let old = "A model pretrained on public wug scans was intended to isolate the effect at 512 pixels~\\cite{source}.";
        let fixed = add_names(&facts, old);
        assert_eq!(fixed, old.replace("scans", "scans (Dax net)"));
        assert_eq!(add_names(&facts, &fixed), fixed);
        for keep in [format!("{old} {old}"), old.replace("public", "private"), old.replace("A model", "No model"),
            format!("\\textit{{{old}}}"), old.replace("scans", "scans (Other net)")] {
            assert_eq!(add_names(&facts, &keep), keep);
        }
    }

    #[test]
    fn swapped_primary_aliases_fail() {
        let said = |id: u32, name: &str, what: &str| NoteFact { id, kind: NoteKind::Name, target_section: "methods".into(), target_para: "models".into(), subject: name.into(), identity: what.into(), full_text: format!("{name}, {what}."), ..Default::default() };
        let facts = [said(1, "Dax net", "model pretrained on public wug scans"), said(2, "Toma net", "model initialized on GizmoSet")];
        let proved = |text: &str| handover_proved(&facts, "m1", "Two networks were compared.", text);
        assert_eq!(proved("Networks started from pretraining on public wug scans (Dax net) or GizmoSet (Toma net)."), [1, 2]);
        for wrong in [
            "Networks started from pretraining on public wug scans (Toma net) or GizmoSet (Dax net).",
            "Networks started from public wug scans or GizmoSet (Dax net).",
            "No network started from public wug scans (Dax net).",
            "We trained Dax net and Toma net on public wug scans and GizmoSet.",
        ] {
            assert!(proved(wrong).is_empty(), "{wrong}");
        }
    }

    #[test]
    fn writer_gets_facts_not_verbatim_sentences() {
        let told = |id, para: &str, subject: &str, what: &str| NoteFact { subject: subject.into(), identity: what.into(), target_para: para.into(), ..name(id, what) };
        let method = NoteFact { identity: RESAMPLED.trim_end_matches('.').into(), ..fact(NoteKind::Interval, RESAMPLED, vec![]) };
        let rates = NoteFact { identity: "Wilson intervals for rates".into(), scope: "rates".into(), ..fact(NoteKind::Interval, "Wilson intervals for rates.", vec![]) };
        let facts = [told(1, "models", "Zorp", "our proposed fusion network"), told(2, "evaluation", "Zorp score", "a mean of the wug errors"), method, rates];
        let note = handover_note("We compared two networks.", &facts, None);
        assert!(note.contains("<<<\nWe compared two networks.\n>>>"), "{note}");
        for line in ["- model: name = Zorp; what it is = our proposed fusion network\n", "- measure: name = Zorp score; what it is = a mean of the wug errors\n", "- interval method: 95 percent percentile bootstrap with 1000 patient resamples\n", "- interval method: Wilson intervals for rates; applies to = rates\n"] {
            assert!(note.contains(line), "{line}: {note}");
        }
        assert!(!note.contains("word for word") && !note.contains("Zorp is our") && !note.contains("Zorp denotes"), "{note}");
        assert!(handover_note("A.", &facts, Some("B.")).contains("<<<\nB.\n>>>"));
    }

    // a list of names is what the hand-over was taken back for
    #[test]
    fn three_denotes_sentences_in_a_row_are_a_list() {
        assert!(!listing("A denotes one. B denotes two. We tested both. C denotes three."));
        assert!(listing("A denotes one. B denotes two. C denotes three."));
    }

    #[test]
    fn a_percent_written_as_a_sign_after_writing_still_proves_the_sentence() {
        let asked = fact(NoteKind::Interval, RESAMPLED, vec![]);
        let paragraph = "We compared them. 95\\% percentile bootstrap with 1000 patient resamples.";
        let found = proven(&asked, "p", paragraph).unwrap();
        assert!(found.holds(paragraph) && tc::verify_note_coverage(&asked, "p", &found.matched_text).is_some(), "{found:?}");
        for other in ["90\\% percentile bootstrap with 1000 patient resamples.", "Not 95\\% percentile bootstrap with 1000 patient resamples.", "95\\% percentile bootstrap with 2000 patient resamples."] {
            assert!(proven(&asked, "p", other).is_none(), "{other}");
        }
    }
}
