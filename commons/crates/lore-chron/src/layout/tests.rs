use super::*;
use serde_json::json;

fn ctx() -> Ctx {
    Ctx {
        milestones: vec!["m_a".into(), "m_b".into()],
        series: vec!["s_words".into()],
        folders: vec!["news".into()],
        anchors: vec!["目標日".into()],
        has_hero: false,
    }
}

fn spec(blocks: serde_json::Value) -> Spec {
    serde_json::from_value(json!({"version": 1, "columns": 12, "blocks": blocks})).unwrap()
}

fn msgs(s: &Spec, c: &Ctx) -> String {
    validate(s, c).iter().map(|i| i.message.clone()).collect::<Vec<_>>().join("|")
}

#[test]
fn validate_accepts_starter_spec() {
    // every starter layout validates against the ids and names its own files define
    let root = format!("{}/../../../private-example/LoreChron/starters", env!("CARGO_MANIFEST_DIR"));
    let mut seen = 0;
    for st in std::fs::read_dir(&root).unwrap().flatten() {
        let dir = st.path();
        let read = |f: &str| std::fs::read_to_string(dir.join(f)).unwrap_or_default();
        let toml_ids = |text: &str, key: &str, field: &str| -> Vec<String> {
            text.parse::<toml::Table>().ok().and_then(|t| t.get(key).and_then(|v| v.as_array()).cloned()).unwrap_or_default().iter().filter_map(|x| x.get(field).and_then(|v| v.as_str()).map(String::from)).collect()
        };
        let ms: Vec<serde_json::Value> = serde_json::from_str(&read("milestones.json")).unwrap_or_default();
        let layouts = dir.join("layouts");
        for l in std::fs::read_dir(&layouts).into_iter().flatten().flatten() {
            let s: Spec = serde_json::from_str(&std::fs::read_to_string(l.path().join("spec.json")).unwrap()).unwrap();
            let has_hero = ["hero.svg", "hero.png"].iter().any(|h| l.path().join(h).exists());
            let c = Ctx {
                milestones: ms.iter().filter_map(|m| m["id"].as_str().map(String::from)).collect(),
                series: toml_ids(&read("series.toml"), "series", "id"),
                folders: toml_ids(&read("sources.toml"), "source", "folder"),
                anchors: toml_ids(&read("starter.toml"), "anchor", "name"),
                has_hero,
            };
            assert_eq!(validate(&s, &c), vec![], "{}", l.path().display());
            seen += 1;
        }
    }
    assert!(seen >= 5, "one layout per starter at least");
}

#[test]
fn validate_unknown_kind_and_param() {
    let s = spec(json!([{"type": "pie", "span": 3}, {"type": "digest", "span": 3, "colour": "red"}]));
    let v = validate(&s, &ctx());
    assert_eq!(v.len(), 2);
    assert_eq!(v[0].block, Some(0));
    assert!(v[1].message.contains("colour"));
}

#[test]
fn validate_span_and_columns() {
    let s = spec(json!([{"type": "sources", "span": 0}, {"type": "sources", "span": 13}, {"type": "sources", "span": 12}]));
    let v = validate(&s, &ctx());
    assert_eq!(v.iter().filter_map(|i| i.block).collect::<Vec<_>>(), vec![0, 1]);
    let mut t = spec(json!([]));
    t.columns = 25;
    assert!(msgs(&t, &ctx()).contains("columns"));
    t.columns = 24;
    t.version = 2;
    assert!(msgs(&t, &ctx()).contains("版本"));
    let many = spec(json!((0..17).map(|_| json!({"type": "sources", "span": 1})).collect::<Vec<_>>()));
    assert!(msgs(&many, &ctx()).contains("太多"));
}

#[test]
fn validate_two_heroes() {
    let c = Ctx { has_hero: true, ..ctx() };
    assert!(validate(&spec(json!([{"type": "hero", "span": 6}])), &c).is_empty());
    assert!(msgs(&spec(json!([{"type": "hero", "span": 6}, {"type": "hero", "span": 6}])), &c).contains("hero"));
    assert!(!validate(&spec(json!([{"type": "hero", "span": 6}])), &ctx()).is_empty());
}

#[test]
fn validate_unknown_ids() {
    let s = spec(json!([
        {"type": "ring", "span": 3, "milestone": "m_zzz"},
        {"type": "series", "span": 3},
        {"type": "feed", "span": 3, "folder": "nope", "limit": 51},
        {"type": "timeline", "span": 3, "filter": {"folder": "nope", "x": 1}},
        {"type": "milestones", "span": 3, "depth": 6, "show": "all"},
        {"type": "heatmap", "span": 3},
        {"type": "note", "span": 3}
    ]));
    let v = validate(&s, &ctx());
    for b in 0..7 {
        assert!(v.iter().any(|i| i.block == Some(b)), "block {b}");
    }
    assert!(msgs(&s, &ctx()).contains("m_zzz"));
}

