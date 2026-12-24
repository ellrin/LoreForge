//! One paragraph a call: what the writer has to say, the narrow read of what was written, the proof
//! that each item is said, and the guarded repair.

use super::*;
use crate::draft::review::{Coverage, SourceLine, Verdict};

/// How a line of `ReviewUnit::limits` starts when it lists the laboratory's words.
// The unit has no field of its own for them, and rule 9 is dead without the list.
pub const LAB_WORDS: &str = "Laboratory words: ";

/// Most characters of one review call.
// The rules alone are over 5,000: two calls that both repeat them cost more than one longer one.
pub const REVIEW_LIMIT: usize = 18_000;

/// The size of a prompt over [`REVIEW_LIMIT`]; the caller then does not send it and says so.
// A prompt cut to fit drops a limit or a source without a word, and the sentence passes.
pub fn too_long(p: &Prompt) -> Option<usize> {
    let size = p.system.chars().count() + p.user.chars().count();
    (size > REVIEW_LIMIT).then_some(size)
}

fn one_row(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn cite_of(keys: &[String]) -> String {
    if keys.is_empty() { String::new() } else { format!(" (cite \\cite{{{}}})", keys.join(",")) }
}

/// The list the writer gets of what the paragraph has to say.
// Without it a point's second half was in the text nowhere and nobody said so.
pub fn coverage_brief(req: &[Requirement]) -> String {
    if req.is_empty() {
        return String::new();
    }
    let mut x = "\n## What this paragraph has to say\nSay every item, each with its details, conditions, numbers and citations. Natural sentences \
may join items; do not copy their wording. Add no event, count or citation that neither the items nor the material give.\n"
        .to_string();
    for (k, r) in req.iter().enumerate() {
        x += &format!("{}. {}{}\n", k + 1, one_row(&r.text), cite_of(&r.citation_keys));
    }
    x
}

// Every rule of the section check, narrowed to one paragraph; each is a fault seen in a written paper.
const REVIEW: &str = "You check one paragraph of a paper against its evidence (Sources and Limits); the paragraph is no evidence \
for itself.\n\
`coverage`: each required item the paragraph says: `requirement_id`, `quote` = its sentence or sentences copied exactly, \
`witnesses` = the source lines holding it (`source_id`, `quote` copied from that line, `supports`). Covered only when its \
numbers, conditions, citations and named operations stand in those sentences; naming its topic is not coverage. Items may \
share a sentence. Leave out what is not said.\n\
`repairs`: only the sentences that claim more than the evidence does:\n\
1. More than the result's lines allow, or past a limit.\n\
2. A statistic read backwards or too far. Low power or a wide interval rules nothing out. An interval that includes the \
null shows no direction: such results do not agree in direction, support an effect, or show equality, little effect or \
being consistent with no true difference. An interval that excludes a value is not compatible or closely aligned with that \
value. An undetermined or non-significant result does not show that something helps little or offers limited benefit.\n\
3. A conjecture written as fact: a cause, mechanism or transfer nobody measured, stated with because, shows, indicating, \
steered or the like, and no may, might or could.\n\
4. A finding put into a cited work's mouth, a comparison with a cited work that measured something else, a count given to \
another group than the author's note gives it to, or a cited work's sample size or count given without what was found in it \
(`fix` may then drop that count). A work whose note is about a related measure is no support for this measure: `fix` takes \
that attribution away and `why` says a fitting citation is needed.\n\
5. A practical claim (can replace, ready for use, safe) the study did not test, or a recommendation worded as an order \
(should, must, need to) where the author's own is a suggestion: `fix` changes the order to may consider.\n\
6. Something done, found or counted that the evidence does not hold, a sum of counts it gives apart, a number given to \
another model, group, threshold or data set than the evidence gives it to, or a step put before or after another when it was \
the other way round. Take every number in turn: find the source line that holds it and compare model, group, threshold, data \
set and analysis; two numbers of different analyses never explain each other. A fall or rise is of one model, before and \
after, under one condition (image resolution, threshold, data): a value the evidence gives at two conditions is compared at \
the same one, and `fix` then takes that value from the evidence. A range takes both ends from the rows of one group. Never \
add an event (what was found, missed, seen or done) that no source tells, and never join counts with different denominators. \
An effect of a limit goes the way the limit says.\n\
7. A person, group or method called by another word than the evidence uses for it (`fix` puts the evidence's word).\n\
8. An instruction to the writer copied into the text (a thing must not appear, must always be called, cannot be claimed in \
the abstract): `fix` keeps the fact and drops the instruction. The same for a program's verdict told as a result (passed \
verification, zero flags): `fix` says what was found instead.\n\
9. A word listed under Laboratory words, wherever it stands and however careful the sentence: `fix` says the same with \
the evidence's name for the thing, or in ordinary words.\n\
The author's own statements (listed with their basis) are the author's to make. A sentence that carries one is right when it \
is worded as a conjecture (may, might, could) or a suggestion (worth considering, can be considered first, promising), or \
when its basis is data: never name it. When it is worded as a measured fact, the only correction is the modal word, keeping \
the author's meaning.\n\
A descriptive comparison whose interval lies wholly on one side may be called higher or better (outperformed) when the \
paragraph or section says it is descriptive (see what is said to be descriptive): do not ask each sentence to say there was \
no formal test.\n\
A sentence that is already careful (says may or might, says the direction is undetermined, or states a number as the \
evidence has it) is not named, but a may on one part of a sentence does not excuse another part. A matter of style, order or \
completeness is not named. When in doubt, leave it.\n\
Each repair: `sentence` = the whole sentence copied exactly; `why` = one short clause in Traditional Chinese; `fix` = the \
smallest change of that one sentence that the evidence allows, keeping every number, \\ref, \\cite and name (except as rules \
4 and 6 say), adding no statement and no name or abbreviation the sentence lacks (a name of the evidence only where the \
sentence names the wrong thing), in English that reads well on its own, with no new punctuation beyond periods and commas. \
A number of the wrong condition or group gives way to the whole matching record, its interval too. `witnesses` = the lines \
holding every number and name `fix` changes (a range: all rows of its group), `supports` = their group, measure and \
condition.\n\
Reply with JSON only: {\"coverage\":[],\"repairs\":[]}.";

fn section(title: &str, lines: &[String]) -> String {
    if lines.is_empty() { String::new() } else { format!("\n## {title}\n{}\n", lines.join("\n")) }
}

/// One paragraph read against its own sources: what it covers, and which sentences to repair.
/// Nothing is cut to fit: see [`too_long`].
pub fn review_prompt(unit: &ReviewUnit, said: &[Said]) -> Prompt {
    let items: Vec<String> = unit.requirements.iter().map(|r| format!("- {}: {}{}", r.id, one_row(&r.text), cite_of(&r.citation_keys))).collect();
    // an exact repeat says nothing more and counts against the limit
    let (mut lines_seen, mut limits_seen) = (BTreeSet::new(), BTreeSet::new());
    // a card row's id and text already name its table; a cite or an answer is told apart by its origin
    let from = |s: &SourceLine| if s.origin.starts_with("card ") { String::new() } else { format!("({}) ", s.origin) };
    let sources: Vec<String> = unit.sources.iter().filter(|s| lines_seen.insert((&s.origin, &s.text))).map(|s| format!("[{}] {}{}", s.id, from(s), s.text)).collect();
    let once: Vec<&String> = unit.limits.iter().filter(|l| limits_seen.insert(l.as_str())).collect();
    let lab: Vec<String> = once.iter().filter_map(|l| l.strip_prefix(LAB_WORDS)).map(str::to_string).collect();
    let limits: Vec<String> = once.into_iter().filter(|l| !l.starts_with(LAB_WORDS)).cloned().collect();
    let mut user = section("Required items", &items);
    user += &section("Sources (a `cite` line is all that is known of that work)", &sources);
    user += &section("Limits and what each result allows", &limits);
    user += &section("Said to be descriptive", &unit.descriptive_context);
    user += &said_block(said);
    user += &section("Laboratory words", &lab);
    user += &format!("\n## The paragraph ({})\n{}\n", unit.para_id, unit.text);
    Prompt { system: REVIEW.to_string(), user }
}

pub fn review_schema() -> Value {
    let strings = |names: &[&str]| names.iter().map(|n| (n.to_string(), json_string())).collect::<Vec<_>>();
    let object = |texts: &[&str], rest: &[(&str, Value)]| {
        let owned = strings(texts);
        let mut all: Vec<(&str, Value)> = owned.iter().map(|(n, v)| (n.as_str(), v.clone())).collect();
        all.extend(rest.iter().cloned());
        json_object(&all)
    };
    let witnesses = json_array(object(&["source_id", "quote", "supports"], &[]));
    let coverage = object(&["requirement_id", "quote"], &[("witnesses", witnesses.clone())]);
    let repair = object(&["sentence", "fix", "why"], &[("witnesses", witnesses)]);
    json_object(&[("coverage", json_array(coverage)), ("repairs", json_array(repair))])
}

pub fn parse_review(reply: &str) -> Result<ReviewReply, String> {
    json_in::<ReviewReply>(reply)
}

// ── is each item said ─────────────────────────────────────

/// The data a text says it speaks of; all of them, where `data_of` names one.
const DATA: &[&str] = &[r"(?i:external)|外部", r"(?i:(?-u:\b)development(?-u:\b))|開發", r"(?i:validation (?:set|data|cohort))|驗證集", r"(?i:test (?:set|data|cohort)|locked test|held[- ]out)|測試集"];

/// Measures one by one: `MEASURES` lumps sensitivity and specificity, and one stood in for the other.
const OPERATIONS: &[&str] = &[
    r"(?i:sensitivit)|敏感度|靈敏度",
    r"(?i:specificit)|特異度",
    r"(?-u:\b)PPV(?-u:\b)|(?i:positive predictive)|陽性預測",
    r"(?-u:\b)NPV(?-u:\b)|(?i:negative predictive)|陰性預測",
    r"(?-u:\b)AUROC(?-u:\b)|(?-u:\b)AUCs?(?-u:\b)|(?i:ROC curve|receiver operating)|曲線下面積",
    r"(?-u:\b)AUPRC(?-u:\b)|(?i:average precision|precision[- ]recall)",
    r"(?i:calibrat)|校準",
    r"(?i:prevalen)|盛行率",
];

fn patterns(of: &'static [&'static str], cell: &'static OnceLock<Vec<Regex>>) -> &'static [Regex] {
    cell.get_or_init(|| of.iter().map(|p| re(p)).collect())
}

/// Percent signs and thousands written one way.
fn plain_numbers(text: &str) -> String {
    static COMMA: OnceLock<Regex> = OnceLock::new();
    let comma = COMMA.get_or_init(|| re(r"([0-9])(?:\{,\}|,)([0-9]{3})"));
    let mut x = number_forms(text).replace("\\%", "%");
    while comma.is_match(&x) {
        x = comma.replace_all(&x, "${1}${2}").into_owned();
    }
    x
}

/// Numbers written as English words, in digits.
// "forty-two cases" read as a missing 42 and the paragraph was written again for nothing.
fn digits_for_words(text: &str) -> String {
    const SMALL: [&str; 20] = ["zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve", "thirteen", "fourteen", "fifteen", "sixteen", "seventeen", "eighteen", "nineteen"];
    const TENS: [&str; 8] = ["twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety"];
    static SPELLED: OnceLock<Regex> = OnceLock::new();
    let spelled = SPELLED.get_or_init(|| {
        let word = format!("(?:{}|{}|hundred|thousand)", SMALL.join("|"), TENS.join("|"));
        // "and" joins only after a hundred or a thousand: "ten and twelve" are two numbers
        re(&format!(r"(?i)(?-u:\b)(?:(?:hundred|thousand) and |{word}[- ])*{word}(?-u:\b)"))
    });
    spelled
        .replace_all(text, |c: &regex::Captures| {
            let (mut total, mut now) = (0u64, 0u64);
            for w in c[0].to_lowercase().split(['-', ' ']) {
                if let Some(n) = SMALL.iter().position(|x| *x == w) {
                    now += n as u64;
                } else if let Some(n) = TENS.iter().position(|x| *x == w) {
                    now += 20 + 10 * n as u64;
                } else if w == "hundred" {
                    now = now.max(1) * 100;
                } else if w == "thousand" {
                    total += now.max(1) * 1000;
                    now = 0;
                }
            }
            (total + now).to_string()
        })
        .into_owned()
}

fn values(text: &str) -> BTreeSet<String> {
    numbers(&plain_numbers(&digits_for_words(&blanked(text)))).into_iter().map(|n| if n.contains('.') { n.trim_end_matches('0').trim_end_matches('.').to_string() } else { n }).collect()
}

/// Latin names a point carries: inner capitals, letters with digits, capitalised words in Chinese text.
fn latin_names(text: &str) -> Vec<String> {
    const SHORTHAND: &[&str] = &["CI", "SD", "IQR", "ROC", "AUC", "AUCs", "AUROC", "AUPRC", "PPV", "NPV"];
    let chinese = !text.is_ascii();
    blanked(text)
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
        .map(|w| w.trim_matches('-'))
        .filter(|w| w.len() >= 2 && w.chars().any(|c| c.is_ascii_alphabetic()) && !SHORTHAND.contains(w))
        .filter(|w| w.chars().skip(1).any(|c| c.is_ascii_uppercase()) || w.chars().any(|c| c.is_ascii_digit()) || (chinese && w.starts_with(|c: char| c.is_ascii_uppercase())))
        .map(str::to_string)
        .collect()
}

fn cited_keys(text: &str) -> BTreeSet<String> {
    static CITE: OnceLock<Regex> = OnceLock::new();
    let cite = CITE.get_or_init(|| re(r"\\[a-zA-Z]*cite[a-zA-Z]*\*?(?:\[[^\]]*\])*\{([^}]*)\}"));
    cite.captures_iter(text).flat_map(|c| c[1].split(',').map(|k| k.trim().to_string()).collect::<Vec<_>>()).collect()
}

/// The quoted sentences hold the numbers and citation keys of `r`: what can be told for certain.
fn facts_said(said: &str, r: &Requirement) -> bool {
    let keys = cited_keys(said);
    values(&r.text).is_subset(&values(said)) && r.citation_keys.iter().all(|k| keys.contains(k))
}

/// The data sets, measures, methods and names of `r` that the quoted sentences do not show.
// Another word for the same thing may stand there, so this is asked of the author, never rewritten.
fn unrecognised(said: &str, r: &Requirement, lab: &[&str]) -> Vec<String> {
    static DATA_RE: OnceLock<Vec<Regex>> = OnceLock::new();
    static OPS_RE: OnceLock<Vec<Regex>> = OnceLock::new();
    let asked = blanked(&r.text);
    let got = blanked(said);
    let squeeze = |t: &str| t.to_lowercase().replace(['-', ' ', '~'], "");
    let all = patterns(DATA, &DATA_RE).iter().chain(patterns(OPERATIONS, &OPS_RE)).chain(method_patterns().iter().map(|m| &m.2));
    let mut out: Vec<String> = all.filter(|p| !p.is_match(&got)).filter_map(|p| p.find(&asked)).map(|m| m.as_str().trim().to_string()).collect();
    // a laboratory word must not stand in the text, so it cannot be asked of it
    out.extend(latin_names(&r.text).into_iter().filter(|n| !lab.iter().any(|l| l.eq_ignore_ascii_case(n)) && !squeeze(&got).contains(&squeeze(n))));
    let mut seen = BTreeSet::new();
    out.retain(|w| seen.insert(w.to_lowercase()));
    out
}

/// The whole sentences of `text` that `quote` stands in.
fn quoted<'a>(text: &'a str, quote: &str) -> Option<&'a str> {
    let (a, b) = locate(text, quote)?;
    // the same length, so the places hold: a line break ends no sentence
    let flat = text.replace('\n', " ");
    let mut touched = spans(&flat, false).into_iter().filter(|s| s.0 < b && s.1 > a);
    let first = touched.next()?;
    let last = touched.last().unwrap_or(first);
    Some(&text[first.0..last.1])
}

