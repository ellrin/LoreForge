//! What the evidence allows: the text never says more than it.
//!
//! While writing: from the confirmed card, once per card, a few lines per result (what kind of
//! evidence it is, what may and may not be said); each paragraph gets the lines of the results it
//! speaks of, right by them. After writing: each section is read once against those lines, and a
//! sentence that claims more is replaced alone or marked for the author.

use super::candidates::numbers;
use super::card::RecordCard;
use super::oddwords::{number_forms, same_facts};
use super::prompts::json_in;
use super::review::{Repair, Requirement, ReviewReply, ReviewUnit};
use super::rules::{is_main, Basis, Inputs};
use super::skeleton::{Para, Skeleton};
use crate::compose::{json_array, json_object, json_string, Prompt};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeSet;
use std::sync::OnceLock;

pub const LINES_TASK: &str = "pc-claim-lines";
pub const CHECK_TASK: &str = "pc-claim-check";

/// One result's lines.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Line {
    /// The card's label.
    pub label: String,
    pub kind: String,
    pub may: String,
    pub may_not: String,
    /// The card's limits (1-based) that belong to this result.
    pub limits: Vec<usize>,
}

/// Something the author said: the take-home message, a result's reason, another answer.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Said {
    /// What it is about.
    pub about: String,
    /// `suggestion` (the take-home), `conjecture`, `data` (the data support it) or `answer`.
    pub basis: String,
    /// The author's words.
    pub text: String,
    /// The same in English (made with the lines), so a written sentence can be matched to it.
    pub en: String,
}

/// The author's own statements, as stored in the session.
// Without them the check rewrote the author's conclusion into its opposite.
pub fn said(k: Option<&Skeleton>, takeaway: &str) -> Vec<Said> {
    let one = |about: &str, basis: &str, text: &str| Said { about: about.into(), basis: basis.into(), text: text.trim().into(), en: String::new() };
    let mut out = vec![];
    if !takeaway.trim().is_empty() {
        out.push(one("the take-home message", "suggestion", takeaway));
    }
    for p in k.into_iter().flat_map(|k| results_paras(k)) {
        if let Some(r) = p.result_reason.as_ref().filter(|r| r.basis != Basis::None && !r.text.trim().is_empty()) {
            out.push(one(&p.say, if r.basis == Basis::Data { "data" } else { "conjecture" }, &r.text));
        }
    }
    // The selected answer is already represented by result_reason, with its basis.
    // Its UI suffix made it look like a second, independent factual statement.
    for t in k.into_iter().flat_map(|k| k.threads.iter().filter(|t| !k.why.contains_key(&t.id))) {
        for m in t.messages.iter().filter(|m| m.who == "me" && !m.text.trim().is_empty()) {
            if !out.iter().any(|x| x.text == m.text.trim()) {
                out.push(one(&t.question, "answer", &m.text));
            }
        }
    }
    out
}

fn said_block(said: &[Said]) -> String {
    let lines: String = said.iter().enumerate().map(|(k, s)| format!("{}. [{}] {} (about: {}) {}\n", k + 1, s.basis, s.text, s.about.lines().next().unwrap_or_default(), s.en)).collect();
    if lines.is_empty() { lines } else { format!("\n## The author's own statements, with their basis\n{lines}") }
}

/// Tiny prompt that translates only new author statements (`said`) into concise English `en`
/// when stored card lines are reused without re-sending the full card.
// Without this, reusing stored card lines leaves `said[].en` empty and drops the author's reasons in `whole()`.
pub fn own_prompt(said: &[Said]) -> Prompt {
    let system = "Translate each numbered author statement into one concise, neutral academic English sentence, preserving its exact meaning and scope. Use may or might for [conjecture], and keep [suggestion] as a proposal. Return `own` as an array of strings in the exact same order and count. Reply with JSON only.".to_string();
    let user = said_block(said);
    Prompt { system, user }
}

pub fn own_schema() -> Value {
    json_object(&[("own", json_array(json_string()))])
}

pub fn parse_own(reply: &str, expected: usize) -> Result<Vec<String>, String> {
    #[derive(Deserialize)]
    struct Reply {
        own: Vec<String>,
    }
    let r: Reply = json_in(reply)?;
    if r.own.len() != expected {
        return Err(format!("作者語句翻譯筆數不符（預期 {expected}，收到 {}）", r.own.len()));
    }
    Ok(r.own.into_iter().map(|s| s.trim().to_string()).collect())
}

/// Words that carry meaning, cut to their first five letters.
fn content(text: &str) -> BTreeSet<String> {
    const EMPTY: &[&str] = &["that", "this", "these", "those", "with", "from", "than", "their", "which", "when", "what", "into", "also", "only", "because", "therefore", "though", "whereas", "might", "could", "have", "been", "they", "them"];
    text.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| w.len() >= 4 && !EMPTY.contains(w)).map(|w| w.chars().take(5).collect()).collect()
}

/// Most content words of the shorter of the two are in the other.
fn shares_most(a: &str, b: &str) -> bool {
    let (a, b) = (content(a), content(b));
    let both = a.intersection(&b).count();
    both >= 4 && both * 2 >= a.len().min(b.len())
}

/// Worded as a conjecture or a suggestion.
fn hedged(sentence: &str) -> bool {
    sentence.to_lowercase().split(|c: char| !c.is_alphabetic()).any(|w| {
        matches!(w, "may" | "might" | "could" | "worth" | "promising" | "possibly") || ["consider", "appear", "suggest"].iter().any(|s| w.starts_with(s)) && w != "considerable"
    })
}

/// The two differ in modal words and the verb forms they bring, nothing else.
fn modal_only(a: &str, b: &str) -> bool {
    const MODAL: &[&str] = &["should", "must", "need", "to", "consider", "considering", "may", "might", "could", "can", "be", "have", "has", "had", "been", "is", "are", "was", "were", "which"];
    let bare = |s: &str| {
        let mut x: Vec<String> = s.to_lowercase().split_whitespace().map(|w| w.trim_matches(|c: char| c.is_ascii_punctuation() && c != '$' && c != '\\')).filter(|w| !MODAL.contains(w)).map(|w| w.chars().take(5).collect::<String>().trim_end_matches(['s', 'd']).to_string()).collect();
        x.sort();
        x
    };
    bare(a) == bare(b)
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Lines {
    /// [`card_key`] of the card and statements they were made from.
    pub card: String,
    /// The card's part of that key: the planner reads the lines before anything is answered.
    pub of_card: String,
    pub said: Vec<Said>,
    pub results: Vec<Line>,
}

fn entries<'a>(rc: &'a RecordCard, kind: &str) -> Vec<&'a str> {
    rc.entries.iter().filter(|e| e.kind == kind).map(|e| e.text.trim()).collect()
}

/// What the lines are made from: they are made again only when this changes.
pub fn card_key(rc: &RecordCard, said: &[Said]) -> String {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    serde_json::to_string(&(&rc.entries, &rc.cards, &rc.grids, said.iter().map(|s| (&s.basis, &s.text)).collect::<Vec<_>>())).unwrap_or_default().hash(&mut h);
    format!("{:016x}", h.finish())
}

/// Every card, with its table as the program filled it.
fn results_block(rc: &RecordCard) -> String {
    let mut x = String::new();
    for c in &rc.cards {
        x += &format!("\n### {} ({})\nCaption: {}\nClaim: {}\nExceptions: {}\n", c.label, c.kind, c.caption, c.claim, c.exceptions);
        let m = &c.measure;
        if !m.name.is_empty() {
            x += &format!("Measure: {}; {}; better: {}; interval: {}; difference: {}\n", m.name, m.meaning, m.better, m.interval, m.delta);
        }
        for row in rc.grids.get(&c.label).into_iter().flatten() {
            x += &format!("| {} |\n", row.join(" | "));
        }
    }
    // without the disclosures the check took a true ethics approval for an invention and cut it
    for kind in ["population", "method", "metric", "disclosure", "finding"] {
        for e in entries(rc, kind) {
            x += &format!("\n[{kind}] {e}");
        }
    }
    x
}

pub fn lines_prompt(rc: &RecordCard, said: &[Said]) -> Prompt {
    // Each rule below is a way the text said more than the evidence did.
    let system = "You say what each result of a study lets its paper claim, before anything is written. For every card \
(one `### label` each) reply with:\n\
- `kind`: which of these hold: prespecified test, descriptive, exploratory, development only; direction shown, or \
direction undetermined (its interval includes the null, or no interval or test was made); measured, or conjecture (a cause \
or mechanism nobody measured).\n\
- `may`: in at most 25 words of plain English, what a sentence about it may say.\n\
- `may_not`: in at most 25 words, what it must not say.\n\
- `limits`: the numbers of the limits that are about this result only. A limit about the whole study (design, site, \
reference standard, data) belongs to no result: list it nowhere.\n\
The author's own statements are his to make: `may_not` never forbids one worded as a conjecture (may, might, could) or \
a suggestion (worth considering, promising). `own`: each numbered statement as one faithful English sentence (`n`, `en`); \
use may or might for [conjecture] and keep [suggestion] as a proposal. With no statement, return an empty list.\n\
Judge only from the card. A wide interval or low power rules nothing out and shows no equality. \
Reply with JSON only."
        .to_string();
    let limits: String = entries(rc, "limit").iter().enumerate().map(|(k, l)| format!("{}. {l}\n", k + 1)).collect();
    Prompt { system, user: format!("## Limits\n{limits}\n## Results\n{}\n{}", results_block(rc), said_block(said)) }
}

