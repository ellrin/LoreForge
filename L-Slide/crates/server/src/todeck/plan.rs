//! `outline`'s prompt and schema, and the cleaning of the model's plan (ids the material
//! has, typed references dropped, cover first and thanks last).

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::source::Material;

/// Page roles of a paper report, in the author's order (design §7.1).
pub const ROLES: [&str; 13] = ["cover", "background", "challenge", "overview", "method", "loss", "training", "results", "ablation", "visual", "opinion", "takeaway", "thanks"];

/// Additional page roles for general layout-driven presentations (media folders).
pub const FOLDER_ROLES: [&str; 8] = ["cover", "divider", "hero", "showcase", "cards", "content", "takeaway", "thanks"];

pub fn valid_role(role: &str, folder: bool) -> bool {
    ROLES.contains(&role) || (folder && FOLDER_ROLES.contains(&role))
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PlanSlide {
    pub role: String,
    pub title: String,
    pub bullets: Vec<String>,
    pub figure: String,
    pub table: String,
    pub equations: Vec<String>,
    pub takeaway: String,
    pub steps: Vec<String>,
    pub module: u32,
    pub kv: Vec<Vec<String>>,
    /// The table row to emphasise: the text of its first cell (the proposed method's row).
    pub key_row: String,
    /// A chain the program draws as a flow diagram (lore-flow): the boxes' labels in order —
    /// steps, a before → now timeline, issue → solution.
    pub flow: Vec<String>,
    /// A rich multi-node / multi-panel flowchart in lore-flow DSL (`fig ... / panel ... / end`).
    /// Rendered as native vector shapes when present, giving real architecture & workflow diagrams.
    pub diagram: String,
    /// Structured 2–4 pillar cards: each item is `[heading, detail]`, rendered side-by-side.
    /// Ideal for challenges, constraints, scenarios (A/B/C), or parallel highlights.
    pub cards: Vec<Vec<String>>,
    /// Structured two-column comparison: `[ [left_title, pt1, ...], [right_title, pt1, ...] ]`.
    /// Ideal for old vs. new plan, baseline vs. proposed, normal vs. abnormal cohorts.
    pub compare: Vec<Vec<String>>,
    /// No picture of the paper fits this slide: which picture the presenter should put there
    /// (one short line). The build leaves an empty picture slot with it.
    pub suggest: String,
    /// The part of the main figure this slide is about (1-based, one of the parts a model
    /// confirmed, `figparts.rs`; 0 = none): the build shows that part cropped from the figure
    /// beside the lines. Not on a walk-through slide, which shows the whole figure.
    pub part: u32,
    /// On the training slide: the parts of the main figure that are trained (1-based, confirmed
    /// parts): the whole figure with those clear and the rest faint.
    pub trained: Vec<u32>,
    /// For each of `equations`, in order: the bullet (1-based) that explains it, 0 = none.
    /// The build sets each equation with its line.
    pub explains: Vec<u32>,
    pub cites: Vec<String>,
    pub notes: String,
    /// Chosen arrangement id from the catalog (e.g. `"04-hero-media"`). Empty for legacy paper plans.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub layout: String,
    /// The ONE visual focal point of this slide, decided before choosing `layout`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub focal: String,
    /// Optional short subtitle or media caption (used on dividers, covers, or hero media).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub caption: String,
}

impl PlanSlide {
    /// The bullet (0-based) that explains equation `i`, when the pairing is usable: a bullet
    /// of this slide, explaining this equation only.
    pub fn explained_by(&self, i: usize) -> Option<usize> {
        let b = *self.explains.get(i)? as usize;
        let once = self.explains.iter().take(self.equations.len()).filter(|x| **x as usize == b).count() == 1;
        (b >= 1 && b <= self.bullets.len() && i < self.equations.len() && once).then(|| b - 1)
    }

    /// Keep the equations `keep` accepts, each with its pairing.
    pub fn retain_equations(&mut self, keep: impl Fn(&str) -> bool) {
        let kept: Vec<bool> = self.equations.iter().map(|e| keep(e)).collect();
        let mut i = 0;
        self.explains.retain(|_| {
            i += 1;
            kept.get(i - 1).copied().unwrap_or(false)
        });
        let mut i = 0;
        self.equations.retain(|_| {
            i += 1;
            kept[i - 1]
        });
    }

    /// Keep the bullets `keep` accepts; the pairings follow their bullets (one whose bullet
    /// goes is unpaired).
    pub fn retain_bullets(&mut self, keep: impl Fn(&str) -> bool) {
        let kept: Vec<bool> = self.bullets.iter().map(|b| keep(b)).collect();
        if kept.iter().all(|k| *k) {
            return;
        }
        for x in &mut self.explains {
            let b = *x as usize;
            *x = if b >= 1 && b <= kept.len() && kept[b - 1] { kept[..b].iter().filter(|k| **k).count() as u32 } else { 0 };
        }
        let mut i = 0;
        self.bullets.retain(|_| {
            i += 1;
            kept[i - 1]
        });
    }

    /// After bullets or equations were cut from the end: no pairing past what is left.
    pub fn fix_explains(&mut self) {
        self.explains.truncate(self.equations.len());
        let n = self.bullets.len() as u32;
        self.explains.iter_mut().filter(|x| **x > n).for_each(|x| *x = 0);
    }

    /// The equations (0-based) that have bullets on the slide but no usable pairing.
    pub fn unpaired(&self) -> Vec<usize> {
        if self.bullets.is_empty() {
            return vec![];
        }
        (0..self.equations.len()).filter(|i| self.explained_by(*i).is_none()).collect()
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Plan {
    pub venue: String,
    pub keywords: Vec<String>,
    pub slides: Vec<PlanSlide>,
}

/// How many slides a deck of this length has: 短 5–10, 標準 10–15, 長 more than 15 (the
/// prompt asks for 16–24). Counted on the plan — cover and thanks included, the copies a
/// line-by-line reveal adds are not.
pub fn target_slides(length: &str) -> (usize, usize) {
    match length {
        "short" => (5, 10),
        "long" => (16, 24),
        _ => (10, 15),
    }
}

/// The limits a slide's text must keep so that every slide uses one size per role and
/// nothing is shrunk to fit (the build never shrinks; a plan over a limit is asked again,
/// then split or reported).
pub mod limit {
    pub const TITLE: usize = 48;
    pub const BULLETS: usize = 5;
    pub const BULLET: usize = 90;
    /// Next to a figure or a table.
    pub const BULLETS_VISUAL: usize = 3;
    pub const BULLET_VISUAL: usize = 80;
    pub const TAKEAWAY: usize = 100;
    pub const SUGGEST: usize = 90;
    /// A drawn chain: its boxes and the characters of one label.
    pub const FLOW: usize = 6;
    pub const FLOW_LABEL: usize = 34;
    pub const STEPS: usize = 6;
    pub const STEP: usize = 60;
    pub const KV: usize = 8;
    pub const TAKE_HOME: usize = 5;
    /// Display equations on one slide, and the bullets beside them.
    pub const EQUATIONS: usize = 2;
    pub const BULLETS_EQ: usize = 3;
    /// A walk-through slide of the main figure: its lines appear one by one over the faint side.
    pub const WALK_LINES: usize = 4;
    pub const WALK_LINE: usize = 60;
}

/// A slide that walks through one part of the main figure (`build.rs`).
/// Does the slide show something besides text: a figure, a table, key-value rows, an equation,
/// a diagram, cards, a two-column comparison, or a flow/timeline?
pub fn has_visual(s: &PlanSlide) -> bool {
    !s.figure.is_empty()
        || !s.table.is_empty()
        || !s.kv.is_empty()
        || !s.equations.is_empty()
        || !s.diagram.trim().is_empty()
        || s.cards.len() >= 2
        || s.compare.len() == 2
        || s.flow.len() >= 2
        || s.part >= 1
        || !s.trained.is_empty()
}

/// True when the source material looks like a research proposal, grant blueprint, or project plan
/// rather than a completed academic paper.
pub fn is_proposal(m: &Material) -> bool {
    let hay = format!(
        "{} {}",
        m.title.to_lowercase(),
        m.sections.iter().map(|(h, _)| h.to_lowercase()).collect::<Vec<_>>().join(" ")
    );
    const KEYS: [&str; 11] = [
        "計畫", "藍圖", "提案", "國科會", "企劃", "分階段", "階段性成果", "proposal", "grant",
        "blueprint", "roadmap",
    ];
    KEYS.iter().any(|k| hay.contains(k))
}

/// Only these may be text alone: every other slide argues from something it shows (the
/// author, 2026-11-20: a page of bullets reads as undigested).
pub fn text_only_ok(role: &str) -> bool {
    matches!(role, "cover" | "thanks" | "takeaway" | "divider")
}

pub fn is_walk(s: &PlanSlide) -> bool {
    s.role == "method" && s.module >= 1 && !s.figure.is_empty()
}

fn chars(s: &str) -> usize {
    // inline math counts as its rendered length, roughly half the source
    let mut n = 0usize;
    for (i, part) in s.split('$').enumerate() {
        let c = part.chars().count();
        n += if i % 2 == 1 { c.div_ceil(2) } else { c };
    }
    n
}

/// What of `p` breaks the limits or the length, one English line each (for the corrective
/// request; empty = the plan is fine). Slides are named by their 1-based position.
pub fn check_plan(p: &Plan, length: &str) -> Vec<String> {
    let (lo, hi) = target_slides(length);
    let mut out = vec![];
    let n = p.slides.len();
    if n < lo || n > hi {
        out.push(format!("The plan has {n} slides; it must have between {lo} and {hi} (cover and thanks included)."));
    }
    let mut seen: BTreeSet<String> = BTreeSet::new();
    for (i, s) in p.slides.iter().enumerate() {
        let at = format!("Slide {} (\"{}\")", i + 1, clip(&s.title, 40));
        if !text_only_ok(&s.role) && !seen.insert(s.title.trim().to_lowercase()) {
            out.push(format!("{at}: another slide already has this title. Each title says what its own slide tells."));
        }
        if !matches!(s.role.as_str(), "cover") && chars(&s.title) > limit::TITLE {
            out.push(format!("{at}: the title has {} characters, at most {}.", chars(&s.title), limit::TITLE));
        }
        let visual = !s.figure.is_empty()
            || !s.table.is_empty()
            || !s.kv.is_empty()
            || !s.suggest.is_empty()
            || !s.diagram.trim().is_empty()
            || !s.cards.is_empty()
            || !s.compare.is_empty()
            || !s.flow.is_empty()
            || s.part >= 1
            || !s.trained.is_empty();
        if !text_only_ok(&s.role) {
            if !has_visual(s) && s.suggest.trim().is_empty() {
                out.push(format!("{at}: it shows nothing but text. Give it a figure, table or equation id it argues from, or `suggest` = which picture the presenter should put there."));
            }
            if s.takeaway.trim().is_empty() && needs_takeaway(&s.role) {
                out.push(format!("{at}: it has no takeaway. A results or ablation slide ends in the one conclusion its lines lead to."));
            }
        }
        for b in s.bullets.iter().chain(&s.steps).chain(std::iter::once(&s.takeaway)).filter(|b| reads_symbols(b)) {
            out.push(format!("{at}: the line \"{}\" only reads the symbols again. Leave it off the slide and say what the symbols mean in the notes.", clip(b, 40)));
        }
        if !text_only_ok(&s.role) && !s.notes.trim().is_empty() && !notes_shape_ok(&s.notes) {
            out.push(format!("{at}: the notes must be one opening sentence (at most one comma) saying what the slide covers, then a numbered list, one item per line (\"1. …\")."));
        }
        if needs_reading_notes(s) && s.notes.trim().is_empty() {
            out.push(format!("{at}: it shows a table or a chart but has no notes. The notes say what each row is, or how to read the chart, then one conclusion per panel."));
        }
        if s.flow.len() == 1 || s.flow.len() > limit::FLOW || s.flow.iter().any(|x| chars(x) > limit::FLOW_LABEL) {
            out.push(format!("{at}: `flow` is 2 to {} boxes of at most {} characters each.", limit::FLOW, limit::FLOW_LABEL));
        }
        if !s.diagram.trim().is_empty()
            && let Err(e) = lore_flow::dsl::parse(&s.diagram)
        {
            out.push(format!("{at}: `diagram` has invalid lore-flow DSL ({e}). Fix the syntax (fig name / panel id \"title\" dir=right / node: box \"label\" / a -> b / end) or clear `diagram`."));
        }
        if !s.cards.is_empty() && (s.cards.len() < 2 || s.cards.len() > 4 || s.cards.iter().any(|c| c.len() != 2 || c[0].trim().is_empty() || c[1].trim().is_empty())) {
            out.push(format!("{at}: `cards` must be 2 to 4 items, each a [heading, detail] pair."));
        }
        if !s.compare.is_empty() && (s.compare.len() != 2 || s.compare.iter().any(|col| col.len() < 2 || col.len() > 5)) {
            out.push(format!("{at}: `compare` must be 2 columns, each [header, point1, ...] (2 to 5 strings per column)."));
        }
        if chars(&s.suggest) > limit::SUGGEST {
            out.push(format!("{at}: `suggest` has {} characters, at most {}.", chars(&s.suggest), limit::SUGGEST));
        }
        let (nb, nc) = if s.role == "takeaway" { (limit::TAKE_HOME, limit::BULLET) } else if is_walk(s) { (limit::WALK_LINES, limit::WALK_LINE) } else if visual { (limit::BULLETS_VISUAL, limit::BULLET_VISUAL) } else { (limit::BULLETS, limit::BULLET) };
        if s.bullets.len() > nb {
            out.push(format!("{at}: {} bullets, at most {nb}{}; cut or move some to another slide.", s.bullets.len(), if is_walk(s) { " on a walk-through slide" } else if visual { " next to a figure or table" } else { "" }));
        }
        if s.equations.len() > limit::EQUATIONS || (!s.equations.is_empty() && s.bullets.len() > limit::BULLETS_EQ) {
            out.push(format!("{at}: {} equations with {} bullets; at most {} equations and {} bullets on one slide — make a second slide.", s.equations.len(), s.bullets.len(), limit::EQUATIONS, limit::BULLETS_EQ));
        }
        if !s.unpaired().is_empty() {
            out.push(format!("{at}: `explains` must name, for each equation in order, the number (1-based) of the bullet that explains it, each bullet for one equation only; it has {:?} for {} equations and {} bullets.", s.explains, s.equations.len(), s.bullets.len()));
        }
        if !s.trained.is_empty() && !s.kv.is_empty() {
            out.push(format!("{at}: a training slide with `trained` shows the figure, so it carries no kv rows; put the settings on a second training slide."));
        }
        if is_walk(s) && !s.equations.is_empty() {
            out.push(format!("{at}: a walk-through slide carries no equations; move them to a method slide with module 0 or to the loss slide."));
        }
        for b in s.bullets.iter().filter(|b| chars(b) > nc) {
            out.push(format!("{at}: the bullet \"{}\" has {} characters, at most {nc}; shorten it.", clip(b, 30), chars(b)));
        }
        if chars(&s.takeaway) > limit::TAKEAWAY {
            out.push(format!("{at}: the takeaway has {} characters, at most {}.", chars(&s.takeaway), limit::TAKEAWAY));
        }
        if s.steps.len() > limit::STEPS || s.steps.iter().any(|x| chars(x) > limit::STEP) {
            out.push(format!("{at}: at most {} steps of at most {} characters.", limit::STEPS, limit::STEP));
        }
        if s.kv.len() > limit::KV {
            out.push(format!("{at}: {} key-value rows, at most {}.", s.kv.len(), limit::KV));
        }
    }
    out
}

/// What is still over a limit after the corrective request, handled without shrinking:
/// bullets over the count move to a second slide of the same role right after (same title);
/// anything else over a limit is left as written and reported. Returns the report lines
/// (繁中) for the job's warnings.
pub fn enforce_limits(p: &mut Plan) -> Vec<String> {
    let mut notes = vec![];
    let mut out: Vec<PlanSlide> = vec![];
    for s in std::mem::take(&mut p.slides) {
        let visual = !s.figure.is_empty() || !s.table.is_empty() || !s.kv.is_empty() || !s.suggest.is_empty() || !text_only_ok(&s.role);
        // the trained parts take the figure's room: the settings table goes to a slide of its own
        let mut s = s;
        let mut settings = None;
        if !s.trained.is_empty() && !s.kv.is_empty() {
            notes.push(format!("「{}」同時有訓練的段落與設定表，一頁放不下：設定表拆到下一頁", clip(&s.title, 30)));
            settings = Some(PlanSlide { role: s.role.clone(), title: format!("{} (2)", s.title), kv: std::mem::take(&mut s.kv), ..Default::default() });
        }
        if !text_only_ok(&s.role) && !has_visual(&s) && s.suggest.trim().is_empty() {
            notes.push(format!("「{}」沒有圖表可以對應，留了一個空的圖框，請放一張圖", clip(&s.title, 30)));
        }
        if s.takeaway.trim().is_empty() && needs_takeaway(&s.role) {
            notes.push(format!("「{}」沒有結論句", clip(&s.title, 30)));
        }
        if s.bullets.iter().chain(&s.steps).chain(std::iter::once(&s.takeaway)).any(|b| reads_symbols(b)) {
            notes.push(format!("「{}」有一行只是在念符號（where … denotes），請移到講者備註", clip(&s.title, 30)));
        }
        if !text_only_ok(&s.role) && !s.notes.trim().is_empty() && !notes_shape_ok(&s.notes) {
            notes.push(format!("「{}」的講者備註不是「一句開場＋編號條列」", clip(&s.title, 30)));
        }
        if needs_reading_notes(&s) && s.notes.trim().is_empty() {
            notes.push(format!("「{}」有表或圖表，但講者備註沒有說明每一列或怎麼看", clip(&s.title, 30)));
        }
        let nb = if s.role == "takeaway" { limit::TAKE_HOME } else if is_walk(&s) { limit::WALK_LINES } else if visual || !s.equations.is_empty() { limit::BULLETS_VISUAL.min(limit::BULLETS_EQ) } else { limit::BULLETS };
        let nc = if s.role == "takeaway" { limit::BULLET } else if is_walk(&s) { limit::WALK_LINE } else if visual { limit::BULLET_VISUAL } else { limit::BULLET };
        let long = s.bullets.iter().filter(|b| chars(b) > nc).count();
        if long > 0 {
            notes.push(format!("「{}」有 {long} 行超過 {nc} 字，沒有縮字，請自行刪短", clip(&s.title, 30)));
        }
        if chars(&s.title) > limit::TITLE && s.role != "cover" {
            notes.push(format!("標題「{}」超過 {} 字，可能換行", clip(&s.title, 30), limit::TITLE));
        }
        let many_eq = s.equations.len() > limit::EQUATIONS;
        if (s.bullets.len() > nb || many_eq) && !matches!(s.role.as_str(), "cover" | "thanks") {
            let mut first = s.clone();
            let rest: Vec<String> = first.bullets.split_off(nb.min(first.bullets.len()));
            let rest_eq: Vec<String> = first.equations.split_off(limit::EQUATIONS.min(first.equations.len()));
            // the pairings of what stays (a continuation slide's equations are unpaired: said at the build)
            first.fix_explains();
            notes.push(format!("「{}」有 {} 行{}，一頁放不下：拆成兩頁", clip(&s.title, 30), s.bullets.len(), if s.equations.is_empty() { String::new() } else { format!("與 {} 條方程式", s.equations.len()) }));
            // a walk-through slide's second half stays on the same part of the figure
            first.takeaway = String::new();
            out.push(first);
            // as many more slides as the lines need; the last one carries the conclusion
            let mut rest = rest;
            let mut rest_eq = rest_eq;
            loop {
                let later: Vec<String> = rest.split_off(nb.min(rest.len()));
                let later_eq: Vec<String> = rest_eq.split_off(limit::EQUATIONS.min(rest_eq.len()));
                let last = later.is_empty() && later_eq.is_empty();
                out.push(PlanSlide {
                    role: s.role.clone(),
                    title: format!("{} ({})", s.title, out.iter().filter(|o: &&PlanSlide| o.title == s.title || o.title.starts_with(&format!("{} (", s.title))).count() + 1),
                    bullets: std::mem::replace(&mut rest, later),
                    equations: std::mem::replace(&mut rest_eq, later_eq),
                    figure: if is_walk(&s) { s.figure.clone() } else { String::new() },
                    module: if is_walk(&s) { s.module } else { 0 },
                    part: s.part,
                    suggest: s.suggest.clone(),
                    takeaway: if last { s.takeaway.clone() } else { String::new() },
                    ..Default::default()
                });
                if last {
                    break;
                }
            }
        } else {
            out.push(s);
        }
        out.extend(settings);
    }
    p.slides = out;
    notes
}

/// The parts a slide may crop or mark: the main figure's, when a model looked at the figure
/// and cut it (an equal split is a guessed box, never cropped).
fn confirmed(parts: Option<&super::figparts::FigureParts>) -> usize {
    parts.filter(|p| p.walk() && p.by == "model").map_or(0, |p| p.parts.len())
}

/// What `part` and `trained` name that the main figure's confirmed parts do not have, one
/// English line each (for the corrective request, like [`check_plan`]).
pub fn part_problems(p: &Plan, parts: Option<&super::figparts::FigureParts>) -> Vec<String> {
    let n = confirmed(parts);
    let mut out = vec![];
    for (i, s) in p.slides.iter().enumerate() {
        let at = format!("Slide {} (\"{}\")", i + 1, clip(&s.title, 40));
        if s.part as usize > n {
            out.push(format!("{at}: part = {} but the main figure has {n} parts; use one of them or part = 0.", s.part));
        }
        if s.part >= 1 && !s.figure.is_empty() {
            out.push(format!("{at}: a slide with `part` shows that part of the main figure; leave figure = \"\"."));
        }
        if s.trained.iter().any(|t| *t as usize > n) {
            out.push(format!("{at}: trained = {:?} but the main figure has {n} parts.", s.trained));
        }
    }
    out
}

/// `part` and `trained` against the parts the build will get: what names no confirmed part
/// is taken off (the slide keeps its usual layout) with one report line each (繁中), never
/// silently. `recut`: the figure was cut again after the plan was written (方法拆幾個模組 or
/// another main figure), so the plan's numbers no longer name the parts it meant.
pub fn settle_parts(p: &mut Plan, parts: Option<&super::figparts::FigureParts>, recut: bool) -> Vec<String> {
    let n = confirmed(parts);
    let guessed = parts.is_some_and(|x| x.walk() && x.by != "model");
    let mut notes = vec![];
    let any_trained = p.slides.iter().any(|x| x.role == "training" && !x.trained.is_empty());
    let mut asked = false;
    for s in &mut p.slides {
        let title = clip(&s.title, 30);
        let why = |k: u32| {
            if recut {
                "架構圖重新分段了，原本指定的段落不再對得上".to_string()
            } else if guessed {
                "架構圖是平均切的，不是模型確認的範圍".to_string()
            } else if n == 0 {
                "架構圖沒有分段".to_string()
            } else {
                format!("架構圖沒有第 {k} 段（共 {n} 段）")
            }
        };
        if s.part >= 1 {
            if !s.figure.is_empty() {
                notes.push(format!("「{title}」已經有自己的圖，沒有改放架構圖的第 {} 段", s.part));
                s.part = 0;
            } else if recut || s.part as usize > n {
                notes.push(format!("「{title}」：{}，這頁沒有放裁切的圖，照原本的版面", why(s.part)));
                s.part = 0;
            }
        }
        if s.role != "training" {
            continue;
        }
        if !s.trained.is_empty() {
            let bad = s.trained.iter().copied().find(|t| *t as usize > n);
            if recut || bad.is_some() {
                notes.push(format!("「{title}」：{}，沒有標出訓練的段落，照原本的版面", why(bad.unwrap_or(0))));
                s.trained.clear();
            } else if s.trained.len() >= n {
                notes.push(format!("「{title}」：架構圖的每一段都訓練，沒有可以標示的差別，照原本的版面"));
                s.trained.clear();
            } else if !s.figure.is_empty() || !s.table.is_empty() {
                notes.push(format!("「{title}」已經有自己的圖表，沒有標出訓練的段落"));
                s.trained.clear();
            }
        } else if n >= 2 && !any_trained && !asked {
            asked = true;
            notes.push(format!("「{title}」沒有指出訓練的是架構圖的哪一段，照原本的版面"));
        }
    }
    notes
}

pub fn schema() -> Value {
    let s = json!({ "type": "string" });
    let list = json!({ "type": "array", "items": { "type": "string" } });
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["venue", "keywords", "slides"],
        "properties": {
            "venue": s, "keywords": list,
            "slides": { "type": "array", "items": {
                "type": "object", "additionalProperties": false,
                "required": ["role", "title", "bullets"],
                "properties": {
                    "role": { "type": "string", "enum": ROLES },
                    "title": s, "bullets": list, "figure": s, "table": s, "equations": list,
                    "takeaway": s, "steps": list, "module": { "type": "integer" },
                    "kv": { "type": "array", "items": list }, "key_row": s, "flow": list, "diagram": s,
                    "cards": { "type": "array", "items": list }, "compare": { "type": "array", "items": list }, "suggest": s,
                    "part": { "type": "integer" }, "trained": { "type": "array", "items": { "type": "integer" } }, "explains": { "type": "array", "items": { "type": "integer" } },
                    "cites": list, "notes": s
                }
            } }
        }
    })
}

pub(crate) fn clip(s: &str, n: usize) -> String {
    if s.chars().count() <= n { s.to_string() } else { s.chars().take(n).collect::<String>() + "…" }
}

/// What the planner is told when the paper's pictures go along with the request.
/// The language of the speaker notes (備忘稿), which need not be the slides' language.
pub fn notes_rule(notes_lang: &str) -> String {
    let l = if notes_lang == "en" { "English" } else { "Traditional Chinese as used in Taiwan (technical and medical terms, model names and metrics stay in English)" };
    format!("\n- Write every `notes` in {l}, whatever the language of the slide text.")
}

/// How the speaker notes are written (any presenter's good practice; the presenter's own
/// sentence patterns come from the private notes guide, `crate::deckvoice::notes_guide`).
pub const NOTES_SHAPE: &str = "- notes: what the presenter says on this slide (speaker notes): the explanation the slide's few words leave out, never a reading of the slide. \
Shape: one opening sentence with at most one comma that says what this slide covers, then a numbered list, one item per line (\"1. …\", \"2. …\"), each item at most about four sentences. \
A definition goes in this order: which observed values it comes from, how they are split or combined in everyday words, only then the name of the quantity. \
Never use a term before it has been explained, and never explain jargon with more jargon. \
An overview slide's notes carry no numbers; a detail slide's may. A table slide's notes say what each row is (not every number); a chart slide's notes say how to read it \
(axes, lines, colours, bands), then one conclusion per panel. The meaning of the symbols on the slide is said here. \
When the slide answers why something is defined this way, the notes give the reason, not the formula again and not a summary of the paper.";

/// A slide line that only reads symbols again ("where $x$ denotes …"): its place is the notes.
pub fn reads_symbols(line: &str) -> bool {
    let re = regex::Regex::new(r"(?i)^\s*where\b.*\b(?:denotes?|represents?|stands? for|is the|are the)\b|^\s*其中.*(?:表示|代表)").unwrap();
    re.is_match(line)
}

/// Speaker notes in the asked shape: one opening line (no list mark, at most one comma outside
/// math), then numbered lines. Empty notes are not judged here.
pub fn notes_shape_ok(notes: &str) -> bool {
    let lines: Vec<&str> = notes.lines().map(str::trim).filter(|l| !l.is_empty()).collect();
    let Some(first) = lines.first() else { return true };
    let item = regex::Regex::new(r"^\(?\d{1,2}[.)、．]").unwrap();
    let plain: String = first.split('$').step_by(2).collect();
    let commas = plain.chars().filter(|c| matches!(c, ',' | '，')).count();
    !item.is_match(first) && commas <= 1 && lines.len() >= 2 && lines[1..].iter().all(|l| item.is_match(l))
}

/// A slide whose notes must explain what it shows: a table, or a figure on a results or
/// ablation slide (a chart).
fn needs_reading_notes(s: &PlanSlide) -> bool {
    !s.table.is_empty() || (!s.figure.is_empty() && matches!(s.role.as_str(), "results" | "ablation"))
}

/// Only these must carry a takeaway (the author, after a rehearsal: the key line is not
/// needed on every page).
fn needs_takeaway(role: &str) -> bool {
    matches!(role, "results" | "ablation")
}

pub const PICTURES_RULE: &str = "\n- The paper's figures (and the tables that are shown as pictures) are attached as images, in the order of the list at the end: \
look at each one before you decide where it goes, and put an analysis or descriptor figure on the slide that talks about what it shows.";

/// The pictures the planner looks at: every figure with a picture and every table that is
/// shown as a picture, as (id, kind, picture), at most 10.
pub fn pictures(m: &Material) -> Vec<(&str, &'static str, &super::source::Img)> {
    let figs = m.figures.iter().filter_map(|f| Some((f.id.as_str(), "figure", f.image.as_ref()?)));
    let tabs = m.tables.iter().filter(|t| t.grid.as_ref().is_none_or(|g| g.is_empty())).filter_map(|t| Some((t.id.as_str(), "table", t.image.as_ref()?)));
    figs.chain(tabs).take(10).collect()
}

pub fn prompt(m: &Material, length: &str, lang: &str, parts: Option<&super::figparts::FigureParts>) -> (String, String) {
    let (lo, hi) = target_slides(length);
    let language = if lang == "en" { "English" } else { "Traditional Chinese as used in Taiwan (keep technical terms, model names and metrics in English)" };
    let (lt, lb, lbc, lv, lvc, ltk, ls, _lf, _lfc) = (limit::TITLE, limit::BULLETS, limit::BULLET, limit::BULLETS_VISUAL, limit::BULLET_VISUAL, limit::TAKEAWAY, limit::SUGGEST, limit::FLOW, limit::FLOW_LABEL);
    // how the method is shown depends on what a model saw in the main figure (`figparts.rs`)
    let (wl, wc) = (limit::WALK_LINES, limit::WALK_LINE);
    let method = match parts.filter(|p| !p.figure.is_empty()) {
        Some(p) if p.walk() => {
            let list: Vec<String> = p.parts.iter().enumerate().map(|(i, x)| format!("{}. {}{}", i + 1, x.label, if x.about.is_empty() { String::new() } else { format!(" ({})", x.about) })).collect();
            format!(
                "- overview: the big picture — figure = \"{f}\", shown whole across the slide with its caption; bullets = [] (notes carry what the presenter says).\n\
- method, the walk-through: exactly {n} slides, one for each part of that figure, in this order: {parts}. For each: module = the part's number, figure = \"{f}\", \
2–{wl} bullets of at most {wc} characters that explain this part only (the part is shown clearly, the rest of the figure faint, and the bullets appear one by one beside it); equations = [].\n\
- method, details (optional, after the walk-through): module = 0, figure = \"\"; equations = ids of the method's equations, bullets explain them. \
When such a slide is about one part of that figure, part = the part's number: the program crops that part from the figure and sets it beside the bullets (never the whole figure small). \
Only these {n} parts exist; part = 0 when the slide is about no single part.\n\
- training, with this figure: trained = the numbers of the parts whose weights are trained (the program shows the figure with those parts clear and the rest faint, the bullets under it); \
[] only when the paper does not say. A training slide with trained has kv = []: put the settings on a second training slide.\n",
                f = p.figure,
                n = p.parts.len(),
                parts = list.join("; ")
            )
        }
        Some(p) => format!(
            "- overview: the big picture — figure = \"{f}\", shown whole across the slide with its caption; at most 2 short bullets.\n\
- method (1–3): module = 0 and figure = \"\" (the figure is shown once, on the overview); equations = ids of the method's equations; bullets explain the steps.\n",
            f = p.figure
        ),
        None => "- overview: the big picture — figure = the main architecture figure when the paper has one; at most 2 short bullets.\n\
- method (1–3): module = 0 and figure = \"\"; equations = ids of the method's equations; bullets explain the steps.\n"
            .to_string(),
    };
    // with confirmed parts of the main figure, a slide about one of them takes `part`
    let part_hint = if parts.is_some_and(|p| p.walk() && !p.figure.is_empty()) { " For a part of the main figure set part instead (see the method lines above): the program crops it." } else { "" };
    let proposal = !m.lab && is_proposal(m);
    let deck_intro = if m.lab {
        LAB_INTRO
    } else if proposal {
        "You plan a crisp, well-structured research proposal / grant blueprint presentation (研究計畫簡報). \
A program lays out the slides from your plan: you decide WHAT each slide says and which visual format (flowchart diagram, timeline, comparison, cards, table, equation, or figure) fits it best.\n\n\
Reply with one JSON object {venue, keywords, slides}. Between {lo} and {hi} slides in total (cover and thanks included), following the proposal's actual logical flow (skip roles that do not apply — do NOT force an `ablation` or `Some opinions` slide unless the document specifically has them):\n\
- cover: the proposal title as title; venue = funding agency/year if stated (else empty); keywords = 3–6.\n\
- background / challenge (1–3): why the work is needed, key differences from the prior version (use `compare`!), how much data there is and what that allows, or preliminary results.\n\
- overview: the end-to-end system/methodology architecture — ALWAYS draw a real multi-stage or multi-branch flowchart using `diagram` (lore-flow DSL) when no architecture figure exists in the PDF.\n\
- method (2–4): break down each core technical pillar on its own slide (e.g. the input, the model, the constraint it obeys) — mix `diagram`, `cards`, `equations`, and `compare` so consecutive slides look visually distinct.\n\
- training (1–2): phased experimental roadmap / schedule (e.g. Q1–Q4 timeline using `flow` with `Q1: ...`, `Q2: ...` prefixes, or control scenarios A/B/C using `cards`).\n\
- results (1–3): expected outcomes and evaluation metrics hierarchy — use EVERY available table from the document (never invent fake experimental numbers for a proposal!).\n\
- takeaway: title \"Take home messages\" (or core value summary); 3–5 concise contributions.\n\
- thanks: title \"Thanks\"."
    } else {
        "You plan a paper-report seminar deck about one research paper, the way the presenter always builds them. \
A program lays out the slides from your plan: you decide WHAT each slide says and which of the paper's figures, tables and equations it shows, never where things go.\n\n\
Reply with one JSON object {venue, keywords, slides}. Between {lo} and {hi} slides in total (cover and thanks included), in this order (skip a role the paper has no material for, repeat method / results when needed):\n\
- cover: the paper title as title; venue = journal or conference and year if the text says so (else empty); keywords = 3–6.\n\
- background (1–2): the field or clinical context.\n\
- challenge: the problem and the intuition.\n\
{method}\
- loss: the training objective; equations = the loss equation ids.\n\
- training: bullets say which part of the pipeline is trained, what stays fixed, and which loss trains it; kv = [[key, value], …] rows (data, model, optimiser, learning rate, epochs, batch size, hardware…), only values the paper states.\n\
- results: table = the main results table id (or figure); key_row = the first-column text of the row to emphasise (the proposed method), exactly as in the table; one bullet says what the rows are (each compared setting: which model or variant, set up how); takeaway = one sentence reading the result.\n\
- ablation: table or figure id; one bullet says what each row or variant changes; takeaway = one sentence.\n\
- visual: qualitative figure id; bullets about what it shows, including failure cases if any.\n\
- opinion: title \"Some opinions\"; the presenter's critical view (strengths, limits, questions).\n\
- takeaway: title \"Take home messages\"; 3–5 messages in bullets.\n\
- thanks: title \"Thanks\"."
    };
    let deck_intro = deck_intro
        .replace("{lo}", &lo.to_string())
        .replace("{hi}", &hi.to_string())
        .replace("{method}", &method);
    let system = format!(
        "{deck_intro}\n\n\
Rules:\n\
- A title says what THIS slide tells — its subject and the angle taken (\"Why frame-level models fail on full recordings\", \"Depth separates obstructed from patent\"), at most {lt} characters. \
Every title is used once in the deck: two slides never share one, and a walk-through slide's title names its part and what that part does. No agenda slide.\n\
- Every slide uses the same text size and nothing is shrunk to fit, so the limits are hard: at most {lb} bullets of at most {lbc} characters each; \
on a slide with a figure, a table, diagram, cards, compare, or kv rows at most {lv} bullets of at most {lvc} characters (or 0 bullets when `cards`/`compare` already carry the points); on a slide with equations at most 2 equations and 3 bullets; a takeaway of at most {ltk} characters. \
When a point needs more room, cut words or make a second slide — never go over.\n\
- Visual diversity (CRITICAL — never repeat the same visual format on 3 consecutive slides!): every slide except cover, takeaway and thanks shows a structured visual:\n\
  1. Paper asset: `figure`, `table`, or `equations` id from the material list.\n\
  2. Architecture / workflow flowchart (`diagram`): a `lore-flow` DSL string for real pipelines with branches, parallel blocks, or multi-stage panels! Example:\n\
     `fig arch\\npanel a \"1. Input\" dir=right\\n  in: box \"Raw data\"\\n  enc: box \"Encoder\"\\n  in -> enc\\nend\\npanel b \"2. Model\" dir=right\\n  fuse: box \"Fusion\"\\n  pred: box \"Predictor\"\\n  out: box \"Output\"\\n  fuse -> pred -> out\\nend`\n\
     Use `diagram` for system overviews and multi-step/branching methods (up to 8 nodes, short labels).\n\
  3. Timeline (`flow`): ONLY for chronological sequences or phased roadmaps! Start EVERY label with a stage/time prefix (`Q1: ...`, `Q2: ...`, `第一階段：...`, `2020: ...`, `T1: ...`) so the program renders a clean native timeline instead of plain boxes. NEVER use `flow` for unordered items (challenges, opinions, constraints)!\n\
  4. Multi-pillar cards (`cards`): 2 to 4 `[heading, detail]` pairs rendered as clean side-by-side cards — ideal for parallel constraints, challenges, experimental scenarios (A/B/C), or key highlights.\n\
  5. Two-column comparison (`compare`): 2 columns `[[left_header, pt1, pt2, ...], [right_header, pt1, pt2, ...]]` — ideal for old vs. new plan, baseline vs. proposed, or cohort contrasts.\n\
  6. Key-value table (`kv`) or presenter picture slot (`suggest`, at most {ls} chars, ONLY when an actual photo or plot is needed).{part_hint}\n\
- Every claim, number, dataset size, method name, and metric MUST come directly from the source document — NEVER invent unrelated scenarios or unstated results.\n\
- A picture earns its space: put a figure on a slide only when the bullets explain what it shows, beside it. When only one part of a large figure matters to the slide, \
do not show the whole figure small: draw that part as a `diagram`, or suggest = the part to crop.{part_hint}\n\
- One thing per slide: a slide explains one idea (one input, one function, one rule, one group of results). When the paper defines several inputs, a function and several rules, \
give them their own slides instead of packing them together. Spread the content evenly: no slide crammed while the next is nearly empty.\n\
- Each input quantity or variable is its own bullet: its plain name and a definition in everyday words (what it is measured or computed from), the symbol only after that. \
Never a bullet of symbols or jargon alone.\n\
- Abbreviated states, classes or categories: one bullet (or kv row / card) per item, with its full name, its formula or rule, and the reason that item maps to that rule.\n\
- No \"where $x$ denotes …\" line on a slide: the meaning of the symbols goes in the notes.\n\
- Each equation stays with its own explanation: one equation per slide, unless the same bullets explain two; then the bullets follow the equations' order. \
On a slide with equations and bullets, explains = for each equation in order the number (1-based) of the bullet that explains it, each bullet for one equation: the program sets every equation with its line.\n\
- A table: one bullet names what the rows are (each compared setting or metric tier). A chart (a plot of results): one bullet says how to read it (what each panel shows, \
what the axes, lines, colours and bands mean), then one conclusion per panel.\n\
- takeaway: the ONE conclusion of a slide, a full sentence a listener can repeat. Results and ablation slides always have one; any other slide has one only when it reaches \
a conclusion worth repeating, and a detail slide (one input, one definition, one step) may leave it empty, its title already says its point. Each bullet is a step toward the slide's point \
and says what to look at in what the slide shows (a number, a trend, a part of the picture). Never a summary of what a section of the paper says, never a list of what the authors did. \
A bullet that does not lead to the slide's point is cut.\n\
- Bullets: short, spoken. Inline math between $ signs as LaTeX. Never start a bullet with a number, a dash or a bullet sign: the program numbers and marks them.\n\
- Never write figure, table or equation numbers (no \"Fig. 3\", \"Table 2\", \"Eq. (1)\"): the slide shows the item itself.\n\
- figure / table / equations use ONLY ids from the material lists that are not marked as unavailable; \"\" or [] when none.\n\
- A figure or table appears on ONE slide, the slide that talks about it (only the main figure repeats, on the overview and its walk-through slides, and as a part or with the trained parts).\n\
- cites: bibliography keys from the list for background claims from other work, at most 2 per slide.\n\
{NOTES_SHAPE}\n\
- Write all slide text in {language}."
    );
    let mut u = String::new();
    // a draft paper (L-Paper 待補): results still to come are marked, never filled in
    let pending = m.abstract_text.contains("[pending")
        || m.sections.iter().any(|(_, t)| t.contains("[pending"))
        || m.tables.iter().any(|t| t.grid.iter().flatten().flatten().any(|c| c.contains("[pending")));
    let system = if pending { system + PENDING_RULE } else { system };
    u += &format!("Title: {}\n", m.title);
    if !m.authors.is_empty() {
        u += &format!("Authors: {}\n", m.authors.join(", "));
    }
    if !m.venue.is_empty() {
        u += &format!("Venue: {} {}\n", m.venue, m.year);
    }
    if !m.keywords.is_empty() {
        u += &format!("Keywords: {}\n", m.keywords.join(", "));
    }
    if !m.abstract_text.is_empty() {
        u += &format!("\nAbstract:\n{}\n", clip(&m.abstract_text, 2500));
    }
    let budget = 22_000usize;
    let per = (budget / m.sections.len().max(1)).clamp(600, 4000);
    u += "\n## Sections\n";
    for (h, t) in &m.sections {
        u += &format!("\n### {h}\n{}\n", clip(t, per));
    }
    u += "\n## Figures (id: caption)\n";
    for f in &m.figures {
        let na = if f.image.is_none() { " [UNAVAILABLE: no picture could be taken from the paper, do not use this id]" } else { "" };
        u += &format!("- {}{na}: {}\n", f.id, clip(&f.caption, 300));
    }
    u += "\n## Tables (id: caption)\n";
    for t in &m.tables {
        let how = match (&t.grid, &t.image) {
            (Some(g), _) if !g.is_empty() => " (shown as a table)",
            (_, Some(_)) => " (shown as a picture of the paper's table)",
            _ => " [UNAVAILABLE: do not use this id]",
        };
        u += &format!("- {}{how}: {}\n", t.id, clip(&t.caption, 300));
        if let Some(g) = &t.grid {
            for row in g.iter().take(14) {
                u += &format!("    | {} |\n", row.join(" | "));
            }
        } else if !t.text_preview.is_empty() {
            for line in t.text_preview.lines().take(14) {
                u += &format!("    {line}\n");
            }
        }
    }
    u += "\n## Equations (id: LaTeX)\n";
    for e in &m.equations {
        let label = e.label.as_deref().map(|l| format!(" {l}")).unwrap_or_default();
        if e.usable() {
            u += &format!("- {}{label}: {}\n", e.id, clip(&e.latex, 300));
        } else if e.image.is_some() {
            u += &format!("- {}{label}: (shown as a picture of the paper's equation)\n", e.id);
        }
    }
    if !m.refs.is_empty() {
        u += "\n## Bibliography (key: entry)\n";
        for (k, v) in m.refs.iter().take(80) {
            u += &format!("- {k}: {}\n", clip(v, 160));
        }
    }
    u += &format!("\nPlan between {lo} and {hi} slides in total.");
    (system, u)
}

/// The presenter's brief (微調's 補充: what only the presenter can say, one line each) as a block
/// at the end of the planner's user text. An empty brief gives `""`: the request is unchanged.
pub fn brief_block(brief: &[String]) -> String {
    let lines: Vec<String> = brief.iter().map(|b| b.trim()).filter(|b| !b.is_empty()).map(|b| format!("- {b}")).collect();
    if lines.is_empty() {
        return String::new();
    }
    format!(
        "\n\n## What only the presenter can say\nThe presenter adds these points, which the paper does not contain. Put each one on the slide where it belongs \
(earlier work of the presenter on a background or opinion slide), in the bullets, the takeaway or the notes, keeping what it says; never drop one:\n{}",
        lines.join("\n")
    )
}

/// Words of a line for the brief check: latin words of 3+ letters and CJK character pairs.
fn brief_tokens(s: &str) -> BTreeSet<String> {
    crate::deckvoice::tokens(&s.replace('$', " "))
}

/// The brief lines no slide carries. A line is carried when one slide's bullets, takeaway and
/// notes together hold at least half of the line's words (latin words of 3+ letters, CJK
/// character pairs, `deckvoice::tokens`); a line without such words counts as carried.
pub fn brief_missing(p: &Plan, brief: &[String]) -> Vec<String> {
    let slides: Vec<BTreeSet<String>> = p.slides.iter().map(|s| brief_tokens(&format!("{} {} {}", s.bullets.join(" "), s.takeaway, s.notes))).collect();
    brief
        .iter()
        .map(|b| b.trim())
        .filter(|b| !b.is_empty())
        .filter(|b| {
            let want = brief_tokens(b);
            !want.is_empty() && !slides.iter().any(|have| want.intersection(have).count() * 2 >= want.len())
        })
        .map(String::from)
        .collect()
}

/// [`brief_missing`] as lines of the corrective request (English, like [`check_plan`]'s).
pub fn brief_problems(p: &Plan, brief: &[String]) -> Vec<String> {
    brief_missing(p, brief).iter().map(|b| format!("The presenter's point \"{}\" is on no slide: put it in the bullets, takeaway or notes of the slide where it belongs.", clip(b, 80))).collect()
}

/// The job's warning for a brief line the final plan does not carry.
pub fn brief_warning(line: &str) -> String {
    format!("補充的「{}」沒有放進大綱", clip(line, 40))
}

/// Compact list of the presenter's top unfamiliar domain terms (at most 12) for the outline
/// prompt so speaker notes proactively include plain-language reminders for them.
pub fn unfamiliar_terms_block(terms: &[String]) -> String {
    let list: Vec<&str> = terms.iter().map(|t| t.trim()).filter(|t| !t.is_empty()).take(12).collect();
    if list.is_empty() {
        return String::new();
    }
    format!(
        "\n\n## Terms the presenter is still learning\nThe presenter is not yet fluent in these terms from the paper: {}.\n\
Whenever any of these terms appears on a slide, include a brief plain-language reminder of what it means in that slide's speaker `notes` (keep the slide bullets clean).",
        list.join(", ")
    )
}

/// Audience guidance for the outline prompt (`lab` | `seminar` | `conference` | `defense`).
/// Empty / unknown returns `""` (request unchanged).
pub fn audience_rule(audience: Option<&str>) -> String {
    match audience.map(str::trim).unwrap_or("") {
        "lab" => "\n- Audience: lab group meeting (實驗室組會). Prioritize technical depth: architectural details, implementation choices, training hyperparameters, failure cases, and critical discussion for reproducibility.".into(),
        "seminar" | "conference" => "\n- Audience: seminar / conference (研討會). Emphasize crisp motivation, intuitive high-level method framing, key quantitative comparisons, and memorable takeaways; keep dense derivations concise.".into(),
        "defense" => "\n- Audience: thesis / proposal defense (口試). Emphasize rigorous problem framing, explicit design justifications and ablations, clear statement of assumptions and limitations, and anticipate tough committee questions in speaker `notes`.".into(),
        _ => String::new(),
    }
}

/// Distance of `n` from the closed interval `[lo, hi]` (`0` when inside).
fn range_dist(n: usize, lo: usize, hi: usize) -> usize {
    if n < lo { lo - n } else if n > hi { n - hi } else { 0 }
}

/// Decide whether a corrective retry `fixed` truly improves over `old`.
/// Rejects retries that regress critical invariants (`slide_count` target range, `brief`
/// coverage, `explains` equation pairing) even if raw problem count went down.
pub fn retry_improves(old: &Plan, fixed: &Plan, length: &str, parts: Option<&super::figparts::FigureParts>, brief: &[String]) -> bool {
    if fixed.slides.len() < 3 {
        return false;
    }
    let (lo, hi) = target_slides(length);
    let old_dist = range_dist(old.slides.len(), lo, hi);
    let new_dist = range_dist(fixed.slides.len(), lo, hi);
    if new_dist > old_dist {
        return false;
    }
    let old_brief = brief_missing(old, brief).len();
    let new_brief = brief_missing(fixed, brief).len();
    if new_brief > old_brief {
        return false;
    }
    let old_unpaired: usize = old.slides.iter().map(|s| s.unpaired().len()).sum();
    let new_unpaired: usize = fixed.slides.iter().map(|s| s.unpaired().len()).sum();
    if new_unpaired > old_unpaired {
        return false;
    }
    let old_total = check_plan(old, length).len() + part_problems(old, parts).len() + old_brief;
    let new_total = check_plan(fixed, length).len() + part_problems(fixed, parts).len() + new_brief;
    if new_total < old_total {
        return true;
    }
    new_total == old_total && (new_dist < old_dist || new_brief < old_brief || new_unpaired < old_unpaired)
}

// ── the record's numbers ────────────────────────────────────────────────────

/// A number as a text writes it.
struct Num {
    shown: String,
    /// Without sign, thousands separators and trailing zeros.
    value: String,
    negative: bool,
    /// A count, an ordinal, a year or a label's number: nobody's measurement.
    plain: bool,
}

/// The numbers of a text. Digits that belong to a name (`E1`, `ResNet-50`, `x_{21}`) are none.
fn numbers_in(text: &str) -> Vec<Num> {
    let cs: Vec<char> = text.replace("{,}", ",").chars().collect();
    let digit = |i: usize| cs.get(i).is_some_and(char::is_ascii_digit);
    let before = |i: usize, n: usize| i.checked_sub(n).map(|j| cs[j]);
    let mut out = vec![];
    let mut i = 0;
    while i < cs.len() {
        if !digit(i) {
            i += 1;
            continue;
        }
        let mut j = i;
        while digit(j) {
            j += 1;
        }
        while j - i <= 3 || cs[i..j].contains(&',') {
            if !(cs.get(j) == Some(&',') && digit(j + 1) && digit(j + 2) && digit(j + 3) && !digit(j + 4)) {
                break;
            }
            j += 4;
        }
        let whole_end = j;
        if cs.get(j) == Some(&'.') && digit(j + 1) {
            j += 1;
            while digit(j) {
                j += 1;
            }
        }
        let (start, decimal) = (i, j > whole_end);
        i = j;
        let prev = before(start, 1);
        let named = prev.is_some_and(|c| c.is_ascii_alphabetic() || c == '_' || c == '^')
            || (prev == Some('{') && matches!(before(start, 2), Some('_' | '^')))
            || (!decimal && prev == Some('-') && before(start, 2).is_some_and(|c| c.is_ascii_alphabetic()));
        if named {
            continue;
        }
        let negative = prev.is_some_and(|c| matches!(c, '-' | '−' | '–' | '﹣' | '－')) && before(start, 2).is_none_or(|c| c.is_whitespace() || "([{$=:：（，,、".contains(c));
        let shown: String = cs[if negative { start - 1 } else { start }..j].iter().collect();
        let mut value: String = cs[start..j].iter().filter(|c| **c != ',').collect();
        if decimal {
            value = value.trim_end_matches('0').trim_end_matches('.').to_string();
        }
        let lead = value.trim_start_matches('0');
        value = if lead.is_empty() || lead.starts_with('.') { format!("0{lead}") } else { lead.to_string() };
        let after: String = cs[j..].iter().take(12).collect();
        let unit = has_unit(&after);
        let head: String = cs[..start].iter().rev().take(14).collect::<Vec<_>>().into_iter().rev().collect::<String>().to_lowercase();
        let head = head.trim_end_matches([' ', '.', '#', '(']);
        let label = head.ends_with('第') || ["slide", "slides", "table", "tab", "fig", "figure", "eq", "experiment", "step"].iter().any(|w| head.strip_suffix(w).is_some_and(|h| !h.ends_with(|c: char| c.is_ascii_alphabetic())));
        let ordinal = ["st", "nd", "rd", "th"].iter().any(|s| after.strip_prefix(s).is_some_and(|r| !r.starts_with(|c: char| c.is_ascii_alphabetic())));
        let small = value.parse::<u64>().is_ok_and(|n| n <= 20 || (1900..=2099).contains(&n));
        out.push(Num { plain: !decimal && !unit && (small || label || ordinal), shown: if unit && after.trim_start().starts_with('%') { format!("{shown}%") } else { shown }, value, negative });
    }
    out
}

/// Does a unit or a percent sign follow?
fn has_unit(after: &str) -> bool {
    let a = after.trim_start_matches([' ', '$', '\\', '\u{a0}', '\u{202f}']);
    if ["%", "％", "‰", "°", "℃", "×", "^\\circ", "^{\\circ", "circ", "倍", "度", "公", "毫", "秒", "分鐘", "小時"].iter().any(|u| a.starts_with(u)) {
        return true;
    }
    let word: String = a.chars().take_while(|c| c.is_ascii_alphabetic() || *c == 'µ').collect();
    ["x", "K", "mm", "cm", "m", "km", "nm", "µm", "kg", "g", "mg", "ms", "s", "sec", "min", "h", "hr", "hours", "Hz", "kHz", "MHz", "GHz", "dB", "W", "kW", "V", "Pa", "kPa", "mL", "L", "GB", "MB", "fold", "percent"].contains(&word.as_str())
}

/// The numbers each slide writes that are neither in the material nor in the presenter's brief:
/// (slide index, the numbers as written), only the slides that have some.
pub fn unknown_numbers(p: &Plan, m: &Material, brief: &[String]) -> Vec<(usize, Vec<String>)> {
    let mut said: Vec<&str> = vec![&m.title, &m.abstract_text];
    said.extend(m.sections.iter().flat_map(|(h, t)| [h.as_str(), t.as_str()]));
    said.extend(m.tables.iter().flat_map(|t| std::iter::once(t.caption.as_str()).chain(t.grid.iter().flatten().flatten().map(String::as_str))));
    said.extend(m.figures.iter().map(|f| f.caption.as_str()));
    said.extend(m.equations.iter().map(|e| e.latex.as_str()));
    said.extend(brief.iter().map(String::as_str));
    let known: BTreeSet<(String, bool)> = said.iter().flat_map(|t| numbers_in(t)).map(|n| (n.value, n.negative)).collect();
    let mut out = vec![];
    for (i, s) in p.slides.iter().enumerate() {
        let mut texts: Vec<&str> = vec![&s.title, &s.takeaway, &s.key_row, &s.suggest, &s.notes];
        texts.extend(s.bullets.iter().chain(&s.steps).chain(&s.flow).map(String::as_str));
        texts.extend(s.kv.iter().chain(&s.cards).chain(&s.compare).flatten().map(String::as_str));
        // a diagram's labels are its quoted strings
        texts.extend(s.diagram.split('"').skip(1).step_by(2));
        if i == 0 {
            texts.extend(p.keywords.iter().map(String::as_str));
        }
        let mut bad: Vec<String> = vec![];
        for n in texts.into_iter().flat_map(numbers_in) {
            // a slide may leave a minus sign off ("dropped by 2.1"), never add one
            let found = known.contains(&(n.value.clone(), true)) || (!n.negative && known.contains(&(n.value.clone(), false)));
            if !n.plain && !found && !bad.contains(&n.shown) {
                bad.push(n.shown);
            }
        }
        if !bad.is_empty() {
            out.push((i, bad));
        }
    }
    out
}

/// [`unknown_numbers`] as lines of the corrective request.
pub fn number_problems(p: &Plan, unknown: &[(usize, Vec<String>)]) -> Vec<String> {
    unknown.iter().map(|(i, n)| format!("Slide {} (\"{}\"): {} is not in the source. Copy the source's numbers as written, or leave the number out.", i + 1, clip(&p.slides[*i].title, 40), n.join(", "))).collect()
}

/// The deck of a study from L-Lab's record (`source::from_lab`): there is no paper yet.
const LAB_INTRO: &str = "You plan a seminar deck that reports one study from its author's experiment record, the way the presenter always builds them. \
The study is not a paper: nothing is written up or published, so never call it a paper, an article or a publication, and give it no journal, conference, authors or citation. \
Where the rules below say paper or source document, they mean this record. \
A program lays out the slides from your plan: you decide WHAT each slide says and which of the record's tables it shows, never where things go.\n\n\
Reply with one JSON object {keywords, slides}. Between {lo} and {hi} slides in total (cover and thanks included), in this order (skip a role the record has nothing for):\n\
- cover: the study's title as title; keywords = 3–6.\n\
- background: the question the study asks.\n\
- challenge: what makes it hard to answer.\n\
- method (1–3): what each experiment changes and why, as `compare`, `cards` or `diagram`.\n\
- results: table = a result table id; one bullet says what the rows are; takeaway = one sentence reading the result.\n\
- opinion: title \"Some opinions\"; the open questions and limits the record names.\n\
- takeaway: title \"Take home messages\".\n\
- thanks: title \"Thanks\".\n\n\
An experiment marked planned has no result: say it is planned, and never give it a number, a trend or a conclusion. A `?` cell is not measured yet: leave it so. \
Every number on a slide is copied from the record as written; never compute, round or estimate one.";

/// The rule for a draft with results still to come (`[pending: …]` in the material).
pub const PENDING_RULE: &str = "\n- This is a draft: text marked [pending: …] or [pending] is a result the authors still wait for. \
Where a slide uses it, write the mark as it is (\"[pending: external Dice]\"); never a number, a trend or a conclusion for it. \
A sentence ending in [pending] states the result the authors EXPECT, not one they found: on a slide keep the mark at its end \
(\"Gain holds on a second site [pending]\"), never as a takeaway or a take-home message without it.";

/// Typed cross-references ("Fig. 3", "Table 2", "Eq. (1)") out of slide text: a slide shows
/// the item itself, and the author's rule is `\ref`, never a typed number (lore-notation's
/// `hardcoded_reference`).
pub fn strip_typed_refs(s: &str) -> String {
    let re = regex::Regex::new(r"(?i)\s*\(?\b(?:fig(?:ure)?s?\.?|tab(?:le)?s?\.?|eqs?\.?|equations?|sec(?:tion)?s?\.?)\s*~?\(?\d+[a-z]?\)?\)?").unwrap();
    let out = re.replace_all(s, "");
    let out = out.replace(" ,", ",").replace(" .", ".").replace("()", "");
    out.split_whitespace().collect::<Vec<_>>().join(" ").trim_matches([',', ';', ' ']).to_string()
}

/// Material a slide asks for but the deck cannot show (a figure without a picture, a table
/// without cells or picture, an equation without LaTeX or crop) is taken off the slide, and
/// a figure or table already shown on an earlier slide is taken off the later one (only the
/// main figure repeats, on the overview and its method slides). One report line each (繁中).
pub fn drop_unusable(p: &mut Plan, m: &Material) -> Vec<String> {
    let mut notes = vec![];
    let main = p.slides.iter().find(|s| s.role == "overview").map(|s| s.figure.clone()).unwrap_or_default();
    let mut seen: BTreeSet<String> = BTreeSet::new();
    for s in &mut p.slides {
        let title = clip(&s.title, 30);
        if !s.figure.is_empty() {
            let has = m.figures.iter().chain(&m.tables).find(|f| f.id == s.figure).is_some_and(|f| f.image.is_some());
            let walk = s.figure == main && matches!(s.role.as_str(), "overview" | "method");
            if !has {
                notes.push(format!("「{title}」要用的 {} 沒有圖檔，這頁沒有放圖", s.figure));
                s.figure.clear();
            } else if !walk && !seen.insert(s.figure.clone()) {
                notes.push(format!("「{title}」的 {} 前面的頁已經用過，這頁不重複放", s.figure));
                s.figure.clear();
            } else {
                seen.insert(s.figure.clone());
            }
        }
        if !s.table.is_empty() {
            let has = m.tables.iter().find(|t| t.id == s.table).is_some_and(|t| t.image.is_some() || t.grid.as_ref().is_some_and(|g| !g.is_empty()));
            if !has {
                notes.push(format!("「{title}」要用的 {} 讀不出內容，這頁沒有放表", s.table));
                s.table.clear();
            } else if !seen.insert(s.table.clone()) {
                notes.push(format!("「{title}」的 {} 前面的頁已經用過，這頁不重複放", s.table));
                s.table.clear();
            }
        }
        let before = s.equations.len();
        s.retain_equations(|id| m.equations.iter().find(|e| e.id == id).is_some_and(|e| e.usable() || e.image.is_some()));
        if s.equations.len() < before {
            notes.push(format!("「{title}」有 {} 條方程式讀不出來，沒有放", before - s.equations.len()));
        }
    }
    notes
}

/// A native table takes its rows' height: under a tall one only so many lines fit at the
/// body size. The lines over that go to the slide's speaker notes (said so) — nothing is
/// shrunk and nothing overprints the takeaway. Rows are counted at about 5 % of the slide
/// height each, a line of text at about 6 %, the body area at about 68 %.
pub fn fit_under_tables(p: &mut Plan, m: &Material) -> Vec<String> {
    let mut notes = vec![];
    for s in &mut p.slides {
        let rows = if !s.kv.is_empty() { s.kv.len() } else { m.tables.iter().find(|t| t.id == s.table).and_then(|t| t.grid.as_ref()).map_or(0, Vec::len) };
        if rows == 0 || s.bullets.is_empty() {
            continue;
        }
        let take = if s.takeaway.trim().is_empty() { 0.0 } else { 11.0 };
        let room = ((68.0 - 5.2 * rows as f64 - take - 3.0) / 6.0).floor().max(0.0) as usize;
        if s.bullets.len() > room {
            let moved = s.bullets.split_off(room);
            s.fix_explains();
            notes.push(format!("「{}」的表格有 {rows} 列，下面只放得下 {room} 行：其餘 {} 行移到講者備註", clip(&s.title, 30), moved.len()));
            s.notes = [s.notes.trim().to_string(), moved.join("\n")].into_iter().filter(|x| !x.is_empty()).collect::<Vec<_>>().join("\n");
        }
    }
    notes
}

/// A line without the list mark a model wrote in front of it (`1.`, `2)`, `(3)`, `•`, `-`):
/// the builder numbers and marks the lines itself. A number that belongs to the sentence
/// ("3 rules give a state", "2.5 mm", "10-fold") stays.
pub fn strip_lead(s: &str) -> String {
    let re = regex::Regex::new(r"^\s*(?:[•·▪◦●○*]\s*|[-–—]\s+|\(?\d{1,2}[.)、]\s+|\(\d{1,2}\)\s*)").unwrap();
    let mut t = s.trim().to_string();
    for _ in 0..2 {
        let n = re.replace(&t, "").trim_start().to_string();
        if n == t {
            break;
        }
        t = n;
    }
    t
}

/// Target slide count range for a folder-based presentation (`slide_count` override takes priority).
pub fn folder_target_range(length: &str, slide_count: Option<u32>) -> (usize, usize) {
    if let Some(n) = slide_count.filter(|&n| n >= 3) {
        let n = (n as usize).min(40);
        (n.saturating_sub(2).max(3), (n + 2).min(40))
    } else {
        target_slides(length)
    }
}

/// JSON schema for layout-driven folder presentations: includes `layout`, `focal`, `caption`.
pub fn folder_schema(layout_ids: &[String]) -> Value {
    let s = json!({ "type": "string" });
    let list = json!({ "type": "array", "items": { "type": "string" } });
    let layout_prop = if layout_ids.is_empty() {
        s.clone()
    } else {
        let mut allowed: Vec<Value> = vec![json!("")];
        allowed.extend(layout_ids.iter().map(|id| json!(id)));
        json!({ "type": "string", "enum": allowed })
    };
    let mut roles: Vec<&str> = FOLDER_ROLES.to_vec();
    for r in ROLES {
        if !roles.contains(&r) {
            roles.push(r);
        }
    }
    json!({
        "type": "object",
        "additionalProperties": false,
        "required": ["keywords", "slides"],
        "properties": {
            "venue": s,
            "keywords": list,
            "slides": {
                "type": "array",
                "items": {
                    "type": "object",
                    "additionalProperties": false,
                    "required": ["role", "title", "focal", "layout", "bullets"],
                    "properties": {
                        "role": { "type": "string", "enum": roles },
                        "title": s,
                        "focal": s,
                        "layout": layout_prop,
                        "caption": s,
                        "bullets": list,
                        "figure": s,
                        "takeaway": s,
                        "cards": { "type": "array", "items": list },
                        "compare": { "type": "array", "items": list },
                        "flow": list,
                        "diagram": s,
                        "kv": { "type": "array", "items": list },
                        "suggest": s,
                        "notes": s
                    }
                }
            }
        }
    })
}

/// Dedicated general-presentation outline prompt for media/asset folders (`source.kind == "folder"`).
/// Injects the exact arrangement catalog, media inventory, user brief, and strict anti-wall-of-text rules.
pub fn folder_prompt(
    m: &Material,
    arrs: &[super::build::Arrangement],
    length: &str,
    slide_count: Option<u32>,
    lang: &str,
    brief: &[String],
) -> (String, String) {
    let (lo, hi) = folder_target_range(length, slide_count);
    let target_line = match slide_count {
        Some(n) if n >= 3 => format!("Plan around {n} slides in total (strictly between {lo} and {hi}, cover and closing included)."),
        _ => format!("Plan between {lo} and {hi} slides in total (cover and closing included)."),
    };
    let language = if lang == "en" {
        "English"
    } else {
        "Traditional Chinese as used in Taiwan (keep product names, UI labels, and technical terms in English)"
    };
    let mut catalog = String::new();
    for a in arrs {
        let blocks: Vec<String> = a
            .blocks
            .iter()
            .map(|b| format!("{} ({:.0}%×{:.0}%)", b.role, b.rect[2] * 100.0, b.rect[3] * 100.0))
            .collect();
        catalog += &format!("- `{}` ({}): {}\n", a.id, a.name, blocks.join(", "));
    }
    let system = format!(
        "You are a senior presentation designer planning a high-aesthetic, layout-driven 16:9 deck from a folder of real media assets (animated GIFs, screenshots, diagrams) and a brief.\n\
A layout engine builds every slide strictly from the arrangement ID you pick — NEVER invent coordinates or custom layout names.\n\n\
## Available Arrangement Catalog (pick exact `layout` IDs)\n\
{catalog}\n\
## STRICT VISUAL & ANTI-WALL-OF-TEXT RULES (non-negotiable)\n\
1. ONE VISUAL FOCAL POINT FIRST: For every slide, first decide `focal` (one short phrase naming the single thing the audience's eye lands on first), THEN pick the `layout` that best showcases that focal point.\n\
2. ULTRA-SCANNABLE SLIDES (NEVER wall-of-text): Slides are visual anchors, NOT printed documents!\n\
   - `title`: crisp & scannable, at most 14 CJK characters (or 42 Latin characters). Never duplicate a title.\n\
   - `bullets`: AT MOST 3 ultra-short bullets per slide, each at most 16 CJK characters (or 48 Latin characters). NEVER pack 150–300 words or full paragraphs onto a slide! When a slide is `04-hero-media` or `08-section-divider`, use `bullets = []`.\n\
   - `notes` (講者備註): Put ALL rich storytelling, demo walkthrough, context, and detailed explanation in `notes` so the presenter knows exactly what to say while the slide stays clean and airy.\n\
3. MEDIA-FIRST LAYOUT SELECTION:\n\
   - Rich animated GIF or showcase visual -> prefer `04-hero-media` (置中主圖) or `05-wide-media-text` (左大圖右解說) / `06-text-wide-media` (左解說右大圖).\n\
   - Architecture / multi-stage flow with brief explanation -> `07-three-tier` (上中下三階段).\n\
   - Chapter transitions -> `08-section-divider` (章節分隔): high whitespace, `caption` holds the short subtitle/focal line, `bullets = []`, `takeaway = \"\"`.\n\
   - 3 parallel pillars / key highlights -> `09-three-cards` (三重點卡片): supply `cards` as 3 `[short_heading, short_detail]` pairs (detail <= 26 CJK chars).\n\
   - Cover slide (`role = \"cover\"`, `layout = \"\"`): crisp title + short `caption` subtitle. Closing slide (`role = \"thanks\"`, `layout = \"\"`).\n\
4. OPTIONAL TAKEAWAY BAR:\n\
   - Fill `takeaway` ONLY when a single crisp bottom conclusion (<= 24 CJK chars) genuinely elevates the slide.\n\
   - Leave `takeaway = \"\"` whenever the visual or bullets already speak for themselves — the layout engine automatically omits the bar and reclaims that space for larger media & breathing room!\n\
5. VISUAL RHYTHM:\n\
   - Vary `layout` across consecutive slides! NEVER repeat the exact same `layout` on 3 consecutive slides; alternate `05-wide-media-text`, `06-text-wide-media`, `04-hero-media`, `07-three-tier`, `09-three-cards`, and `08-section-divider`.\n\
6. ASSETS & ACCURACY:\n\
   - Use ONLY exact `figure` IDs from the Media Assets list below (\"\" when a slide uses `cards`, `compare`, `diagram`, `flow`, or is a divider/cover/thanks).\n\
   - Never fabricate features, numbers, or filenames not supported by the brief or folder context.\n\n\
Reply with one JSON object `{{keywords, slides}}`. {target_line}\n\
Write all slide text in {language}."
    );

    let mut u = format!("Title / Folder: {}\n", m.title);
    if !m.abstract_text.is_empty() {
        u += &format!("\n## Presentation Brief\n{}\n", clip(&m.abstract_text, 2500));
    }
    let extra_brief: Vec<&str> = brief.iter().map(|s| s.trim()).filter(|s| !s.is_empty()).collect();
    if !extra_brief.is_empty() {
        u += "\n## Additional Presenter Intent\n";
        for line in extra_brief {
            u += &format!("- {line}\n");
        }
    }
    if !m.sections.is_empty() {
        let budget = 18_000usize;
        let per = (budget / m.sections.len().max(1)).clamp(800, 4500);
        u += "\n## Folder Context Documents\n";
        for (h, t) in &m.sections {
            u += &format!("\n### {h}\n{}\n", clip(t, per));
        }
    }
    u += "\n## Media Assets in Folder (use exact `id` in `figure`)\n";
    if m.figures.is_empty() {
        u += "(no media files)\n";
    } else {
        for f in &m.figures {
            u += &format!("- {}: {}\n", f.id, clip(&f.caption, 240));
        }
    }
    u += &format!("\n{target_line}");
    (system, u)
}

/// Visual character count where each CJK/wide character counts as 2 units (approx 2 Latin chars),
/// so CJK brevity limits (e.g. 14 CJK chars = 28 units, 16 CJK chars = 32 units) work fairly
/// for both Traditional Chinese and English decks.
fn cjk_weighted_len(s: &str) -> usize {
    s.chars()
        .map(|c| {
            if ('\u{2E80}'..='\u{9FFF}').contains(&c) || ('\u{F900}'..='\u{FAFF}').contains(&c) || ('\u{FF00}'..='\u{FFEF}').contains(&c) {
                2
            } else {
                1
            }
        })
        .sum()
}

/// Validate a layout-driven folder presentation plan against visual & anti-wall-of-text rules.
pub fn check_folder_plan(p: &Plan, valid_layouts: &[String], range: (usize, usize)) -> Vec<String> {
    let (lo, hi) = range;
    let mut out = vec![];
    let n = p.slides.len();
    if n < lo || n > hi {
        out.push(format!("The plan has {n} slides; it must have between {lo} and {hi} slides."));
    }
    let mut streak_layout = String::new();
    let mut streak = 0usize;
    for (i, s) in p.slides.iter().enumerate() {
        let at = format!("Slide {} (\"{}\")", i + 1, clip(&s.title, 30));
        let special = matches!(s.role.as_str(), "cover" | "thanks");
        if !special {
            if s.layout.trim().is_empty() {
                out.push(format!("{at}: missing `layout` ID from the arrangement catalog."));
            } else if !valid_layouts.is_empty() && !valid_layouts.iter().any(|id| id == s.layout.trim()) {
                out.push(format!("{at}: unknown layout \"{}\"; pick an exact ID from the catalog.", s.layout));
            }
            if s.focal.trim().is_empty() {
                out.push(format!("{at}: missing `focal` (state the single visual focal point first)."));
            }
            if !s.layout.is_empty() {
                if s.layout == streak_layout {
                    streak += 1;
                    if streak >= 3 {
                        out.push(format!("{at}: repeats layout \"{}\" 3 times in a row; vary layouts for visual rhythm.", s.layout));
                    }
                } else {
                    streak_layout = s.layout.clone();
                    streak = 1;
                }
            }
            // Anti-wall-of-text checks (title <= ~14-18 CJK / 38 weighted units, <= 3 bullets, each <= ~18 CJK / 42 weighted units)
            if cjk_weighted_len(&s.title) > 44 {
                out.push(format!("{at}: title is too long; keep it ultra-concise (<= 14 CJK chars)."));
            }
            if s.bullets.len() > 3 && s.role != "takeaway" {
                out.push(format!("{at}: has {} bullets (at most 3); move extra explanation to speaker `notes`.", s.bullets.len()));
            }
            for b in &s.bullets {
                if cjk_weighted_len(b) > 52 {
                    out.push(format!("{at}: bullet \"{}\" is too wordy; keep bullets <= 16 CJK chars and move prose to `notes`.", clip(b, 26)));
                }
            }
            let total_body_chars: usize = s.bullets.iter().map(|b| b.chars().count()).sum::<usize>()
                + s.cards.iter().flatten().map(|c| c.chars().count()).sum::<usize>()
                + s.takeaway.chars().count();
            if total_body_chars > 160 {
                out.push(format!("{at}: too much text on slide ({total_body_chars} chars — wall of text); cut slide copy and move detail into `notes`."));
            }
            if s.layout == "09-three-cards" && s.cards.len() < 2 && s.bullets.len() < 2 {
                out.push(format!("{at}: layout `09-three-cards` needs 2–3 `[heading, detail]` items in `cards`."));
            }
        }
    }
    out
}

/// Keep only ids the material has; enforce cover first and thanks last (for paper decks).
pub fn clean_plan(mut p: Plan, m: &Material) -> Plan {
    let figs: BTreeSet<&str> = m.figures.iter().map(|f| f.id.as_str()).collect();
    let tabs: BTreeSet<&str> = m.tables.iter().map(|f| f.id.as_str()).collect();
    let eqs: BTreeSet<&str> = m.equations.iter().map(|e| e.id.as_str()).collect();
    p.slides.retain(|s| valid_role(&s.role, m.folder || !s.layout.is_empty()));
    p.slides.truncate(40);
    for s in &mut p.slides {
        s.layout = s.layout.trim().to_string();
        s.focal = s.focal.trim().to_string();
        s.caption = super::extract::sanitize_inline_math(s.caption.trim());
        if !figs.contains(s.figure.as_str()) {
            s.figure = if tabs.contains(s.figure.as_str()) && s.table.is_empty() { std::mem::take(&mut s.figure) } else { String::new() };
            if !s.figure.is_empty() {
                s.table = std::mem::take(&mut s.figure);
            }
        }
        if !tabs.contains(s.table.as_str()) {
            s.table.clear();
        }
        s.explains.truncate(s.equations.len());
        s.retain_equations(|e| eqs.contains(e));
        s.cites.retain(|c| m.refs.contains_key(c));
        s.title = strip_typed_refs(&super::extract::sanitize_inline_math(&s.title));
        s.takeaway = strip_typed_refs(&super::extract::sanitize_inline_math(&s.takeaway));
        for b in s.bullets.iter_mut().chain(s.steps.iter_mut()) {
            *b = strip_lead(&strip_typed_refs(&super::extract::sanitize_inline_math(b)));
        }
        s.notes = super::extract::sanitize_inline_math(&s.notes);
        s.takeaway = strip_lead(&s.takeaway);
        s.retain_bullets(|b| !b.is_empty());
        s.fix_explains();
        // the trained parts belong to the training slide; a part to a slide that is not itself
        // the overview or a walk-through of the figure
        if s.role != "training" {
            s.trained.clear();
        }
        s.trained.retain(|t| *t >= 1);
        s.trained.sort_unstable();
        s.trained.dedup();
        if matches!(s.role.as_str(), "cover" | "thanks" | "takeaway" | "overview") || (s.role == "method" && s.module >= 1) {
            s.part = 0;
        }
        s.kv.retain(|r| r.len() >= 2 && !r[0].trim().is_empty());
    }
    if !m.folder {
        if p.slides.first().map(|s| s.role.as_str()) != Some("cover") {
            p.slides.insert(0, PlanSlide { role: "cover".into(), title: m.title.clone(), ..Default::default() });
        }
        if p.slides.last().map(|s| s.role.as_str()) != Some("thanks") {
            p.slides.push(PlanSlide { role: "thanks".into(), title: "Thanks".into(), ..Default::default() });
        }
    }
    // a walk-through slide (module ≥ 1) shows the big picture; any other method slide has no
    // figure of its own unless the plan gave it a different one
    let main = p.slides.iter().find(|s| s.role == "overview" && !s.figure.is_empty()).map(|s| s.figure.clone());
    if let Some(f) = main {
        for s in p.slides.iter_mut().filter(|s| s.role == "method") {
            if s.module >= 1 {
                s.figure = f.clone();
            } else if s.figure == f {
                s.figure.clear();
            }
        }
        // a part of the main figure, or its trained parts: the field names the figure already
        for s in p.slides.iter_mut().filter(|s| (s.part >= 1 || !s.trained.is_empty()) && s.figure == f) {
            s.figure.clear();
        }
    }
    p
}

#[cfg(test)]
mod limit_tests {
    use super::*;

    #[test]
    fn list_marks_a_model_wrote_are_dropped_but_numbers_of_the_sentence_stay() {
        for (a, b) in [("1. Combine both", "Combine both"), ("2) Use the queue", "Use the queue"), ("(3) Keep rules", "Keep rules"), ("• Prefer it", "Prefer it"), ("- Train longer", "Train longer"), ("3 rules give a state", "3 rules give a state"), ("2.5 mm slices", "2.5 mm slices"), ("10-fold validation", "10-fold validation"), ("1. 2. Twice", "Twice")] {
            assert_eq!(strip_lead(a), b);
        }
    }

    #[test]
    fn lengths_and_limits_are_checked_then_split_never_shrunk() {
        assert_eq!((target_slides("short"), target_slides("standard"), target_slides("long")), ((5, 10), (10, 15), (16, 24)));
        let ps = |role: &str, n: usize| PlanSlide {
            role: role.into(),
            title: format!("{role} slide"),
            bullets: (0..n).map(|i| format!("Point number {i}")).collect(),
            suggest: if text_only_ok(role) { String::new() } else { "a picture of it".into() },
            takeaway: if text_only_ok(role) { String::new() } else { "So this follows".into() },
            ..Default::default()
        };
        // a page of bullets alone, or one without a conclusion, is sent back
        let bare = Plan { slides: (0..12).map(|_| PlanSlide { role: "background".into(), title: "T".into(), bullets: vec!["One".into()], ..Default::default() }).collect(), ..Default::default() };
        let why = check_plan(&bare, "standard");
        assert!(why.iter().any(|x| x.contains("nothing but text")) && !why.iter().any(|x| x.contains("no takeaway")), "a detail slide may have no key line: {why:?}");
        let mut res = bare.clone();
        for s in &mut res.slides {
            s.role = "results".into();
        }
        assert!(check_plan(&res, "standard").iter().any(|x| x.contains("no takeaway")), "a results slide still needs its conclusion");
        assert!(check_plan(&Plan { slides: vec![PlanSlide { role: "takeaway".into(), title: "Take home messages".into(), bullets: vec!["One".into()], ..Default::default() }; 12], ..Default::default() }, "standard").is_empty(), "the take-home page may be text alone");
        let mut p = Plan { slides: vec![ps("cover", 0), ps("background", 7), ps("method", 2), ps("thanks", 0)], ..Default::default() };
        p.slides[2].figure = "fig1".into();
        p.slides[2].bullets[0] = "x".repeat(limit::BULLET_VISUAL + 1);
        let problems = check_plan(&p, "standard");
        assert_eq!(problems.len(), 3, "{problems:?}");
        assert!(problems[0].contains("4 slides") && problems[0].contains("between 10 and 15"));
        assert!(problems[1].contains("7 bullets") && problems[2].contains("shorten it"));
        let notes = enforce_limits(&mut p);
        assert_eq!(p.slides.iter().map(|s| s.bullets.len()).collect::<Vec<_>>(), [0, 3, 3, 1, 2, 0], "the bullets over the count go to more slides of the same kind");
        assert_eq!((p.slides[1].title.as_str(), p.slides[2].title.as_str(), p.slides[2].role.as_str()), ("background slide", "background slide (2)", "background"), "a continuation is numbered: no two slides share a title");
        assert_eq!((p.slides[1].takeaway.as_str(), p.slides[3].takeaway.as_str(), p.slides[3].suggest.as_str()), ("", "So this follows", "a picture of it"), "the conclusion closes the last of them; each keeps its picture slot");
        assert_eq!(notes.len(), 2, "the split and the long line are reported: {notes:?}");
        let twelve = |role: &str| (0..12).map(|i| PlanSlide { title: format!("{role} {i}"), ..ps(role, 3) }).collect::<Vec<_>>();
        assert!(check_plan(&Plan { slides: twelve("background"), ..Default::default() }, "standard").is_empty());
        // the same title twice is sent back: a title says what its own slide tells
        assert!(check_plan(&Plan { slides: (0..12).map(|_| ps("background", 3)).collect(), ..Default::default() }, "standard").iter().any(|x| x.contains("already has this title")));
        // equations: two a slide with three bullets; the rest goes to a second slide
        let mut q = Plan { slides: vec![PlanSlide { role: "method".into(), title: "Details".into(), bullets: (0..5).map(|i| format!("Line {i}")).collect(), equations: vec!["eq1".into(), "eq2".into(), "eq3".into()], ..Default::default() }], ..Default::default() };
        assert!(check_plan(&q, "short").iter().any(|x| x.contains("3 equations")));
        enforce_limits(&mut q);
        assert_eq!(q.slides.iter().map(|s| (s.bullets.len(), s.equations.len())).collect::<Vec<_>>(), [(3, 2), (2, 1)]);
        // a tall table leaves room for fewer lines: the others go to the notes, said so
        let m = Material { tables: vec![crate::todeck::source::Fig { id: "tab1".into(), grid: Some(vec![vec!["a".to_string(), "b".into()]; 8]), ..Default::default() }], ..Default::default() };
        let mut r = Plan { slides: vec![PlanSlide { role: "results".into(), title: "Results".into(), table: "tab1".into(), bullets: vec!["One".into(), "Two".into(), "Three".into()], takeaway: "Ours wins".into(), notes: "Say this.".into(), ..Default::default() }], ..Default::default() };
        let notes = fit_under_tables(&mut r, &m);
        assert_eq!((r.slides[0].bullets.len(), r.slides[0].notes.as_str(), notes.len()), (2, "Say this.\nThree", 1));
    }

    #[test]
    fn symbol_readings_note_shape_and_unexplained_tables_are_sent_back_then_reported() {
        assert!(reads_symbols("where $x$ denotes the input") && reads_symbols("Where N represents the count") && reads_symbols("其中 $x$ 表示輸入"));
        assert!(!reads_symbols("Where the model fails: small lesions") && !reads_symbols("With two stages, the model is the best") && !reads_symbols("Where $x$ is large, the loss saturates"));
        assert!(notes_shape_ok("This page covers the inputs.\n1. The first input comes from the scan, split by side.\n2) The second, $f(a,b,c)$, combines both."));
        assert!(notes_shape_ok(""), "empty notes are not judged here");
        for bad in ["One sentence, two clauses, three commas.\n1. Item", "1. Starts with an item\n2. Next", "Just one sentence.", "Opening line.\nNot numbered", "Opening line.\n1. One\nloose line"] {
            assert!(!notes_shape_ok(bad), "{bad}");
        }
        let ok = |i: usize| PlanSlide { role: "method".into(), title: format!("Method {i}"), bullets: vec!["Plain line".into()], flow: vec!["a".into(), "b".into()], ..Default::default() };
        let mut p = Plan { slides: (0..12).map(ok).collect(), ..Default::default() };
        assert!(check_plan(&p, "standard").is_empty(), "{:?}", check_plan(&p, "standard"));
        p.slides[0] = PlanSlide { role: "cover".into(), title: "Paper".into(), notes: "Hello, everyone, today one paper.".into(), ..Default::default() };
        assert!(check_plan(&p, "standard").is_empty(), "the cover's greeting is not judged");
        p.slides[1].bullets.push("where $x$ denotes the input".into());
        p.slides[2].notes = "No list here, just prose, many commas.".into();
        p.slides[3] = PlanSlide { role: "results".into(), title: "Results".into(), table: "tab1".into(), takeaway: "Ours wins".into(), ..Default::default() };
        p.slides[4] = PlanSlide { role: "ablation".into(), title: "Ablation".into(), figure: "fig2".into(), takeaway: "Each part helps".into(), notes: "How to read the chart.\n1. Blue is ours.".into(), ..Default::default() };
        let why = check_plan(&p, "standard");
        assert_eq!(why.len(), 3, "{why:?}");
        assert!(why[0].contains("Slide 2") && why[0].contains("only reads the symbols"));
        assert!(why[1].contains("Slide 3") && why[1].contains("numbered list"));
        assert!(why[2].contains("Slide 4") && why[2].contains("what each row is"));
        let notes = enforce_limits(&mut p);
        assert!(notes.iter().any(|n| n.contains("念符號")) && notes.iter().any(|n| n.contains("一句開場")) && notes.iter().any(|n| n.contains("每一列")), "every one left is a warning: {notes:?}");
    }

    #[test]
    fn the_prompt_carries_the_slide_and_notes_rules() {
        let (system, _) = prompt(&Material { title: "x".into(), ..Default::default() }, "standard", "en", None);
        for rule in [
            "One thing per slide",
            "Each input quantity or variable is its own bullet",
            "one bullet says what the rows are",
            "how to read it (what each panel shows",
            "A picture earns its space",
            "which part of the pipeline is trained",
            "Each equation stays with its own explanation",
            "full name, its formula or rule, and the reason",
            "No \"where $x$ denotes",
            "Spread the content evenly",
            "a detail slide (one input, one definition, one step) may leave it empty",
            NOTES_SHAPE,
        ] {
            assert!(system.contains(rule), "{rule}");
        }
        assert!(NOTES_SHAPE.contains("opening sentence with at most one comma") && NOTES_SHAPE.contains("which observed values") && NOTES_SHAPE.contains("overview slide's notes carry no numbers") && NOTES_SHAPE.contains("give the reason"));
        assert!(notes_rule("zh").contains("technical and medical terms"));
    }

    #[test]
    fn material_without_a_picture_and_repeats_leave_the_slide_with_a_note() {
        use crate::todeck::source::{Fig, Img};
        let img = || Some(Img { bytes: vec![], file: String::new(), ext: "png".into(), w: 10, h: 10 });
        let m = Material { figures: vec![Fig { id: "fig1".into(), image: img(), ..Default::default() }, Fig { id: "fig2".into(), ..Default::default() }, Fig { id: "fig3".into(), image: img(), ..Default::default() }], ..Default::default() };
        let ps = |role: &str, fig: &str| PlanSlide { role: role.into(), title: role.into(), figure: fig.into(), ..Default::default() };
        let mut p = Plan { slides: vec![ps("overview", "fig1"), ps("method", "fig1"), ps("results", "fig2"), ps("visual", "fig3"), ps("ablation", "fig3"), ps("opinion", "fig1")], ..Default::default() };
        let notes = drop_unusable(&mut p, &m);
        assert_eq!(p.slides.iter().map(|s| s.figure.as_str()).collect::<Vec<_>>(), ["fig1", "fig1", "", "fig3", "", ""], "only the main figure repeats, on its walk-through");
        assert_eq!(notes.len(), 3, "{notes:?}");
        let (_, user) = prompt(&m, "standard", "en", None);
        assert!(user.contains("fig2 [UNAVAILABLE"), "the planner is told what cannot be shown");
    }
}

#[cfg(test)]
mod brief_tests {
    use super::*;

    #[test]
    fn the_brief_is_a_block_of_the_prompt_and_an_empty_one_changes_nothing() {
        let m = Material { title: "Synthetic grading".into(), abstract_text: "We grade synthetic lesions.".into(), ..Default::default() };
        let (_, user) = prompt(&m, "standard", "en", None);
        assert_eq!(brief_block(&[]), "");
        assert_eq!(brief_block(&["  ".into(), String::new()]), "", "blank lines are no brief");
        assert_eq!(format!("{user}{}", brief_block(&[])), user, "an empty brief leaves the request byte-identical");
        let b = brief_block(&["Our earlier two-stage grader is the predecessor".into(), "Mention the lab's open dataset".into()]);
        assert!(b.contains("## What only the presenter can say") && b.contains("- Our earlier two-stage grader is the predecessor\n- Mention the lab's open dataset"), "{b}");
    }

    #[test]
    fn a_brief_line_no_slide_carries_is_reported() {
        let s = |bullets: &[&str], notes: &str| PlanSlide { role: "background".into(), title: "T".into(), bullets: bullets.iter().map(|x| x.to_string()).collect(), notes: notes.into(), ..Default::default() };
        let p = Plan { slides: vec![s(&["Our earlier grader used one stage"], ""), s(&["Results"], "This page shows results.\n1. 我們先前的分級器只有一個階段")], ..Default::default() };
        let brief = vec!["Our earlier one-stage grader is the predecessor".to_string(), "先前的分級器".to_string(), "Mention the public synthetic dataset".to_string(), "  ".to_string()];
        assert_eq!(brief_missing(&p, &brief), ["Mention the public synthetic dataset"], "half of a line's words on one slide carry it; notes count");
        assert_eq!(brief_problems(&p, &brief).len(), 1);
        assert_eq!(brief_warning("Mention the public synthetic dataset"), "補充的「Mention the public synthetic dataset」沒有放進大綱");
    }
}

#[cfg(test)]
mod pending_tests {
    use super::*;

    /// An L-Paper draft with 待補 marks: the slides' material shows them as marks, the
    /// planner is told to keep them, and a table cell on a slide reads `[pending]`.
    #[test]
    fn a_draft_with_pending_results_keeps_its_marks() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(
            d.path().join("main.tex"),
            "\\documentclass{article}\n\\input{pending}\n\\title{Weighted frames}\n\\begin{document}\n\\maketitle\n\\begin{abstract}\nWeighting holds on a second site\\pendingdep{P1}.\n\\end{abstract}\n\
\\section{Results}\nExternal Dice is \\pending{P1}{external Dice}, which keeps the ranking\\pendingdep{P1}.\n\n\
\\begin{table}\n\\caption{Dice per site.}\\label{tab:site}\n\\begin{tabular}{lcc}\nMethod & Internal & External \\\\\nOurs & 0.72 & \\pendingcell{P1}{Ours / External} \\\\\nLate & -0.11 \\ensuremath{\\pm} 0.01 & 999 \\\\\n\\end{tabular}\n\\end{table}\n\\end{document}\n",
        )
        .unwrap();
        let m = super::super::source::from_latex(d.path(), &d.path().join("cache")).unwrap();
        let text: String = m.sections.iter().map(|(_, t)| t.clone()).collect();
        assert!(text.contains("[pending: external Dice]") && !text.contains("pendingdep") && !text.contains("P1external"), "{text}");
        assert!(text.contains("keeps the ranking [pending]."), "a dependent sentence stays marked: {text}");
        assert!(m.abstract_text.contains("second site [pending]."), "the abstract too: {}", m.abstract_text);
        let grid = m.tables[0].grid.as_ref().unwrap();
        assert_eq!(grid[1], ["Ours", "0.72", "[pending]"]);
        assert_eq!(grid[2], ["Late", "-0.11 ± 0.01", "[pending]"], "the 999 of a submission is no result");
        assert!(m.warnings.iter().any(|w| w.contains("2 格")), "{:?}", m.warnings);
        let (system, user) = prompt(&m, "standard", "en", None);
        assert!(system.contains(PENDING_RULE) && user.contains("| Ours | 0.72 | [pending] |"));
        let plain = super::super::source::Material { title: "x".into(), ..Default::default() };
        assert!(!prompt(&plain, "standard", "en", None).0.contains(PENDING_RULE), "no marks, no rule");
    }
}

