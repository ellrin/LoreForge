use lore_flow::{Drawing, draw, dsl, modules, plate};

const SRC: &str = r#"fig rows
arrange a
panel a "" none title=none
  p: box "P" col=0 lane=0
  q: box "Q" col=0 lane=1
  r: box "R" col=0 lane=2
  b: brace "" col=1 lane=1 dir=right gathers=[p,r] toward=h
  h: box "All" col=2 lane=1
end
b -> h
"#;

#[test]
fn regular_and_page_renderers_span_the_outputs_before_routing() {
    let g = dsl::parse(SRC).unwrap();
    for format in [None, Some(plate::Format::new(372., (2, 1)))] {
        let mut d = Drawing::default();
        d.options.page = format;
        let f = draw(&g, &d).unwrap();
        let rect = |id| f.layout.nodes[g.node_index(id).unwrap()].rect;
        let span = rect("p").union(&rect("r"));
        let b = rect("b");
        assert!((b.y - span.y).abs() < 0.05 && (b.bottom() - span.bottom()).abs() < 0.05, "{b:?} vs {span:?}");
        assert!(b.x >= span.right() && b.right() <= rect("h").x);
        assert!((f.layout.nodes[3].port_y - b.cy()).abs() < 0.05);
        assert!(!f.routes.is_empty());
    }
    assert!(modules::known_param("gathers") && modules::known_param("toward"));
    assert!(!modules::known_param("gathres"));
}

#[test]
fn a_missing_member_does_not_collapse_a_brace_onto_one_node() {
    let g = dsl::parse(&SRC.replace("[p,r]", "[p,missing]")).unwrap();
    let f = draw(&g, &Drawing::default()).unwrap();
    assert!((f.layout.nodes[3].rect.h / f.layout.scale - 56.).abs() < 0.05);
}

#[test]
fn manual_brace_position_survives_the_export_pass() {
    let g = dsl::parse(SRC).unwrap();
    let mut d = Drawing::default();
    d.options.place.insert("b".into(), [0.45, 0.5]);
    let f = draw(&g, &d).unwrap();
    assert!((f.layout.nodes[3].rect.h / f.layout.scale - 56.).abs() < 0.05);
}

#[test]
fn a_horizontal_brace_spans_columns_while_keeping_the_input_editable() {
    let src = SRC.replace("col=0 lane=1", "col=1 lane=0").replace("col=0 lane=2", "col=2 lane=0")
        .replace("col=2 lane=1", "col=1 lane=2").replace("dir=right", "dir=down");
    let g = dsl::parse(&src).unwrap();
    let f = draw(&g, &Drawing::default()).unwrap();
    let r = f.layout.nodes[3].rect;
    let span = f.layout.nodes[0].reserve.union(&f.layout.nodes[2].reserve);
    assert!((r.x - span.x).abs() < 0.05 && (r.right() - span.right()).abs() < 0.05);
    assert!(r.y >= span.bottom());
    assert!(!g.nodes[3].params.contains_key("size"));
}
