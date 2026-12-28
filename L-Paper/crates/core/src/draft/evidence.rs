//! The lines of the evidence one paragraph needs, and the proof of a corrected number by them.

use super::oddwords::number_forms;
use super::review::{Repair, Requirement, ReviewUnit, SourceLine, Verdict};
use super::rules::unify_spelling;
use super::skeleton::Para;
use regex::Regex;
use std::collections::BTreeSet;
use std::sync::LazyLock;

fn re(pattern: &str) -> Regex {
    Regex::new(pattern).expect("pattern")
}

/// `word` stands in `text` and is no piece of a longer word or number.
fn has_word(text: &str, word: &str) -> bool {
    let joins = |a: Option<char>, b: Option<char>| a.is_some_and(|c| c.is_ascii_alphanumeric()) && b.is_some_and(|c| c.is_ascii_alphanumeric());
    !word.is_empty() && text.match_indices(word).any(|(a, _)| !joins(text[..a].chars().next_back(), word.chars().next()) && !joins(word.chars().next_back(), text[a + word.len()..].chars().next()))
}

// ---- what a paragraph has to say ----

/// The lead and the items of a text that numbers or bullets what it lists.
// One requirement for a list of three is met by a paragraph that says one of them.
fn listed(text: &str) -> Option<(&str, Vec<&str>)> {
    const HAN: [&str; 10] = ["一", "二", "三", "四", "五", "六", "七", "八", "九", "十"];
    const DIGIT: [&str; 10] = ["1", "2", "3", "4", "5", "6", "7", "8", "9", "10"];
    static FAMILIES: LazyLock<Vec<(Regex, &[&str])>> = LazyLock::new(|| {
        vec![
            (re(r"[（(]\s*([0-9]{1,2})\s*[)）]"), &DIGIT[..]),
            (re(r"[（(]\s*([a-h])\s*[)）]"), &["a", "b", "c", "d", "e", "f", "g", "h"]),
            (re(r"[（(]\s*([ivx]{1,4})\s*[)）]"), &["i", "ii", "iii", "iv", "v", "vi", "vii", "viii"]),
            (re(r"[（(]\s*([一二三四五六七八九十])\s*[)）]"), &HAN),
            (re(r"([①②③④⑤⑥⑦⑧⑨⑩])"), &["①", "②", "③", "④", "⑤", "⑥", "⑦", "⑧", "⑨", "⑩"]),
            (re(r"其([一二三四五六七八九十])[，、：:,]?"), &HAN),
            (re(r"第([一二三四五六七八九十])[，、：:,]"), &HAN),
            (re(r"(首先|其次)[，、：:,]?"), &["首先", "其次"]),
            // a bullet has no order to follow
            (re(r"(?m)^\s*([-•・*]|[0-9]{1,2}[.)、])\s+"), &[]),
        ]
    });
    FAMILIES.iter().find_map(|(marker, order)| {
        let mut cuts: Vec<(usize, usize)> = vec![];
        for c in marker.captures_iter(text) {
            // in order from the first, or a count in brackets would be read as a list
            if order.is_empty() || order.get(cuts.len()) == Some(&&c[1]) {
                let m = c.get(0).map_or((0, 0), |m| (m.start(), m.end()));
                cuts.push(m);
            }
        }
        (cuts.len() > 1).then(|| {
            let end = |k: usize| cuts.get(k + 1).map_or(text.len(), |c| c.0);
            let items = (0..cuts.len()).map(|k| text[cuts[k].1..end(k)].trim().trim_end_matches(['，', '、', '；', ',', ';'])).collect();
            (text[..cuts[0].0].trim_start(), items)
        })
    })
}

/// The keys of the paragraph that this text speaks of, by key or by the first author's name.
// Every key on every requirement would ask one sentence to cite the whole paragraph.
fn keys_named(text: &str, cites: &[String]) -> Vec<String> {
    let low = text.to_lowercase();
    let named = |key: &&String| {
        let author: String = key.chars().take_while(char::is_ascii_alphabetic).collect::<String>().to_lowercase();
        has_word(&low, &key.to_lowercase()) || author.len() >= 4 && has_word(&low, &author)
    };
    cites.iter().filter(named).cloned().collect()
}

fn joined(title: &str, rest: &str) -> String {
    match (title.is_empty(), rest.is_empty()) {
        (true, _) => rest.to_string(),
        (_, true) => title.to_string(),
        _ => format!("{title}：{rest}"),
    }
}

/// What the points of `p` ask it to say, each listed item on its own; ids are the point's id and a count.
pub fn requirements(p: &Para) -> Vec<Requirement> {
    let mut out = vec![];
    for (n, point) in p.points.iter().enumerate() {
        // an old skeleton has points without ids, and two requirements may not share one
        let point_id = if point.id.is_empty() { format!("{}#{}", p.id, n + 1) } else { point.id.clone() };
        let (title, detail) = (point.text.trim(), point.detail.trim());
        let asks: Vec<String> = if let Some((lead, items)) = listed(detail) {
            items.iter().map(|i| joined(title, &format!("{lead}{i}"))).collect()
        } else if let Some((lead, items)) = listed(title) {
            items.iter().map(|i| joined(&format!("{lead}{i}"), detail)).collect()
        } else {
            vec![joined(title, detail)]
        };
        for (k, text) in asks.into_iter().filter(|t| !t.is_empty()).enumerate() {
            let citation_keys = keys_named(&text, &p.cites);
            out.push(Requirement { id: format!("{point_id}.{}", k + 1), point_id: point_id.clone(), text, citation_keys });
        }
    }
    out
}

// ---- reading numbers ----

#[derive(Debug, Clone)]
struct Num {
    /// As written, without `%` or a plus sign.
    v: String,
    pct: bool,
    ivl: Option<(String, String)>,
    /// `below`, `at least`, … standing right before it.
    bound: Option<String>,
    at: usize,
    end: usize,
}

impl Num {
    fn same(&self, o: &Num) -> bool {
        self.v == o.v && self.pct == o.pct
    }
    /// A measured value; a bare integer may be a condition or a count.
    fn measured(&self) -> bool {
        self.v.contains('.') || self.pct || self.ivl.is_some()
    }
}

struct Read {
    /// The plain text with intervals and reference commands blanked, byte for byte.
    text: String,
    nums: Vec<Num>,
}

/// One form for signs, percents and thousands, on both sides of a proof.
fn plain(text: &str) -> String {
    static COMMAND: LazyLock<Regex> = LazyLock::new(|| re(r"\\(?:[a-zA-Z]*cite[a-zA-Z]*|ref|eqref|autoref|label)\*?(?:\[[^\]]*\])*\{[^}]*\}"));
    static PERCENT: LazyLock<Regex> = LazyLock::new(|| re(r"([0-9])\s*(?:percent|per cent)\b"));
    static THOUSANDS: LazyLock<Regex> = LazyLock::new(|| re(r"([0-9]),([0-9]{3})\b"));
    static PLUS: LazyLock<Regex> = LazyLock::new(|| re(r"\+([0-9])"));
    let t = number_forms(&COMMAND.replace_all(text, " "));
    let t = t.replace("$-$", "-").replace('−', "-").replace("{,}", ",").replace("\\%", "%").replace("\\,", " ").replace('~', " ").replace('$', "");
    let t = PERCENT.replace_all(&t, "${1}%");
    let t = THOUSANDS.replace_all(&t, "${1}${2}");
    PLUS.replace_all(&t, "${1}").into_owned()
}