#[cfg(test)]
mod layout_tests {
    use super::*;
    use crate::todeck::figparts::{FigureParts, Part};

    fn three(by: &str) -> FigureParts {
        FigureParts { figure: "fig1".into(), split: true, axis: "x".into(), cuts: vec![1.0 / 3.0, 2.0 / 3.0], parts: (0..3).map(|i| Part { label: format!("P{i}"), about: String::new() }).collect(), slides: vec![], by: by.into(), why: String::new() }
    }

    #[test]
    fn the_pairing_follows_its_equations_and_lines_through_every_cut() {
        let mut s = PlanSlide { role: "loss".into(), bullets: vec!["a".into(), "".into(), "c".into()], equations: vec!["eq1".into(), "eq99".into(), "eq2".into()], explains: vec![3, 1, 1], ..Default::default() };
        assert_eq!((s.explained_by(0), s.explained_by(1)), (Some(2), None), "a bullet named for two equations pairs neither");
        // an equation the paper does not have goes with its pairing; an empty bullet shifts the numbers
        s.retain_equations(|e| e != "eq99");
        assert_eq!((s.equations.clone(), s.explains.clone()), (vec!["eq1".to_string(), "eq2".into()], vec![3, 1]));
        s.retain_bullets(|b| !b.is_empty());
        assert_eq!((s.bullets.len(), s.explains.clone(), s.explained_by(0), s.explained_by(1)), (2, vec![2, 1], Some(1), Some(0)));
        assert!(s.unpaired().is_empty());
        // the bullet goes: its equation is unpaired, the other keeps its line
        s.retain_bullets(|b| b != "a");
        assert_eq!((s.explains.clone(), s.unpaired()), (vec![1, 0], vec![1]));
        // lines cut from the end
        let mut t = PlanSlide { bullets: vec!["a".into()], equations: vec!["eq1".into()], explains: vec![4, 2], ..Default::default() };
        t.fix_explains();
        assert_eq!(t.explains, [0]);
        // the plan as the model wrote it: cleaned with the material, split over the limits
        let m = Material { equations: vec![crate::todeck::source::Eq { id: "eq1".into(), latex: "a=b".into(), ..Default::default() }], ..Default::default() };
        let p = Plan { slides: vec![PlanSlide { role: "loss".into(), title: "Loss".into(), bullets: vec!["Fig. 2".into(), "Why".into()], equations: vec!["eq99".into(), "eq1".into()], explains: vec![1, 2], ..Default::default() }], ..Default::default() };
        let p = clean_plan(p, &m);
        assert_eq!((p.slides[1].bullets.clone(), p.slides[1].equations.clone(), p.slides[1].explains.clone()), (vec!["Why".to_string()], vec!["eq1".to_string()], vec![1]));
        // no pairing, or a wrong one, is sent back; a slide of equations without lines has nothing to pair
        let ok = |i: usize| PlanSlide { role: "loss".into(), title: format!("Loss {i}"), bullets: vec!["Line".into()], equations: vec!["eq1".into()], explains: vec![1], ..Default::default() };
        let mut q = Plan { slides: (0..12).map(ok).collect(), ..Default::default() };
        assert!(check_plan(&q, "standard").is_empty(), "{:?}", check_plan(&q, "standard"));
        q.slides[1].explains = vec![];
        q.slides[2].explains = vec![5];
        q.slides[3].bullets.clear();
        q.slides[3].explains.clear();
        let why = check_plan(&q, "standard");
        assert!(why.len() == 2 && why[0].contains("Slide 2") && why[0].contains("`explains`") && why[1].contains("Slide 3"), "{why:?}");
    }

