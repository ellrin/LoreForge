//! The author's voice (語氣) for 論文報告: example lines from the author's own earlier decks —
//! titles, bullets, take-home lines and captions per page role — that the outline prompt (and
//! the 建議 prompt) shows as "write like these", next to [`crate::deckstyle`]'s statistics.
//! Sending the author's own sentences to the model was approved by the author on 2026-11-13
//! (docs/paper-deck.md 「內容順序與風格」).
//!
//! - Source: exactly the decks `deckstyle` reads (lore-home's `private/SlideComposer/decks`,
//!   read-only), only decks imported from the author's own files ([`deckstyle::qualifies`]):
//!   decks L-Slide generated never feed back.
//! - Left out: cover and thanks slides, footers and other chrome placeholders, text and
//!   pictures repeated across a deck (footers, confidential marks, presenter lines, logos),
//!   `Ref:` lines and citations (`et al.`), lines with e-mail addresses or links, confidential
//!   / copyright marks, presenter lines, the author's name and id (`shared/profile.toml`) and
//!   every word of `shared/deny-words.txt` (employer, course…), numbers-only lines.
//! - Stored in the author's private workspace, the tool-data tier (git-backed):
//!   `private/SlideComposer/voice/examples.json` (through lore-home, never the public repo, a
//!   cache or a code constant). Rebuilt when the decks change (same key as `deckstyle`'s
//!   cache, plus [`VERSION`]); the key lives in the cache tier (`cache/deck-style/voice-key.json`)
//!   and the examples file is rewritten only when its content changes, so the private repo
//!   sees a change only when the examples do.
//! - Use: [`Voice::block`] picks a few lines per role, most similar to the current paper first,
//!   bounded in characters.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use lore_canvas::{Deck, Object};
use serde::{Deserialize, Serialize};

use crate::deckstyle::{self, ROLES, body_of, chrome_ph, norm_text, ref_prefix, title_object};

/// Bump when what is extracted changes (rebuilds the file).
pub const VERSION: u32 = 2;
const APP: &str = "SlideComposer";
const MAX_TITLES: usize = 12;
const MAX_BULLETS: usize = 30;
const MAX_CAPTIONS: usize = 10;
const MAX_CHARS: usize = 200;

/// Example lines of one page role.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RoleVoice {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub titles: Vec<String>,
    /// Body lines (on the take-home role: the take-home messages).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub bullets: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub captions: Vec<String>,
}

/// `voice/examples.json`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Voice {
    pub version: u32,
    /// Decks the lines come from.
    pub decks: usize,
    pub roles: BTreeMap<String, RoleVoice>,
}

impl Voice {
    pub fn count(&self) -> usize {
        self.roles.values().map(|r| r.titles.len() + r.bullets.len() + r.captions.len()).sum()
    }
}

// ── What is never an example ─────────────────────────────────────────────────

/// Words and names that never leave in an example line.
pub struct Exclude {
    words: Vec<regex::Regex>,
}

static MARKS: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    regex::Regex::new(r"(?i)confidential|機密|internal use|proprietary|all rights reserved|©|\(c\)\s*\d{4}|copyright|do not distribute|請勿外流|presented by|presenter|speaker:|報告人|講者|\bet al\.?|https?://|www\.|@").unwrap()
});

impl Exclude {
    /// The author's name and id (`profile.toml`) and the deny words (`deny-words.txt`, one
    /// regular expression per line, case-insensitive, whole word).
    pub fn for_home(home: &lore_home::Home) -> Exclude {
        let mut pats: Vec<String> = vec![];
        let p = home.prefs().profile;
        for n in [p.name, p.id].into_iter().flatten() {
            for part in std::iter::once(n.clone()).chain(n.split_whitespace().map(String::from)) {
                if part.chars().count() >= 2 {
                    pats.push(regex::escape(&part));
                }
            }
        }
        if let Some(f) = home.shared_file("deny-words.txt")
            && let Ok(t) = std::fs::read_to_string(f)
        {
            pats.extend(t.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')).map(String::from));
        }
        Exclude::new(&pats)
    }

    pub fn new(pats: &[String]) -> Exclude {
        let words = pats
            .iter()
            .filter_map(|p| regex::Regex::new(&format!(r"(?i)(?:^|\b|\W)(?:{p})(?:\b|\W|$)")).or_else(|_| regex::Regex::new(&format!("(?i){}", regex::escape(p)))).ok())
            .collect();
        Exclude { words }
    }

    /// The line may be an example.
    pub fn allows(&self, line: &str) -> bool {
        let t = line.trim();
        let letters = t.chars().filter(|c| c.is_alphabetic()).count();
        letters >= 2 && t.chars().count() <= MAX_CHARS && ref_prefix(t).is_none() && !MARKS.is_match(t) && !self.words.iter().any(|w| w.is_match(t))
    }
}

// ── Extraction ───────────────────────────────────────────────────────────────

static CITATION: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| regex::Regex::new(r",\s*(19|20)\d\d\.?\s*$|\((19|20)\d\d\)").unwrap());

/// A body line worth imitating: a phrase (three words, or four CJK characters), not an
/// equation (math letters, `=`, `∈`) nor a citation.
pub fn sentence_like(line: &str) -> bool {
    let mathy = line.chars().any(|c| matches!(c as u32, 0x1D400..=0x1D7FF) || matches!(c, '=' | '∈' | 'ℝ' | '∑' | '∆'));
    let cjk = line.chars().filter(|c| deckstyle::mostly_cjk(&c.to_string())).count();
    let words = line.split_whitespace().filter(|w| w.chars().any(char::is_alphabetic)).count();
    !mathy && !CITATION.is_match(line) && (words >= 3 || cjk >= 4)
}

