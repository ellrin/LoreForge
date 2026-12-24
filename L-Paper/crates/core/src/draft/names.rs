//! 名稱表: one sheet per paper, long or lab name → the plain English a reader of the journal gets at
//! first sight. It lives in the card's own word list ([`RecordCard::terms`], entries marked `plain`).
//! A model proposes it; the program applies it to every input of a prompt and to the tables.
// The author takes 41 points off a hundred for each coined compound, and the card was full of them.

use super::card::{RecordCard, Term};
use super::oddwords::{card_texts, clean, coined};
use super::prompts::json_in;
use crate::compose::{json_array, json_object, json_string, Prompt};
use regex::Regex;
use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeSet;
use std::sync::LazyLock;

/// Lab words a plain name may not carry: the author rejects both in prose.
const LAB_WORDS: [&str; 2] = ["proxy", "checkpoint"];

#[derive(Debug, Clone, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct Proposal {
    /// The name as the card writes it.
    pub long: String,
    pub plain: String,
    /// The plural of `plain`.
    pub many: String,
    /// The ordinary shorter form used after the first use.
    pub short: String,
    /// One short id per thing named: forms of one thing share it.
    pub thing: String,
}

/// The names the program itself finds in the card: coined compounds, the card's paper names of
/// three words and more, and the odd phrases.
pub fn candidates(rc: &RecordCard) -> Vec<String> {
    let mut out: Vec<String> = card_texts(rc).iter().flat_map(|x| coined(x.1, x.1)).collect();
    out.extend(rc.terms.iter().filter(|t| !t.plain && t.paper.split([' ', '-']).count() >= 3).map(|t| t.paper.clone()));
    out.extend(rc.odd.iter().filter(|o| o.word.split_whitespace().count() >= 2).map(|o| o.word.clone()));
    let mut seen = BTreeSet::new();
    out.retain(|x| seen.insert(x.to_lowercase()));
    out
}

/// What the sheet was made from: the card without the sheet itself.
pub fn made_from(rc: &RecordCard) -> String {
    let terms: Vec<&Term> = rc.terms.iter().filter(|t| !t.plain).collect();
    let text = serde_json::to_string(&(&rc.entries, &rc.cards, terms)).unwrap_or_default();
    super::session::content_hash(text.as_bytes())
}

// Examples come from no real study: a name of the paper in the prompt would flatter that paper only.
// A short form that stacks a source on a finding is a new coined name.
/// `fixed` = names the author confirmed; `wrong` = what was wrong with a first sheet.
pub fn prompt(rc: &RecordCard, found: &[String], fixed: &[Term], wrong: &[String]) -> Prompt {
    let system = "You give plain English names to the coined and stacked names of a paper, for a clinician in the field who has never seen this study's notes.\n\
A coined or stacked name is several nouns, adjectives or participles piled or hyphenated into one label (a lab's name for a model, group, dataset, stratum, reference, threshold or analysis). \
Cover every name listed under Names found, and every other such name in the card text, including each shortened form a table head or row label uses, each as its own entry.\n\
`long`: the name exactly as the card writes it, singular, without a leading article. `plain`: the words that clinician would write in a sentence. At most one noun stands in front of the head noun, what else it needs, such as the period, place or source a set comes from, follows with of, with or from, as in \"scanner installed in 2019\" or \"infection recorded in the discharge summary\"; no noun of the name is left out and no new abbreviation or hyphen label is made (never \"ward-only\" or \"drain-free\"); \
at most 8 words, at most 6 for a table head; no leading article; \
`plain` takes the place of `long` in its sentence with nothing else changed, so read that sentence again with it: a name used before a noun, as an adjective, gets a short modifier that fits before that noun (such as \"scan-confirmed\"), never a phrase like \"confirmed from scans\"; no coined compound; never the words proxy or checkpoint, and a stratum or an arm is a group. `many`: the plural of `plain`. `short`: the ordinary short form a writer uses after the first full name, such as \"new scanner\"; for a disease, finding or outcome it is that word alone (\"infection\", never \"summary infection\"); empty when `plain` is already short. \
`thing`: a short id of what is named; forms of one thing share it and share `plain`. Two different things never get the same plain name.\n\
Keep every fact the name carries (how something was confirmed, what was not done, what was compared) and every number in it. Never turn a name into one with another meaning, and leave alone ordinary phrases a published paper would use as they are. \
Keep published names of methods, datasets and models as they are, and leave alone a single ordinary word such as frozen.\n\
Reply with `names`, one `long`, `plain`, `many`, `short` and `thing` each."
        .to_string();
    let mut user = String::from("## Names found\n");
    for f in found {
        user += &format!("- {f}\n");
    }
    if !fixed.is_empty() {
        user += "\n## Names the author confirmed, keep them\n";
        for t in fixed {
            user += &format!("- {} → {}\n", t.lab, t.paper);
        }
    }
    if !wrong.is_empty() {
        user += "\n## Your last sheet was wrong here, give it again in full and put these right\n";
        for w in wrong {
            user += &format!("- {w}\n");
        }
    }
    user += "\n## Card text\n";
    let mut seen = BTreeSet::new();
    for (_, text) in card_texts(rc) {
        if !text.trim().is_empty() && seen.insert(text.trim()) {
            user += &format!("{}\n", text.trim());
        }
    }
    Prompt { system, user }
}