// A line the model made up would hold an item nothing says.
fn witnessed(sources: &[SourceLine], c: &Coverage) -> bool {
    c.witnesses.iter().all(|w| !w.quote.trim().is_empty() && sources.iter().any(|s| s.id == w.source_id && one_row(&s.text).contains(&one_row(&w.quote))))
}

/// What the program can tell of one requirement.
enum Item {
    Proven,
    Missing,
    Unresolved(String),
}

fn judged(unit: &ReviewUnit, r: &Requirement, reply: &ReviewReply) -> Item {
    // a quoted name alone passed for a point that was never made: four words make a quote
    let entries: Vec<(&Coverage, &str)> = reply
        .coverage
        .iter()
        .filter(|c| c.requirement_id == r.id && c.quote.split_whitespace().count() >= 4)
        .filter_map(|c| quoted(&unit.text, &c.quote).map(|q| (c, q)))
        .collect();
    let join = |held: bool| entries.iter().filter(|e| !held || witnessed(&unit.sources, e.0)).map(|e| e.1).collect::<Vec<_>>().join(" ");
    let all = join(false);
    if entries.is_empty() || !facts_said(&all, r) {
        return Item::Missing;
    }
    let lab: Vec<&str> = unit.limits.iter().filter_map(|l| l.strip_prefix(LAB_WORDS)).flat_map(|l| l.split(',')).map(str::trim).collect();
    let words = unrecognised(&all, r, &lab);
    if !words.is_empty() {
        return Item::Unresolved(format!("引句裡認不出「{}」，可能換了說法，請確認這一項有沒有寫到", words.join("」「")));
    }
    let held = join(true);
    if held.is_empty() || !facts_said(&held, r) || !unrecognised(&held, r, &lab).is_empty() {
        return Item::Unresolved("審查引的來源行對不上，這一項沒有核實".into());
    }
    Item::Proven
}