pub fn lines_schema() -> Value {
    let one = json_object(&[
        ("label", json_string()),
        ("kind", json_string()),
        ("may", json_string()),
        ("may_not", json_string()),
        ("limits", json_array(serde_json::json!({ "type": "integer" }))),
    ]);
    let own = json_object(&[("n", serde_json::json!({ "type": "integer" })), ("en", json_string())]);
    json_object(&[("results", json_array(one)), ("own", json_array(own))])
}

pub fn parse_lines(reply: &str, rc: &RecordCard, said: &[Said]) -> Result<Lines, String> {
    #[derive(Deserialize, Default)]
    struct Own {
        #[serde(default)]
        own: Vec<Said2>,
    }
    #[derive(Deserialize)]
    struct Said2 {
        n: usize,
        en: String,
    }
    let mut got: Lines = json_in(reply)?;
    got.said = said.to_vec();
    for x in json_in::<Own>(reply).unwrap_or_default().own {
        if let Some(s) = x.n.checked_sub(1).and_then(|k| got.said.get_mut(k)) {
            s.en = x.en.trim().to_string();
        }
    }
    // a line may not forbid what the author decided to say
    for l in &mut got.results {
        if got.said.iter().any(|s| shares_most(&l.may_not, &s.en)) {
            l.may_not += " (the author's own conjecture or suggestion, worded as one, is allowed)";
        }
    }
    let n = entries(rc, "limit").len();
    got.results.retain_mut(|l| {
        l.limits.retain(|k| (1..=n).contains(k));
        rc.cards.iter().any(|c| c.label == l.label)
    });
    if got.results.is_empty() && !rc.cards.is_empty() {
        return Err("沒有任何結果的宣稱界線".into());
    }
    got.card = card_key(rc, said);
    got.of_card = card_key(rc, &[]);
    Ok(got)
}

/// One result's lines as a writer or a reader gets them; `name` = how the prompt calls it.
fn block(rc: &RecordCard, l: &Line, name: &str) -> String {
    let limits = entries(rc, "limit");
    let mut x = format!("Evidence of {name}: {}\n  May say: {}\n  Must not say: {}\n", l.kind, l.may, l.may_not);
    for k in &l.limits {
        if let Some(t) = k.checked_sub(1).and_then(|k| limits.get(k)) {
            x += &format!("  Limit: {t}\n");
        }
    }
    x
}

fn speaks_of(rc: &RecordCard, floats: &[String], label: &str) -> bool {
    rc.cards.iter().filter(|c| c.label == label).any(|c| floats.iter().any(|f| *f == c.label || c.replaces.contains(f)))
}

fn results_paras(k: &Skeleton) -> Vec<&Para> {
    k.sections.iter().filter(|x| x.role == "results").flat_map(|x| &x.blocks).flat_map(|b| &b.paras).collect()
}

/// The Results paragraphs a Discussion paragraph interprets, the same choice and order as
/// `rules::gather_discussion` makes.
fn interpreted<'a>(k: &'a Skeleton, id: &str) -> Vec<&'a Para> {
    let results = results_paras(k);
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

/// Puts each result's lines by that result in paragraph `p`'s inputs (before any renaming). A
/// limit that belongs to a result some Results paragraph reports goes with it; every other limit,
/// and all of them for a Limitations paragraph, stays with the general limits.
// Without it the limits arrive as one long block at the end and the text claims past them.
pub fn place(lines: &Lines, rc: &RecordCard, k: &Skeleton, p: &Para, limitation: bool, inputs: &mut Inputs) {
    if !limitation {
        let reported: BTreeSet<usize> = lines
            .results
            .iter()
            .filter(|l| results_paras(k).iter().any(|r| speaks_of(rc, &r.floats, &l.label)))
            .flat_map(|l| l.limits.iter().copied())
            .collect();
        let moved: BTreeSet<&str> = entries(rc, "limit").into_iter().enumerate().filter(|(k, _)| reported.contains(&(k + 1))).map(|x| x.1).collect();
        inputs.limits.retain(|l| !moved.contains(l.as_str()));
    }
    let caption = |label: &str| rc.card(label).map(|c| c.caption.trim().to_string()).unwrap_or_default();
    if inputs.section != "Discussion" {
        for l in lines.results.iter().filter(|l| speaks_of(rc, &p.floats, &l.label)) {
            inputs.card += &block(rc, l, &format!("\\ref{{{}}}", l.label));
        }
        return;
    }
    // under the result it belongs to; no \ref there, Discussion does not cite tables again
    let mut said = BTreeSet::new();
    let results = interpreted(k, &p.id);
    for (k, r) in results.iter().enumerate() {
        for l in lines.results.iter().filter(|l| speaks_of(rc, &r.floats, &l.label)) {
            if let (true, Some(x)) = (said.insert(l.label.clone()), inputs.results.get_mut(k)) {
                x.0 += &format!("\n  {}", block(rc, l, &format!("\"{}\"", caption(&l.label))).trim_end().replace('\n', "\n  "));
            }
        }
    }
}

/// Every result's lines and the limits that belong to none: for the Abstract and the Conclusion,
/// which speak of the whole study.
pub fn whole(lines: &Lines, rc: &RecordCard) -> String {
    let mut x = String::from("\nEach sentence about a result stays within that result's lines:\n");
    for l in &lines.results {
        x += &block(rc, l, &format!("\"{}\"", rc.card(&l.label).map(|c| c.caption.trim()).unwrap_or_default()));
    }
    let owned: BTreeSet<usize> = lines.results.iter().flat_map(|l| l.limits.iter().copied()).collect();
    let rest: Vec<&str> = entries(rc, "limit").into_iter().enumerate().filter(|(k, _)| !owned.contains(&(k + 1))).map(|x| x.1).collect();
    if !rest.is_empty() {
        x += &format!("Limits on what may be claimed:\n{}\n", rest.join("\n"));
    }
    // Old cached translations may have lost their modal verb. Keep the basis next to each line.
    let own: Vec<_> = lines.said.iter().map(|s| {
        let text = if s.en.trim().is_empty() { &s.text } else { &s.en };
        format!("[{}] {text}", s.basis)
    }).collect();
    if !own.is_empty() {
        x += &format!("The author's own statements. Even if the translation sounds certain, use may or might for [conjecture]. A [suggestion] is a proposal, never a measured result:\n{}\n", own.join("\n"));
    }
    x
}

// ── the statistical methods the reported results used ─────

/// Who says a method was used, the one that wins first.
// A development plan's method was written into the paper as done: the record it stood in was older work.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MethodSource {
    /// The confirmed card: its shared entries, a measure's interval, a table note.
    Card,
    /// The hand-off record written for this study.
    Handoff,
    /// The raw file the results stand in.
    ResultFile,
    /// Any other record: it supports, but never beats the three above.
    Other,
    /// A plan or an earlier development experiment: no evidence for a reported result.
    Development,
}

/// One method as one place says it was used.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReportedMethod {
    /// Canonical English name, e.g. `BCa bootstrap`, `DeLong test`, `Holm correction`.
    pub method: String,
    /// `interval`, `test`, `correction`, `calibration`, `power`, `agreement` or `model`.
    pub family: String,
    /// The measures the sentence names (`AUROC`, `proportion`, …); empty: all it does not say otherwise.
    pub measures: Vec<String>,
    /// `test`, `validation`, `external`, `development` or empty.
    pub data: String,
    pub source: MethodSource,
    /// `card tab:x`, `card metric` or `file#heading`.
    pub at: String,
    /// The sentence that says it.
    pub said: String,
}

/// A clause that claims a method as used which nothing reported supports.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MethodClaim {
    /// Copied from the checked text, cite commands and all, so that it can be found and cut.
    pub clause: String,
    pub method: String,
    /// What the reported results used for the same family and measures; empty: nothing says.
    pub instead: Vec<String>,
    /// Where `instead` stands; empty when nothing says.
    pub at: String,
    /// True: the clause may be cut, something reported says otherwise. False: only tell the author.
    pub remove: bool,
    /// Traditional Chinese, for the job warnings.
    pub why: String,
}

