//! P6 — dashboard specs (docs/l-chron.md §7, §8). The model only writes JSON; the screen only
//! draws blocks registered here, and blocks only read data through the fixed API.
//! Adding a block = one [`BlockDef`] here + one `web/blocks/<kind>.js`.

use crate::types::*;
use serde::{Deserialize, Serialize};

/// What a block may say: its parameters and how to check them.
pub struct BlockDef {
    pub kind: &'static str,
    /// One line for the model's prompt (what the block shows, its parameters).
    pub doc: &'static str,
    pub check: fn(&serde_json::Map<String, serde_json::Value>, &Ctx) -> Vec<String>,
}

/// The block registry. FROZEN list of kinds (docs/l-chron.md §8.1); P6 writes the checks.
pub static BLOCKS: &[BlockDef] = &[
    BlockDef { kind: "hero", doc: "主視覺與錨點拉線", check: check_hero },
    BlockDef { kind: "milestones", doc: "里程碑樹：root?, depth?, show?", check: check_milestones },
    BlockDef { kind: "ring", doc: "一個里程碑的進度環：milestone", check: check_ring },
    BlockDef { kind: "timeline", doc: "時間軸：range (7d|30d|90d|1y), filter?", check: check_timeline },
    BlockDef { kind: "heatmap", doc: "月曆熱度：series 或 entries, range", check: check_heatmap },
    BlockDef { kind: "series", doc: "數值圖：series, period, chart (line|bar|area)", check: check_series },
    BlockDef { kind: "feed", doc: "動態：folder, limit", check: check_feed },
    BlockDef { kind: "digest", doc: "摘要：period (day|week|month)", check: check_digest },
    BlockDef { kind: "countdown", doc: "倒數：anchor 或 milestone", check: check_countdown },
    BlockDef { kind: "checklist", doc: "勾選清單：milestone", check: check_checklist },
    BlockDef { kind: "sources", doc: "來源狀態", check: check_sources },
    BlockDef { kind: "note", doc: "一段純文字：text", check: check_note },
];