const NUMBER: &str = r"-?[0-9]+(?:\.[0-9]+)?%?";

/// The intervals of `text` as (from, to, low, high), and the levels (`95% CI`) as empty ones.
fn intervals(text: &str) -> Vec<(usize, usize, Option<(String, String)>)> {
    static NAMED: LazyLock<Regex> = LazyLock::new(|| re(&format!(r"(?:[0-9]+%\s*)?(?:[a-z-]+\s+){{0,4}}?(?:CI|[Ii]nterval)s?(?:\s+of)?[\s,:]*({NUMBER})\s*(?:to|,)\s*({NUMBER})")));
    static BRACKETED: LazyLock<Regex> = LazyLock::new(|| re(&format!(r"[\(\[]\s*({NUMBER})\s*(?:to|,)\s*({NUMBER})\s*[\)\]]")));
    static LEVEL: LazyLock<Regex> = LazyLock::new(|| re(r"[0-9]+%\s*(?:[a-z-]+\s+){0,4}?(?:CI|[Ii]nterval)s?"));
    let bare = |x: &str| x.trim_end_matches('%').to_string();
    let mut out: Vec<(usize, usize, Option<(String, String)>)> = vec![];
    for (pattern, follows) in [(&*NAMED, false), (&*BRACKETED, true)] {
        for c in pattern.captures_iter(text) {
            let Some(m) = c.get(0) else { continue };
            // a bracket is an interval only right after its value
            let after_number = text[..m.start()].trim_end().ends_with(|c: char| c.is_ascii_digit() || c == '%');
            if (!follows || after_number) && !out.iter().any(|o| m.start() < o.1 && o.0 < m.end()) {
                out.push((m.start(), m.end(), Some((bare(&c[1]), bare(&c[2])))));
            }
        }
    }
    let levels: Vec<_> = LEVEL.find_iter(text).filter(|m| !out.iter().any(|o| m.start() < o.1 && o.0 < m.end())).map(|m| (m.start(), m.end(), None)).collect();
    out.extend(levels);
    out.sort_by_key(|o| o.0);
    out
}

fn read(raw: &str) -> Read {
    static ONE: LazyLock<Regex> = LazyLock::new(|| re(NUMBER));
    static BOUND: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)(?-u:\b)(at least|at most|up to|more than|less than|fewer than|below|above|under|over)\s*$"));
    let mut text = plain(raw);
    let found = intervals(&text);
    for (a, b, _) in &found {
        text.replace_range(*a..*b, &" ".repeat(b - a));
    }
    let mut nums: Vec<Num> = vec![];
    for m in ONE.find_iter(&text) {
        let (mut at, mut s) = (m.start(), m.as_str());
        let before = |at: usize| text[..at].chars().next_back();
        if s.starts_with('-') && before(at).is_some_and(|c| c.is_alphanumeric() || c == '%') {
            // a dash inside a name (`Zorp-12`) makes it no number
            if before(at).is_some_and(char::is_alphabetic) {
                continue;
            }
            (at, s) = (at + 1, &s[1..]);
        }
        if before(at).is_some_and(|c| c.is_alphabetic() || c == '_' || c == '^') {
            continue;
        }
        let bound = BOUND.captures(&text[..at]).map(|c| c[1].to_lowercase());
        nums.push(Num { v: s.trim_end_matches('%').to_string(), pct: s.ends_with('%'), ivl: None, bound, at, end: m.end() });
    }
    for (a, _, ivl) in found {
        if let (Some(ivl), Some(n)) = (ivl, nums.iter_mut().rfind(|n| n.end <= a)) {
            n.ivl = Some(ivl);
        }
    }
    Read { text, nums }
}

// ---- words ----

fn stem(word: &str) -> String {
    if word.len() <= 4 || !word.chars().all(|c| c.is_ascii_alphabetic()) {
        return word.to_string();
    }
    if let Some(x) = word.strip_suffix("ies") {
        return format!("{x}y");
    }
    let cut = ["ing", "ed", "es", "s"].iter().find_map(|e| word.strip_suffix(e)).unwrap_or(word);
    cut.strip_suffix('e').unwrap_or(cut).to_string()
}

fn filler(word: &str) -> bool {
    // `without`, `not`, `before` and `after` stay: they tell one condition from another
    const EMPTY: &str = " a an the and or of for in on at to was were is are be been had has have by from as that this these those it its their with versus vs than while whereas but ci percent confidence interval ";
    EMPTY.contains(&format!(" {word} "))
}

/// The words that can tell one thing or condition from another; measured values are none.
fn words(text: &str) -> BTreeSet<String> {
    static VALUE: LazyLock<Regex> = LazyLock::new(|| re(r"[0-9]+\.[0-9]+%?|[0-9]+\\?%"));
    let text = unify_spelling(&VALUE.replace_all(text, " ").to_lowercase(), false);
    text.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty() && !filler(w)).map(stem).collect()
}

/// Words a sentence cannot mean loosely: names, abbreviations and numbers.
fn names(text: &str) -> BTreeSet<String> {
    const OPENERS: &str = " specifically overall however thus in on at by contrast for the its both meanwhile moreover similarly conversely notably across among after before table fig figure here under with this these there when while also then further finally compared of a an ";
    let proper = |w: &&str| w.chars().any(|c| c.is_uppercase() || c.is_ascii_digit()) && !OPENERS.contains(&format!(" {} ", w.to_lowercase()));
    text.split(|c: char| !c.is_alphanumeric() && c != '.' && c != '%').map(|w| w.trim_matches('.')).filter(proper).flat_map(words).collect()
}

// ---- which words go with which number ----

/// The words a number is said with: its part's subject, and what stands by it.
#[derive(Clone, Default)]
struct Seg {
    subject: String,
    tail: String,
}

impl Seg {
    fn all(&self) -> String {
        format!("{} {}", self.subject, self.tail)
    }
}

/// Byte ranges of `text` between the matches of `at`.
fn split_at(text: &str, from: usize, to: usize, at: &Regex) -> Vec<(usize, usize)> {
    let mut out = vec![];
    let mut a = from;
    for m in at.find_iter(&text[from..to]) {
        out.push((a, from + m.start()));
        a = from + m.end();
    }
    out.push((a, to));
    out
}

/// The sentences of a plain text, and the parts of each that set one thing against another.
fn parts(text: &str) -> Vec<Vec<(usize, usize)>> {
    static SENTENCE: LazyLock<Regex> = LazyLock::new(|| re(r"[.!?]\s+|。"));
    static CONTRAST: LazyLock<Regex> = LazyLock::new(|| re(r";|；|(?-u:\b)(?:versus|vs\.?|whereas|while|but|than|compared (?:with|to))(?-u:\b)"));
    split_at(text, 0, text.len(), &SENTENCE).into_iter().map(|(a, b)| split_at(text, a, b, &CONTRAST)).collect()
}

