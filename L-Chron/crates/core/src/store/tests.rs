use super::*;
use chrono::NaiveTime;
use std::collections::BTreeMap;

fn d(y: i32, m: u32, day: u32) -> NaiveDate {
    NaiveDate::from_ymd_opt(y, m, day).unwrap()
}
fn t(h: u32, m: u32) -> NaiveTime {
    NaiveTime::from_hms_opt(h, m, 0).unwrap()
}
fn store() -> (tempfile::TempDir, Store) {
    let dir = tempfile::tempdir().unwrap();
    let s = Store::open(dir.path()).unwrap();
    (dir, s)
}
fn project(id: &str, order: i64, created: NaiveDate) -> Project {
    Project {
        id: id.into(),
        name: format!("專案 {id}"),
        description: "desc".into(),
        tags: vec!["domain:learning".into()],
        created,
        archived: false,
        order,
        anchors: vec![Anchor { name: "目標日".into(), date: d(2027, 6, 30) }],
        layout: None,
        starter: Some("learning".into()),
        intake: Some(Intake {
            form: IntakeForm { name: "n".into(), has_deadline: true, deadline: Some(d(2027, 1, 1)), ..Default::default() },
            questions: vec![Question { id: "q1".into(), text: "?".into(), options: vec!["a".into(), "b".into()], multi: false }],
            answers: vec![Answer { question: "q1".into(), picked: vec![0], other: None }],
        }),
    }
}
fn entry(id: &str, date: NaiveDate, time: Option<NaiveTime>, text: &str) -> Entry {
    Entry {
        id: id.into(),
        date,
        time,
        text: text.into(),
        tags: vec![],
        refs: vec![],
        milestone: None,
        values: BTreeMap::new(),
        origin: Origin::Manual,
    }
}
fn milestone(id: &str, parent: Option<&str>) -> Milestone {
    Milestone {
        id: id.into(),
        parent: parent.map(String::from),
        title: id.into(),
        tags: vec![],
        start: None,
        created: d(2026, 12, 1),
        deadline: None,
        weight: 1.0,
        order: 0,
        done_at: None,
        progress: Progress::Manual { pct: 10.0 },
    }
}

#[test]
fn lock_is_exclusive_and_released_on_drop() {
    let (_d, s) = store();
    for sub in ["projects", "inbox", "pending", "trash"] {
        assert!(s.root().join(sub).is_dir());
    }
    let l = s.lock(0).unwrap();
    assert!(s.lock(60).is_err());
    drop(l);
    assert!(!s.root().join(".lock").exists());
    let _l2 = s.lock(0).unwrap();
}

#[test]
fn stale_lock_is_taken_over() {
    let (_d, s) = store();
    let old = fsx::now_secs() - 120;
    std::fs::write(s.root().join(".lock"), format!("99999 {old}")).unwrap();
    let l = s.lock(0).unwrap();
    drop(l);
    // A fresh foreign lock is respected.
    std::fs::write(s.root().join(".lock"), format!("99999 {}", fsx::now_secs())).unwrap();
    assert!(s.lock(30).is_err());
}

#[test]
fn bad_names_refused() {
    let (_d, s) = store();
    assert!(matches!(s.project("../x"), Err(Error::Invalid(_))));
    assert!(s.entries("a/b", d(2026, 1, 1), d(2026, 1, 2)).is_err());
    assert!(s.feed_append("p_1", "..", &[]).is_err());
    assert!(s.feed("p_1", "a/b", 2026, 1).is_err());
    assert!(s.put_project(&project("", 0, d(2026, 1, 1))).is_err());
    assert!(s.points("p_1", "../s", d(2026, 1, 1), d(2026, 1, 2)).is_err());
}

#[test]
fn toml_native_dates_are_read() {
    let (_d, s) = store();
    let dir = s.root().join("projects/p_n");
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("project.toml"), "id = \"p_n\"\nname = \"n\"\ncreated = 2026-12-02\n[[anchor]]\nname = \"目標日\"\ndate = 2027-06-30\n").unwrap();
    let p = s.project("p_n").unwrap();
    assert_eq!(p.created, d(2026, 12, 2));
    assert_eq!(p.anchors[0].date, d(2027, 6, 30));
}

