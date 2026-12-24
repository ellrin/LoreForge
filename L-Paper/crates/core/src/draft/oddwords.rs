//! 用詞: every distinct word of a text with a few places it stands in, and one model call asking
//! which of them a reader of the journal would find odd. No word list and no corpus: the model
//! judges each word in its contexts. Also what a one-sentence rewrite must not change.

use super::card::{Finding, OddWord, RecordCard};
use super::prompts::{json_in, TW};
use crate::compose::{json_array, json_object, json_string, Prompt};
use regex::{Regex, RegexBuilder};
use serde::Deserialize;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

/// Task id in `crates/server/tasks.toml`.
pub const TASK: &str = "pc-odd-words";

/// One distinct word (lower case), how often it stands and up to three different places.
#[derive(Debug, Clone, PartialEq)]
pub struct Word {
    pub word: String,
    pub count: usize,
    pub contexts: Vec<String>,
}

fn re(pattern: &str) -> Regex {
    Regex::new(pattern).expect("pattern")
}

/// Coined compounds:
/// 1. Hyphenated words of three or more content parts (`zorp-bank-sorted`).
/// 2. Two adjacent non-standard hyphenated compounds (`Tail-average co-primary`).
/// Not coined: forms joined by small words (`end-to-end`), numbers, units and prefixes, standard
/// hyphenated modifiers (`self-supervised`, `fine-tuned`), and a name (a capital after its first
/// letter) that `published` (the record and references) spells exactly so.
// Keep `coined()` strictly high-precision: `compose_one` rewrites any paragraph that triggers it,
// so unhyphenated noun stacks are judged in context by `oddwords::prompt()` instead.
pub fn coined(text: &str, published: &str) -> Vec<String> {
    const SMALL: &str = " a an and as at by for from in into of off on one or out per the to up versus vs with ";
    const NOT_CONTENT: &str = " non pre post semi self anti multi inter intra cross sub re un co mm cm ml mg kg min hr day week month year fold mer ";
    const STD_PREFIX: &str = " self non cross fine pre post multi semi anti sub inter intra well high low long short real full open two three one first second single double deep end ";
    static WORD: LazyLock<Regex> = LazyLock::new(|| re(r"[\p{L}0-9]+(?:[-\u{2010}\u{2011}][\p{L}0-9]+){2,}"));
    static HYPHENATED: LazyLock<Regex> = LazyLock::new(|| re(r"^[\p{L}0-9]+(?:[-\u{2010}\u{2011}][\p{L}0-9]+)+$"));
    static FILE: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)\.(csv|tsv|json|toml|md|txt|py|rs|sh|png|jpe?g|pdf|tex|bib|dcm|nii|pt|pth|ya?ml)\b|^(https?:|tab:|fig:|eq:|sec:)|[_\\]|/.*/"));
    static COMMENT: LazyLock<Regex> = LazyLock::new(|| re(r"(?m)^\s*%.*$"));
    // a percent sign in a card's plain text is no LaTeX comment
    let text = clean(&COMMENT.replace_all(text, "").replace("\\_", "_").replace("\\%", " ").replace('%', " "));
    let mut found: Vec<String> = vec![];
    let mut push_unique = |w: String| {
        if !found.iter().any(|f| f.eq_ignore_ascii_case(&w)) {
            found.push(w);
        }
    };

    // 1. Existing rule: hyphenated words of 3+ content parts.
    for token in text.split_whitespace().filter(|t| !FILE.is_match(t.trim_matches(['(', ')', '[', ']', ',', ';', '"']))) {
        for m in WORD.find_iter(token) {
            let word = m.as_str();
            let parts: Vec<String> = word.split(['-', '\u{2010}', '\u{2011}']).map(str::to_lowercase).collect();
            if parts.iter().any(|p| SMALL.contains(&format!(" {p} "))) {
                continue;
            }
            let content = parts.iter().filter(|p| p.starts_with(char::is_alphabetic) && p.chars().count() > 1 && !NOT_CONTENT.contains(&format!(" {p} "))).count();
            let name = word.chars().skip(1).any(char::is_uppercase) && published.contains(word);
            if content >= 3 && !name {
                push_unique(word.to_string());
            }
        }
    }

    // 2. Two adjacent non-standard hyphenated compounds within the same clause ("Tail-average co-primary").
    let is_unusual_hyphen = |w: &str| -> bool {
        if !HYPHENATED.is_match(w) {
            return false;
        }
        let parts: Vec<String> = w.split(['-', '\u{2010}', '\u{2011}']).map(str::to_lowercase).collect();
        if parts.iter().any(|p| SMALL.contains(&format!(" {p} "))) {
            return false;
        }
        if parts.first().is_some_and(|p| STD_PREFIX.contains(&format!(" {p} "))) {
            return false;
        }
        let has_alpha = parts.iter().any(|p| p.starts_with(char::is_alphabetic) && p.chars().count() >= 2);
        let name = w.chars().skip(1).any(char::is_uppercase) && published.contains(w);
        let numeric_unit = parts.iter().all(|p| p.chars().all(|c| c.is_ascii_digit()) || NOT_CONTENT.contains(&format!(" {p} ")));
        has_alpha && !name && !numeric_unit
    };

    let mut prev: Option<&str> = None;
    for raw in text.split_whitespace() {
        let trimmed = raw.trim_matches(['(', ')', '[', ']', '"', '\'', '“', '”', '‘', '’']);
        let starts_clause = raw.starts_with(['(', '[']);
        let ends_clause = raw.ends_with(['.', ',', ';', ':', '!', '?', ')', ']']);
        let core = trimmed.trim_end_matches(['.', ',', ';', ':', '!', '?']);
        if starts_clause || core.is_empty() || FILE.is_match(core) {
            prev = None;
            continue;
        }
        if is_unusual_hyphen(core) {
            if let Some(p) = prev {
                let pair = format!("{p} {core}");
                if !published.contains(&pair) {
                    push_unique(pair);
                }
                prev = None;
            } else {
                prev = Some(core);
            }
        } else {
            prev = None;
        }
        if ends_clause {
            prev = None;
        }
    }

    found
}

