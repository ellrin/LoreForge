//! The model's three jobs on a skeleton, each with its prompt, schema and checked parsing:
//!
//! - [`TASK`] `pc-draft-skeleton`: the whole paper at once (sections → blocks → paragraphs, the
//!   points the record already supports) and a short list of questions anchored to paragraphs.
//!   Planned in the order Results → Discussion → Methods → Introduction / Related work /
//!   Conclusion, returned in paper order. Code keeps only labels of the kept inventory, known
//!   reference keys, record ids that exist; empty blocks go; at most [`MAX_QUESTIONS`].
//! - [`REPAIR_TASK`] `pc-draft-skeleton-repair` (暫存): only the touched paragraphs and blocks and
//!   their neighbours; every other paragraph stays byte-identical (code), every change becomes
//!   an applied [`Change`] in an `edit` thread.
//! - [`FILL_TASK`] `pc-draft-fill`: one answer → that paragraph's points, the thread's
//!   conclusion, at most one follow-up when the answer opened a real gap (never after "no").

use super::*;
use crate::compose::{json_array, json_object, json_string, Prompt};
use crate::draft::prompts::{json_in, PLAIN, TW};
use serde_json::{json, Value};
use std::collections::BTreeSet;

/// On a paragraph whose text is older than an answer folded into it (gone when it is written again).
pub const STALE_TEXT: &str = "有新的回答還沒寫進文字";

pub const TASK: &str = "pc-draft-skeleton";
pub const REPAIR_TASK: &str = "pc-draft-skeleton-repair";
pub const FILL_TASK: &str = "pc-draft-fill";
pub const VERIFY_TASK: &str = "pc-draft-verify";
/// Questions kept from a plan, most important first.
pub const MAX_QUESTIONS: usize = 15;
pub const QUESTION_KINDS: &[&str] = &["conflict", "choice", "missing"];

fn strings() -> Value {
    json_array(json_string())
}

// ── the planner ──────────────────────────────────────────

/// What a Results paragraph is for, and where everything else goes.
const OUTLINE_RULES: &str = concat!(
    // Planned per table or record entry, the outline gave layout tours and lists of unrelated facts.
    "8. Results paragraphs follow claims, never record entries, tables or figures. A Results paragraph exists only for a claim that supports the take-home message or its second layer (the further thing it asks the reader to do or check), or for the prespecified primary comparison and what a reader needs to trust it (the population, robustness, calibration, use at an operating point). One claim per paragraph, `say` states it, and every point of the paragraph bears on that claim: unrelated facts are never gathered into one paragraph. Test each before you return it: when the take-home message, its second layer and the primary comparison stand as well without it, it is not a Results paragraph.\n",
    // A paragraph about how a figure is laid out proves nothing to the reader.
    "9. A table or figure is cited to prove a claim. No paragraph and no point describes its layout, rows, columns, panels or how its examples were picked; keep sampling protocol in Methods without citing case figures there. A figure of examples (sample images, saliency maps) proves no claim by itself and never has a Results paragraph of its own: place it at the end of Results strictly after all quantitative findings, or in Discussion beside the finding it illustrates.\n",
    // Seed spread and development runs filled a whole paragraph the author would not write.
    "10. Seeds, repeated runs and single development runs never get a paragraph of their own: at most one point, one sentence, inside the paragraph whose claim they bear on; bearing on none, in the Methods paragraph that describes them. A post-hoc or exploratory analysis run once or on development data only is such a run, also when it has its own table: that table is cited in the one sentence.\n",
    // Without a named place the leftovers were either dropped or piled into one paragraph.
    "11. A fact with no Results claim is not dropped. A limitation, or a check of how reliable the reference standard or the data are, goes to the points of the Limitation paragraph, a method choice to Methods, what explains or bounds a result to the points of a Discussion paragraph. What fits none of these goes to `left_out`, one short line each in the author's language (else []).\n",
    // The Discussion writer is given only the results its block points at, and picks its rules by kind.
    "12. Every Discussion block that explains a result sets `of` to the key of that Results block or paragraph, and each Discussion paragraph gives in `explains` the keys of the Results paragraphs it interprets (else [], as in every other section). A Discussion paragraph whose job is to set a result against published work has `kind` \"Discussion comparison\"; one about a weakness of the method has `kind` \"Limitation\".\n",
    // A check that passed and a registration note were added as points, and one paragraph told three matters.
    "13. The points of a paragraph all serve its one `say`. A check that passed, a registration or praise of the method is never a further point of a Discussion paragraph about something else.\n",
    // Out of this order the reader meets a model before the data and the reference standard it is judged by.
    "14. Methods paragraphs go in the order data, reference standard, models, training, evaluation, statistics. The last Introduction paragraph ends on the thesis: its points name no result number.\n",
    // The titles are copied by every chapter: one that said a cause as fact made four chapters say it.
    "15. `say` and `points` stay within what each result allows, when those lines are given. A cause or a mechanism nobody measured is worded 可能, an undetermined direction 無法判定. A value before and after a change names which is which.\n",
    // The same power figures stood in four paragraphs, the unblinding story in three.
    "16. Every fact has one home, the other places call it back in words. The numbers of a power calculation: the Results paragraph of the primary comparison; Methods says how it was computed, Limitation says what it means. A weakness: one Limitation paragraph. Registration, unblinding and the checks before it: one point of one Methods paragraph; a deviation from the protocol: one point of one Limitation paragraph.\n",
    // A comparison with no cited work retold the Results; works without a finding became empty sentences.
    "17. A \"Discussion comparison\" paragraph needs a cited work whose note states a finding to set beside the result; with none, there is no such paragraph. A work goes to a paragraph only for the statement its note supports, and at most 4 works of the literature go to one Introduction paragraph (data sets and methods this study used are not counted). A work with no use is named in `left_out`.\n",
    // The training size and the primary models' own values were nowhere in the text.
    "18. Methods gives the size of every data set, the one used for training too. The Results paragraph of the primary comparison gives each model's own value beside the difference.\n",
    // An aim alone leaves the abstract without the problem or the reason for this comparison.
    "19. Plan the Introduction and the eventual abstract around the same question. Choose the relevant moves, combining them when useful. Use the dominant move as `kind`: Intro background (current practice), Intro origin (why a strategy is plausible), Intro turn (what remains unknown), Intro design (why this comparison), Intro aim (the contribution that answers the gap). Expand the opening with cited evidence. Group Related Work by the specific question and compare findings, settings and limits on that question. When integrated in Introduction, use Intro comparison for that move. Give each block a distinct `purpose` and each paragraph a new step in `points`. Do not write an abstract here.\n",
    // Links refer to planned blocks, so a moved paragraph needs no copied prose or guessed evidence.
    "20. For a fact supported by a confirmed study entry [C… kind], copy its exact C… ID into that point's `sources`. Use only IDs that support that specific claim. Cite literature separately via `cites`, tables via `floats` and author statements via `answers`. Transitions can have empty sources.\n",
    "21. Where a specific design tests that question, link the Introduction block via `of` to its Methods block and the Methods block via `of` to the Results block it serves. Otherwise leave `of` empty. Keep study sources, cited findings and author answers distinct. Leave an unsupported rationale as an open question. Close the Introduction on what the design can establish, without previewing results or recommending a winner.\n",
);

pub fn schema() -> Value {
    let para = json_object(&[
        ("key", json_string()),
        ("kind", json_string()),
        ("say", json_string()),
        ("points", json_array(json_object(&[
            ("text", json_string()),
            ("detail", json_string()),
            ("floats", strings()),
            ("sources", strings()),
        ]))),
        ("link_prev", json_string()),
        ("link_next", json_string()),
        ("floats", strings()),
        ("cites", strings()),
        ("sources", strings()),
        ("pending", strings()),
        ("answers", strings()),
        ("keywords", strings()),
        ("explains", strings()),
    ]);
    let block = json_object(&[("key", json_string()), ("title", json_string()), ("heading", json_string()), ("purpose", json_string()), ("of", json_string()), ("paras", json_array(para))]);
    let section = json_object(&[("title", json_string()), ("role", json_string()), ("blocks", json_array(block))]);
    let q = json_object(&[("para", json_string()), ("kind", json_string()), ("question", json_string()), ("options", strings())]);
    // A fact given no paragraph is named here, or it vanishes without the author knowing.
    json_object(&[("sections", json_array(section)), ("questions", json_array(q)), ("left_out", strings())])
}

/// Narrow a research planner's choices to the current session. Keep the
/// original wire format, block kinds and chapter schema. Larger libraries
/// still use the normal post-parse filter to avoid a huge decoding grammar.
pub fn research_schema(known: &Known) -> Value {
    let mut out = schema();
    let section = &mut out["properties"]["sections"]["items"]["properties"];
    section["role"]["enum"] = json!(ROLES);
    let para = &mut section["blocks"]["items"]["properties"]["paras"]["items"]["properties"];
    for (field, ids) in [("floats", &known.labels), ("cites", &known.cites), ("sources", &known.sources),
                         ("pending", &known.pending), ("answers", &known.groups)] {
        if ids.is_empty() {
            para[field]["maxItems"] = json!(0);
        } else if ids.len() <= 128 && ids.iter().all(|k| k.len() <= 128) {
            para[field]["items"]["enum"] = json!(ids);
        }
    }
    out
}

/// Whether the skeleton planner is laying out an IMRaD research paper or a single
/// chapter of a publish book (`\section`/`\subsection` inside `\chapter`).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum DocProfile {
    #[default]
    ResearchPaper,
    BookChapter {
        book_title: String,
        book_premise: String,
        chapter_id: String,
        chapter_title: String,
        chapter_goal: String,
        /// Earlier chapters `(title, goal)` so the planner avoids repeating earlier material.
        prior_chapters: Vec<(String, String)>,
        /// Target LaTeX file relative to the book folder, e.g. `"chapters/ch01.tex"`.
        target_file: String,
    },
}

/// What the planner reads.
#[derive(Default)]
pub struct Input<'a> {
    /// [`crate::draft::prompts::context`]: key value, hook, the organised record, the paper's
    /// floats and references, the notation registry.
    pub context: &'a str,
    /// [`super::inventory::block`]: what the author keeps.
    pub inventory: &'a str,
    /// The author's style notes (paragraph types).
    pub style: &'a str,
    /// The journal's outline block (期刊寫法).
    pub venue: &'a str,
    /// [`super::convert::answers_block`] when converting a session mid-interview.
    pub answers: &'a str,
    /// Research paper (default) vs chapter of an external publish book.
    pub profile: Option<&'a DocProfile>,
}