/// Private-use bullet glyphs (Wingdings arrows…) and spaces off the line.
fn clean_line(s: &str) -> String {
    let s: String = s.chars().filter(|c| !matches!(*c as u32, 0xE000..=0xF8FF)).collect();
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn is_caption(o: &Object, text: &str) -> bool {
    let tagged = body_of(o).is_some_and(|b| b.paras.iter().any(|p| p.runs.iter().any(|r| r.tag.as_deref() == Some("caption"))));
    let t = text.trim_start();
    o.name == "圖說" || o.slot.as_deref().is_some_and(|s| s.starts_with("caption")) || tagged || ((t.starts_with("Fig") || t.starts_with('圖')) && t.chars().count() <= 220)
}

#[derive(Default)]
struct Acc {
    titles: BTreeMap<String, Vec<(usize, String)>>,
    bullets: BTreeMap<String, Vec<(usize, String)>>,
    captions: BTreeMap<String, Vec<(usize, String)>>,
}

fn add_deck(acc: &mut Acc, ix: usize, deck: &Deck, ex: &Exclude) {
    let h = deck.size.h.max(1);
    let (bp_text, _) = deckstyle::boilerplate(deck);
    let titles: Vec<String> = deck.slides.iter().map(|s| deckstyle::title_text(s, h)).collect();
    let roles = deckstyle::classify(&titles);
    let ok = |t: &str| !t.trim().is_empty() && !bp_text.contains(&norm_text(t)) && ex.allows(t);
    for ((s, title), role) in deck.slides.iter().zip(&titles).zip(&roles) {
        if s.hidden || matches!(role.as_str(), "cover" | "thanks") {
            continue;
        }
        if ok(title) {
            acc.titles.entry(role.clone()).or_default().push((ix, title.trim().to_string()));
        }
        let title_id = title_object(s, h).map(|o| o.id);
        for o in s.objects.iter().filter(|o| !o.hidden && !chrome_ph(o) && Some(o.id) != title_id) {
            let Some(b) = body_of(o) else { continue };
            let whole = b.plain_text();
            if bp_text.contains(&norm_text(&whole)) {
                continue;
            }
            let caption = is_caption(o, &whole);
            for p in &b.paras {
                let line: String = p.runs.iter().filter(|r| r.em.as_deref() != Some(lore_canvas::style::GHOST_EM)).map(|r| r.text.as_str()).collect();
                let line = clean_line(&line);
                if !ok(&line) || !sentence_like(&line) {
                    continue;
                }
                let into = if caption { &mut acc.captions } else { &mut acc.bullets };
                into.entry(role.clone()).or_default().push((ix, line));
            }
        }
    }
}

/// Up to `cap` distinct lines, taking the decks in turn (one deck never fills a role alone).
fn spread(v: &[(usize, String)], cap: usize) -> Vec<String> {
    let mut by: BTreeMap<usize, Vec<&String>> = BTreeMap::new();
    for (d, t) in v {
        by.entry(*d).or_default().push(t);
    }
    let (mut out, mut seen) = (vec![], BTreeSet::new());
    let longest = by.values().map(Vec::len).max().unwrap_or(0);
    for i in 0..longest {
        for list in by.values() {
            if let Some(t) = list.get(i)
                && out.len() < cap
                && seen.insert(norm_text(t))
            {
                out.push((*t).clone());
            }
        }
    }
    out
}

/// The examples of these decks (None when none qualifies). Identical decks count once.
pub fn voice_of(decks: &[Deck], ex: &Exclude) -> Option<Voice> {
    let mut acc = Acc::default();
    let mut seen = BTreeSet::new();
    for d in decks.iter().filter(|d| deckstyle::qualifies(d)) {
        if !seen.insert(lore_canvas::fp(&d.slides)) {
            continue;
        }
        add_deck(&mut acc, seen.len() - 1, d, ex);
    }
    if seen.is_empty() {
        return None;
    }
    let mut roles = BTreeMap::new();
    for r in ROLES {
        let get = |m: &BTreeMap<String, Vec<(usize, String)>>, cap| m.get(r).map(|v| spread(v, cap)).unwrap_or_default();
        let rv = RoleVoice { titles: get(&acc.titles, MAX_TITLES), bullets: get(&acc.bullets, MAX_BULLETS), captions: get(&acc.captions, MAX_CAPTIONS) };
        if rv != RoleVoice::default() {
            roles.insert(r.to_string(), rv);
        }
    }
    Some(Voice { version: VERSION, decks: seen.len(), roles })
}

// ── Storage ──────────────────────────────────────────────────────────────────

/// `private/SlideComposer/voice/examples.json` (through lore-home).
pub fn examples_file(home: &lore_home::Home) -> Option<PathBuf> {
    home.app_dir(APP).map(|d| d.join("voice").join("examples.json"))
}

/// The most of the notes guide that reaches the prompt, in characters.
pub const NOTES_GUIDE_MAX: usize = 1500;

/// `private/SlideComposer/voice/notes.md` (through lore-home): how the presenter writes speaker
/// notes — sentence patterns and an approved example, written by hand, never by this program
/// (unlike `examples.json`, which [`refresh`] rewrites).
pub fn notes_guide_file(home: &lore_home::Home) -> Option<PathBuf> {
    home.app_dir(APP).map(|d| d.join("voice").join("notes.md"))
}

/// The notes guide as a block for the outline prompt, at most [`NOTES_GUIDE_MAX`] characters of
/// the file. Optional: no file or an empty one = "" (nothing added).
pub fn notes_guide(home: &lore_home::Home) -> String {
    let Some(text) = notes_guide_file(home).and_then(|f| std::fs::read_to_string(f).ok()) else {
        return String::new();
    };
    let text = text.trim();
    if text.is_empty() {
        return String::new();
    }
    format!(
        "\n\nHow the presenter writes speaker notes: follow these sentence patterns in every `notes`. Any example is about ANOTHER paper: copy its shape, never its content.\n{}",
        crate::todeck::plan::clip(text, NOTES_GUIDE_MAX)
    )
}

fn key_file(cache_root: &Path) -> PathBuf {
    cache_root.join("deck-style").join("voice-key.json")
}

#[derive(Serialize, Deserialize)]
struct Key {
    key: String,
}

/// The examples in the private workspace (no rebuild).
pub fn load(home: &lore_home::Home) -> Option<Voice> {
    let v: Voice = serde_json::from_slice(&std::fs::read(examples_file(home)?).ok()?).ok()?;
    (v.version == VERSION && v.count() > 0).then_some(v)
}

/// The examples, rebuilt first when the author's decks (or the exclusions) changed. Read-only on
/// the decks; writes only `voice/examples.json` in the private workspace (when its content
/// changes) and the key in `cache_root`.
pub fn refresh(home: &lore_home::Home, cache_root: &Path) -> Option<Voice> {
    let decks_dir = deckstyle::author_decks(home)?;
    let file = examples_file(home)?;
    let deny = home.shared_file("deny-words.txt").and_then(|p| std::fs::read(p).ok()).unwrap_or_default();
    let who = format!("{:?}", home.prefs().profile);
    let key = format!("voice{VERSION}-{}-{:016x}", deckstyle::cache_key(&decks_dir), lore_canvas::fp(&(deny, who)));
    let kf = key_file(cache_root);
    let stored = std::fs::read(&kf).ok().and_then(|b| serde_json::from_slice::<Key>(&b).ok()).map(|k| k.key);
    if stored.as_deref() == Some(key.as_str())
        && let Some(v) = load(home)
    {
        return Some(v);
    }
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(&decks_dir).into_iter().flatten().flatten().map(|e| e.path()).collect();
    dirs.sort();
    let decks: Vec<Deck> = dirs
        .iter()
        .filter_map(|d| std::fs::read(d.join("deck.json")).ok())
        .filter_map(|b| serde_json::from_slice::<Deck>(&b).ok())
        .collect();
    let voice = voice_of(&decks, &Exclude::for_home(home))?;
    let bytes = serde_json::to_vec_pretty(&voice).unwrap_or_default();
    if std::fs::read(&file).ok().as_deref() != Some(bytes.as_slice()) {
        if let Some(dir) = file.parent()
            && std::fs::create_dir_all(dir).is_err()
        {
            return Some(voice);
        }
        if let Err(e) = sc_core::write_atomic(&file, &bytes) {
            eprintln!("deckvoice: {}: {e}", file.display());
        }
    }
    if let Some(dir) = kf.parent()
        && std::fs::create_dir_all(dir).is_ok()
    {
        let _ = sc_core::write_atomic(&kf, &serde_json::to_vec(&Key { key }).unwrap_or_default());
    }
    Some(voice)
}

// ── For the prompts ──────────────────────────────────────────────────────────

/// Latin words (3+ letters) and CJK character pairs, lower-cased.
pub fn tokens(s: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let low = s.to_lowercase();
    for w in low.split(|c: char| !c.is_ascii_alphanumeric()) {
        if w.len() >= 3 && !matches!(w, "the" | "and" | "for" | "with" | "from" | "this" | "that" | "are" | "was" | "our") {
            out.insert(w.to_string());
        }
    }
    let cjk: Vec<char> = low.chars().collect();
    for w in cjk.windows(2) {
        if w.iter().all(|c| deckstyle::mostly_cjk(&c.to_string())) {
            out.insert(w.iter().collect());
        }
    }
    out
}

/// The `n` lines most similar to `query` (shared EN words + CJK bigrams; ties keep stored
/// order), with their overlap score, never two near-copies of one line (the same bullet
/// reused in several talks).
fn best_scored<'a>(lines: &'a [String], query: &BTreeSet<String>, n: usize) -> Vec<(usize, &'a String)> {
    let mut v: Vec<(usize, usize, &String, BTreeSet<String>)> = lines.iter().enumerate().map(|(i, l)| { let t = tokens(l); (t.intersection(query).count(), i, l, t) }).collect();
    v.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    let mut out: Vec<(usize, &String, BTreeSet<String>)> = vec![];
    for (score, _, l, t) in v {
        let near = out.iter().any(|(_, _, u)| {
            let union = t.union(u).count();
            union > 0 && t.intersection(u).count() * 10 >= union * 6
        });
        if !near {
            out.push((score, l, t));
        }
        if out.len() == n {
            break;
        }
    }
    out.into_iter().map(|(s, l, _)| (s, l)).collect()
}