#[test]
fn settings_default_and_roundtrip() {
    let (_d, s) = store();
    assert_eq!(s.settings().unwrap(), Settings::default());
    let mut st = Settings { daily_review: Some(t(21, 30)), ac_only: false, aliases: BTreeMap::new() };
    st.aliases.insert("computer-vision".into(), vec!["電腦視覺".into()]);
    s.put_settings(&st).unwrap();
    assert_eq!(s.settings().unwrap(), st);
}

#[test]
fn project_roundtrip() {
    let (_d, s) = store();
    let p = project("p_a", 0, d(2026, 12, 2));
    s.put_project(&p).unwrap();
    assert_eq!(s.project("p_a").unwrap(), p);
    assert!(matches!(s.project("p_none"), Err(Error::NotFound(_))));
    let mut p2 = p.clone();
    p2.archived = true;
    p2.intake = None;
    p2.layout = Some("l_x".into());
    s.put_project(&p2).unwrap();
    assert_eq!(s.project("p_a").unwrap(), p2);
}

#[test]
fn projects_sorted_by_order() {
    let (_d, s) = store();
    s.put_project(&project("p_c", 2, d(2026, 1, 1))).unwrap();
    s.put_project(&project("p_b", 1, d(2026, 5, 1))).unwrap();
    s.put_project(&project("p_a", 1, d(2026, 3, 1))).unwrap();
    let ids: Vec<String> = s.projects().unwrap().into_iter().map(|p| p.id).collect();
    assert_eq!(ids, ["p_a", "p_b", "p_c"]);
}

#[test]
fn trash_project_moves_folder() {
    let (_d, s) = store();
    s.put_project(&project("p_a", 0, d(2026, 1, 1))).unwrap();
    s.trash_project("p_a").unwrap();
    assert!(s.projects().unwrap().is_empty());
    let names: Vec<String> = std::fs::read_dir(s.root().join("trash")).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    assert_eq!(names.len(), 1);
    assert!(names[0].starts_with("p_a-"));
    assert!(s.root().join("trash").join(&names[0]).join("project.toml").is_file());
    assert!(matches!(s.trash_project("p_a"), Err(Error::NotFound(_))));
}

#[test]
fn entries_read_only_months_in_range() {
    let (_d, s) = store();
    s.put_entry("p_a", &entry("e_1", d(2026, 3, 5), None, "march")).unwrap();
    s.put_entry("p_a", &entry("e_2", d(2026, 4, 5), None, "april")).unwrap();
    // A corrupt file outside the range must never be read.
    let bad = s.root().join("projects/p_a/entries/2026/01.jsonl");
    std::fs::write(&bad, "{not json").unwrap();
    let bad2 = s.root().join("projects/p_a/entries/2025/12.jsonl");
    std::fs::create_dir_all(bad2.parent().unwrap()).unwrap();
    std::fs::write(&bad2, "garbage").unwrap();
    let got = s.entries("p_a", d(2026, 3, 1), d(2026, 4, 30)).unwrap();
    assert_eq!(got.len(), 2);
    let got = s.entries("p_a", d(2026, 3, 6), d(2026, 4, 30)).unwrap();
    assert_eq!(got.iter().map(|e| e.id.as_str()).collect::<Vec<_>>(), ["e_2"]);
    // And in range it is an error, not silently skipped.
    assert!(s.entries("p_a", d(2026, 1, 1), d(2026, 1, 31)).is_err());
}

#[test]
fn put_entry_moves_between_months() {
    let (_d, s) = store();
    let mut e = entry("e_1", d(2026, 3, 5), None, "hello");
    s.put_entry("p_a", &e).unwrap();
    e.date = d(2026, 5, 2);
    e.text = "moved".into();
    s.put_entry("p_a", &e).unwrap();
    assert!(s.entries("p_a", d(2026, 3, 1), d(2026, 3, 31)).unwrap().is_empty());
    assert!(!s.root().join("projects/p_a/entries/2026/03.jsonl").exists());
    assert_eq!(s.entry("p_a", "e_1").unwrap().text, "moved");
    assert_eq!(s.entry_files("p_a").unwrap().len(), 1);
    // replace in place
    e.text = "again".into();
    s.put_entry("p_a", &e).unwrap();
    let all = s.entries("p_a", d(2026, 1, 1), d(2026, 12, 31)).unwrap();
    assert_eq!(all.len(), 1);
    assert_eq!(all[0].text, "again");
    assert!(matches!(s.entry("p_a", "e_zzz"), Err(Error::NotFound(_))));
}

