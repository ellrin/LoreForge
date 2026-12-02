use super::*;
use std::path::PathBuf;

fn d(y: i32, m: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, day).unwrap()
}

/// A starter that uses every kind of reference.
fn starter(dir: &Path) -> PathBuf {
    let s = dir.join("starter-x");
    std::fs::create_dir_all(s.join("layouts/l_oldlayout")).unwrap();
    std::fs::create_dir_all(s.join("layouts/l_oldlayout2")).unwrap();
    std::fs::write(
        s.join("starter.toml"),
        "id = \"synthetic\"\ntitle = \"T\"\nblurb = \"B\"\ntags = [\"kind:test\"]\n\n[[anchor]]\nname = \"出發日\"\nrequired = true\n\n[[anchor]]\nname = \"考試日\"\nrequired = false\n",
    )
    .unwrap();
    std::fs::write(
        s.join("milestones.json"),
        r#"[
 {"id":"m_oldgoal","title":"總目標","created":"2020-01-01","done_at":"2020-02-02","deadline":{"kind":"relative","anchor":"出發日","offset_days":-3},"progress":{"kind":"children"}},
 {"id":"m_oldsub","parent":"m_oldgoal","title":"累計","created":"2020-01-01","progress":{"kind":"counter","series":"s_oldcnt","target":10}},
 {"id":"m_oldw","parent":"m_oldgoal","title":"體重","created":"2020-01-01","progress":{"kind":"series_goal","series":"s_oldnum","target":60,"baseline":70}}
]"#,
    )
    .unwrap();
    std::fs::write(
        s.join("series.toml"),
        "[[series]]\nid = \"s_oldnum\"\nname = \"體重\"\nkind = \"number\"\nperiod = \"day\"\naggregate = \"last\"\n\n[[series]]\nid = \"s_oldcnt\"\nname = \"數量\"\nkind = \"count\"\nperiod = \"week\"\naggregate = \"sum\"\n",
    )
    .unwrap();
    std::fs::write(
        s.join("sources.toml"),
        "[[source]]\nid = \"src_oldfeed\"\nname = \"站\"\nkind = \"feed\"\nurl = \"https://example.com/a.xml\"\nfolder = \"news\"\nschedule = { every = \"manual\" }\noutputs = { feed = true, series = \"s_oldcnt\" }\n",
    )
    .unwrap();
    std::fs::write(
        s.join("reminders.toml"),
        "[[reminder]]\nid = \"r_oldbefore\"\nwhen = \"before_deadline\"\nmilestone = \"m_oldsub\"\ndays = 2\n\n[[reminder]]\nid = \"r_olddaily\"\nwhen = \"daily\"\nat = 21:00:00\n",
    )
    .unwrap();
    for (lid, extra) in [("l_oldlayout", ""), ("l_oldlayout2", "x")] {
        let l = s.join("layouts").join(lid);
        std::fs::write(l.join("meta.json"), format!(r#"{{"id":"{lid}","round":0,"kept":["l_oldlayout2"],"rejected":["l_oldlayout"],"created":"2020-01-01"}}"#)).unwrap();
        std::fs::write(
            l.join("spec.json"),
            r#"{"version":1,"columns":12,"blocks":[
 {"type":"hero","span":4},
 {"type":"ring","span":4,"milestone":"m_oldgoal"},
 {"type":"milestones","span":4,"root":"m_oldsub"},
 {"type":"series","span":6,"series":"s_oldnum","period":"week"},
 {"type":"heatmap","span":6,"series":"s_oldcnt"},
 {"type":"countdown","span":4,"milestone":"m_oldsub"},
 {"type":"countdown","span":4,"anchor":"出發日"},
 {"type":"timeline","span":12,"filter":{"milestone":"m_oldgoal","folder":"news"}}
]}"#,
        )
        .unwrap();
        std::fs::write(l.join("anchors.json"), r#"[{"part":"a","milestone":"m_oldsub","x":1,"y":2},{"part":"b","x":3,"y":4}]"#).unwrap();
        if extra.is_empty() {
            std::fs::write(l.join("hero.svg"), r#"<svg viewBox="0 0 1 1"><g id="part-a"><rect width="1" height="1"/></g></svg>"#).unwrap();
        }
    }
    s
}

fn form(anchors: &[(&str, NaiveDate)]) -> FromStarter {
    FromStarter {
        name: "我的計畫".into(),
        summary: "一句話".into(),
        description: String::new(),
        anchors: anchors.iter().map(|(n, date)| Anchor { name: n.to_string(), date: *date }).collect(),
    }
}

fn files_text(dir: &Path, out: &mut String) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            out.push_str(&p.file_name().unwrap().to_string_lossy());
            out.push('\n');
            files_text(&p, out);
        } else {
            out.push_str(&p.file_name().unwrap().to_string_lossy());
            out.push('\n');
            out.push_str(&String::from_utf8_lossy(&std::fs::read(&p).unwrap()));
        }
    }
}

fn setup() -> (tempfile::TempDir, Store, PathBuf) {
    let t = tempfile::tempdir().unwrap();
    let s = Store::open(&t.path().join("data")).unwrap();
    let st = starter(t.path());
    (t, s, st)
}

