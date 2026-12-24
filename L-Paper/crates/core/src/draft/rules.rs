//! Writing rules as small files ("leaves"), one job each, and the Results prompt built from them.
//!
//! A leaf is `{order, inputs, move, check, avoid}`, one line each. The public neutral ones are in
//! `L-Paper/rules/`; a file at the same path under the workspace's `rules/` folder replaces one.
//! A paragraph's prompt is the root leaf, its own leaf and the inputs that leaf names, nothing else.
//!
//! Also here: the "why did it come out so?" question the author is asked for each main result.

use crate::compose::{json_array, json_object, json_string, Prompt};
use crate::draft::ask::PLAIN;
use crate::draft::card::{self, RecordCard, SourceTable};
use crate::draft::names::Renamer;
use crate::draft::prompts::{json_in, TW};
use crate::draft::skeleton::{Para, Skeleton};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::LazyLock;

pub const WHY_TASK: &str = "pc-draft-why";
pub const SECTION_TASK: &str = "pc-draft-results";
/// Why questions in all, at most: the author stops reading and rejects past a few.
pub const MAX_WHY: usize = 3;
/// What the writer and the checker of reasons are both told: without it a reason that cannot move the number gets offered.
pub(crate) const DEPENDS: &str = "What a measure can depend on: disease frequency changes predictive values and the number of alerts, never sensitivity or specificity; \
a decision threshold changes sensitivity and specificity, never AUROC; calibration, or any rescaling that keeps the order of the scores, never changes AUROC; \
the number of cases changes how wide an interval is, not which way a result goes.";
/// Weaknesses offered as reasons made the author answer "reject"; writer and checker get the same list.
pub(crate) const NOT_A_REASON: &str = "low power or few cases, a single seed, variation between runs, how an epoch, checkpoint or cut-off was picked, \
noise or chance, no outside test, imperfect checking of the reference, findings that cannot be seen on the data used";
/// The option the program adds to every why question.
pub const DESCRIBE_ONLY: &str = "只描述，不解釋";

const SHIPPED: &[(&str, &str)] = &[
    ("root", include_str!("../../../../rules/root.json")),
    ("results/main", include_str!("../../../../rules/results/main.json")),
    ("results/secondary", include_str!("../../../../rules/results/secondary.json")),
    // Written from the whole card and style notes, the Discussion retold the Results and mixed in other matters.
    ("discussion/main", include_str!("../../../../rules/discussion/main.json")),
    ("discussion/comparison", include_str!("../../../../rules/discussion/comparison.json")),
    ("discussion/limitation", include_str!("../../../../rules/discussion/limitation.json")),
    // Sent the whole card and style files, these chapters carried lab words, early results and five matters in a paragraph.
    ("common", include_str!("../../../../rules/common.json")),
    // Without the order the Introduction opens generically and gives results before the Results.
    // Treating every opening as a turn repeatedly forced a percentage and a stock contrast.
    ("introduction/background", include_str!("../../../../rules/introduction/background.json")),
    ("introduction/design", include_str!("../../../../rules/introduction/design.json")),
    // A literature comparison needs an axis of comparison, not another proposal.
    ("related", include_str!("../../../../rules/related.json")),
    ("introduction/turn", include_str!("../../../../rules/introduction/turn.json")),
    ("introduction/origin", include_str!("../../../../rules/introduction/origin.json")),
    // Without a closing thesis with its reason the reader cannot tell what the paper holds.
    ("introduction/aim", include_str!("../../../../rules/introduction/aim.json")),
    // Without them routine steps get reasons and wrap-ups, and the author's own choices get none.
    ("methods/routine", include_str!("../../../../rules/methods/routine.json")),
    ("methods/decision", include_str!("../../../../rules/methods/decision.json")),
    ("methods/evaluation", include_str!("../../../../rules/methods/evaluation.json")),
    // Without it the Conclusion retells the protocol and names no weakness or next step.
    ("conclusion", include_str!("../../../../rules/conclusion.json")),
    // An obligatory suggestion turned inconclusive evidence into advice and obscured the question.
    ("abstract", include_str!("../../../../rules/abstract.json")),
];

/// What a leaf may ask to be given.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Input {
    Card,
    Reason,
    Neighbours,
    Definitions,
    Limits,
    // A Discussion leaf: the claims it interprets, its references, the card's disclosures, the message.
    Results,
    Cites,
    Disclosures,
    Takeaway,
    // The other chapters: record sentences shared out to it, one line per written claim, the thesis.
    Record,
    Claims,
    Thesis,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Leaf {
    pub order: String,
    pub inputs: Vec<Input>,
    #[serde(rename = "move")]
    pub how: String,
    pub check: String,
    pub avoid: String,
}

/// How firmly the author stands behind a reason.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum Basis {
    Data,
    Conjecture,
    /// Describe only.
    #[default]
    None,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct Reason {
    #[serde(default)]
    pub text: String,
    #[serde(default)]
    pub basis: Basis,
}

/// The leaf at `path` (`root`, `results/main`): the workspace's file, else the shipped one.
pub fn leaf(workspace: &Path, path: &str) -> Result<Leaf, String> {
    let own = workspace.join("rules").join(format!("{path}.json"));
    let text = match std::fs::read_to_string(&own) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => SHIPPED.iter().find(|s| s.0 == path).map(|s| s.1.to_string()).ok_or_else(|| format!("沒有這份寫作規則：{path}"))?,
        Err(e) => return Err(format!("讀不到寫作規則 {path}：{e}")),
    };
    let mut parsed: Leaf = serde_json::from_str(&text).map_err(|e| format!("寫作規則 {path}.json 看不懂：{e}"))?;
    // Older workspaces ordered a cause even after the author chose description only.
    if matches!(path, "results/main" | "discussion/main") {
        parsed.order = parsed.order.replace("then why it came out so", "then a reason only when supplied");
        parsed.how = parsed.how.replace("Explain with a cause specific to this task.",
            "Interpret the comparison and uncertainty. Explain a cause only when supplied, at the stated strength.");
        if path == "discussion/main" {
            parsed.how = parsed.how.replace("Explain the result by the author's reason, a cause specific to this task, tied to how images are read if it comes from that.",
                "Explain what the comparison establishes. Give a reason only when supplied, keeping conjectures tentative.");
        }
    }
    Ok(parsed)
}

/// The leaf of a Results paragraph kind.
pub fn results_leaf(kind: &str) -> &'static str {
    if is_main(kind) { "results/main" } else { "results/secondary" }
}

pub fn is_main(kind: &str) -> bool {
    kind.trim().eq_ignore_ascii_case("Results key result")
}

/// The leaf of a Discussion paragraph, by its kind and its block's heading.
pub fn discussion_leaf(kind: &str, heading: &str) -> &'static str {
    let kind = kind.to_lowercase();
    if kind.contains("limitation") || heading.to_lowercase().contains("limitation") {
        "discussion/limitation"
    } else if kind.contains("comparison") {
        "discussion/comparison"
    } else {
        "discussion/main"
    }
}

/// Everything a leaf may ask for, gathered for one paragraph.
#[derive(Debug, Clone, Default)]
pub struct Inputs {
    pub id: String,
    /// The paragraph itself: its one line, its points, what it must `\ref` and cite.
    pub say: String,
    pub points: Vec<String>,
    pub floats: Vec<String>,
    pub cites: Vec<String>,
    pub card: String,
    pub reason: Option<Reason>,
    pub before: String,
    pub after: String,
    pub definitions: Vec<String>,
    pub limits: Vec<String>,
    /// Words asked for, the same range the check uses.
    pub length: (usize, usize),
    /// The chapter; empty: Results.
    pub section: &'static str,
    /// The record sentences and definitions of this paragraph alone.
    pub record: Vec<String>,
    /// The other Methods paragraphs' sentences, to read but not to write.
    pub around: Vec<String>,
    /// One line per claim of the written paper.
    pub claims: Vec<String>,
    pub thesis: String,
    /// The Results claims it interprets, one line each, with the author's reason for that result.
    pub results: Vec<(String, Option<Reason>)>,
    /// `\cite{key}: title (year); note`, one per citation of the paragraph.
    pub refs: Vec<String>,
    pub disclosures: Vec<String>,
    pub takeaway: String,
}

/// The words a Results paragraph is asked for when the workspace sets none.
// The asked length is the checked one: two ranges in one prompt made half the replies full rewrites.
pub const LENGTH: (usize, usize) = (75, 115);

// A sentence count is kept where a word count alone is overrun.
fn length_line((lo, hi): (usize, usize)) -> String {
    format!("Length: 4 to 5 sentences, {lo} to {hi} words.\n")
}

impl Inputs {
    /// The same inputs under the paper's plain names.
    pub fn renamed(mut self, r: &Renamer) -> Inputs {
        let all = [&mut self.say, &mut self.card, &mut self.before, &mut self.after];
        let lists = self.points.iter_mut().chain(&mut self.definitions).chain(&mut self.limits).chain(self.reason.iter_mut().map(|x| &mut x.text));
        // result and claim lines come from the written text or the renamed card: renamed twice, a name broke
        let reasons = self.results.iter_mut().flat_map(|(_, why)| why.iter_mut().map(|x| &mut x.text));
        let own = reasons.chain(&mut self.disclosures).chain(&mut self.record).chain([&mut self.takeaway, &mut self.thesis]);
        all.into_iter().chain(lists).chain(own).for_each(|x| *x = r.text(x));
        self
    }
}

/// Numbers that tell one finding from another: a decimal, or a count of 100 and more that is no
/// year and no rate base.
fn telling(text: &str) -> BTreeSet<String> {
    numbers(text).into_iter().filter(|n| n.contains('.') || n.parse::<u64>().is_ok_and(|v| v >= 100 && v != 1000 && !(1900..2100).contains(&v))).collect()
}

/// Which finding sentences each Results paragraph writes (by paragraph id, one string per record
/// entry), and those no paragraph takes. `paras` in paper order. A sentence goes to the one
/// paragraph whose points name most of its numbers, then most of its words; one that names none
/// stays with the sentence beside it in the same entry.
// Without it a table paragraph lost the results its points name, and a number landed in the wrong one.
pub fn share_findings(rc: &RecordCard, paras: &[&Para]) -> (BTreeMap<String, Vec<String>>, Vec<String>) {
    let about: Vec<(BTreeSet<String>, BTreeSet<String>)> = paras
        .iter()
        .map(|p| {
            let points: String = p.points.iter().map(|x| format!("{} {}\n", x.text, x.detail)).collect();
            let claims: String = rc.cards.iter().filter(|c| p.floats.iter().any(|f| *f == c.label || c.replaces.contains(f))).map(|c| format!("{}\n", c.claim)).collect();
            let words = terms(&format!("{} {points} {} {claims}", p.say, p.keywords.join(" ")));
            (telling(&format!("{} {points}", p.say)), words)
        })
        .collect();
    // (numbers shared, words shared) and the paragraph; the earlier one wins a tie
    let best = |text: &str| {
        let (n, w) = (telling(text), terms(text));
        about.iter().enumerate().map(|(k, a)| ((a.0.intersection(&n).count(), a.1.intersection(&w).count()), std::cmp::Reverse(k))).max().map(|(s, k)| (s, k.0))
    };
    let (mut out, mut left) = (BTreeMap::<String, Vec<String>>::new(), vec![]);
    for e in rc.entries.iter().filter(|e| e.kind == "finding") {
        if !e.paras.is_empty() {
            for p in paras.iter().filter(|p| e.paras.contains(&p.id)) {
                out.entry(p.id.clone()).or_default().push(e.text.trim().to_string());
            }
            continue;
        }
        let sentences = crate::text::sentences(&e.text);
        // one number counts when some words agree too, or no other paragraph names it
        let only = |x: &str, k: usize| telling(x).iter().any(|n| about[k].0.contains(n) && about.iter().filter(|a| a.0.contains(n)).count() == 1);
        let mut at: Vec<Option<usize>> = sentences.iter().map(|x| best(x).filter(|(s, k)| s.0 >= 2 || (s.0 == 1 && (s.1 >= 2 || only(x, *k)))).map(|(_, k)| k)).collect();
        if at.iter().all(Option::is_none) {
            // no number in common anywhere: the entry as a whole, by its words
            if let Some((_, k)) = best(&e.text).filter(|(s, _)| s.1 >= 4) {
                at.iter_mut().for_each(|x| *x = Some(k));
            }
        }
        for i in 1..at.len() {
            at[i] = at[i].or(at[i - 1]);
        }
        for i in (0..at.len().saturating_sub(1)).rev() {
            at[i] = at[i].or(at[i + 1]);
        }
        let mut mine = BTreeMap::<usize, Vec<&str>>::new();
        for (s, k) in sentences.iter().zip(&at) {
            match k {
                Some(k) => mine.entry(*k).or_default().push(s.trim()),
                None => left.push(s.trim().to_string()),
            }
        }
        for (k, s) in mine {
            out.entry(paras[k].id.clone()).or_default().push(s.join(" "));
        }
    }
    (out, left)
}

/// `0.76 [0.72, 0.80]` → `0.76 (0.72 to 0.80)`: the one form an interval is written in.
pub(crate) fn intervals_as_to(text: &str) -> String {
    static PAIR: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\[\s*([+\-−]?[0-9.]+%?)\s*,\s*([+\-−]?[0-9.]+%?)\s*\]").expect("pattern"));
    PAIR.replace_all(text, "($1 to $2)").into_owned()
}