/// Safe truncation to at most `max_chars` characters (including the ellipsis when clipped).
fn fit_clip(s: &str, max_chars: usize) -> String {
    if max_chars == 0 {
        return String::new();
    }
    if s.chars().count() <= max_chars {
        s.to_string()
    } else if max_chars == 1 {
        "…".to_string()
    } else {
        s.chars().take(max_chars - 1).collect::<String>() + "…"
    }
}

fn quoted_strings(lines: &[String]) -> String {
    lines.iter().map(|l| format!("\"{l}\"")).collect::<Vec<_>>().join(" · ")
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ItemKind {
    Title,
    Bullet,
    Caption,
}

struct RoleSlot<'a> {
    role: &'a str,
    ranked_titles: Vec<(usize, &'a String)>,
    ranked_bullets: Vec<(usize, &'a String)>,
    ranked_captions: Vec<(usize, &'a String)>,
    titles: Vec<String>,
    bullets: Vec<String>,
    captions: Vec<String>,
    extras: Vec<(ItemKind, usize, &'a String)>,
    cursor: usize,
}

impl<'a> RoleSlot<'a> {
    fn bullet_label(&self) -> &'static str {
        if self.role == "takeaway" { "take-home lines" } else { "lines" }
    }

    fn top_score(&self) -> usize {
        self.ranked_titles
            .first()
            .map(|x| x.0)
            .into_iter()
            .chain(self.ranked_bullets.first().map(|x| x.0))
            .chain(self.ranked_captions.first().map(|x| x.0))
            .max()
            .unwrap_or(0)
    }

    fn render(&self) -> String {
        let mut parts = vec![];
        if !self.titles.is_empty() {
            parts.push(format!("titles {}", quoted_strings(&self.titles)));
        }
        if !self.bullets.is_empty() {
            parts.push(format!("{} {}", self.bullet_label(), quoted_strings(&self.bullets)));
        }
        if !self.captions.is_empty() {
            parts.push(format!("caption {}", quoted_strings(&self.captions)));
        }
        if parts.is_empty() {
            String::new()
        } else {
            format!("- {}: {}\n", self.role, parts.join("; "))
        }
    }

    fn clear_used(&mut self) {
        self.titles.clear();
        self.bullets.clear();
        self.captions.clear();
        self.extras.clear();
        self.cursor = 0;
    }

    fn build_extras(&mut self) {
        self.extras.clear();
        self.cursor = 0;
        for &(sc, t) in self.ranked_titles.iter().skip(self.titles.len()) {
            self.extras.push((ItemKind::Title, sc, t));
        }
        for &(sc, b) in self.ranked_bullets.iter().skip(self.bullets.len()) {
            self.extras.push((ItemKind::Bullet, sc, b));
        }
        for &(sc, c) in self.ranked_captions.iter().skip(self.captions.len()) {
            self.extras.push((ItemKind::Caption, sc, c));
        }
        // Keep highest-relevance extras first within this role.
        self.extras.sort_by(|a, b| b.1.cmp(&a.1));
    }

    /// Seed Pass 1 with top-1 title + top-1 bullet (or top-1 caption if neither exists),
    /// clipped to at most `cap` characters per item.
    fn seed_full(&mut self, cap: usize, captions_used: &mut usize) {
        self.clear_used();
        if let Some((_, t)) = self.ranked_titles.first() {
            self.titles.push(fit_clip(t, cap));
        }
        if let Some((_, b)) = self.ranked_bullets.first() {
            self.bullets.push(fit_clip(b, cap));
        }
        if self.titles.is_empty() && self.bullets.is_empty() && *captions_used < 2
            && let Some((_, c)) = self.ranked_captions.first()
        {
            self.captions.push(fit_clip(c, cap));
            *captions_used += 1;
        }
    }

    /// Seed Pass 1 within a per-role character allowance so every active role is represented.
    fn seed_bounded(&mut self, per_role: usize, captions_used: &mut usize) {
        self.clear_used();
        let prefix = self.role.chars().count() + 5; // "- {role}: \n"
        let blabel = self.bullet_label().chars().count();
        match (self.ranked_titles.first(), self.ranked_bullets.first()) {
            (Some((_, t)), Some((_, b))) => {
                // "- {role}: titles \"...\"; {label} \"...\"\n"
                let both_overhead = prefix + 9 + 2 + blabel + 3; // "titles \"\"" (9) + "; " (2) + "{label} \"\"" (blabel+3)
                if per_role >= both_overhead + 16 {
                    let room = per_role - both_overhead;
                    let t_cap = ((room * 2) / 5).max(8);
                    let b_cap = room.saturating_sub(t_cap).max(8);
                    self.titles.push(fit_clip(t, t_cap));
                    self.bullets.push(fit_clip(b, b_cap));
                    return;
                }
                let b_overhead = prefix + blabel + 3;
                if per_role >= b_overhead + 6 {
                    self.bullets.push(fit_clip(b, per_role - b_overhead));
                }
            }
            (None, Some((_, b))) => {
                let b_overhead = prefix + blabel + 3;
                if per_role >= b_overhead + 6 {
                    self.bullets.push(fit_clip(b, per_role - b_overhead));
                }
            }
            (Some((_, t)), None) => {
                let t_overhead = prefix + 9;
                if per_role >= t_overhead + 6 {
                    self.titles.push(fit_clip(t, per_role - t_overhead));
                }
            }
            (None, None) => {
                if *captions_used < 2
                    && let Some((_, c)) = self.ranked_captions.first()
                {
                    let c_overhead = prefix + 10; // "caption \"\""
                    if per_role >= c_overhead + 6 {
                        self.captions.push(fit_clip(c, per_role - c_overhead));
                        *captions_used += 1;
                    }
                }
            }
        }
    }
}

fn mostly_latin_query(s: &str) -> bool {
    let han = s.chars().filter(|c| ('\u{3400}'..='\u{9fff}').contains(c)).count();
    han * 3 <= s.chars().filter(|c| !c.is_whitespace()).count()
}

impl Voice {
    /// The "write like these" block: per role a few titles, lines and captions, most similar to
    /// `query` (the paper) first, at most `budget` characters. `lang`: the deck's language.
    /// Uses two-pass fair allocation so late roles (`results`, `ablation`, `visual`, `opinion`,
    /// `takeaway`) are never starved by earlier roles.
    pub fn block(&self, query: &str, lang: &str, budget: usize) -> String {
        self.block_roles(&ROLES, query, lang, budget)
    }

    /// Role-targeted voice block: retrieves ONLY the requested `roles` (e.g., for single-slide
    /// polish), inferring language from `query`, bounded to `budget` characters.
    pub fn block_for_roles(&self, roles: &[&str], query: &str, budget: usize) -> String {
        let lang = if mostly_latin_query(query) { "en" } else { "zh" };
        self.block_roles(roles, query, lang, budget)
    }

    fn block_roles(&self, roles: &[&str], query: &str, lang: &str, budget: usize) -> String {
        if self.count() == 0 {
            return String::new();
        }
        let q = tokens(query);
        let language = if lang == "en" { "English" } else { "Traditional Chinese (technical terms in English)" };
        let header = format!(
            "Write like the presenter. The lines below come from the presenter's own earlier decks about OTHER papers: imitate their tone — wording, length, how Chinese and English are mixed, verb-first bullets, punctuation, how take-home lines are phrased — never their content, and never copy them. \
Some are in another language than this deck; they still show the tone, but write this deck in {language}.\n"
        );
        let head = header.chars().count();
        if head >= budget {
            return String::new();
        }
        let mut seen = BTreeSet::new();
        let mut slots: Vec<RoleSlot<'_>> = roles
            .iter()
            .copied()
            .filter(|r| seen.insert(*r))
            .filter_map(|r| {
                let rv = self.roles.get(r)?;
                if rv.titles.is_empty() && rv.bullets.is_empty() && rv.captions.is_empty() {
                    return None;
                }
                Some(RoleSlot {
                    role: r,
                    ranked_titles: best_scored(&rv.titles, &q, 2),
                    ranked_bullets: best_scored(&rv.bullets, &q, 3),
                    ranked_captions: best_scored(&rv.captions, &q, 1),
                    titles: vec![],
                    bullets: vec![],
                    captions: vec![],
                    extras: vec![],
                    cursor: 0,
                })
            })
            .collect();
        if slots.is_empty() {
            return String::new();
        }

        // Pass 1: fair per-role seed (top-1 title + top-1 bullet per active role).
        let mut captions_used = 0usize;
        for slot in &mut slots {
            slot.seed_full(120, &mut captions_used);
        }
        let mut total: usize = head + slots.iter().map(|s| s.render().chars().count()).sum::<usize>();
        if total > budget {
            let avail = budget - head;
            let per_role = avail / slots.len();
            captions_used = 0;
            for slot in &mut slots {
                slot.seed_bounded(per_role, &mut captions_used);
            }
            total = head + slots.iter().map(|s| s.render().chars().count()).sum::<usize>();
            // If even bounded seeding couldn't fit all roles (extremely tight budget),
            // pack highest-relevance roles one by one while they fit.
            let any_populated = slots.iter().any(|s| !s.render().is_empty());
            if total > budget || !any_populated {
                captions_used = 0;
                for slot in &mut slots {
                    slot.clear_used();
                }
                let mut order: Vec<usize> = (0..slots.len()).collect();
                order.sort_by(|&a, &b| slots[b].top_score().cmp(&slots[a].top_score()).then(a.cmp(&b)));
                total = head;
                for idx in order {
                    let rem = budget.saturating_sub(total);
                    let before_cap = captions_used;
                    slots[idx].seed_bounded(rem.min(120), &mut captions_used);
                    let len = slots[idx].render().chars().count();
                    if len > 0 && total + len <= budget {
                        total += len;
                    } else {
                        slots[idx].clear_used();
                        captions_used = before_cap;
                    }
                }
            }
        }

        // Pass 2: distribute remaining budget round-robin across roles by relevance score.
        for slot in &mut slots {
            slot.build_extras();
        }
        loop {
            let mut candidates: Vec<(usize, usize)> = vec![];
            for (idx, slot) in slots.iter_mut().enumerate() {
                while slot.cursor < slot.extras.len() {
                    let (kind, sc, _) = slot.extras[slot.cursor];
                    if kind == ItemKind::Caption && captions_used >= 2 {
                        slot.cursor += 1;
                        continue;
                    }
                    candidates.push((sc, idx));
                    break;
                }
            }
            if candidates.is_empty() {
                break;
            }
            // Highest relevance score first, breaking ties by canonical role order.
            candidates.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
            let mut progressed = false;
            for (_, idx) in candidates {
                let slot = &mut slots[idx];
                if slot.cursor >= slot.extras.len() {
                    continue;
                }
                let (kind, _, raw) = slot.extras[slot.cursor];
                slot.cursor += 1;
                if kind == ItemKind::Caption && captions_used >= 2 {
                    continue;
                }
                let old_len = slot.render().chars().count();
                let clipped = fit_clip(raw, 120);
                match kind {
                    ItemKind::Title => slot.titles.push(clipped),
                    ItemKind::Bullet => slot.bullets.push(clipped),
                    ItemKind::Caption => slot.captions.push(clipped),
                }
                let new_len = slot.render().chars().count();
                let delta = new_len.saturating_sub(old_len);
                if total + delta <= budget {
                    total += delta;
                    if kind == ItemKind::Caption {
                        captions_used += 1;
                    }
                    progressed = true;
                } else {
                    match kind {
                        ItemKind::Title => { slot.titles.pop(); }
                        ItemKind::Bullet => { slot.bullets.pop(); }
                        ItemKind::Caption => { slot.captions.pop(); }
                    }
                }
            }
            if !progressed {
                break;
            }
        }

        let mut o = header;
        for slot in &slots {
            let line = slot.render();
            if !line.is_empty() {
                o += &line;
            }
        }
        if o.chars().count() == head { String::new() } else { o }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lore_canvas::{Bullet, Frame, Geom, Kind, Look, Para, Run, Slide, SlideSrc, SpObj, TextBody};

    const W: i64 = 12_192_000;
    const H: i64 = 6_858_000;

    fn text(id: u32, f: Frame, lines: &[&str], ph: Option<&str>, name: &str) -> Object {
        let paras = lines
            .iter()
            .map(|t| {
                let mut r = Run::text(t, "body", Look { size: 18.0, ..Look::default() });
                r.tag = None;
                let mut p = Para::new(vec![r]);
                p.bullet = Bullet::Char { ch: "•".into() };
                p
            })
            .collect();
        Object { id, name: name.into(), frame: f, hidden: false, ph: ph.map(String::from), slot: None, kind: Kind::Text(SpObj { geom: Geom::preset("rect"), fill: Paint::None, line: None, text: Some(TextBody { paras, ..Default::default() }), equation: false }), src: None }
    }
    use lore_canvas::Paint;

    /// A synthetic talk of the author's: footer, confidential mark and presenter line on every
    /// slide, a `Ref:` line, an e-mail, the author's name, a deny word, a caption.
    fn talk(tag: &str, imported: bool) -> Deck {
        let pages: [(&str, &[&str]); 8] = [
            ("Cover talk by Ellrin Example", &["Ellrin Example · lab meeting"]),
            ("Background", &["臨床上 grading 很花時間", "Experts disagree on borderline cases", "Contact: ellrin@example.org"]),
            ("Overview", &["Split the task into detect and grade"]),
            ("Encoder", &["Use a small CNN to find lesion candidates", "Built at Example-Company labs"]),
            ("Results", &["Beats the baseline on every metric", "Ref: Daidai et al., Synthetic Lesions, 2025"]),
            ("Ablation study", &["Removing fusion costs the most"]),
            ("Take home messages", &["1. Split hard tasks into small steps", "2. Check every stage by hand"]),
            ("Thanks", &["Questions?"]),
        ];
        let mut d = Deck::new(W, H, Some("blank".into()));
        for (i, (title, body)) in pages.iter().enumerate() {
            let mut s = Slide::new(d.new_uid(), None);
            if imported {
                s.src = Some(SlideSrc { part: format!("ppt/slides/slide{i}.xml"), k: i as u64, notes_k: 0, anims_k: 0 });
            }
            s.objects.push(text(2, Frame::new(W / 25, H / 20, W * 9 / 10, H / 8), &[title], Some("title"), "Title"));
            let mine: Vec<String> = body.iter().map(|b| format!("{b}{tag}")).collect();
            let mine: Vec<&str> = mine.iter().map(String::as_str).collect();
            s.objects.push(text(3, Frame::new(W / 25, H / 4, W * 9 / 10, H / 2), &mine, None, "Body"));
            s.objects.push(text(4, Frame::new(0, H * 9 / 10, W / 2, H / 20), &["Footer of the series"], Some("ftr"), "Footer"));
            s.objects.push(text(5, Frame::new(W / 2, H * 9 / 10, W / 2, H / 20), &["Strictly Confidential"], None, "mark"));
            s.objects.push(text(6, Frame::new(W / 2, H * 8 / 10, W / 2, H / 20), &["Lab logo text"], None, "logo"));
            if i == 2 {
                s.objects.push(text(7, Frame::new(W / 25, H * 3 / 4, W / 2, H / 20), &[&format!("Fig. 1 The two stages{tag}")], None, "圖說"));
            }
            d.slides.push(s);
        }
        d
    }

    fn home_with_decks(root: &Path) -> lore_home::Home {
        let home = lore_home::Home::at(root);
        let shared = home.shared_dir().unwrap();
        std::fs::create_dir_all(&shared).unwrap();
        std::fs::write(shared.join("profile.toml"), "id = \"ellrin\"\nname = \"Ellrin Example\"\n").unwrap();
        std::fs::write(shared.join("deny-words.txt"), "# synthetic\nexample-company\n").unwrap();
        let decks = home.app_dir(APP).unwrap().join("decks");
        for (n, tag, imported) in [("a", "", true), ("b", " again", true), ("made", " generated", false)] {
            std::fs::create_dir_all(decks.join(n)).unwrap();
            std::fs::write(decks.join(n).join("deck.json"), serde_json::to_vec(&talk(tag, imported)).unwrap()).unwrap();
        }
        home
    }

    fn files(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
        fn walk(p: &Path, m: &mut BTreeMap<PathBuf, Vec<u8>>) {
            for e in std::fs::read_dir(p).into_iter().flatten().flatten() {
                let q = e.path();
                if q.is_dir() { walk(&q, m) } else { m.insert(q.clone(), std::fs::read(&q).unwrap()); }
            }
        }
        let mut m = BTreeMap::new();
        walk(root, &mut m);
        m
    }

    #[test]
    fn examples_leave_out_boilerplate_names_and_marks() {
        let tmp = tempfile::tempdir().unwrap();
        let home = home_with_decks(tmp.path());
        let cache = tmp.path().join("ws/cache");
        let before = files(tmp.path());
        let v = refresh(&home, &cache).expect("examples");
        assert_eq!(v.decks, 2, "the generated deck (no src) never counts");
        let all = serde_json::to_string(&v).unwrap();
        for never in ["Footer", "Confidential", "logo", "Ref:", "et al", "@", "Ellrin", "Example-Company", "Questions", "Cover talk", "generated"] {
            assert!(!all.contains(never), "{never} in {all}");
        }
        let bg = &v.roles["background"];
        assert_eq!(bg.titles, ["Background"]);
        assert!(bg.bullets.contains(&"臨床上 grading 很花時間".to_string()) && bg.bullets.contains(&"Experts disagree on borderline cases again".to_string()));
        assert_eq!(v.roles["takeaway"].bullets[0], "1. Split hard tasks into small steps");
        assert_eq!(v.roles["overview"].captions, ["Fig. 1 The two stages", "Fig. 1 The two stages again"]);
        assert!(!v.roles.contains_key("cover") && !v.roles.contains_key("thanks"));

        // stored in the private workspace; nothing else written but the key in the cache
        let file = home.app_dir(APP).unwrap().join("voice/examples.json");
        assert_eq!(file, examples_file(&home).unwrap());
        assert_eq!(load(&home).as_ref(), Some(&v));
        let after = files(tmp.path());
        let new: Vec<&PathBuf> = after.keys().filter(|k| !before.contains_key(*k)).collect();
        assert_eq!(new, [&file, &cache.join("deck-style/voice-key.json")]);
        assert!(before.iter().all(|(k, b)| after.get(k) == Some(b)), "the decks are read-only");

        // unchanged decks: the file is not rewritten; a changed deck rebuilds it
        let t0 = std::fs::metadata(&file).unwrap().modified().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        refresh(&home, &cache).unwrap();
        std::fs::remove_file(cache.join("deck-style/voice-key.json")).unwrap();
        refresh(&home, &cache).unwrap();
        assert_eq!(std::fs::metadata(&file).unwrap().modified().unwrap(), t0, "same content, same file");
        let decks = home.app_dir(APP).unwrap().join("decks");
        std::fs::create_dir_all(decks.join("c")).unwrap();
        std::fs::write(decks.join("c/deck.json"), serde_json::to_vec(&talk(" third", true)).unwrap()).unwrap();
        assert_eq!(refresh(&home, &cache).unwrap().decks, 3);
        assert!(std::fs::read_to_string(&file).unwrap().contains("third"));
    }

    #[test]
    fn equations_citations_and_labels_are_no_examples() {
        assert!(sentence_like("Use a small CNN to find lesions") && sentence_like("臨床上分級很花時間"));
        for no in ["Goal", "Node:", "T=BERT(W), T∈ℝ", "( 𝐸𝑠𝐼𝑥, 𝐸𝑠𝐼𝑑 )", "A survey of synthetic tests, Journal of Tests, 2021", "Some dataset of ribs (2021) for tests"] {
            assert!(!sentence_like(no), "{no}");
        }
        assert_eq!(clean_line("\u{f0e0} Information  dilution"), "Information dilution");
    }

    #[test]
    fn writing_guide_sentences_never_become_the_voice() {
        // L-Paper's guide patterns (style/patterns.toml) sit in the same private folder;
        // the voice comes from the author's own decks only.
        let tmp = tempfile::tempdir().unwrap();
        let home = home_with_decks(tmp.path());
        let guide = "Although trains and buses differ in speed, both reduce traffic in city centres.";
        let style = tmp.path().join("private/PaperComposer/style");
        std::fs::create_dir_all(&style).unwrap();
        std::fs::write(style.join("patterns.toml"), format!("[[pattern]]\nid = \"g\"\nsituation = \"compare_two\"\nstructure = \"Although {{A}} and {{B}} differ, both {{y}}.\"\nexample = \"{guide}\"\nsource = \"guide\"\n")).unwrap();
        let v = refresh(&home, &tmp.path().join("ws/cache")).expect("examples");
        let all = serde_json::to_string(&v).unwrap() + &std::fs::read_to_string(examples_file(&home).unwrap()).unwrap();
        assert!(!all.contains("trains and buses") && !all.contains("differ, both"), "{all}");
    }

    #[test]
    fn the_notes_guide_is_optional_and_bounded() {
        let tmp = tempfile::tempdir().unwrap();
        let home = lore_home::Home::at(tmp.path());
        assert_eq!(notes_guide(&home), "", "no file, nothing added");
        let file = notes_guide_file(&home).unwrap();
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(&file, "  \n").unwrap();
        assert_eq!(notes_guide(&home), "", "an empty file adds nothing");
        std::fs::write(&file, format!("Open with what the page covers.\n1. Start from what is measured.\n{}", "x".repeat(3000))).unwrap();
        let g = notes_guide(&home);
        assert!(g.contains("sentence patterns") && g.contains("1. Start from what is measured.") && g.contains("never its content"), "{g}");
        assert!(g.chars().count() < NOTES_GUIDE_MAX + 300, "bounded: {}", g.chars().count());
        // refresh never touches it
        assert!(refresh(&home, &tmp.path().join("cache")).is_none());
        assert!(std::fs::read_to_string(&file).unwrap().starts_with("Open with"));
    }

    #[test]
    fn no_decks_no_file() {
        let tmp = tempfile::tempdir().unwrap();
        let home = lore_home::Home::at(tmp.path());
        assert!(refresh(&home, &tmp.path().join("cache")).is_none());
        assert!(!tmp.path().join("private").exists());
    }

    #[test]
    fn block_is_bounded_and_prefers_similar_lines() {
        let mut v = Voice { version: VERSION, decks: 2, roles: BTreeMap::new() };
        v.roles.insert("background".into(), RoleVoice { titles: vec!["Background".into(), "Why lesion grading is slow".into()], bullets: vec!["Unrelated words here".into(), "Retinal images need experts".into(), "Grading lesions by hand takes hours".into(), "其他".into()], captions: vec![] });
        v.roles.insert("takeaway".into(), RoleVoice { bullets: vec!["1. Split hard tasks into small steps".into()], ..Default::default() });
        let b = v.block("Two-stage grading of synthetic lesions", "zh", 2000);
        assert!(b.starts_with("Write like the presenter") && b.contains("Traditional Chinese") && b.contains("another language"));
        assert!(b.contains("- background: titles \"Why lesion grading is slow\" · \"Background\""), "{b}");
        assert!(b.contains("lines \"Grading lesions by hand takes hours\""), "{b}");
        assert!(b.contains("take-home lines \"1. Split hard tasks into small steps\""));
        let full = v.block("x", "en", 5000);
        let first = full.find("\n- takeaway").unwrap() + 1;
        let budget = full[..first].chars().count() + 10;
        let small = v.block("x", "en", budget);
        // Fair two-pass allocation: both roles still fit within `budget` instead of starving `takeaway`.
        assert!(small.chars().count() <= budget && small.contains("background") && small.contains("takeaway"), "{small}");
        assert_eq!(v.block("x", "en", 300), "", "not even one role fits");
        assert_eq!(Voice::default().block("x", "en", 1000), "");
    }

    /// Synthetic 11-role voice bank (all non-cover/thanks roles populated with multiple lines):
    /// proves that neither 2600 nor 1200 budget starves late roles like `results`, `ablation`,
    /// `visual`, `opinion`, `takeaway`, and that `block_for_roles` isolates specific roles.
    #[test]
    fn eleven_role_bank_never_starves_late_roles_and_targets_specific_roles() {
        const ACTIVE_11: [&str; 11] = [
            "background", "challenge", "overview", "method", "loss",
            "training", "results", "ablation", "visual", "opinion", "takeaway",
        ];
        let mut v = Voice { version: VERSION, decks: 4, roles: BTreeMap::new() };
        for r in ACTIVE_11 {
            v.roles.insert(
                r.to_string(),
                RoleVoice {
                    titles: vec![
                        format!("Clinical {r} overview for synthetic lesion grading"),
                        format!("Secondary {r} perspective on retinal imaging workflow"),
                    ],
                    bullets: vec![
                        format!("First detailed {r} bullet comparing synthetic lesion grading across clinical sites"),
                        format!("Second {r} bullet highlighting 臨床分級模型穩定度與跨院驗證效果"),
                        format!("Third {r} bullet discussing trade-offs in throughput and interpretability"),
                    ],
                    captions: vec![format!("Fig. 1 Synthetic {r} illustration of pipeline stages")],
                },
            );
        }

        // At budget = 2600, ALL 11 roles MUST appear in the output.
        let b2600 = v.block("臨床分級模型與 synthetic lesion grading", "zh", 2600);
        assert!(b2600.chars().count() <= 2600, "len {}", b2600.chars().count());
        for r in ACTIVE_11 {
            assert!(b2600.contains(&format!("- {r}:")), "missing role {r} at budget=2600:\n{b2600}");
        }
        // CJK bigram overlap boosts the bilingual CJK bullet into Pass 1/2.
        assert!(b2600.contains("臨床分級模型穩定度"), "CJK bigram relevance should rank CJK bullet high:\n{b2600}");

        // At budget = 1200, late roles like `results` and `takeaway` are STILL represented (not 100% starved).
        let b1200 = v.block("Synthetic lesion grading results", "en", 1200);
        assert!(b1200.chars().count() <= 1200, "len {}", b1200.chars().count());
        for r in ["background", "results", "ablation", "visual", "opinion", "takeaway"] {
            assert!(b1200.contains(&format!("- {r}:")), "missing role {r} at budget=1200:\n{b1200}");
        }

        // Role-targeted retrieval returns ONLY the requested role(s).
        let targeted = v.block_for_roles(&["takeaway"], "Summarize the key clinical findings", 1200);
        assert!(targeted.chars().count() <= 1200);
        assert!(targeted.contains("- takeaway:"), "{targeted}");
        assert!(!targeted.contains("- background:") && !targeted.contains("- challenge:"), "must not dump unrelated roles:\n{targeted}");
    }

    /// The author's real decks (never in CI): writes `private/SlideComposer/voice/examples.json`
    /// (the intended place) and prints counts only.
    /// `SC_VOICE_CACHE=<scratch dir> cargo test -p sc-server --lib deckvoice::tests::real -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn real() {
        let Ok(c) = std::env::var("SC_VOICE_CACHE") else { return };
        let home = lore_home::Home::discover(&crate::repo_dir());
        let v = refresh(&home, Path::new(&c)).expect("examples");
        println!("decks {} · lines {}", v.decks, v.count());
        for (r, rv) in &v.roles {
            println!("{r}: titles {} · lines {} · captions {}", rv.titles.len(), rv.bullets.len(), rv.captions.len());
        }
    }

}