/// What ids a spec may refer to.
#[derive(Clone, Debug, Default)]
pub struct Ctx {
    pub milestones: Vec<Id>,
    pub series: Vec<Id>,
    pub folders: Vec<String>,
    pub anchors: Vec<String>,
    pub has_hero: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Issue {
    /// Block index, `None` for the whole spec.
    pub block: Option<usize>,
    pub message: String,
}

// ───────────────────────────── per-block checks ─────────────────────────────

type Params = serde_json::Map<String, serde_json::Value>;
use serde_json::Value;

/// Parameters outside `allowed` are issues.
fn unknown(p: &Params, allowed: &[&str], out: &mut Vec<String>) {
    for k in p.keys() {
        if k != "type" && k != "span" && !allowed.contains(&k.as_str()) {
            out.push(format!("未知參數「{k}」"));
        }
    }
}

/// An optional string parameter that must be one of `options`.
fn one_of(p: &Params, key: &str, options: &[&str], out: &mut Vec<String>) {
    if let Some(v) = p.get(key) {
        match v.as_str() {
            Some(s) if options.contains(&s) => {}
            _ => out.push(format!("參數「{key}」必須是 {} 其中之一", options.join("、"))),
        }
    }
}

/// A string parameter that must name a known value of `known` (`what` is for the message).
fn known_ref(p: &Params, key: &str, known: &[String], what: &str, required: bool, out: &mut Vec<String>) {
    match p.get(key) {
        None if required => out.push(format!("缺少參數「{key}」")),
        None => {}
        Some(v) => match v.as_str() {
            Some(s) if known.iter().any(|k| k == s) => {}
            Some(s) => out.push(format!("參數「{key}」指向不存在的{what}：{s}")),
            None => out.push(format!("參數「{key}」必須是文字")),
        },
    }
}

fn check_hero(p: &Params, ctx: &Ctx) -> Vec<String> {
    let mut o = vec![];
    unknown(p, &[], &mut o);
    if !ctx.has_hero {
        o.push("這個專案沒有主視覺，不能放 hero 區塊".into());
    }
    o
}

fn check_milestones(p: &Params, ctx: &Ctx) -> Vec<String> {
    let mut o = vec![];
    unknown(p, &["root", "depth", "show"], &mut o);
    known_ref(p, "root", &ctx.milestones, "里程碑", false, &mut o);
    if let Some(v) = p.get("depth") {
        if !v.as_u64().is_some_and(|d| (1..=5).contains(&d)) {
            o.push("參數「depth」必須是 1 到 5 的整數".into());
        }
    }
    one_of(p, "show", &["pct", "pct+status"], &mut o);
    o
}

fn check_ring(p: &Params, ctx: &Ctx) -> Vec<String> {
    let mut o = vec![];
    unknown(p, &["milestone"], &mut o);
    known_ref(p, "milestone", &ctx.milestones, "里程碑", true, &mut o);
    o
}

fn check_timeline(p: &Params, ctx: &Ctx) -> Vec<String> {
    let mut o = vec![];
    unknown(p, &["range", "filter"], &mut o);
    one_of(p, "range", &["7d", "30d", "90d", "1y"], &mut o);
    if let Some(f) = p.get("filter") {
        match f.as_object() {
            None => o.push("參數「filter」必須是物件".into()),
            Some(f) => {
                for k in f.keys() {
                    if !["milestone", "tag", "folder"].contains(&k.as_str()) {
                        o.push(format!("未知參數「filter.{k}」"));
                    }
                }
                known_ref(f, "milestone", &ctx.milestones, "里程碑", false, &mut o);
                known_ref(f, "folder", &ctx.folders, "資料夾", false, &mut o);
                if f.get("tag").is_some_and(|t| !t.is_string()) {
                    o.push("參數「filter.tag」必須是文字".into());
                }
            }
        }
    }
    o
}

fn check_heatmap(p: &Params, ctx: &Ctx) -> Vec<String> {
    let mut o = vec![];
    unknown(p, &["series", "entries", "range"], &mut o);
    if p.contains_key("series") == p.contains_key("entries") {
        o.push("「series」與「entries」必須恰好給一個".into());
    }
    known_ref(p, "series", &ctx.series, "數列", false, &mut o);
    if p.get("entries").is_some_and(|v| v != &Value::Bool(true)) {
        o.push("參數「entries」只能是 true".into());
    }
    one_of(p, "range", &["90d", "1y"], &mut o);
    o
}

fn check_series(p: &Params, ctx: &Ctx) -> Vec<String> {
    let mut o = vec![];
    unknown(p, &["series", "period", "chart"], &mut o);
    known_ref(p, "series", &ctx.series, "數列", true, &mut o);
    one_of(p, "period", &["day", "week", "month"], &mut o);
    one_of(p, "chart", &["line", "bar", "area"], &mut o);
    o
}

fn check_feed(p: &Params, ctx: &Ctx) -> Vec<String> {
    let mut o = vec![];
    unknown(p, &["folder", "limit"], &mut o);
    known_ref(p, "folder", &ctx.folders, "資料夾", true, &mut o);
    if let Some(v) = p.get("limit") {
        if !v.as_u64().is_some_and(|d| (1..=50).contains(&d)) {
            o.push("參數「limit」必須是 1 到 50 的整數".into());
        }
    }
    o
}

fn check_digest(p: &Params, _: &Ctx) -> Vec<String> {
    let mut o = vec![];
    unknown(p, &["period"], &mut o);
    one_of(p, "period", &["day", "week", "month"], &mut o);
    o
}

fn check_countdown(p: &Params, ctx: &Ctx) -> Vec<String> {
    let mut o = vec![];
    unknown(p, &["anchor", "milestone"], &mut o);
    if p.contains_key("anchor") == p.contains_key("milestone") {
        o.push("「anchor」與「milestone」必須恰好給一個".into());
    }
    known_ref(p, "anchor", &ctx.anchors, "錨點", false, &mut o);
    known_ref(p, "milestone", &ctx.milestones, "里程碑", false, &mut o);
    o
}

fn check_checklist(p: &Params, ctx: &Ctx) -> Vec<String> {
    let mut o = vec![];
    unknown(p, &["milestone"], &mut o);
    known_ref(p, "milestone", &ctx.milestones, "里程碑", true, &mut o);
    o
}

fn check_sources(p: &Params, _: &Ctx) -> Vec<String> {
    let mut o = vec![];
    unknown(p, &[], &mut o);
    o
}

fn check_note(p: &Params, _: &Ctx) -> Vec<String> {
    let mut o = vec![];
    unknown(p, &["text"], &mut o);
    match p.get("text") {
        None => o.push("缺少參數「text」".into()),
        Some(v) => match v.as_str() {
            Some(s) if s.chars().count() <= 500 => {}
            Some(_) => o.push("參數「text」不可超過 500 字".into()),
            None => o.push("參數「text」必須是文字".into()),
        },
    }
    o
}

// ───────────────────────────── spec ─────────────────────────────

/// Most blocks one spec may have.
const MAX_BLOCKS: usize = 16;

/// Every problem: unknown kind, bad span (1..=columns), unknown ids, a block wider than
/// `columns` (rows are packed left to right, so that is the only way a row overflows),
/// more than one hero, too many blocks (> 16). Empty = valid.
pub fn validate(spec: &Spec, ctx: &Ctx) -> Vec<Issue> {
    let mut out = vec![];
    let mut whole = |m: String| out.push(Issue { block: None, message: m });
    if spec.version != 1 {
        whole(format!("不支援的版本：{}（只支援 1）", spec.version));
    }
    if !(1..=24).contains(&spec.columns) {
        whole(format!("columns 必須是 1 到 24，目前是 {}", spec.columns));
    }
    if spec.blocks.len() > MAX_BLOCKS {
        whole(format!("區塊太多：{}（最多 {MAX_BLOCKS}）", spec.blocks.len()));
    }
    if spec.blocks.iter().filter(|b| b.kind == "hero").count() > 1 {
        whole("hero 區塊最多一個".into());
    }
    for (i, b) in spec.blocks.iter().enumerate() {
        let mut add = |m: String| out.push(Issue { block: Some(i), message: m });
        if b.span < 1 || b.span > spec.columns {
            add(format!("span 必須在 1 到 {} 之間，目前是 {}（一列放不下）", spec.columns, b.span));
        }
        match BLOCKS.iter().find(|d| d.kind == b.kind) {
            None => add(format!("未知的區塊種類「{}」", b.kind)),
            Some(d) => (d.check)(&b.params, ctx).into_iter().for_each(add),
        }
    }
    out
}

/// The prompt lines describing every block (from [`BLOCKS`]).
pub fn catalog_for_prompt() -> String {
    BLOCKS.iter().map(|b| format!("- {}: {}", b.kind, b.doc)).collect::<Vec<_>>().join("\n")
}

/// What the next generation round makes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RoundPlan {
    pub round: u32,
    pub keep: Vec<Id>,
    /// How many new layouts to make (3 − kept, at least 1).
    pub make: usize,
    /// Layouts turned down in this and earlier rounds (sent as 「不要這樣」), newest first, ≤ 6.
    pub avoid: Vec<Id>,
}