pub fn schema() -> Value {
    let one = json_object(&[("long", json_string()), ("plain", json_string()), ("many", json_string()), ("short", json_string()), ("thing", json_string())]);
    json_object(&[("names", json_array(one))])
}

pub fn parse(reply: &str) -> Result<Vec<Proposal>, String> {
    #[derive(Deserialize)]
    struct Reply {
        names: Vec<Proposal>,
    }
    json_in::<Reply>(reply).map(|r| r.names).map_err(|e| format!("名稱表：{e}"))
}

/// A text as [`holds`] reads it: what a reader sees, lower case, single spaces.
fn seen_as(text: &str) -> String {
    clean(text).to_lowercase().split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Whole words ([`super::oddwords::found_in`] without a new pattern per question: a sheet asks
/// thousands, and the server stood still for a minute).
fn holds(seen: &str, name: &str) -> bool {
    let name = name.to_lowercase().split_whitespace().collect::<Vec<_>>().join(" ");
    let edge = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric());
    !name.is_empty() && seen.match_indices(&name).any(|(at, _)| edge(seen[..at].chars().next_back()) && edge(seen[at + name.len()..].chars().next()))
}

fn without_article(s: &str) -> &str {
    let s = s.trim();
    ["the ", "a ", "an ", "The ", "A ", "An "].iter().find_map(|a| s.strip_prefix(a)).unwrap_or(s)
}

/// Case, hyphens, a leading article and a final s aside.
fn norm(s: &str) -> String {
    let s = without_article(s).to_lowercase().replace(['-', '\u{2010}', '\u{2011}'], " ");
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    s.strip_suffix('s').map(str::to_string).unwrap_or(s)
}

fn digits(s: &str) -> Vec<&str> {
    s.split(|c: char| !c.is_ascii_digit()).filter(|x| !x.is_empty()).collect()
}

/// The usable entries, and what is wrong with the others (`(long names, why)`). An entry whose
/// name stands nowhere in the card, or holds a word the author kept, is left out without a word.
pub fn sift(rc: &RecordCard, got: Vec<Proposal>, kept: &[String]) -> (Vec<Proposal>, Vec<(Vec<String>, String)>) {
    let texts = card_texts(rc);
    let known: BTreeSet<&str> = texts.iter().flat_map(|x| digits(x.1)).collect();
    // one string, no name spans two texts
    let card = texts.iter().map(|x| seen_as(x.1)).collect::<Vec<_>>().join(" | ");
    let (mut out, mut wrong): (Vec<Proposal>, Vec<(Vec<String>, String)>) = (vec![], vec![]);
    let mut seen = BTreeSet::new();
    for mut p in got {
        p.long = without_article(&p.long).to_string();
        p.plain = without_article(&p.plain).to_string();
        p.many = without_article(&p.many).to_string();
        p.short = without_article(&p.short).to_string();
        // the card may hold the name in the plural only
        let forms = [p.long.clone(), format!("{}s", p.long), format!("{}es", p.long)];
        let stands = !p.long.is_empty() && forms.iter().any(|f| holds(&card, f));
        // a single ordinary word is not a coined name; a lab word is
        let single = !p.long.contains([' ', '-', '\u{2010}', '\u{2011}']) && !LAB_WORDS.contains(&norm(&p.long).as_str());
        // opening a hyphenated name into its words is a change
        if !stands || single || kept.iter().any(|k| holds(&seen_as(&p.long), k)) || p.long.eq_ignore_ascii_case(&p.plain) || seen.contains(&norm(&p.long)) {
            continue;
        }
        let why = if p.plain.is_empty() || p.plain.contains(['\\', '{', '}', '$']) {
            Some("has no plain name")
        } else if !coined(&p.plain, "").is_empty() || LAB_WORDS.iter().any(|w| norm(&p.plain).split(' ').any(|x| x.trim_end_matches('s') == *w)) {
            Some("got a plain name that is itself a coined compound or a lab word")
        } else if digits(&p.long).iter().any(|d| !digits(&p.plain).contains(d)) || digits(&p.plain).iter().any(|d| !known.contains(d)) {
            Some("got a plain name with other numbers")
        } else {
            None
        };
        match why {
            Some(w) => wrong.push((vec![p.long.clone()], format!("\"{}\" {w}: \"{}\"", p.long, p.plain))),
            None => {
                seen.insert(norm(&p.long));
                out.push(p);
            }
        }
    }
    // a later, good entry for a name answers an earlier bad one
    wrong.retain(|w| !w.0.iter().any(|x| seen.contains(&norm(x))));
    wrong.extend(clashes(rc, &out));
    drop_bad_short(&mut out);
    (out, wrong)
}

/// A short form that is no shorter, is coined, brings a number, or would name two things is
/// dropped: the full name is then used every time.
fn drop_bad_short(got: &mut [Proposal]) {
    let taken: Vec<(String, String, String)> = got.iter().map(|p| (norm(&p.plain), norm(&p.short), p.thing.trim().to_string())).collect();
    for p in got.iter_mut() {
        let short = norm(&p.short);
        let shared = taken.iter().any(|(plain, other, thing)| *thing != p.thing.trim() && (*plain == short || *other == short));
        let lab = LAB_WORDS.iter().any(|w| short.split(' ').any(|x| x.trim_end_matches('s') == *w));
        if shared || lab || p.short.len() >= p.plain.len() || !coined(&p.short, "").is_empty() || digits(&p.short).iter().any(|d| !digits(&p.plain).contains(d)) {
            p.short.clear();
        }
    }
}

/// The words the name sheet took out for good: in a replaced name, nowhere in the card as the paper reads it.
// The planner's Chinese points kept the lab word, and the writer translated it back into the paper.
fn dropped(rc: &RecordCard) -> Vec<String> {
    let words = |s: &str| s.split(|c: char| !c.is_alphanumeric()).filter(|w| w.chars().count() > 3 && w.chars().all(char::is_alphabetic)).map(str::to_lowercase).collect::<BTreeSet<_>>();
    let now = renamed(rc);
    let mut left = String::new();
    now.entries.iter().for_each(|e| left += &format!("{} ", e.text));
    now.cards.iter().for_each(|c| left += &format!("{} {} {} ", c.caption, c.claim, c.grid.concat().join(" ")));
    now.terms.iter().for_each(|t| left += &format!("{} {} {} ", t.paper, t.many, t.short));
    let left = words(&left);
    let stem = |w: &str| w.trim_end_matches('s').to_string();
    let keep: BTreeSet<String> = left.iter().map(|w| stem(w)).collect();
    rc.terms.iter().filter(|t| t.plain).flat_map(|t| t.lab.split_whitespace().filter(|w| w.len() > 4 && w.chars().all(char::is_alphabetic)).map(str::to_lowercase).collect::<Vec<_>>()).filter(|w| !keep.contains(&stem(w))).collect::<BTreeSet<_>>().into_iter().collect()
}

/// The replaced words that stand in `text` all the same.
// Told never to write them, the writer still did in three paragraphs: the program looks.
pub fn left_in(rc: &RecordCard, text: &str) -> Vec<String> {
    let stem = |w: &str| w.to_lowercase().trim_end_matches('s').to_string().replace("proxie", "proxy");
    // a citation key may hold any word
    let plain = crate::text::strip_latex(text);
    let here: BTreeSet<String> = plain.split(|c: char| !c.is_alphanumeric()).map(stem).collect();
    let mut gone: BTreeSet<String> = dropped(rc).into_iter().collect();
    // a lab word is one in every paper; "frozen" and the like may stay
    gone.extend(LAB_WORDS.iter().map(|w| w.to_string()).filter(|w| !rc.terms.iter().any(|t| t.plain && holds(&seen_as(&t.paper), w))));
    gone.into_iter().filter(|w| here.contains(&stem(w))).collect()
}

/// What the writer is told of the names that stand in `text`. `introduces` = a chapter where the
/// reader meets them (Introduction, Methods, Abstract): the full one first, then the short;
/// elsewhere the short one only.
// Every paragraph wrote every full name again, and a long one inside a sentence broke it.
pub fn sheet_line(rc: &RecordCard, text: &str, introduces: bool) -> String {
    let seen = seen_as(text);
    let mut list: Vec<String> = vec![];
    for t in rc.terms.iter().filter(|t| t.plain && !t.short.is_empty()) {
        let line = if introduces { format!("\"{}\", then \"{}\"", t.paper, t.short) } else { format!("\"{}\", for \"{}\"", t.short, t.paper) };
        if (holds(&seen, &t.paper) || (!t.many.is_empty() && holds(&seen, &t.many))) && !list.contains(&line) {
            list.push(line);
        }
    }
    let gone = dropped(rc);
    let gone = if gone.is_empty() { String::new() } else { format!(" The points may still carry the laboratory's words, also as a Chinese word: never write or translate these, use the names: {}.", gone.join(", ")) };
    if list.is_empty() {
        return if gone.is_empty() { gone } else { format!("\nNames:{gone}\n") };
    }
    let how = if introduces { "write the full name the first time the paragraph needs it and the short form after that" } else { "the reader knows them by now, so write the short form only, also for the first time and in a comparison" };
    format!("\nNames: {how}: {}. A long name never stands before another noun: turn the sentence round.{gone}\n", list.join("; "))
}

/// Two different things under one plain name: the reader could no longer tell them apart.
fn clashes(rc: &RecordCard, got: &[Proposal]) -> Vec<(Vec<String>, String)> {
    // the card's word list gives each of its paper names to one thing
    let listed: BTreeSet<String> = rc.terms.iter().filter(|t| !t.plain).map(|t| norm(&t.paper)).collect();
    let mut out = vec![];
    for (i, a) in got.iter().enumerate() {
        for b in &got[i + 1..] {
            let apart = a.thing.trim() != b.thing.trim() || (listed.contains(&norm(&a.long)) && listed.contains(&norm(&b.long)));
            if norm(&a.plain) == norm(&b.plain) && apart {
                out.push((vec![a.long.clone(), b.long.clone()], format!("\"{}\" and \"{}\" are different things and both became \"{}\"", a.long, b.long, a.plain)));
            }
        }
        // or under the name another thing keeps
        // (a shortened form takes its full name: every word of it stands there)
        let short = |x: &str| norm(&a.long).split(' ').all(|w| x.split(' ').any(|y| y.trim_end_matches('s') == w.trim_end_matches('s')));
        let taken = listed.iter().find(|x| **x == norm(&a.plain) && **x != norm(&a.long) && !short(x) && !got.iter().any(|b| norm(&b.long) == **x && b.thing == a.thing));
        if let Some(x) = taken {
            out.push((vec![a.long.clone()], format!("\"{}\" became \"{}\", which already names something else ({x})", a.long, a.plain)));
        }
    }
    out
}

/// What the card would still say in lab words once the sheet is applied: a name it missed.
// "proxy", "checkpoint" or a coined compound left on the card comes back in the prose.
pub fn leftovers(rc: &RecordCard, got: &[Proposal], kept: &[String]) -> Vec<(Vec<String>, String)> {
    let mut with = rc.clone();
    with.terms.extend(entries(got.to_vec(), &[]));
    let with = renamed(&with);
    let mut out: Vec<(Vec<String>, String)> = vec![];
    let mut seen = BTreeSet::new();
    for (_, text) in card_texts(&with) {
        for sentence in crate::text::sentences(text) {
            let read = seen_as(&sentence);
            let lab = LAB_WORDS.iter().filter(|w| holds(&read, w) || holds(&read, &format!("{w}s"))).map(|w| w.to_string());
            for word in lab.chain(coined(&sentence, &sentence)) {
                if !kept.iter().any(|k| k.eq_ignore_ascii_case(&word)) && seen.insert(word.to_lowercase()) {
                    out.push((vec![], format!("\"{word}\" still stands after renaming, give the name that carries it, in: {}", sentence.trim())));
                }
            }
        }
    }
    out
}

/// The sheet's entries as the card keeps them; those named in `wrong` are left out, so their
/// card names stay.
pub fn entries(got: Vec<Proposal>, wrong: &[(Vec<String>, String)]) -> Vec<Term> {
    got.into_iter()
        .filter(|p| !wrong.iter().any(|w| w.0.contains(&p.long)))
        .map(|p| Term { lab: p.long, paper: p.plain, many: p.many, short: p.short, plain: true })
        .collect()
}

/// Applies a sheet: longest name first, whole words, plurals and hyphen variants, one pass (a
/// plain name is never renamed again). References, labels and file names are left alone.
pub struct Renamer {
    names: Vec<Term>,
    pattern: Option<Regex>,
}

impl Renamer {
    pub fn of(rc: &RecordCard) -> Renamer {
        let mut names: Vec<Term> = rc.terms.iter().filter(|t| t.plain && !t.lab.trim().is_empty()).cloned().collect();
        names.sort_by_key(|t| std::cmp::Reverse(t.lab.chars().count()));
        let one = |t: &Term| {
            let words: Vec<String> = t.lab.split([' ', '-', '\u{2010}', '\u{2011}']).filter(|w| !w.is_empty()).map(regex::escape).collect();
            format!(r"({}(?:es|s)?)", words.join(r"(?:[\s~]+|[-\x{2010}\x{2011}])"))
        };
        let pattern = (!names.is_empty()).then(|| Regex::new(&format!("(?i){}", names.iter().map(one).collect::<Vec<_>>().join("|"))).ok()).flatten();
        Renamer { names, pattern }
    }

    pub fn is_empty(&self) -> bool {
        self.pattern.is_none()
    }

    pub fn text(&self, text: &str) -> String {
        static KEEP: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"\\[A-Za-z]*(?:ref|Ref|cite|label|input|includegraphics)[A-Za-z]*\*?(?:\[[^\]]*\])*\{[^{}]*\}|(?:tab|fig|eq|sec):[\w-]+|[\w./-]+\.(?:md|csv|json|tex|png|pdf)\b").expect("pattern")
        });
        let Some(pattern) = &self.pattern else { return text.to_string() };
        let kept: Vec<(usize, usize)> = KEEP.find_iter(text).map(|m| (m.start(), m.end())).collect();
        let joined = |c: char| c.is_alphanumeric() || matches!(c, '-' | '_' | '\\');
        let (mut out, mut done) = (String::new(), 0);
        for found in pattern.captures_iter(text) {
            if found.get(0).is_some_and(|m| m.start() < done) {
                continue; // it went with the name before it
            }
            let Some((k, m)) = (1..found.len()).find_map(|k| found.get(k).map(|m| (k - 1, m))) else { continue };
            let (before, after) = (&text[..m.start()], &text[m.end()..]);
            if before.ends_with(joined) || after.starts_with(joined) || kept.iter().any(|&(a, b)| m.start() < b && m.end() > a) {
                continue;
            }
            let t = &self.names[k];
            let plural = m.as_str().to_lowercase().ends_with('s') && !t.lab.to_lowercase().ends_with('s');
            let mut name = if plural && !t.many.is_empty() { t.many.clone() } else { t.paper.clone() };
            let mut end = m.end();
            // A name that ends in its description broke the phrase when a noun followed it:
            // "without a zorp robustness", "wug recorded in the bank AUROC".
            if let Some(noun) = noun_after(after) {
                if describes(&name) {
                    name = format!("{noun} {name}");
                    end += 1 + noun.len();
                } else if !t.short.is_empty() && !plural {
                    name = t.short.clone();
                }
            }
            out += &text[done..m.start()];
            // the start of a text, a sentence, a line or a table cell
            let head = before.trim_end_matches(' ');
            let heads = head.is_empty() || head.ends_with(['.', '?', '!', '|', '\n', ':']) || head.ends_with("\n-");
            if heads && m.as_str().starts_with(char::is_uppercase) {
                let mut c = name.chars();
                name = c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default();
            }
            // "a" or "an" goes by the new first letter
            let vowel = name.starts_with(['a', 'e', 'i', 'o', 'u', 'A', 'E', 'I', 'O', 'U']);
            for (old, new) in [("a ", "an "), ("A ", "An ")] {
                let (old, new) = if vowel { (old, new) } else { (new, old) };
                if out.ends_with(old) && !out[..out.len() - old.len()].ends_with(joined) {
                    out.truncate(out.len() - old.len());
                    out += new;
                }
            }
            out += &name;
            done = end;
        }
        out + &text[done..]
    }
}