pub fn prompt(i: &Input) -> Prompt {
    if let Some(DocProfile::BookChapter {
        book_title,
        book_premise,
        chapter_id,
        chapter_title,
        chapter_goal,
        prior_chapters,
        target_file,
    }) = i.profile
    {
        let system = format!(
            "You lay out ONE chapter of a publication-grade book as a skeleton before any prose is written: \
chapter sections (\\section inside \\chapter{{{chapter_title}}}) → blocks → paragraphs.\n\
A block is a frame around a few paragraphs that serve one clear pedagogical or analytical purpose. \
Each paragraph says ONE thing, in one line.\n\
Ground every section in the book's overall thesis/premise and this chapter's goal. Do NOT repeat foundations \
already established in prior chapters — cross-reference them instead. Keep all symbols and macros consistent \
with the book's shared notation registry.\n\
Rules:\n\
1. Each item in `sections` becomes a \\section{{...}} inside this chapter (`{target_file}`). Set `role` to one of \
introduction, related, methods, results, discussion, conclusion, or other (use the closest academic move, or `other` \
for conceptual/worked-example sections). `title` = the \\section heading for this chapter.\n\
2. Block: `key` (b1, b2 … yours), `title` and `purpose` for the author (what the reader knows after it), `of` = the key of \
the block or paragraph it expands, else \"\".\n\
3. Paragraph: `key` (x1, x2 … yours, unique), `kind` = one of the author's paragraph types from the style notes when one \
fits, else \"\"; `say` = what it says in one line; `points` = what the record ALREADY supports for it, short lines, numbers \
copied exactly as the record has them, each backed by an id in `sources` ([] when the record has nothing for it); \
`link_prev` / `link_next` = in a few words how it follows the paragraph before and what it hands to the next (\"\" at the \
chapter boundaries); `floats` = labels of the author's list below that it presents (each label presented once); \
`cites` = keys of the book's references it cites (only keys listed); `sources` = record ids it draws on (E…, T…, H…, R…, P…; \
only ids listed); `pending` = pending result ids (P…) whose value it states or concludes from; `answers` = ids of interview \
groups whose answers it uses (else []); `keywords` = 2 to 4 concise English retrieval keywords describing the paragraph's \
move or technical focus (for phrase-bank matching).\n\
4. Each claim is developed in full once; elsewhere it is only called back or cross-referenced.\n\
5. Questions: only where the chapter skeleton needs the author and the record cannot tell. Three kinds only: `conflict`, \
`choice`, `missing`. Each is anchored to one paragraph (`para` = its key), most important first, at most {MAX_QUESTIONS}. \
`options` = 2 or 3 likely answers. Never ask what the record or prior answers already say. Never name internal ids in the \
wording; address the author as 「你」. Each question is one complete sentence ending with a question mark.\n\
6. Do not invent results, numbers, or citations.\n\
{TW} `say`, `points`, `link_*`, titles, purposes and questions are for the author. {PLAIN} Reply with JSON only."
        );
        let mut user = format!(
            "## Book Chapter Context\n\
Book title: {book_title}\n\
Book premise: {book_premise}\n\
Chapter: {chapter_id} — {chapter_title} ({target_file})\n\
Chapter goal: {chapter_goal}\n"
        );
        if !prior_chapters.is_empty() {
            user += "\nEarlier chapters already covered (do NOT repeat their material; build on or cross-reference them):\n";
            for (pt, pg) in prior_chapters {
                if pg.trim().is_empty() {
                    user += &format!("- {pt}\n");
                } else {
                    user += &format!("- {pt}: {pg}\n");
                }
            }
        }
        user += "\n";
        user += i.context;
        user += i.inventory;
        if !i.venue.trim().is_empty() {
            user += "\n## Style / formatting guidance\n";
            user += i.venue;
        }
        if !i.style.trim().is_empty() {
            user += "\n## The author's style (paragraph types, proportions, habits)\n";
            user += i.style;
        }
        user += i.answers;
        user += "\nLay out this chapter's sections and paragraphs now.";
        return Prompt { system, user };
    }

    let system = format!(
        "You lay out a whole research paper as a skeleton before any text is written: sections → blocks → paragraphs.\n\
A block is a frame around a few paragraphs that serve one purpose (\"is the main comparison robust\", \"why the external result differs\"). \
Each paragraph says ONE thing, in one line.\n\
Plan in this order, because each part depends on the one before: first Results (the claims of rule 8, each with the numbers \
and the table or figure that prove it; a block groups the claims that serve one purpose), then Discussion (what the results mean, what differs, limits of the method itself), then \
Methods (what the results need explained), then Introduction, Related work (only when the author's style or the journal has \
one) and Conclusion. Return the sections in PAPER order (Introduction first).\n\
Rules:\n\
1. Section `role`: introduction, related, methods, results, discussion, conclusion or other. `title` = the section title \
in English (the journal's wording when given).\n\
2. Block: `key` (b1, b2 … yours), `title` (concise 4–8 Chinese characters, max 12, naming the sub-group) and `purpose` (compact rationale stored in the detail drawer), `heading` = a concise English \\subsection heading (2–6 words, e.g. \"Datasets and Preprocessing\", \"Network Architecture\", \"Loss Function\", \"Ablation Study\", \"Limitations\") when a section has >= 2 blocks (\"\" for Introduction, Conclusion, or single-block sections; must be English, never identical to the section title; when a section—especially Methods, Results, or Discussion—has >= 2 blocks, EVERY block in that section MUST have a non-empty, distinct English heading so later architecture/experiment blocks never fall under an earlier subsection), `of` = the key of \
the block or paragraph it expands (a Discussion block that explains a Results block), else \"\".\n\
3. Paragraph (scannable folder-tree style — SHORT text on screen): `key` (x1, x2 … yours, unique), `kind` = one of the author's paragraph types from the style notes when one \
fits, else \"\"; `say` = ultra-concise paragraph headline (6–14 Chinese characters, max 16, stating topic + claim/intent, e.g. \"缺漏讓誤報變多\" or \"方法整體流程\"); \
`points` = 2–5 numbered action steps for this paragraph, each 8–18 Chinese characters (max 24), verb-first naming concrete objects (e.g. \"指出感測常中斷的瓶頸\", \"帶出公開資料集 A\", \"畫流程圖，描述主要方法\", \"比較不同資料規模下的表現差距\"), NEVER vague filler like \"介紹背景\"; ONLY include facts and numbers already supported by the record (copy numbers verbatim; NEVER fabricate results or pre-write unverified conclusions for awaiting/pending floats — for pending paragraphs, write framing/procedural steps only and leave `sources` empty or list `P…`); each item in `points` is `{{\"text\":\"…\",\"detail\":\"…\",\"floats\":[\"fig:…\"],\"sources\":[\"E1\"]}}` (use empty `\"\"` / `[]` when no extra detail, float, or record source applies to that step); \
`link_prev` / `link_next` = in a few words how it follows the paragraph before and what it hands to the next (\"\" at the \
ends of the paper; kept in the detail layer); `floats` = labels of the author's list below that it cites (each label cited once, in the paragraph whose \
claim it proves; one that proves no Results claim goes to the Methods or Discussion paragraph it serves; a workflow figure in Methods; a comparison figure in Related Work when planned); `cites` = keys of the paper's references it cites (only keys listed, \
within the author's note on each reference); `sources` = record ids it draws on (C…, E…, T…, H…, R…, P…; only ids listed); \
`pending` = pending result ids (P…) whose value it states or concludes from; `answers` = ids of the interview groups whose \
answers it uses (only when interview answers are listed, else []); `keywords` = 2 to 4 concise English retrieval keywords \
describing the paragraph's academic move or technical focus (e.g. [\"baseline\", \"ablation\", \"limitation\"], for phrase-bank matching).\n\
4. Each claim is said in full once, in its home section; elsewhere it is only called back. Never repeat the same baseline numbers across multiple Results paragraphs.\n\
5. Concise Results & Mathematical Methods: In Results paragraphs, lead with the finding and plan concise analytical points (key comparisons/deltas + \\ref to the table/figure) — NEVER dump every row/cell of a multi-baseline table into paragraph points. In Methods paragraphs, include the core mathematical equations and symbol definitions from the record where applicable. NEVER put draft meta-notes or placeholders like \"[Author to confirm]\" or \"to be filled\" into `points`.\n\
6. Questions: only where the skeleton needs the author and the record cannot tell. Three kinds only: `conflict` (the \
record and what the author said or the key value disagree), `choice` (the author must pick between ways to say or order \
something), `missing` (the paragraph needs a fact or a reason the record lacks). Each is anchored to one paragraph \
(`para` = its key), most important first, at most {MAX_QUESTIONS}. `options` = 2 or 3 likely answers taken from the record. \
Never ask what the record or the given answers already say. Never name internal ids (turn numbers, E1, g3, x4) in the \
wording; address the author as 「你」; do not restate their earlier answers. Each question is one complete sentence that \
asks one thing and ends with a question mark, never a noun phrase or a heading.\n\
7. Do not invent results, numbers or citations.\n\
{OUTLINE_RULES}\
{TW} `say`, `points`, `link_*`, titles, purposes and questions are for the author. {PLAIN} Reply with JSON only."
    );
    let mut user = i.context.to_string();
    user += i.inventory;
    if !i.venue.trim().is_empty() {
        user += "\n## The journal's habits\n";
        user += i.venue;
    }
    if !i.style.trim().is_empty() {
        user += "\n## The author's style (paragraph types, proportions, habits)\n";
        user += i.style;
    }
    user += i.answers;
    user += "\nLay out the whole paper now.";
    Prompt { system, user }
}

#[derive(Debug, Deserialize)]
struct Reply {
    sections: Vec<RawSection>,
    #[serde(default)]
    questions: Vec<RawQuestion>,
    #[serde(default)]
    left_out: Vec<String>,
}
#[derive(Debug, Deserialize)]
struct RawSection {
    title: String,
    #[serde(default)]
    role: String,
    #[serde(default)]
    blocks: Vec<RawBlock>,
}
#[derive(Debug, Deserialize)]
struct RawBlock {
    #[serde(default)]
    key: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    heading: String,
    #[serde(default)]
    purpose: String,
    #[serde(default)]
    of: Option<String>,
    #[serde(default)]
    paras: Vec<RawPara>,
}
#[derive(Debug, Deserialize)]
#[serde(untagged)]
enum RawPoint {
    Text(String),
    Obj {
        text: String,
        #[serde(default)]
        detail: String,
        #[serde(default)]
        floats: Vec<String>,
        #[serde(default)]
        sources: Vec<String>,
    },
}

#[derive(Debug, Deserialize)]
struct RawPara {
    #[serde(default)]
    key: String,
    #[serde(default)]
    kind: String,
    #[serde(default)]
    say: String,
    #[serde(default)]
    points: Vec<RawPoint>,
    #[serde(default)]
    link_prev: String,
    #[serde(default)]
    link_next: String,
    #[serde(default)]
    floats: Vec<String>,
    #[serde(default)]
    cites: Vec<String>,
    #[serde(default)]
    sources: Vec<String>,
    #[serde(default)]
    pending: Vec<String>,
    #[serde(default)]
    answers: Vec<String>,
    #[serde(default)]
    keywords: Vec<String>,
    #[serde(default)]
    explains: Vec<String>,
}
#[derive(Debug, Deserialize)]
struct RawQuestion {
    para: String,
    kind: String,
    question: String,
    #[serde(default)]
    options: Vec<String>,
}