/// Every hyphenated compound in `text` (including common ones like `state-of-the-art` and
/// `fine-tuned`) so the author can see all of them highlighted without triggering draft rewrites.
/// Skips LaTeX commands/refs/cites, file paths, numeric/unit forms (`95%-level`, `3-year-old`),
/// and proper model/code names containing digits or internal capitals (`COVID-19`, `DenseNet-121`).
// The author wants every compound highlighted regardless of whether it is common, while only
// excessive coined compounds (`coined()`) trigger automatic paragraph rewrites.
pub fn compounds(text: &str, published: &str) -> Vec<String> {
    static HYPH: LazyLock<Regex> = LazyLock::new(|| re(r"[\p{L}0-9]+(?:[-\u{2010}\u{2011}][\p{L}0-9]+)+"));
    static FILE: LazyLock<Regex> = LazyLock::new(|| re(r"(?i)\.(csv|tsv|json|toml|md|txt|py|rs|sh|png|jpe?g|pdf|tex|bib|dcm|nii|pt|pth|ya?ml)\b|^(https?:|tab:|fig:|eq:|sec:)|[_\\]|/.*/"));
    static COMMENT: LazyLock<Regex> = LazyLock::new(|| re(r"(?m)^\s*%.*$"));
    let text = clean(&COMMENT.replace_all(text, "").replace("\\_", "_").replace("\\%", " ").replace('%', " "));
    let mut found = coined(&text, published);
    let mut push_unique = |w: String| {
        if !found.iter().any(|f| f.eq_ignore_ascii_case(&w)) {
            found.push(w);
        }
    };
    for token in text.split_whitespace().filter(|t| !FILE.is_match(t.trim_matches(['(', ')', '[', ']', ',', ';', '"']))) {
        for m in HYPH.find_iter(token) {
            let word = m.as_str();
            let parts: Vec<&str> = word.split(['-', '\u{2010}', '\u{2011}']).collect();
            // Skip purely numeric/unit tokens or model/code names with digits (e.g. COVID-19, 3-year-old, DenseNet-121).
            if parts.iter().any(|p| p.chars().any(|c| c.is_ascii_digit())) {
                continue;
            }
            // Skip single-letter prefixes/names like X-ray or T-test only if all parts are 1 char, keep real words.
            if parts.iter().all(|p| p.chars().count() < 2) {
                continue;
            }
            let name = word.chars().skip(1).any(char::is_uppercase) && published.contains(word);
            if !name {
                push_unique(word.to_string());
            }
        }
    }
    found
}

/// What a writer is told when its reply holds coined compounds.
pub fn coined_note(words: &[String]) -> String {
    format!("\nYour reply used coined compounds: {}. Write the plain noun with a prepositional phrase instead (never stack three or more nouns/modifiers, with or without hyphens) and explain it once where it first stands.\n", words.join(", "))
}