#[test]
fn validate_countdown_exactly_one() {
    let c = ctx();
    assert!(validate(&spec(json!([{"type": "countdown", "span": 3, "anchor": "目標日"}])), &c).is_empty());
    assert!(validate(&spec(json!([{"type": "countdown", "span": 3, "milestone": "m_a"}])), &c).is_empty());
    assert!(!validate(&spec(json!([{"type": "countdown", "span": 3}])), &c).is_empty());
    assert!(!validate(&spec(json!([{"type": "countdown", "span": 3, "anchor": "目標日", "milestone": "m_a"}])), &c).is_empty());
    assert!(!validate(&spec(json!([{"type": "countdown", "span": 3, "anchor": "沒有"}])), &c).is_empty());
}

#[test]
fn catalog_lists_every_block() {
    let c = catalog_for_prompt();
    assert_eq!(c.lines().count(), BLOCKS.len());
    for b in BLOCKS {
        assert!(c.contains(&format!("- {}: {}", b.kind, b.doc)));
    }
}

fn meta(id: &str, round: u32, created: &str, rejected: &[&str]) -> LayoutMeta {
    LayoutMeta {
        id: id.into(),
        round,
        prompt: String::new(),
        kept: vec![],
        rejected: rejected.iter().map(|s| s.to_string()).collect(),
        created: created.into(),
        hero: None,
        error: None,
    }
}

fn ids(v: &[&str]) -> Vec<Id> {
    v.iter().map(|s| s.to_string()).collect()
}

#[test]
fn next_round_keep_two_makes_one() {
    let all = vec![meta("l_s", 0, "2026-01-01", &[]), meta("l_a", 1, "2026-01-02", &[]), meta("l_b", 1, "2026-01-02", &[])];
    let p = next_round(&all, &ids(&["l_a", "l_b"]), &ids(&["l_a", "l_b"])).unwrap();
    assert_eq!((p.round, p.make), (2, 1));
    assert!(p.avoid.is_empty());
    let p = next_round(&all, &[], &[]).unwrap();
    assert_eq!(p.make, 3);
    assert_eq!(next_round(&[], &[], &[]).unwrap().round, 1);
    let four = ids(&["l_s", "l_a", "l_b", "l_s"]);
    assert!(next_round(&all, &[], &four).is_err());
}

#[test]
fn next_round_avoid_is_last_round_not_kept() {
    let all = vec![meta("l_1", 1, "2026-01-01", &["l_old"]), meta("l_2", 1, "2026-01-01", &[]), meta("l_3", 1, "2026-01-01", &[])];
    let p = next_round(&all, &ids(&["l_1", "l_2", "l_3", "l_2"]), &ids(&["l_1"])).unwrap();
    // older rejections are forgotten; only the last round's unkept ids remain, once each
    assert_eq!(p.avoid, ids(&["l_2", "l_3"]));
    assert_eq!(p.make, 2);
}

#[test]
fn next_round_unknown_keep_errs() {
    let all = vec![meta("l_a", 1, "2026-01-01", &[])];
    assert!(matches!(next_round(&all, &[], &ids(&["l_nope"])), Err(crate::Error::Invalid(_))));
}

const PLAIN: &str = r#"<rect x="0" y="0" width="10" height="10" fill="red"/>"#;