/// (name, family, how a text names it).
const METHODS: &[(&str, &str, &str)] = &[
    ("BCa bootstrap", "interval", r"(?-u:\b)BCa(?-u:\b)|(?i:bias[- ]corrected,? (?:and )?accelerated)|偏差校正(?:與)?加速"),
    ("percentile bootstrap", "interval", r"(?i:percentile[- ](?:[a-z]+[- ]){0,3}?(?:bootstrap|interval))|百分位(?:數)?(?:法|拔靴|區間)"),
    (BOOTSTRAP, "interval", r"(?i:bootstrap)|拔靴|自助法"),
    // Wilson is also a surname: only an interval or a method of that name counts.
    ("Wilson interval", "interval", r"Wilson(?:'s)?\s*(?:(?:19|20)\d{2}\s*)?(?:score\s*)?(?:binomial\s*)?(?:confidence\s*)?(?:interval|method|CI|法|方法|區間|信賴)|method of Wilson"),
    ("Clopper–Pearson interval", "interval", r"Clopper|(?i:exact binomial (?:confidence )?interval)"),
    ("Agresti–Coull interval", "interval", r"Agresti"),
    ("Wald interval", "interval", r"Wald\s*(?:interval|CI|區間)|(?i:normal[- ]approximation (?:confidence )?interval)"),
    ("DeLong test", "test", r"(?i:delong)"),
    ("McNemar test", "test", r"(?i:mcnemar)"),
    ("t test", "test", r"(?-u:\b)t[- ]tests?(?-u:\b)|t\s*檢定"),
    ("Wilcoxon test", "test", r"Wilcoxon|Mann[-– ]+Whitney|(?i:signed[- ]rank)"),
    ("chi-square test", "test", r"(?i:chi[- ]squared?)|χ\^?\{?2|卡方"),
    ("Fisher exact test", "test", r"Fisher(?:'s)? exact|Fisher\s*精確"),
    ("permutation test", "test", r"(?i:permutation test)|置換檢定|排列檢定"),
    ("analysis of variance", "test", r"(?-u:\b)ANOVA(?-u:\b)|(?i:analysis of variance)|變異數分析"),
    ("log-rank test", "test", r"(?i:log[- ]rank)"),
    ("Holm correction", "correction", r"(?-u:\b)Holm(?-u:\b)"),
    ("Bonferroni correction", "correction", r"(?i:bonferroni)"),
    ("Benjamini–Hochberg correction", "correction", r"Benjamini|(?i:false discovery rate)"),
    // Reporting a slope and intercept does not say how they were estimated.
    ("joint estimation of slope and intercept", "joint fit", r"(?i:(?:jointly|simultaneously) (?:estimat\w*|fit\w*)|joint estimation of).{0,30}(?:intercept.{0,32}slope|slope.{0,32}intercept)|(?:intercept.{0,32}slope|slope.{0,32}intercept).{0,24}(?:estimated jointly|jointly estimated|fitted jointly)|(?i:intercept (?:was |is )?(?:jointly estimated|estimated jointly|jointly fitted) with (?:the )?slope)|截距(?:採用?|以|為|係以)?(?:聯合|共同)估計|(?:聯合|共同)(?:之|的)?(?:校準)?截距|(?:jointly|simultaneously) (?:estimated|fitted) (?:logistic )?(?:calibration )?intercept|(?:聯合|同時|共同)估計(?:之|的)?(?:邏輯)?(?:再)?(?:校準)?截距|(?:聯合|同時|共同)估計.{0,8}(?:截距.{0,8}斜率|斜率.{0,8}截距)|(?:截距.{0,8}斜率|斜率.{0,8}截距).{0,8}(?:聯合|同時|共同)估計"),
    // A reference to a metric cannot establish use of a modified estimator.
    ("modified integrated calibration index", "modified index", r"(?i:(?:modified|adapted|revised)(?: version of (?:the )?)? ?(?:integrated calibration index|ICI\b)|(?:integrated calibration index|ICI)(?: was)? (?:modified|adapted|revised))|(?:改良|修正|修改)(?:版|後的|的)?\s*(?:整合校準指(?:數|標)|ICI)|(?:整合校準指(?:數|標)|ICI)(?:之|的)?(?:修正|改良|修改)版"),
    // A modified error estimator needs separate support even when the source names an index.
    ("modified expected calibration error", "modified error", r"(?i:(?:modified|adapted|revised) (?:expected calibration error|ECE\b)|(?:expected calibration error|ECE) (?:was )?(?:modified|adapted|revised))|(?:改良|修正|修改)(?:版|後的|的)?\s*(?:期望校準誤差|預期校準誤差|ECE)|(?:期望校準誤差|預期校準誤差|ECE)(?:(?:之|的)?(?:修正|改良|修改)版|(?:係|為)?(?:改寫|修改|改編)自)"),
    ("Platt calibration", "calibration", r"(?-u:\b)Platt(?-u:\b)"),
    ("temperature scaling", "calibration", r"(?i:temperature scaling)|溫度縮放"),
    ("isotonic regression", "calibration", r"(?i:isotonic)"),
    ("logistic recalibration", "calibration", r"(?i:logistic (?:re)?calibration)|邏輯(?:再)?校準"),
    ("Hosmer–Lemeshow test", "calibration", r"Hosmer"),
    ("Hanley–McNeil method", "power", r"Hanley"),
    ("Cohen's kappa", "agreement", r"(?i:kappa)|κ"),
    ("intraclass correlation", "agreement", r"(?i:intraclass correlation)|(?-u:\b)ICC(?-u:\b)"),
    ("logistic regression", "model", r"(?i:logistic regression)|邏輯斯?迴歸"),
    ("linear regression", "model", r"(?i:linear regression)|線性迴歸"),
    ("Cox regression", "model", r"(?-u:\b)Cox(?-u:\b)|(?i:proportional[- ]hazards)"),
    ("mixed-effects model", "model", r"(?i:mixed[- ]effects?)|混合效應"),
];
const BOOTSTRAP: &str = "bootstrap";

/// What a method may be for, as a sentence names it.
const MEASURES: &[(&str, &str)] = &[
    ("proportion", r"(?i:proportions?|sensitivit|specificit|(?-u:\b)rates?(?-u:\b)|predictive values?|prevalence)|(?-u:\b)(?:PPV|NPV)(?-u:\b)|比例|敏感度|特異度|預測值|盛行率"),
    ("AUROC", r"AUROC|(?-u:\b)AUCs?(?-u:\b)|ROC curve|曲線下面積"),
    ("AUPRC", r"AUPRC|(?i:average precision)"),
    ("difference", r"(?i:differences?)|Δ|\\Delta|差值|差異"),
    ("calibration", r"(?i:calibration|(?-u:\b)slopes?(?-u:\b)|intercept)|校準|斜率|截距"),
    ("FROC", r"FROC"),
];

fn re(pattern: &str) -> Regex {
    Regex::new(pattern).expect("pattern")
}

fn method_patterns() -> &'static [(&'static str, &'static str, Regex)] {
    static ALL: OnceLock<Vec<(&str, &str, Regex)>> = OnceLock::new();
    ALL.get_or_init(|| METHODS.iter().map(|&(name, family, p)| (name, family, re(p))).collect())
}

fn measures_in(text: &str) -> Vec<String> {
    static ALL: OnceLock<Vec<(&str, Regex)>> = OnceLock::new();
    let all = ALL.get_or_init(|| MEASURES.iter().map(|&(name, p)| (name, re(p))).collect());
    all.iter().filter(|(_, r)| r.is_match(text)).map(|(name, _)| name.to_string()).collect()
}

fn command() -> &'static Regex {
    static CMD: OnceLock<Regex> = OnceLock::new();
    CMD.get_or_init(|| re(r"\\(?:[a-zA-Z]*cite[a-zA-Z]*|ref|eqref|autoref|label)\*?(?:\[[^\]]*\])*\{[^}]*\}"))
}

/// Cite and reference commands as filler of the same length: a key is no method name.
fn blanked(text: &str) -> String {
    command().replace_all(text, |c: &regex::Captures| "_".repeat(c[0].len())).into_owned()
}

/// The cite and reference commands of a text, in order.
fn commands(text: &str) -> Vec<&str> {
    command().find_iter(text).map(|m| m.as_str()).collect()
}

/// Byte ranges of the sentences of `text`, or with `commas` of its clauses, ends and blanks left out.
fn spans(text: &str, commas: bool) -> Vec<(usize, usize)> {
    let chars: Vec<(usize, char)> = text.char_indices().collect();
    let (mut out, mut start, mut depth, mut math) = (Vec::new(), 0usize, 0i32, false);
    let mut push = |from: usize, to: usize| {
        let part = &text[from..to];
        let a = from + (part.len() - part.trim_start().len());
        let b = from + part.trim_end().len();
        if a < b {
            out.push((a, b));
        }
    };
    for (k, &(i, c)) in chars.iter().enumerate() {
        let before = if k > 0 { chars[k - 1].1 } else { ' ' };
        let after = chars.get(k + 1).map_or(' ', |x| x.1);
        match c {
            '$' if before != '\\' => math = !math,
            '(' | '{' | '（' => depth += 1,
            ')' | '}' | '）' => depth -= 1,
            _ => {}
        }
        let end = match c {
            '。' | '！' | '？' | '；' | '\n' => true,
            ';' => depth <= 0 && !math,
            '.' | '?' | '!' => {
                let low = text[start..i + 1].to_ascii_lowercase();
                depth <= 0 && !math && after.is_whitespace() && !["e.g.", "i.e.", " al.", " vs.", "approx.", " fig.", " eq.", " no."].iter().any(|a| low.ends_with(a))
            }
            ',' => commas && depth <= 0 && !math && !(before.is_ascii_digit() && after.is_ascii_digit()),
            '，' => commas && depth <= 0 && !math,
            _ => false,
        };
        if end {
            push(start, i);
            start = i + c.len_utf8();
        }
    }
    push(start, text.len());
    out
}

/// Planned work and other people's work: no claim of what this study did.
fn not_ours(sentence: &str) -> bool {
    static R: OnceLock<Regex> = OnceLock::new();
    R.get_or_init(|| {
        re(r"(?i)(?-u:\b)(?:will|would|should|future|others|et al)(?-u:\b)|(?-u:\b)(?:previous|prior|earlier|existing) (?:stud|work|research|report)|the literature|reported by|未來|後續研究|擬於|將會|先前研究|既往研究|過去研究|前人|他人|文獻")
    })
    .is_match(sentence)
}

/// A clause that says the method at `at..end` was not used.
fn denied(clause: &str, at: usize, end: usize) -> bool {
    static BEFORE: OnceLock<Regex> = OnceLock::new();
    static AFTER: OnceLock<Regex> = OnceLock::new();
    let before = BEFORE.get_or_init(|| re(r"(?i)(?-u:\b)(?:no|not|without|neither|nor|never|rather than|instead of)(?-u:\b)|未(?:使用|採用|做|進行|以|納入)|不(?:做|使用|採|以|進|納入)|沒有(?:使用|採用|做|進行)|無需|而非|並非"));
    let after = AFTER.get_or_init(|| re(r"(?i)(?:was|were|is|are) not (?:used|applied|performed)|未(?:使用|採用)|不(?:使用|採用)"));
    // A contrast inside a completed aside does not negate the next method.
    // Leave a parenthesis containing the matched method intact on both sides.
    static ASIDE: OnceLock<Regex> = OnceLock::new();
    let aside = ASIDE.get_or_init(|| re(r"\([^()]*\)|（[^（）]*）"));
    before.is_match(&aside.replace_all(&clause[..at], " ")) || after.is_match(&aside.replace_all(&clause[end..], " "))
}