/// A name that only describes (`without a zorp`): it stands after its noun.
fn describes(name: &str) -> bool {
    let first = name.split(' ').next().unwrap_or("");
    matches!(first, "without" | "with" | "from" | "in" | "on" | "seen" | "only") || (first.ends_with("ed") && name.contains(' '))
}

/// The noun right after a name, one word or two (`reference standard`); none before a verb, a
/// preposition or a mark.
fn noun_after(after: &str) -> Option<&str> {
    const NOT: &str = " a an the and or nor but for of in on at to by from with without than then as per via that which who whose when where while whereas         was were is are be been has have had does did do may might can could should will must not no its their this these those between among across against         versus after before during under over within only also both either each all any showed shows gave gives rose fell reached reaches         minus plus met lay ran led made took became becomes remained remains exceeds includes yields scored ";
    let rest = after.strip_prefix(' ')?;
    let word = |s: &str| {
        let w = &s[..s.find(|c: char| !c.is_alphanumeric()).unwrap_or(s.len())];
        let verb = w.ends_with("ed") || w.ends_with("ing");
        (w.len() > 1 && w.starts_with(char::is_alphabetic) && !verb && !NOT.contains(&format!(" {} ", w.to_lowercase()))).then_some(w.len())
    };
    let one = word(rest)?;
    let two = rest[one..].strip_prefix(' ').and_then(word).map(|n| one + 1 + n);
    Some(&rest[..two.unwrap_or(one)])
}