/// For each number of `r`, the words that go with it.
// A whole line holds both conditions: each value keeps only the words beside it and its subject.
fn segments(r: &Read) -> Vec<Seg> {
    static SOFT: LazyLock<Regex> = LazyLock::new(|| re(r",\s*and |\s+and |\s+or |\s+to |,\s+|，|、"));
    let any_measured = r.nums.iter().any(Num::measured);
    let mut out = vec![Seg::default(); r.nums.len()];
    for sentence in parts(&r.text) {
        let mut inherited = String::new();
        for (a, b) in sentence {
            let here: Vec<usize> = (0..r.nums.len()).filter(|&i| r.nums[i].at >= a && r.nums[i].at < b).collect();
            let main: Vec<usize> = here.iter().copied().filter(|&i| r.nums[i].measured() || !any_measured).collect();
            let subject = &r.text[a..main.first().map_or(b, |&i| r.nums[i].at)];
            // "0.7 for Zorp versus 0.8": the second part has no subject of its own
            let subject = if words(subject).is_empty() { inherited.clone() } else { subject.to_string() };
            inherited = subject.clone();
            let mut from = main.first().map_or(b, |&i| r.nums[i].at);
            let mut tails = vec![];
            for (k, &i) in main.iter().enumerate() {
                let end = r.nums[i].end;
                let to = match main.get(k + 1) {
                    Some(&j) => SOFT.find_iter(&r.text[end..r.nums[j].at]).last().map_or(r.nums[j].at, |m| end + m.start()),
                    // what trails after a comma comments on the value and names no condition of it
                    None => r.text[end..b].find(", ").map_or(b, |c| end + c),
                };
                tails.push((from, to));
                from = to;
            }
            for i in here {
                let tail = tails.iter().find(|t| r.nums[i].at >= t.0 && r.nums[i].at < t.1).map_or("", |t| &r.text[t.0..t.1]);
                out[i] = Seg { subject: subject.clone(), tail: tail.to_string() };
            }
        }
    }
    out
}

/// "On the external set, …" holds for the whole line.
fn preamble(r: &Read) -> &str {
    static OPENS: LazyLock<Regex> = LazyLock::new(|| re(r"^\s*(?:On|In|Across|At|For|Among|Within)(?-u:\b)[^,]*,"));
    OPENS.find(&r.text).filter(|m| !r.nums.iter().any(|n| n.at < m.end() && n.measured())).map_or("", |m| m.as_str())
}

// ---- the sources ----

/// One data row in the frozen form `label | group | row name | heading=value; …`.
struct Row<'a> {
    label: &'a str,
    group: &'a str,
    name: &'a str,
    cells: Vec<(&'a str, &'a str)>,
}

fn row(s: &SourceLine) -> Option<Row<'_>> {
    let x: Vec<&str> = s.text.split(" | ").collect();
    let n = x.len();
    let is_row = s.origin.starts_with("card ") && s.id.contains("#r") && n >= 4;
    is_row.then(|| Row { label: x[0].trim(), group: x[n - 3].trim(), name: x[n - 2].trim(), cells: x[n - 1].split("; ").filter_map(|c| c.split_once('=')).collect() })
}

/// The term is a whole number, or stands in the line as a word.
fn hit(term: &str, s: &SourceLine) -> bool {
    static WRAPPED: LazyLock<Regex> = LazyLock::new(|| re(r"^\\[a-zA-Z]+\{(.*)\}$"));
    static NUMERIC: LazyLock<Regex> = LazyLock::new(|| re(&format!(r"^[+−-]?{}$", r"[0-9][0-9,]*(?:\.[0-9]+)?\\?%?")));
    let term = WRAPPED.replace(term.trim(), "${1}");
    if NUMERIC.is_match(&term) {
        // one digit stands in every line and picks nothing
        let n = read(&term).nums;
        let body = row(s).map_or(s.text.as_str(), |r| s.text.trim_start_matches(r.label));
        return n.first().is_some_and(|n| (n.v.len() > 1 || n.pct) && read(body).nums.iter().any(|m| m.same(n)));
    }
    let low = |t: &str| unify_spelling(&t.to_lowercase(), false);
    has_word(&low(&format!("{} {}", s.origin, s.text)), &low(&term))
}

/// The lines of `available` that speak of `terms`, with the other conditions of the same comparison
/// and the headings needed to read them. Found lines are to be read, they prove nothing yet.
pub fn select_lines(terms: &[String], available: &[SourceLine]) -> Vec<SourceLine> {
    let hits: Vec<bool> = available.iter().map(|s| terms.iter().any(|t| hit(t, s))).collect();
    // a value is read against its group and against itself under the other groups
    let mut groups = BTreeSet::new();
    let mut rows = BTreeSet::new();
    for r in available.iter().zip(&hits).filter(|x| *x.1).filter_map(|x| row(x.0)) {
        groups.insert((r.label, r.group));
        rows.insert((r.label, r.name));
    }
    let mut seen = BTreeSet::new();
    available
        .iter()
        .zip(&hits)
        .filter(|&(s, &h)| h || row(s).is_some_and(|r| groups.contains(&(r.label, r.group)) || rows.contains(&(r.label, r.name))))
        .filter(|(s, _)| seen.insert(s.id.as_str()))
        .map(|x| x.0.clone())
        .collect()
}

/// Where a table value stands.
struct Cell {
    label: String,
    /// The group, then the parts of the row name (`model, endpoint`), then the column heading.
    axes: Vec<String>,
    /// The first number of its cell, not a count beside it.
    estimate: bool,
}

/// One number of one source line.
struct Occ<'a> {
    src: &'a SourceLine,
    num: Num,
    cell: Option<Cell>,
    ctx: BTreeSet<String>,
}

fn row_numbers<'a>(s: &'a SourceLine, r: &Row, out: &mut Vec<Occ<'a>>) {
    static ONLY_INTERVAL: LazyLock<Regex> = LazyLock::new(|| re(&format!(r"^\s*({NUMBER})\s*(?:to|,)\s*({NUMBER})\s*$")));
    let start = out.len();
    for (heading, value) in &r.cells {
        // an interval in a column of its own belongs to the value before it
        let lower = heading.to_lowercase();
        if heading.contains("CI") || lower.contains("interval") {
            if let (Some(c), true) = (ONLY_INTERVAL.captures(&plain(value)), out.len() > start) {
                if let Some(o) = out[start..].iter_mut().rfind(|o| o.cell.as_ref().is_some_and(|c| c.estimate)) {
                    o.num.ivl = Some((c[1].trim_end_matches('%').into(), c[2].trim_end_matches('%').into()));
                }
                continue;
            }
        }
        let mut axes = vec![r.group.to_string()];
        axes.extend(r.name.split(", ").map(str::to_string));
        axes.push(heading.to_string());
        for (k, num) in read(value).nums.into_iter().enumerate() {
            let ctx = words(&format!("{} {} {} {heading}", r.label, r.group, r.name));
            out.push(Occ { src: s, num, cell: Some(Cell { label: r.label.into(), axes: axes.clone(), estimate: k == 0 }), ctx });
        }
    }
}

fn occurrences(sources: &[SourceLine]) -> Vec<Occ<'_>> {
    let mut out = vec![];
    for s in sources {
        if let Some(r) = row(s) {
            row_numbers(s, &r, &mut out);
            continue;
        }
        let r = read(&s.text);
        let pre = words(preamble(&r));
        for (num, seg) in r.nums.iter().zip(segments(&r)) {
            let mut ctx = words(&seg.all());
            ctx.extend(pre.iter().cloned());
            out.push(Occ { src: s, num: num.clone(), cell: None, ctx });
        }
    }
    out
}

// ---- which value of a row or column a sentence names ----

/// The values on axis `k` of one table.
fn axis<'a>(occs: &'a [Occ], label: &str, k: usize) -> BTreeSet<&'a str> {
    occs.iter().filter_map(|o| o.cell.as_ref()).filter(|c| c.label == label).filter_map(|c| c.axes.get(k).map(String::as_str)).collect()
}