/// Distinct words of five letters and more.
fn terms(text: &str) -> BTreeSet<String> {
    text.to_lowercase().split(|c: char| !c.is_ascii_alphanumeric()).filter(|w| w.len() >= 5).map(str::to_string).collect()
}

/// The entries of `kind` that share most words with `about`, best first, `least` words at least.
fn named<'a>(rc: &'a RecordCard, kind: &str, about: &BTreeSet<String>, least: usize, most: usize) -> Vec<&'a str> {
    let mut hits: Vec<(usize, usize, &str)> = rc
        .entries
        .iter()
        .enumerate()
        .filter(|(_, e)| e.kind == kind)
        .map(|(k, e)| (terms(&e.text).intersection(about).count(), k, e.text.trim()))
        .filter(|h| h.0 >= least)
        .collect();
    hits.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    hits.into_iter().take(most).map(|h| h.2).collect()
}

/// Format a skeleton point with both its headline (`text`) and its expanded `detail`.
// Without including `detail`, multi-item details in skeleton points are never sent to the writer and get dropped.
fn point_line(p: &crate::draft::skeleton::Point) -> String {
    let (t, d) = (p.text.trim(), p.detail.trim());
    if d.is_empty() {
        t.to_string()
    } else if t.is_empty() {
        d.to_string()
    } else {
        format!("{t}: {d}")
    }
}

/// The inputs of paragraph `p` from the confirmed card; `findings` is its share
/// ([`share_findings`]), `before` / `after` are the one-line claims of the paragraphs around it.
pub fn gather(rc: &RecordCard, tables: &[SourceTable], records_text: &str, p: &Para, findings: &[String], before: &str, after: &str) -> Inputs {
    let own: Vec<_> = rc.cards.iter().filter(|c| p.floats.iter().any(|f| *f == c.label || c.replaces.contains(f))).collect();
    let mut shown = String::new();
    let mut about = format!("{} {}", p.say, p.points.iter().map(|x| x.text.as_str()).collect::<Vec<_>>().join(" "));
    for c in &own {
        shown += &format!("\\ref{{{}}} ({}): {}\nQuestion: {}\n", c.label, c.kind, c.caption, c.question);
        let m = &c.measure;
        if !m.name.is_empty() {
            shown += &format!("Measure: {}; {}; better: {}; interval: {}; difference: {}\n", m.name, m.meaning, m.better, m.interval, m.delta);
        }
        shown += &format!("Claim: {}\nExceptions: {}\nHow to read: {}\n", c.claim, c.exceptions, c.reading);
        if let Ok(grid) = card::resolve(c, tables, records_text) {
            shown += &intervals_as_to(&card::grid_text(c, &grid));
        }
        about += &format!(" {} {} {}", c.caption, c.claim, m.name);
    }
    let about = terms(&about);
    for f in findings {
        shown += &format!("Record finding: {f}\n");
    }
    let mut definitions = named(rc, "population", &about, 3, 1);
    definitions.extend(named(rc, "metric", &about, 3, 1));
    Inputs {
        id: p.id.clone(),
        say: p.say.clone(),
        points: p.points.iter().map(point_line).collect(),
        floats: p.floats.clone(),
        cites: p.cites.clone(),
        card: shown,
        reason: p.result_reason.clone(),
        before: before.to_string(),
        after: after.to_string(),
        definitions: definitions.into_iter().map(str::to_string).collect(),
        limits: rc.entries.iter().filter(|e| e.kind == "limit").map(|e| e.text.trim().to_string()).collect(),
        length: LENGTH,
        ..Default::default()
    }
}

/// A line called back elsewhere cites nothing again: marks in parentheses and citations go, a mark
/// the sentence speaks of becomes "the table" or "the figure".
// Cut out bare, "In Table 2, neither" read "Inneither".
fn unmarked(text: &str) -> String {
    static ASIDE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s*\((?:(?:Table|Fig\.)~\\ref\{[^}]*\}(?:,| and)?\s*)+\)|~?\\cite\{[^}]*\}").expect("pattern"));
    static BARE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(Table|Fig\.)~\\ref\{[^}]*\}(?:(?:,| and)?\s*(?:Table|Fig\.)~\\ref\{[^}]*\})*").expect("pattern"));
    let text = ASIDE.replace_all(text, "");
    BARE.replace_all(&text, |m: &regex::Captures| if &m[1] == "Table" { "the table" } else { "the figure" }).into_owned()
}

static DECIMAL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\d\.\d|\d\\?%").expect("pattern"));

/// Sentences, one that speaks of the one before ("Before fine-tuning, that model…") kept with it.
// Taken alone, one half of a before and after pair was set against another model's value.
fn units(text: &str) -> Vec<String> {
    static BACK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)^(?:before|after|by comparison|in comparison|in contrast|conversely|instead|the same|its|their|these|this|that|both|the latter|the former)\b|\b(?:that|this|the same) (?:model|group|cohort|measure|value)\b").expect("pattern"));
    let mut out: Vec<String> = vec![];
    for s in crate::text::sentences(text) {
        match out.last_mut() {
            Some(last) if BACK.is_match(s.trim()) => *last = format!("{last} {}", s.trim()),
            _ => out.push(s.trim().to_string()),
        }
    }
    out
}

fn tidy(line: &str) -> String {
    intervals_as_to(&unmarked(line).split_whitespace().collect::<Vec<_>>().join(" "))
}

/// The line of the Results paragraph `r`: whole sentences only, its finding and the first ones that
/// hold its numbers, both sides of a pair. Its written text is in the paper's words already; before
/// that, the card's claim and the record's sentences.
fn claim_line(rc: &RecordCard, r: &Para, findings: &[String]) -> String {
    let (mut all, numbers) = if r.text.trim().is_empty() {
        (vec![card_claim(rc, r)], findings.iter().flat_map(|x| units(x)).collect())
    } else {
        let mut all = units(&r.text);
        let rest = all.split_off(all.len().min(1));
        (all, rest)
    };
    if !all.iter().any(|x| DECIMAL.is_match(x)) {
        all.extend(numbers.into_iter().find(|x: &String| DECIMAL.is_match(x)));
    }
    tidy(&all.join(" "))
}

fn card_claim(rc: &RecordCard, r: &Para) -> String {
    let claim = rc.cards.iter().find(|c| r.floats.iter().any(|f| *f == c.label || c.replaces.contains(f))).map(|c| c.claim.trim().to_string());
    claim.filter(|x| !x.is_empty()).unwrap_or_else(|| r.say.clone())
}

/// The claim of `r` in words, for where its numbers are not called back: a whole sentence that has
/// none. A sentence is never cut down to fit.
// Given whole Results sentences, parallel paragraphs copied the same pair of numbers twice over.
fn in_words(rc: &RecordCard, r: &Para) -> String {
    let written = units(&r.text).into_iter().next().into_iter();
    let found = written.chain([card_claim(rc, r)]).find(|x| !x.is_empty() && !DECIMAL.is_match(x));
    tidy(&found.unwrap_or_else(|| r.say.clone()))
}

/// British (true) or American spelling: what the journal's profile names, else the card's own.
pub fn spelling(journal: &str, rc: &RecordCard) -> Option<bool> {
    static NAMED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(British|American) (?:English|spelling)").expect("pattern"));
    if let Some(m) = NAMED.captures(journal) {
        return Some(m[1].eq_ignore_ascii_case("british"));
    }
    let text: String = rc.entries.iter().map(|e| e.text.as_str()).chain(rc.cards.iter().flat_map(|c| [c.caption.as_str(), c.claim.as_str()])).collect::<Vec<_>>().join(" ");
    // words the other choice would change; -ise and -ize verbs only when nothing else tells (British writes both)
    let count = |british, verbs| text.split(|c: char| !c.is_ascii_alphabetic()).filter(|w| other_spelling(w, british).is_some() && is_verb(w) == verbs).count();
    [false, true].into_iter().map(|verbs| (count(false, verbs), count(true, verbs))).find(|(b, a)| b != a).map(|(b, a)| b > a)
}

pub fn spelling_line(british: bool) -> &'static str {
    if british { "Use British spelling throughout (haemorrhage, tumour, randomised).\n" } else { "Use American spelling throughout (hemorrhage, tumor, randomized).\n" }
}

fn is_verb(word: &str) -> bool {
    let w = word.to_ascii_lowercase();
    ["is", "iz", "ys", "yz"].iter().any(|x| w.contains(&format!("{x}e")) || w.contains(&format!("{x}ing")) || w.contains(&format!("{x}ation")))
}

/// `word` in the asked spelling, when it is written in the other one.
fn other_spelling(word: &str, british: bool) -> Option<String> {
    // (British, American); true: only with a verb ending, so "organism" and "analyses" stay
    const PAIRS: &[(&str, &str, bool)] = &[
        ("haemo", "hemo", false), ("haemat", "hemat", false), ("oedema", "edema", false), ("anaemi", "anemi", false), ("ischaemi", "ischemi", false),
        ("paediatric", "pediatric", false), ("aetiolog", "etiolog", false), ("orthopaedic", "orthopedic", false), ("tumour", "tumor", false), ("colour", "color", false),
        ("behaviour", "behavior", false), ("centre", "center", false), ("modell", "model", true), ("labell", "label", true),
        ("analys", "analyz", true), ("randomis", "randomiz", true), ("normalis", "normaliz", true), ("generalis", "generaliz", true),
        ("localis", "localiz", true), ("optimis", "optimiz", true), ("standardis", "standardiz", true), ("initialis", "initializ", true),
        ("organis", "organiz", true), ("characteris", "characteriz", true),
    ];
    let low = word.to_ascii_lowercase();
    let at = if low.starts_with("pneumo") && low.len() > 9 { "pneumo".len() } else { 0 };
    let (from, to, verb) = PAIRS.iter().map(|p| if british { (p.1, p.0, p.2) } else { (p.0, p.1, p.2) }).find(|p| low[at..].starts_with(p.0))?;
    let rest = &low[at + from.len()..];
    // "analyses" is the plural in both, "model" alone too
    let ending = ["e", "ed", "ing", "ation", "ations", "er", "ers", "able", "ability"].contains(&rest) && !(from.ends_with("el") && rest.starts_with('a'));
    if (verb && !ending) || (british && low[at..].starts_with(to)) {
        return None;
    }
    let new = format!("{}{to}{rest}", &low[..at]);
    Some(if word.starts_with(|c: char| c.is_ascii_uppercase()) { new[..1].to_ascii_uppercase() + &new[1..] } else { new })
}