/// One method found in a text: the clause and sentence it stands in (byte ranges) and what it is for.
struct Mention {
    method: &'static str,
    family: &'static str,
    measures: Vec<String>,
    clause: (usize, usize),
    sentence: (usize, usize),
}

// Keep the original offsets for attribution and cutting. Only match on a
// shortened copy when inline equations separate the names of the fitted terms.
fn method_in_clause(family: &str, pattern: &Regex, clause: &str) -> bool {
    let stated = |text: &str| pattern.find_iter(text).any(|m| !denied(text, m.start(), m.end()));
    if stated(clause) { return true; }
    if family == "joint fit" && clause.contains('$') {
        static MATH: OnceLock<Regex> = OnceLock::new();
        let math = MATH.get_or_init(|| re(r"\s*\$[^$\n]+\$\s*"));
        return stated(&math.replace_all(clause, " "));
    }
    if family == "modified error" && clause.contains("改寫") {
        // The adaptation may be attributed within the metric's own parentheses.
        static ASIDE: OnceLock<Regex> = OnceLock::new();
        let aside = ASIDE.get_or_init(|| re(r"(?:期望校準誤差|預期校準誤差|ECE)\s*[（(][^（）()]*?(?:積分校準指標|整合校準指數|整合校準指標|ICI)(?:之|的)?(改寫)[^（）()]*[）)]"));
        return aside.captures_iter(clause).any(|c| {
            let m = c.get(1).unwrap();
            !denied(clause, m.start(), m.end())
        });
    }
    false
}

fn mentions(text: &str) -> Vec<Mention> {
    let plain = blanked(text);
    let mut out = Vec::new();
    for sentence in spans(&plain, false) {
        let whole = &plain[sentence.0..sentence.1];
        if not_ours(whole) {
            continue;
        }
        for (a, b) in spans(whole, true) {
            let clause = &whole[a..b];
            let mut found: Vec<(&str, &str)> = method_patterns()
                .iter()
                .filter(|(_, family, r)| method_in_clause(family, r, clause))
                .map(|&(name, family, _)| (name, family))
                .collect();
            // "ECE, adapted from the ICI, ..." puts the estimator in its own
            // clause. Only flag that aside, preserving the reported metric.
            if a > 0 && clause.to_ascii_lowercase().starts_with("adapted from ") {
                static ECE: OnceLock<Regex> = OnceLock::new();
                static SOURCE: OnceLock<Regex> = OnceLock::new();
                let metric = ECE.get_or_init(|| re(r"(?i)\b(?:expected calibration error(?:\s*\(ECE\))?|ECE)\s*,\s*$"));
                let source = SOURCE.get_or_init(|| re(r"(?i)^adapted from (?:the )?(?:integrated calibration index|ICI)\b"));
                if source.is_match(clause) && metric.find(&whole[..a]).is_some_and(|m| !denied(&whole[..a], m.start(), m.end())) {
                    found.push(("modified expected calibration error", "modified error"));
                }
            }
            // "a BCa bootstrap" names one method, not two.
            if found.iter().any(|(n, _)| *n != BOOTSTRAP && n.ends_with(BOOTSTRAP)) {
                found.retain(|(n, _)| *n != BOOTSTRAP);
            }
            let mut measures = measures_in(clause);
            if measures.is_empty() {
                measures = measures_in(whole);
            }
            // The clause as the text has it, cite commands and all.
            let at = (sentence.0 + a, sentence.0 + b);
            out.extend(found.into_iter().map(|(method, family)| Mention { method, family, measures: measures.clone(), clause: at, sentence }));
        }
    }
    out
}

/// Which data a sentence speaks of.
fn data_of(sentence: &str) -> &'static str {
    let low = sentence.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| low.contains(w));
    if has(&["external", "外部"]) {
        "external"
    } else if has(&["develop", "開發"]) {
        "development"
    } else if has(&["validation", "驗證"]) {
        "validation"
    } else if has(&["test set", "locked test", "held-out", "測試"]) {
        "test"
    } else {
        ""
    }
}

fn add_said(out: &mut Vec<ReportedMethod>, text: &str, source: MethodSource, at: &str, measure: &str) {
    for m in mentions(text) {
        let said = text[m.sentence.0..m.sentence.1].to_string();
        let measures = if m.measures.is_empty() { measures_in(measure) } else { m.measures };
        let new = ReportedMethod { method: m.method.into(), family: m.family.into(), measures, data: data_of(&said).into(), source, at: at.into(), said };
        if !out.iter().any(|o| o.method == new.method && o.measures == new.measures && o.data == new.data && o.source == new.source && o.at == new.at) {
            out.push(new);
        }
    }
}

/// Every method the card and the records say was used. `records` = `(file name, text)`.
pub fn reported_methods(rc: &RecordCard, records: &[(&str, &str)]) -> Vec<ReportedMethod> {
    static DEV: OnceLock<Regex> = OnceLock::new();
    static BACKGROUND: OnceLock<Regex> = OnceLock::new();
    let dev = DEV.get_or_init(|| re(r"(?i)develop|pilot|(?:^|[^a-z])dev(?:[^a-z]|$)|開發|舊紀錄|沿用|先導"));
    let background = BACKGROUND.get_or_init(|| re(r"(?i)citation|external examples|related work|文獻|引用"));
    let mut out = Vec::new();
    // An unconfirmed card is still the model's: it supports, and beats nothing.
    let card = if rc.confirmed { MethodSource::Card } else { MethodSource::Other };
    for e in &rc.entries {
        add_said(&mut out, &e.text, card, &format!("card {}", e.kind), "");
    }
    for c in &rc.cards {
        for text in [&c.measure.name, &c.measure.interval].into_iter().chain(&c.notes) {
            add_said(&mut out, text, card, &format!("card {}", c.label), &c.measure.name);
        }
    }
    for &(file, text) in records {
        let title = text.lines().find(|l| l.starts_with("# ")).unwrap_or("");
        let named = format!("{file} {title}").to_lowercase();
        let has = |words: &[&str]| words.iter().any(|w| named.contains(w));
        let of_file = if has(&["handoff", "hand-off", "交接"]) {
            MethodSource::Handoff
        } else if has(&["table", "result", "表格", "結果"]) {
            MethodSource::ResultFile
        } else {
            MethodSource::Other
        };
        // The headings above a line: a subsection of the development record is development too.
        let mut heads: Vec<(usize, &str)> = Vec::new();
        for line in text.lines() {
            let level = line.len() - line.trim_start_matches('#').len();
            if level > 0 && line[level..].starts_with(' ') {
                heads.retain(|h| h.0 < level);
                heads.push((level, line[level..].trim()));
                continue;
            }
            if heads.iter().any(|h| background.is_match(h.1)) {
                continue;
            }
            let old = dev.is_match(file) || heads.iter().any(|h| dev.is_match(h.1));
            let source = if old { MethodSource::Development } else { of_file };
            let at = heads.last().map_or_else(|| file.to_string(), |h| format!("{file}#{}", h.1));
            add_said(&mut out, line, source, &at, "");
        }
    }
    out.sort_by_key(|m| m.source);
    out
}

/// The clauses of `text` (paper English or the skeleton's Chinese) that claim a method as used
/// which `reported` does not support. Planned work, other people's work and denials claim nothing.
pub fn unsupported_methods(text: &str, reported: &[ReportedMethod]) -> Vec<MethodClaim> {
    let found = mentions(text);
    let judged: Vec<Option<MethodClaim>> = found.iter().map(|m| judge(text, m, reported)).collect();
    let mut out: Vec<MethodClaim> = Vec::new();
    for (m, claim) in found.iter().zip(&judged) {
        let Some(mut claim) = claim.clone() else { continue };
        // A clause that also holds a supported method cannot be cut.
        if found.iter().zip(&judged).any(|(o, j)| o.clause == m.clause && j.is_none()) {
            claim.remove = false;
        }
        // A trailing comparison with the fixed-slope convention depends on the
        // unverified fit. Keep it in the warning, never as an orphaned instruction.
        if m.family == "joint fit" {
            static CONVENTION: OnceLock<Regex> = OnceLock::new();
            let convention = CONVENTION.get_or_init(|| re(r"^，\s*(?:有別於|不同於)固定斜率(?:為\s*(?:1|一))?\s*(?:之|的)(?:慣例|做法)\s*$"));
            let tail = &text[m.clause.1..m.sentence.1];
            if convention.is_match(tail) {
                claim.clause.push_str(tail);
            }
        }
        if !out.iter().any(|o| o.clause == claim.clause && o.method == claim.method) {
            out.push(claim);
        }
    }
    out
}