/// The words only one of `values` has.
fn own_words<'a>(values: &BTreeSet<&'a str>) -> Vec<(&'a str, BTreeSet<String>)> {
    let all: Vec<(&str, BTreeSet<String>)> = values.iter().map(|v| (*v, words(v))).collect();
    all.iter().map(|(v, w)| (*v, w.iter().filter(|x| all.iter().filter(|o| o.1.contains(*x)).count() == 1).cloned().collect())).collect()
}

fn named<'a>(values: &BTreeSet<&'a str>, text: &str) -> Vec<&'a str> {
    let said = words(text);
    own_words(values).into_iter().filter(|(_, w)| !w.is_disjoint(&said)).map(|x| x.0).collect()
}

/// The value named last in `text`.
fn last_named<'a>(values: &BTreeSet<&'a str>, text: &str) -> Option<&'a str> {
    let own = own_words(values);
    text.split(|c: char| !c.is_alphanumeric()).rev().find_map(|t| {
        let w = words(t);
        own.iter().find(|(_, x)| !x.is_disjoint(&w)).map(|x| x.0)
    })
}

// ---- the proof ----

struct Case<'a> {
    repair: &'a Repair,
    new: Read,
    segs: Vec<Seg>,
    occs: Vec<Occ<'a>>,
}

fn conflict<T>(why: impl Into<String>) -> Result<T, Verdict> {
    Err(Verdict::Conflict(why.into()))
}

fn unresolved<T>(why: impl Into<String>) -> Result<T, Verdict> {
    Err(Verdict::Unresolved(why.into()))
}

fn said(n: &Num) -> String {
    format!("{}{}", n.v, if n.pct { "%" } else { "" })
}

impl<'a> Case<'a> {
    /// A witness quotes this line word for word, and the quote holds the number.
    fn quoted(&self, o: &Occ, n: &Num) -> bool {
        let squash = |t: &str| t.split_whitespace().collect::<Vec<_>>().join(" ");
        self.repair.witnesses.iter().any(|w| {
            let quote = squash(&w.quote);
            w.source_id == o.src.id && !quote.is_empty() && squash(&o.src.text).contains(&quote) && read(&quote).nums.iter().any(|m| m.same(n))
        })
    }

    /// The sentence names one table and not the other, by its reference or by its other numbers.
    fn tells_apart(&self, mine: &str, rival: &str, judged: &[usize]) -> bool {
        let refers = |label: &str| self.repair.fix.contains(&format!("\\ref{{{label}}}"));
        if refers(mine) != refers(rival) {
            return refers(mine);
        }
        let holds = |label: &str, n: &Num| self.occs.iter().any(|o| o.cell.as_ref().is_some_and(|c| c.label == label) && o.num.same(n));
        let others = || self.new.nums.iter().enumerate().filter(|(i, n)| !judged.contains(i) && n.measured()).map(|x| x.1);
        others().any(|n| holds(mine, n) && !holds(rival, n)) && !others().any(|n| holds(rival, n) && !holds(mine, n))
    }

    /// The row, group and column the sentence names are those of this cell, and no other table has them.
    fn row_fits(&self, i: usize, o: &Occ, c: &Cell) -> Result<(), Verdict> {
        let seg = &self.segs[i];
        // a table of one row has nothing to choose between, and would hold any thing's number
        let row = words(&c.axes[..c.axes.len() - 1].join(" "));
        if row.is_disjoint(&words(&self.new.text)) {
            return unresolved(format!("句子沒提到 {} 那一列的名稱", said(&o.num)));
        }
        for (k, own) in c.axes.iter().enumerate() {
            let values = axis(&self.occs, &c.label, k);
            if values.len() < 2 {
                continue;
            }
            // the words beside the number speak first, then its subject, then the sentence
            let found = [&seg.tail, &seg.subject, &self.new.text].iter().map(|t| named(&values, t)).find(|v| !v.is_empty()).unwrap_or_default();
            if found.is_empty() {
                return unresolved(format!("句子沒說清楚 {} 是不是「{own}」", said(&o.num)));
            }
            if !found.contains(&own.as_str()) {
                return conflict(format!("{} 是「{own}」的值，句子說的是「{}」", said(&o.num), found.join("、")));
            }
            if found.len() > 1 {
                return unresolved(format!("{} 旁邊同時提到「{}」", said(&o.num), found.join("、")));
            }
        }
        let rival = |x: &&Occ| x.cell.as_ref().is_some_and(|r| r.label != c.label && r.axes == c.axes && x.num.pct == o.num.pct && x.num.v != o.num.v);
        // the same row and column at another operating point is another number
        match self.occs.iter().filter(rival).find(|x| !x.cell.as_ref().is_some_and(|r| self.tells_apart(&c.label, &r.label, &[i]))) {
            Some(_) => unresolved(format!("不只一張表有這一列，看不出 {} 出自哪一張", said(&o.num))),
            None => Ok(()),
        }
    }

    /// The sentence's words pick this value of the line over every other value.
    // Free text gives no columns: what cannot be told apart is left for a second reader.
    fn prose_fits(&self, i: usize, o: &Occ) -> Result<(), Verdict> {
        let n = &self.new.nums[i];
        let text = self.segs[i].all();
        let (k, proper) = (words(&text), names(&text));
        let line = words(&o.src.text);
        if let Some(x) = proper.iter().find(|x| !line.contains(*x)) {
            return unresolved(format!("{} 的來源那一行沒提到「{x}」", said(n)));
        }
        // a count is told apart from the other counts too
        let others = self.occs.iter().filter(|c| c.num.v != n.v && (c.num.measured() || !n.measured()));
        for c in others.clone().filter(|c| c.src.id == o.src.id) {
            if proper.iter().any(|x| c.ctx.contains(x) && !o.ctx.contains(x)) {
                return conflict(format!("句子的條件是 {} 的，不是 {} 的", said(&c.num), said(n)));
            }
            let mine = k.iter().filter(|x| o.ctx.contains(*x) && !c.ctx.contains(*x)).count();
            let theirs = k.iter().filter(|x| c.ctx.contains(*x) && !o.ctx.contains(*x)).count();
            if theirs > mine {
                return conflict(format!("句子講的比較像 {}，不是 {}", said(&c.num), said(n)));
            }
            if theirs == mine {
                return unresolved(format!("分不出句子要的是 {} 還是 {}", said(n), said(&c.num)));
            }
        }
        let shared: BTreeSet<&String> = k.intersection(&o.ctx).collect();
        if shared.len() < 2 {
            return unresolved(format!("看不出 {} 說的是什麼", said(n)));
        }
        match others.filter(|c| c.src.id != o.src.id).find(|c| shared.iter().all(|x| c.ctx.contains(*x))) {
            Some(c) => unresolved(format!("另一條來源的 {} 一樣符合這句", said(&c.num))),
            None => Ok(()),
        }
    }

    fn fits(&self, i: usize, o: &Occ) -> Result<(), Verdict> {
        match &o.cell {
            Some(c) => self.row_fits(i, o, c),
            None => self.prose_fits(i, o),
        }
    }

    /// An interval goes only when the matching record has none, and is the record's when kept.
    fn interval_holds(n: &Num, records: &[&Occ]) -> Result<(), Verdict> {
        let has: Vec<&(String, String)> = records.iter().filter_map(|o| o.num.ivl.as_ref()).collect();
        match &n.ivl {
            None if !has.is_empty() => conflict(format!("{} 在來源有區間，不能拿掉", said(n))),
            Some(x) if !has.contains(&x) => conflict(format!("{} 的區間和來源不同", said(n))),
            _ => Ok(()),
        }
    }

