//! One-shot paragraph composition, engine-agnostic.
//!
//! The same request, the same retrieved phrases and the same prompt go to
//! whichever engine runs it (local model, home server, Claude). The output is
//! parsed and validated here, so every engine is held to the user's phrase
//! bank in the same way ("tone lock").

use crate::profile::{Phrase, Profile};
use crate::retrieve::{search, search_transitions, Hit, Query};
use crate::text::{strip_latex, tokens, word_count};
use crate::usage::{Choice, Seen};
use crate::variants::Variant;
use regex::Regex;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

#[derive(Debug, Clone, Deserialize)]
pub struct ComposeRequest {
    /// One point per line. A leading `!` marks it as emphasised.
    pub points: String,
    pub section: String,
    #[serde(default)]
    pub function: Option<String>,
    #[serde(default = "default_min")]
    pub min_words: usize,
    #[serde(default = "default_max")]
    pub max_words: usize,
    #[serde(default = "default_language")]
    pub language: String,
    #[serde(default)]
    pub before: Option<String>,
    #[serde(default)]
    pub after: Option<String>,
    /// What the whole paper argues; every paragraph must serve it.
    #[serde(default)]
    pub key_value: Option<String>,
    /// Where the new paragraph goes in its section (0-based) and how many paragraphs the
    /// section will have: picks the guide's sentence structures ([`crate::patterns`]).
    #[serde(default)]
    pub index: Option<usize>,
    #[serde(default)]
    pub count: Option<usize>,
    /// Decides among equally used wordings of a pattern ([`crate::usage::choose`]): drafting passes a
    /// seed of the paper and the paragraph, so the author's own template is not always the first.
    #[serde(default)]
    pub turn: u64,
    /// Optional tag / keyword hints (Chinese `place`/`tone` hints or English keywords from skeleton).
    #[serde(default)]
    pub tag_hints: Vec<String>,
}

impl ComposeRequest {
    /// The paragraph's situation for [`crate::patterns::select`].
    pub fn situation(&self) -> crate::patterns::Situation<'_> {
        crate::patterns::Situation { section: &self.section, function: self.function.as_deref().unwrap_or(""), index: self.index.unwrap_or(0), count: self.count.unwrap_or(0) }
    }
}

fn default_min() -> usize {
    120
}
fn default_max() -> usize {
    180
}
fn default_language() -> String {
    "en".into()
}

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct Point {
    pub text: String,
    pub emphasis: bool,
}

/// Parse the user's bullet list. Accepts `-`, `*`, `•` and numbering; a
/// leading `!` (or full-width `！`) marks emphasis.
pub fn parse_points(raw: &str) -> Vec<Point> {
    raw.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(|l| {
            let l = l.trim_start_matches(['-', '*', '•']).trim_start();
            let l = l
                .trim_start_matches(|c: char| c.is_ascii_digit())
                .trim_start_matches(['.', ')'])
                .trim_start();
            let (emphasis, text) = match l.strip_prefix('!').or_else(|| l.strip_prefix('！')) {
                Some(rest) => (true, rest.trim()),
                None => (false, l),
            };
            Point { text: text.to_string(), emphasis }
        })
        .filter(|p| !p.text.is_empty())
        .collect()
}

/// Phrases offered to the engine as the allowed patterns.
pub fn reference_phrases(profile: &Profile, req: &ComposeRequest, points: &[Point]) -> Vec<Hit> {
    reference_phrases_seen(profile, req, points, &Seen::default())
}

/// [`reference_phrases`] with what the section being written has already said: a sentence said
/// there in every wording it has drops down the list, so the same one is not used over and over.
/// One that still has an unused wording keeps its place.
pub fn reference_phrases_seen(profile: &Profile, req: &ComposeRequest, points: &[Point], seen: &Seen) -> Vec<Hit> {
    let rank = |mut hits: Vec<Hit>, keep: usize| {
        // the author's voice only: a row marked as guide material is never offered as his pattern
        hits.retain(|h| !h.phrase.tags.iter().any(|t| crate::styleprofile::is_guide_mark(t)));
        for h in &mut hits {
            h.score -= seen.penalty(&h.phrase, &profile.variants);
        }
        hits.sort_by(|a, b| b.score.total_cmp(&a.score).then_with(|| a.phrase.id.cmp(&b.phrase.id)));
        hits.truncate(keep);
        hits
    };
    let text = points.iter().map(|p| p.text.as_str()).collect::<Vec<_>>().join(" ");
    let fn_want = req.function.as_deref().map(str::trim).filter(|f| !f.is_empty());
    // a wider net than is offered, so a used pattern has others to fall behind
    let mut hits = if let Some(f) = fn_want {
        let mut exact = search(
            &profile.phrases,
            &Query {
                section: Some(req.section.clone()),
                function: Some(f.to_string()),
                position: None,
                text: Some(text.clone()),
                tags: req.tag_hints.clone(),
                limit: Some(24),
            },
        );
        for h in &mut exact {
            h.score += 3.0;
        }
        let mut chosen = rank(exact, 8);
        if chosen.len() < 8 {
            let mut broad = rank(
                search(
                    &profile.phrases,
                    &Query {
                        section: Some(req.section.clone()),
                        function: None,
                        position: None,
                        text: Some(text.clone()),
                        tags: req.tag_hints.clone(),
                        limit: Some(24),
                    },
                ),
                16,
            );
            for h in broad.drain(..) {
                if chosen.len() >= 8 {
                    break;
                }
                if !chosen.iter().any(|x| x.phrase.id == h.phrase.id) {
                    chosen.push(h);
                }
            }
        }
        chosen
    } else {
        rank(
            search(
                &profile.phrases,
                &Query {
                    section: Some(req.section.clone()),
                    function: None,
                    position: None,
                    text: Some(text.clone()),
                    tags: req.tag_hints.clone(),
                    limit: Some(24),
                },
            ),
            8,
        )
    };
    // Always offer some transitions so sentences can be linked in the user's voice:
    // matches position=="transition" OR function=="transition", preferring the current section
    // and falling back to any section with relevance scoring against points/context.
    let transitions = rank(
        search_transitions(&profile.phrases, &req.section, Some(&text), &req.tag_hints, 12),
        3,
    );
    for t in transitions {
        if !hits.iter().any(|h| h.phrase.id == t.phrase.id) {
            hits.push(t);
        }
    }
    hits
}