/// What the code checks against.
#[derive(Default)]
pub struct Known {
    /// Labels of the kept inventory.
    pub labels: BTreeSet<String>,
    /// Reference keys of the paper.
    pub cites: BTreeSet<String>,
    /// Record ids ([`crate::draft::candidates::known_ids`]).
    pub sources: BTreeSet<String>,
    /// Pending result ids.
    pub pending: BTreeSet<String>,
    /// Interview groups (when converting).
    pub groups: BTreeSet<String>,
}

/// A checked plan: the skeleton's sections and questions (ids given from `sk`'s counters), and
/// for a conversion the groups each paragraph uses.
pub struct Planned {
    pub sections: Vec<Section>,
    pub questions: Vec<Thread>,
    pub uses: BTreeMap<String, Vec<String>>,
    /// Facts of the record the planner gave no paragraph.
    pub left_out: Vec<String>,
    /// Unknown cite/source/float/pending/answer ids filtered out during parsing.
    // Without tracking dropped ids, hallucinated citations or evidence ids disappear silently.
    pub dropped_ids: Vec<String>,
}

/// Internal ids a question must not show the author (turn numbers, record and plan ids).
pub fn scrub(text: &str, ids: &BTreeSet<String>) -> String {
    let cs: Vec<char> = text.chars().collect();
    let word = |k: usize| -> usize {
        let mut j = k;
        while j < cs.len() && cs[j].is_ascii_alphanumeric() {
            j += 1;
        }
        j
    };
    let skip_digits = |mut j: usize| -> Option<usize> {
        while j < cs.len() && cs[j] == ' ' {
            j += 1;
        }
        let d = j;
        while j < cs.len() && cs[j].is_ascii_digit() {
            j += 1;
        }
        (j > d).then_some(j)
    };
    let mut s = String::new();
    let mut k = 0;
    while k < cs.len() {
        if cs[k].is_ascii_alphanumeric() {
            let j = word(k);
            let w: String = cs[k..j].iter().collect();
            if w.eq_ignore_ascii_case("turn") {
                if let Some(e) = skip_digits(j) {
                    k = e;
                    continue;
                }
            }
            if !ids.contains(&w) {
                s.push_str(&w);
            }
            k = j;
            continue;
        }
        // 第 3 輪 / 第 3 題
        if cs[k] == '第' {
            if let Some(mut j) = skip_digits(k + 1) {
                while j < cs.len() && cs[j] == ' ' {
                    j += 1;
                }
                if j < cs.len() && (cs[j] == '輪' || cs[j] == '題') {
                    k = j + 1;
                    continue;
                }
            }
        }
        s.push(cs[k]);
        k += 1;
    }
    for pat in ["( )", "（ ）", "()", "（）"] {
        s = s.replace(pat, "");
    }
    s.split_whitespace().collect::<Vec<_>>().join(" ").trim().to_string()
}

/// The reply, checked, with ids from `sk`.
pub fn parse(reply: &str, known: &Known, sk: &mut Skeleton) -> Result<Planned, String> {
    let r: Reply = json_in(reply)?;
    let mut key_to_id: BTreeMap<String, String> = BTreeMap::new();
    let mut of_keys: Vec<(String, String)> = vec![]; // (block id, its `of` key)
    let mut uses: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut sections: Vec<Section> = vec![];
    let mut dropped_ids: Vec<String> = vec![];
    let mut keep = |v: Vec<String>, set: &BTreeSet<String>| -> Vec<String> {
        let mut out: Vec<String> = vec![];
        for x in v.into_iter().map(|x| x.trim().to_string()) {
            if x.is_empty() {
                continue;
            }
            if set.contains(&x) {
                if !out.contains(&x) {
                    out.push(x);
                }
            } else if !dropped_ids.contains(&x) {
                // Record unknown ids so the caller can warn the author instead of dropping silently.
                dropped_ids.push(x);
            }
        }
        out
    };
    for rs in r.sections {
        if rs.title.trim().is_empty() {
            continue;
        }
        let role = if ROLES.contains(&rs.role.trim()) { rs.role.trim().to_string() } else { role_of(&rs.title) };
        let mut sec = Section { id: String::new(), title: rs.title.trim().to_string(), role, blocks: vec![] };
        for rb in rs.blocks {
            let heading = {
                let h = rb.heading.trim();
                // Keep concise English headings only (never leak author-language titles into LaTeX).
                (!h.is_empty() && h.is_ascii() && h.len() <= 80 && !h.eq_ignore_ascii_case(&sec.title)).then(|| h.to_string())
            };
            let mut b = Block { id: String::new(), title: rb.title.trim().to_string(), heading, raw_headings: vec![], purpose: rb.purpose.trim().to_string(), of: None, paras: vec![] };
            for rp in rb.paras {
                if rp.say.trim().is_empty() {
                    continue;
                }
                let sources = keep(rp.sources, &known.sources);
                let mut keywords: Vec<String> = vec![];
                for kw in rp.keywords.into_iter().map(|x| x.trim().to_string()).filter(|x| !x.is_empty()) {
                    if !keywords.iter().any(|k| k.eq_ignore_ascii_case(&kw)) {
                        keywords.push(kw);
                    }
                    if keywords.len() >= 6 {
                        break;
                    }
                }
                let mut para_floats = keep(rp.floats, &known.labels);
                let mut para_sources = sources;
                let mut points: Vec<Point> = vec![];
                for raw_pt in rp.points {
                    let (text, detail, pt_floats, pt_sources) = match raw_pt {
                        RawPoint::Text(t) => (t.trim().to_string(), String::new(), vec![], vec![]),
                        RawPoint::Obj { text, detail, floats, sources } => (
                            text.trim().to_string(),
                            detail.trim().to_string(),
                            keep(floats, &known.labels),
                            keep(sources, &known.sources),
                        ),
                    };
                    if text.is_empty() {
                        continue;
                    }
                    for fl in &pt_floats {
                        if !para_floats.contains(fl) {
                            para_floats.push(fl.clone());
                        }
                    }
                    for src in &pt_sources {
                        if !para_sources.contains(src) {
                            para_sources.push(src.clone());
                        }
                    }
                    points.push(Point {
                        id: sk.new_id("pt"),
                        text,
                        detail,
                        floats: pt_floats,
                        sources: pt_sources,
                        from: None,
                    });
                }
                let mut p = Para {
                    id: sk.new_id("p"),
                    kind: rp.kind.trim().to_string(),
                    say: rp.say.trim().to_string(),
                    points,
                    link_prev: rp.link_prev.trim().to_string(),
                    link_next: rp.link_next.trim().to_string(),
                    floats: para_floats,
                    cites: keep(rp.cites, &known.cites),
                    sources: para_sources,
                    pending: keep(rp.pending, &known.pending),
                    keywords,
                    // the planner's keys until every paragraph has its id
                    explains: rp.explains,
                    ..Default::default()
                };
                p.evidence_ids = collect_evidence_ids(&p);
                p.settle_state();
                let used = keep(rp.answers, &known.groups);
                if !used.is_empty() {
                    uses.insert(p.id.clone(), used);
                }
                if !rp.key.trim().is_empty() {
                    key_to_id.insert(rp.key.trim().to_string(), p.id.clone());
                }
                b.paras.push(p);
            }
            if b.paras.is_empty() {
                continue;
            }
            b.id = sk.new_id("b");
            if !rb.key.trim().is_empty() {
                key_to_id.insert(rb.key.trim().to_string(), b.id.clone());
            }
            if let Some(o) = rb.of.map(|o| o.trim().to_string()).filter(|o| !o.is_empty()) {
                of_keys.push((b.id.clone(), o));
            }
            sec.blocks.push(b);
        }
        if sec.blocks.is_empty() {
            continue;
        }
        sec.id = sk.new_id("s");
        sections.push(sec);
    }
    if sections.is_empty() {
        return Err("骨架是空的".into());
    }
    // paper order by role (the model was asked for it; a misplaced section is moved, never dropped)
    let rank = |r: &str| ["introduction", "related", "methods", "results", "discussion", "conclusion"].iter().position(|x| *x == r).unwrap_or(5);
    sections.sort_by_key(|s| rank(&s.role));
    for p in sections.iter_mut().flat_map(|s| s.blocks.iter_mut()).flat_map(|b| b.paras.iter_mut()) {
        p.explains = p.explains.iter().filter_map(|k| key_to_id.get(k.trim()).filter(|id| **id != p.id && id.starts_with('p')).cloned()).collect();
    }
    for (bid, key) in of_keys {
        let target = key_to_id.get(&key).cloned().filter(|t| t != &bid);
        for b in sections.iter_mut().flat_map(|s| s.blocks.iter_mut()) {
            if b.id == bid {
                b.of = target.clone();
            }
        }
    }
    let mut ids: BTreeSet<String> = known.sources.iter().chain(known.groups.iter()).cloned().collect();
    ids.extend(key_to_id.keys().cloned());
    let mut questions: Vec<Thread> = vec![];
    for q in r.questions {
        let kind = q.kind.trim().to_lowercase();
        let Some(anchor) = key_to_id.get(q.para.trim()).filter(|a| a.starts_with('p')).cloned() else { continue };
        if !QUESTION_KINDS.contains(&kind.as_str()) {
            continue;
        }
        let text = scrub(&q.question, &ids);
        if text.is_empty() || questions.iter().any(|x| x.question == text) {
            continue;
        }
        let opts: Vec<String> = q.options.into_iter().map(|o| scrub(&o, &ids)).filter(|o| !o.is_empty()).take(3).collect();
        questions.push(Thread { id: String::new(), anchor, kind, status: "open".into(), question: text.clone(), options: options(opts), messages: vec![Msg { who: "ai".into(), text }], conclusion: String::new(), changes: vec![], verify: None });
        if questions.len() == MAX_QUESTIONS {
            break;
        }
    }
    let left_out = r.left_out.iter().map(|x| scrub(x, &ids)).filter(|x| !x.is_empty()).collect();
    Ok(Planned { sections, questions, uses, left_out, dropped_ids })
}

fn is_qualitative_case_inv(i: &Inv) -> bool {
    super::slot::FloatBrief {
        label: i.label.clone(),
        kind: i.kind.clone(),
        motive: i.motive.clone(),
        tool: i.tool.clone(),
        pending: i.pending,
    }
    .is_qualitative_case()
}