/// Plan the next round from the layouts so far, the ones the author keeps, and the last
/// round shown. Kept ids must exist; unknown ones are an error.
pub fn next_round(all: &[LayoutMeta], shown: &[Id], keep: &[Id]) -> crate::Result<RoundPlan> {
    if let Some(k) = keep.iter().find(|k| !all.iter().any(|m| &m.id == *k)) {
        return Err(crate::Error::Invalid(format!("要保留的版面不存在：{k}")));
    }
    if keep.len() > 3 {
        return Err(crate::Error::Invalid("最多保留 3 個版面".into()));
    }
    let round = all.iter().map(|m| m.round).max().unwrap_or(0) + 1;
    let mut avoid: Vec<Id> = vec![];
    let mut push = |id: &Id| {
        if !keep.contains(id) && !avoid.contains(id) {
            avoid.push(id.clone());
        }
    };
    shown.iter().for_each(&mut push);
    let mut newest: Vec<&LayoutMeta> = all.iter().collect();
    newest.sort_by(|a, b| b.created.cmp(&a.created).then(b.id.cmp(&a.id)));
    newest.iter().flat_map(|m| m.rejected.iter()).for_each(&mut push);
    avoid.truncate(6);
    Ok(RoundPlan { round, keep: keep.to_vec(), make: 3usize.saturating_sub(keep.len()).max(1), avoid })
}

/// Allow only `svg g path rect circle ellipse line polyline polygon text tspan defs
/// linearGradient radialGradient stop title` with presentation attributes; drop scripts,
/// `on*` attributes, `href`/`xlink:href`, `foreignObject`, `style` with `url(`. Errors when
/// nothing drawable is left.
pub fn sanitize_svg(svg: &str) -> crate::Result<String> {
    svg::sanitize(svg)
}

/// New detection merged with the old anchors: `manual` ones are kept as they are; others
/// take the new position; parts no longer asked for are dropped. Centre of `bbox` when x/y 0.
/// A new anchor without a milestone inherits the old one's link for the same part.
pub fn merge_anchors(old: &[HeroAnchor], detected: &[HeroAnchor]) -> Vec<HeroAnchor> {
    detected
        .iter()
        .map(|d| {
            let prev = old.iter().find(|o| o.part == d.part);
            if let Some(o) = prev.filter(|o| o.manual) {
                return o.clone();
            }
            let mut a = d.clone();
            if a.x == 0 && a.y == 0 {
                if let Some([ymin, xmin, ymax, xmax]) = a.bbox {
                    a.x = ((xmin as u32 + xmax as u32) / 2) as u16;
                    a.y = ((ymin as u32 + ymax as u32) / 2) as u16;
                }
            }
            if a.milestone.is_none() {
                a.milestone = prev.and_then(|o| o.milestone.clone());
            }
            a
        })
        .collect()
}