fn judge(text: &str, m: &Mention, reported: &[ReportedMethod]) -> Option<MethodClaim> {
    static DEV_DATA: OnceLock<Regex> = OnceLock::new();
    let dev_data = DEV_DATA.get_or_init(|| re(r"(?i)develop|validation (?:set|data|cohort)|internal validation|開發|驗證集"));
    // A development record speaks for development results only.
    let of_dev = dev_data.is_match(&text[m.sentence.0..m.sentence.1]);
    let usable = || reported.iter().filter(move |r| of_dev || r.source != MethodSource::Development);
    let same = |r: &ReportedMethod| r.method == m.method || (m.method == BOOTSTRAP && r.method.ends_with(BOOTSTRAP));
    let shared = |r: &ReportedMethod| r.measures.iter().any(|x| m.measures.contains(x));
    // Another method of the same family for what this clause is about; plain "bootstrap" says nothing against.
    let mut others: Vec<&ReportedMethod> = usable().filter(|r| r.family == m.family && !same(r) && r.method != BOOTSTRAP && (r.measures.is_empty() || shared(r))).collect();
    others.sort_by_key(|r| (r.source, !shared(r)));
    let best = usable().filter(|r| same(r)).map(|r| r.source).min();
    // One measure has one kind of interval: a higher authority naming another one wins.
    let beaten = !of_dev && m.family == "interval" && best.is_some_and(|b| others.first().is_some_and(|o| o.source < b));
    if best.is_some() && !beaten {
        return None;
    }
    let top = others.first().map(|o| o.source);
    let mut instead: Vec<String> = Vec::new();
    for o in others.iter().filter(|o| Some(o.source) == top) {
        if !instead.contains(&o.method) {
            instead.push(o.method.clone());
        }
    }
    let at = others.first().map(|o| o.at.clone()).unwrap_or_default();
    // The study's own hand-off or result file against the card: the author decides.
    let conflict = best.is_some_and(|b| b <= MethodSource::ResultFile);
    let remove = !conflict && !instead.is_empty() && (m.family == "interval" || others.iter().any(|o| shared(o)));
    let name = m.method;
    let old = reported.iter().any(|r| same(r) && r.source == MethodSource::Development);
    let why = if conflict {
        format!("「{name}」和 {at} 寫的 {} 不一致，程式不代為決定，請確認哪個是實際做法", instead.join("、"))
    } else {
        let found_in = if old { "只出現在開發期紀錄" } else { "卡片、交接檔與結果檔都沒寫" };
        let used = if instead.is_empty() { "請確認是否真的用過".to_string() } else { format!("{at} 寫的是 {}", instead.join("、")) };
        format!("「{name}」沒有本研究的依據（{found_in}）；{used}")
    };
    Some(MethodClaim { clause: text[m.clause.0..m.clause.1].to_string(), method: name.into(), instead, at, remove, why })
}

// ── after writing ─────────────────────────────────────────

/// One sentence that claims more than its evidence.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default)]
pub struct Flag {
    pub para: String,
    pub sentence: String,
    /// Traditional Chinese, for the author.
    pub why: String,
    pub fix: String,
}

/// The section's paragraphs `(id, text)` read against the evidence. `cited` = one line per work
/// the paper cites.
pub fn check_prompt(rc: &RecordCard, lines: &Lines, cited: &[String], lab: &[String], paras: &[(&str, &str)]) -> Prompt {
    // Each rule is a fault seen in a written paper; the last two keep careful sentences unflagged.
    let system = "You read one section of a research paper against its evidence, and name only the sentences that \
claim more than the evidence does:\n\
1. More than the result's lines allow, or past a limit. Check the comparison set before accepting a superlative. A pairwise win is no overall rank. Preserve nested counts, including the number of groups per model. An inconclusive primary contrast cannot support preferring a secondary model.\n\
2. A statistic read backwards or too far. Low power or a wide interval rules nothing out. An interval that includes the \
null shows no direction: such results do not agree in direction, support an effect, or show equality, little effect or \
being consistent with no true difference. An \
interval that excludes a value is not compatible or closely aligned with that value. An undetermined or \
non-significant result does not show that something helps little or offers limited benefit.\n\
3. A conjecture written as fact: a cause, mechanism or transfer nobody measured, stated with because, shows, indicating, \
steered or the like, and no may, might or could.\n\
4. A finding put into a cited work's mouth, a comparison with a cited work that \
measured something else, a count given to another group than the author's note gives it to, or a cited work's sample size \
or count given without what was found in it (`fix` may then drop that count).\n\
5. A practical claim (can replace, ready for use, safe) the study did not test, or a recommendation worded as an order \
(should, must, need to) where the author's own is a suggestion: `fix` changes the order to may consider.\n\
6. Something done, found or counted that the evidence does not hold, a sum of counts it gives apart, a number given to another model, group, threshold or \
data set than the evidence gives it to, or a step put before or after another when it was the other way round. Take every \
number in turn: find the evidence line that holds it and compare model, group, threshold, data set and analysis; two numbers \
of different analyses never explain each other. A fall or rise is of one model, before and after, under one condition (image resolution, threshold, data): a value the \
evidence gives at two conditions is compared at the same one, and `fix` then takes that value from the evidence. An effect of a limit goes \
the way the limit says.\n\
7. A person, group or method called by another word than the evidence uses for it (`fix` puts the evidence's word).\n\
8. An instruction to the writer copied into the text (a thing must not appear, must always be called, cannot be claimed in \
the abstract): `fix` keeps the fact and drops the instruction. The same for a program's verdict told as a result (passed verification, \
zero flags): `fix` says what was found instead.\n\
9. A word listed under Laboratory words, wherever it stands and however careful the sentence: `fix` says the same with \
the evidence's name for the thing, or in ordinary words.\n\
The author's own statements (listed with their basis) are his to make. A sentence that carries one is right when it is \
worded as a conjecture (may, might, could) or a suggestion (worth considering, can be considered first, promising), or \
when its basis is data: never name it. When it is worded as a measured fact, the only correction is the modal word, \
keeping the author's meaning.\n\
A descriptive comparison whose interval lies wholly on one side may be called higher or better (outperformed) when the \
paragraph or section says it is descriptive: do not ask each sentence to say there was no formal test.\n\
A sentence that is already careful (says may or might, says the direction is undetermined, or states a number as the \
evidence has it) is not named, but a may on one part of a sentence does not excuse another part. A matter of style, order or completeness is not named. When in doubt, leave it.\n\
For each named sentence: `para` = its paragraph id; `sentence` = the whole sentence copied exactly; `why` = one short \
clause in Traditional Chinese; `fix` = the smallest change of that one sentence that the evidence allows, keeping every \
number, \\ref, \\cite and name exactly, adding no statement and no name or abbreviation the sentence lacks (a name of the \
evidence only where the sentence names the wrong thing), in English \
that reads well on its own, with no new punctuation beyond periods and commas. Reply with JSON only; no \
sentence to name: {\"flags\":[]}."
        .to_string();
    let mut user = String::from("## Evidence\n");
    user += &results_block(rc);
    user += "\n\n## What each result allows\n";
    user += &whole(lines, rc);
    if !cited.is_empty() {
        user += &format!("\n## Cited works (all that is known of each)\n{}\n", cited.join("\n"));
    }
    user += &said_block(&lines.said);
    if !lab.is_empty() {
        user += &format!("\n## Laboratory words\n{}\n", lab.join(", "));
    }
    user += "\n## The section\n";
    for (id, text) in paras {
        user += &format!("\n### {id}\n{text}\n");
    }
    Prompt { system, user }
}

pub fn check_schema() -> Value {
    let one = json_object(&[("para", json_string()), ("sentence", json_string()), ("why", json_string()), ("fix", json_string())]);
    json_object(&[("flags", json_array(one))])
}

pub fn parse_flags(reply: &str) -> Result<Vec<Flag>, String> {
    #[derive(Deserialize)]
    struct Reply {
        flags: Vec<Flag>,
    }
    Ok(json_in::<Reply>(reply)?.flags)
}

/// Where `sentence` stands in `text`, whatever its line breaks.
pub fn locate(text: &str, sentence: &str) -> Option<(usize, usize)> {
    let words: Vec<&str> = sentence.split_whitespace().collect();
    let first = *words.first()?;
    let mut from = 0;
    loop {
        let a = from + text[from..].find(first)?;
        let mut b = a;
        if words.iter().all(|w| {
            let rest = text[b..].trim_start();
            let hit = rest.starts_with(w);
            if hit {
                b = text.len() - rest.len() + w.len();
            }
            hit
        }) {
            return Some((a, b));
        }
        from = a + first.len();
    }
}

/// The names in a sentence: words with an inner capital or a digit among letters, and capitalised
/// words that do not open it.
fn names(sentence: &str) -> BTreeSet<String> {
    let mut plain = sentence.replace('~', " ");
    for cmd in ["\\ref{", "\\cite{"] {
        while let Some(a) = plain.find(cmd) {
            let b = plain[a..].find('}').map_or(plain.len(), |b| a + b + 1);
            plain.replace_range(a..b, " ");
        }
    }
    plain
        .split_whitespace()
        .map(|w| w.trim_matches(|c: char| !c.is_alphanumeric()))
        .enumerate()
        .filter(|(k, w)| {
            let letters = w.chars().any(char::is_alphabetic);
            let inner = w.chars().skip(1).any(char::is_uppercase);
            letters && (inner || w.chars().any(|c| c.is_ascii_digit()) || (*k > 0 && w.starts_with(char::is_uppercase)))
        })
        .map(|(_, w)| w.to_string())
        .collect()
}

/// `new` has no number `was` lacks, and the same references.
fn drops_counts_only(was: &str, new: &str) -> bool {
    let marks = |t: &str| t.split('\\').skip(1).filter(|x| x.starts_with("cite{") || x.starts_with("ref{")).filter_map(|x| x.split('}').next().map(str::to_string)).collect::<Vec<_>>();
    let had = numbers(was);
    marks(was) == marks(new) && numbers(new).iter().all(|n| had.contains(n))
}