/// How many of `words` (lower case, no punctuation, as the repeat check gives them) stand outside
/// the paper's plain names.
pub fn beyond_names(rc: &RecordCard, words: &str) -> usize {
    let plain = |t: &str| t.to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).collect::<Vec<_>>().join(" ").replace("initialised", "initialized").replace("hemothorax", "haemothorax");
    let mut names: Vec<String> = rc.terms.iter().filter(|t| t.plain).map(|t| plain(&t.paper)).filter(|n| n.contains(' ')).collect();
    names.sort_by_key(|n| std::cmp::Reverse(n.len()));
    let rest = names.iter().fold(format!(" {} ", plain(words)), |t, n| t.replace(&format!(" {n} "), " | "));
    rest.split_whitespace().filter(|w| *w != "|").count()
}

/// A table's headings and row labels in the short names, and one footnote sentence for each full
/// name they stand for. `rc` as [`renamed`] gives it.
// With the full names in them seven tables of eight were too wide to stand upright.
pub fn short_table(rc: &RecordCard, grid: &[Vec<String>]) -> (Vec<Vec<String>>, Vec<String>) {
    let terms: Vec<Term> = rc.terms.iter().filter(|t| t.plain && !t.short.is_empty()).map(|t| Term { lab: t.paper.clone(), paper: t.short.clone(), many: format!("{}s", t.short.trim_end_matches('s')), plain: true, ..Default::default() }).collect();
    let r = Renamer::of(&RecordCard { terms: terms.clone(), ..Default::default() });
    let mut said: Vec<String> = vec![];
    let out = grid
        .iter()
        .enumerate()
        .map(|(k, row)| {
            row.iter()
                .enumerate()
                .map(|(c, cell)| {
                    if k > 0 && c > 0 {
                        return cell.clone();
                    }
                    let new = r.text(cell);
                    let low = cell.to_lowercase();
                    // the longest name that stands in the cell, not a shorter one inside it
                    let hit = terms.iter().filter(|t| low.contains(&t.lab.to_lowercase())).max_by_key(|t| t.lab.len());
                    if let Some(t) = hit.filter(|_| new != *cell) {
                        let mut name = t.paper.chars();
                        let line = format!("{}{}, {}.", name.next().map(|f| f.to_uppercase().collect::<String>()).unwrap_or_default(), name.as_str(), t.lab);
                        if !said.contains(&line) {
                            said.push(line);
                        }
                    }
                    new
                })
                .collect()
        })
        .collect();
    (out, said)
}