/// Deterministic guard: qualitative non-plot case figures (e.g. Grad-CAM) never stay in Methods
/// and never precede quantitative tables/figures in Results (unless author-locked).
fn enforce_qualitative_after_quantitative(sk: &mut Skeleton) {
    let qual_labels: BTreeSet<String> = sk
        .inventory
        .iter()
        .filter(|i| i.keep && !i.author_locked && !i.label.is_empty() && is_qualitative_case_inv(i))
        .map(|i| i.label.clone())
        .collect();
    if qual_labels.is_empty() {
        return;
    }

    // Locate the last Results paragraph index (flattened across Results blocks) and the last Results
    // paragraph that holds any quantitative float.
    let mut results_para_ids: Vec<String> = Vec::new();
    let mut last_quant_idx: Option<usize> = None;
    for sec in sk.sections.iter().filter(|s| s.role == "results") {
        for b in &sec.blocks {
            for pa in &b.paras {
                let idx = results_para_ids.len();
                let has_quant = pa.floats.iter().any(|l| !qual_labels.contains(l))
                    || pa.points.iter().any(|pt| pt.floats.iter().any(|l| !qual_labels.contains(l)));
                if has_quant {
                    last_quant_idx = Some(idx);
                }
                results_para_ids.push(pa.id.clone());
            }
        }
    }
    let Some(last_results_id) = results_para_ids.last().cloned() else {
        return;
    };

    let mut to_relocate: Vec<String> = Vec::new();

    // 1. Strip any qualitative case figure placed in Methods (sampling stays in Methods, figure goes after quant Results).
    for sec in sk.sections.iter_mut().filter(|s| s.role == "methods") {
        for b in &mut sec.blocks {
            for pa in &mut b.paras {
                pa.floats.retain(|l| {
                    if qual_labels.contains(l) {
                        if !to_relocate.contains(l) {
                            to_relocate.push(l.clone());
                        }
                        false
                    } else {
                        true
                    }
                });
                for pt in &mut pa.points {
                    pt.floats.retain(|l| {
                        if qual_labels.contains(l) {
                            if !to_relocate.contains(l) {
                                to_relocate.push(l.clone());
                            }
                            false
                        } else {
                            true
                        }
                    });
                }
            }
        }
    }

    // 2. Strip any qualitative case figure placed in Results strictly BEFORE a later quantitative float.
    if let Some(lq_idx) = last_quant_idx {
        let mut r_idx = 0usize;
        for sec in sk.sections.iter_mut().filter(|s| s.role == "results") {
            for b in &mut sec.blocks {
                for pa in &mut b.paras {
                    if r_idx < lq_idx || (r_idx == lq_idx && pa.id != last_results_id) {
                        pa.floats.retain(|l| {
                            if qual_labels.contains(l) {
                                if !to_relocate.contains(l) {
                                    to_relocate.push(l.clone());
                                }
                                false
                            } else {
                                true
                            }
                        });
                        for pt in &mut pa.points {
                            pt.floats.retain(|l| {
                                if qual_labels.contains(l) {
                                    if !to_relocate.contains(l) {
                                        to_relocate.push(l.clone());
                                    }
                                    false
                                } else {
                                    true
                                }
                            });
                        }
                    }
                    r_idx += 1;
                }
            }
        }
    }

    if to_relocate.is_empty() {
        return;
    }
    if let Some(target) = sk.para_mut(&last_results_id) {
        for lbl in to_relocate {
            if !target.floats.contains(&lbl) {
                target.floats.push(lbl);
            }
        }
    }
}

/// A checked plan becomes the skeleton (the inventory and the counters stay; questions get ids).
/// Kept inventory figures/tables not explicitly assigned to a paragraph by the planner are bound
/// deterministically to the first Methods/Results paragraph sharing their evidence so prose cites them,
/// while qualitative case figures are deterministically placed after quantitative Results.
pub fn install(sk: &mut Skeleton, p: Planned) {
    sk.sections = p.sections;
    let mut assigned: BTreeSet<String> = sk
        .sections
        .iter()
        .flat_map(|s| s.blocks.iter())
        .flat_map(|b| b.paras.iter())
        .flat_map(|pa| pa.floats.iter().cloned())
        .collect();
    let unattached: Vec<(String, String, String, Vec<String>, bool)> = sk
        .inventory
        .iter()
        .filter(|i| i.keep && !i.label.is_empty() && matches!(i.kind.as_str(), "figure" | "flow" | "table") && !assigned.contains(&i.label))
        .map(|i| (i.label.clone(), i.kind.clone(), i.title.clone(), i.evidence.clone(), is_qualitative_case_inv(i)))
        .collect();
    for (label, kind, title, evidence, is_qual) in unattached {
        if is_qual {
            // Qualitative case figures always land at the END of Results (never Results paragraph 1 or Methods).
            let qual_target_id = sk
                .sections
                .iter()
                .filter(|s| s.role == "results")
                .flat_map(|s| s.blocks.iter())
                .flat_map(|b| b.paras.iter())
                .next_back()
                .or_else(|| {
                    sk.sections
                        .iter()
                        .filter(|s| s.role == "discussion")
                        .flat_map(|s| s.blocks.iter())
                        .flat_map(|b| b.paras.iter())
                        .next()
                })
                .map(|p| p.id.clone());
            if let Some(pid) = qual_target_id && let Some(pa) = sk.para_mut(&pid) {
                pa.floats.push(label.clone());
                assigned.insert(label);
            }
            continue;
        }
        let low = format!("{} {}", label.to_lowercase(), title.to_lowercase());
        let target_role = if kind == "table" {
            "results"
        } else if kind == "flow" || ["workflow", "pipeline", "arch", "framework", "overview", "system", "diagram", "流程", "架構"].iter().any(|k| low.contains(k)) {
            "methods"
        } else {
            "results"
        };
        let mut placed = false;
        if !evidence.is_empty() {
            'outer: for sec in sk.sections.iter_mut().filter(|s| s.role == target_role) {
                for b in &mut sec.blocks {
                    for pa in &mut b.paras {
                        if pa.sources.iter().any(|src| evidence.iter().any(|ev| ev.eq_ignore_ascii_case(src))) {
                            pa.floats.push(label.clone());
                            assigned.insert(label.clone());
                            placed = true;
                            break 'outer;
                        }
                    }
                }
            }
        }
        if !placed {
            if let Some(pa) = sk.sections.iter_mut().filter(|s| s.role == target_role).flat_map(|s| s.blocks.iter_mut()).flat_map(|b| b.paras.iter_mut()).next() {
                pa.floats.push(label.clone());
                assigned.insert(label);
            }
        }
    }
    // Enforce qualitative-last AFTER all unattached quantitative floats are bound so an attached
    // quantitative table/figure can never land after an earlier qualitative case figure.
    enforce_qualitative_after_quantitative(sk);
    // the take-home question and its answer are not about any planned paragraph
    sk.threads.retain(|t| t.anchor == crate::draft::ask::TAKEAWAY_ANCHOR);
    sk.undo.clear();
    sk.seams.clear();
    sk.touched_blocks.clear();
    sk.follow_of.clear();
    sk.why.clear();
    sk.edits = 0;
    for q in p.questions {
        sk.add_thread(q);
    }
    // Nothing is dropped silently.
    let first = sk.sections.iter().filter(|s| s.role == "results").chain(sk.sections.iter()).flat_map(|s| &s.blocks).flat_map(|b| &b.paras).map(|p| p.id.clone()).next();
    if let Some(anchor) = first {
        for x in p.left_out {
            sk.add_thread(Thread { id: String::new(), anchor: anchor.clone(), kind: "missing".into(), status: "done".into(), question: String::new(), options: vec![], messages: vec![], conclusion: format!("紀錄裡這件事沒有排進任何段落：{x}"), changes: vec![], verify: None });
        }
    }
}

// ── 暫存: the repair ─────────────────────────────────────

pub fn repair_schema() -> Value {
    let p = json_object(&[("id", json_string()), ("say", json_string()), ("link_prev", json_string()), ("link_next", json_string()), ("why", json_string())]);
    let b = json_object(&[("id", json_string()), ("purpose", json_string()), ("why", json_string())]);
    let j = json_object(&[("id", json_string()), ("why", json_string()), ("fix", json_string())]);
    json_object(&[("paras", json_array(p)), ("blocks", json_array(b)), ("jumps", json_array(j))])
}

/// The touched paragraphs and blocks with their neighbours, nothing else.
pub fn repair_prompt(key_value: &str, sk: &Skeleton, paras: &[String], blocks: &[String]) -> Prompt {
    let system = format!(
        "The author edited the skeleton of their paper (added, removed, moved or rewrote paragraphs). Repair the seams.\n\
You see only the paragraphs that changed (marked CHANGED, with the author's reason when given) and their neighbours. For \
each paragraph you would change give `id`, the new `say` (keep it when it is right), `link_prev` and `link_next` (how it \
follows the paragraph before and what it hands to the next, a few words, \"\" at the ends), and `why` (one short line). \
Blocks: `id`, a new `purpose` when the paragraphs it holds changed what it does, `why`. `jumps`: a paragraph that does \
not follow from the one before it even with a link (`why`, and a `fix` the author could make). Change as little as \
possible: the author's own `say` is theirs (only rephrase it when the move made it wrong), list only what you change. \
Never mention internal ids in the text.\n{TW} {PLAIN} Reply with JSON only."
    );
    let mut user = format!("Key value of the paper: {}\n", key_value.trim());
    let order = sk.order();
    let mut last_block = String::new();
    for id in order.iter().filter(|id| paras.contains(id)) {
        let (Some(p), Some(b), Some(s)) = (sk.para(id), sk.block_of(id), sk.section_of(id)) else { continue };
        if b.id != last_block {
            user += &format!("\n## [{}] {} → block {} \"{}\": {}{}\n", s.title, s.role, b.id, b.title, b.purpose, if blocks.contains(&b.id) { " (CHANGED)" } else { "" });
            last_block = b.id.clone();
        }
        let changed = p.touched || sk.seams.contains(id);
        user += &format!(
            "- {}{}: {} | link_prev: {} | link_next: {}{}\n",
            p.id,
            if changed { " CHANGED" } else { "" },
            p.say,
            p.link_prev,
            p.link_next,
            if p.reason.is_empty() { String::new() } else { format!(" | the author's reason: {}", p.reason) }
        );
    }
    Prompt { system, user }
}