#[test]
fn delete_entry_goes_to_trash() {
    let (_d, s) = store();
    s.put_entry("p_a", &entry("e_1", d(2026, 3, 5), None, "bye")).unwrap();
    s.put_entry("p_a", &entry("e_2", d(2026, 3, 6), None, "stay")).unwrap();
    s.delete_entry("p_a", "e_1").unwrap();
    let left = s.entries("p_a", d(2026, 3, 1), d(2026, 3, 31)).unwrap();
    assert_eq!(left.len(), 1);
    let trash = std::fs::read_to_string(s.root().join("trash/entries.jsonl")).unwrap();
    let v: serde_json::Value = serde_json::from_str(trash.lines().next().unwrap()).unwrap();
    assert_eq!(v["id"], "e_1");
    assert_eq!(v["project"], "p_a");
    assert!(matches!(s.delete_entry("p_a", "e_1"), Err(Error::NotFound(_))));
}

#[test]
fn entries_sorted_date_time_id() {
    let (_d, s) = store();
    s.put_entry("p_a", &entry("e_3", d(2026, 3, 5), Some(t(9, 0)), "")).unwrap();
    s.put_entry("p_a", &entry("e_2", d(2026, 3, 5), Some(t(8, 0)), "")).unwrap();
    s.put_entry("p_a", &entry("e_1", d(2026, 3, 5), None, "")).unwrap();
    s.put_entry("p_a", &entry("e_0", d(2026, 3, 6), None, "")).unwrap();
    s.put_entry("p_a", &entry("e_9", d(2026, 2, 28), None, "")).unwrap();
    s.put_entry("p_a", &entry("e_5", d(2026, 3, 5), None, "")).unwrap();
    let ids: Vec<String> = s.entries("p_a", d(2026, 2, 1), d(2026, 3, 31)).unwrap().into_iter().map(|e| e.id).collect();
    assert_eq!(ids, ["e_9", "e_1", "e_5", "e_2", "e_3", "e_0"]);
}

fn sdef(id: &str) -> SeriesDef {
    SeriesDef {
        id: id.into(),
        name: "背字".into(),
        unit: "字".into(),
        kind: SeriesKind::Count,
        period: Period::Week,
        aggregate: Aggregate::Sum,
        tags: vec!["domain:x".into()],
    }
}

#[test]
fn points_roundtrip_number_and_names() {
    let (_d, s) = store();
    s.put_series_defs("p_a", &[sdef("s_1"), sdef("s_2")]).unwrap();
    assert_eq!(s.series_defs("p_a").unwrap(), [sdef("s_1"), sdef("s_2")]);
    let p1 = Point { date: d(2026, 12, 1), value: Value::Number(70.5), note: "".into() };
    let p2 = Point { date: d(2026, 12, 2), value: Value::Names(vec!["菠菜".into(), "地瓜葉".into()]), note: "x".into() };
    s.add_point("p_a", "s_1", &p1).unwrap();
    s.add_point("p_a", "s_1", &p2).unwrap();
    let got = s.points("p_a", "s_1", d(2026, 1, 1), d(2026, 12, 31)).unwrap();
    assert_eq!(got, [p1.clone(), p2]);
    assert_eq!(s.points("p_a", "s_1", d(2026, 12, 2), d(2026, 12, 31)).unwrap().len(), 1);
    assert!(s.points("p_a", "s_none", d(2026, 1, 1), d(2026, 12, 31)).unwrap().is_empty());
    let bad = Point { date: d(2026, 12, 3), value: Value::Names(vec!["a;b".into()]), note: "".into() };
    assert!(matches!(s.add_point("p_a", "s_1", &bad), Err(Error::Invalid(_))));
    let text = std::fs::read_to_string(s.root().join("projects/p_a/series/s_1.csv")).unwrap();
    assert!(text.starts_with("date,value,note\n"));
    assert!(text.contains("2026-12-02,菠菜;地瓜葉,x"));
}

