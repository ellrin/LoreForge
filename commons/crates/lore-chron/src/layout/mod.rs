//! Dashboard specs (docs/l-chron.md §7, §8). The model only writes JSON; the screen only
//! draws blocks registered here, and blocks only read data through the fixed API.
//! Adding a block = one [`BlockDef`] row here + one `web/blocks/<kind>.js`.

use crate::types::*;
use serde::{Deserialize, Serialize};
use serde_json::Value;

type Params = serde_json::Map<String, Value>;

/// Which list of the project a reference parameter must come from.
#[derive(Clone, Copy)]
pub enum RefKind {
    Milestone,
    Series,
    Folder,
    Anchor,
}

/// One parameter of a block and how it is checked.
#[derive(Clone, Copy)]
pub enum Param {
    /// A string naming a known milestone / series / folder / anchor; `true` = required.
    Ref(&'static str, RefKind, bool),
    /// An optional string out of a fixed list.
    OneOf(&'static str, &'static [&'static str]),
    /// An optional integer in `lo..=hi`.
    IntRange(&'static str, u64, u64),
    /// A string of at most `max` characters; `true` = required.
    Text(&'static str, usize, bool),
    /// An optional parameter that can only be `true`.
    Flag(&'static str),
    /// An optional object whose own parameters are checked the same way.
    Object(&'static str, &'static [Param]),
}

impl Param {
    fn name(&self) -> &'static str {
        match self {
            Param::Ref(n, ..) | Param::OneOf(n, _) | Param::IntRange(n, ..) | Param::Text(n, ..) | Param::Flag(n) | Param::Object(n, _) => n,
        }
    }
}

/// What a block may say: its parameters and how to check them.
pub struct BlockDef {
    pub kind: &'static str,
    /// One line for the model's prompt (what the block shows, its parameters).
    pub doc: &'static str,
    pub params: &'static [Param],
    /// Names of which exactly one must be given (`series` or `entries`).
    pub exactly_one: &'static [&'static str],
    /// Needs the project to have a hero picture.
    pub needs_hero: bool,
}

const RANGE_SHORT: &[&str] = &["90d", "1y"];
const PERIODS: &[&str] = &["day", "week", "month"];

/// The block registry (docs/l-chron.md §8.1).
pub static BLOCKS: &[BlockDef] = &[
    BlockDef { kind: "hero", doc: "主視覺與錨點拉線", params: &[], exactly_one: &[], needs_hero: true },
    BlockDef {
        kind: "milestones",
        doc: "里程碑樹：root?, depth?, show?",
        params: &[Param::Ref("root", RefKind::Milestone, false), Param::IntRange("depth", 1, 5), Param::OneOf("show", &["pct", "pct+status"])],
        exactly_one: &[],
        needs_hero: false,
    },
    BlockDef { kind: "ring", doc: "一個里程碑的進度環：milestone", params: &[Param::Ref("milestone", RefKind::Milestone, true)], exactly_one: &[], needs_hero: false },
    BlockDef {
        kind: "timeline",
        doc: "時間軸：range (7d|30d|90d|1y), filter?",
        params: &[
            Param::OneOf("range", &["7d", "30d", "90d", "1y"]),
            Param::Object("filter", &[Param::Ref("milestone", RefKind::Milestone, false), Param::Text("tag", 200, false), Param::Ref("folder", RefKind::Folder, false)]),
        ],
        exactly_one: &[],
        needs_hero: false,
    },
    BlockDef {
        kind: "heatmap",
        doc: "月曆熱度：series 或 entries, range",
        params: &[Param::Ref("series", RefKind::Series, false), Param::Flag("entries"), Param::OneOf("range", RANGE_SHORT)],
        exactly_one: &["series", "entries"],
        needs_hero: false,
    },
    BlockDef {
        kind: "series",
        doc: "數值圖：series, period, chart (line|bar|area)",
        params: &[Param::Ref("series", RefKind::Series, true), Param::OneOf("period", PERIODS), Param::OneOf("chart", &["line", "bar", "area"])],
        exactly_one: &[],
        needs_hero: false,
    },
    BlockDef {
        kind: "feed",
        doc: "動態：folder, limit",
        params: &[Param::Ref("folder", RefKind::Folder, true), Param::IntRange("limit", 1, 50)],
        exactly_one: &[],
        needs_hero: false,
    },
    BlockDef { kind: "digest", doc: "摘要：period (day|week|month)", params: &[Param::OneOf("period", PERIODS)], exactly_one: &[], needs_hero: false },
    BlockDef {
        kind: "countdown",
        doc: "倒數：anchor 或 milestone",
        params: &[Param::Ref("anchor", RefKind::Anchor, false), Param::Ref("milestone", RefKind::Milestone, false)],
        exactly_one: &["anchor", "milestone"],
        needs_hero: false,
    },
    BlockDef { kind: "checklist", doc: "勾選清單：milestone", params: &[Param::Ref("milestone", RefKind::Milestone, true)], exactly_one: &[], needs_hero: false },
    BlockDef { kind: "sources", doc: "來源狀態", params: &[], exactly_one: &[], needs_hero: false },
    BlockDef { kind: "note", doc: "一段純文字：text", params: &[Param::Text("text", 500, true)], exactly_one: &[], needs_hero: false },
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

// ───────────────────────────── table-driven checks ─────────────────────────────

fn check_params(p: &Params, defs: &[Param], ctx: &Ctx, prefix: &str, out: &mut Vec<String>) {
    for k in p.keys() {
        if prefix.is_empty() && (k == "type" || k == "span") {
            continue;
        }
        if !defs.iter().any(|d| d.name() == k) {
            out.push(format!("未知參數「{prefix}{k}」"));
        }
    }
    for d in defs {
        let name = d.name();
        let label = format!("{prefix}{name}");
        let v = p.get(name);
        match *d {
            Param::Ref(_, kind, required) => {
                let (known, what): (&[String], &str) = match kind {
                    RefKind::Milestone => (&ctx.milestones, "里程碑"),
                    RefKind::Series => (&ctx.series, "數列"),
                    RefKind::Folder => (&ctx.folders, "資料夾"),
                    RefKind::Anchor => (&ctx.anchors, "錨點"),
                };
                match v {
                    None if required => out.push(format!("缺少參數「{label}」")),
                    None => {}
                    Some(v) => match v.as_str() {
                        Some(s) if known.iter().any(|k| k == s) => {}
                        Some(s) => out.push(format!("參數「{label}」指向不存在的{what}：{s}")),
                        None => out.push(format!("參數「{label}」必須是文字")),
                    },
                }
            }
            Param::OneOf(_, options) => {
                if let Some(v) = v
                    && !v.as_str().is_some_and(|s| options.contains(&s))
                {
                    out.push(format!("參數「{label}」必須是 {} 其中之一", options.join("、")));
                }
            }
            Param::IntRange(_, lo, hi) => {
                if let Some(v) = v
                    && !v.as_u64().is_some_and(|n| (lo..=hi).contains(&n))
                {
                    out.push(format!("參數「{label}」必須是 {lo} 到 {hi} 的整數"));
                }
            }
            Param::Text(_, max, required) => match v {
                None if required => out.push(format!("缺少參數「{label}」")),
                None => {}
                Some(v) => match v.as_str() {
                    Some(s) if s.chars().count() <= max => {}
                    Some(_) => out.push(format!("參數「{label}」不可超過 {max} 字")),
                    None => out.push(format!("參數「{label}」必須是文字")),
                },
            },
            Param::Flag(_) => {
                if v.is_some_and(|v| v != &Value::Bool(true)) {
                    out.push(format!("參數「{label}」只能是 true"));
                }
            }
            Param::Object(_, inner) => match v {
                None => {}
                Some(Value::Object(o)) => check_params(o, inner, ctx, &format!("{label}."), out),
                Some(_) => out.push(format!("參數「{label}」必須是物件")),
            },
        }
    }
}

fn check_block(def: &BlockDef, p: &Params, ctx: &Ctx) -> Vec<String> {
    let mut out = vec![];
    if def.needs_hero && !ctx.has_hero {
        out.push("這個專案沒有主視覺，不能放 hero 區塊".into());
    }
    check_params(p, def.params, ctx, "", &mut out);
    if !def.exactly_one.is_empty() && def.exactly_one.iter().filter(|k| p.contains_key(**k)).count() != 1 {
        out.push(format!("{}必須恰好給一個", def.exactly_one.iter().map(|k| format!("「{k}」")).collect::<Vec<_>>().join("與")));
    }
    out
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
            Some(d) => check_block(d, &b.params, ctx).into_iter().for_each(add),
        }
    }
    out
}

/// The one block catalogue used in prompts (from [`BLOCKS`]).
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
    /// The last round's layouts the author did not keep (sent as 「不要這樣」).
    pub avoid: Vec<Id>,
}

/// Plan the next round from the layouts so far, the last round shown and the ones the author
/// keeps. Kept ids must exist; unknown ones are an error.
pub fn next_round(all: &[LayoutMeta], shown: &[Id], keep: &[Id]) -> crate::Result<RoundPlan> {
    if let Some(k) = keep.iter().find(|k| !all.iter().any(|m| &m.id == *k)) {
        return Err(crate::Error::Invalid(format!("要保留的版面不存在：{k}")));
    }
    if keep.len() > 3 {
        return Err(crate::Error::Invalid("最多保留 3 個版面".into()));
    }
    let round = all.iter().map(|m| m.round).max().unwrap_or(0) + 1;
    let mut avoid: Vec<Id> = vec![];
    for id in shown {
        if !keep.contains(id) && !avoid.contains(id) {
            avoid.push(id.clone());
        }
    }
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
/// take the new position; parts no longer asked for are dropped. A new anchor without a
/// milestone inherits the old one's link for the same part.
pub fn merge_anchors(old: &[HeroAnchor], detected: &[HeroAnchor]) -> Vec<HeroAnchor> {
    detected
        .iter()
        .map(|d| {
            let prev = old.iter().find(|o| o.part == d.part);
            if let Some(o) = prev.filter(|o| o.manual) {
                return o.clone();
            }
            let mut a = d.clone();
            if a.milestone.is_none() {
                a.milestone = prev.and_then(|o| o.milestone.clone());
            }
            a
        })
        .collect()
}

/// The layout when there is none: a plain list (milestones, week digest, timeline).
pub fn fallback() -> Spec {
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

mod svg;

#[cfg(test)]
mod tests;