/// The ids of the requirements that are certainly missing: nothing quoted from the paragraph, or a
/// number or citation key that is not in what was quoted. Only these are written again.
pub fn verify_coverage(unit: &ReviewUnit, reply: &ReviewReply) -> Vec<String> {
    unit.requirements.iter().filter(|r| matches!(judged(unit, r, reply), Item::Missing)).map(|r| r.id.clone()).collect()
}

/// `(id, why in Traditional Chinese)` of the requirements a quoted sentence may say but the program
/// cannot confirm. Never one of [`verify_coverage`]'s.
pub fn unresolved_coverage(unit: &ReviewUnit, reply: &ReviewReply) -> Vec<(String, String)> {
    unit.requirements
        .iter()
        .filter_map(|r| match judged(unit, r, reply) {
            Item::Unresolved(why) => Some((r.id.clone(), why)),
            _ => None,
        })
        .collect()
}

// ── the repair ────────────────────────────────────────────

/// `(count, of how many)` pairs.
fn count_pairs(text: &str) -> BTreeSet<(String, String)> {
    static PAIR: OnceLock<Regex> = OnceLock::new();
    let pair = PAIR.get_or_init(|| re(r"([0-9]+(?:\.[0-9]+)?)\s*(?:/|(?:out )?of\s+(?:the\s+|all\s+)?)\s*([0-9]+(?:\.[0-9]+)?)"));
    pair.captures_iter(&plain_numbers(text)).map(|c| (c[1].to_string(), c[2].to_string())).collect()
}