/// One spelling after writing. Left alone: citations, references, maths, quoted words, and a
/// capitalised word inside a sentence (part of a name or title).
// Without it one paper wrote a finding both ways.
pub fn unify_spelling(text: &str, british: bool) -> String {
    static PART: LazyLock<Regex> = LazyLock::new(|| Regex::new(r#"(\\(?:cite\w*|ref|eqref|label|url|href)\*?(?:\[[^\]]*\])*\{[^}]*\}|\$[^$]*\$|``[^']*''|"[^"]*"|“[^”]*”)|([A-Za-z]+)"#).expect("pattern"));
    PART.replace_all(text, |m: &regex::Captures| {
        let Some(word) = m.get(2) else { return m[0].to_string() };
        let before = text[..word.start()].trim_end();
        let opens = before.is_empty() || before.ends_with(['.', '?', '!', ':', '{']) || text[..word.start()].ends_with('\n');
        let name = word.as_str().starts_with(|c: char| c.is_ascii_uppercase()) && !opens;
        other_spelling(word.as_str(), british).filter(|_| !name).unwrap_or_else(|| word.as_str().to_string())
    })
    .into_owned()
}

/// The paragraphs of one chapter, in paper order.
fn chapter<'a>(k: &'a Skeleton, role: &'a str) -> impl Iterator<Item = &'a Para> {
    k.sections.iter().filter(move |x| x.role == role).flat_map(|x| &x.blocks).flat_map(|b| &b.paras)
}

/// Extract concrete numeric and distinctive ASCII technical anchors from a skeleton point.
fn point_anchors(text: &str) -> Vec<String> {
    const STOP: &[&str] = &[
        "with", "from", "that", "this", "into", "over", "under", "between", "using", "used",
        "based", "model", "models", "method", "methods", "data", "result", "results", "study",
        "paper", "table", "figure", "section", "paragraph", "analysis", "comparison",
    ];
    let mut out = Vec::new();
    for raw in text.split(|c: char| !c.is_ascii_alphanumeric() && c != '.' && c != '%') {
        let tok = raw.trim_matches('.');
        if tok.is_empty() {
            continue;
        }
        let has_digit = tok.chars().any(|c| c.is_ascii_digit());
        let low = tok.to_ascii_lowercase();
        if (has_digit && tok.len() >= 2) || (tok.len() >= 4 && !STOP.contains(&low.as_str())) {
            if !out.contains(&low) {
                out.push(low);
            }
        }
    }
    out
}

/// Deterministic post-draft point coverage check for all chapters: flags any skeleton point whose
/// anchored float label is unreferenced in `text`, or whose concrete numbers/ASCII technical terms
/// are all absent from `text`.
// Without this check, dropped skeleton points go unnoticed in every chapter after drafting.
pub fn uncovered_points(points: &[crate::draft::skeleton::Point], text: &str) -> Vec<String> {
    let plain = crate::text::strip_latex(text).to_ascii_lowercase();
    let mut missing = Vec::new();
    for pt in points {
        let float_missing = pt.floats.iter().any(|lbl| {
            !text.contains(&format!("\\ref{{{lbl}}}")) && !text.contains(&format!("\\eqref{{{lbl}}}"))
        });
        if float_missing {
            missing.push(pt.text.clone());
            continue;
        }
        let anchors = point_anchors(&format!("{} {}", pt.text, pt.detail));
        if !anchors.is_empty() && !anchors.iter().any(|a| plain.contains(a.as_str())) {
            missing.push(pt.text.clone());
        }
    }
    missing
}

/// Methods paragraphs or individual points that received no matching record sentences from
/// [`share_methods`]. Returns `(para_id, label)` pairs so partial coverage in multi-point
/// paragraphs is also surfaced.
// Without per-point checking, a 2-point paragraph where the record only covers 1 point silently drops the other.
pub fn methods_uncovered_points(card: &RecordCard, paras: &[(&Para, &str)]) -> Vec<(String, String)> {
    let (assigned, _) = share_methods(card, paras);
    let mut out = Vec::new();
    for (p, _) in paras {
        if p.points.is_empty() && p.say.trim().is_empty() {
            continue;
        }
        let Some(lines) = assigned.get(&p.id).filter(|v| !v.is_empty()) else {
            out.push((p.id.clone(), String::new()));
            continue;
        };
        let joined = lines.join(" ").to_ascii_lowercase();
        for pt in &p.points {
            let anchors = point_anchors(&format!("{} {}", pt.text, pt.detail));
            if !anchors.is_empty() && !anchors.iter().any(|a| joined.contains(a.as_str())) {
                out.push((p.id.clone(), pt.text.clone()));
            }
        }
    }
    out
}

/// Methods paragraphs that have skeleton points or a `say` line yet received no record sentences
/// from [`share_methods`]. Without this check, a paragraph with unmatched points is drafted with
/// no dedicated record facts and silently drops its planned content.
pub fn methods_without_record(card: &RecordCard, paras: &[(&Para, &str)]) -> Vec<String> {
    let (assigned, _) = share_methods(card, paras);
    paras
        .iter()
        .filter(|(p, _)| (!p.points.is_empty() || !p.say.trim().is_empty()) && assigned.get(&p.id).is_none_or(Vec::is_empty))
        .map(|(p, _)| p.id.clone())
        .collect()
}

/// The leaf of an Introduction, Methods or Conclusion paragraph by its chapter, kind, block
/// heading and whether it closes the chapter. None: another chapter.
pub fn chapter_leaf(role: &str, kind: &str, heading: &str, last: bool) -> Option<&'static str> {
    let (kind, heading) = (kind.to_lowercase(), heading.to_lowercase());
    Some(match role {
        "introduction" if last => "introduction/aim",
        "related" => "related",
        "introduction" if kind.contains("comparison") || kind.contains("related") => "related",
        "introduction" if kind.contains("origin") => "introduction/origin",
        "introduction" if kind.contains("design") => "introduction/design",
        "introduction" if kind.contains("turn") || kind.contains("gap") => "introduction/turn",
        "introduction" => "introduction/background",
        "methods" if kind.contains("decision") || kind.contains("insight") => "methods/decision",
        "methods" if ["statist", "evaluat", "metric", "analysis"].iter().any(|w| heading.contains(w)) => "methods/evaluation",
        "methods" => "methods/routine",
        "conclusion" => "conclusion",
        _ => return None,
    })
}

/// A record sentence as the text may use it: lab labels and run details cut out. None: the whole
/// sentence is procedure that does not change how a reader judges the results.
static CUT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i),?\s*with (?:an? )?(?:unchanged )?cryptographic hash(?:es)?|,?\s*with an unchanged hash|,?\s*(?:and |using )?(?:with )?(?:a )?(?:fixed )?(?:random )?seed(?: value)?(?: of)? \d+|\bStage [A-Z]\b ?").expect("pattern"));

// Hashes, seed values, file checks and contacts were written into the paper as if they were findings.
pub fn reader_fact(sentence: &str) -> Option<String> {
    static DROP: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)technical contacts?|self-test|checksum|sha-?256").expect("pattern"));
    (!DROP.is_match(sentence)).then(|| CUT.replace_all(sentence, "").trim().to_string())
}

/// What of a record entry the text may use, and what stays for the warnings. A protocol deviation
/// is one sentence: what deviated and, only if the record says so, that it changed nothing.
// Given the whole note, Methods told the lab diary: logs, scripts and who looked at what.
fn kept_and_left(e: &card::Entry) -> (Vec<String>, Vec<String>) {
    static DATE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i),? on (?:(?:January|February|March|April|May|June|July|August|September|October|November|December) \d{1,2},? \d{4}|\d{4}-\d{2}-\d{2})").expect("pattern"));
    static UNCHANGED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\bno (?:analytic\w* (?:choices?|decisions?)|impact|change|effect)\b[^.;]*").expect("pattern"));
    let sentences: Vec<String> = crate::text::sentences(&e.text).iter().map(|s| s.trim().to_string()).collect();
    let what = sentences.iter().position(|s| e.kind == "disclosure" && s.to_lowercase().contains("deviation"));
    let (mut kept, mut left) = (vec![], vec![]);
    if let Some(at) = what {
        let mut one = DATE.replace_all(&sentences[at], "").into_owned();
        left.extend(DATE.find(&sentences[at]).map(|m| m.as_str().trim_start_matches([',', ' ']).to_string()));
        if let Some(m) = sentences.iter().find_map(|s| UNCHANGED.find(s)).filter(|_| !UNCHANGED.is_match(&one)) {
            one = format!("{}, with {}.", one.trim_end_matches('.'), m.as_str().replacen("No ", "no ", 1));
        }
        kept.push(one);
        left.extend(sentences.iter().enumerate().filter(|x| x.0 != at).map(|x| x.1.clone()));
    } else {
        for s in &sentences {
            match reader_fact(s) {
                None => left.push(s.clone()),
                Some(x) => {
                    left.extend(CUT.find_iter(s).map(|m| m.as_str().trim_matches([',', ' ']).to_string()).filter(|x| !x.starts_with("Stage")));
                    kept.push(x);
                }
            }
        }
    }
    (kept, left)
}

/// A direct evidence link must not reintroduce excluded record text or repeat
/// methods already supplied sentence by sentence in the same writing request.
pub fn extra_evidence(e: &card::Entry, names: &super::names::Renamer, already: &str) -> String {
    let text = names.text(&e.text);
    if matches!(e.kind.as_str(), "method" | "population" | "metric" | "disclosure") {
        return kept_and_left(&card::Entry { text, ..e.clone() }).0.into_iter()
            .filter(|line| !already.contains(line)).collect::<Vec<_>>().join(" ");
    }
    if already.contains(&text) { String::new() } else { text }
}

/// What the text leaves out of the record, for the warnings: a whole sentence, or the words cut
/// from one. A stage label is only a name, never listed.
pub fn left_to_the_record(rc: &RecordCard) -> Vec<String> {
    rc.entries.iter().filter(|e| matches!(e.kind.as_str(), "population" | "method" | "metric" | "disclosure")).flat_map(|e| kept_and_left(e).1).collect()
}

fn disclosures(rc: &RecordCard) -> Vec<String> {
    rc.entries.iter().filter(|e| e.kind == "disclosure").map(|e| kept_and_left(e).0.join(" ")).filter(|x| !x.is_empty()).collect()
}

/// Six-letter stems of the words of four letters and more ("calibrated" meets "calibration").
fn stems(text: &str) -> BTreeSet<String> {
    const COMMON: &[&str] = &["with", "were", "that", "this", "from", "each", "into", "than", "study", "used", "using", "model", "models", "radiog", "patien", "data", "datase", "primar", "method", "and"];
    text.split(|c: char| !c.is_ascii_alphabetic()).filter(|w| w.len() >= 4).map(|w| w.to_ascii_lowercase().chars().take(6).collect::<String>()).filter(|w| !COMMON.contains(&w.as_str())).collect()
}

/// The English a Methods paragraph can be told apart by: its points, keywords, block heading,
/// citation keys and the captions and claims of its figures and tables.
fn about(rc: &RecordCard, p: &Para, heading: &str) -> String {
    let points: String = p.points.iter().map(|x| format!("{} {}\n", x.text, x.detail)).collect();
    let cards: String = rc.cards.iter().filter(|c| p.floats.iter().any(|f| *f == c.label || c.replaces.contains(f))).map(|c| format!("{} {}\n", c.caption, c.measure.name)).collect();
    // a key is author, year, word: the word names the dataset or test
    let keys = p.cites.iter().map(|k| k.replace(|c: char| c.is_ascii_digit(), " ")).collect::<Vec<_>>().join(" ");
    format!("{} {points} {} {heading} {keys} {cards}", p.say, p.keywords.join(" ").replace('_', " "))
}

/// Which record sentences each Methods paragraph writes (by paragraph id), and those no paragraph
/// takes. Each sentence goes to one paragraph only: the one sharing most of its rarer words and
/// numbers; one sharing none stays with the sentence before it. A required statement nobody
/// takes goes to the first paragraph.
// Every paragraph given the whole record wrote five matters each, and the same ones twice.
pub fn share_methods(rc: &RecordCard, paras: &[(&Para, &str)]) -> (BTreeMap<String, Vec<String>>, Vec<String>) {
    static REQUIRED: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)approv|consent|regist(?:ered|ration)|review board|deviation").expect("pattern"));
    let words: Vec<(BTreeSet<String>, BTreeSet<String>)> = paras.iter().map(|(p, h)| (stems(&about(rc, p, h)), telling(&about(rc, p, h)))).collect();
    let weight = |w: &String| 12 / words.iter().filter(|x| x.0.contains(w)).count().max(1);
    let (mut out, mut left) = (BTreeMap::<String, Vec<String>>::new(), vec![]);
    for e in rc.entries.iter().filter(|e| matches!(e.kind.as_str(), "population" | "method" | "metric" | "disclosure")) {
        let sentences = kept_and_left(e).0;
        let mut at: Vec<Option<usize>> = sentences
            .iter()
            .map(|s| {
                let (w, n) = (stems(s), telling(s));
                let score = |x: &(BTreeSet<String>, BTreeSet<String>)| x.0.intersection(&w).map(weight).sum::<usize>() + 12 * x.1.intersection(&n).count();
                words.iter().enumerate().map(|(k, x)| (score(x), std::cmp::Reverse(k))).max().filter(|x| x.0 > 0).map(|x| x.1.0)
            })
            .collect();
        for i in 1..at.len() {
            at[i] = at[i].or(at[i - 1]);
        }
        for (s, k) in sentences.into_iter().zip(at) {
            match k.or_else(|| (REQUIRED.is_match(&s) && !paras.is_empty()).then_some(0)) {
                Some(k) => out.entry(paras[k].0.id.clone()).or_default().push(s),
                None => left.push(s),
            }
        }
    }
    (out, left)
}

fn framed(k: &Skeleton, p: &Para, section: &'static str, takeaway: &str) -> Inputs {
    let (before, after) = k.writing_neighbours(&p.id);
    let say = |x: Option<String>| x.and_then(|x| k.para(&x).map(|p| p.say.clone())).unwrap_or_default();
    Inputs {
        id: p.id.clone(),
        say: p.say.clone(),
        points: p.points.iter().map(point_line).collect(),
        floats: p.floats.clone(),
        cites: p.cites.clone(),
        before: say(before),
        after: say(after),
        takeaway: takeaway.trim().to_string(),
        section,
        ..Default::default()
    }
}

/// An Introduction paragraph: its points, its citations with the author's notes (`refs`), its
/// neighbours' lines and the take-home as direction. Never the card's results. The closing one
/// uses the study's question and design to frame its contribution.
// Without this the Introduction reported results and counts before the Results did.
pub fn gather_introduction(rc: &RecordCard, k: &Skeleton, p: &Para, refs: Vec<String>, takeaway: &str, thesis: &str) -> Inputs {
    static DESIGN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)question|\baim|objective|workflow|primary (?:matched )?comparison").expect("pattern"));
    let record = rc.entries.iter().filter(|e| e.kind == "method").flat_map(|e| crate::text::sentences(&e.text)).filter(|s| DESIGN.is_match(s)).filter_map(|s| reader_fact(&s)).take(3).collect();
    let section = if k.section_of(&p.id).is_some_and(|s| s.role == "related") { "Related Work" } else { "Introduction" };
    let mut inputs = Inputs { refs, record, thesis: thesis.trim().to_string(), length: (115, 165), ..framed(k, p, section, takeaway) };
    if let Some(b) = k.block_of(&p.id).filter(|b| !b.purpose.trim().is_empty()) {
        inputs.say.push_str(&format!("\nPurpose of this block (context only): {}", b.purpose));
    }
    inputs
}