#[derive(Debug, Deserialize, Default)]
pub struct RepairReply {
    #[serde(default)]
    pub paras: Vec<RepairPara>,
    #[serde(default)]
    pub blocks: Vec<RepairBlock>,
    #[serde(default)]
    pub jumps: Vec<RepairJump>,
}
#[derive(Debug, Deserialize, Default)]
pub struct RepairPara {
    pub id: String,
    #[serde(default)]
    pub say: Option<String>,
    #[serde(default)]
    pub link_prev: Option<String>,
    #[serde(default)]
    pub link_next: Option<String>,
    #[serde(default)]
    pub why: String,
}
#[derive(Debug, Deserialize, Default)]
pub struct RepairBlock {
    pub id: String,
    #[serde(default)]
    pub purpose: Option<String>,
    #[serde(default)]
    pub why: String,
}
#[derive(Debug, Deserialize, Default)]
pub struct RepairJump {
    pub id: String,
    pub why: String,
    #[serde(default)]
    pub fix: String,
}

pub fn parse_repair(reply: &str) -> Result<RepairReply, String> {
    json_in(reply)
}

/// The repair into the skeleton: only `paras` / `blocks` (the scope the model saw) change, each
/// change an applied [`Change`] in an `edit` thread on its target; the marks of what was repaired
/// clear (an edit made while the repair ran stays marked).
pub fn apply_repair(sk: &mut Skeleton, r: RepairReply, paras: &[String], blocks: &[String]) -> usize {
    let mut by_target: Vec<(String, Vec<Change>)> = vec![];
    let mut add = |target: &str, c: Change| match by_target.iter_mut().find(|(t, _)| t == target) {
        Some((_, v)) => v.push(c),
        None => by_target.push((target.to_string(), vec![c])),
    };
    for rp in r.paras {
        if !paras.contains(&rp.id) {
            continue;
        }
        let Some(p) = sk.para_mut(&rp.id) else { continue };
        for (field, new) in [("say", rp.say), ("link_prev", rp.link_prev), ("link_next", rp.link_next)] {
            let Some(new) = new.map(|x| x.trim().to_string()) else { continue };
            let cur = match field {
                "say" => &mut p.say,
                "link_prev" => &mut p.link_prev,
                _ => &mut p.link_next,
            };
            if *cur == new || (field == "say" && new.is_empty()) {
                continue;
            }
            let before = std::mem::replace(cur, new.clone());
            add(&rp.id, Change { id: String::new(), target: rp.id.clone(), field: field.into(), before, after: new, why: rp.why.trim().to_string(), state: "applied".into() });
        }
    }
    for rb in r.blocks {
        if !blocks.contains(&rb.id) {
            continue;
        }
        let Some(b) = sk.block_mut(&rb.id) else { continue };
        let Some(new) = rb.purpose.map(|x| x.trim().to_string()).filter(|x| !x.is_empty() && *x != b.purpose) else { continue };
        let before = std::mem::replace(&mut b.purpose, new.clone());
        add(&rb.id, Change { id: String::new(), target: rb.id.clone(), field: "purpose".into(), before, after: new, why: rb.why.trim().to_string(), state: "applied".into() });
    }
    for j in r.jumps {
        if paras.contains(&j.id) && !j.why.trim().is_empty() {
            if let Some(p) = sk.para_mut(&j.id) {
                p.jump = Some(Jump { why: j.why.trim().to_string(), fix: j.fix.trim().to_string() });
            }
        }
    }
    let n = by_target.iter().map(|(_, v)| v.len()).sum();
    for (target, mut changes) in by_target {
        for (k, c) in changes.iter_mut().enumerate() {
            c.id = format!("c{}", k + 1);
        }
        let conclusion = changes.iter().map(|c| c.why.clone()).find(|w| !w.is_empty()).unwrap_or_else(|| "暫存時補上銜接".into());
        sk.add_thread(Thread { id: String::new(), anchor: target, kind: "edit".into(), status: "done".into(), question: String::new(), options: vec![], messages: vec![], conclusion, changes, verify: None });
    }
    // what was in the scope is repaired; the rest keeps its marks
    for id in paras {
        if let Some(p) = sk.para_mut(id) {
            p.touched = false;
            p.reason.clear();
        }
    }
    sk.seams.retain(|s| !paras.contains(s));
    sk.touched_blocks.retain(|b| !blocks.contains(b));
    if sk.seams.is_empty() && sk.touched_blocks.is_empty() && !sk.paras().any(|p| p.touched) {
        sk.edits = 0;
    }
    n
}

// ── 補肉: one answer folded in ───────────────────────────

pub fn fill_schema() -> Value {
    let follow = json_object(&[("kind", json_string()), ("question", json_string()), ("options", strings())]);
    let note = json_object(&[("text", json_string()), ("scope", json_string()), ("banned", strings())]);
    json_object(&[
        ("points", strings()),
        ("conclusion", json_string()),
        ("reply", json_string()),
        ("add_cites", strings()),
        ("suggested_say", json_string()),
        ("suggested_text", json_string()),
        ("why", json_string()),
        ("gap", json!({ "type": "boolean" })),
        ("follow_up", json!({ "anyOf": [follow, { "type": "null" }] })),
        ("writing_notes", json_array(note)),
    ])
}

/// One answer (or an unasked remark) on a paragraph, without reference context.
pub fn fill_prompt(key_value: &str, sk: &Skeleton, t: &Thread, record: &str) -> Prompt {
    fill_prompt_with_refs(key_value, sk, t, record, "")
}

/// One answer (or an unasked remark) on a paragraph, with reference library context.
pub fn fill_prompt_with_refs(key_value: &str, sk: &Skeleton, t: &Thread, record: &str, refs_ctx: &str) -> Prompt {
    let system = format!(
        "The author answered a question about one paragraph of their paper's skeleton (or said something about it unasked). \
Fold the answer into the paragraph.\n\
`points` = the paragraph's points that come from THIS answer: short lines in the author's sense, numbers exactly as given, \
nothing the answer does not say (the paragraph's other points stay as they are; do not repeat them). If the author is ONLY \
asking a question (e.g. asking what a cited paper is about or clarifying a reference), leave `points` as [] and answer \
their question concisely in `reply` using ONLY the references and record given below (never invent bibliographic facts).\n\
`reply` = a concise direct reply to the author when they asked a question, asked for suggestions on a highlighted passage, \
or mentioned a reference that needs confirmation (else \"\").\n\
`suggested_say` / `suggested_text` = ONLY when the author explicitly asked for wording/revision suggestions on this paragraph \
(e.g. highlighting a sentence and asking for advice): provide the revised `say` (when no prose exists or `say` should change) \
or revised full paragraph prose `suggested_text` (when prose exists), plus a one-line `why`, and leave `points` as [] so their \
question is not added as a bullet point; otherwise set both to \"\" and `why` to \"\".\n\
`add_cites` = BibTeX keys from the references listed below that the author's remark explicitly wants to cite in this \
paragraph and are not yet in its cites (ONLY keys listed below; usually []).\n\
`conclusion` = the answer or reply in one short line for the margin. If the answer means no, not yet, or it did not happen, \
record exactly that as the point and the conclusion. `gap` = true only when the answer itself opened something the paragraph \
now needs and does not have (a new claim without its reason or number); then `follow_up` = one question (kind missing or \
choice, 2–3 options, addressed to 「你」, no ids, not a rewording of this question; one complete sentence that asks one thing \
and ends with a question mark, never a noun phrase), else null. Never a follow-up after no / not yet or after a pure question. \
`writing_notes` = only when the answer says how to WRITE something or what to avoid, in the author's words, `scope` = \
paragraph, section or paper, `banned` = words they forbid; usually [].\n{TW} {PLAIN} Reply with JSON only."
    );
    let anchor = sk.para(&t.anchor).or_else(|| sk.block(&t.anchor).and_then(|b| b.paras.first()));
    let mut user = format!("Key value of the paper: {}\n", key_value.trim());
    if let (Some(p), Some(b)) = (anchor, anchor.and_then(|p| sk.block_of(&p.id))) {
        user += &format!("Block \"{}\": {}\nParagraph: {}\n", b.title, b.purpose, p.say);
        if !p.cites.is_empty() {
            user += &format!("Paragraph citations: {}\n", p.cites.join(", "));
        }
        if !p.points.is_empty() {
            user += "Its points so far:\n";
            for x in &p.points {
                user += &format!("- {}\n", x.text);
            }
        }
        if !p.text.trim().is_empty() {
            user += &format!("Its prose so far:\n{}\n", p.text.trim());
        }
    }
    if !t.question.is_empty() {
        user += &format!("\nQuestion: {}\n", t.question);
    }
    for m in t.messages.iter().filter(|m| m.who == "me") {
        user += &format!("The author: {}\n", m.text);
    }
    if !refs_ctx.trim().is_empty() {
        user += refs_ctx;
    }
    if !record.trim().is_empty() {
        user += "\n## The record (to check numbers against)\n";
        user += record;
    }
    Prompt { system, user }
}

#[derive(Debug, Deserialize, Default, Clone)]
pub struct FollowUp {
    #[serde(default)]
    pub kind: String,
    pub question: String,
    #[serde(default)]
    pub options: Vec<String>,
}

#[derive(Debug, Deserialize, Default, Clone)]
pub struct FillReply {
    #[serde(default)]
    pub points: Vec<String>,
    #[serde(default)]
    pub conclusion: String,
    #[serde(default)]
    pub reply: String,
    #[serde(default)]
    pub add_cites: Vec<String>,
    #[serde(default)]
    pub suggested_say: String,
    #[serde(default)]
    pub suggested_text: String,
    #[serde(default)]
    pub why: String,
    #[serde(default)]
    pub gap: bool,
    #[serde(default)]
    pub follow_up: Option<FollowUp>,
    #[serde(default)]
    pub writing_notes: Vec<crate::draft::notes::NoteUpdate>,
}

pub fn parse_fill(reply: &str) -> Result<FillReply, String> {
    json_in(reply)
}

/// The author's answer means no / not yet / it did not happen: recorded as said, never asked again.
pub fn is_negative(answer: &str) -> bool {
    let a = answer.trim().to_lowercase();
    let starts = ["沒有", "還沒", "沒做", "不是", "不用", "不需要", "無", "否", "不知道", "不確定", "no", "not yet", "none", "n/a", "nope"];
    starts.iter().any(|s| a.starts_with(s)) || ["還沒有", "沒有做", "沒發生", "沒有發生", "not yet", "did not happen", "didn't happen"].iter().any(|s| a.contains(s))
}

/// The fill-in lands: the paragraph found by id where it is now (moved meanwhile is fine;
/// removed = the points are dropped, the thread still closes); its points from this thread are
/// replaced, others stay. A follow-up only when the answer opened a real gap, never after a "no",
/// never a follow-up of a follow-up; it comes after the question shown now. Returns the follow-up's id.
pub fn apply_fill(sk: &mut Skeleton, thread: &str, r: FillReply, ids: &BTreeSet<String>) -> Option<String> {
    apply_fill_with_cites(sk, thread, r, ids, &BTreeSet::new())
}