    /// The quoted records that hold new number `i` for what the sentence says it is.
    fn bind(&self, i: usize) -> Result<Vec<&Occ<'a>>, Verdict> {
        let n = &self.new.nums[i];
        let same: Vec<&Occ> = self.occs.iter().filter(|o| o.num.same(n)).collect();
        if same.is_empty() {
            return conflict(format!("來源裡沒有 {}", said(n)));
        }
        let mut why = None;
        let fitting: Vec<&Occ> = same.into_iter().filter(|o| self.fits(i, o).map_err(|e| if self.quoted(o, n) { why = Some(e) }).is_ok()).collect();
        let proven: Vec<&Occ> = fitting.iter().copied().filter(|o| self.quoted(o, n)).collect();
        if proven.is_empty() {
            return Err(why.unwrap_or_else(|| Verdict::Unresolved(format!("{} 沒有對得上的逐字引文", said(n)))));
        }
        // "below 0.4" says another thing than the record's 0.4
        if !fitting.iter().any(|o| o.num.bound == n.bound) {
            return unresolved(format!("{} 前面的上下限說法和來源不同", said(n)));
        }
        // a record that was not quoted may still hold the interval
        Self::interval_holds(n, &fitting)?;
        Ok(proven)
    }

    /// The same value with its interval gone: allowed only where its record has none.
    fn interval_gone(&self, i: usize) -> Result<(), Verdict> {
        let n = &self.new.nums[i];
        let records: Vec<&Occ> = self.occs.iter().filter(|o| o.num.same(n) && self.fits(i, o).is_ok()).collect();
        if records.is_empty() {
            return unresolved(format!("找不到 {} 對應的紀錄，區間不能拿掉", said(n)));
        }
        Self::interval_holds(n, &records)
    }

    /// The pairs of new numbers that are the two ends of a range.
    fn ranges(&self) -> Vec<(usize, usize)> {
        let spans: Vec<(usize, usize)> = parts(&self.new.text).into_iter().flatten().collect();
        let pair = |i: usize| {
            let (a, b) = (&self.new.nums[i], &self.new.nums[i + 1]);
            let start = spans.iter().find(|s| a.at >= s.0 && a.at < s.1).map_or(0, |s| s.0);
            let before = self.new.text[start..a.at].trim_end().to_lowercase();
            let gap = self.new.text[a.end..b.at].trim();
            let ranged = before.contains("rang");
            // "fell from x to y" is a change, not the ends of a range
            let adjacent = gap == "to" && (ranged || !before.ends_with("from")) || gap == "and" && before.ends_with("between");
            adjacent || ranged && has_word(gap, "to")
        };
        (0..self.new.nums.len().saturating_sub(1)).filter(|&i| pair(i)).map(|i| (i, i + 1)).collect()
    }

    /// The rows of one table that a range of this sentence runs over: one column, one group.
    fn range_rows(&self, label: &str, i: usize) -> Option<Result<Vec<&Occ<'a>>, ()>> {
        let at = self.new.nums[i].at;
        let part = parts(&self.new.text).into_iter().flatten().find(|s| at >= s.0 && at < s.1)?;
        let (part_text, before) = (&self.new.text[part.0..part.1], &self.new.text[part.0..at]);
        let last = self.occs.iter().filter_map(|o| o.cell.as_ref()).find(|c| c.label == label)?.axes.len();
        let cells = self.occs.iter().filter_map(|o| o.cell.as_ref()).filter(|c| c.label == label);
        let headings: BTreeSet<&str> = cells.filter_map(|c| c.axes.last().map(String::as_str)).collect();
        let whole = named(&headings, &self.new.text);
        let heading = last_named(&headings, before).or_else(|| (whole.len() == 1).then(|| whole[0]))?;
        let mut group = vec![];
        for k in 0..last.saturating_sub(1) {
            let values = axis(&self.occs, label, k);
            let mut found = named(&values, part_text);
            if found.is_empty() {
                found = named(&values, &self.new.text);
            }
            // two names on an axis are the ends of the range, one name is the group
            if values.len() > 1 && found.len() == 1 {
                group.push((k, found[0]));
            }
        }
        let [(k, value)] = group[..] else { return Some(Err(())) };
        let inside = |o: &&Occ| o.cell.as_ref().is_some_and(|c| c.estimate && c.label == label && c.axes.len() == last && c.axes[k] == value && c.axes[last - 1] == heading);
        Some(Ok(self.occs.iter().filter(inside).collect()))
    }

    /// A range is the least and greatest of every row of one group, and of no other.
    // The lower end of one group's range was another group's value.
    fn range(&self, i: usize, j: usize, lost_interval: bool) -> Result<Vec<&Occ<'a>>, Verdict> {
        let labels: BTreeSet<&str> = self.occs.iter().filter_map(|o| o.cell.as_ref()).map(|c| c.label.as_str()).collect();
        let found: Vec<(&str, Result<Vec<&Occ>, ()>)> = labels.iter().filter_map(|l| self.range_rows(l, i).map(|r| (*l, r))).collect();
        if found.is_empty() {
            return self.range_in_prose(i, j);
        }
        let mut sets: Vec<(&str, Vec<&Occ>)> = found.into_iter().filter_map(|(l, r)| r.ok().map(|r| (l, r))).collect();
        if sets.len() > 1 {
            let all: Vec<&str> = sets.iter().map(|s| s.0).collect();
            sets.retain(|s| all.iter().all(|o| *o == s.0 || self.tells_apart(s.0, o, &[i, j])));
        }
        let [(_, rows)] = &sets[..] else { return unresolved("看不出這個範圍是哪一張表的哪一組") };
        let (a, b) = (&self.new.nums[i], &self.new.nums[j]);
        let number = |o: &&&Occ| o.num.v.parse::<f64>().unwrap_or(f64::NAN);
        let ends = (rows.iter().min_by(|x, y| number(x).total_cmp(&number(y))), rows.iter().max_by(|x, y| number(x).total_cmp(&number(y))));
        let (Some(low), Some(high)) = ends else { return unresolved("這一組沒有可算範圍的值") };
        if low.num.v != a.v || high.num.v != b.v || rows.iter().any(|r| r.num.pct != (a.pct || b.pct)) {
            return conflict(format!("同一組全部算出來是 {} 到 {}", said(&low.num), said(&high.num)));
        }
        for (n, end) in [(a, low), (b, high)] {
            if n.ivl.is_some() || lost_interval {
                Self::interval_holds(n, &[end])?;
            }
        }
        let ids: BTreeSet<&str> = rows.iter().map(|r| r.src.id.as_str()).collect();
        let strays = self.occs.iter().any(|o| o.cell.is_some() && !ids.contains(o.src.id.as_str()) && (self.quoted(o, a) || self.quoted(o, b)));
        if strays {
            return conflict("引文混到別組的列");
        }
        Ok(rows.clone())
    }

    /// No table speaks of it: the range itself has to be quoted.
    fn range_in_prose(&self, i: usize, j: usize) -> Result<Vec<&Occ<'a>>, Verdict> {
        let (a, b) = (&self.new.nums[i], &self.new.nums[j]);
        let pair = |t: &str| read(t).nums.windows(2).any(|w| w[0].same(a) && w[1].same(b));
        if !self.repair.witnesses.iter().any(|w| pair(&w.quote)) {
            return unresolved(format!("沒有引文寫出 {} 到 {} 這個範圍", said(a), said(b)));
        }
        let mut low = self.bind(i)?;
        low.extend(self.bind(j)?);
        Ok(low)
    }
}