#[test]
fn sanitize_drops_script_and_handlers() {
    let svg = format!(
        r#"<svg viewBox="0 0 10 10" onload="x()"><script>alert(1)</script>{PLAIN}<circle cx="1" cy="1" r="1" onclick="y()" style="fill:url(http://e/x)"/><path d="M0 0" fill="javascript:alert(1)"/></svg>"#
    );
    let o = sanitize_svg(&svg).unwrap();
    assert!(o.starts_with(r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 10 10">"#), "{o}");
    assert!(!o.contains("script") && !o.contains("alert") && !o.contains("onclick") && !o.contains("onload"));
    assert!(!o.contains("style") && !o.contains("javascript"));
    assert!(o.contains("<rect") && o.contains("<circle") && o.contains("<path"));
}

#[test]
fn sanitize_drops_foreign_object_and_external_href() {
    let svg = format!(
        r#"<svg xmlns:xlink="http://www.w3.org/1999/xlink" viewBox="0 0 1 1"><foreignObject><rect width="1" height="1"/></foreignObject><image href="http://e/a.png"/><text x="1" y="1" href="http://e" xlink:href="http://e">hi</text>{PLAIN}</svg>"#
    );
    let o = sanitize_svg(&svg).unwrap();
    assert!(!o.contains("foreignObject") && !o.contains("image") && !o.contains("href") && !o.contains("http://e"));
    assert!(o.contains("<text") && o.contains(">hi</text>"));
    // the rect inside foreignObject went with its parent: only the top-level one stays
    assert_eq!(o.matches("<rect").count(), 1);
}

#[test]
fn sanitize_keeps_local_gradient_url() {
    let svg = r##"<svg viewBox="0 0 1 1"><defs><linearGradient id="g"><stop offset="0" stop-color="#fff"/></linearGradient></defs><rect width="1" height="1" fill="url(#g)"/><rect width="1" height="1" fill="url(http://e/g)"/></svg>"##;
    let o = sanitize_svg(svg).unwrap();
    assert!(o.contains(r##"fill="url(#g)""##), "{o}");
    assert!(!o.contains("http://e"));
    assert!(o.contains("<linearGradient id=\"g\"><stop"));
}

#[test]
fn sanitize_errs_when_nothing_drawable() {
    assert!(sanitize_svg(r#"<svg viewBox="0 0 1 1"><script>x</script><g/></svg>"#).is_err());
    assert!(sanitize_svg(r#"<html><rect/></html>"#).is_err());
    assert!(sanitize_svg("not xml <").is_err());
    assert!(sanitize_svg("").is_err());
}

fn anchor(part: &str, x: u16, y: u16, bbox: Option<[u16; 4]>, manual: bool) -> HeroAnchor {
    HeroAnchor { part: part.into(), milestone: None, x, y, bbox, side: LabelSide::Auto, manual }
}

#[test]
fn merge_keeps_manual_and_drops_unasked() {
    let old = vec![anchor("a", 5, 5, None, true), anchor("b", 6, 6, None, false), anchor("gone", 7, 7, None, true)];
    let det = vec![anchor("b", 100, 200, None, false), anchor("a", 900, 900, None, false), anchor("new", 1, 2, None, false)];
    let m = merge_anchors(&old, &det);
    assert_eq!(m.iter().map(|a| a.part.as_str()).collect::<Vec<_>>(), vec!["b", "a", "new"]);
    assert_eq!((m[0].x, m[0].y), (100, 200));
    assert_eq!((m[1].x, m[1].y, m[1].manual), (5, 5, true));
}

#[test]
fn fallback_is_plain_list() {
    let out = fallback();
    assert_eq!(out.blocks.iter().map(|b| (b.kind.as_str(), b.span)).collect::<Vec<_>>(), vec![("milestones", 7), ("digest", 5), ("timeline", 12)]);
    assert_eq!(out.blocks[1].params["period"], "week");
    assert!(validate(&out, &Ctx::default()).is_empty());
}

#[test]
fn layout_checks_table_driven_same_results() {
    let c = ctx();
    let one = |b: serde_json::Value| msgs(&spec(json!([b])), &c);
    // unknown parameter, per block
    assert!(one(json!({"type": "digest", "span": 3, "colour": "red"})).contains("colour"));
    assert!(one(json!({"type": "sources", "span": 3, "x": 1})).contains("x"));
    // references
    assert!(one(json!({"type": "ring", "span": 3, "milestone": "m_zzz"})).contains("m_zzz"));
    assert!(one(json!({"type": "ring", "span": 3})).contains("缺少"));
    assert!(one(json!({"type": "ring", "span": 3, "milestone": 5})).contains("必須是文字"));
    assert!(one(json!({"type": "series", "span": 3})).contains("series"));
    assert!(one(json!({"type": "feed", "span": 3, "folder": "nope"})).contains("nope"));
    assert!(one(json!({"type": "ring", "span": 3, "milestone": "m_a"})).is_empty());
    // ranges and options
    assert!(!one(json!({"type": "milestones", "span": 3, "depth": 6})).is_empty());
    assert!(!one(json!({"type": "milestones", "span": 3, "show": "all"})).is_empty());
    assert!(one(json!({"type": "milestones", "span": 3, "depth": 5, "show": "pct", "root": "m_a"})).is_empty());
    assert!(!one(json!({"type": "feed", "span": 3, "folder": "news", "limit": 51})).is_empty());
    assert!(!one(json!({"type": "timeline", "span": 3, "range": "2d"})).is_empty());
    assert!(!one(json!({"type": "series", "span": 3, "series": "s_words", "chart": "pie"})).is_empty());
    assert!(!one(json!({"type": "heatmap", "span": 3, "series": "s_words", "range": "7d"})).is_empty());
    // timeline filter
    assert!(one(json!({"type": "timeline", "span": 3, "filter": {"folder": "news", "tag": "t", "milestone": "m_b"}})).is_empty());
    assert!(one(json!({"type": "timeline", "span": 3, "filter": {"x": 1}})).contains("filter.x"));
    assert!(one(json!({"type": "timeline", "span": 3, "filter": {"tag": 3}})).contains("filter.tag"));
    assert!(one(json!({"type": "timeline", "span": 3, "filter": 3})).contains("物件"));
    // exactly one of
    assert!(one(json!({"type": "heatmap", "span": 3})).contains("恰好"));
    assert!(one(json!({"type": "heatmap", "span": 3, "series": "s_words", "entries": true})).contains("恰好"));
    assert!(one(json!({"type": "heatmap", "span": 3, "entries": true, "range": "1y"})).is_empty());
    assert!(one(json!({"type": "heatmap", "span": 3, "entries": false})).contains("true"));
    // text
    assert!(one(json!({"type": "note", "span": 3})).contains("text"));
    assert!(one(json!({"type": "note", "span": 3, "text": "字".repeat(501)})).contains("500"));
    assert!(one(json!({"type": "note", "span": 3, "text": "ok"})).is_empty());
}