/// LaTeX as a reader sees its words: no comments, maths, references, labels, cite keys,
/// command names or footnote marks.
pub fn clean(text: &str) -> String {
    static CUT: LazyLock<[(Regex, &str); 6]> = LazyLock::new(|| {
        [
            (re(r"(?m)(^|[^\\])%.*$"), "$1"),
            (re(r"(?s)\\begin\{(equation|align|gather|multline)\*?\}.*?\\end\{(equation|align|gather|multline)\*?\}|\$\$.*?\$\$|\\\[.*?\\\]|\\\(.*?\\\)"), " "),
            (re(r"(\\\$)|\$[^$]*\$"), "$1"),
            (re(r"\\(?:[A-Za-z]*(?:ref|Ref|cite)[A-Za-z]*|label|url|input|includegraphics|begin|end|pending[a-z]*)\*?(?:\[[^\]]*\])*(?:\{[^{}]*\})?"), " "),
            (re(r"\\[A-Za-z]+\*?|\\."), " "),
            (re(r"\^\{?[0-9]+\}?|[{}~]"), " "),
        ]
    });
    CUT.iter().fold(text.to_string(), |t, (r, to)| r.replace_all(&t, *to).into_owned())
}

/// Every distinct word of `texts`, a hyphenated word by its parts; numbers are not words.
pub fn collect(texts: &[&str]) -> Vec<Word> {
    static WORD: LazyLock<Regex> = LazyLock::new(|| re(r"[\p{Latin}0-9]+(?:[-'’][\p{Latin}0-9]+)*"));
    let mut found: BTreeMap<String, Word> = BTreeMap::new();
    for text in texts {
        let text = clean(text);
        let at: Vec<(usize, usize)> = WORD.find_iter(&text).map(|m| (m.start(), m.end())).collect();
        for (i, &(a, b)) in at.iter().enumerate() {
            // about eight words around it
            let (from, to) = (at[i.saturating_sub(3)].0, at[(i + 4).min(at.len() - 1)].1);
            let context = text[from..to].split_whitespace().collect::<Vec<_>>().join(" ");
            for part in text[a..b].split('-') {
                let word = part.to_lowercase();
                if word.chars().filter(|c| c.is_alphabetic()).count() < 2 {
                    continue;
                }
                let w = found.entry(word.clone()).or_insert_with(|| Word { word, count: 0, contexts: vec![] });
                w.count += 1;
                if w.contexts.len() < 3 && !w.contexts.contains(&context) {
                    w.contexts.push(context.clone());
                }
            }
        }
    }
    found.into_values().collect()
}

/// Unhyphenated 3–4 word noun/modifier stacks in `texts` with surrounding context (~3 words on each
/// side) so `oddwords::prompt()` can judge them in place. Filters out finite verbs, adverbs (`-ly`),
/// and comparatives so ordinary clause fragments (e.g. "average iou improved") are not sent.
// Without this, unhyphenated noun stacks built from ordinary words already in the card are silently
// dropped by `known_words(card)` and never checked by `pc-odd-words`.
pub fn collect_stacks(texts: &[&str]) -> Vec<Word> {
    const STOP: &str = " a an the and or but for nor so yet as at by from in into of off on onto out over per to under up upon versus vs with without than that this these those such each every any all both few many most some no not only also just very more much less least is are was were be been being have has had having do does did done can could may might must shall should will would it its they them their we us our he she his her there here where when while whereas although though because since if unless until after before during between among within across through about above below against along around behind beside beyond near toward towards whose which who whom what how why higher lower greater smaller larger better worse broader wider narrower stronger weaker fewer ";
    // Common prenominal `-ed` / `-ing` modifiers that legitimately appear inside noun stacks.
    const MOD_ED: &str = " locked pretrained enriched paired pooled fixed frozen held shared matched aligned weighted calibrated stratified validated fine tuned unadapted ";
    const MOD_ING: &str = " tuning training testing reading screening learning imaging weighting sampling resampling scaling blinding unblinding operating ranking scoring mapping starting ";
    static TOKEN: LazyLock<Regex> = LazyLock::new(|| re(r"[\p{Latin}0-9]+(?:[-'’][\p{Latin}0-9]+)*|[.,;:!?()\[\]]"));
    let mut found: BTreeMap<String, Word> = BTreeMap::new();
    for text in texts {
        let text = clean(text);
        let toks: Vec<(usize, usize, &str)> = TOKEN.find_iter(&text).map(|m| (m.start(), m.end(), m.as_str())).collect();
        let mut run: Vec<(usize, String)> = vec![];
        let flush = |run: &mut Vec<(usize, String)>, found: &mut BTreeMap<String, Word>| {
            if run.len() >= 3 {
                let take = run.len().min(4);
                let phrase = run[..take].iter().map(|x| x.1.as_str()).collect::<Vec<_>>().join(" ");
                let first_i = run[0].0;
                let last_i = run[take - 1].0;
                let ctx_start = toks[first_i.saturating_sub(3)].0;
                let ctx_end = toks[(last_i + 3).min(toks.len() - 1)].1;
                let ctx = text[ctx_start..ctx_end].split_whitespace().collect::<Vec<_>>().join(" ");
                let w = found.entry(phrase.clone()).or_insert_with(|| Word { word: phrase, count: 0, contexts: vec![] });
                w.count += 1;
                if w.contexts.len() < 3 && !w.contexts.contains(&ctx) {
                    w.contexts.push(ctx);
                }
            }
            run.clear();
        };
        for (idx, &(_, _, raw)) in toks.iter().enumerate() {
            let is_punct = raw.len() == 1 && ".,;:!?()[]".contains(raw);
            let low = raw.to_lowercase();
            let is_verb_or_adv = low.ends_with("ly")
                || (low.ends_with("ing") && !MOD_ING.contains(&format!(" {low} ")))
                || (low.ends_with("ed") && !MOD_ED.contains(&format!(" {low} ")));
            let is_content = !is_punct
                && !is_verb_or_adv
                && low.chars().filter(|c| c.is_alphabetic()).count() >= 3
                && !low.chars().any(|c| c.is_ascii_digit())
                && !STOP.contains(&format!(" {low} "));
            if is_content {
                run.push((idx, low));
            } else {
                flush(&mut run, &mut found);
            }
        }
        flush(&mut run, &mut found);
    }
    let mut out: Vec<Word> = found.into_values().collect();
    // Never silently truncate: longer stacks first (4-word stacks are more likely coined than 3-word ones), then by count.
    out.sort_by(|a, b| {
        b.word.split_whitespace().count().cmp(&a.word.split_whitespace().count())
            .then_with(|| b.count.cmp(&a.count))
            .then_with(|| a.word.cmp(&b.word))
    });
    out
}