/// The card as prompts and tables read it: every name the reader sees is the plain one. Nothing
/// else changes: no sentence goes, no number, no label.
pub fn renamed(rc: &RecordCard) -> RecordCard {
    let r = Renamer::of(rc);
    let mut out = rc.clone();
    if r.is_empty() {
        return out;
    }
    let fix = |s: &mut String| *s = r.text(s);
    out.entries.iter_mut().for_each(|e| fix(&mut e.text));
    // headings and row labels only: the other cells are record values or references to them
    let table = |grid: &mut Vec<Vec<String>>| {
        for (k, row) in grid.iter_mut().enumerate() {
            row.iter_mut().take(if k == 0 { usize::MAX } else { 1 }).for_each(|c| *c = r.text(c));
        }
    };
    for c in &mut out.cards {
        let m = &mut c.measure;
        for s in [&mut c.caption, &mut c.claim, &mut c.exceptions, &mut c.reading, &mut m.name, &mut m.meaning, &mut m.interval, &mut m.delta] {
            fix(s);
        }
        c.notes.iter_mut().for_each(fix);
        table(&mut c.grid);
    }
    out.grids.values_mut().for_each(table);
    out.terms.iter_mut().filter(|t| !t.plain).for_each(|t| fix(&mut t.paper));
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draft::card::{Card, Entry};

    fn p(long: &str, plain: &str, many: &str, thing: &str) -> Proposal {
        Proposal { long: long.into(), plain: plain.into(), many: many.into(), thing: thing.into(), ..Default::default() }
    }

    fn card() -> RecordCard {
        RecordCard {
            entries: vec![Entry {
                kind: "limit".into(),
                text: "The zorp endpoint must always be termed bank-verified-adjudicated wug and never as scan-verified. No frozen zorp-proxy checkpoint claims equivalence on 512 wugs.".into(),
                ..Default::default()
            }],
            terms: vec![
                Term { lab: "arm 1".into(), paper: "zorp proxy pretrained checkpoint".into(), ..Default::default() },
                Term { lab: "arm 2".into(), paper: "blicket initialized checkpoint".into(), ..Default::default() },
            ],
            cards: vec![Card {
                label: "tab:bank-verified-adjudicated".into(),
                caption: "Zorp proxy pretrained checkpoint against blicket initialized checkpoint.".into(),
                grid: vec![vec!["Endpoint".into(), "Zorp proxy pretrained".into()], vec!["Bank-verified-adjudicated wug".into(), "S1.r1.c1".into()]],
                ..Default::default()
            }],
            ..Default::default()
        }
    }

    fn sheet(got: Vec<Proposal>) -> RecordCard {
        let mut rc = card();
        let (ok, wrong) = sift(&rc, got, &[]);
        assert!(wrong.is_empty(), "{wrong:?}");
        rc.terms.extend(entries(ok, &wrong));
        rc
    }

    #[test]
    fn a_limit_sentence_arrives_renamed_and_complete() {
        let rc = sheet(vec![
            p("bank-verified-adjudicated wug", "the wug recorded in the bank", "wugs recorded in the bank", "w"),
            p("zorp-proxy checkpoint", "model pretrained on open zorps", "models pretrained on open zorps", "m1"),
            p("zorp proxy pretrained checkpoint", "model pretrained on open zorps", "models pretrained on open zorps", "m1"),
            p("zorp proxy pretrained", "open-zorp model", "open-zorp models", "m1b"),
        ]);
        let got = renamed(&rc);
        assert_eq!(
            got.entries[0].text,
            "The zorp endpoint must always be termed wug recorded in the bank and never as scan-verified. No frozen model pretrained on open zorps claims equivalence on 512 wugs."
        );
        assert_eq!(got.cards[0].caption, "Model pretrained on open zorps against blicket initialized checkpoint.");
        assert_eq!(got.cards[0].grid[0][1], "Open-zorp model");
        assert_eq!(got.cards[0].grid[1], ["Wug recorded in the bank", "S1.r1.c1"]);
        assert_eq!(got.cards[0].label, "tab:bank-verified-adjudicated");
        assert_eq!(got.terms[0].paper, "model pretrained on open zorps");
        // the lab side and the sheet itself stay, so the sheet is not made again
        assert_eq!((got.terms[0].lab.as_str(), got.terms[2].lab.as_str()), ("arm 1", "bank-verified-adjudicated wug"));
        assert_eq!(made_from(&rc), made_from(&card()));
    }

    #[test]
    fn a_name_that_comes_back_is_no_repeat() {
        let mut rc = card();
        rc.terms.extend(["model pretrained on open zorps", "wug group from the 2018 test set"].map(|n| Term { lab: "x".into(), paper: n.into(), plain: true, ..Default::default() }));
        assert_eq!(beyond_names(&rc, "the model pretrained on open zorps on the wug group from the 2018 test set"), 3);
        assert_eq!(beyond_names(&rc, "ranked every wug above the others in both years"), 9);
    }

    #[test]
    fn two_things_never_share_a_name() {
        let rc = card();
        let same = vec![
            p("zorp proxy pretrained checkpoint", "trained model", "trained models", "m1"),
            p("blicket initialized checkpoint", "trained model", "trained models", "m2"),
            p("bank-verified-adjudicated wug", "bank wug", "bank wugs", "w"),
        ];
        let (ok, wrong) = sift(&rc, same.clone(), &[]);
        assert_eq!(wrong.len(), 1, "{wrong:?}");
        assert_eq!(entries(ok, &wrong).iter().map(|t| t.lab.as_str()).collect::<Vec<_>>(), ["bank-verified-adjudicated wug"]);
        // one thing id does not merge what the card's word list keeps apart
        let merged: Vec<Proposal> = same.iter().cloned().map(|x| Proposal { thing: "m".into(), ..x }).take(2).collect();
        assert_eq!(sift(&rc, merged, &[]).1.len(), 1);
        // the name another thing keeps is taken
        let mut listed = card();
        listed.terms.push(Term { lab: "arm 3".into(), paper: "blicket wug reader".into(), ..Default::default() });
        assert_eq!(sift(&listed, vec![p("zorp proxy pretrained checkpoint", "blicket wug reader", "", "m1")], &[]).1.len(), 1);
    }

    #[test]
    fn bad_names_are_refused_and_confirmed_ones_stay() {
        let rc = card();
        let (ok, wrong) = sift(
            &rc,
            vec![
                p("frozen", "fixed", "", "f"),
                p("absent name here", "x", "", "a"),
                p("zorp proxy pretrained checkpoint", "zorp proxy model", "", "m"),
                p("blicket initialized checkpoint", "model 2", "", "n"),
                p("bank-verified-adjudicated wug", "wug", "wugs", "w"),
            ],
            &["bank-verified-adjudicated".into()],
        );
        assert!(ok.is_empty(), "{ok:?}");
        assert_eq!(wrong.len(), 2, "{wrong:?}");
    }

    #[test]
    fn a_lab_word_the_sheet_missed_is_sent_back() {
        let rc = card();
        let got = [p("zorp proxy pretrained checkpoint", "open zorp model", "open zorp models", "m"), p("bank-verified-adjudicated wug", "bank wug", "bank wugs", "w")];
        let left = leftovers(&rc, &got, &[]);
        assert!(left.iter().any(|x| x.1.starts_with("\"proxy\"") && x.1.contains("zorp-proxy checkpoint claims")), "{left:?}");
        assert!(left.iter().any(|x| x.1.starts_with("\"checkpoint\"")) && left.iter().all(|x| x.0.is_empty()), "{left:?}");
    }

    #[test]
    fn a_plural_only_name_an_opened_hyphen_and_a_second_answer_count() {
        let mut rc = card();
        rc.entries[0].text = "Two frozen checkpoints were read with wug-ward-only labels by the ward-9 reader.".into();
        let (ok, wrong) = sift(
            &rc,
            vec![
                p("frozen checkpoint", "frozen model", "frozen models", "f"),
                p("wug-ward-only", "no-wug-ward", "", "w"),
                p("wug-ward-only", "wug ward only", "", "w"),
            ],
            &[],
        );
        assert!(wrong.is_empty(), "{wrong:?}");
        assert_eq!(ok.iter().map(|x| x.plain.as_str()).collect::<Vec<_>>(), ["frozen model", "wug ward only"]);
        // a shortened form takes the full name the card lists
        rc.terms.push(Term { lab: "arm 3".into(), paper: "wug reader with scan masks".into(), ..Default::default() });
        rc.entries[0].text = "A wug-reader with masks.".into();
        assert!(sift(&rc, vec![p("wug-reader with masks", "wug reader with scan masks", "", "r")], &[]).1.is_empty());
    }

    #[test]
    fn a_short_form_is_kept_told_to_the_writer_and_never_shared() {
        let mut a = p("zorp proxy pretrained checkpoint", "model pretrained on open zorps", "", "m1");
        a.short = "the pretrained model".into();
        let mut b = p("blicket initialized checkpoint", "model started from blickets", "", "m2");
        b.short = "pretrained model".into();
        let mut w = p("bank-verified-adjudicated wug", "wug recorded in the bank", "", "w");
        w.short = "bank wug".into();
        let rc = sheet(vec![a, b, w]);
        let shorts: Vec<&str> = rc.terms.iter().filter(|t| t.plain).map(|t| t.short.as_str()).collect();
        assert_eq!(shorts, ["", "", "bank wug"], "one short form for two things is dropped for both");
        let later = sheet_line(&rc, "Every wug recorded in the bank was read.", false);
        assert!(later.contains("short form only") && later.contains("\"bank wug\", for \"wug recorded in the bank\""), "{later}");
        let line = sheet_line(&rc, "Every wug recorded in the bank was read.", true);
        assert!(line.contains("\"wug recorded in the bank\", then \"bank wug\""), "{line}");
        let none = sheet_line(&rc, "Nothing of them.", true);
        assert!(!none.contains("then \"") && none.contains("never write or translate these"), "the replaced words stay out: {none}");
        let word = dropped(&rc).remove(0);
        assert_eq!(left_in(&rc, &format!("Many {word}s \\cite{{none}} were read.")), [word], "a plural counts too");
        assert!(left_in(&rc, "Every wug was read.").is_empty());
        assert_eq!(left_in(&rc, "Injury proxies."), ["proxy"]);
        for want in ["At most one noun stands in front of the head noun", "short form"] {
            assert!(prompt(&card(), &[], &[], &[]).system.contains(want), "{want}");
        }
    }

    #[test]
    fn the_program_finds_the_names_it_can() {
        assert_eq!(candidates(&card()), ["bank-verified-adjudicated", "zorp proxy pretrained checkpoint", "blicket initialized checkpoint"]);
    }

    #[test]
    fn a_large_sheet_is_judged_at_once() {
        // one pattern per name and text took a minute in a debug build and the server stopped answering
        let got: Vec<Proposal> = (0..200)
            .map(|i| Proposal { long: format!("zorp proxy {i}"), plain: format!("zorp {i}"), thing: format!("t{i}"), ..Default::default() })
            .collect();
        let t = std::time::Instant::now();
        sift(&card(), got, &[]);
        assert!(t.elapsed().as_secs() < 10);
    }

    #[test]
    fn preserves_short_table_definitions() {
        let name = |paper: &str, short: &str| Term { lab: "x".into(), paper: paper.into(), short: short.into(), plain: true, ..Default::default() };
        let rc = RecordCard {
            terms: vec![
                name("model pretrained on open zorps", "pretrained model"),
                name("wug recorded in the bank", "bank wug"),
                name("model started from blickets", ""),
                // a word of the card's own list is no table name
                Term { lab: "arm".into(), paper: "blicket group".into(), short: "group".into(), ..Default::default() },
            ],
            ..Default::default()
        };
        let row = |a: &str, b: &str, c: &str| vec![a.to_string(), b.to_string(), c.to_string()];
        let grid = vec![
            row("Endpoint", "Model pretrained on open zorps^1", "Model started from blickets"),
            row("Wug recorded in the bank", "0.8", "model pretrained on open zorps"),
            row("Blicket group", "0.7", "0.6"),
            row("Wug recorded in the bank", "0.5", "0.4"),
        ];
        let (short, said) = short_table(&rc, &grid);
        assert_eq!(
            short,
            vec![
                row("Endpoint", "Pretrained model^1", "Model started from blickets"),
                row("Bank wug", "0.8", "model pretrained on open zorps"),
                row("Blicket group", "0.7", "0.6"),
                row("Bank wug", "0.5", "0.4"),
            ],
            "headings and row labels only"
        );
        // each full name once, in the order the reader meets the short one
        assert_eq!(said, ["Pretrained model, model pretrained on open zorps.", "Bank wug, wug recorded in the bank."]);
    }
}