/// Patterns one paragraph of a paper is offered at most.
const OFFERED: usize = 4;

/// Shares the bank out among the paragraphs of a paper (`paras`, in paper order, each with its
/// key) before any of them is written: each pattern goes to one paragraph, a turn each.
// Sections are written side by side, so no paragraph could see what the others took.
pub fn reserve(profile: &Profile, paras: &[(String, ComposeRequest)], seen: &Seen) -> BTreeMap<String, Vec<Hit>> {
    let candidates: Vec<Vec<Hit>> = paras
        .iter()
        .map(|(_, req)| {
            let mut hits = reference_phrases_seen(profile, req, &parse_points(&req.points), seen);
            // only where it fits: something besides its priority speaks for it
            hits.retain(|h| h.score + seen.penalty(&h.phrase, &profile.variants) > h.phrase.priority as f32 * 0.2 + 0.01);
            hits
        })
        .collect();
    let mut out: BTreeMap<String, Vec<Hit>> = paras.iter().map(|(k, _)| (k.clone(), vec![])).collect();
    let mut taken = BTreeSet::new();
    for _ in 0..OFFERED {
        for ((key, _), hits) in paras.iter().zip(&candidates) {
            if let Some(h) = hits.iter().find(|h| !taken.contains(&h.phrase.id)) {
                taken.insert(h.phrase.id.clone());
                out.entry(key.clone()).or_default().push(h.clone());
            }
        }
    }
    out
}

/// The fixed words of a template, between its slots.
fn frame(template: &str) -> Vec<Vec<String>> {
    static SLOT: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\{[^{}]*\}").expect("pattern"));
    SLOT.split(template).map(plain_words).filter(|w| !w.is_empty()).collect()
}

fn plain_words(s: &str) -> Vec<String> {
    s.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(str::to_lowercase).collect()
}

/// A frame said twice in `paragraphs` (in paper order): `(later paragraph, its fixed words)`.
/// A frame counts with a run of four fixed words, or six in all.
pub fn bank_repeats(phrases: &[Phrase], variants: &[Variant], paragraphs: &[&str]) -> Vec<(usize, String)> {
    let said: Vec<(usize, Vec<String>)> = paragraphs.iter().enumerate().flat_map(|(k, p)| crate::text::sentences(p).into_iter().map(move |x| (k, plain_words(&x)))).collect();
    let holds = |words: &[String], frame: &[Vec<String>]| {
        let mut from = 0;
        frame.iter().all(|chunk| match words[from..].windows(chunk.len()).position(|w| w == chunk.as_slice()) {
            Some(at) => {
                from += at + chunk.len();
                true
            }
            None => false,
        })
    };
    let mut out: Vec<(usize, String)> = vec![];
    for p in phrases {
        let mut at = vec![];
        let mut shown = String::new();
        for (_, wording) in crate::usage::keyed(p, variants) {
            let f = frame(wording);
            if f.iter().map(Vec::len).max().unwrap_or(0) < 4 && f.iter().map(Vec::len).sum::<usize>() < 6 {
                continue;
            }
            for (i, (k, words)) in said.iter().enumerate() {
                if holds(words, &f) && !at.iter().any(|(j, _)| *j == i) {
                    at.push((i, *k));
                    shown = f.iter().map(|c| c.join(" ")).collect::<Vec<_>>().join(" … ");
                }
            }
        }
        at.sort();
        for (_, k) in at.into_iter().skip(1) {
            out.push((k, shown.clone()));
        }
    }
    out.sort();
    out.dedup();
    out
}

#[derive(Debug, Clone, Serialize)]
pub struct Prompt {
    pub system: String,
    pub user: String,
}

/// The wording of each offered pattern, in the order of `refs`: the least used one, and among
/// equally used ones `req.turn` (and the place in the list) decides.
pub fn offered<'a>(profile: &'a Profile, req: &ComposeRequest, refs: &'a [Hit], seen: &Seen) -> Vec<Choice<'a>> {
    refs.iter().enumerate().map(|(i, h)| crate::usage::choose(&h.phrase, &profile.variants, seen, req.turn.wrapping_add(i as u64))).collect()
}