/// The words of a card's own text that prose need not be judged on again: all but those the
/// card's check listed as odd.
pub fn known_words(rc: &RecordCard) -> BTreeSet<String> {
    let texts: Vec<&str> = card_texts(rc).iter().map(|x| x.1).collect();
    let odd: Vec<&str> = rc.odd.iter().map(|o| o.word.as_str()).collect();
    let odd: BTreeSet<String> = collect(&odd).into_iter().map(|w| w.word).collect();
    collect(&texts).into_iter().map(|w| w.word).filter(|w| !odd.contains(w)).collect()
}

pub fn prompt(words: &[Word], journal: &str) -> Prompt {
    let system = format!(
        "You are a reader of this journal who has never seen this lab's notes. Below is every distinct word of a paper's text with its count and up to three places it stands in.\n\
Go through ALL of them. List every word whose meaning in this paper you could not tell from general knowledge of the field, or that you would not expect to meet in a published paper used this way: a lab's own name for a model, group, dataset or stage; a literal translation; words about how the project was run (software, scripts, locking, releasing data) instead of about the study; a coined compound.\n\
A word being an ordinary English word, or a technical term elsewhere, does not make it fine: ask whether a published paper would use it for THIS thing. Standard clinical, statistical and machine-learning training vocabulary in its usual meaning is fine (frozen weights, fine-tuned, pretrained), and so are names of published methods, datasets and models.\n\
Look also for compounds that stack a noun, a noun and a participle, hyphenated or not, as well as unhyphenated 3–4 word coined noun stacks or 2-word lab shorthand in prose or table headers (distinct from standard field terms): give the plain noun or prepositional phrase as `instead`, and say how it was established in a note rather than inside the name.\n\
When a word is odd only in one phrase and fine elsewhere, `word` is that phrase of 2 or 3 words as it stands in its contexts, never the single word.\n\
`instead` is what a published paper would write: say what the thing is. It must not be another coined word. `why` is one short clause in Traditional Chinese.\n\
Reply with `odd`, one `word`, `instead` and `why` each.\n{TW}"
    );
    let mut user = String::new();
    if !journal.trim().is_empty() {
        user += &format!("Journal: {}\n\n", journal.trim());
    }
    user += "## Words\n";
    for w in words {
        user += &format!("{} ({}): {}\n", w.word, w.count, w.contexts.join(" | "));
    }
    Prompt { system, user }
}

pub fn schema() -> Value {
    let one = json_object(&[("word", json_string()), ("instead", json_string()), ("why", json_string())]);
    json_object(&[("odd", json_array(one))])
}

pub fn parse(reply: &str) -> Result<Vec<OddWord>, String> {
    #[derive(Deserialize)]
    struct Reply {
        odd: Vec<OddWord>,
    }
    json_in::<Reply>(reply).map(|r| r.odd).map_err(|e| format!("用詞：{e}"))
}