#[test]
fn points_kept_sorted() {
    let (_d, s) = store();
    let mk = |day, v: f64, n: &str| Point { date: d(2026, 12, day), value: Value::Number(v), note: n.into() };
    for p in [mk(5, 1.0, ""), mk(2, 2.0, ""), mk(5, 3.0, "second"), mk(3, 4.0, "")] {
        s.add_point("p_a", "s_1", &p).unwrap();
    }
    let got = s.points("p_a", "s_1", d(2026, 1, 1), d(2026, 12, 31)).unwrap();
    let days: Vec<u32> = got.iter().map(|p| chrono::Datelike::day(&p.date)).collect();
    assert_eq!(days, [2, 3, 5, 5]);
    // stable: same-day points keep insertion order
    assert_eq!(got[2].value, Value::Number(1.0));
    assert_eq!(got[3].value, Value::Number(3.0));
}

#[test]
fn csv_note_with_comma_and_quote() {
    let (_d, s) = store();
    let p = Point { date: d(2026, 12, 1), value: Value::Number(1.0), note: "a, \"b\"\nc".into() };
    s.add_point("p_a", "s_1", &p).unwrap();
    s.add_point("p_a", "s_1", &Point { date: d(2026, 12, 2), value: Value::Number(2.0), note: "plain".into() }).unwrap();
    let got = s.points("p_a", "s_1", d(2026, 1, 1), d(2026, 12, 31)).unwrap();
    assert_eq!(got[0], p);
    assert_eq!(got[1].note, "plain");
}

#[test]
fn milestones_refuse_cycle() {
    let (_d, s) = store();
    let ms = [milestone("m_a", Some("m_b")), milestone("m_b", Some("m_a"))];
    assert!(matches!(s.put_milestones("p_a", &ms), Err(Error::Invalid(_))));
    assert!(matches!(s.put_milestones("p_a", &[milestone("m_a", Some("m_a"))]), Err(Error::Invalid(_))));
    assert!(s.milestones("p_a").unwrap().is_empty());
    let ok = [milestone("m_a", None), milestone("m_b", Some("m_a")), milestone("m_c", Some("m_b"))];
    s.put_milestones("p_a", &ok).unwrap();
    assert_eq!(s.milestones("p_a").unwrap(), ok);
}

#[test]
fn milestones_refuse_unknown_parent() {
    let (_d, s) = store();
    assert!(matches!(s.put_milestones("p_a", &[milestone("m_a", Some("m_zzz"))]), Err(Error::Invalid(_))));
}

#[test]
fn snapshot_same_day_replaces() {
    let (_d, s) = store();
    s.snapshot_progress("p_a", d(2026, 12, 1), &[("m_a".into(), 10.0), ("m_b".into(), 20.0)]).unwrap();
    s.snapshot_progress("p_a", d(2026, 12, 2), &[("m_a".into(), 30.0)]).unwrap();
    s.snapshot_progress("p_a", d(2026, 12, 1), &[("m_a".into(), 15.5)]).unwrap();
    let h = s.progress_history("p_a", "m_a", d(2026, 1, 1), d(2026, 12, 31)).unwrap();
    assert_eq!(h, [(d(2026, 12, 1), 15.5), (d(2026, 12, 2), 30.0)]);
    assert!(s.progress_history("p_a", "m_b", d(2026, 1, 1), d(2026, 12, 31)).unwrap().is_empty());
}

#[test]
fn progress_history_range() {
    let (_d, s) = store();
    s.snapshot_progress("p_a", d(2025, 12, 30), &[("m_a".into(), 1.0)]).unwrap();
    s.snapshot_progress("p_a", d(2026, 1, 2), &[("m_a".into(), 2.0)]).unwrap();
    s.snapshot_progress("p_a", d(2026, 6, 2), &[("m_a".into(), 3.0)]).unwrap();
    let h = s.progress_history("p_a", "m_a", d(2025, 12, 31), d(2026, 3, 1)).unwrap();
    assert_eq!(h, [(d(2026, 1, 2), 2.0)]);
    assert!(s.root().join("projects/p_a/progress/2025.csv").is_file());
}