/// How many times `"CI"` appears as a word in `s`.
fn ci_count(s: &str) -> usize {
    s.split(|c: char| !c.is_alphanumeric()).filter(|w| *w == "CI").count()
}

/// Every number of `new` is backed by the evidence without mixing unrelated results, and the references are the same.
// Without cross-line support and dropped-CI tolerance, a valid single-metric fix in a multi-metric sentence
// or a fix that drops a wrong value's CI is rejected into Marked and left broken in the draft.
fn one_line_holds(was: &str, new: &str, evidence: &str) -> bool {
    let marks = |t: &str| t.split('\\').skip(1).filter(|x| x.starts_with("cite{") || x.starts_with("ref{")).filter_map(|x| x.split('}').next().map(str::to_string)).collect::<Vec<_>>();
    if marks(was) != marks(new) {
        return false;
    }
    let had = numbers(was);
    let now = numbers(new);
    if now.is_empty() {
        return false;
    }
    let added: Vec<&String> = now.iter().filter(|n| !had.contains(n)).collect();
    let has_anchor = now.iter().any(|n| had.contains(n));
    let ci_dropped = ci_count(new) < ci_count(was) && !added.is_empty() && has_anchor;
    let lines: Vec<Vec<String>> = evidence.lines().map(numbers).collect();
    // Single-line match: all numbers of `new` stand together on one evidence line (allowing a dropped CI of a replaced wrong value).
    if (now.len() >= had.len().max(1) || ci_dropped) && lines.iter().any(|has| now.iter().all(|n| has.contains(n))) {
        return true;
    }
    // Multi-metric sentence: keep count, every newly introduced number shares an evidence line with another number in `now`,
    // and every unchanged number is backed by some evidence line (so two unrelated single-number lines still never merge).
    now.len() >= had.len().max(1)
        && !added.is_empty()
        && added.iter().all(|a| lines.iter().any(|has| has.contains(a) && now.iter().any(|other| other != *a && has.contains(other))))
        && now.iter().all(|n| lines.iter().any(|has| has.contains(n)))
}

pub enum Fixed {
    /// The paragraph with that one sentence replaced, and the sentence as it was.
    Replaced(String, String),
    /// Left as it is, for the author.
    Marked(String),
    /// The reader did not copy a sentence of this paragraph.
    Missing,
    /// The author's own statement, rightly worded: the flag is dropped.
    Authors,
}

/// True when `new` introduces at least 3 distinctive words (absent from `was`) that appear in `evidence`.
fn evidence_backs_new_words(was: &str, new: &str, evidence: &str) -> bool {
    let was_l = was.to_ascii_lowercase();
    let ev_l = evidence.to_ascii_lowercase();
    let mut hits = 0usize;
    let mut seen = BTreeSet::new();
    for w in new.split(|c: char| !c.is_ascii_alphanumeric()) {
        if w.len() < 3 {
            continue;
        }
        let wl = w.to_ascii_lowercase();
        if seen.insert(wl.clone()) && !was_l.contains(&wl) && ev_l.contains(&wl) {
            hits += 1;
        }
    }
    hits >= 3
}

/// Applies one flag to its paragraph. `typed` = the author's own text, which is never changed.
/// `clean` = the workspace's punctuation guard over the new sentence.
// Only the one sentence, only when numbers, references and names stay: a rewrite loses facts.
pub fn apply(text: &str, flag: &Flag, typed: bool, said: &[Said], evidence: &str, clean: impl Fn(&str) -> String) -> Fixed {
    apply_with(text, flag, typed, said, evidence, clean, || false)
}

/// [`apply`]; `proof` = the changed numbers are proven by the sources, asked only when nothing else keeps them.
fn apply_with(text: &str, flag: &Flag, typed: bool, said: &[Said], evidence: &str, clean: impl Fn(&str) -> String, proof: impl Fn() -> bool) -> Fixed {
    let Some((a, b)) = locate(text, &flag.sentence) else { return Fixed::Missing };
    let was = text[a..b].to_string();
    let new = clean(&number_forms(flag.fix.trim()));
    let modal = modal_only(&was, &new);
    let mine: Vec<&Said> = said.iter().filter(|s| shares_most(&was, &s.en)).collect();
    // a hedge in a trailing clause does not cover what the main clause states,
    // and a hedge in the main clause does not cover an unhedged trailing clause in a compound sentence
    let split = [", which", ", though", ", although", ", whereas", ", indicating", ", and ", ";"].iter().filter_map(|k| was.find(k)).min();
    let (main, tail) = split.map_or((was.as_str(), ""), |i| (&was[..i], &was[i..]));
    if !mine.is_empty() && (mine.iter().any(|s| s.basis == "data") || (hedged(main) && (tail.is_empty() || hedged(tail)))) {
        return Fixed::Authors;
    }
    // the author's statement worded as fact takes the modal word and nothing else
    if !mine.is_empty() && !modal {
        return Fixed::Marked(was);
    }
    // a cited work's sample size may go: nothing of this study is lost;
    // Without allowing a misattributed-count fix whose new terms are backed by evidence,
    // a sentence that accidentally listed cohort counts instead of categorical variables stays broken.
    let one_line = one_line_holds(&was, &new, evidence);
    let misattributed = commands(&was) == commands(&new)
        && !numbers(&was).is_empty()
        && numbers(&new).is_empty()
        && (flag.why.contains("誤植") || flag.why.contains("誤將") || flag.why.contains("錯植") || flag.why.contains("誤列"))
        && evidence_backs_new_words(&was, &new, evidence);
    let kept = same_facts(&was, &new) || (was.contains("\\cite{") && drops_counts_only(&was, &new)) || one_line || misattributed;
    // the proof is for numbers: a reference or citation never goes or comes by it
    let proven = !kept && commands(&was) == commands(&new) && proof();
    // a comparison put between the wrong models needs the right name, one the record has
    let (mut old, now) = (names(&was), names(&new));
    // the interval of a wrong value goes with it, and its "CI" is no name
    if proven || (one_line && ci_count(&new) < ci_count(&was)) {
        old.remove("CI");
    }
    let named = old.is_subset(&now) && now.difference(&old).all(|n| evidence.contains(n.as_str()));
    if typed || new.is_empty() || new.split_whitespace().eq(was.split_whitespace()) || !(kept || proven) || !named {
        return Fixed::Marked(was);
    }
    Fixed::Replaced(format!("{}{new}{}", &text[..a], &text[b..]), was)
}

// ---- one paragraph a call ----

mod para;
pub use para::{apply_repair, coverage_brief, parse_review, review_prompt, review_schema, too_long, unresolved_coverage, verify_coverage, LAB_WORDS, REVIEW_LIMIT};