/// No count is set over another denominator than a source (or the sentence before) gives it.
// One line held both counts of two groups, and `one_line_holds` let them be joined.
fn counts_stay_apart(sources: &[SourceLine], was: &str, new: &str) -> bool {
    let mut known = count_pairs(was);
    known.extend(sources.iter().flat_map(|s| count_pairs(&s.text)));
    count_pairs(new).is_subset(&known)
}

/// In a sentence that cites a count, every new word is one the cited work's line or the author tells.
// A count whose event stands in no source was given an event of the model's own.
fn no_new_event(sources: &[SourceLine], was: &str, new: &str) -> bool {
    const HEDGE: &str = "consider considering possibly suggest suggests appear appears worth promising could might reported report found";
    let keys = cited_keys(was);
    if keys.is_empty() || numbers(&blanked(was)).is_empty() {
        return true;
    }
    let tells = |s: &&SourceLine| s.origin.starts_with("answer ") || s.origin.strip_prefix("cite ").is_some_and(|k| keys.contains(k.trim()));
    let mut known = content(&blanked(was));
    known.extend(content(HEDGE));
    known.extend(sources.iter().filter(tells).flat_map(|s| content(&blanked(&s.text))));
    content(&blanked(new)).iter().all(|w| w.chars().all(|c| c.is_ascii_digit()) || known.contains(w))
}