/// A starter's reference mapped onto the project's list: kept when the project knows it,
/// else the project value at the same position (or the last one); `None` when the project
/// has none of that kind.
fn map_ref(v: &str, starter: &[String], project: &[String]) -> Option<String> {
    if project.iter().any(|p| p == v) {
        return Some(v.to_string());
    }
    let idx = starter.iter().position(|s| s == v).unwrap_or(0);
    project.get(idx.min(project.len().saturating_sub(1))).cloned()
}

/// Rewrite `key` of `p` for the project. `required` references fail when the project has
/// none; optional ones are dropped then.
fn remap(p: &mut Params, key: &str, st: &[String], pr: &[String], required: bool) -> bool {
    let cur = p.get(key).and_then(|v| v.as_str()).map(str::to_string);
    let new = match cur {
        Some(v) => map_ref(&v, st, pr),
        None if required => pr.first().cloned(),
        None => return true,
    };
    match new {
        Some(n) => {
            p.insert(key.into(), Value::String(n));
            true
        }
        None => {
            p.remove(key);
            !required
        }
    }
}

/// Rewrite one starter block for the project, or `None` when it cannot be filled.
fn fill_block(b: &Block, sctx: &Ctx, project: &Ctx) -> Option<Block> {
    let mut out = b.clone();
    let p = &mut out.params;
    let ok = match b.kind.as_str() {
        "hero" => project.has_hero,
        "milestones" => remap(p, "root", &sctx.milestones, &project.milestones, false),
        "ring" | "checklist" => remap(p, "milestone", &sctx.milestones, &project.milestones, true),
        "series" => remap(p, "series", &sctx.series, &project.series, true),
        "feed" => remap(p, "folder", &sctx.folders, &project.folders, true),
        "heatmap" if p.contains_key("series") => remap(p, "series", &sctx.series, &project.series, true),
        "countdown" if p.contains_key("milestone") => remap(p, "milestone", &sctx.milestones, &project.milestones, true),
        "countdown" => remap(p, "anchor", &sctx.anchors, &project.anchors, true),
        "timeline" => {
            if let Some(Value::Object(f)) = p.get_mut("filter") {
                remap(f, "milestone", &sctx.milestones, &project.milestones, false);
                remap(f, "folder", &sctx.folders, &project.folders, false);
                if f.is_empty() {
                    p.remove("filter");
                }
            }
            true
        }
        _ => true,
    };
    ok.then_some(out)
}

fn plain_list() -> Spec {
    let b = |kind: &str, span: u32, extra: Option<(&str, &str)>| {
        let mut params = Params::new();
        if let Some((k, v)) = extra {
            params.insert(k.into(), Value::String(v.into()));
        }
        Block { kind: kind.into(), span, params }
    };
    Spec {
        version: 1,
        columns: 12,
        blocks: vec![b("milestones", 7, None), b("digest", 5, Some(("period", "week"))), b("timeline", 12, Some(("range", "30d")))],
    }
}

/// The fallback layout when there is none: the starter layout closest to the project
/// (shared blocks the project can fill), else a plain list (milestones, timeline, digest).
/// A starter needs at least 3 fillable blocks; its references are rewritten to the project's
/// and blocks that cannot be filled are dropped. The result always validates against `project`.
pub fn fallback(starters: &[(Spec, Ctx)], project: &Ctx) -> Spec {
    let mut best: Option<(usize, Spec)> = None;
    for (spec, sctx) in starters {
        let mut blocks: Vec<Block> = spec.blocks.iter().filter_map(|b| fill_block(b, sctx, project)).collect();
        let mut cand = Spec { version: 1, columns: spec.columns, blocks: vec![] };
        // Drop blocks the project still cannot take (second hero, bad params…), last first.
        loop {
            cand.blocks = blocks.clone();
            let bad = validate(&cand, project).iter().filter_map(|i| i.block).max();
            match bad {
                Some(i) => {
                    blocks.remove(i);
                }
                None => break,
            }
        }
        let score = cand.blocks.len();
        if score >= 3 && validate(&cand, project).is_empty() && best.as_ref().is_none_or(|(s, _)| score > *s) {
            best = Some((score, cand));
        }
    }
    best.map(|(_, s)| s).unwrap_or_else(plain_list)
}

mod svg;

#[cfg(test)]
mod tests;