/// The new numbers that do not stand in the old sentence in this order, and the old ones gone.
// Two values that change places are the same set of numbers and two wrong facts.
fn changed(old: &[Num], new: &[Num]) -> (Vec<usize>, Vec<usize>) {
    let equal = |i: usize, k: usize| old[i].same(&new[k]) && old[i].ivl == new[k].ivl && old[i].bound == new[k].bound;
    // the longest common run, then what is left on each side
    let mut run = vec![vec![0usize; new.len() + 1]; old.len() + 1];
    for i in (0..old.len()).rev() {
        for k in (0..new.len()).rev() {
            run[i][k] = if equal(i, k) { run[i + 1][k + 1] + 1 } else { run[i + 1][k].max(run[i][k + 1]) };
        }
    }
    let (mut i, mut k, mut added, mut removed) = (0, 0, vec![], vec![]);
    while i < old.len() || k < new.len() {
        if i < old.len() && k < new.len() && equal(i, k) {
            (i, k) = (i + 1, k + 1);
        } else if k == new.len() || i < old.len() && run[i + 1][k] >= run[i][k + 1] {
            removed.push(i);
            i += 1;
        } else {
            added.push(k);
            k += 1;
        }
    }
    (added, removed)
}

/// Unchanged numbers said of a name the old sentence did not have.
fn renamed(sentence: &str, fix: &str, nums: &[Num], segs: &[Seg], added: &[usize]) -> Vec<usize> {
    let before = names(&plain(sentence));
    let new: BTreeSet<String> = names(&plain(fix)).into_iter().filter(|x| !before.contains(x)).collect();
    (0..nums.len()).filter(|&i| !added.contains(&i) && nums[i].measured() && !words(&segs[i].all()).is_disjoint(&new)).collect()
}

/// References and citations in order.
fn marks(text: &str) -> Vec<String> {
    static MARK: LazyLock<Regex> = LazyLock::new(|| re(r"\\(?:cite[a-z]*|ref)\{[^}]*\}"));
    MARK.find_iter(text).map(|m| m.as_str().to_string()).collect()
}

fn judge(unit: &ReviewUnit, repair: &Repair) -> Result<(), Verdict> {
    if marks(&repair.sentence) != marks(&repair.fix) {
        return unresolved("改動了引用或圖表標記");
    }
    let (old, new) = (read(&repair.sentence), read(&repair.fix));
    let (mut added, removed) = changed(&old.nums, &new.nums);
    if added.is_empty() && removed.is_empty() {
        return unresolved("沒有改動的數字可核對");
    }
    let segs = segments(&new);
    added.extend(renamed(&repair.sentence, &repair.fix, &new.nums, &segs, &added));
    let case = Case { repair, new, segs, occs: occurrences(&unit.sources) };
    let nums = &case.new.nums;
    // each new number is paired with one gone of the same value: moved, or only its interval changed
    let mut gone: Vec<&Num> = removed.iter().map(|&k| &old.nums[k]).collect();
    let (mut fresh, mut bare) = (vec![], BTreeSet::new());
    for &i in &added {
        match gone.iter().position(|n| n.same(&nums[i])) {
            Some(p) => {
                if gone.remove(p).ivl.is_some() && nums[i].ivl.is_none() {
                    bare.insert(i);
                }
            }
            None => fresh.push(i),
        }
    }
    let measured = fresh.iter().any(|&i| nums[i].measured());
    let value = |n: &Num| n.measured() || !measured;
    // a fact may be replaced, never just dropped
    if gone.iter().filter(|n| value(n)).count() > fresh.iter().filter(|&&i| value(&nums[i])).count() {
        return unresolved("原句有數字被刪掉，沒有換成別的值");
    }
    let mut accepted: Vec<&Occ> = vec![];
    let mut done = BTreeSet::new();
    for (i, j) in case.ranges() {
        if added.contains(&i) || added.contains(&j) {
            let lost = removed.iter().any(|&k| old.nums[k].ivl.is_some());
            accepted.extend(case.range(i, j, lost)?);
            done.extend([i, j]);
        }
    }
    let mut conditions = vec![];
    for &i in added.iter().filter(|i| !done.contains(*i)) {
        if !value(&nums[i]) {
            conditions.push(&nums[i]);
        } else if bare.contains(&i) {
            case.interval_gone(i)?;
        } else {
            accepted.extend(case.bind(i)?);
        }
    }
    // "at 768" is right only if the record of the new value says 768
    match conditions.iter().find(|n| !accepted.iter().any(|o| o.ctx.contains(&n.v))) {
        Some(n) => unresolved(format!("新加的 {} 不在新數值的來源裡", said(n))),
        None => Ok(()),
    }
}