#[cfg(test)]
mod para_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draft::card::{Card, Entry};
    use crate::draft::skeleton::{Block, Section};

    #[test]
    fn chosen_hypothesis_reaches_the_abstract_once_even_with_a_ui_suffix() {
        use crate::draft::skeleton::{Thread, Msg};
        let p = Para { id: "p1".into(), result_reason: Some(crate::draft::rules::Reason {
            text: "外觀影響辨識".into(), basis: Basis::Conjecture,
        }), ..Default::default() };
        let mut sk = Skeleton {
            sections: vec![Section { role: "results".into(), blocks: vec![Block { paras: vec![p], ..Default::default() }], ..Default::default() }],
            threads: vec![Thread { id: "q1".into(), anchor: "p1".into(), messages: vec![
                Msg { who: "me".into(), text: "外觀影響辨識（建議・推測）".into() }
            ], ..Default::default() }], ..Default::default()
        };
        sk.why.insert("q1".into(), vec![Basis::Conjecture]);
        let mut statements = said(Some(&sk), "");
        assert_eq!(statements.len(), 1);
        assert!(own_prompt(&statements).system.contains("may or might"));
        statements[0].en = "Appearance affected recognition.".into();
        let block = whole(&Lines { said: statements, ..Default::default() }, &RecordCard::default());
        assert!(block.contains("[conjecture] Appearance") && !block.contains("[answer]"));
    }

    fn entry(kind: &str, text: &str) -> Entry {
        Entry { kind: kind.into(), text: text.into(), ..Default::default() }
    }

    fn methods_card(entries: &[&str]) -> RecordCard {
        RecordCard { entries: entries.iter().map(|t| entry("metric", t)).collect(), confirmed: true, ..Default::default() }
    }

    const HANDOFF: &str = "paper1_handoff.md";

    #[test]
    fn an_estimator_aside_belongs_to_the_metric_immediately_before_it() {
        let plain = "We measured expected calibration error.";
        let statement = "Expected calibration error (ECE), adapted from the integrated calibration index, was measured.";
        let reported = reported_methods(&methods_card(&[plain]), &[]);
        let claims = unsupported_methods(statement, &reported);
        assert_eq!(claims.len(), 1);
        assert_eq!(claims[0].clause, "adapted from the integrated calibration index");
        let supported = reported_methods(&methods_card(&[statement]), &[]);
        assert!(unsupported_methods("We used a modified ECE.", &supported).is_empty());
        for other in [plain, "ECE, not adapted from the ICI, was measured.",
            "Prior studies used ECE, adapted from the ICI.",
            "We reported ECE and a graph, adapted from the ICI.",
            "We did not use ECE, adapted from the ICI."] {
            assert!(unsupported_methods(other, &reported).is_empty(), "{other}");
        }
    }

    #[test]
    fn math_and_source_asides_do_not_hide_estimation_claims() {
        let fit = r"截距 $a$ 與斜率 $b$ 係由線性模型 $y = a + b \cdot z$ 聯合估計";
        let error = "期望校準誤差（ECE，依既有積分校準指標之改寫）";
        let example = format!("另列樣本數；{fit}，另以{error}輔助量化。");
        let hits = unsupported_methods(&example, &[]);
        assert_eq!(hits.iter().map(|h| h.method.as_str()).collect::<Vec<_>>(),
            ["joint estimation of slope and intercept", "modified expected calibration error"]);
        assert_eq!(hits[0].clause, fit);
        assert_eq!(hits[1].clause, format!("另以{error}輔助量化"));
        let record = reported_methods(&methods_card(&[fit, error]), &[]);
        assert!(unsupported_methods(&example, &record).is_empty());
        for benign in [
            r"未採用截距 $a$ 與斜率 $b$ 係由線性模型 $y = a + b \cdot z$ 聯合估計的方式。",
            "期望校準誤差（ECE）與另一張表中改寫的分組名稱。",
            "另報期望校準誤差（ECE，並非積分校準指標之改寫）。",
            "概述校準斜率及截距。另以聯合估計其他參數。",
        ] {
            assert!(unsupported_methods(benign, &[]).is_empty(), "{benign}");
        }
    }

    #[test]
    fn estimate_details_need_evidence_even_if_the_planned_title_was_removed() {
        let joint = "截距採聯合估計模型，另列斜率。";
        let adapted = "期望校準誤差改寫自另一個指標，並列各組誤差。";
        let baseline = reported_methods(&methods_card(&["We evaluated the intercept and expected calibration error."]), &[]);
        for (text, method) in [(joint, "joint estimation of slope and intercept"), (adapted, "modified expected calibration error")] {
            let claims = unsupported_methods(text, &baseline);
            assert_eq!(claims.len(), 1, "{text}");
            assert_eq!(claims[0].method, method);
            assert_eq!(claims[0].clause, text.split('，').next().unwrap());
        }
        let contrast = "截距採聯合估計，有別於固定斜率為 1 之慣例";
        assert_eq!(unsupported_methods(contrast, &baseline)[0].clause, contrast);
        let extra = format!("{contrast}，另列各組誤差。");
        assert_eq!(unsupported_methods(&extra, &baseline)[0].clause, "截距採聯合估計");
        let confirmed = reported_methods(&methods_card(&[joint, adapted]), &[]);
        assert!(unsupported_methods("We jointly estimated slope and intercept.", &confirmed).is_empty());
        assert!(unsupported_methods("We used a modified ECE.", &confirmed).is_empty());
        for text in ["未採用截距聯合估計模型。", "說明期望校準誤差，圖說改寫自手冊。", "分別報告截距與斜率。"] {
            assert!(unsupported_methods(text, &baseline).is_empty(), "{text}");
        }
    }

    #[test]
    fn reporting_calibration_does_not_confirm_a_specific_estimator() {
        let basic = reported_methods(&methods_card(&["Platt calibration gave the slope and intercept."]), &[]);
        let joint = "We jointly estimated intercept $b_0$ and slope $b_1$.";
        let modified = "We used a modified integrated calibration index.";
        let error = "A modified expected calibration error based on the integrated calibration index.";
        let logistic = "We assessed logistic calibration.";
        let base_fit = reported_methods(&methods_card(&[logistic]), &[]);
        for text in ["A jointly estimated logistic calibration intercept.", "聯合估計之邏輯校準截距", error, "修正版期望校準誤差",
                     "斜率（而非分組）及修正版期望校準誤差", "斜率（本次分析，而非分組）及修正版期望校準誤差"] {
            assert_eq!(unsupported_methods(text, &base_fit).len(), 1, "{text}");
        }
        assert!(unsupported_methods("斜率（而非修正版期望校準誤差）", &base_fit).is_empty());
        let joint_only = reported_methods(&methods_card(&[joint, logistic]), &[]);
        for shortened in ["斜率、聯合截距與誤差", "Our intercept was jointly estimated with the slope."] {
            assert_eq!(unsupported_methods(shortened, &basic).len(), 1);
            assert!(unsupported_methods(shortened, &joint_only).is_empty());
        }
        assert!(unsupported_methods("A jointly estimated logistic calibration intercept.", &joint_only).is_empty());
        assert_eq!(unsupported_methods(error, &joint_only).len(), 1);
        assert!(unsupported_methods("We used expected calibration error.", &basic).is_empty());
        let confirmed_error = reported_methods(&methods_card(&[error]), &[]);
        assert!(unsupported_methods("修正版期望校準誤差", &confirmed_error).is_empty());
        for text in [joint, modified, "聯合估計截距與斜率", "整合校準指標之修正版", "採改良版整合校準指數"] {
            assert_eq!(unsupported_methods(text, &basic).len(), 1, "{text}");
        }
        let full = reported_methods(&methods_card(&[joint, modified]), &[]);
        for text in [joint, modified, "聯合估計截距與斜率", "整合校準指標之修正版"] {
            assert!(unsupported_methods(text, &full).is_empty(), "{text}");
        }
        for text in ["We did not use a modified ICI.", "Prior studies used a modified ICI.", "We reported the intercept and slope."] {
            assert!(unsupported_methods(text, &basic).is_empty(), "{text}");
        }
    }

    #[test]
    fn development_plan_cannot_supply_reported_method() {
        let rc = methods_card(&["Intervals were 95 percent bias-corrected and accelerated bootstrap intervals with 500 resamples."]);
        let records = [("evidence.md", "# Replies\n## Carried-over development experiment records\nPatient-level bootstrap. Wilson intervals for proportions.\n")];
        let reported = reported_methods(&rc, &records);
        assert!(reported.iter().any(|m| m.method == "Wilson interval" && m.source == MethodSource::Development), "{reported:?}");
        let text = "The intervals used a bias corrected and accelerated bootstrap \\cite{a}, and proportions used Wilson intervals \\cite{wilson1900}.";
        let found = unsupported_methods(text, &reported);
        assert_eq!(found.len(), 1, "{found:?}");
        assert_eq!(found[0].clause, "and proportions used Wilson intervals \\cite{wilson1900}");
        assert_eq!(found[0].method, "Wilson interval");
        assert_eq!(found[0].instead, ["BCa bootstrap"]);
        assert!(found[0].remove);
        assert_eq!(found[0].at, "card metric");
        // The skeleton's Chinese point is read the same way.
        // A year before the method name does not turn a claim of use into a mere citation.
        assert_eq!(unsupported_methods("採 Wilson 1927 方法計算比例信賴區間。", &reported).len(), 1);
        assert!(unsupported_methods("See Wilson 1927 for background.", &reported).is_empty());
        let zh = unsupported_methods("所有差值採 BCa 拔靴法估計，比例指標輔以 Wilson 方法。", &reported);
        assert_eq!(zh.iter().map(|c| c.clause.as_str()).collect::<Vec<_>>(), ["比例指標輔以 Wilson 方法"]);
        // Silent card: the development record still supports nothing, and nothing says otherwise.
        let silent = unsupported_methods(text, &reported_methods(&RecordCard::default(), &records));
        let wilson = silent.iter().find(|c| c.method == "Wilson interval").unwrap();
        assert!(!wilson.remove && wilson.instead.is_empty(), "{silent:?}");
        // A result of the development data may stand on the development record.
        assert!(unsupported_methods("On the development validation set, proportions used Wilson intervals.", &reported).is_empty());
    }

    #[test]
    fn confirmed_method_beats_unrelated_newer_record() {
        let rc = methods_card(&["Sensitivity and other rates used bias-corrected and accelerated bootstrap intervals."]);
        let newer = [("notes_later.md", "# Another study\nWilson intervals for proportions.\n")];
        let found = unsupported_methods("Proportions used Wilson intervals.", &reported_methods(&rc, &newer));
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(found[0].remove);
        assert_eq!((found[0].instead.clone(), found[0].at.as_str()), (vec!["BCa bootstrap".to_string()], "card metric"));
        // The study's own hand-off against the card is a conflict for the author, never a cut.
        let handoff = [(HANDOFF, "# Writing hand-off\nWilson intervals for proportions.\n")];
        let conflict = unsupported_methods("Proportions used Wilson intervals.", &reported_methods(&rc, &handoff));
        assert_eq!(conflict.len(), 1, "{conflict:?}");
        assert!(!conflict[0].remove && conflict[0].why.contains("不一致"), "{conflict:?}");
    }

    #[test]
    fn two_methods_for_two_measures_both_stay() {
        let rc = methods_card(&["AUROC intervals used a bias-corrected and accelerated bootstrap."]);
        let records = [(HANDOFF, "# Writing hand-off\nWilson intervals for proportions.\n")];
        let reported = reported_methods(&rc, &records);
        let text = "AUROC intervals used a BCa bootstrap, and proportions used Wilson intervals.";
        assert!(unsupported_methods(text, &reported).is_empty(), "{:?}", unsupported_methods(text, &reported));
        let tests = reported_methods(&methods_card(&["AUROC was compared with DeLong tests.", "Sensitivity was compared with McNemar tests."]), &[]);
        assert!(unsupported_methods("We used DeLong tests for AUROC and McNemar tests for sensitivity.", &tests).is_empty());
    }

    #[test]
    fn unknown_method_with_silent_card_is_only_a_warning() {
        let reported = reported_methods(&methods_card(&["Intervals used a bias-corrected and accelerated bootstrap."]), &[]);
        let found = unsupported_methods("Agreement was measured with Cohen's kappa.", &reported);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(!found[0].remove && found[0].instead.is_empty());
        // One clause holding a supported method too is not separable.
        let both = unsupported_methods("We used BCa bootstrap and Wilson intervals.", &reported);
        assert!(both.iter().all(|c| !c.remove), "{both:?}");
    }

    #[test]
    fn apply_replaces_misattributed_cohort_counts_with_categorical_fix() {
        let text = "Three subgroups were planned. These subgroups included the 2020 cohort of 1,200 scans and 900 patients.";
        let flag = Flag {
            para: "p1".into(),
            sentence: "These subgroups included the 2020 cohort of 1,200 scans and 900 patients.".into(),
            why: "將分析母群誤植為預先指定次族群".into(),
            fix: "These subgroups were defined by age, sex, and stage.".into(),
        };
        let evidence = "Pre-specified subgroups were defined by age, sex, and stage.";
        match apply(text, &flag, false, &[], evidence, |s| s.to_string()) {
            Fixed::Replaced(updated, _) => {
                assert!(updated.contains("defined by age, sex, and stage."), "{updated}");
                assert!(!updated.contains("1,200"), "{updated}");
            }
            _ => panic!("expected claim fix to replace misattributed cohort numbers"),
        }
    }

    #[test]
    fn planned_cited_and_denied_methods_claim_nothing() {
        for text in [
            "Future work will use Wilson intervals.",
            "Previous studies compared models with DeLong tests \\cite{x}.",
            "Smith et al. used Holm correction.",
            "No McNemar test was performed.",
            "Secondary endpoints were reported without DeLong tests.",
            "次要終點不做 DeLong 檢定。",
            "Wilson and colleagues described the cohort \\cite{wilson1900}.",
        ] {
            assert!(unsupported_methods(text, &[]).is_empty(), "{text}: {:?}", unsupported_methods(text, &[]));
        }
    }

    fn rc() -> RecordCard {
        RecordCard {
            entries: vec![entry("limit", "Power was low for a 0.01 difference."), entry("limit", "One site only."), entry("finding", "A scored 0.81.")],
            cards: ["tab:a", "tab:b"].map(|l| Card { label: l.into(), caption: format!("Caption {l}."), ..Default::default() }).to_vec(),
            ..Default::default()
        }
    }

    fn lines(rc: &RecordCard) -> Lines {
        parse_lines(
            r#"{"results":[{"label":"tab:a","kind":"prespecified test, direction undetermined","may":"direction undetermined","may_not":"equal performance","limits":[1,9]},
                {"label":"tab:b","kind":"exploratory","may":"b","may_not":"c","limits":[]},{"label":"tab:none","kind":"x","may":"","may_not":"","limits":[2]}]}"#,
            rc,
            &[],
        )
        .unwrap()
    }

    fn skeleton() -> Skeleton {
        let para = |id: &str, floats: &[&str]| Para { id: id.into(), floats: floats.iter().map(|f| f.to_string()).collect(), ..Default::default() };
        let section = |role: &str, paras: Vec<Para>| Section { id: role.into(), role: role.into(), blocks: vec![Block { id: format!("{role}-b"), paras, ..Default::default() }], ..Default::default() };
        let mut d = para("d1", &[]);
        d.explains = vec!["r1".into()];
        Skeleton { sections: vec![section("results", vec![para("r1", &["tab:a"]), para("r2", &["tab:b"])]), section("discussion", vec![d])], ..Default::default() }
    }

    #[test]
    fn lines_keep_known_results_and_limits_and_follow_the_card() {
        let mut rc = rc();
        let l = lines(&rc);
        assert_eq!(l.results.iter().map(|x| (x.label.as_str(), x.limits.clone())).collect::<Vec<_>>(), [("tab:a", vec![1]), ("tab:b", vec![])]);
        assert_eq!(l.card, card_key(&rc, &[]));
        rc.cards[0].claim = "changed".into();
        assert_ne!(l.card, card_key(&rc, &[]), "made again when the card changes");
        let p = lines_prompt(&rc, &[]);
        assert!(p.user.contains("1. Power was low") && p.user.contains("### tab:b") && p.system.contains("rules nothing out"));
    }

    #[test]
    fn a_paragraph_gets_its_results_lines_and_no_limit_is_lost() {
        let (rc, k) = (rc(), skeleton());
        let l = lines(&rc);
        let all: Vec<String> = entries(&rc, "limit").iter().map(|x| x.to_string()).collect();
        let inputs = |discussion: bool| Inputs { limits: all.clone(), section: if discussion { "Discussion" } else { "" }, card: "Card A.\n".into(), results: vec![("A did this.".into(), None)], ..Default::default() };
        let mut r1 = inputs(false);
        place(&l, &rc, &k, k.para("r1").unwrap(), false, &mut r1);
        assert!(r1.card.contains("Must not say: equal performance") && r1.card.contains("Limit: Power was low") && !r1.card.contains("Caption tab:b"), "{}", r1.card);
        assert_eq!(r1.limits, ["One site only."], "what belongs to no result stays general");
        let mut r2 = inputs(false);
        place(&l, &rc, &k, k.para("r2").unwrap(), false, &mut r2);
        assert!(!r2.card.contains("equal performance") && r2.card.contains("exploratory"));
        let mut d = inputs(true);
        place(&l, &rc, &k, k.para("d1").unwrap(), false, &mut d);
        assert!(d.results[0].0.starts_with("A did this.\n  Evidence of \"Caption tab:a.\"") && d.results[0].0.contains("Limit: Power"), "{}", d.results[0].0);
        assert!(!d.results[0].0.contains("\\ref"));
        let mut lim = inputs(true);
        place(&l, &rc, &k, k.para("d1").unwrap(), true, &mut lim);
        assert_eq!(lim.limits, all, "a Limitations paragraph keeps them all");
        let w = whole(&l, &rc);
        assert!(w.contains("Limit: Power was low") && w.contains("Limits on what may be claimed:\nOne site only."), "{w}");
    }

    fn flag(sentence: &str, fix: &str) -> Flag {
        Flag { para: "p".into(), sentence: sentence.into(), why: "說過頭".into(), fix: fix.into() }
    }

    fn run(text: &str, f: &Flag, typed: bool) -> (String, bool) {
        match apply(text, f, typed, &[], "", str::to_string) {
            Fixed::Replaced(new, _) => (new, true),
            _ => (text.to_string(), false),
        }
    }

    #[test]
    fn a_fix_that_touches_a_fact_or_a_name_is_only_marked() {
        let s = "WugNet reached 0.610 on ZorpDr-WUG \\cite{a}, so it can replace reading.";
        for bad in [
            "WugNet reached 0.61 on ZorpDr-WUG \\cite{a}, so it may help reading.",
            "WugNet reached 0.610 on ZorpDr-WUG, so it may help reading.",
            "The model reached 0.610 on ZorpDr-WUG \\cite{a}, so it may help reading.",
            "WugNet reached 0.610 on ZorpDr-WUG and BlickSet \\cite{a}, so it may help reading.",
            "",
        ] {
            assert_eq!(run(s, &flag(s, bad), false), (s.to_string(), false), "{bad}");
        }
        assert!(matches!(apply("Another text.", &flag(s, "x"), false, &[], "", str::to_string), Fixed::Missing));
    }

    #[test]
    fn a_careful_section_is_left_alone_and_the_reader_sees_the_evidence() {
        assert!(parse_flags(r#"{"flags":[]}"#).unwrap().is_empty());
        let rc = rc();
        let mut l = lines(&rc);
        l.said = said(None, "A can replace B.");
        let p = check_prompt(&rc, &l, &["\\cite{k}: A review (2020)".into()], &["zorp".into()], &[("p1", "The direction could not be determined.")]);
        assert!(p.system.contains("already careful") && p.system.contains("cited work's mouth") && p.system.contains("only correction is the modal word") && p.system.contains("wholly on one side"));
        for safeguard in ["a sum of counts it gives apart", "A pairwise win is no overall rank", "groups per model", "A conjecture written as fact", "cannot support preferring a secondary model"] {
            assert!(p.system.contains(safeguard), "{safeguard}");
        }
        for has in ["A scored 0.81.", "Must not say: equal performance", "\\cite{k}: A review", "[suggestion] A can replace B.", "### p1\nThe direction", "## Laboratory words\nzorp"] {
            assert!(p.user.contains(has), "{has}");
        }
    }

    #[test]
    fn one_line_holds_allows_cross_line_fix_and_dropped_ci() {
        // Multi-metric sentence: one metric corrected against its own evidence line while another metric comes from a different line.
        let was_multi = "Model Z reached 92.1\\% recall and 74.3\\% (95\\% CI 71.0--78.5\\%) precision.";
        let fix_multi = "Model Z reached 92.1\\% recall and 75.8\\% (95\\% CI 71.0--78.5\\%) precision.";
        let ev_multi = "Recall: 92.1% (95% CI 89.0-94.5%)\nPrecision: 75.8% (95% CI 71.0-78.5%)";
        assert!(matches!(apply(was_multi, &flag(was_multi, fix_multi), false, &[], ev_multi, str::to_string), Fixed::Replaced(..)));

        // Wrong value with its 95% CI replaced by the right value from one evidence line (fewer numbers, CI dropped).
        let was_ci = "Adaptation shifted score from 0.770 (95\\% CI 0.740--0.800) to 0.510.";
        let fix_ci = "Adaptation shifted score from 0.695 to 0.510.";
        let ev_ci = "Score was 0.770 at low scale and 0.695 at full scale, and 0.510 after.";
        assert!(matches!(apply(was_ci, &flag(was_ci, fix_ci), false, &[], ev_ci, str::to_string), Fixed::Replaced(..)));
    }

}