/// Same as [`apply_fill`], also appending verified keys from `r.add_cites` (checked against `known_cites`)
/// and recording any direct AI `r.reply` message on the thread.
pub fn apply_fill_with_cites(sk: &mut Skeleton, thread: &str, r: FillReply, ids: &BTreeSet<String>, known_cites: &BTreeSet<String>) -> Option<String> {
    let t = sk.thread(thread)?.clone();
    let answer: String = t.messages.iter().filter(|m| m.who == "me").map(|m| m.text.clone()).collect::<Vec<_>>().join("\n");
    let negative = is_negative(&answer);
    let target = if sk.orphaned.contains(&t.id) {
        None
    } else if sk.para(&t.anchor).is_some() {
        Some(t.anchor.clone())
    } else {
        sk.block(&t.anchor).and_then(|b| b.paras.first()).map(|p| p.id.clone())
    };
    sk.orphaned.retain(|o| o != thread);
    let mut points: Vec<String> = r.points.into_iter().map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).collect();
    let reply_text = r.reply.trim().to_string();
    let conclusion = if !r.conclusion.trim().is_empty() {
        r.conclusion.trim().to_string()
    } else if !reply_text.is_empty() {
        reply_text.lines().next().unwrap_or("").trim().to_string()
    } else {
        answer.lines().next().unwrap_or("").trim().to_string()
    };
    if points.is_empty() && negative && reply_text.is_empty() {
        points.push(conclusion.clone());
    }
    let mut proposed_changes: Vec<Change> = vec![];
    if let Some(p) = target.as_deref().and_then(|id| sk.para_mut(id)) {
        p.points.retain(|x| x.from.as_deref() != Some(thread));
        let grew = !points.is_empty();
        p.points.extend(points.into_iter().map(|text| Point { text, from: Some(thread.to_string()), ..Default::default() }));
        for k in r.add_cites {
            let k = k.trim().to_string();
            if known_cites.contains(&k) && !p.cites.contains(&k) {
                p.cites.push(k);
            }
        }
        let why = if r.why.trim().is_empty() { "依反白建議修改".to_string() } else { r.why.trim().to_string() };
        if !r.suggested_say.trim().is_empty() && r.suggested_say.trim() != p.say.trim() {
            proposed_changes.push(Change {
                id: format!("c{}", proposed_changes.len() + 1),
                target: p.id.clone(),
                field: "say".into(),
                before: p.say.clone(),
                after: r.suggested_say.trim().to_string(),
                why: why.clone(),
                state: "proposed".into(),
            });
        }
        if !r.suggested_text.trim().is_empty() && !p.text.trim().is_empty() && r.suggested_text.trim() != p.text.trim() {
            proposed_changes.push(Change {
                id: format!("c{}", proposed_changes.len() + 1),
                target: p.id.clone(),
                field: "text".into(),
                before: p.text.clone(),
                after: r.suggested_text.trim().to_string(),
                why,
                state: "proposed".into(),
            });
        }
        // the text was written before this answer: say so on the paragraph until it is written again
        if grew && !p.text.trim().is_empty() && !p.problems.iter().any(|x| x == STALE_TEXT) {
            p.problems.push(STALE_TEXT.into());
        }
        if p.busy.as_deref() == Some("fill") {
            p.busy = None;
        }
        p.settle_state();
    }
    if let Some(x) = sk.thread_mut(thread) {
        if !reply_text.is_empty() {
            x.messages.push(Msg { who: "ai".into(), text: reply_text });
        }
        if !proposed_changes.is_empty() {
            x.changes = proposed_changes;
        }
        x.status = "done".into();
        x.conclusion = conclusion;
    }
    let follow = r.follow_up.filter(|f| r.gap && !negative && !f.question.trim().is_empty() && !sk.follow_of.contains_key(thread) && target.is_some())?;
    let kind = if QUESTION_KINDS.contains(&f_kind(&follow)) { f_kind(&follow).to_string() } else { "missing".into() };
    let text = scrub(&follow.question, ids);
    if text.is_empty() || text == t.question {
        return None;
    }
    let opts: Vec<String> = follow.options.iter().map(|o| scrub(o, ids)).filter(|o| !o.is_empty()).take(3).collect();
    let new = Thread { id: String::new(), anchor: target.unwrap_or_default(), kind, status: "open".into(), question: text.clone(), options: options(opts), messages: vec![Msg { who: "ai".into(), text }], conclusion: String::new(), changes: vec![], verify: None };
    let id = sk.add_thread(new);
    // asked soon: after the question the page shows now (the first open one after the thread it
    // follows), never in its place
    if let (Some(from), Some(at)) = (sk.threads.iter().position(|x| x.id == thread), sk.threads.iter().position(|x| x.id == id)) {
        let t = sk.threads.remove(at);
        let shown = sk.threads.iter().enumerate().skip(from + 1).find(|(_, x)| x.status == "open" && !x.question.is_empty()).map(|(k, _)| k + 1);
        let to = shown.unwrap_or(sk.threads.len()).min(sk.threads.len());
        sk.threads.insert(to, t);
    }
    sk.follow_of.insert(id.clone(), thread.to_string());
    Some(id)
}

fn f_kind(f: &FollowUp) -> &str {
    f.kind.trim()
}

// ── 引文核查: verify whether a cited paper supports a claim ──

/// Detect whether an author's unasked note on a paragraph is asking to verify a citation
/// ("這篇有沒有提到…", "查一下這篇…", "這樣寫適不適合…", "是哪一篇…").
/// Returns `Some(target_ref_key)` (possibly `""` when no key matched yet) to route to verify.
pub fn detect_verify_intent(text: &str, matched_keys: &[String], para_cites: &[String]) -> Option<String> {
    let t = text.trim();
    if t.is_empty() {
        return None;
    }
    let low = t.to_lowercase();
    let ask_cues = [
        "有沒有提到", "有没有提到", "有沒有講", "有没有讲", "有沒有寫", "有没有写",
        "有沒有做", "有没有做", "有沒有說", "有没有说", "真的有", "是否有",
        "是哪一篇", "哪一篇", "幫我查", "帮我查", "幫我看", "帮我看", "查一下",
        "核查", "核對", "核对", "驗證", "验证", "確認這篇", "确认这篇",
        "適不適合", "适不适合", "合不合適", "合不合适", "這樣寫", "这样写",
        "支持這句", "支持这句", "支持這個", "支持这个", "支不支持",
        "does this paper", "did they", "verify", "check if", "which paper", "support this",
    ];
    let ref_cues = [
        "這篇", "这篇", "那篇", "論文", "论文", "文獻", "文献", "引用", "引文", "cite", "paper", "study", "reference",
    ];
    let has_ask = ask_cues.iter().any(|c| low.contains(c));
    let has_ref_mention = !matched_keys.is_empty() || ref_cues.iter().any(|c| low.contains(c));
    if !(has_ask && has_ref_mention) {
        return None;
    }
    if let Some(k) = matched_keys.first() {
        return Some(k.clone());
    }
    if para_cites.len() == 1 {
        return Some(para_cites[0].clone());
    }
    if let Some(k) = para_cites.first() {
        return Some(k.clone());
    }
    Some(String::new())
}

pub fn verify_schema() -> Value {
    let quote = json_object(&[("text", json_string()), ("page", json!({ "anyOf": [{ "type": "integer" }, { "type": "null" }] }))]);
    json_object(&[
        ("verdict", json_string()),
        ("summary", json_string()),
        ("conclusion", json_string()),
        ("quotes", json_array(quote)),
        ("suggested_say", json_string()),
        ("suggested_text", json_string()),
        ("remove_cite", json!({ "type": "boolean" })),
        ("why", json_string()),
    ])
}

pub struct VerifyPromptInput<'a> {
    pub para_say: &'a str,
    pub para_points: &'a [String],
    pub para_text: &'a str,
    pub claim: &'a str,
    pub ref_bib: &'a str,
    pub source_label: &'a str,
    pub evidence: &'a str,
    pub has_full_text: bool,
}

pub fn verify_prompt(i: &VerifyPromptInput) -> Prompt {
    let system = format!(
        "You are a rigorous academic citation verifier. The author wants to check whether a specific cited paper \
actually supports a claim or sentence in their paper's skeleton, and whether their wording is appropriate.\n\
STRICT GROUNDING RULES:\n\
1. Base your judgment ONLY on the paper evidence provided below. NEVER rely on outside memory to claim the paper says something not present in the provided text.\n\
2. `verdict` MUST be one of:\n\
   - \"supported\": the provided evidence clearly states/supports the claim.\n\
   - \"partial\": the paper touches on a related point, but the author's wording overstates, narrows, or slightly shifts what the paper actually says.\n\
   - \"unsupported\": the full text was checked and does not support (or contradicts) the claim.\n\
   - \"insufficient\": only an abstract/summary was available (not full text) and it does not mention this specific detail, so you CANNOT confirm whether the body text mentions it.\n\
3. `summary`: 2 to 4 clear, direct sentences answering the author's question first: what this paper actually says on this point, and whether the author's current wording/citation is appropriate.\n\
4. `conclusion`: one concise line (<= 30 Chinese characters) for the collapsed margin card.\n\
5. `quotes`: 0 to 3 short verbatim English/original excerpts from the provided evidence that directly bear on the claim, with integer `page` when a page number (`[p.N]`) is present in the evidence, else null.\n\
6. If the wording should be adjusted, set `suggested_say` (a revised one-line `say` for the skeleton, only when the paragraph has no prose yet or its `say` itself is wrong; else \"\") or `suggested_text` (a revised replacement for the full paragraph prose, ONLY when `para_text` is non-empty and needs change; else \"\"). Set `remove_cite` = true ONLY when `verdict` is \"unsupported\" and the citation should be removed from this paragraph. Give a one-line `why` when proposing any change.\n\
{TW} {PLAIN} Reply with JSON only."
    );
    let mut user = format!("## Target reference\n{}\n\n## Evidence level checked\n{} (full_text={})\n", i.ref_bib.trim(), i.source_label.trim(), i.has_full_text);
    user += &format!("\n## Paragraph in skeleton\nSay: {}\n", i.para_say.trim());
    if !i.para_points.is_empty() {
        user += "Points:\n";
        for pt in i.para_points {
            user += &format!("- {pt}\n");
        }
    }
    if !i.para_text.trim().is_empty() {
        user += &format!("Prose:\n{}\n", i.para_text.trim());
    }
    if !i.claim.trim().is_empty() {
        user += &format!("\n## Author's question / claim to verify\n{}\n", i.claim.trim());
    }
    user += "\n## Retrieved evidence from the paper\n";
    if i.evidence.trim().is_empty() {
        user += "(No text available for this reference.)\n";
    } else {
        user += i.evidence.trim();
        user += "\n";
    }
    Prompt { system, user }
}