#[test]
fn create_from_rewrites_every_reference() {
    let (_t, s, st) = setup();
    let c = create_from(&s, &st, &form(&[("出發日", d(2027, 3, 1))]), d(2026, 12, 2)).unwrap();
    let pid = &c.project.id;
    // every old id has a new one, and none is left in any file or file name
    assert_eq!(c.ids.len(), 10, "{:?}", c.ids.keys().collect::<Vec<_>>());
    let mut all = String::new();
    files_text(&s.root().join("projects").join(pid), &mut all);
    for old in c.ids.keys() {
        assert!(!all.contains(old.as_str()), "old id {old} still present");
    }
    // references point at the new ids
    let ms = s.milestones(pid).unwrap();
    let goal = &c.ids["m_oldgoal"];
    let sub = &c.ids["m_oldsub"];
    assert_eq!(ms[1].parent.as_deref(), Some(goal.as_str()));
    assert!(matches!(&ms[1].progress, Progress::Counter { series, .. } if *series == c.ids["s_oldcnt"]));
    assert!(matches!(&ms[2].progress, Progress::SeriesGoal { series, .. } if *series == c.ids["s_oldnum"]));
    assert_eq!(ms[0].done_at, None);
    assert_eq!(ms[0].created, d(2026, 12, 2));
    // the relative deadline keeps the anchor's name
    assert_eq!(ms[0].deadline, Some(Deadline::Relative { anchor: "出發日".into(), offset_days: -3 }));
    assert_eq!(s.sources(pid).unwrap()[0].outputs.series.as_deref(), Some(c.ids["s_oldcnt"].as_str()));
    let rem = s.reminders(pid).unwrap();
    assert!(matches!(&rem[0].when, ReminderWhen::BeforeDeadline { milestone, .. } if milestone == sub));
    let lid = c.project.layout.clone().unwrap();
    assert_eq!(lid, c.ids["l_oldlayout"]);
    let spec = s.layout_spec(pid, &lid).unwrap();
    assert_eq!(spec.blocks[1].params["milestone"], goal.as_str());
    assert_eq!(spec.blocks[2].params["root"], sub.as_str());
    assert_eq!(spec.blocks[3].params["series"], c.ids["s_oldnum"].as_str());
    assert_eq!(spec.blocks[4].params["series"], c.ids["s_oldcnt"].as_str());
    assert_eq!(spec.blocks[5].params["milestone"], sub.as_str());
    assert_eq!(spec.blocks[6].params["anchor"], "出發日");
    assert_eq!(spec.blocks[7].params["filter"]["milestone"], goal.as_str());
    assert_eq!(spec.blocks[7].params["filter"]["folder"], "news");
    let an = s.layout_anchors(pid, &lid).unwrap();
    assert_eq!(an[0].milestone.as_deref(), Some(sub.as_str()));
    assert_eq!(an[1].milestone, None);
    assert!(s.layout_hero(pid, &lid).unwrap().is_some());
    let meta = s.layouts(pid).unwrap();
    assert_eq!(meta.len(), 2);
    assert!(meta.iter().all(|m| m.kept.is_empty() && m.rejected.is_empty()));
    // the result is a valid project: its progress rows compute
    let rows = crate::rows::rows(&s, pid, &crate::lore::NoLore, d(2026, 12, 2)).unwrap();
    assert_eq!(rows.len(), 3);
}

#[test]
fn create_from_two_projects_do_not_share_ids() {
    let (_t, s, st) = setup();
    let f = form(&[("出發日", d(2027, 3, 1))]);
    let a = create_from(&s, &st, &f, d(2026, 12, 2)).unwrap();
    let b = create_from(&s, &st, &f, d(2026, 12, 2)).unwrap();
    assert_ne!(a.project.id, b.project.id);
    for (old, new) in &a.ids {
        assert_ne!(new, &b.ids[old], "{old}");
    }
    let ma: Vec<String> = s.milestones(&a.project.id).unwrap().into_iter().map(|m| m.id).collect();
    let mb: Vec<String> = s.milestones(&b.project.id).unwrap().into_iter().map(|m| m.id).collect();
    assert!(ma.iter().all(|i| !mb.contains(i)));
    assert_eq!(s.projects().unwrap().len(), 2);
    assert_eq!(b.project.order, a.project.order + 1);
}

#[test]
fn create_from_required_anchor_missing_errs() {
    let (_t, s, st) = setup();
    assert_eq!(anchors_of(&st).unwrap(), vec![("出發日".to_string(), true), ("考試日".to_string(), false)]);
    let err = create_from(&s, &st, &form(&[("考試日", d(2027, 5, 1))]), d(2026, 12, 2)).unwrap_err();
    assert!(matches!(&err, Error::Invalid(m) if m.contains("出發日")), "{err}");
    // nothing was written
    assert!(s.projects().unwrap().is_empty());
}

#[test]
fn create_from_sets_created_and_layout() {
    let (_t, s, st) = setup();
    let c = create_from(&s, &st, &form(&[("出發日", d(2027, 3, 1))]), d(2026, 12, 2)).unwrap();
    assert_eq!(c.project.created, d(2026, 12, 2));
    assert_eq!(c.project.layout.as_deref(), Some(c.ids["l_oldlayout"].as_str()));
    assert_eq!(c.project.starter.as_deref(), Some("synthetic"));
    assert_eq!(c.project.tags, vec!["kind:test".to_string()]);
    // the optional anchor without a date is simply omitted
    assert_eq!(c.project.anchors, vec![Anchor { name: "出發日".into(), date: d(2027, 3, 1) }]);
    assert_eq!(c.project.description, "一句話");
    assert_eq!(s.project(&c.project.id).unwrap(), c.project);
    // a relative deadline on the missing anchor would have no due date
    let with_both = create_from(&s, &st, &form(&[("出發日", d(2027, 3, 1)), ("考試日", d(2027, 5, 1))]), d(2026, 12, 2)).unwrap();
    assert_eq!(with_both.project.anchors.len(), 2);
}