/// The wording keys the sentences of `draft` used (one per sentence that names an offered
/// pattern); `offered` = the keys of [`offered`], in the order of `refs`.
pub fn used_keys(refs: &[Hit], offered: &[String], draft: &Draft) -> Vec<String> {
    draft
        .sentences
        .iter()
        .filter_map(|s| s.phrase_id.as_deref())
        .filter_map(|id| refs.iter().position(|h| h.phrase.id == id))
        .filter_map(|i| offered.get(i).cloned())
        .collect()
}

/// `style` = the author's style notes (`draft::style_text`; empty: none), as rules to follow.
pub fn build_prompt(profile: &Profile, req: &ComposeRequest, points: &[Point], refs: &[Hit], style: &str) -> Prompt {
    build_prompt_seen(profile, req, points, refs, style, &Seen::default())
}

/// [`build_prompt`] with what the author's drafts already used ([`crate::usage`]).
// Without the seen list the same wording is offered again while unused ones are left.
pub fn build_prompt_seen(profile: &Profile, req: &ComposeRequest, points: &[Point], refs: &[Hit], style: &str, seen: &Seen) -> Prompt {
    let lang = if req.language.starts_with("zh") { "Traditional Chinese" } else { "English" };
    let system = format!(
        "You write one paragraph of an academic paper in the author's own voice.\n\
Rules:\n\
1. The points are the only source of content: they are what the author wants to convey (his motivation, the facts, his own view), and every claim, number and finding comes from them.\n\
2. The author's patterns below are options in the author's voice: use one only where its situation is what the point says, each at most once, and otherwise write a plain sentence. \
A pattern gives the sentence frame and its fixed words, and you fill the {{slots}} from the point. \
Where a pattern lists other words for a word of its frame, you may use one of them when its note fits. \
You may join related points in one sentence and add the transitions the patterns use. \
A pattern is a sentence frame, never a source of content. \
Do not reproduce any sentence from the author's earlier papers. \
A pattern marked \"reword\" has already been written this way in this section: take another pattern when one fits, and if you do use it, keep its order of parts and change its fixed words. \
A pattern that fits no point is not used.\n\
3. Do not polish, embellish, or add rhetoric. Do not add claims, numbers, methods, experiments or citations that are not in the points.\n\
4. Cover every point: keep the author's motivation and his own view recognisable, not only the facts. Points marked EMPHASIS must appear in the first or the last sentence.\n\
5. Length: aim for {min} to {max} words, but never pad: a shorter paragraph is right when the points are few. Language: {lang}.\n\
6. Avoid these words: {avoid}.\n\
7. Reply with JSON only: {{\"sentences\":[{{\"text\":\"...\",\"phrase_id\":\"P001\"}}]}}. \
Use \"phrase_id\": null for a sentence that uses no pattern.",
        min = req.min_words,
        max = req.max_words,
        avoid = if profile.vocabulary.is_empty() {
            "none".to_string()
        } else {
            profile.vocabulary.iter().map(|v| format!("\"{}\"", v.avoid)).collect::<Vec<_>>().join(", ")
        },
    );

    let mut system = system;
    if let Some(k) = req.key_value.as_deref().map(str::trim).filter(|k| !k.is_empty()) {
        system += &format!("\n8. The whole paper argues one key value: \"{k}\". Every sentence must serve it; do not drift to other topics.");
    }

    let mut user = format!("Section: {}\n", req.section);
    if let Some(f) = req.function.as_deref().filter(|f| !f.is_empty()) {
        user += &format!("Paragraph function: {f}\n");
    }
    user += "\nAuthor's patterns:\n";
    let chosen = offered(profile, req, refs, seen);
    for (h, c) in refs.iter().zip(&chosen) {
        let p = &h.phrase;
        let wording = c.wording;
        let marks = if c.worn { " (reword)" } else { "" };
        user += &format!("- {} [{} / {}] {}{}\n", p.id, p.function, p.position, wording, marks);
        for s in crate::variants::swaps(p, &profile.variants, wording) {
            let opts: Vec<String> = s
                .options
                .iter()
                .map(|(w, n)| if n.is_empty() { format!("\"{w}\"") } else { format!("\"{w}\" ({n})") })
                .collect();
            user += &format!("    \"{}\" may also be: {}\n", s.slot, opts.join("; "));
        }
    }
    user += "\nPoints:\n";
    for p in points {
        user += &format!("- {}{}\n", if p.emphasis { "EMPHASIS: " } else { "" }, p.text);
    }
    if let Some(b) = req.before.as_deref().filter(|s| !s.trim().is_empty()) {
        user += &format!("\nPrevious paragraph (link to it, do not repeat it):\n{b}\n");
    }
    if let Some(a) = req.after.as_deref().filter(|s| !s.trim().is_empty()) {
        user += &format!("\nNext paragraph (lead into it):\n{a}\n");
    }
    crate::draft::with_style(Prompt { system, user }, style)
}