/// A Methods paragraph: its points, its share of the record ([`share_methods`]), the measures of
/// its own figures and tables, and the limits that bind it.
/// `refs` = its citations with their titles: cited by key alone, a work stood for a step it does not describe.
pub fn gather_methods(rc: &RecordCard, k: &Skeleton, p: &Para, refs: Vec<String>) -> Inputs {
    let paras: Vec<(&Para, &str)> = k.sections.iter().filter(|x| x.role == "methods").flat_map(|x| &x.blocks).flat_map(|b| b.paras.iter().map(|p| (p, b.heading.as_deref().unwrap_or_default()))).collect();
    let mut share = share_methods(rc, &paras).0;
    let mine = share.remove(&p.id).unwrap_or_default();
    // Given its own sentences only, a paragraph guessed which models are compared, and one without any made its steps up.
    let around: Vec<String> = share.into_values().flatten().collect();
    let definitions = rc.cards.iter().filter(|c| p.floats.iter().any(|f| *f == c.label || c.replaces.contains(f)) && !c.measure.meaning.is_empty() && c.kind == "table").map(|c| format!("{}: {}", c.measure.name, c.measure.interval)).filter(|x| !x.ends_with(": ")).collect();
    let words = stems(&format!("{} {}", about(rc, p, k.block_of(&p.id).and_then(|b| b.heading.as_deref()).unwrap_or_default()), mine.join(" ")));
    let mut bound: Vec<(usize, String)> = rc.entries.iter().filter(|e| e.kind == "limit").flat_map(|e| crate::text::sentences(&e.text)).filter_map(|s| reader_fact(&s)).map(|s| (stems(&s).intersection(&words).count(), s)).filter(|x| x.0 >= 3).collect();
    bound.sort_by(|a, b| b.0.cmp(&a.0));
    bound.truncate(3);
    Inputs { record: mine, around, refs, definitions, limits: bound.into_iter().map(|x| x.1).collect(), length: (70, 110), ..framed(k, p, "Methods", "") }
}

/// The first `n` sentences of a written text, its table and figure marks off.
fn opening(text: &str, n: usize) -> String {
    tidy(&units(text).into_iter().take(n).collect::<Vec<_>>().join(" "))
}

/// One line per claim of the written paper: the main Results with their deciding numbers, the
/// other Results and what the Discussion reads from them in words. Never the raw record once the
/// Results are written (before that, [`claim_line`]'s card claim stands in).
fn paper_claims(rc: &RecordCard, k: &Skeleton) -> Vec<String> {
    let results: Vec<&Para> = chapter(k, "results").collect();
    let mut findings = share_findings(rc, &results).0;
    let mut out: Vec<String> = results
        .iter()
        .map(|r| {
            let numbers = findings.remove(&r.id).unwrap_or_default();
            if is_main(&r.kind) { format!("Result: {}", claim_line(rc, r, &numbers)) } else { format!("Other result: {}", in_words(rc, r)) }
        })
        .collect();
    for d in chapter(k, "discussion") {
        let limitation = discussion_leaf(&d.kind, k.block_of(&d.id).and_then(|b| b.heading.as_deref()).unwrap_or_default()) == "discussion/limitation";
        let text = if d.text.trim().is_empty() { &d.say } else { &d.text };
        out.push(if limitation { format!("Limitation: {}", opening(text, 3)) } else { format!("Reading: {}", opening(text, 1)) });
    }
    out
}

/// The Conclusion's paragraph: one line per claim and the take-home.
pub fn gather_conclusion(rc: &RecordCard, k: &Skeleton, p: &Para, takeaway: &str) -> Inputs {
    Inputs { claims: paper_claims(rc, k), length: (90, 140), ..framed(k, p, "Conclusion", takeaway) }
}

/// Select whole statements from this manuscript. A late primary comparison used to
/// compete with the opening of every procedural paragraph and no motivation.
fn abstract_setup(k: &Skeleton) -> Vec<(&'static str, String)> {
    static GAP: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(unclear|unknown|uncertain|limited|lack\w*|omit\w*|scarce|however|yet|remain\w*|difficult\w*|cannot|whether|few)\b").unwrap());
    static AIM: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b(aim\w*|objective|we (asked|examin\w*|investigat\w*|evaluat\w*|compar\w*|test\w*)|this study)\b").unwrap());
    static METHOD: LazyLock<[Regex; 3]> = LazyLock::new(|| [
        r"(?i)\b(primary (matched )?comparison|compared (with|against|to)|versus|control group|randomi[sz]ed)\b",
        r"(?i)\b(patients|participants|subjects|samples|images|cohort|dataset|enrolled|recruited)\b",
        r"(?i)\b(primary (outcome|endpoint|estimand)|measured|quantified|assessed using|evaluated using)\b",
    ].map(|r| Regex::new(r).unwrap()));
    let written = |role: &'static str| chapter(k, role).filter(|p| !p.text.trim().is_empty());
    let intro: Vec<_> = written("introduction").collect();
    let mut lines = Vec::new();
    let mut seen = BTreeSet::new();
    let mut add = |label, line: String| {
        if !line.is_empty() && seen.insert(line.clone()) {
            lines.push((label, line));
        }
    };
    if let Some((last, prior)) = intro.split_last() {
        let tail = abstract_units(&last.text);
        let aim = tail.iter().find(|s| AIM.is_match(s)).or_else(|| tail.first()).cloned().unwrap_or_default();
        let topic = stems(&aim);
        // The paragraphs with the most words in common with the aim are usually late
        // comparisons. They cannot outrank the author's explicit setup and turning point.
        let mut moves: [Option<((bool, bool, bool, usize), String)>; 3] = Default::default();
        for p in prior.iter().copied().chain(std::iter::once(*last)) {
            let kind = p.kind.to_lowercase();
            for (at, line) in abstract_units(&p.text).into_iter().enumerate() {
                // Legacy closing paragraphs sometimes added recommendations after the aim.
                if p.id == last.id && line == aim { break; }
                if line == aim || DECIMAL.is_match(&line) { continue; }
                let low = line.to_lowercase();
                let (slot, explicit) = if kind.contains("background") && at == 0 {
                    (0, true)
                } else if kind.contains("turn") && intro.first().is_some_and(|first| p.id == first.id)
                    && (at == 0 && !GAP.is_match(&line) && !low.contains("although")) {
                    (0, false)
                } else if kind.contains("turn") || GAP.is_match(&line) {
                    (1, kind.contains("turn"))
                } else if kind.contains("origin") || kind.contains("design") {
                    (2, kind.contains("origin"))
                } else if !AIM.is_match(&line) && !low.contains("we ") && !low.contains("development") {
                    (0, false)
                } else { continue };
                let concrete = match slot {
                    0 => at == 0,
                    1 => !AIM.is_match(&line) && !low.contains("whether") && !low.contains("unclear"),
                    _ => ["in principle", "because", "should help", "could help", "would allow", "may help", "assumes that", "could transfer"].iter().any(|x| low.contains(x)),
                };
                // A later speculative mechanism should not displace the documented obstacle.
                let grounded = slot == 1 && [" no ", " lack", " omit", " missing", " absent", " differ", " scarcity", " limited", " rather than "]
                    .iter().any(|term| low.contains(term)) && ![" may ", " might ", " could "].iter().any(|term| low.contains(term));
                // For two concrete gaps, retain the first. A later limitation of
                // the evaluation often repeats the aim's terminology more closely.
                let overlap = if grounded { 0 } else { stems(&line).intersection(&topic).count() };
                let score = (explicit, concrete, grounded, overlap);
                if moves[slot].as_ref().is_none_or(|(old, _)| *old < score) {
                    moves[slot] = Some((score, line));
                }
            }
        }
        for (label, selected) in ["Background", "Gap", "Strategy"].into_iter().zip(moves) {
            if let Some((_, line)) = selected { add(label, line); }
        }
        add("Aim and thesis", aim);
    }
    let linked: BTreeSet<_> = intro.iter().filter_map(|p| k.block_of(&p.id)?.of.as_deref()).collect();
    let mut candidates = vec![];
    for p in written("methods") {
        let direct = k.block_of(&p.id).is_some_and(|b| linked.contains(b.id.as_str()));
        let mut statements = abstract_units(&p.text).into_iter().peekable();
        while let Some(mut line) = statements.next() {
            if line.to_lowercase().contains("primary comparison") && statements.peek().is_some_and(|s| METHOD[0].is_match(s)) {
                line.push(' ');
                line.push_str(&statements.next().unwrap());
            }
            if !APPROVAL.is_match(&line) {
                candidates.push((direct, line));
            }
        }
    }
    // Prefer the linked design within each role. Older plans have no links.
    candidates.sort_by_key(|(linked, line)| {
        let text = line.to_lowercase();
        (!linked, !text.contains("primary"), !text.contains("compared"), !text.contains("test set"))
    });
    for (index, pattern) in METHOD.iter().enumerate() {
        if let Some(pos) = candidates.iter().position(|(_, s)| pattern.is_match(s) && (index != 1 || s.contains(|c: char| c.is_ascii_digit()))) {
            add("Method", candidates.remove(pos).1);
        }
    }
    if !lines.iter().any(|(role, _)| *role == "Method") {
        if let Some((_, line)) = candidates.first() {
            lines.push(("Method", line.clone()));
        }
    }
    lines
}

fn abstract_units(text: &str) -> Vec<String> {
    static OMIT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)development[- ]valid|internal[- ]valid|post[- ]hoc|ablation|\\(?:[a-z]*cite[a-z]*|[a-z]*ref)\b").unwrap());
    units(&unmarked(text)).into_iter().filter(|s| !OMIT.is_match(s)).map(|s| tidy(&s).replace(" .", ".").replace(" ,", ",")).filter(|s| !s.is_empty()).collect()
}

/// The abstract: the aim and what was done from the written Introduction and Methods, then the
/// claims. Lines from development data are left out.
pub fn gather_abstract(rc: &RecordCard, k: &Skeleton, takeaway: &str, length: (usize, usize)) -> Inputs {
    let clean = |text: &str| abstract_units(text).join(" ");
    let written = |role: &'static str| chapter(k, role).filter(|p| !p.text.trim().is_empty());
    let mut claims = abstract_setup(k);
    // The abstract used to inherit every discussion paragraph and recommendations.
    // Keep whole comparisons, including a second endpoint in the following sentence.
    let key: Vec<_> = written("results").filter(|p| is_main(&p.kind)).collect();
    if key.is_empty() {
        claims.extend(paper_claims(rc, k).iter().filter_map(|s| s.strip_prefix("Other result: ").map(|line| ("Other result", clean(line)))));
    } else {
        for p in key {
            let mut units = abstract_units(&p.text).into_iter();
            let Some(first) = units.next() else { continue };
            let mut selected = vec![first];
            let needed = if DECIMAL.is_match(&selected[0]) { 1 } else { 2 };
            selected.extend(units.filter(|line| DECIMAL.is_match(line)).take(needed));
            claims.push(("Result", selected.join(" ")));
        }
    }
    for p in written("discussion").filter(|p| discussion_leaf(&p.kind, "") == "discussion/limitation").take(2) {
        if let Some(first) = abstract_units(&p.text).first() { claims.push(("Limitation", first.clone())); }
    }
    if let Some(p) = written("conclusion").next() {
        if let Some(first) = abstract_units(&p.text).first() { claims.push(("Conclusion", first.clone())); }
    }
    let claims = claims.into_iter().filter(|c| !c.1.is_empty()).map(|(what, c)| format!("{what}: {c}")).collect();
    Inputs { id: "abs".into(), say: "The abstract of this paper.".into(), claims, takeaway: takeaway.trim().to_string(), section: "Abstract", length, ..Default::default() }
}

/// The Results paragraphs Discussion paragraph `id` interprets: those it names, else what its block
/// expands, else those it shares evidence with; many or none come down to the main ones.
fn interpreted<'a>(k: &'a Skeleton, id: &str) -> Vec<&'a Para> {
    let results: Vec<&Para> = k.sections.iter().filter(|x| x.role == "results").flat_map(|x| &x.blocks).flat_map(|b| &b.paras).collect();
    let named = k.para(id).map(|p| p.explains.clone()).unwrap_or_default();
    let own: Vec<&Para> = results.iter().copied().filter(|r| named.contains(&r.id)).collect();
    if !own.is_empty() {
        return own;
    }
    let of = k.block_of(id).and_then(|b| b.of.clone()).unwrap_or_default();
    let expanded: Vec<&Para> = results.iter().copied().filter(|r| r.id == of || k.block_of(&r.id).is_some_and(|b| b.id == of)).collect();
    if !expanded.is_empty() {
        return expanded;
    }
    let shared: Vec<&Para> = results.iter().copied().filter(|r| k.drawing_on(&r.id).iter().any(|d| d == id)).collect();
    let main: Vec<&Para> = results.iter().copied().filter(|r| is_main(&r.kind)).collect();
    if shared.is_empty() || (shared.len() > 3 && !main.is_empty()) { main } else { shared }
}

static APPROVAL: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)review board|ethics committee|informed consent|approval number").expect("pattern"));