/// Whole words, any case. A hyphen parts words: `zorp` is in `zorp-based`.
pub fn found_in(text: &str, word: &str) -> bool {
    let parts: Vec<String> = word.split_whitespace().map(regex::escape).collect();
    if parts.is_empty() {
        return false;
    }
    let pattern = format!(r"(?:^|[^\p{{Alphabetic}}0-9]){}(?:$|[^\p{{Alphabetic}}0-9])", parts.join(r"\s+"));
    RegexBuilder::new(&pattern).case_insensitive(true).build().is_ok_and(|r| r.is_match(&clean(text)))
}

/// The answers that name a word of `texts`, each word once, a bad proposal taken off.
pub fn keep_present(odd: Vec<OddWord>, texts: &[&str]) -> Vec<OddWord> {
    let mut seen = BTreeSet::new();
    let mut kept: Vec<OddWord> = odd.into_iter().filter(|o| seen.insert(o.word.trim().to_lowercase()) && texts.iter().any(|t| found_in(t, &o.word))).collect();
    for o in &mut kept {
        if !offerable(o, texts) {
            o.instead.clear();
        }
    }
    kept
}

/// Whether a proposed replacement is shown at all: at most the word plus two words, no coined
/// compound, and no word the sentence already has.
// "automated checks" was offered as a phrase that made its sentence say "verification" twice.
fn offerable(o: &OddWord, texts: &[&str]) -> bool {
    let stems = |s: &str| -> BTreeSet<String> {
        s.split(|c: char| !c.is_alphanumeric()).filter(|w| w.chars().count() >= 5).map(|w| w.chars().take(5).collect::<String>().to_lowercase()).collect()
    };
    if o.instead.split_whitespace().count() > o.word.split_whitespace().count() + 2 || !coined(&o.instead, "").is_empty() {
        return false;
    }
    let new: BTreeSet<String> = stems(&o.instead).difference(&stems(&o.word)).cloned().collect();
    let word = o.word.to_lowercase();
    !texts.iter().flat_map(|t| crate::text::sentences(t)).filter(|x| found_in(x, &o.word)).any(|x| !new.is_disjoint(&stems(&x.to_lowercase().replace(&word, " "))))
}

/// The replacements the program may make by itself, `(word, instead)`: a card term with a lab
/// side and a paper side, and the author's own word list (`own`).
// An unconfirmed proposal applied by the program turned good sentences into nonsense.
pub fn confirmed_pairs(rc: &RecordCard, own: &[(String, String)]) -> Vec<(String, String)> {
    let terms = rc.terms.iter().filter(|t| !t.plain).map(|t| (t.lab.clone(), t.paper.clone()));
    own.iter().cloned().chain(terms).filter(|(a, b)| !a.trim().is_empty() && !b.trim().is_empty() && !a.eq_ignore_ascii_case(b)).collect()
}

/// `o` with the confirmed replacement, when there is one.
pub fn confirmed(o: &OddWord, pairs: &[(String, String)]) -> Option<OddWord> {
    let (_, to) = pairs.iter().find(|(from, _)| from.trim().eq_ignore_ascii_case(o.word.trim()))?;
    Some(OddWord { word: o.word.clone(), instead: to.clone(), why: o.why.clone() })
}

/// The mark on a paragraph for a word that was left as it is.
pub fn mark_line(o: &OddWord) -> String {
    let offer = if o.instead.is_empty() { String::new() } else { format!("，建議「{}」", o.instead) };
    format!("用詞「{}」讀者可能覺得怪{offer}（{}）。原句保留", o.word, o.why)
}

/// What of a card is judged, `(card label, text)`; the label is empty for the shared part.
/// Entries, captions, claims, grid headings and row labels, notes, the paper side of `terms`.
pub fn card_texts(rc: &RecordCard) -> Vec<(&str, &str)> {
    let mut out: Vec<(&str, &str)> = rc.entries.iter().map(|e| ("", e.text.as_str())).collect();
    for c in &rc.cards {
        let label = c.label.as_str();
        out.extend([(label, c.caption.as_str()), (label, c.claim.as_str())]);
        out.extend(c.grid.first().into_iter().flatten().map(|h| (label, h.as_str())));
        out.extend(c.grid.iter().skip(1).filter_map(|r| r.first()).map(|h| (label, h.as_str())));
        out.extend(c.notes.iter().map(|n| (label, n.as_str())));
    }
    out.extend(rc.terms.iter().map(|t| ("", t.paper.as_str())));
    out
}