#[derive(Debug, Deserialize, Default, Clone)]
pub struct VerifyReply {
    #[serde(default)]
    pub verdict: String,
    #[serde(default)]
    pub summary: String,
    #[serde(default)]
    pub conclusion: String,
    #[serde(default)]
    pub quotes: Vec<VerifyQuote>,
    #[serde(default)]
    pub suggested_say: String,
    #[serde(default)]
    pub suggested_text: String,
    #[serde(default)]
    pub remove_cite: bool,
    #[serde(default)]
    pub why: String,
}

pub fn parse_verify(reply: &str) -> Result<VerifyReply, String> {
    json_in(reply)
}

/// Apply a citation verification result onto thread `thread_id`.
pub fn apply_verify(sk: &mut Skeleton, thread_id: &str, ref_key: &str, source_label: &str, r: VerifyReply) {
    let verdict = match r.verdict.trim().to_lowercase().as_str() {
        "supported" | "partial" | "unsupported" | "insufficient" => r.verdict.trim().to_lowercase(),
        _ => "insufficient".to_string(),
    };
    let anchor = sk.thread(thread_id).map(|t| t.anchor.clone()).unwrap_or_default();
    let para_snap = sk.para(&anchor).cloned();
    let mut changes: Vec<Change> = vec![];
    if let Some(p) = &para_snap {
        let why = if r.why.trim().is_empty() { "依引文核查結果調整".to_string() } else { r.why.trim().to_string() };
        if !r.suggested_say.trim().is_empty() && r.suggested_say.trim() != p.say.trim() {
            changes.push(Change {
                id: format!("c{}", changes.len() + 1),
                target: p.id.clone(),
                field: "say".into(),
                before: p.say.clone(),
                after: r.suggested_say.trim().to_string(),
                why: why.clone(),
                state: "proposed".into(),
            });
        }
        if !r.suggested_text.trim().is_empty() && !p.text.trim().is_empty() && r.suggested_text.trim() != p.text.trim() {
            changes.push(Change {
                id: format!("c{}", changes.len() + 1),
                target: p.id.clone(),
                field: "text".into(),
                before: p.text.clone(),
                after: r.suggested_text.trim().to_string(),
                why: why.clone(),
                state: "proposed".into(),
            });
        }
        if r.remove_cite && !ref_key.is_empty() && p.cites.iter().any(|k| k == ref_key) {
            let after_cites: Vec<String> = p.cites.iter().filter(|k| k.as_str() != ref_key).cloned().collect();
            changes.push(Change {
                id: format!("c{}", changes.len() + 1),
                target: p.id.clone(),
                field: "cites".into(),
                before: serde_json::to_string(&p.cites).unwrap_or_default(),
                after: serde_json::to_string(&after_cites).unwrap_or_default(),
                why: format!("移除不支持此論點的引用 {ref_key}"),
                state: "proposed".into(),
            });
        }
    }
    if let Some(p) = sk.para_mut(&anchor) {
        if p.busy.as_deref() == Some("verify") || p.busy.as_deref() == Some("fill") {
            p.busy = None;
        }
    }
    let quotes: Vec<VerifyQuote> = r.quotes.into_iter().filter(|q| !q.text.trim().is_empty()).take(3).collect();
    let verdict_zh = match verdict.as_str() {
        "supported" => "支持",
        "partial" => "部分支持",
        "unsupported" => "未提及／不支持",
        _ => "資料不足",
    };
    let conclusion = if !r.conclusion.trim().is_empty() {
        r.conclusion.trim().to_string()
    } else {
        format!("{verdict_zh}（{source_label}）")
    };
    if let Some(t) = sk.thread_mut(thread_id) {
        if !r.summary.trim().is_empty() {
            t.messages.push(Msg { who: "ai".into(), text: r.summary.trim().to_string() });
        }
        t.verify = Some(VerifyInfo {
            ref_key: ref_key.to_string(),
            verdict,
            source_label: source_label.to_string(),
            quotes,
        });
        t.changes = changes;
        t.conclusion = conclusion;
        t.status = "done".into();
    }
}

// ── 文字: one paragraph at a time ─────────────────────────

/// A skeleton paragraph in the shape the section-draft machinery takes
/// ([`crate::draft::prompts::compose_extra`] and the phrase bank): `say` as what it says, the
/// points as its lines.
pub fn outline_para(p: &Para) -> crate::draft::session::OutlinePara {
    crate::draft::session::OutlinePara {
        id: p.id.clone(),
        kind: p.kind.clone(),
        plan: String::new(),
        zh: p.say.clone(),
        en: p.points.iter().map(|x| x.text.clone()).collect(),
        sources: p.sources.clone(),
        cites: p.cites.clone(),
        pending: p.pending.clone(),
        floats: p.floats.clone(),
        keywords: p.keywords.clone(),
    }
}

/// Numbers are not punctuation: without saying so, "only periods and commas" turns a sign into
/// "minus" and % into "percent".
pub const NUMBER_RULE: &str = "Numbers: signs, percent signs and intervals are numbers, not punctuation, also under the punctuation rule. \
Write $-0.100$, 5.5\\%, 0.900 (95\\% CI 0.800 to 0.950). Every range and interval is written \"X to Y\", never with a dash. Never write \"minus\" or \"percent\" after or before a number. \
Fell, rose, dropped and lowered join two values of one model only, before and after, under the same condition; two models are compared with versus. \
A value the inputs give at two conditions (image resolution, threshold, data) is never written without its condition, and is compared with another value at the condition they share. \
Never add, pool or average counts the inputs give apart: samples may overlap. \
An undetermined result reads \"the direction of the difference between A and B could not be determined\", never \"difference direction\" or \"direction between\".\n\
Never delete the hyphen of an established compound (held-out, fine-tuned) to leave two words: keep it or say it another way.\n";
// Without it a Results paragraph opens with setup, recites numbers without analytical reading, and stacks nouns before the finding.
const RESULTS_RULE: &str = "In this Results paragraph: open with the finding and deciding numbers (1 to 2 sentences), then spend roughly half the paragraph on analytical reading (what the contrast and interval establish, qualify, or leave undetermined; give a cause ONLY when a reason is provided in the inputs). Never stack three or more nouns before a head noun.\n";

/// What the paragraph prompt adds for a skeleton paragraph: its block's purpose, its one line,
/// and the links to the paragraphs around it, so the transitions are written.
pub fn write_more(sk: &Skeleton, id: &str) -> String {
    let (Some(p), Some(b)) = (sk.para(id), sk.block_of(id)) else { return String::new() };
    let (prev, next) = sk.writing_neighbours(id);
    let mut x = format!("\nThis paragraph belongs to a frame of paragraphs \"{}\" whose purpose is: {}\nThis paragraph's one job: {}\n", b.title, b.purpose, p.say);
    if !p.floats.is_empty() {
        let mut refs = Vec::new();
        for lab in &p.floats {
            if let Some(inv) = sk.inventory.iter().find(|i| i.keep && i.label == *lab) {
                let prefix = if inv.kind == "table" { "Table" } else { "Fig." };
                refs.push(format!("{prefix}~\\ref{{{lab}}} ({})", inv.title));
            } else {
                let prefix = if lab.starts_with("tab:") { "Table" } else { "Fig." };
                refs.push(format!("{prefix}~\\ref{{{lab}}}"));
            }
        }
        if !refs.is_empty() {
            x += &format!("Planned visual items anchored to this paragraph (cite them naturally in prose): {}\n", refs.join("; "));
        }
    }
    if prev.is_some() && !p.link_prev.trim().is_empty() {
        x += &format!("How it follows the paragraph before (link through what this paragraph says, in its first sentence; never a sentence that only announces, sums up or points ahead): {}\n", p.link_prev);
    }
    if next.is_some() && !p.link_next.trim().is_empty() {
        x += &format!("What it hands to the next paragraph (vary transition phrasing naturally across consecutive paragraphs): {}\n", p.link_next);
    }
    if let Some(n) = next.and_then(|n| sk.para(&n)) {
        x += &format!("The next paragraph will say (do not say it here): {}\n", n.say);
    }
    // Feed author's confirmed conflict/choice decisions anchored to this paragraph directly to the writer
    let decisions: Vec<&str> = sk
        .threads
        .iter()
        .filter(|t| {
            t.anchor == id
                && t.status == "done"
                && (t.conclusion.starts_with("衝突拍板") || t.conclusion.starts_with("作者決定"))
        })
        .map(|t| t.conclusion.as_str())
        .collect();
    if !decisions.is_empty() {
        x += "Mandatory author conflict/stance decisions for this paragraph (follow strictly, never contradict or revert them):\n";
        for d in &decisions {
            x += &format!("- {d}\n");
        }
    }
    // Preserve unrelated facts when rewriting an existing paragraph (especially `.tex`-imported paragraphs with few/no steps)
    if !p.text.trim().is_empty() && (p.points.is_empty() || !decisions.is_empty()) {
        x += &format!(
            "Existing paragraph prose to preserve and update cleanly (keep all unrelated facts, numbers, and citations intact; apply only the updated points and mandatory decisions):\n{}\n",
            p.text.trim()
        );
    }
    // Encourage faithful mathematical equations whenever the paragraph's points reference losses/objectives/formulas
    let pts_low = p.points.iter().map(|pt| pt.text.as_str()).collect::<Vec<_>>().join(" ").to_lowercase();
    if p.kind.to_lowercase().contains("method")
        && (pts_low.contains("loss") || pts_low.contains("objective") || pts_low.contains("equation") || pts_low.contains("formula") || pts_low.contains("數學") || pts_low.contains("損失") || pts_low.contains("公式"))
    {
        x += "Mathematical equations: when defining a loss, objective, or core mathematical formulation documented in the notes, write the exact LaTeX equation (inline $...$ or display \\begin{equation}...\\end{equation}) using the exact symbols from the notes; never claim equations are presented without writing them.\n";
    }
    x += NUMBER_RULE;
    if sk.section_of(id).is_some_and(|s| s.role == "results") {
        x += RESULTS_RULE;
    }
    x
}

/// Words of six letters and more in a text (the "terms" two paragraphs may share).
fn terms(text: &str) -> BTreeSet<String> {
    crate::text::strip_latex(text).to_lowercase().split(|c: char| !c.is_alphanumeric()).filter(|w| w.chars().count() >= 6).map(str::to_string).collect()
}

/// After a block is written: paragraphs that share nothing with the one before (no source, no
/// float, no term) and have no link saying how they follow — the program's guess at a jump.
pub fn jump_candidates(sk: &Skeleton, block: &str) -> Vec<String> {
    let Some(b) = sk.block(block) else { return vec![] };
    let mut out = vec![];
    for p in &b.paras {
        let (Some(prev), _) = sk.neighbours(&p.id) else { continue };
        let Some(q) = sk.para(&prev) else { continue };
        if p.text.trim().is_empty() || q.text.trim().is_empty() || !p.link_prev.trim().is_empty() {
            continue;
        }
        let shared = p.sources.iter().any(|s| q.sources.contains(s)) || p.floats.iter().any(|f| q.floats.contains(f)) || !terms(&p.text).is_disjoint(&terms(&q.text));
        if !shared {
            out.push(p.id.clone());
        }
    }
    out
}