fn fi(date: NaiveDate, time: Option<NaiveTime>, title: &str) -> FeedItem {
    FeedItem { date, time, title: title.into(), summary: format!("sum {title}"), url: format!("https://example.com/{title}") }
}

#[test]
fn feed_roundtrip() {
    let (_d, s) = store();
    let items = vec![fi(d(2026, 12, 1), Some(t(9, 5)), "a"), fi(d(2026, 12, 2), None, "b"), fi(d(2026, 11, 30), None, "c")];
    s.feed_append("p_a", "news", &items).unwrap();
    let dec = s.feed("p_a", "news", 2026, 12).unwrap();
    assert_eq!(dec, items[..2]);
    assert_eq!(s.feed("p_a", "news", 2026, 11).unwrap(), items[2..]);
    assert!(s.feed("p_a", "news", 2026, 10).unwrap().is_empty());
    let text = std::fs::read_to_string(s.root().join("projects/p_a/feed/news/2026-12.md")).unwrap();
    assert!(text.starts_with("# news 2026-12\n"));
    assert!(text.contains("- 09:05 · a · sum a · https://example.com/a"));
    assert!(text.contains("- --:-- · b ·"));
    s.feed_append("p_a", "tw", &[fi(d(2026, 1, 1), None, "x")]).unwrap();
    assert_eq!(
        s.feed_folders("p_a").unwrap(),
        [("news".to_string(), vec!["2026-12".to_string(), "2026-11".to_string()]), ("tw".to_string(), vec!["2026-01".to_string()])]
    );
}

#[test]
fn feed_append_inserts_under_day() {
    let (_d, s) = store();
    s.feed_append("p_a", "n", &[fi(d(2026, 12, 3), None, "late"), fi(d(2026, 12, 1), None, "first")]).unwrap();
    s.feed_append("p_a", "n", &[fi(d(2026, 12, 2), None, "mid"), fi(d(2026, 12, 1), Some(t(10, 0)), "first2")]).unwrap();
    let got = s.feed("p_a", "n", 2026, 12).unwrap();
    let titles: Vec<&str> = got.iter().map(|i| i.title.as_str()).collect();
    assert_eq!(titles, ["first", "first2", "mid", "late"]);
    let text = std::fs::read_to_string(s.root().join("projects/p_a/feed/n/2026-12.md")).unwrap();
    let heads: Vec<&str> = text.lines().filter(|l| l.starts_with("## ")).collect();
    assert_eq!(heads, ["## 2026-12-01", "## 2026-12-02", "## 2026-12-03"]);
}

#[test]
fn feed_field_separator_escaped() {
    let (_d, s) = store();
    let it = FeedItem {
        date: d(2026, 12, 1),
        time: None,
        title: "a · b".into(),
        summary: "line1\nline2 · x".into(),
        url: "https://e.com/?q=1 · 2".into(),
    };
    s.feed_append("p_a", "n", &[it]).unwrap();
    let got = s.feed("p_a", "n", 2026, 12).unwrap();
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].title, "a - b");
    assert_eq!(got[0].summary, "line1 line2 - x");
    assert_eq!(got[0].url, "https://e.com/?q=1 - 2");
}

#[test]
fn digest_roundtrip_with_inputs_hash() {
    let (_d, s) = store();
    let periods = [
        DigestPeriod::Day { date: d(2026, 12, 2) },
        DigestPeriod::Week { year: 2026, week: 49 },
        DigestPeriod::Month { year: 2026, month: 12 },
    ];
    for (i, p) in periods.iter().enumerate() {
        assert!(s.digest("p_a", p).unwrap().is_none());
        let dg = Digest { period: p.clone(), text: format!("本日 {i}\n第二行\n"), inputs: format!("hash{i}") };
        s.put_digest("p_a", &dg).unwrap();
        assert_eq!(s.digest("p_a", p).unwrap().unwrap(), dg);
    }
    let base = s.root().join("projects/p_a/digests/2026");
    assert!(base.join("2026-12-02.md").is_file() && base.join("2026-W49.md").is_file() && base.join("2026-12.md").is_file());
    assert!(std::fs::read_to_string(base.join("2026-W49.md")).unwrap().starts_with("<!-- inputs: hash1 -->\n"));
}