/// One finding per odd word the card still has, on the first card that has it.
pub fn card_findings(rc: &RecordCard, odd: &[OddWord], note: bool) -> Vec<Finding> {
    let texts = card_texts(rc);
    odd.iter()
        .filter_map(|o| {
            let mut places = texts.iter().filter(|(_, t)| found_in(t, &o.word)).map(|(l, _)| *l).peekable();
            places.peek()?;
            Some(finding(places.find(|l| !l.is_empty()).unwrap_or("").to_string(), o, note))
        })
        .collect()
}

fn finding(card: String, o: &OddWord, note: bool) -> Finding {
    let offer = if o.instead.is_empty() { String::new() } else { format!("，改寫成「{}」", o.instead) };
    Finding { check: "odd_word".into(), card, detail: format!("用詞：讀者會覺得「{}」怪{offer}（{}）", o.word, o.why), note }
}

/// The writer's line: what not to use.
pub fn avoid_line(odd: &[OddWord]) -> String {
    if odd.is_empty() {
        return String::new();
    }
    // the word only: its proposal is not confirmed, and the card's terms say what to write instead
    let list: Vec<String> = odd.iter().map(|o| format!("\"{}\"", o.word)).collect();
    format!("\nWords a reader of this journal finds odd, never use them: {}.\n", list.join("; "))
}

/// The references, citations and numbers (with sign and %) of a piece of prose, in order.
fn facts(text: &str) -> Vec<String> {
    static FACT: LazyLock<Regex> = LazyLock::new(|| {
        re(r"\\[A-Za-z]*(?:ref|Ref|cite)[A-Za-z]*\*?(?:\[[^\]]*\])*\{[^{}]*\}|[0-9]+(?:(?:\{,\}|[.,])[0-9]+)*(?:\s*\\?%)?")
    });
    let text = text.replace('−', "-").replace("$-$", "-");
    FACT.find_iter(&text)
        .map(|m| {
            let fact: String = m.as_str().chars().filter(|c| !c.is_whitespace()).collect();
            // a hyphen is a sign unless it joins what stands before it (a range, a name)
            let sign = text[..m.start()].strip_suffix('-').is_some_and(|head| !head.ends_with(|c: char| c.is_alphanumeric() || c == '-' || c == '%'));
            if sign && !fact.starts_with('\\') { format!("-{fact}") } else { fact }
        })
        .collect()
}

/// A rewrite may change words only.
pub fn same_facts(before: &str, after: &str) -> bool {
    facts(before) == facts(after)
}