    #[test]
    fn a_part_or_trained_parts_the_figure_does_not_have_leave_the_slide_with_a_note() {
        let s = |role: &str, title: &str| PlanSlide { role: role.into(), title: title.into(), bullets: vec!["Line".into()], ..Default::default() };
        let plan = || Plan {
            slides: vec![
                PlanSlide { part: 2, ..s("method", "Good part") },
                PlanSlide { part: 4, ..s("method", "No such part") },
                PlanSlide { part: 1, figure: "fig2".into(), ..s("visual", "Own figure") },
                PlanSlide { trained: vec![1, 2], ..s("training", "Trained") },
            ],
            ..Default::default()
        };
        let model = three("model");
        let mut p = plan();
        assert_eq!(part_problems(&p, Some(&model)).len(), 2, "{:?}", part_problems(&p, Some(&model)));
        let notes = settle_parts(&mut p, Some(&model), false);
        assert_eq!((p.slides[0].part, p.slides[1].part, p.slides[2].part, p.slides[3].trained.clone()), (2, 0, 0, vec![1, 2]));
        assert!(notes.len() == 2 && notes[0].contains("No such part") && notes[0].contains("架構圖沒有第 4 段（共 3 段）") && notes[1].contains("Own figure"), "{notes:?}");
        // an unknown trained part, every part trained, none named: the usual layout, each said
        for (trained, word) in [(vec![2, 5], "架構圖沒有第 5 段"), (vec![1, 2, 3], "每一段都訓練"), (vec![], "沒有指出訓練的是架構圖的哪一段")] {
            let mut p = plan();
            p.slides[3].trained = trained;
            let notes = settle_parts(&mut p, Some(&model), false);
            assert!(p.slides[3].trained.is_empty() && notes.iter().any(|n| n.contains("Trained") && n.contains(word)), "{word}: {notes:?}");
        }
        // an equal split is a guessed box, a figure cut again no longer has the parts the plan named, no parts at all
        for (parts, recut, word) in [(Some(three("equal")), false, "平均切的"), (Some(three("model")), true, "重新分段"), (None, false, "沒有分段")] {
            let mut p = plan();
            let notes = settle_parts(&mut p, parts.as_ref(), recut);
            assert!(p.slides.iter().all(|s| s.part == 0 && s.trained.is_empty()), "{word}");
            assert!(notes.iter().filter(|n| n.contains(word)).count() >= 2, "{word}: {notes:?}");
        }
        // the trained parts take the figure's room: the settings table gets its own slide, said so
        let mut p = plan();
        p.slides[3].kv = vec![vec!["Epochs".into(), "30".into()]];
        assert!(check_plan(&p, "standard").iter().any(|x| x.contains("carries no kv")));
        let notes = enforce_limits(&mut p);
        assert_eq!((p.slides[3].kv.len(), p.slides[4].kv.len(), p.slides[4].title.as_str(), p.slides[4].role.as_str()), (0, 1, "Trained (2)", "training"));
        assert!(notes.iter().any(|n| n.contains("設定表拆到下一頁")), "{notes:?}");
        // cleaning: trained only on the training slide, no part on a walk-through or the overview
        let m = Material::default();
        let c = clean_plan(Plan { slides: vec![PlanSlide { part: 1, trained: vec![2, 2, 0, 1], ..s("training", "T") }, PlanSlide { part: 1, trained: vec![1], module: 2, ..s("method", "W") }, PlanSlide { part: 2, ..s("overview", "O") }], ..Default::default() }, &m);
        assert_eq!((c.slides[1].part, c.slides[1].trained.clone(), c.slides[2].part, c.slides[2].trained.len(), c.slides[3].part), (1, vec![1, 2], 0, 0, 0));
        assert!(has_visual(&PlanSlide { part: 1, ..Default::default() }) && has_visual(&PlanSlide { trained: vec![1], ..Default::default() }));
        // a plan that names the main figure AND a part of it: the part stands, the figure is implied
        let m = Material { figures: vec![crate::todeck::source::Fig { id: "fig1".into(), ..Default::default() }], ..Default::default() };
        let mut c = clean_plan(Plan { slides: vec![PlanSlide { figure: "fig1".into(), ..s("overview", "O") }, PlanSlide { figure: "fig1".into(), part: 2, ..s("loss", "L") }, PlanSlide { figure: "fig1".into(), trained: vec![1], ..s("training", "T") }], ..Default::default() }, &m);
        assert_eq!((c.slides[2].figure.as_str(), c.slides[2].part, c.slides[3].figure.as_str()), ("", 2, ""));
        assert!(settle_parts(&mut c, Some(&model), false).is_empty() && c.slides[2].part == 2 && c.slides[3].trained == [1]);
        // a part slide over the line limit: its second half keeps the part
        let mut long = Plan { slides: vec![PlanSlide { part: 2, bullets: (0..5).map(|i| format!("Line {i}")).collect(), ..s("method", "Long") }], ..Default::default() };
        enforce_limits(&mut long);
        assert_eq!(long.slides.iter().map(|s| (s.part, s.bullets.len())).collect::<Vec<_>>(), [(2, 3), (2, 2)]);
    }