/// Append the author's phrase-bank patterns to an existing prompt (such as a rules-leaf prompt)
/// so the rules path keeps the author's sentence patterns instead of discarding them.
// Without this, paragraphs drafted via rules leaves ignore the author's phrase bank completely.
pub fn with_author_patterns(mut prompt: Prompt, profile: &Profile, req: &ComposeRequest, refs: &[Hit], seen: &Seen) -> Prompt {
    if refs.is_empty() {
        return prompt;
    }
    prompt.system += "\nAuthor's patterns: use an offered pattern below only where its situation fits a point (each at most once, filling {slots} from the inputs; never invent content from a pattern). Set `phrase_id` to its id when used, else null.\n";
    prompt.user += "\nAuthor's patterns:\n";
    let chosen = offered(profile, req, refs, seen);
    for (h, c) in refs.iter().zip(&chosen) {
        let p = &h.phrase;
        let wording = c.wording;
        let marks = if c.worn { " (reword)" } else { "" };
        prompt.user += &format!("- {} [{} / {}] {}{}\n", p.id, p.function, p.position, wording, marks);
        for s in crate::variants::swaps(p, &profile.variants, wording) {
            let opts: Vec<String> = s
                .options
                .iter()
                .map(|(w, n)| if n.is_empty() { format!("\"{w}\"") } else { format!("\"{w}\" ({n})") })
                .collect();
            prompt.user += &format!("    \"{}\" may also be: {}\n", s.slot, opts.join("; "));
        }
    }
    prompt
}