/// The inputs of Discussion paragraph `p`: never the whole card or the style notes. `refs` = its
/// citations, a line each.
pub fn gather_discussion(rc: &RecordCard, k: &Skeleton, p: &Para, refs: Vec<String>, takeaway: &str) -> Inputs {
    let results: Vec<&Para> = k.sections.iter().filter(|x| x.role == "results").flat_map(|x| &x.blocks).flat_map(|b| &b.paras).collect();
    let mut findings = share_findings(rc, &results).0;
    let (before, after) = k.writing_neighbours(&p.id);
    let say = |x: Option<String>| x.and_then(|x| k.para(&x).map(|p| p.say.clone())).unwrap_or_default();
    let entries = |kind: &str| rc.entries.iter().filter(|e| e.kind == kind).map(|e| e.text.trim().to_string()).collect();
    // a result the author accepted for this paragraph stands with the ones it interprets
    let given: Vec<&str> = rc.entries.iter().filter(|e| e.kind == "finding" && e.paras.contains(&p.id)).map(|e| e.text.trim()).collect();
    let mut inputs = Inputs {
        id: p.id.clone(),
        say: p.say.clone(),
        points: p.points.iter().map(point_line).collect(),
        floats: p.floats.clone(),
        cites: p.cites.clone(),
        before: say(before),
        after: say(after),
        limits: entries("limit"),
        // an approval number landed among the limitations: it is a Methods statement
        disclosures: disclosures(rc).into_iter().map(|d| crate::text::sentences(&d).into_iter().filter(|s| !APPROVAL.is_match(s)).collect::<Vec<_>>().join(" ")).filter(|d| !d.is_empty()).collect(),
        results: interpreted(k, &p.id)
            .into_iter()
            .map(|r| {
                // one paragraph calls a result back with its number, every later one in words only
                let first = k.sections.iter().filter(|x| x.role == "discussion").flat_map(|x| &x.blocks).flat_map(|b| &b.paras).find(|d| interpreted(k, &d.id).iter().any(|o| o.id == r.id));
                let numbers = findings.remove(&r.id).unwrap_or_default();
                let line = if first.is_none_or(|d| d.id == p.id) { claim_line(rc, r, &numbers) } else { in_words(rc, r) };
                (line, r.result_reason.clone())
            })
            .collect(),
        refs,
        takeaway: takeaway.trim().to_string(),
        section: "Discussion",
        length: LENGTH,
        ..Default::default()
    };
    if !given.is_empty() {
        match inputs.results.last_mut() {
            Some(r) => r.0 += &format!("\n  Also, newly accepted for this paragraph: {}", given.join(" ")),
            None => inputs.results.push((given.join(" "), None)),
        }
    }
    inputs
}

fn rule_lines(name: &str, l: &Leaf) -> String {
    format!("\n## {name}\nOrder: {}\nMove: {}\nCheck: {}\nAvoid: {}\n", l.order, l.how, l.check, l.avoid)
}

pub(crate) fn reason_line(r: Option<&Reason>) -> String {
    match r.filter(|r| r.basis != Basis::None && !r.text.trim().is_empty()) {
        Some(r) if r.basis == Basis::Data => format!("Reason (the data support it, state it plainly): {}\n", r.text.trim()),
        Some(r) => format!("Reason (a conjecture, word it with may or might): {}\n", r.text.trim()),
        // Without inviting grounded analytical reading, Results turns into pure data recitation (~80% facts, <10% reasoning).
        None => "Reason: none given; explain no cause beyond the inputs, and instead interpret what the comparison and interval show about the study question.\n".into(),
    }
}

/// The paragraph and the inputs its leaf names; `shared` = definitions and limits are given here
/// too (else they stand once for all paragraphs).
fn body(leaf: &Leaf, i: &Inputs, shared: bool) -> String {
    let mut x = format!("This paragraph: {}\n", i.say);
    for p in &i.points {
        x += &format!("- {p}\n");
    }
    if !i.points.is_empty() {
        x += "Cover every detail of every bullet point above.\n";
    }
    if !i.floats.is_empty() {
        x += &format!("Refer to: {}\n", i.floats.iter().map(|f| format!("\\ref{{{f}}}")).collect::<Vec<_>>().join(", "));
    }
    let has = |n| leaf.inputs.contains(&n);
    if !i.refs.is_empty() {
        x += &format!("Cite each right after the statement it supports, and nowhere else:\n{}\n", i.refs.join("\n"));
    } else if !i.cites.is_empty() {
        x += &format!("Cite: {}\n", i.cites.iter().map(|k| format!("\\cite{{{k}}}")).collect::<Vec<_>>().join(", "));
    }
    // A bibliography key or method paper alone cannot establish a finding or the study protocol.
    if matches!(i.section, "Introduction" | "Related Work") && (!i.refs.is_empty() || !i.cites.is_empty()) {
        x += "Use only findings supported by the cited notes. A title or key alone supports no result. Do not infer that this study used a cited method. Omit unsupported details.\n";
    }
    if has(Input::Results) && !i.results.is_empty() {
        x += "\nResults this paragraph interprets (call each back in a few words, they are already reported):\n";
        for (line, why) in &i.results {
            x += &format!("- {line}\n");
            if let Some(why) = why.as_ref().filter(|_| has(Input::Reason)) {
                x += &format!("  {}", reason_line(Some(why)));
            }
        }
    }
    if has(Input::Record) && !i.record.is_empty() {
        x += &format!("\nFrom the study record (use what the points ask for, nothing of another matter):\n{}\n", i.record.join("\n"));
    }
    if has(Input::Record) && !i.around.is_empty() {
        // Without this, the model silently drops skeleton points that lack a direct record match.
        x += &format!("\nThe rest of the record's methods (other paragraphs write it: read it to name the compared models, groups and counts rightly, and take from it only what a point above asks for and nothing before gave. Cover every point above; never invent numbers or facts not in the record):\n{}\n", i.around.join("\n"));
    }
    if has(Input::Claims) && !i.claims.is_empty() {
        x += &format!("\nClaims of the written paper, one line each:\n- {}\n", i.claims.join("\n- "));
    }
    if has(Input::Thesis) && i.section == "Introduction" {
        // Key Value may already name the outcome. Quoting it here made the aim repeat the conclusion.
        x += "\nClose with the paper's thesis as a contribution. Explain what the design lets us distinguish and why it answers the opening difficulty. Do not preview a finding, a winner, an inconclusive result or advice.\n";
    } else if has(Input::Thesis) && !i.thesis.is_empty() {
        x += &format!("\nThe paper's thesis (say it in English as the closing sentence, showing how the design answers the gap, without numbers or advice. Treat this note as direction only, bounded by the evidence): {}\n", i.thesis);
    }
    if has(Input::Card) && !i.card.is_empty() {
        x += &format!("\nCard:\n{}", i.card);
    }
    // a Discussion paragraph has its reasons under the results they belong to
    if has(Input::Reason) && i.section.is_empty() {
        x += &reason_line(i.reason.as_ref());
    }
    if has(Input::Neighbours) {
        if !i.before.is_empty() {
            x += &format!("Paragraph before says (do not repeat it): {}\n", i.before);
        }
        if !i.after.is_empty() {
            x += &format!("Paragraph after says (do not say it here): {}\n", i.after);
        }
    }
    if shared {
        x += &shared_block(if has(Input::Definitions) { &i.definitions } else { &[] }, if has(Input::Limits) { &i.limits } else { &[] });
    }
    if has(Input::Disclosures) && !i.disclosures.is_empty() {
        x += &format!("\nDisclosures (use only what the points ask for):\n{}\n", i.disclosures.join("\n"));
    }
    if has(Input::Takeaway) && !i.takeaway.is_empty() {
        x += &format!("\nThe author's take-home message: {}\n", i.takeaway);
    }
    // last, where it is read just before writing
    x += &if i.section.is_empty() { length_line(i.length) } else { format!("Length: {} to {} words.\n", i.length.0, i.length.1) };
    x
}

fn shared_block(definitions: &[String], limits: &[String]) -> String {
    let mut x = String::new();
    if !definitions.is_empty() {
        x += &format!("\nDefinitions:\n{}\n", definitions.join("\n"));
    }
    if !limits.is_empty() {
        x += &format!("\nLimits on what may be claimed:\n{}\n", limits.join("\n"));
    }
    x
}

// The second sentence is what the usual path's guards say: a rules paragraph skips them.
const FRAME: &str = "of an academic paper in English, as LaTeX prose. Write figures and tables as \
Table~\\ref{...} or Fig.~\\ref{...}, never a typed number. The inputs are the only source of facts. \
Never write an editorial note or a placeholder such as [Author to confirm], and never mention a figure, table or equation the inputs do not give.";

// A pairwise win was reported as first overall and strata were counted as intervals.
const SCOPE: &str = "Keep counts with their unit and nesting (groups per model, not a count of intervals). Keep each value with its population, time, resolution, endpoint and comparator. For a before/after change use matched conditions, including the same resolution. Report other settings separately. If matching is unknown, describe observations separately. Never calculate totals or differences. A pairwise advantage establishes no overall rank. No cause without a supplied reason.\n";

/// One paragraph's prompt: the root, its leaf and the inputs the leaf names. The reply is
/// [`crate::compose::reply_schema`]'s.
pub fn prompt(leaf: &Leaf, root: &Leaf, inputs: &Inputs) -> Prompt {
    let section = if inputs.section.is_empty() { "Results" } else { inputs.section };
    let system = format!(
        "You write the {section} {FRAME} Write one paragraph of the length given under it.\n{}{}\nReply with JSON only: {{\"sentences\":[{{\"text\":\"...\",\"phrase_id\":null}}]}}.\n",
        rule_lines("Every paragraph", root),
        rule_lines("This paragraph", leaf)
    );
    let system = if section == "Abstract" {
        system + "These are candidate statements. Select only those needed to answer the question. In free prose, spend the opening sentences on current practice, a specific obstacle and why the proposed strategy could help before introducing our comparison. Do not start with whether the experiment succeeded. Close with the answer, leaving advice for Discussion.\n"
    } else { system };
    let system = if matches!(section, "Results" | "Discussion" | "Abstract") { system + SCOPE } else { system };
    Prompt { system, user: body(leaf, inputs, true) }
}

/// All the Results paragraphs in one call; `parts` = (leaf name, leaf, inputs), in paper order.
/// The reply maps each paragraph id to its text.
pub fn section_prompt(root: &Leaf, parts: &[(&str, Leaf, Inputs)]) -> Prompt {
    let mut system = format!("You write the Results {FRAME} Write every paragraph below, each of the length given under it, reading as one section: no paragraph repeats another.\n{}", rule_lines("Every paragraph", root));
    let mut seen = BTreeSet::new();
    for (name, leaf, _) in parts {
        if seen.insert(*name) {
            system += &rule_lines(name, leaf);
        }
    }
    system += SCOPE;
    system += "\nReply with JSON only: one key per paragraph id in the order given, its value the paragraph's text.\n";
    let union = |f: fn(&Inputs) -> &Vec<String>, n: Input| {
        let mut out: Vec<String> = vec![];
        for (_, leaf, i) in parts {
            if leaf.inputs.contains(&n) {
                out.extend(f(i).iter().filter(|x| !out.contains(x)).cloned().collect::<Vec<_>>());
            }
        }
        out
    };
    let mut user = shared_block(&union(|i| &i.definitions, Input::Definitions), &union(|i| &i.limits, Input::Limits));
    for (name, leaf, i) in parts {
        user += &format!("\n### {} ({name})\n{}", i.id, body(leaf, i, false));
    }
    Prompt { system, user }
}

pub fn section_schema(ids: &[String]) -> Value {
    let fields: Vec<(&str, Value)> = ids.iter().map(|id| (id.as_str(), json_string())).collect();
    json_object(&fields)
}

pub fn parse_section(reply: &str, ids: &[String]) -> Result<BTreeMap<String, String>, String> {
    let got = parse_group(reply, ids)?;
    let missing: Vec<_> = ids.iter().filter(|id| !got.contains_key(*id)).cloned().collect();
    if missing.is_empty() { Ok(got) } else { Err(format!("少了段落 {}", missing.join("、"))) }
}

/// An omitted or blank paragraph can be retried alone. Ambiguous assignments cannot be used.
pub fn parse_group(reply: &str, ids: &[String]) -> Result<BTreeMap<String, String>, String> {
    // A map silently retained the last duplicate, overwriting a different paragraph.
    struct Ordered(Vec<(String, String)>);
    impl<'de> Deserialize<'de> for Ordered {
        fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
            struct Fields;
            impl<'de> serde::de::Visitor<'de> for Fields {
                type Value = Ordered;
                fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                    f.write_str("paragraph IDs in order")
                }
                fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<Ordered, A::Error> {
                    let mut pairs = Vec::new();
                    while let Some(pair) = map.next_entry()? { pairs.push(pair); }
                    Ok(Ordered(pairs))
                }
            }
            d.deserialize_map(Fields)
        }
    }
    let Ordered(pairs) = json_in(reply)?;
    let mut remaining = ids.iter();
    if ids.iter().collect::<BTreeSet<_>>().len() != ids.len() ||
        pairs.iter().any(|(id, _)| !remaining.any(|x| x == id)) {
        return Err("回覆的段落編號重複、多出或順序有誤".into());
    }
    Ok(pairs.into_iter().filter(|(_, t)| !t.trim().is_empty()).collect())
}

// ── 為什麼 ───────────────────────────────────────────────

/// What the asked comparison is to the study.
#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    #[default]
    Primary,
    Secondary,
    Exploratory,
}

/// Why a result is asked about at all; an expected or supporting one has neither.
#[derive(Debug, Clone, Copy, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum Asks {
    #[default]
    Carries,
    Surprising,
}

/// One drafted question about one main result. It states its own premise: the program puts the
/// lines together.
#[derive(Debug, Clone, Deserialize, Default)]
pub struct Why {
    pub id: String,
    /// Asked for in the schema so the writer has to decide the question is worth asking.
    #[serde(default)]
    pub asks: Asks,
    #[serde(default)]
    pub role: Role,
    /// Which patients or images, how many, used in training or not.
    #[serde(default)]
    pub data: String,
    /// What differs between the ones compared.
    #[serde(default)]
    pub models: String,
    /// The deciding numbers.
    #[serde(default)]
    pub result: String,
    pub why: String,
    /// The recommended one first.
    pub options: Vec<WhyOption>,
}