    #[test]
    fn the_planner_is_told_the_three_fields() {
        let m = Material { title: "x".into(), ..Default::default() };
        let (with, _) = prompt(&m, "standard", "en", Some(&three("model")));
        for rule in ["part = the part's number", "Only these 3 parts exist", "trained = the numbers of the parts whose weights are trained", "A training slide with trained has kv = []", "explains = for each equation in order the number (1-based) of the bullet that explains it", "For a part of the main figure set part instead"] {
            assert!(with.contains(rule), "{rule}");
        }
        let (without, _) = prompt(&m, "standard", "en", None);
        assert!(without.contains("explains = for each equation") && !without.contains("trained =") && !without.contains("part = the part"), "no parts, no part fields");
        let props = &schema()["properties"]["slides"]["items"]["properties"];
        assert!(props["part"]["type"] == "integer" && props["trained"]["type"] == "array" && props["explains"]["type"] == "array");
    }

    #[test]
    fn unfamiliar_terms_and_audience_reach_the_plan_prompt() {
        assert_eq!(unfamiliar_terms_block(&[]), "");
        let many: Vec<String> = (1..=15).map(|i| format!("Term{i}")).collect();
        let blk = unfamiliar_terms_block(&many);
        assert!(blk.contains("## Terms the presenter is still learning"), "{blk}");
        assert!(blk.contains("Term1, Term2") && blk.contains("Term12") && !blk.contains("Term13"), "capped at 12: {blk}");
        assert!(blk.contains("plain-language reminder"));

        assert_eq!(audience_rule(None), "");
        assert_eq!(audience_rule(Some("")), "");
        assert!(audience_rule(Some("lab")).contains("lab group meeting"));
        assert!(audience_rule(Some("conference")).contains("conference"));
        assert!(audience_rule(Some("seminar")).contains("seminar"));
        assert!(audience_rule(Some("defense")).contains("defense"));
    }