/// `prompt` with the guide's sentence structures for this paragraph (a [`crate::patterns::block`];
/// empty: unchanged). They go after the author's own patterns and say they are not his voice.
pub fn with_patterns(mut prompt: Prompt, block: &str) -> Prompt {
    if !block.trim().is_empty() {
        prompt.user += block;
    }
    prompt
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Sentence {
    pub text: String,
    #[serde(default)]
    pub phrase_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Draft {
    pub sentences: Vec<Sentence>,
}

/// A JSON Schema object with these fields, all required and nothing else:
/// the shape every engine's structured output accepts (Claude, Claude Code,
/// llama-server `json_schema`).
pub fn json_object(fields: &[(&str, serde_json::Value)]) -> serde_json::Value {
    let props: serde_json::Map<String, serde_json::Value> = fields.iter().map(|(k, v)| (k.to_string(), v.clone())).collect();
    let required: Vec<&str> = fields.iter().map(|(k, _)| *k).collect();
    serde_json::json!({ "type": "object", "properties": props, "required": required, "additionalProperties": false })
}

pub fn json_array(items: serde_json::Value) -> serde_json::Value {
    serde_json::json!({ "type": "array", "items": items })
}

pub fn json_string() -> serde_json::Value {
    serde_json::json!({ "type": "string" })
}

/// A string, or null when there is none.
pub fn json_string_or_null() -> serde_json::Value {
    serde_json::json!({ "anyOf": [{ "type": "string" }, { "type": "null" }] })
}

/// `v`, or null.
pub fn json_nullable(v: serde_json::Value) -> serde_json::Value {
    serde_json::json!({ "anyOf": [v, { "type": "null" }] })
}

/// The reply `build_prompt` asks for.
pub fn reply_schema() -> serde_json::Value {
    json_object(&[("sentences", json_array(json_object(&[("text", json_string()), ("phrase_id", json_string_or_null())])))])
}

/// Parse the engine's reply. Tolerates code fences and text around the JSON.
pub fn parse_draft(reply: &str) -> Result<Draft, String> {
    let start = reply.find('{').ok_or("no JSON object in reply")?;
    let end = reply.rfind('}').ok_or("no JSON object in reply")?;
    let draft: Draft = serde_json::from_str(&reply[start..=end]).map_err(|e| e.to_string())?;
    if draft.sentences.is_empty() {
        return Err("reply has no sentences".into());
    }
    Ok(draft)
}

#[derive(Debug, Clone, Serialize)]
pub struct DraftCheck {
    pub words: usize,
    /// Sentences that use one of the offered patterns.
    pub covered: usize,
    pub total: usize,
    pub problems: Vec<String>,
}

impl DraftCheck {
    pub fn ok(&self) -> bool {
        self.problems.is_empty()
    }
}

pub fn check_draft(profile: &Profile, req: &ComposeRequest, points: &[Point], refs: &[Hit], draft: &mut Draft) -> DraftCheck {
    let mut problems = Vec::new();
    // Unknown ids are cleared, not trusted: coverage counts only real patterns.
    let mut covered = 0;
    for s in &mut draft.sentences {
        match &s.phrase_id {
            Some(id) if refs.iter().any(|h| &h.phrase.id == id) => covered += 1,
            Some(id) => {
                problems.push(format!("unknown pattern id {id}"));
                s.phrase_id = None;
            }
            None => {}
        }
    }
    let words: usize = draft.sentences.iter().map(|s| word_count(&s.text)).sum();
    // Word counts only make sense for space-separated languages.
    if !req.language.starts_with("zh") {
        let slack = |n: usize| n / 5; // 20% tolerance
        if words + slack(req.min_words) < req.min_words || words > req.max_words + slack(req.max_words) {
            problems.push(format!("length {words} words, asked {}-{}", req.min_words, req.max_words));
        }
    }
    let n = draft.sentences.len();
    for p in points.iter().filter(|p| p.emphasis) {
        let want: Vec<String> = tokens(&p.text);
        let edge = [draft.sentences.first(), draft.sentences.last()]
            .into_iter()
            .flatten()
            .map(|s| tokens(&s.text))
            .any(|have| !want.is_empty() && want.iter().filter(|w| have.contains(w)).count() * 2 >= want.len());
        if !edge {
            problems.push(format!("emphasised point not in first or last sentence: {}", p.text));
        }
    }
    for s in &draft.sentences {
        let plain = format!(" {} ", strip_latex(&s.text).to_lowercase());
        // the author's words only: an outside word is offered to the model, never enforced
        for v in profile.vocabulary.iter().filter(|v| v.source.is_empty()) {
            if crate::check::contains_word(&plain, &v.avoid.to_lowercase()) {
                problems.push(format!("avoided word used: {}", v.avoid));
            }
        }
    }
    DraftCheck { words, covered, total: n, problems }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::profile::{Manifest, Phrase, VocabEntry};

    fn profile() -> Profile {
        let ph = |id: &str, section: &str, function: &str, t: &str| Phrase {
            id: id.into(),
            section: section.into(),
            function: function.into(),
            position: "opening".into(),
            template: t.into(),
            example: String::new(),
            tags: vec![],
            priority: 3,
        };
        Profile {
            root: Default::default(),
            authors: vec![],
            affiliations: vec![],
            variants: Vec::new(),
            style_checks: Default::default(),
            exemplar_tags: Default::default(),
            outside_exemplars: vec![],
            manifest: Manifest { name: "t".into(), schema_version: 1, language: "en".into() },
            phrases: vec![
                ph("P1", "Result", "finding", "Compared with {baseline}, {method} improves {metric} by {value}."),
                ph("P2", "Result", "evidence", "These results indicate that {claim}."),
                ph("T1", "Any", "transition", "In contrast, {x}."),
            ],
            expressions: vec![],
            vocabulary: vec![VocabEntry { avoid: "utilize".into(), prefer: "use".into(), note: String::new(), source: String::new() }],
            rules: vec![],
        }
    }

    fn req() -> ComposeRequest {
        ComposeRequest {
            points: "- ! recall improves by 12%\n- gain largest on long inputs".into(),
            section: "Result".into(),
            function: None,
            min_words: 10,
            max_words: 60,
            language: "en".into(),
            before: None,
            after: None,
            key_value: None,
            index: None,
            count: None,
            turn: 0,
            tag_hints: vec![],
        }
    }

    #[test]
    fn each_pattern_is_reserved_for_one_paragraph_in_paper_order() {
        let mut pr = profile();
        pr.phrases = (1..=6).map(|i| Phrase { id: format!("P{i}"), section: "Result".into(), function: "f".into(), position: "body".into(), template: format!("The recall of {{x}} number {i} improves."), example: String::new(), tags: vec![], priority: 3 }).collect();
        pr.phrases.push(Phrase { id: "Z".into(), section: "Result".into(), function: "f".into(), position: "body".into(), template: "Quokka marmot {x}.".into(), example: String::new(), tags: vec![], priority: 5 });
        let paras: Vec<(String, ComposeRequest)> = ["a", "b"].iter().map(|k| (k.to_string(), req())).collect();
        let got = reserve(&pr, &paras, &Seen::default());
        let ids = |k: &str| got[k].iter().map(|h| h.phrase.id.as_str()).collect::<Vec<_>>();
        assert_eq!((ids("a"), ids("b")), (vec!["P1", "P3", "P5"], vec!["P2", "P4", "P6"]), "a turn each, none twice, none that fits nothing");
        assert_eq!(reserve(&pr, &paras, &Seen::default())["b"][0].phrase.id, "P2", "every call agrees");
    }

    #[test]
    fn a_stock_frame_said_twice_is_found_in_the_later_paragraph() {
        let ph = |id: &str, t: &str| Phrase { id: id.into(), section: "Any".into(), function: "f".into(), position: "body".into(), template: t.into(), example: String::new(), tags: vec![], priority: 3 };
        let bank = [ph("A", "When a zorp has to keep {goal}, the first thing to try is to {approach}."), ph("B", "However, {process} is slow and dull."), ph("C", "In contrast, {x}.")];
        let paras = [
            "When a zorp has to keep zorp safety, the first thing to try is to test wugs. In contrast, blickets fail.",
            "However, wug sorting is time intensive and laborious. In contrast, dax counts rise.",
            "When a zorp has to keep dax yield, the first thing to try is to sort them. However, this is new.",
        ];
        let got = bank_repeats(&bank, &[], &paras);
        assert_eq!(got.len(), 1, "{got:?}");
        assert_eq!(got[0].0, 2);
        assert!(got[0].1.starts_with("when a zorp has to keep"), "{got:?}");
    }

    #[test]
    fn key_value_becomes_a_rule() {
        let pr = profile();
        let mut r = req();
        let pts = parse_points(&r.points);
        assert!(!build_prompt(&pr, &r, &pts, &[], "").system.contains("key value"));
        r.key_value = Some("提升骨折判讀的可解釋性".into());
        assert!(build_prompt(&pr, &r, &pts, &[], "").system.contains("8. The whole paper argues one key value: \"提升骨折判讀的可解釋性\""));
    }

    #[test]
    fn a_pattern_is_a_frame_not_content() {
        // Gemma copied example content (other experiments, other numbers)
        // into drafts while padding to length; the prompt must say a pattern is a frame only.
        let pr = profile();
        let r = req();
        let pts = parse_points(&r.points);
        let s = build_prompt(&pr, &r, &pts, &[], "").system;
        assert!(s.contains("A pattern that fits no point is not used"));
        assert!(s.contains("options in the author's voice") && s.contains("otherwise write a plain sentence"));
        assert!(s.contains("never a source of content"));
        assert!(s.contains("Do not reproduce any sentence from the author's earlier papers"));
        assert!(!s.contains("example") && !s.contains("keeping the pattern wording"));
        assert!(s.contains("never pad"));
    }

    fn with_variants() -> (Profile, Vec<Hit>) {
        use crate::variants::Variant;
        let v = |id: &str, kind: &str, text: &str, slot: &str, note: &str| Variant { id: id.into(), pattern: "P2".into(), kind: kind.into(), text: text.into(), slot: slot.into(), note: note.into() };
        let mut pr = profile();
        pr.phrases[1].template = "The {sample} was approved by {board}.".into();
        pr.phrases[1].example = "Zebra quokka marmot published sentence about nothing real.".into();
        pr.variants = vec![
            v("V1", "variant", "{board} approved the {sample}.", "", ""),
            v("V2", "swap", "granted", "approved", "more formal"),
            v("V3", "swap", "cleared", "approved", ""),
        ];
        let refs = vec![Hit { phrase: pr.phrases[1].clone(), score: 1.0 }];
        (pr, refs)
    }

    #[test]
    fn the_published_example_is_never_in_the_prompt() {
        let (pr, refs) = with_variants();
        let r = req();
        let pts = parse_points(&r.points);
        let p = build_prompt(&pr, &r, &pts, &refs, "");
        assert!(p.user.contains("P2"));
        assert!(!p.system.contains("Zebra quokka") && !p.user.contains("Zebra quokka"));
        assert!(!p.user.contains("example"));
    }

    #[test]
    fn the_wording_rotates_with_the_turn() {
        let (pr, refs) = with_variants();
        let mut r = req();
        let pts = parse_points(&r.points);
        assert!(build_prompt(&pr, &r, &pts, &refs, "").user.contains("- P2 [evidence / opening] The {sample} was approved by {board}.\n"));
        r.turn = 1;
        let u = build_prompt(&pr, &r, &pts, &refs, "").user;
        assert!(u.contains("- P2 [evidence / opening] {board} approved the {sample}.\n"), "{u}");
        r.turn = 2;
        assert!(build_prompt(&pr, &r, &pts, &refs, "").user.contains("The {sample} was approved by {board}."));
    }

    #[test]
    fn a_sentence_already_said_in_the_section_is_not_offered_again() {
        let (pr, refs) = with_variants();
        let r = req();
        let pts = parse_points(&r.points);
        let mut u = crate::usage::Usage::default();
        u.record("paper", "Methods/p1", vec!["P2".into()]);
        let p = build_prompt_seen(&pr, &r, &pts, &refs, "", &u.seen("paper", "Methods/p2"));
        assert!(p.user.contains("- P2 [evidence / opening] {board} approved the {sample}.\n"), "{}", p.user);
        // another section, or another paper, starts fresh
        let fresh = build_prompt(&pr, &r, &pts, &refs, "").user;
        assert_eq!(build_prompt_seen(&pr, &r, &pts, &refs, "", &u.seen("paper", "Results/p1")).user, fresh);
        // every wording said in the section: the least used one goes out, marked for rewording
        u.record("paper", "Methods/p2", vec!["P2#V1".into(), "P2#V1".into()]);
        let seen = u.seen("paper", "Methods/p3");
        let p = build_prompt_seen(&pr, &r, &pts, &refs, "", &seen);
        assert!(p.user.contains("- P2 [evidence / opening] The {sample} was approved by {board}. (reword)\n"), "{}", p.user);
        assert_eq!(offered(&pr, &r, &refs, &seen)[0].key, "P2");
    }

    #[test]
    fn a_sentence_said_in_every_wording_falls_behind_the_others() {
        let pr = profile();
        let r = req();
        let pts = parse_points(&r.points);
        let plain = reference_phrases(&pr, &r, &pts);
        assert!(plain.len() >= 2, "the test needs two patterns to order");
        let first = plain[0].phrase.id.clone();
        let mut u = crate::usage::Usage::default();
        u.record("paper", "Methods/p1", vec![first.clone(), first.clone(), first.clone()]);
        let after = reference_phrases_seen(&pr, &r, &pts, &u.seen("paper", "Methods/p2"));
        assert_ne!(after[0].phrase.id, first);
        assert!(after.iter().any(|h| h.phrase.id == first), "still offered, as a last choice");
        assert_eq!(reference_phrases_seen(&pr, &r, &pts, &u.seen("paper", "Results/p1"))[0].phrase.id, first, "another section is not affected");
    }

    #[test]
    fn the_sentences_of_a_draft_name_the_wordings_they_used() {
        let (pr, refs) = with_variants();
        let mut r = req();
        r.turn = 1;
        let off: Vec<String> = offered(&pr, &r, &refs, &Seen::default()).into_iter().map(|c| c.key).collect();
        let d = Draft { sentences: vec![Sentence { text: "a".into(), phrase_id: Some("P2".into()) }, Sentence { text: "b".into(), phrase_id: None }, Sentence { text: "c".into(), phrase_id: Some("P9".into()) }] };
        assert_eq!(used_keys(&refs, &off, &d), vec!["P2#V1".to_string()]);
    }

    #[test]
    fn swap_words_are_listed_with_their_notes() {
        let (pr, refs) = with_variants();
        let r = req();
        let pts = parse_points(&r.points);
        let u = build_prompt(&pr, &r, &pts, &refs, "").user;
        assert!(u.contains("    \"approved\" may also be: \"granted\" (more formal); \"cleared\"\n"), "{u}");
    }

    #[test]
    fn parses_points_and_emphasis() {
        let p = parse_points("1. first\n- ! second\n\n•  ！third ");
        assert_eq!(p.len(), 3);
        assert!(!p[0].emphasis && p[1].emphasis && p[2].emphasis);
        assert_eq!(p[2].text, "third");
    }

    #[test]
    fn prompt_lists_patterns_points_and_avoid_words() {
        let pr = profile();
        let r = req();
        let pts = parse_points(&r.points);
        let refs = reference_phrases(&pr, &r, &pts);
        assert!(refs.iter().any(|h| h.phrase.id == "T1"), "transitions are always offered");
        let prompt = build_prompt(&pr, &r, &pts, &refs, "");
        assert!(prompt.user.contains("P1") && prompt.user.contains("EMPHASIS: recall improves"));
        assert!(prompt.system.contains("\"utilize\""));
        assert!(!prompt.system.contains("style rules"), "no notes, nothing added");
        // the workspace's style notes reach the 寫作 prompt as rules
        let ws = std::env::temp_dir().join(format!("pc-compose-style-{}", std::process::id()));
        std::fs::create_dir_all(ws.join("style")).unwrap();
        std::fs::write(ws.join("style/10-writing.md"), "Never use contractions.").unwrap();
        let styled = build_prompt(&pr, &r, &pts, &refs, &crate::draft::style_text(&ws));
        assert!(styled.system.contains("style rules: follow them") && styled.system.contains("Never use contractions."));
        assert_eq!(styled.user, prompt.user);
        let _ = std::fs::remove_dir_all(&ws);
    }

    #[test]
    fn validates_a_draft() {
        let pr = profile();
        let r = req();
        let pts = parse_points(&r.points);
        let refs = reference_phrases(&pr, &r, &pts);
        let reply = "```json\n{\"sentences\":[{\"text\":\"Compared with BM25, our method improves recall by 12%.\",\"phrase_id\":\"P1\"},{\"text\":\"The gain is largest on long inputs, which we utilize.\",\"phrase_id\":\"P9\"}]}\n```";
        let mut d = parse_draft(reply).unwrap();
        let c = check_draft(&pr, &r, &pts, &refs, &mut d);
        assert_eq!((c.covered, c.total), (1, 2));
        assert_eq!(d.sentences[1].phrase_id, None, "unknown id cleared");
        assert!(c.problems.iter().any(|p| p.contains("P9")));
        assert!(c.problems.iter().any(|p| p.contains("utilize")));
        assert!(!c.problems.iter().any(|p| p.contains("emphasised")), "{:?}", c.problems);
    }

    #[test]
    fn guide_structures_fit_the_paragraph_and_stay_apart_from_the_voice() {
        let root = std::env::temp_dir().join(format!("pc-compose-guide-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let dir = &root;
        std::fs::create_dir_all(dir.join("style")).unwrap();
        std::fs::write(
            dir.join("style/patterns.toml"),
            "[[pattern]]\nid = \"t\"\nsituation = \"thesis_statement\"\nstructure = \"{topic} {claim} because {reason}.\"\nexample = \"Quiet rooms help people focus because they remove interruptions.\"\nsource = \"guide\"\n\n\
[[pattern]]\nid = \"s\"\nsituation = \"topic_sentence\"\nstructure = \"{topic} {key words}.\"\nexample = \"Cycling is a practical way to commute for several reasons.\"\nsource = \"guide\"\n",
        )
        .unwrap();
        let pr = profile();
        let mut r = req();
        let pts = parse_points(&r.points);
        // the Introduction's last paragraph: thesis and topic sentence
        r.section = "Introduction".into();
        (r.index, r.count) = (Some(2), Some(3));
        let p = with_patterns(build_prompt(&pr, &r, &pts, &[], ""), &crate::patterns::block_for(dir, &r.situation()));
        let (mine, guide) = p.user.split_once(crate::patterns::HEADING).expect("the guide block is there");
        assert!(guide.contains("Quiet rooms") && guide.contains("Cycling"));
        assert!(!mine.contains("Quiet rooms") && !mine.contains("Cycling"), "guide examples are never listed as the author's patterns");
        assert!(!p.system.contains("Quiet rooms"));
        // a Method paragraph: the topic sentence only
        r.section = "Method".into();
        (r.index, r.count) = (Some(0), Some(3));
        let p = with_patterns(build_prompt(&pr, &r, &pts, &[], ""), &crate::patterns::block_for(dir, &r.situation()));
        assert!(p.user.contains("Cycling") && !p.user.contains("Quiet rooms"));
        // no file: the prompt is unchanged
        let bare = build_prompt(&pr, &r, &pts, &[], "");
        assert_eq!(with_patterns(bare.clone(), &crate::patterns::block_for(&dir.join("none"), &r.situation())).user, bare.user);
        assert!(bare.system.contains("his motivation, the facts, his own view"));
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn reference_phrases_find_position_transitions_without_any_section() {
        let mut pr = profile();
        // Real data shape: transitions live in real sections with position == "transition",
        // NOT section == "Any" & function == "transition".
        pr.phrases = vec![
            Phrase { id: "P1".into(), section: "Method".into(), function: "overview".into(), position: "opening".into(), template: "Figure 1 shows {pipeline}.".into(), example: String::new(), tags: vec![], priority: 4 },
            Phrase { id: "P2".into(), section: "Method".into(), function: "contrast".into(), position: "transition".into(), template: "In contrast to {prev}, we employ {method}.".into(), example: String::new(), tags: vec!["tone:對比".into()], priority: 3 },
            Phrase { id: "P3".into(), section: "Result".into(), function: "elaboration".into(), position: "transition".into(), template: "Furthermore, {detail} confirms {finding}.".into(), example: String::new(), tags: vec![], priority: 4 },
            Phrase { id: "P4".into(), section: "Discussion".into(), function: "flow".into(), position: "transition".into(), template: "Building on this finding, {next}.".into(), example: String::new(), tags: vec![], priority: 5 },
        ];
        let mut r = req();
        r.section = "Method".into();
        r.points = "- 與先前方法對比，採用新的流程".into();
        let pts = parse_points(&r.points);
        let refs = reference_phrases(&pr, &r, &pts);
        let tr: Vec<&str> = refs.iter().filter(|h| h.phrase.position == "transition").map(|h| h.phrase.id.as_str()).collect();
        assert_eq!(tr.len(), 3, "should retrieve 3 transitions even with no section==Any rows: {refs:?}");
        assert_eq!(tr[0], "P2", "current section + relevant transition comes first");
    }

    #[test]
    fn reference_phrases_rank_chinese_points_by_tags_and_kind() {
        let mut pr = profile();
        pr.phrases = vec![
            Phrase { id: "P001".into(), section: "Introduction".into(), function: "background".into(), position: "opening".into(), template: "{Field} has attracted growing attention.".into(), example: String::new(), tags: vec!["place:前言/背景".into(), "tone:客觀陳述".into()], priority: 5 },
            Phrase { id: "P002".into(), section: "Introduction".into(), function: "contribution".into(), position: "opening".into(), template: "In this paper, we propose {method}.".into(), example: String::new(), tags: vec!["place:前言/動機".into(), "tone:提出主張".into()], priority: 5 },
            Phrase { id: "P009".into(), section: "Introduction".into(), function: "research_gap".into(), position: "body".into(), template: "However, existing approaches fail when {condition}.".into(), example: String::new(), tags: vec!["place:前言/轉折".into(), "tone:對比".into(), "trigger:限制".into()], priority: 2 },
        ];
        let (mapped_fn, hints) = crate::retrieve::map_kind("Intro turn");
        let mut r = req();
        r.section = "Introduction".into();
        r.function = mapped_fn.map(str::to_string);
        r.tag_hints = hints.iter().map(|s| s.to_string()).collect();
        r.points = "- 現有方法在小樣本情境下有明顯限制，形成研究缺口".into();
        let pts = parse_points(&r.points);
        let refs = reference_phrases(&pr, &r, &pts);
        assert_eq!(refs[0].phrase.id, "P009", "lowest-priority P009 must rank #1 via Chinese points + place/tone tags + kind");
        assert!(refs[0].score > refs[1].score + 1.0, "relevance score must clearly beat ID/priority order: {refs:?}");
    }

    #[test]
    fn with_author_patterns_attaches_phrase_bank_to_rules_prompt() {
        let mut pr = profile();
        pr.phrases = vec![Phrase {
            id: "P010".into(),
            section: "Method".into(),
            function: "procedure".into(),
            position: "body".into(),
            template: "We trained {model} using {loss}.".into(),
            example: String::new(),
            tags: vec![],
            priority: 5,
        }];
        let mut r = req();
        r.section = "Method".into();
        let pts = parse_points("- train model");
        let refs = reference_phrases(&pr, &r, &pts);
        let base = Prompt { system: "Rule sys.".into(), user: "Rule user.".into() };
        let got = with_author_patterns(base.clone(), &pr, &r, &refs, &Seen::default());
        assert!(got.system.contains("Author's patterns:"), "{}", got.system);
        assert!(got.user.contains("P010") && got.user.contains("We trained {model}"), "{}", got.user);
        let empty = with_author_patterns(base, &pr, &r, &[], &Seen::default());
        assert_eq!(empty.user, "Rule user.");
    }
}