/// Whether the sources of `unit` hold the changed numbers of `repair`, each for its own thing and condition.
// The checked text itself is never read: it would be its own evidence.
pub fn verify_repair(unit: &ReviewUnit, repair: &Repair) -> Verdict {
    judge(unit, repair).map_or_else(|v| v, |()| Verdict::Verified)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draft::review::Witness;
    use crate::draft::skeleton::Point;

    fn line(id: &str, origin: &str, text: &str) -> SourceLine {
        SourceLine { id: id.into(), origin: origin.into(), text: text.into() }
    }

    /// Rows of an invented table in the frozen row format.
    fn table(label: &str, rows: &[(&str, &str, &str)]) -> Vec<SourceLine> {
        rows.iter().enumerate().map(|(k, (group, name, cells))| line(&format!("{label}#r{}", k + 1), &format!("card {label}"), &format!("{label} | {group} | {name} | {cells}"))).collect()
    }

    fn strict() -> Vec<SourceLine> {
        table("tab:strict", &[
            ("-", "Zorp net, blur", "Sensitivity=23.5% [17.5, 29.5]; Specificity=61.5% [59.5, 63.5]"),
            ("-", "Zorp net, glare", "Sensitivity=33.5% [27.5, 39.5]; Specificity=64.5% [62.5, 66.5]"),
            ("-", "Wug net, blur", "Sensitivity=21.5% [15.5, 27.5]; Specificity=67.5% [65.5, 69.5]"),
            ("-", "Wug net, glare", "Sensitivity=47.5% [41.5, 53.5]; Specificity=68.5% [66.5, 70.5]"),
            ("-", "Wug net, haze", "Sensitivity=31.5% [25.5, 37.5]; Specificity=62.5% [60.5, 64.5]"),
        ])
    }

    fn loose() -> Vec<SourceLine> {
        table("tab:loose", &[
            ("-", "Zorp net, blur", "Sensitivity=81.5% [75.5, 85.5]; Specificity=12.5% [10.5, 14.5]"),
            ("-", "Wug net, blur", "Sensitivity=72.5% [66.5, 78.5]; Specificity=15.5% [13.5, 17.5]"),
            ("-", "Wug net, glare", "Sensitivity=74.5% [68.5, 80.5]; Specificity=14.5% [12.5, 16.5]"),
        ])
    }

    const PROSE: &str = "On the external Blick set, smear AUROC was 0.333 for the frozen Quux model, whereas the Zorp net after tuning dropped to 0.222. By contrast, the untuned Zorp net reached smear AUROC 0.555 with 95 percent confidence interval 0.511 to 0.599 at 256 resolution and 0.444 at 768 resolution, so tuning lost it.";

    fn unit(sources: Vec<SourceLine>) -> ReviewUnit {
        ReviewUnit { para_id: "p".into(), text: String::new(), requirements: vec![], sources, limits: vec![], descriptive_context: vec![], author_typed: false, input_hash: String::new() }
    }

    fn repair(sentence: &str, fix: &str, witnesses: &[(&str, &str)]) -> Repair {
        let witnesses = witnesses.iter().map(|(s, q)| Witness { source_id: s.to_string(), quote: q.to_string(), supports: String::new() }).collect();
        Repair { sentence: sentence.into(), fix: fix.into(), why: "錯".into(), witnesses }
    }

    fn check(sources: Vec<SourceLine>, sentence: &str, fix: &str, witnesses: &[(&str, &str)]) -> Verdict {
        verify_repair(&unit(sources), &repair(sentence, fix, witnesses))
    }

    fn ids(x: &[SourceLine]) -> Vec<&str> {
        x.iter().map(|s| s.id.as_str()).collect()
    }

    #[test]
    fn requirements_one_a_point_and_one_a_listed_item_with_their_keys() {
        let point = |id: &str, text: &str, detail: &str| Point { id: id.into(), text: text.into(), detail: detail.into(), ..Default::default() };
        let p = Para {
            id: "p1".into(),
            cites: vec!["zorpson2020blur".into(), "wugley2021glare".into(), "quux2019".into()],
            points: vec![
                point("pt1", "比較兩種作法", "Zorpson 等人收 40 例，A、B、C 三站。"),
                point("pt2", "說明三項限制", "限制包括（1）單一站點，（2）單一種子 \\cite{quux2019,other}，（3）追蹤短。"),
                point("pt3", "只有標題", ""),
                point("pt4", "", ""),
                point("pt5", "計數（28）不是清單", "血霧（31）例。"),
            ],
            ..Default::default()
        };
        let r = requirements(&p);
        assert_eq!(r.iter().map(|x| x.id.as_str()).collect::<Vec<_>>(), ["pt1.1", "pt2.1", "pt2.2", "pt2.3", "pt3.1", "pt5.1"]);
        assert_eq!(r[0].text, "比較兩種作法：Zorpson 等人收 40 例，A、B、C 三站。");
        assert_eq!(r[0].citation_keys, ["zorpson2020blur"]);
        assert_eq!(r[1].text, "說明三項限制：限制包括單一站點");
        assert!(r[1].citation_keys.is_empty() && r[2].citation_keys == ["quux2019"], "{r:?}");
        assert_eq!((r[3].point_id.as_str(), r[3].text.as_str(), r[4].text.as_str()), ("pt2", "說明三項限制：限制包括追蹤短。", "只有標題"));
        // a bulleted detail is a list too; a point without an id still gets one of its own
        let p = Para { id: "p2".into(), points: vec![point("", "列出兩件事", "- 甲事\n- 乙事")], ..Default::default() };
        let r = requirements(&p);
        assert_eq!(r.iter().map(|x| (x.id.as_str(), x.text.as_str())).collect::<Vec<_>>(), [("p2#1.1", "列出兩件事：甲事"), ("p2#1.2", "列出兩件事：乙事")]);
    }

    #[test]
    fn empty_links_recover_related_conditions() {
        let mut all = table("tab:size", &[
            ("Small size", "Zorp net", "Score=0.101"),
            ("Small size", "Wug net", "Score=0.102"),
            ("Large size", "Zorp net", "Score=0.201"),
            ("Large size", "Blick net", "Score=0.202"),
        ]);
        all.extend(table("tab:other", &[("-", "Quux net", "Score=0.135")]));
        all.push(line("e1", "entry 1", "Quux reached 0.13 on the haze set."));
        all.push(line("e2", "entry 2", "Nothing here."));
        all.push(line("c1", "cite wugley2021glare", "A related work on glare."));
        // by a name: its rows, the rest of their group and the same row under the other condition
        assert_eq!(ids(&select_lines(&["Wug net".into()], &all)), ["tab:size#r1", "tab:size#r2"]);
        assert_eq!(ids(&select_lines(&["Zorp net".into(), "Zorp net".into()], &all)), ["tab:size#r1", "tab:size#r2", "tab:size#r3", "tab:size#r4"]);
        // a number is a whole number: 0.13 is not 0.135; a label and a key are found as written
        assert_eq!(ids(&select_lines(&["0.13".into()], &all)), ["e1"]);
        assert_eq!(ids(&select_lines(&["\\ref{tab:other}".into(), "wugley2021glare".into()], &all)), ["tab:other#r1", "c1"]);
        all.push(all[5].clone());
        assert_eq!(ids(&select_lines(&["haze".into(), "".into(), "2".into()], &all)), ["e1"]);
        assert!(select_lines(&["net2".into()], &all).is_empty());
    }

    const WAS: &str = "On Blick, smear AUROC was 0.555 (95\\% CI 0.511 to 0.599) at 256 resolution for the untuned Zorp net versus 0.222 after tuning.";
    const NEW: &str = "On Blick, smear AUROC was 0.444 at 768 resolution for the untuned Zorp net versus 0.222 after tuning.";

    #[test]
    fn wrong_condition_allows_replacing_obsolete_interval() {
        let quote = "0.444 at 768 resolution";
        assert_eq!(check(vec![line("e1", "entry 1", PROSE)], WAS, NEW, &[("e1", quote)]), Verdict::Verified);
        // the same from rows: the other row has no interval
        let rows = table("tab:r", &[("-", "Zorp net at 256", "AUROC=0.555 [0.511, 0.599]"), ("-", "Zorp net at 768", "AUROC=0.444")]);
        let (was, new) = ("The Zorp net at 256 had AUROC 0.555 (0.511 to 0.599).", "The Zorp net at 768 had AUROC 0.444.");
        assert_eq!(check(rows.clone(), was, new, &[("tab:r#r2", "AUROC=0.444")]), Verdict::Verified);
        assert!(matches!(check(rows, was, "The Zorp net at 256 had AUROC 0.444.", &[("tab:r#r2", "AUROC=0.444")]), Verdict::Conflict(_)));
    }

    #[test]
    fn the_wrong_condition_or_thing_is_never_verified() {
        let src = || vec![line("e1", "entry 1", PROSE)];
        for (fix, quote) in [
            // the value of the other condition under this condition's name
            (NEW.replace("768", "256"), "0.444 at 768 resolution"),
            // another model's value
            (NEW.replace("0.444", "0.333"), "0.333 for the frozen Quux model"),
            // the condition is left out, so either value could be meant
            (NEW.replace(" at 768 resolution", ""), "0.444 at 768 resolution"),
            // a model the line never speaks of
            (NEW.replace("Zorp net", "Vex net"), "0.444 at 768 resolution"),
            // a number in no source
            (NEW.replace("0.444", "0.445"), "0.444 at 768 resolution"),
            // another unit
            (NEW.replace("0.444", "44.4\\%"), "0.444 at 768 resolution"),
            // another sign
            (NEW.replace("was 0.444", "was $-0.444$"), "0.444 at 768 resolution"),
        ] {
            let got = check(src(), WAS, &fix, &[("e1", quote)]);
            assert!(!matches!(got, Verdict::Verified), "{fix}: {got:?}");
        }
    }

    #[test]
    fn numbers_without_a_quoted_source_prove_nothing() {
        let src = vec![line("e1", "entry 1", PROSE)];
        for w in [vec![], vec![("e9", "0.444 at 768 resolution")], vec![("e1", "0.444 at 999 resolution")], vec![("e1", "at 768 resolution")]] {
            assert!(matches!(check(src.clone(), WAS, NEW, &w), Verdict::Unresolved(_)), "{w:?}");
        }
        // the checked text is no evidence for itself
        let mut u = unit(vec![]);
        u.text = NEW.into();
        assert!(!matches!(verify_repair(&u, &repair(WAS, NEW, &[])), Verdict::Verified));
        // no number changed: nothing here to prove
        assert!(matches!(check(src.clone(), "It was high.", "It may be high.", &[]), Verdict::Unresolved(_)));
        // a number dropped with nothing in its place
        assert!(matches!(check(src, "Zorp had 0.555 and 0.222.", "Zorp had 0.222.", &[]), Verdict::Unresolved(_)));
    }

    #[test]
    fn available_interval_cannot_disappear() {
        let rows = table("tab:r", &[("-", "Zorp net", "AUROC=0.555 [0.511, 0.599]"), ("-", "Wug net", "AUROC=0.666 [0.622, 0.699]")]);
        // the value stays, its interval goes
        let got = check(rows.clone(), "Zorp net had AUROC 0.555 (0.511 to 0.599).", "Zorp net had AUROC 0.555.", &[]);
        assert!(matches!(got, Verdict::Conflict(_)), "{got:?}");
        // the value is replaced by one that has an interval of its own
        let was = "Wug net had AUROC 0.555 (0.511 to 0.599).";
        let got = check(rows.clone(), was, "Wug net had AUROC 0.666.", &[("tab:r#r2", "0.666")]);
        assert!(matches!(got, Verdict::Conflict(_)), "{got:?}");
        assert_eq!(check(rows.clone(), was, "Wug net had AUROC 0.666 (0.622 to 0.699).", &[("tab:r#r2", "0.666 [0.622, 0.699]")]), Verdict::Verified);
        // nor with the other row's interval
        let got = check(rows, was, "Wug net had AUROC 0.666 (0.511 to 0.599).", &[("tab:r#r2", "0.666")]);
        assert!(matches!(got, Verdict::Conflict(_)), "{got:?}");
    }

    const RANGE_WAS: &str = "In the Wug net, sensitivity ranged from 21.5\\% (95\\% CI 15.5 to 27.5) for blur to 47.5\\% (95\\% CI 41.5 to 53.5) for glare, with specificity of 61.5\\% to 68.5\\%.";

    fn both() -> Vec<SourceLine> {
        let mut x = loose();
        x.extend(strict());
        x
    }

    #[test]
    fn range_uses_complete_matching_group() {
        let fix = RANGE_WAS.replace("61.5", "62.5");
        assert_eq!(check(both(), RANGE_WAS, &fix, &[]), Verdict::Verified);
        assert_eq!(check(both(), RANGE_WAS, &fix, &[("tab:strict#r5", "Specificity=62.5%"), ("tab:strict#r4", "Specificity=68.5%")]), Verdict::Verified);
        // not the lowest of the group: a row was left out
        let got = check(both(), RANGE_WAS, &RANGE_WAS.replace("61.5", "67.5"), &[]);
        assert!(matches!(got, Verdict::Conflict(_)), "{got:?}");
        // nothing but the range tells the two tables apart
        let short = "In the Wug net, specificity was 61.5\\% to 68.5\\%.";
        assert!(matches!(check(both(), short, &short.replace("61.5", "62.5"), &[]), Verdict::Unresolved(_)));
        assert_eq!(check(both(), &format!("{short} Table~\\ref{{tab:strict}}"), &format!("{} Table~\\ref{{tab:strict}}", short.replace("61.5", "62.5")), &[]), Verdict::Verified);
        // no group named: nothing to recompute over
        let bare = "Specificity was 61.5\\% to 68.5\\% in Table~\\ref{tab:strict}.";
        assert!(!matches!(check(both(), bare, &bare.replace("61.5", "62.5"), &[]), Verdict::Verified));
        // the group is the other part of the row name
        let glare = "For glare, sensitivity was 31.5\\% to 47.5\\% in Table~\\ref{tab:strict}.";
        assert_eq!(check(both(), glare, &glare.replace("31.5", "33.5"), &[]), Verdict::Verified);
    }

    #[test]
    fn a_row_value_goes_only_to_its_own_row_and_column() {
        let was = "In Table~\\ref{tab:strict}, the Zorp net reached a glare sensitivity of 35.5\\%.";
        let good = was.replace("35.5\\%", "33.5\\% (27.5 to 39.5)");
        assert_eq!(check(both(), was, &good, &[("tab:strict#r2", "Sensitivity=33.5% [27.5, 39.5]")]), Verdict::Verified);
        for (bad, quote) in [("31.5\\% (25.5 to 37.5)", ("tab:strict#r5", "31.5%")), ("64.5\\% (62.5 to 66.5)", ("tab:strict#r2", "64.5%")), ("23.5\\% (17.5 to 29.5)", ("tab:strict#r1", "23.5%"))] {
            let got = check(both(), was, &was.replace("35.5\\%", bad), &[quote]);
            assert!(matches!(got, Verdict::Conflict(_)), "{bad}: {got:?}");
        }
        // two tables hold this row and column, and the sentence names neither
        let was = "The Wug net reached a glare sensitivity of 35.5\\%.";
        let got = check(both(), was, &was.replace("35.5\\%", "47.5\\% (41.5 to 53.5)"), &[("tab:strict#r4", "47.5%")]);
        assert!(matches!(got, Verdict::Unresolved(_)), "{got:?}");
    }

    #[test]
    fn a_moved_renamed_or_bounded_number_is_judged_again() {
        let one = || table("tab:one", &[("-", "Zorp net", "Score=0.101; Recall=0.202; Loss=0.303")]);
        // two values change places beside a real correction
        let was = "Zorp net had score 0.101, recall 0.202 and loss 0.350.";
        assert_eq!(check(one(), was, "Zorp net had score 0.101, recall 0.202 and loss 0.303.", &[("tab:one#r1", "Loss=0.303")]), Verdict::Verified);
        let got = check(one(), was, "Zorp net had score 0.202, recall 0.101 and loss 0.303.", &[("tab:one#r1", "Score=0.101; Recall=0.202; Loss=0.303")]);
        assert!(matches!(got, Verdict::Conflict(_)), "{got:?}");
        // the number stays and the thing it is said of changes
        let got = check(one(), was, "Wug net had score 0.101, recall 0.202 and loss 0.303.", &[("tab:one#r1", "Loss=0.303")]);
        assert!(!matches!(got, Verdict::Verified), "{got:?}");
        // a table of one row holds nothing for a thing it does not name
        let got = check(one(), "The Vex model had loss 0.350.", "The Vex model had loss 0.303.", &[("tab:one#r1", "Loss=0.303")]);
        assert!(matches!(got, Verdict::Unresolved(_)), "{got:?}");
        // the record gives the value, not a bound on it
        let got = check(one(), "Zorp net had loss 0.350.", "Zorp net had loss below 0.303.", &[("tab:one#r1", "Loss=0.303")]);
        assert!(matches!(got, Verdict::Unresolved(_)), "{got:?}");
    }

    #[test]
    fn a_count_goes_only_to_its_own_group() {
        let src = || vec![line("e1", "entry 1", "The Zorp arm had 28 blur cases, whereas the Wug arm had 31 blur cases.")];
        let was = "The Zorp arm had 30 blur cases.";
        assert_eq!(check(src(), was, "The Zorp arm had 28 blur cases.", &[("e1", "had 28 blur cases")]), Verdict::Verified);
        let got = check(src(), was, "The Zorp arm had 31 blur cases.", &[("e1", "had 31 blur cases")]);
        assert!(matches!(got, Verdict::Conflict(_)), "{got:?}");
    }
}