    #[test]
    fn retry_improves_rejects_regressions_in_critical_invariants() {
        let slide = |i: usize| PlanSlide {
            role: "method".into(),
            title: format!("Method {i}"),
            bullets: vec!["Short line".into()],
            flow: vec!["Step A".into(), "Step B".into()],
            ..Default::default()
        };
        let brief = vec!["Mention our earlier one-stage grader".to_string()];

        // Base plan: 12 slides (in range 10..=15), covers brief, valid explains, 3 minor bullet-length issues.
        let mut old = Plan { slides: (0..12).map(slide).collect(), ..Default::default() };
        old.slides[1].notes = "Opening line.\n1. Mention our earlier one-stage grader.".into();
        old.slides[2].equations = vec!["eq1".into()];
        old.slides[2].explains = vec![1];
        for i in 3..6 {
            old.slides[i].bullets[0] = "x".repeat(limit::BULLET_VISUAL + 5);
        }

        // Case 1: Retry fixes the 3 long bullets by shrinking deck to 8 slides (OUT of 10..=15!).
        // Raw problems dropped from 3 to 1, but slide_count regressed -> MUST BE REJECTED.
        let mut regressed_count = old.clone();
        regressed_count.slides.truncate(8);
        for i in 3..6 {
            regressed_count.slides[i].bullets[0] = "Short".into();
        }
        assert!(!retry_improves(&old, &regressed_count, "standard", None, &brief));

        // Case 2: Retry fixes 3 long bullets but drops the brief point -> MUST BE REJECTED.
        let mut regressed_brief = old.clone();
        regressed_brief.slides[1].notes.clear();
        for i in 3..6 {
            regressed_brief.slides[i].bullets[0] = "Short".into();
        }
        assert!(!retry_improves(&old, &regressed_brief, "standard", None, &brief));

        // Case 3: Retry fixes 3 long bullets but breaks `explains` pairing -> MUST BE REJECTED.
        let mut regressed_explains = old.clone();
        regressed_explains.slides[2].explains.clear();
        for i in 3..6 {
            regressed_explains.slides[i].bullets[0] = "Short".into();
        }
        assert!(!retry_improves(&old, &regressed_explains, "standard", None, &brief));

        // Case 4: Genuine fix keeping all critical invariants -> ACCEPTED.
        let mut good = old.clone();
        for i in 3..6 {
            good.slides[i].bullets[0] = "Short".into();
        }
        assert!(retry_improves(&old, &good, "standard", None, &brief));
    }
}