#[test]
fn sources_and_reminders_roundtrip() {
    let (_d, s) = store();
    let q = LoreQuery { tags: vec!["domain:x".into()], kinds: vec!["card".into()], ids: vec![] };
    let kinds = vec![
        SourceKind::Feed { url: "https://e.com/rss".into() },
        SourceKind::Page { url: "https://e.com".into(), rule: Some(ExtractRule { selector: Some("#p".into()), regex: Some("\\d+".into()), sample: Some("12".into()), broken: true }) },
        SourceKind::Page { url: "https://e.com".into(), rule: None },
        SourceKind::Search { query: "q".into(), max_items: 3 },
        SourceKind::Local { path: "/tmp/x".into() },
        SourceKind::Lore { app: "kb".into(), query: q },
        SourceKind::Import { format: ImportFormat::AppleHealth, path: "/tmp/h.xml".into() },
        SourceKind::Import { format: ImportFormat::Csv, path: "/tmp/h.csv".into() },
    ];
    let schedules = [
        Schedule::Manual,
        Schedule::Daily { at: t(8, 30) },
        Schedule::Hours { hours: 6 },
        Schedule::Weekly { weekday: 1, at: t(7, 0) },
    ];
    let srcs: Vec<SourceDef> = kinds
        .into_iter()
        .enumerate()
        .map(|(i, kind)| SourceDef {
            id: format!("src_{i}"),
            name: format!("n{i}"),
            kind,
            folder: "news".into(),
            schedule: schedules[i % 4].clone(),
            outputs: Outputs { feed: i % 2 == 0, series: if i == 1 { Some("s_1".into()) } else { None } },
            paused: i == 2,
            tags: vec!["t".into()],
        })
        .collect();
    s.put_sources("p_a", &srcs).unwrap();
    assert_eq!(s.sources("p_a").unwrap(), srcs);
    assert!(s.sources("p_none").unwrap().is_empty());

    let rems = vec![
        Reminder { id: "r_1".into(), when: ReminderWhen::Daily { at: t(21, 30) }, text: "今天做了什麼".into() },
        Reminder { id: "r_2".into(), when: ReminderWhen::BeforeDeadline { milestone: "m_a".into(), days: 7 }, text: "".into() },
        Reminder { id: "r_3".into(), when: ReminderWhen::BeforeAnchor { anchor: "目標日".into(), days: 30 }, text: "x".into() },
    ];
    s.put_reminders("p_a", &rems).unwrap();
    assert_eq!(s.reminders("p_a").unwrap(), rems);
}

fn layout_fixture(id: &str, round: u32, created: &str) -> (LayoutMeta, Spec, Vec<HeroAnchor>) {
    let mut params = serde_json::Map::new();
    params.insert("anchors".into(), "anchors.json".into());
    (
        LayoutMeta {
            id: id.into(),
            round,
            prompt: "p".into(),
            kept: vec![],
            rejected: vec![],
            created: created.into(),
            hero: Some(HeroMeta { description: "d".into(), parts: vec!["a".into()], format: "png".into() }),
            error: None,
        },
        Spec { version: 1, columns: 12, blocks: vec![Block { kind: "hero".into(), span: 8, params }] },
        vec![HeroAnchor { part: "a".into(), milestone: Some("m_a".into()), x: 100, y: 200, bbox: Some([1, 2, 3, 4]), side: LabelSide::Left, manual: true }],
    )
}