/// [`apply`] for a repair of a reviewed paragraph: what `apply` lets through goes through, and a
/// changed number where [`crate::draft::evidence::verify_repair`] proves it by the unit's sources.
pub fn apply_repair(text: &str, unit: &ReviewUnit, repair: &Repair, said: &[Said], clean: impl Fn(&str) -> String) -> Fixed {
    apply_repair_by(text, unit, repair, said, clean, crate::draft::evidence::verify_repair)
}

pub(super) fn apply_repair_by(text: &str, unit: &ReviewUnit, repair: &Repair, said: &[Said], clean: impl Fn(&str) -> String, verify: impl Fn(&ReviewUnit, &Repair) -> Verdict) -> Fixed {
    let flag = Flag { para: unit.para_id.clone(), sentence: repair.sentence.clone(), why: repair.why.clone(), fix: repair.fix.clone() };
    let evidence = unit.sources.iter().map(|s| s.text.as_str()).collect::<Vec<_>>().join("\n");
    let proof = || verify(unit, repair) == Verdict::Verified;
    match apply_with(text, &flag, unit.author_typed, said, &evidence, &clean, proof) {
        Fixed::Replaced(out, was) => {
            let new = clean(&number_forms(repair.fix.trim()));
            if counts_stay_apart(&unit.sources, &was, &new) && no_new_event(&unit.sources, &was, &new) { Fixed::Replaced(out, was) } else { Fixed::Marked(was) }
        }
        other => other,
    }
}