#[cfg(test)]
mod lab_tests {
    use super::*;

    fn study() -> Material {
        Material {
            lab: true,
            abstract_text: "Over 12,000 cars in 2031; the change was −2.10 °C.".into(),
            sections: vec![("E1 Trees".into(), "Result: 4.31 ± 0.42 °C".into())],
            tables: vec![crate::todeck::source::Fig { id: "tab1".into(), grid: Some(vec![vec!["Cooling".into()], vec!["6.87 ± 0.55".into()]]), ..Default::default() }],
            ..Default::default()
        }
    }

    fn unknown(line: &str) -> Vec<String> {
        let p = Plan { slides: vec![PlanSlide { bullets: vec![line.into()], ..Default::default() }], ..Default::default() };
        unknown_numbers(&p, &study(), &[]).into_iter().flat_map(|(_, n)| n).collect()
    }

    #[test]
    fn invented_numbers_are_caught() {
        for (line, bad) in [("Cooling of 3.2 °C", "3.2"), ("45% cooler", "45%"), ("5 °C cooler", "5"), ("Sampled 37 roads", "37"), ("$7.5$ ms", "7.5"), ("A 2x gain", "2"), ("Warmed by -4.31", "-4.31")] {
            assert_eq!(unknown(line), [bad], "{line}");
        }
        let s = PlanSlide { notes: "3.2".into(), cards: vec![vec!["a".into(), "9.9".into()]], diagram: "fig a\n  n: box \"8.8\"".into(), ..Default::default() };
        let p = Plan { slides: vec![PlanSlide::default(), s], ..Default::default() };
        assert_eq!(unknown_numbers(&p, &study(), &[]), [(1, vec!["3.2".to_string(), "9.9".into(), "8.8".into()])]);
        assert!(unknown_numbers(&p, &study(), &["3.2 and 9.9 and 8.8".into()]).is_empty());
    }

    #[test]
    fn counts_names_and_other_spellings_are_not_numbers_to_check() {
        for line in [
            "Two of 3 experiments, 20 roads, the 1st and 25th run",
            "In 2026, E1 and T2 with ResNet-50, $x_{21}$ and CO2",
            "See slide 24, Table 33 and 第 45 張",
            "4.310 ± 0.420 and 6.87, 12000 or 12,000 cars",
            "Changed -2.1, −2.10 or by 2.1",
            "1. Both rows, E1–E3",
        ] {
            assert!(unknown(line).is_empty(), "{line}: {:?}", unknown(line));
        }
    }

    #[test]
    fn a_study_is_never_called_a_published_paper() {
        // words that would make another source a proposal
        let m = Material { lab: true, title: "研究計畫".into(), abstract_text: "計畫 藍圖 提案".into(), ..Default::default() };
        let (system, _) = prompt(&m, "standard", "en", None);
        assert!(system.contains("The study is not a paper") && system.contains("marked planned has no result"), "{system}");
        assert!(!system.contains("about one research paper") && !system.contains("研究計畫簡報"));
    }
}