/// The repair task asked only why each candidate jumps and how to fix it.
pub fn jump_prompt(sk: &Skeleton, ids: &[String]) -> Prompt {
    let system = format!(
        "Some paragraphs of a paper seem not to follow from the paragraph before them. For each pair below say in `jumps` \
why the reader would feel a jump (`why`) and one concrete fix the author could make (`fix`); leave out a pair that does \
follow. Return `paras` and `blocks` as []. {TW} Reply with JSON only."
    );
    let mut user = String::new();
    for id in ids {
        let (Some(prev), _) = sk.neighbours(id) else { continue };
        let (Some(p), Some(q)) = (sk.para(id), sk.para(&prev)) else { continue };
        user += &format!("\n## {id}\nBefore ({}): {}\nThis ({}): {}\n", q.say, q.text, p.say, p.text);
    }
    Prompt { system, user }
}

/// Jumps from the repair task into the paragraphs asked about (others ignored).
pub fn apply_jumps(sk: &mut Skeleton, r: RepairReply, asked: &[String]) {
    for j in r.jumps {
        if asked.contains(&j.id) && !j.why.trim().is_empty() {
            if let Some(p) = sk.para_mut(&j.id) {
                p.jump = Some(Jump { why: j.why.trim().to_string(), fix: j.fix.trim().to_string() });
            }
        }
    }
}

/// Which paragraphs `/write { id }` writes: a paragraph id = that one (again, even with text);
/// a block, a section or `all` = only those without text (written or typed text stays as it is).
pub fn to_write(sk: &Skeleton, id: &str) -> Result<Vec<String>, String> {
    if sk.para(id).is_some() {
        return Ok(vec![id.to_string()]);
    }
    let empty = |p: &&Para| p.text.trim().is_empty();
    let ids: Vec<String> = if id == "all" {
        sk.paras().filter(empty).map(|p| p.id.clone()).collect()
    } else if let Some(b) = sk.block(id) {
        b.paras.iter().filter(empty).map(|p| p.id.clone()).collect()
    } else if let Some(s) = sk.sections.iter().find(|s| s.id == id) {
        s.blocks.iter().flat_map(|b| b.paras.iter()).filter(empty).map(|p| p.id.clone()).collect()
    } else {
        return Err("沒有這一段、框或章".into());
    };
    Ok(ids)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_planning_prompt_carries_every_rule() {
        let p = prompt(&Input::default());
        for rule in [
            "Intro background", "Intro origin", "Intro turn", "Intro design", "Intro aim", "Do not write an abstract here", "unsupported rationale as an open question",
            "Plan in this order", "first Results (the claims of rule 8", "then Discussion (what the results mean, what differs, limits of the method itself)", "Return the sections in PAPER order",
            "Each claim is said in full once, in its home section", "Never repeat the same baseline numbers across multiple Results paragraphs", "lead with the finding and plan concise analytical points", "NEVER dump every row/cell",
            "include the core mathematical equations", "NEVER put draft meta-notes", "Questions: only where the skeleton needs the author", "Do not invent results, numbers or citations",
            "each label cited once", "a workflow figure in Methods", "a comparison figure in Related Work when planned",
            "Results paragraphs follow claims", "One claim per paragraph", "describes its layout", "never has a Results paragraph", "stand as well without it", "never get a paragraph of their own", "also when it has its own table", "`left_out`", "sets `of`", "in `explains`", "all serve its one `say`", "data, reference standard, models, training, evaluation, statistics",
        ] {
            assert!(p.system.contains(rule), "{rule}");
        }
        assert!(!p.system.contains("one block per table or figure"));
        assert_eq!(schema()["properties"]["left_out"]["type"], "array");
    }

    #[test]
    fn a_question_links_to_the_design_and_result_by_id() {
        let mut sk = Skeleton::default();
        let reply = r#"{"sections":[
            {"title":"Results","role":"results","blocks":[{"key":"res","paras":[{"say":"差距未定"}]}]},
            {"title":"Introduction","role":"introduction","blocks":[{"key":"gap","of":"how","purpose":"辨認量測落差","paras":[{"say":"訊號是否一致","kind":"Intro turn"}]}]},
            {"title":"Methods","role":"methods","blocks":[{"key":"how","of":"res","paras":[{"say":"配對比較"}]}]}
        ],"questions":[]}"#;
        let planned = parse(reply, &Known::default(), &mut sk).unwrap();
        install(&mut sk, planned);
        let blocks: Vec<_> = sk.sections.iter().map(|s| &s.blocks[0]).collect();
        assert_eq!(blocks[0].paras[0].kind, "Intro turn");
        assert_eq!(blocks[0].purpose, "辨認量測落差");
        assert_eq!(blocks[0].of.as_ref(), Some(&blocks[1].id));
        assert_eq!(blocks[1].of.as_ref(), Some(&blocks[2].id));
        assert!(blocks[2].of.is_none());
    }

    #[test]
    fn what_the_planner_left_out_is_listed_for_the_author() {
        let mut sk = Skeleton::default();
        let reply = r#"{"sections":[{"title":"Results","role":"results","blocks":[{"paras":[{"say":"A 較準"}]}]}],"questions":[],"left_out":["種子間差異"]}"#;
        let planned = parse(reply, &Known::default(), &mut sk).unwrap();
        install(&mut sk, planned);
        assert!(sk.threads.iter().any(|t| t.status == "done" && t.conclusion.contains("種子間差異")));
    }

    #[test]
    fn unknown_ids_are_recorded_instead_of_silently_dropped() {
        let mut sk = Skeleton::default();
        let mut known = Known::default();
        known.sources.insert("E1".into());
        known.cites.insert("smith2020".into());
        known.labels.insert("fig:arch".into());
        let reply = r#"{"sections":[{"title":"Methods","role":"methods","blocks":[{"paras":[{
            "say":"模型架構",
            "sources":["E1","E99"],
            "cites":["smith2020","ghost2025"],
            "floats":["fig:arch","tab:missing"],
            "points":[{"text":"說明網路層數","sources":["E1","E404"],"floats":["fig:nope"]}]
        }]}]}],"questions":[],"left_out":[]}"#;
        let planned = parse(reply, &known, &mut sk).unwrap();
        let p = &planned.sections[0].blocks[0].paras[0];
        assert_eq!(p.sources, vec!["E1"]);
        assert_eq!(p.cites, vec!["smith2020"]);
        assert_eq!(p.floats, vec!["fig:arch"]);
        for bad in ["E99", "ghost2025", "tab:missing", "E404", "fig:nope"] {
            assert!(planned.dropped_ids.contains(&bad.to_string()), "expected {bad} in {:?}", planned.dropped_ids);
        }
    }

    #[test]
    fn qualitative_case_figure_is_moved_out_of_methods_and_after_quantitative_results() {
        let mut sk = Skeleton {
            inventory: vec![
                Inv { label: "tab:main".into(), kind: "table".into(), title: "Main AUROC".into(), keep: true, motive: "main_value".into(), tool: "table".into(), ..Default::default() },
                Inv { label: "fig:subgroups".into(), kind: "figure".into(), title: "Subgroups".into(), keep: true, motive: "comparison".into(), tool: "plot".into(), ..Default::default() },
                Inv { label: "fig:gradcam".into(), kind: "figure".into(), title: "Grad-CAM".into(), keep: true, motive: "qualitative".into(), tool: "image".into(), pending: true, ..Default::default() },
            ],
            ..Default::default()
        };
        // Verify inventory block surfaces purposes cleanly.
        let inv_txt = super::inventory::block(&sk);
        assert!(inv_txt.contains("tab:main Main AUROC (purpose: main_value)"), "{inv_txt}");
        assert!(inv_txt.contains("fig:gradcam Grad-CAM (purpose: qualitative)"), "{inv_txt}");

        let known = Known {
            labels: ["tab:main", "fig:subgroups", "fig:gradcam"].into_iter().map(String::from).collect(),
            ..Default::default()
        };
        // Even if the planner mistakenly cites fig:gradcam in Methods, install() MUST relocate it to the END of Results!
        let reply = r#"{"sections":[
            {"role":"methods","title":"Methods","blocks":[{"paras":[{"say":"Sampling","floats":["fig:gradcam"]}]}]},
            {"role":"results","title":"Results","blocks":[{"paras":[
                {"say":"Primary","floats":["tab:main"]},
                {"say":"Subgroups","floats":["fig:subgroups"]},
                {"say":"Qualitative summary"}
            ]}]}
        ]}"#;
        let planned = parse(reply, &known, &mut sk).unwrap();
        install(&mut sk, planned);
        assert!(sk.sections[0].blocks[0].paras[0].floats.is_empty(), "Methods MUST NOT hold qualitative case figure");
        let r_paras = &sk.sections[1].blocks[0].paras;
        assert_eq!(r_paras[0].floats, vec!["tab:main"]);
        assert_eq!(r_paras[1].floats, vec!["fig:subgroups"]);
        assert_eq!(r_paras[2].floats, vec!["fig:gradcam"], "qualitative case figure MUST follow all quantitative Results");

        // Also test when qualitative figure is mistakenly put in Results para 0 BEFORE tab:main & fig:subgroups:
        let reply_early = r#"{"sections":[
            {"role":"results","title":"Results","blocks":[{"paras":[
                {"say":"Early qual","floats":["fig:gradcam"]},
                {"say":"Primary","floats":["tab:main"]},
                {"say":"Subgroups","floats":["fig:subgroups"]}
            ]}]}
        ]}"#;
        let planned2 = parse(reply_early, &known, &mut sk).unwrap();
        install(&mut sk, planned2);
        let r2 = &sk.sections[0].blocks[0].paras;
        assert!(r2[0].floats.is_empty(), "qualitative figure MUST NOT stay before quantitative floats");
        assert_eq!(r2[2].floats, vec!["fig:subgroups", "fig:gradcam"]);

        // Unassigned qualitative figure MUST land at the LAST Results paragraph (never para 0!), while Discussion placement stays intact:
        let reply_disc = r#"{"sections":[
            {"role":"results","title":"Results","blocks":[{"paras":[{"say":"Primary","floats":["tab:main"]},{"say":"Secondary"}]}]},
            {"role":"discussion","title":"Discussion","blocks":[{"paras":[{"say":"Case review","floats":["fig:gradcam"]}]}]}
        ]}"#;
        let planned3 = parse(reply_disc, &known, &mut sk).unwrap();
        install(&mut sk, planned3);
        assert_eq!(sk.sections[1].blocks[0].paras[0].floats, vec!["fig:gradcam"], "explicit Discussion placement stays intact");
    }
}