impl Why {
    /// What the author reads.
    pub fn question(&self) -> String {
        let role = match self.role {
            Role::Primary => "主要比較",
            Role::Secondary => "次要分析",
            Role::Exploratory => "探索性分析",
        };
        let mut out = vec![role.to_string()];
        for (name, x) in [("資料", &self.data), ("模型", &self.models), ("結果", &self.result)] {
            if !x.trim().is_empty() {
                out.push(format!("{name}：{}", x.trim()));
            }
        }
        out.push(self.why.trim().to_string());
        out.join("\n")
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct WhyOption {
    pub text: String,
    pub basis: Basis,
    /// The record's comparison that tests this very reason; without it a `data` mark is not kept.
    #[serde(default)]
    pub test: String,
}

impl WhyOption {
    /// What the author reads; the mark is what stands in the last brackets.
    pub fn shown(&self, recommended: bool) -> String {
        let mark = if self.basis == Basis::Data { "數據撐得住" } else { "推測" };
        format!("{}（{}{mark}）", self.text.trim(), if recommended { "建議・" } else { "" })
    }
}

/// `shared` = the card's entries, words and the take-home message, given once; `again` = empty,
/// or what asks a question anew (then every result given gets its question).
pub fn why_prompt(mains: &[Inputs], shared: &str, again: &str) -> Prompt {
    let which = if again.is_empty() {
        format!("Which results: ask only about a result that carries the take-home message or its second layer (`asks`: \"carries\"), or that goes against what a reader of this field \
would expect (\"surprising\"). An expected result, or one that only supports another, gets no question. An undetermined result is asked about only when it is the primary comparison, \
and then as why neither side did clearly better, with reasons about the difference itself and none about how uncertain it is. An interval that includes zero is not an effect that vanished: never ask why something disappeared on that ground. Results with one cause get one question, on the paragraph where it matters most. \
At most {MAX_WHY} questions, the most important first; fewer is better; an empty list is fine.")
    } else {
        "Which results: one question for every result below.".to_string()
    };
    let system = format!(
        "The Results of a paper are about to be written. Ask its author why a result came out so, only where the answer changes what the paper says. \
The author reads one question at a time on a phone and may not remember the study's names, so every question stands alone (never \"same as above\") and states its premise in short lines.\n\
{which}\n\
`role`: \"primary\" for the study's primary comparison, \"secondary\" or \"exploratory\" for the others. A primary question is about the primary endpoints only: no secondary or exploratory finding in any of its lines or options.\n\
`data`: which patients or images, how many, and whether they were used in training. `models`: what differs between the ones compared, said as what each had seen or how it was built, not as a long English group name. \
`result`: what was found, with its deciding numbers only (no p values). `why`: the question itself. One line each, at most 40 Chinese characters, without the line's label; drop detail rather than run long. Say only what the record says.\n\
`options`: 2 or 3 different reasons, the one you recommend first, at most 35 Chinese characters each, no mark or number in front. A reason is a mechanism in the data, the task, the labels or the models \
that could have produced THIS number. {DEPENDS} A weakness of the study is a limitation, never a reason: {NOT_A_REASON}. \
No option contradicts the take-home message or another main result, or amounts to saying the study has no value. An option is about why, not a restatement of the result. Do not offer \"describe only\", it is added.\n\
`basis` is \"data\" only when the record holds a comparison that tests this very reason: two groups, models or settings that differ in that thing. Then `test` names that comparison with its numbers as the card writes them. \
Numbers that merely fit the reason are not a test: \"conjecture\", and `test` empty. A before and after comparison, or a pattern in the outputs, shows that something changed, never why: \"conjecture\".\n\
{PLAIN} An undetermined result is never \"no difference\". Never invent a number.\n{TW}"
    );
    let mut user = shared.to_string();
    for i in mains {
        user += &format!("\n### {}\n{}\nCard:\n{}{}", i.id, i.say, i.card, shared_block(&i.definitions, &[]));
    }
    user += again;
    Prompt { system, user }
}

pub fn why_schema() -> Value {
    let option = json_object(&[("text", json_string()), ("basis", json!({ "type": "string", "enum": ["data", "conjecture"] })), ("test", json_string())]);
    let role = json!({ "type": "string", "enum": ["primary", "secondary", "exploratory"] });
    let asks = json!({ "type": "string", "enum": ["carries", "surprising"] });
    let q = json_object(&[("id", json_string()), ("asks", asks), ("role", role), ("data", json_string()), ("models", json_string()), ("result", json_string()), ("why", json_string()), ("options", json_array(option))]);
    json_object(&[("questions", json_array(q))])
}

/// The drafted questions about the paragraphs given, each with its premise and 2 or 3 options:
/// the writer's choice of them, in its order, or `every` one of them.
pub fn parse_why(reply: &str, ids: &[String], every: bool) -> Result<Vec<Why>, String> {
    #[derive(Deserialize)]
    struct Reply {
        questions: Vec<Why>,
    }
    let r: Reply = json_in(reply)?;
    let mut out: Vec<Why> = vec![];
    for mut q in r.questions {
        if !ids.contains(&q.id) || out.iter().any(|x| x.id == q.id) {
            continue;
        }
        q.options.retain(|o| !o.text.trim().is_empty() && o.basis != Basis::None);
        q.options.truncate(3);
        if [&q.data, &q.models, &q.result, &q.why].iter().any(|x| x.trim().is_empty()) || q.options.len() < 2 {
            return Err(format!("{} 的題目、前提或選項不夠", q.id));
        }
        out.push(q);
    }
    if every && let Some(id) = ids.iter().find(|id| !out.iter().any(|q| &q.id == *id)) {
        return Err(format!("少了 {id} 的題目"));
    }
    if !every {
        out.truncate(MAX_WHY);
    }
    Ok(out)
}

/// The numbers written in a text, thousands commas taken out.
fn numbers(text: &str) -> Vec<String> {
    let chars: Vec<char> = text.chars().collect();
    let digit = |k: usize| chars.get(k).is_some_and(char::is_ascii_digit);
    let (mut out, mut now) = (vec![], String::new());
    for (k, c) in chars.iter().enumerate() {
        if c.is_ascii_digit() || (*c == '.' && !now.is_empty() && digit(k + 1)) {
            now.push(*c);
        } else if !(*c == ',' && !now.is_empty() && digit(k + 1) && digit(k + 3)) && !now.is_empty() {
            out.push(std::mem::take(&mut now));
        }
    }
    if !now.is_empty() {
        out.push(now);
    }
    out
}

/// A `data` mark stays only when the comparison named for it has two numbers and all are in `record`.
pub fn mark(questions: &mut [Why], record: &str) {
    let held: BTreeSet<String> = numbers(record).into_iter().collect();
    for o in questions.iter_mut().flat_map(|q| &mut q.options).filter(|o| o.basis == Basis::Data) {
        let named = numbers(&o.test);
        if named.len() < 2 || !named.iter().all(|n| held.contains(n)) {
            o.basis = Basis::Conjecture;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draft::card::{Card, Entry};
    use crate::draft::skeleton::Point;

    #[test]
    fn a_discussion_paragraph_gets_its_claims_and_reason_not_the_whole_card() {
        let rc: RecordCard = serde_json::from_value(serde_json::json!({
            "entries": [
                { "kind": "limit", "text": "Pretraining and architecture are not separable." },
                { "kind": "method", "text": "Widgets were weighed on a brass scale." },
                { "kind": "disclosure", "text": "The script stopped once. The review board approved it." }],
            "cards": [{ "label": "tab:main", "kind": "table", "caption": "Widget accuracy", "claim": "Method A is more accurate.", "reading": "Read the rows." },
                { "label": "tab:other", "kind": "table", "caption": "Widget cost", "claim": "Method C costs less." }]
        }))
        .unwrap();
        let k: Skeleton = serde_json::from_value(serde_json::json!({ "sections": [
            { "id": "s1", "title": "Results", "role": "results", "blocks": [
                { "id": "b1", "paras": [{ "id": "p1", "kind": "Results key result", "say": "A 較準", "floats": ["tab:main"], "result_reason": { "text": "stronger prior", "basis": "conjecture" } }] },
                { "id": "b2", "paras": [{ "id": "p2", "kind": "Results secondary", "say": "C 較省", "floats": ["tab:other"] }] }] },
            { "id": "s2", "title": "Discussion", "role": "discussion", "blocks": [{ "id": "b3", "of": "b1", "paras": [{ "id": "p3", "kind": "Discussion interpretation", "say": "解釋 A", "cites": ["kim"] }] }] }
        ] }))
        .unwrap();
        let ws = tempfile::tempdir().unwrap();
        let name = discussion_leaf("Discussion interpretation", "");
        let i = gather_discussion(&rc, &k, k.para("p3").unwrap(), vec!["\\cite{kim}: A study (2020)".into()], "Use A.");
        let p = prompt(&leaf(ws.path(), name).unwrap(), &leaf(ws.path(), "root").unwrap(), &i);
        assert!(p.system.starts_with("You write the Discussion"));
        for want in ["Method A is more accurate.", "word it with may or might): stronger prior", "not separable", "\\cite{kim}: A study (2020)", "take-home message: Use A."] {
            assert!(p.user.contains(want), "{want}: {}", p.user);
        }
        let mut named = k.clone();
        named.para_mut("p3").unwrap().explains = vec!["p2".into()];
        assert!(gather_discussion(&rc, &named, named.para("p3").unwrap(), vec![], "").results[0].0.starts_with("Method C costs less."));
        for never in ["brass scale", "Method C costs less", "Read the rows", "script stopped"] {
            assert!(!p.user.contains(never), "{never}: {}", p.user);
        }
        assert_eq!(discussion_leaf("Limitation", ""), "discussion/limitation");
        assert_eq!(discussion_leaf("Discussion comparison", ""), "discussion/comparison");
        let lim = gather_discussion(&rc, &k, k.para("p3").unwrap(), vec![], "");
        assert!(prompt(&leaf(ws.path(), "discussion/limitation").unwrap(), &leaf(ws.path(), "root").unwrap(), &lim).user.contains("script stopped"));
        assert!(!lim.disclosures.join(" ").contains("review board"));
    }

    #[test]
    fn shipped_leaves_are_short_single_lines() {
        for (name, text) in SHIPPED {
            let l: Leaf = serde_json::from_str(text).unwrap_or_else(|e| panic!("{name}: {e}"));
            for s in [&l.order, &l.how, &l.check, &l.avoid] {
                assert!(s.chars().count() <= 200 && !s.contains('\n') && !s.is_empty(), "{name}: {s}");
            }
        }
    }

    #[test]
    fn a_workspace_file_replaces_a_leaf_and_an_unknown_input_is_an_error() {
        let ws = tempfile::tempdir().unwrap();
        assert!(leaf(ws.path(), "results/main").unwrap().inputs.contains(&Input::Reason));
        assert!(leaf(ws.path(), "results/none").is_err());
        std::fs::create_dir_all(ws.path().join("rules/results")).unwrap();
        let own = |inputs: &str| format!(r#"{{"order":"mine","inputs":{inputs},"move":"m","check":"c","avoid":"a"}}"#);
        std::fs::write(ws.path().join("rules/results/main.json"), own(r#"["card"]"#)).unwrap();
        assert_eq!(leaf(ws.path(), "results/main").unwrap().order, "mine");
        std::fs::write(ws.path().join("rules/results/main.json"), own(r#"["style"]"#)).unwrap();
        assert!(leaf(ws.path(), "results/main").unwrap_err().contains("results/main"));
    }

    fn record() -> RecordCard {
        let entry = |kind: &str, text: &str| Entry { kind: kind.into(), text: text.into(), sources: vec![], ..Default::default() };
        RecordCard {
            entries: vec![
                entry("metric", "Accuracy measures correct widgets on the held sample."),
                entry("limit", "No claim about other factories."),
                entry("finding", "UNRELATED_FINDING"),
                entry("method", "METHOD_TEXT"),
            ],
            cards: vec![
                Card { label: "tab:main".into(), kind: "table".into(), caption: "Accuracy of widgets".into(), claim: "Accuracy on the held sample favours A.".into(), grid: vec![vec!["Model".into(), "Accuracy".into()], vec!["A".into(), "\"0.91\"".into()]], ..Default::default() },
                Card { label: "tab:other".into(), caption: "OTHER_CARD".into(), ..Default::default() },
            ],
            confirmed: true,
            ..Default::default()
        }
    }

    #[test]
    fn a_prompt_holds_the_two_leaves_and_the_named_inputs_only() {
        let p = Para {
            id: "p2".into(),
            say: "A beats B".into(),
            floats: vec!["tab:main".into()],
            points: vec![Point { text: "report accuracy".into(), ..Default::default() }],
            result_reason: Some(Reason { text: "A has a stronger prior".into(), basis: Basis::Conjecture }),
            ..Default::default()
        };
        let i = gather(&record(), &[], "0.91", &p, &[], "Before claim", "After claim");
        let ws = Path::new("/nonexistent");
        let (root, main) = (leaf(ws, "root").unwrap(), leaf(ws, "results/main").unwrap());
        let x = prompt(&main, &root, &i);
        for want in [&root.how, &main.how] {
            assert!(x.system.contains(want.as_str()));
        }
        for want in ["0.91", "\\ref{tab:main}", "a conjecture", "stronger prior", "Before claim", "After claim", "Accuracy measures", "other factories"] {
            assert!(x.user.contains(want), "{want}: {}", x.user);
        }
        for not in ["OTHER_CARD", "METHOD_TEXT", "UNRELATED_FINDING"] {
            assert!(!x.user.contains(not), "{not}");
        }
        // the secondary leaf names no reason
        let second = prompt(&leaf(ws, "results/secondary").unwrap(), &root, &i);
        assert!(!second.user.contains("stronger prior"));
        // describe only, and nothing answered
        for r in [None, Some(Reason::default())] {
            assert!(prompt(&main, &root, &Inputs { reason: r, ..i.clone() }).user.contains("explain no cause"));
        }
    }

    #[test]
    fn legacy_style_cannot_request_a_cause_after_describe_only() {
        let ws = tempfile::tempdir().unwrap();
        let path = ws.path().join("rules/results/main.json");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let root = leaf(ws.path(), "root").unwrap();
        let mut old = leaf(ws.path(), "results/main").unwrap();
        old.order = "Give the reading, then why it came out so.".into();
        old.how = "Explain with a cause specific to this task.".into();
        std::fs::write(path, serde_json::to_string(&old).unwrap()).unwrap();
        let rule = leaf(ws.path(), "results/main").unwrap();
        let i = Inputs::default();
        for p in [prompt(&rule, &root, &i), section_prompt(&root, &[("results/main", rule, i)])] {
            assert!(!p.system.contains("then why it came out so") && !p.system.contains("Explain with a cause"));
            assert!(p.system.contains("no overall rank") && p.system.contains("groups per model"));
            assert!(p.system.contains("same resolution") && p.system.contains("If matching is unknown"));
            assert!(p.user.contains("explain no cause"));
        }
    }

    #[test]
    fn discussion_allows_uncertainty_without_an_author_reason() {
        let ws = tempfile::tempdir().unwrap();
        let dir = ws.path().join("rules/discussion");
        let root = leaf(ws.path(), "root").unwrap();
        let mut old = leaf(ws.path(), "discussion/main").unwrap();
        assert!(old.how.contains("only when supplied"));
        old.order = "The phenomenon, then why it came out so, then what it means for use.".into();
        old.how = "Explain the result by the author's reason, a cause specific to this task, tied to how images are read if it comes from that. Keep this local instruction.".into();
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("main.json"), serde_json::to_string(&old).unwrap()).unwrap();
        let rule = leaf(ws.path(), "discussion/main").unwrap();
        let input = Inputs { section: "Discussion", ..Default::default() };
        let shown = prompt(&rule, &root, &input).system;
        assert!(!shown.contains("then why it came out so") && !shown.contains("a cause specific to this task"));
        assert!(shown.contains("only when supplied") && shown.contains("Keep this local instruction."));
    }

    #[test]
    fn the_prompt_has_one_length_range_and_one_interval_form() {
        let ws = Path::new("/nonexistent");
        let mut rc = record();
        rc.cards[0].grid[1][1] = "\"0.91 [0.88, 0.94]\"".into();
        let p = Para { id: "p1".into(), floats: vec!["tab:main".into()], ..Default::default() };
        let mut i = gather(&rc, &[], "0.91 [0.88, 0.94]", &p, &[], "", "");
        i.length = (65, 105);
        let x = prompt(&leaf(ws, "results/main").unwrap(), &leaf(ws, "root").unwrap(), &i);
        let all = format!("{}{}{}", x.system, x.user, crate::draft::skeleton::plan::NUMBER_RULE);
        let lengths: Vec<&str> = Regex::new(r"\d+ to \d+ words|\d+[-–]\d+ words").unwrap().find_iter(&all).map(|m| m.as_str()).collect();
        assert_eq!(lengths, ["65 to 105 words"]);
        assert!(all.contains("4 to 5 sentences") && all.contains("0.91 (0.88 to 0.94)"), "{all}");
        assert!(!Regex::new(r"\d(--|–)\d|\[0\.88").unwrap().is_match(&all), "{all}");
    }

    #[test]
    fn one_section_call_shares_the_limits_and_wants_every_paragraph() {
        let ws = Path::new("/nonexistent");
        let p = |id: &str| Para { id: id.into(), floats: vec!["tab:main".into()], ..Default::default() };
        let parts: Vec<_> = ["p1", "p2"].iter().map(|id| ("results/secondary", leaf(ws, "results/secondary").unwrap(), gather(&record(), &[], "0.91", &p(id), &[], "", ""))).collect();
        let x = section_prompt(&leaf(ws, "root").unwrap(), &parts);
        assert_eq!(x.user.matches("other factories").count(), 1);
        assert!(x.user.contains("### p1") && x.user.contains("### p2"));
        let ids = vec!["p1".to_string(), "p2".to_string()];
        assert_eq!(parse_section(r#"{"p1":"One.","p2":"Two."}"#, &ids).unwrap()["p2"], "Two.");
        let partial = parse_group(r#"{"p1":" ","p2":"Two."}"#, &ids).unwrap();
        assert_eq!(partial.len(), 1);
        assert_eq!(partial["p2"], "Two.");
        assert_eq!(parse_group(r#"{"p2":"Two."}"#, &ids).unwrap(), partial);
        for bad in [r#"{"p1":"A","p1":"B","p2":"C"}"#, r#"{"p2":"B","p1":"A"}"#, r#"{"p1":"A","p2":"B","p3":"C"}"#] {
            assert!(parse_section(bad, &ids).is_err(), "{bad}");
        }
        assert!(parse_section(r#"{"p1":"One."}"#, &ids).unwrap_err().contains("p2"));
    }

    #[test]
    fn a_why_question_states_its_premise_and_needs_two_marked_options() {
        let ids = vec!["p1".to_string()];
        let q = |data: &str, options: &str| format!(r#"{{"questions":[{{"id":"p1","role":"exploratory","data":"{data}","models":"A 與 B","result":"0.91 對 0.87","why":"為什麼？","options":{options}}}]}}"#);
        let two = r#"[{"text":"樣本少","basis":"data"},{"text":"標註差","basis":"conjecture"}]"#;
        let ok = parse_why(&q("200 例，未用於訓練", two), &ids, true).unwrap();
        assert_eq!(ok[0].question(), "探索性分析\n資料：200 例，未用於訓練\n模型：A 與 B\n結果：0.91 對 0.87\n為什麼？");
        assert_eq!(ok[0].options[0].shown(true), "樣本少（建議・數據撐得住）");
        assert_eq!(ok[0].options[1].shown(false), "標註差（推測）");
        assert!(parse_why(&q("", two), &ids, false).is_err(), "no premise");
        assert!(parse_why(&q("d", r#"[{"text":"樣本少","basis":"data"}]"#), &ids, false).is_err());
        // no question at all is the writer's right, unless one is asked again
        assert!(parse_why(r#"{"questions":[]}"#, &ids, false).unwrap().is_empty());
        assert!(parse_why(r#"{"questions":[]}"#, &ids, true).is_err());
    }

    #[test]
    fn at_most_three_questions_are_taken_in_the_writers_order() {
        let ids: Vec<String> = (1..=5).map(|n| format!("p{n}")).collect();
        let one = |id: &str| format!(r#"{{"id":"{id}","asks":"surprising","data":"d","models":"m","result":"r","why":"w","options":[{{"text":"a","basis":"conjecture"}},{{"text":"b","basis":"conjecture"}}]}}"#);
        let all = format!(r#"{{"questions":[{}]}}"#, ["p4", "p2", "p9", "p2", "p5", "p1"].map(one).join(","));
        let got = parse_why(&all, &ids, false).unwrap();
        assert_eq!(got.iter().map(|q| q.id.as_str()).collect::<Vec<_>>(), ["p4", "p2", "p5"]);
    }

    #[test]
    fn a_data_mark_needs_a_comparison_whose_numbers_the_record_has() {
        let o = |test: &str| WhyOption { text: "t".into(), basis: Basis::Data, test: test.into() };
        let mut q = vec![Why { options: vec![o("甲 0.91 對 乙 0.87，1,200 張"), o(""), o("0.91 很高"), o("0.91 對 0.55")], ..Default::default() }];
        mark(&mut q, "A 0.91; B 0.87; n = 1200.");
        assert_eq!(q[0].options.iter().map(|o| o.basis == Basis::Data).collect::<Vec<_>>(), [true, false, false, false]);
    }

    #[test]
    fn the_writer_is_given_the_rules_it_works_by() {
        let first = why_prompt(&[], "SHARED", "").system;
        for want in ["second layer", "At most 3 questions", "primary endpoints only", "never sensitivity or specificity", "never a reason", "variation between runs", "not an effect that vanished", "tests this very reason", PLAIN] {
            assert!(first.contains(want), "{want}");
        }
        assert!(why_prompt(&[], "", "again").system.contains("one question for every result"));
    }

    /// A made-up study with all five chapters, long enough that "everything" would show.
    fn study() -> (RecordCard, Skeleton) {
        let entry = |kind: &str, text: &str| Entry { kind: kind.into(), text: text.into(), sources: vec![], ..Default::default() };
        let rc = RecordCard {
            entries: vec![
                entry("population", "Stage A pretraining used 900 public images from BigSet. The reference standard was chart review of the discharge records."),
                entry("method", "The research question asked whether public pretraining improves widget detection. Discrimination used AUROC with paired DeLong tests and Holm correction. Examples were drawn with fixed random seed 42 for saliency maps."),
                entry("disclosure", "The review board approved this study. Four technical contacts occurred before unblinding. The frozen predictions were run again with an unchanged cryptographic hash."),
                entry("limit", "Chart review is never called imaging confirmation of the reference standard."),
                entry("finding", "RECORD_FINDING 0.512."),
            ],
            cards: vec![Card { label: "tab:main".into(), claim: "CARD_CLAIM.".into(), caption: "CARD_CAPTION".into(), ..Default::default() }],
            confirmed: true,
            ..Default::default()
        };
        let k: Skeleton = serde_json::from_value(json!({ "sections": [
            { "id": "s0", "title": "Introduction", "role": "introduction", "blocks": [{ "id": "b0", "paras": [
                { "id": "i1", "kind": "Intro turn", "say": "漏檢瓶頸", "points": [{ "text": "引用漏檢現況" }], "cites": ["kim2020miss"] },
                { "id": "i2", "kind": "Exposition", "say": "研究主旨" }] }] },
            { "id": "s1", "title": "Methods", "role": "methods", "blocks": [
                { "id": "m1", "heading": "Datasets and Reference Standards", "paras": [{ "id": "m1p", "kind": "Methods routine", "say": "資料", "keywords": ["pretraining_images", "reference_standard"], "cites": ["lee2019bigset"] }] },
                { "id": "m2", "heading": "Statistical Analysis", "paras": [{ "id": "m2p", "kind": "Methods routine", "say": "統計", "keywords": ["discrimination", "delong_test"] }] }] },
            { "id": "s2", "title": "Results", "role": "results", "blocks": [{ "id": "b1", "paras": [{ "id": "r1", "kind": "Results key result", "say": "A 與 B", "floats": ["tab:main"],
                "text": "The direction of the difference could not be determined (Table~\\ref{tab:main}). The differences were $-0.100$ ($-0.200$ to $+0.100$) for one and $+0.100$ for the other." }] }] },
            { "id": "s3", "title": "Discussion", "role": "discussion", "blocks": [{ "id": "b2", "of": "b1", "paras": [
                { "id": "d1", "kind": "Discussion interpretation", "say": "解釋", "text": "Public images may differ from wug images. MORE." },
                { "id": "d2", "kind": "Limitation", "say": "限制", "text": "One site supplied all images." }] }] },
            { "id": "s4", "title": "Conclusion", "role": "conclusion", "blocks": [{ "id": "b3", "paras": [{ "id": "c1", "kind": "Conclusion", "say": "結論" }] }] }
        ] }))
        .unwrap();
        (rc, k)
    }

    #[test]
    fn abstract_recovers_the_gap_and_late_design_but_no_old_scores_or_citations() {
        let (rc, mut k) = study();
        k.para_mut("i1").unwrap().text = r"Routine screening is available \cite{ref}. Yet labels omit small signals. Internal validation gave 0.999.".into();
        k.para_mut("i2").unwrap().text = "We asked whether matching helped. Everyone should deploy the model.".into();
        k.para_mut("m1p").unwrap().text = "We enrolled 123 subjects. Internal validation used 992 samples.".into();
        k.para_mut("m2p").unwrap().text = "We used standard software. We adjusted the settings. We compared against a fixed control group. We measured precision.".into();
        let a = gather_abstract(&rc, &k, "", (150, 250));
        let input = a.claims.join("\n");
        for kept in ["Routine screening", "labels omit", "whether matching", "123 subjects", "fixed control group", "measured precision", "could not be determined"] {
            assert!(input.contains(kept), "{kept}: {input}");
        }
        for omitted in ["0.999", "992", "deploy", "standard software", "\\cite", "\\ref", "RECORD_FINDING"] {
            assert!(!input.contains(omitted), "{omitted}: {input}");
        }
        assert_eq!(a.claims.iter().filter(|s| s.starts_with("Method:")).count(), 3);
        assert_eq!(a.length, (150, 250));
    }

    #[test]
    fn the_authors_setup_beats_a_later_comparison_and_keeps_both_endpoints() {
        let (rc, mut k) = study();
        let intro = &mut k.sections[0].blocks[0].paras;
        intro.clear();
        for (kind, text) in [
            ("background", "Routine screening is common, yet defects escape notice."),
            ("origin", "Transfer is popular. In principle, training should help identify surface texture."),
            ("turn", "Although examples are abundant, their labels omit small cracks."),
            ("turn", "Many reports on matching widgets for public training lack independent testing."),
            ("turn", "However, matching widgets for public training may favour shortcuts."),
            ("comparison", "Matching widgets for public training remains unclear."),
            ("aim", "We compared matching widgets for public training.")
        ] {
            intro.push(Para { id: format!("p{}", intro.len()), kind: format!("Intro {kind}"), text: text.into(), ..Default::default() });
        }
        let r = k.sections.iter_mut().find(|s| s.role == "results").unwrap();
        r.blocks[0].paras[0].text = "The directions differed. Sensitivity rose by 0.12. Precision fell by 0.14. Internal validation gave 0.999.".into();
        let input = gather_abstract(&rc, &k, "", (150, 250)).claims.join("\n");
        for wanted in ["Background: Routine screening", "Gap: Although examples", "Strategy: In principle", "0.12", "0.14"] {
            assert!(input.contains(wanted), "{wanted}: {input}");
        }
        assert!(!input.contains("remains unclear") && !input.contains("0.999"));
    }

    #[test]
    fn a_called_back_line_keeps_its_words_without_its_marks() {
        assert_eq!(unmarked("In Table~\\ref{tab:a}, neither differed (Fig.~\\ref{fig:b}, Table~\\ref{tab:c}) \\cite{x}."), "In the table, neither differed .");
    }

    #[test]
    fn a_pair_is_called_back_whole_or_in_words() {
        let (rc, mut k) = study();
        k.para_mut("r1").unwrap().text = "Tuning moved the widget score. It was 0.91 for part A, whereas part B dropped to 0.62. Before tuning, that part reached 0.89.".into();
        let first = gather_discussion(&rc, &k, k.para("d1").unwrap(), vec![], "").results[0].0.clone();
        assert!(first.contains("dropped to 0.62. Before tuning, that part reached 0.89.") && first.contains("0.91 for part A"), "{first}");
        let later = gather_discussion(&rc, &k, k.para("d2").unwrap(), vec![], "").results[0].0.clone();
        assert_eq!(later, "Tuning moved the widget score.");
        k.para_mut("r1").unwrap().text = "A gave 0.91 and B 0.84.".into();
        assert_eq!(gather_discussion(&rc, &k, k.para("d2").unwrap(), vec![], "").results[0].0, "CARD_CLAIM.");
    }

    #[test]
    fn a_deviation_is_one_sentence_and_the_diary_goes_to_the_warnings() {
        let mut rc = record();
        rc.entries = vec![Entry { kind: "disclosure".into(), text: "One protocol deviation occurred at unblinding on March 3, 2030. The script halted and the log showed a metric. It was run again, with no analytical choices altered.".into(), sources: vec![], ..Default::default() }];
        assert_eq!(disclosures(&rc), ["One protocol deviation occurred at unblinding, with no analytical choices altered."]);
        let left = left_to_the_record(&rc).join(" ");
        assert!(left.contains("March 3, 2030") && left.contains("log showed"), "{left}");
    }

    #[test]
    fn intro_builds_one_argument_and_related_work_does_not_announce_our_study() {
        let (rc, mut k) = study();
        let ws = tempfile::tempdir().unwrap();
        let root = leaf(ws.path(), "common").unwrap();
        for (kind, name) in [("Exposition", "background"), ("Intro origin", "origin"), ("Intro turn", "turn"), ("Intro design", "design")] {
            let path = chapter_leaf("introduction", kind, "", false).unwrap();
            assert_eq!(path, format!("introduction/{name}"));
            let rule = leaf(ws.path(), path).unwrap();
            let i = gather_introduction(&rc, &k, k.para("i1").unwrap(), vec![], "FORCED_ADVICE", "THESIS");
            let p = prompt(&rule, &root, &i);
            assert!(!p.system.contains("exact percentage") && !p.system.contains("turn on However"));
            assert!(!p.user.contains("FORCED_ADVICE") && !p.user.contains("THESIS"));
            assert!(p.user.contains("A title or key alone supports no result"));
            assert_eq!(chapter_leaf("introduction", kind, "", true), Some("introduction/aim"));
        }
        let aim = gather_introduction(&rc, &k, k.para("i1").unwrap(), vec![], "FORCED_ADVICE", "EFFECT_UNCERTAIN");
        let closing = prompt(&leaf(ws.path(), "introduction/aim").unwrap(), &root, &aim);
        assert!(closing.user.contains("thesis as a contribution") && closing.user.contains("what the design lets us distinguish"));
        assert!(!closing.user.contains("EFFECT_UNCERTAIN") && !closing.user.contains("FORCED_ADVICE"));
        k.sections[0].role = "related".into();
        let path = chapter_leaf("related", "Intro origin", "", true).unwrap();
        let i = gather_introduction(&rc, &k, k.para("i1").unwrap(), vec![], "", "THESIS");
        let p = prompt(&leaf(ws.path(), path).unwrap(), &root, &i);
        assert!(p.system.contains("Related Work") && p.system.contains("same question"));
        assert!(!p.user.contains("THESIS") && !p.user.contains("RECORD_FINDING"));
        assert_eq!(chapter_leaf("introduction", "Intro comparison", "", false), Some(path));
    }

    #[test]
    fn every_carried_rule_stands_in_a_leaf() {
        let ws = tempfile::tempdir().unwrap();
        for (path, rules) in [
            ("common", &["Cover every point", "One term per concept", "Past tense", "Spell out an abbreviation", "Coined compound", "Praise words", "true of any paper", "Seeds", "This and That", "unit and sample size"][..]),
            ("introduction/turn", &["concrete difficulty", "why accepted practice falls short here", "only when relevant", "generic textbook opening", "denominator"]),
            ("introduction/origin", &["why the strategy is plausible"]),
            ("introduction/aim", &["ending on the paper's thesis", "specific, supportable sentence of what the paper holds and why", "never a question or a topic announcement", "Result numbers", "I think"]),
            ("methods/routine", &["data, reference standard, models, training, evaluation, statistics", "Facts only", "exact names of test, model and data", "A wrap-up sentence", "statistical analyses were carried out"]),
            ("methods/decision", &["why for this task, what it buys", "core equation", "every symbol defined"]),
            ("methods/evaluation", &["test, correction and resampling exactly", "Required statements stay"]),
            ("conclusion", &["strongest claims with their main numbers, one honest limitation, one concrete next step", "take-home message, all of it", "Retelling the protocol"]),
            ("abstract", &["primary comparison first", "specific gap", "why a strategy makes sense", "Answer the opening question", "structured objective", "Forced advice", "no command", "journal's structure and word limit", "development data", "not in the text", "No citations", "Spell out every abbreviation", "exploratory"]),
        ] {
            let l = leaf(ws.path(), path).unwrap();
            let all = format!("{} {} {} {}", l.order, l.how, l.check, l.avoid);
            for r in rules {
                assert!(all.contains(r), "{path}: {r}");
            }
        }
    }

    #[test]
    fn shipped_leaves_have_no_hardcoded_word_counts() {
        let ws = tempfile::tempdir().unwrap();
        for (path, _) in SHIPPED {
            let l = leaf(ws.path(), path).unwrap();
            assert!(!l.check.contains("About 140 words") && !l.check.contains("About 90 words"), "{path}: {}", l.check);
        }
    }

    #[test]
    fn evidence_links_do_not_restore_excluded_record_lines_or_duplicate_supplied_ones() {
        let (rc, _) = study();
        let names = super::super::names::Renamer::of(&rc);
        let extra = extra_evidence(&rc.entries[2], &names, "");
        assert!(extra.contains("review board"));
        assert!(!extra.contains("technical contacts"));
        assert!(extra_evidence(&rc.entries[2], &names, &extra).is_empty());
        let supplied = "The research question asked whether public pretraining improves widget detection.";
        let remaining = extra_evidence(&rc.entries[1], &names, supplied);
        assert!(!remaining.contains("research question") && remaining.contains("DeLong"));
        let finding = &rc.entries[4];
        assert_eq!(extra_evidence(finding, &names, ""), finding.text);
    }

    #[test]
    fn methods_prompt_never_instructs_dropping_points_and_flags_unmatched_paras() {
        let (rc, mut k) = study();
        k.sections[1].blocks.push(crate::draft::skeleton::Block {
            id: "m3".into(),
            heading: Some("Calibration Ablation".into()),
            paras: vec![Para {
                id: "m3p".into(),
                kind: "Methods routine".into(),
                say: "校準消融".into(),
                points: vec![crate::draft::skeleton::Point { text: "交代步數對齊消融".into(), ..Default::default() }],
                keywords: vec!["temperature_scaling".into()],
                ..Default::default()
            }],
            ..Default::default()
        });
        let methods: Vec<(&Para, &str)> = k.sections[1].blocks.iter().flat_map(|b| b.paras.iter().map(|p| (p, b.heading.as_deref().unwrap_or_default()))).collect();
        let missing = methods_without_record(&rc, &methods);
        assert_eq!(missing, vec!["m3p".to_string()]);

        let ws = tempfile::tempdir().unwrap();
        let inputs = gather_methods(&rc, &k, k.para("m3p").unwrap(), vec![]);
        let p = prompt(&leaf(ws.path(), "methods/routine").unwrap(), &leaf(ws.path(), "common").unwrap(), &inputs);
        assert!(!p.user.contains("is left out"), "prompt must not tell the model to drop points: {}", p.user);
        assert!(p.user.contains("Cover every point above"), "prompt must instruct covering every point: {}", p.user);

        // Partial coverage: a 2-point paragraph where the record covers only the first point.
        k.sections[1].blocks[0].paras[0].points = vec![
            crate::draft::skeleton::Point { text: "使用 BigSet 900 張預訓練".into(), ..Default::default() },
            crate::draft::skeleton::Point { text: "以 Platt scaling 進行校準".into(), ..Default::default() },
        ];
        let methods2: Vec<(&Para, &str)> = k.sections[1].blocks.iter().flat_map(|b| b.paras.iter().map(|p| (p, b.heading.as_deref().unwrap_or_default()))).collect();
        let partial = methods_uncovered_points(&rc, &methods2);
        assert!(partial.iter().any(|(id, pt)| id == "m1p" && pt.contains("Platt")), "{partial:?}");
        assert!(!partial.iter().any(|(id, pt)| id == "m1p" && pt.contains("BigSet")), "{partial:?}");

        // Post-draft point coverage across chapters (float + concrete anchor).
        let pts = vec![
            crate::draft::skeleton::Point { text: "報告主表結果".into(), floats: vec!["tab:main".into()], ..Default::default() },
            crate::draft::skeleton::Point { text: "說明 AUROC 0.91".into(), ..Default::default() },
            crate::draft::skeleton::Point { text: "交代 Holm 校正".into(), ..Default::default() },
        ];
        let missed = uncovered_points(&pts, "The primary comparison achieved AUROC 0.91 (Table~\\ref{tab:main}).");
        assert_eq!(missed, vec!["交代 Holm 校正".to_string()]);
    }

    #[test]
    fn gather_and_framed_preserve_point_detail_for_writer() {
        let (rc, mut k) = study();
        k.sections[1].blocks[0].paras[0].points = vec![crate::draft::skeleton::Point {
            id: "pt1".into(),
            text: "說明校準方法".into(),
            detail: "包含邏輯斯再校準方程式、聯合估計與期望校準誤差".into(),
            ..Default::default()
        }];
        let ws = tempfile::tempdir().unwrap();
        let inputs = gather_methods(&rc, &k, k.para("m1p").unwrap(), vec![]);
        let p = prompt(&leaf(ws.path(), "methods/routine").unwrap(), &leaf(ws.path(), "common").unwrap(), &inputs);
        assert!(p.user.contains("包含邏輯斯再校準方程式、聯合估計與期望校準誤差"), "point.detail must reach the writer prompt: {}", p.user);
        assert!(p.user.contains("Cover every detail of every bullet point above."), "{}", p.user);
    }

    #[test]
    fn results_rules_invite_grounded_reading_without_fabricating_causes() {
        let ws = tempfile::tempdir().unwrap();
        let line = reason_line(None);
        assert!(line.contains("explain no cause") && line.contains("interpret what the comparison and interval show"), "{line}");
        let main = leaf(ws.path(), "results/main").unwrap();
        assert!(main.how.contains("interpret what the comparison and interval show") && main.avoid.contains("Pure data recitation"), "{main:?}");
        let sec = leaf(ws.path(), "results/secondary").unwrap();
        assert!(sec.how.contains("why this secondary check was run") && sec.avoid.contains("ungrounded causes"), "{sec:?}");
        let common = leaf(ws.path(), "common").unwrap();
        assert!(common.avoid.contains("unhyphenated stacks") && common.avoid.contains("Vague quantifiers") && common.avoid.contains("single-seed"), "{common:?}");
        let lim = leaf(ws.path(), "discussion/limitation").unwrap();
        assert!(lim.avoid.contains("would eliminate or establish the true ceiling"), "{lim:?}");
    }
}