/// Signs and % are numbers, not punctuation: a backstop for a writer that spelled them out. A
/// range or interval written with a dash becomes "X to Y".
// Two interval forms in one paper read as two kinds of number.
pub fn number_forms(text: &str) -> String {
    static FORMS: LazyLock<[(Regex, &str); 3]> = LazyLock::new(|| {
        [
            // not a subtraction: nothing numeric stands before "minus"
            (re(r"(^\s*|[(\[=]\s*|[^0-9%$)\s(\[=]\s+)[Mm]inus\s+\$?([0-9]+(?:\.[0-9]+)?)\$?"), "${1}$$-${2}$$"),
            (re(r"([0-9]\$?)\s+(?:percent|per cent)\b"), "${1}\\%"),
            // between two numbers only: a dash before a sign or in a label is none
            (re(r"([0-9](?:\\?%)?\$?)\s*(?:--|–)\s*(\$?[+\-−]?\$?[0-9])"), "${1} to ${2}"),
        ]
    });
    FORMS.iter().fold(text.to_string(), |t, (r, to)| r.replace_all(&t, *to).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::draft::card::{Card, Entry, Term};

    fn odd(word: &str) -> OddWord {
        OddWord { word: word.into(), instead: "plain".into(), why: "行話".into() }
    }

    #[test]
    fn every_distinct_word_with_its_places_and_no_markup_or_numbers() {
        let text = "The Zorp model ran 12 times on 3.5 data~\\cite{smith2020}, see Table~\\ref{tab:main} and $x_{loss}$.\\label{sec:a} % hidden note\n\\emph{Zorp} scores were high.";
        let words = collect(&[text, "zorp again.", "zorp again."]);
        let names: Vec<&str> = words.iter().map(|w| w.word.as_str()).collect();
        for skipped in ["12", "3", "smith2020", "cite", "tab", "main", "ref", "loss", "sec", "hidden", "emph"] {
            assert!(!names.contains(&skipped), "{skipped}: {names:?}");
        }
        let zorp = words.iter().find(|w| w.word == "zorp").unwrap();
        assert_eq!(zorp.count, 4);
        assert_eq!(zorp.contexts.len(), 3, "different places only, at most three: {:?}", zorp.contexts);
        assert!(zorp.contexts.iter().all(|c| c.split_whitespace().count() <= 9), "{:?}", zorp.contexts);
    }

    #[test]
    fn the_prompt_says_what_is_normal_and_a_mock_reply_is_kept_only_for_words_that_stand_there() {
        let p = prompt(&collect(&["The frozen zorp wire was tested."]), "Journal X");
        for want in ["a coined compound", "frozen weights, fine-tuned, pretrained", "never seen this lab's notes", "for THIS thing", "a reader of this journal", "that phrase of 2 or 3 words"] {
            assert!(p.system.contains(want), "{want}");
        }
        assert!(p.user.contains("Journal X") && p.user.contains("zorp (1): The frozen zorp wire"), "{}", p.user);
        // a mock model
        let reply = r#"```json
{"odd":[{"word":"zorp wire","instead":"cable","why":"行話"},{"word":"absent","instead":"x","why":""},{"word":"Zorp wire","instead":"cable","why":""},{"word":"wir","instead":"x","why":""}]}
```"#;
        let kept = keep_present(parse(reply).unwrap(), &["The frozen zorp\nwire was tested."]);
        assert_eq!(kept.iter().map(|o| o.word.as_str()).collect::<Vec<_>>(), ["zorp wire"]);
        assert!(found_in("a zorp-based head", "zorp") && found_in("the pre-zorp head", "zorp") && found_in("a zorp-based head", "zorp-based"));
        assert!(!found_in("a zorpish head", "zorp") && !found_in("\\ref{fig:zorp}", "zorp"));
        assert!(parse("no json").is_err());
    }

    #[test]
    fn a_hyphenated_word_is_listed_by_its_parts_with_the_same_places() {
        let words = collect(&["The zorp-pretrained head was one of two."]);
        let names: Vec<&str> = words.iter().map(|w| w.word.as_str()).collect();
        assert!(names.contains(&"zorp") && names.contains(&"pretrained") && !names.contains(&"zorp-pretrained"), "{names:?}");
        let zorp = words.iter().find(|w| w.word == "zorp").unwrap();
        assert_eq!(zorp.contexts, ["The zorp-pretrained head was one of"]);
    }

    #[test]
    fn prose_skips_the_card_words_except_the_odd_ones() {
        let rc = RecordCard { entries: vec![Entry { text: "A zorp-based head was tested.".into(), ..Default::default() }], odd: vec![odd("zorp")], ..Default::default() };
        let known = known_words(&rc);
        assert!(known.contains("head") && known.contains("based") && !known.contains("zorp"), "{known:?}");
    }

    #[test]
    fn a_card_is_judged_on_what_the_paper_prints() {
        let card = Card {
            label: "tab:a".into(),
            caption: "capword".into(),
            claim: "claimword".into(),
            question: "questionword".into(),
            grid: vec![vec!["headword".into()], vec!["rowword".into(), "cellword".into()]],
            notes: vec!["noteword".into()],
            ..Default::default()
        };
        let rc = RecordCard {
            entries: vec![Entry { text: "entryword".into(), ..Default::default() }],
            terms: vec![Term { lab: "labword".into(), paper: "paperword".into(), ..Default::default() }],
            cards: vec![card],
            ..Default::default()
        };
        let texts: Vec<&str> = card_texts(&rc).iter().map(|x| x.1).collect();
        assert_eq!(texts, ["entryword", "capword", "claimword", "headword", "rowword", "noteword", "paperword"]);
        let found = card_findings(&rc, &[odd("rowword"), odd("paperword"), odd("labword")], true);
        assert_eq!(found.iter().map(|f| f.card.as_str()).collect::<Vec<_>>(), ["tab:a", ""]);
        assert!(found.iter().all(|f| f.note && f.check == "odd_word"));
        let line = avoid_line(&[odd("zorp")]);
        assert!(line.contains("\"zorp\"") && !line.contains("plain") && avoid_line(&[]).is_empty(), "{line}");
    }

    #[test]
    fn a_long_coined_or_repeating_proposal_is_not_offered() {
        let text = "Before release, zorp checks and trial runs verified the wug files.";
        let with = |instead: &str| keep_present(vec![OddWord { word: "zorp checks".into(), instead: instead.into(), why: "行話".into() }], &[text]).remove(0).instead;
        assert_eq!(with("automated tests"), "automated tests");
        assert_eq!(with("zorp tests"), "zorp tests", "the word's own parts are not a repeat");
        for bad in ["early stage zorp integrity test run", "pre-release-integrity tests", "integrity verification", "wug trial"] {
            assert!(with(bad).len() < bad.len(), "{bad}: {}", with(bad));
        }
        let o = keep_present(vec![OddWord { word: "zorp checks".into(), instead: "integrity verification".into(), why: "行話".into() }], &[text]).remove(0);
        assert!(!mark_line(&o).contains("建議") && mark_line(&odd("zorp")).contains("建議「plain」"));
    }

    #[test]
    fn only_a_confirmed_replacement_is_applied() {
        let rc = RecordCard {
            terms: vec![
                Term { lab: "arm 1".into(), paper: "zorp model".into(), ..Default::default() },
                Term { lab: "wug head".into(), paper: "wug classifier".into(), plain: true, ..Default::default() },
            ],
            ..Default::default()
        };
        let pairs = confirmed_pairs(&rc, &[("utilize".into(), "use".into())]);
        assert_eq!(confirmed(&odd("Arm 1"), &pairs).unwrap().instead, "zorp model");
        assert_eq!(confirmed(&odd("utilize"), &pairs).unwrap().instead, "use");
        assert!(confirmed(&odd("automated checks"), &pairs).is_none() && confirmed(&odd("wug head"), &pairs).is_none());
    }

    #[test]
    fn coined_catches_unhyphenated_and_adjacent_compound_stacks() {
        assert!(coined("Tail-average co-primary results are shown.", "").iter().any(|w| w.eq_ignore_ascii_case("Tail-average co-primary")));
        // Normal multi-word academic phrases must NEVER trigger false positives in `coined()`.
        for ok in [
            "Area under the receiver operating characteristic curve was 0.85.",
            "A large prospective cohort was evaluated on the held-out test set.",
            "Confidence intervals were computed with 2,000 bootstrap resamples.",
            "Many subjects remain asymptomatic during initial screening.",
            "A joint fracture classification model used four transpose convolutional layers.",
            "The self-supervised fine-tuned encoder was tested.",
        ] {
            assert!(coined(ok, "").is_empty(), "false positive on {ok:?}: {:?}", coined(ok, ""));
        }
        // Unhyphenated coined noun stacks are judged in context by `oddwords::prompt()`.
        let p = prompt(&collect(&["The lab shorthand was tested."]), "Journal X");
        assert!(p.system.contains("unhyphenated 3–4 word coined noun stacks"), "{}", p.system);
    }

    #[test]
    fn compounds_highlights_common_and_coined_compounds_alike() {
        let text = "A state-of-the-art fine-tuned model beat zorp-bank-sorted baselines on COVID-19 and DenseNet-121 (95\\%-level).";
        // `coined()` only triggers rewrites on excessive coined compounds, not common ones.
        assert_eq!(coined(text, ""), vec!["zorp-bank-sorted"]);
        // `compounds()` highlights both common and coined compounds, skipping model/code names with digits.
        let all = compounds(text, "");
        for want in ["zorp-bank-sorted", "state-of-the-art", "fine-tuned"] {
            assert!(all.iter().any(|w| w == want), "missing {want} in {all:?}");
        }
        assert!(!all.iter().any(|w| w == "COVID-19" || w == "DenseNet-121" || w.contains("95")), "{all:?}");
    }

    #[test]
    fn collect_stacks_extracts_unhyphenated_noun_stacks_for_odd_words() {
        let text = "The four model calibration cohort showed baseline tuning bias in pre-release compatibility expectations and zero shot context. Average iou improved and models incorporated gans.";
        let stacks = collect_stacks(&[text]);
        let phrases: Vec<&str> = stacks.iter().map(|w| w.word.as_str()).collect();
        assert!(phrases.contains(&"four model calibration cohort"), "{phrases:?}");
        assert!(phrases.contains(&"baseline tuning bias"), "{phrases:?}");
        assert!(phrases.contains(&"pre-release compatibility expectations"), "{phrases:?}");
        assert!(phrases.contains(&"zero shot context"), "{phrases:?}");
        // Ordinary verb clause fragments must not be flagged as noun stacks.
        assert!(!phrases.iter().any(|p| p.contains("improved") || p.contains("incorporated")), "{phrases:?}");
        // Context includes surrounding words, not just the phrase itself.
        let bias = stacks.iter().find(|w| w.word == "baseline tuning bias").unwrap();
        assert!(bias.contexts[0].contains("showed") && bias.contexts[0].contains("in"), "{:?}", bias.contexts);
        // Single-word known_words never hide multi-word stacks.
        let known: BTreeSet<String> = ["four", "model", "calibration", "cohort", "baseline", "tuning", "bias", "zero", "shot", "context"]
            .into_iter()
            .map(String::from)
            .collect();
        assert!(stacks.iter().all(|w| !known.contains(&w.word)));
    }
}