#[test]
fn layout_roundtrip_with_png_hero() {
    let (_d, s) = store();
    let (m1, sp1, a1) = layout_fixture("l_b", 2, "2026-12-02T10:00:00");
    let (m0, sp0, a0) = layout_fixture("l_a", 1, "2026-12-02T09:00:00");
    s.put_layout("p_a", &m1, &sp1, &a1, Some(("png", &[137, 80, 78, 71]))).unwrap();
    s.put_layout("p_a", &m0, &sp0, &a0, None).unwrap();
    let ids: Vec<String> = s.layouts("p_a").unwrap().into_iter().map(|m| m.id).collect();
    assert_eq!(ids, ["l_a", "l_b"]);
    assert_eq!(s.layout_spec("p_a", "l_b").unwrap(), sp1);
    assert_eq!(s.layout_anchors("p_a", "l_b").unwrap(), a1);
    let hero = s.layout_hero("p_a", "l_b").unwrap().unwrap();
    assert!(hero.ends_with("hero.png"));
    assert_eq!(std::fs::read(hero).unwrap(), [137, 80, 78, 71]);
    assert!(s.layout_hero("p_a", "l_a").unwrap().is_none());
    // svg replaces png
    s.put_layout("p_a", &m1, &sp1, &a1, Some(("svg", b"<svg/>"))).unwrap();
    assert!(s.layout_hero("p_a", "l_b").unwrap().unwrap().ends_with("hero.svg"));
    assert!(!s.root().join("projects/p_a/layouts/l_b/hero.png").exists());
    assert!(s.put_layout("p_a", &m1, &sp1, &a1, Some(("gif", b"x"))).is_err());
    s.put_layout_anchors("p_a", "l_b", &[]).unwrap();
    assert!(s.layout_anchors("p_a", "l_b").unwrap().is_empty());
    assert!(matches!(s.layout_spec("p_a", "l_none"), Err(Error::NotFound(_))));
}

#[test]
fn inbox_and_pending() {
    let (_d, s) = store();
    let it = InboxItem { id: "i_1".into(), at: "2026-12-02T10:00:00+08:00".into(), text: "背了 50 個字".into(), project: None, from: "le".into() };
    std::fs::write(s.root().join("inbox/i_1.json"), serde_json::to_string(&it).unwrap()).unwrap();
    std::fs::write(s.root().join("inbox/i_bad.json"), "{oops").unwrap();
    assert_eq!(s.inbox().unwrap(), [it]);
    s.take_inbox("i_1").unwrap();
    s.take_inbox("i_1").unwrap();
    assert!(s.inbox().unwrap().is_empty());

    let pv = Preview {
        id: "q_1".into(),
        text: "t".into(),
        project: "p_a".into(),
        alternatives: vec![("p_b".into(), "B".into())],
        confidence: 0.8,
        action: PreviewAction::Entry { entry: entry("e_1", d(2026, 12, 2), None, "x") },
        from: "le".into(),
    };
    let pv2 = Preview { id: "q_0".into(), action: PreviewAction::Values { date: d(2026, 12, 2), values: BTreeMap::from([("s_1".to_string(), Value::Number(50.0))]) }, ..pv.clone() };
    s.put_pending(&pv).unwrap();
    s.put_pending(&pv2).unwrap();
    std::fs::write(s.root().join("pending/q_bad.json"), "nope").unwrap();
    assert_eq!(s.pending().unwrap(), [pv2, pv]);
    s.drop_pending("q_1").unwrap();
    assert_eq!(s.pending().unwrap().len(), 1);
}

#[test]
fn starters_private_overrides_example() {
    let a = tempfile::tempdir().unwrap();
    let b = tempfile::tempdir().unwrap();
    let mk = |root: &Path, dir: &str, id: &str, title: &str| {
        let p = root.join("starters").join(dir);
        std::fs::create_dir_all(&p).unwrap();
        std::fs::write(p.join("starter.toml"), format!("id = \"{id}\"\ntitle = \"{title}\"\nblurb = \"b\"\n")).unwrap();
    };
    mk(a.path(), "learning", "learning", "私人學習");
    mk(b.path(), "learning", "learning", "範例學習");
    mk(b.path(), "health", "health", "健康");
    std::fs::create_dir_all(b.path().join("starters/broken")).unwrap();
    let got = Store::starters(&[a.path().to_path_buf(), b.path().to_path_buf(), PathBuf::from("/nonexistent-dir-xyz")]).unwrap();
    let pairs: Vec<(&str, &str)> = got.iter().map(|s| (s.id.as_str(), s.title.as_str())).collect();
    assert_eq!(pairs, [("learning", "私人學習"), ("health", "健康")]);
    assert!(got[0].dir.starts_with(a.path()));
}
