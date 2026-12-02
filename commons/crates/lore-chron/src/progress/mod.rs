//! P2 — milestone percentages and deadline states (docs/l-chron.md §4.3). Pure: everything
//! outside the milestone list comes through [`Env`].

use crate::lore::LoreRead;
use crate::types::*;
use chrono::NaiveDate;
use std::collections::{BTreeMap, BTreeSet};

/// What the computation may look up.
pub trait Env {
    /// Sum of a Count series' points from `since` (inclusive) to today.
    fn series_sum(&self, sid: &str, since: Option<NaiveDate>) -> Option<f64>;
    /// The last value of a Number series.
    fn series_last(&self, sid: &str) -> Option<f64>;
    fn lore(&self) -> &dyn LoreRead;
    fn anchors(&self) -> &[Anchor];
    fn today(&self) -> NaiveDate;
}

/// Points behind expected that make a milestone `Behind`.
pub const BEHIND_MARGIN: f64 = 10.0;

fn clamp_pct(x: f64) -> f64 {
    if x.is_nan() {
        0.0
    } else {
        x.clamp(0.0, 100.0)
    }
}

/// Number text without trailing `.0`, at most two decimals.
fn fmt_num(x: f64) -> String {
    format!("{}", (x * 100.0).round() / 100.0)
}

fn known(pct: f64, detail: String) -> ProgressValue {
    ProgressValue { pct: clamp_pct(pct), detail, state: None, due: None, known: true }
}

fn unknown() -> ProgressValue {
    ProgressValue { pct: 0.0, detail: String::new(), state: None, due: None, known: false }
}

/// Ids of milestones that lie on a parent cycle.
fn cyclic_nodes(ms: &[Milestone]) -> BTreeSet<&str> {
    let parent: BTreeMap<&str, &str> =
        ms.iter().filter_map(|m| m.parent.as_deref().map(|p| (m.id.as_str(), p))).collect();
    let mut out = BTreeSet::new();
    for m in ms {
        // Walk up; if we come back to `m` it is on a cycle.
        let mut cur = m.id.as_str();
        let mut steps = 0;
        while let Some(&p) = parent.get(cur) {
            if p == m.id {
                out.insert(m.id.as_str());
                break;
            }
            cur = p;
            steps += 1;
            if steps > ms.len() {
                break;
            }
        }
    }
    out
}

/// Every milestone's value. Children before parents; a cycle or a missing parent never loops
/// (such a node is computed as if it had no children). Clamped to 0–100.
pub fn evaluate(ms: &[Milestone], env: &dyn Env) -> BTreeMap<Id, ProgressValue> {
    let cyc = cyclic_nodes(ms);
    let by_id: BTreeMap<&str, &Milestone> = ms.iter().map(|m| (m.id.as_str(), m)).collect();
    let mut kids: BTreeMap<&str, Vec<&Milestone>> = BTreeMap::new();
    for m in ms {
        if let Some(p) = m.parent.as_deref() {
            if by_id.contains_key(p) && !cyc.contains(p) {
                kids.entry(p).or_default().push(m);
            }
        }
    }
    let mut done: BTreeMap<Id, ProgressValue> = BTreeMap::new();
    for m in ms {
        compute(m, &kids, env, &mut done);
    }
    done
}

fn compute(
    m: &Milestone,
    kids: &BTreeMap<&str, Vec<&Milestone>>,
    env: &dyn Env,
    done: &mut BTreeMap<Id, ProgressValue>,
) {
    if done.contains_key(&m.id) {
        return;
    }
    let children: Vec<&Milestone> = kids.get(m.id.as_str()).cloned().unwrap_or_default();
    for c in &children {
        compute(c, kids, env, done);
    }
    let vals: Vec<(f64, &ProgressValue)> = children.iter().filter_map(|c| done.get(&c.id).map(|v| (c.weight, v))).collect();
    let v = evaluate_one(m, &vals, env);
    done.insert(m.id.clone(), v);
}

/// One milestone alone; `children` = the already computed values of its children with weights.
pub fn evaluate_one(m: &Milestone, children: &[(f64, &ProgressValue)], env: &dyn Env) -> ProgressValue {
    let mut v = base_value(m, children, env);
    v.pct = clamp_pct(v.pct);
    if let Some(d) = &m.deadline {
        if let Some(due) = due_date(d, env.anchors()) {
            v.due = Some(due);
            let start = m.start.unwrap_or(m.created);
            v.state = Some(deadline_state(v.pct, start, due, env.today()));
        }
    }
    v
}

fn base_value(m: &Milestone, children: &[(f64, &ProgressValue)], env: &dyn Env) -> ProgressValue {
    match &m.progress {
        Progress::Manual { pct } => known(*pct, String::new()),
        Progress::Checklist { items } => {
            let total = items.len();
            let n = items.iter().filter(|i| i.done).count();
            let pct = if total == 0 { 0.0 } else { n as f64 / total as f64 * 100.0 };
            known(pct, format!("{n} / {total}"))
        }
        Progress::Counter { series, target, baseline } => {
            if *target <= 0.0 {
                return unknown();
            }
            match env.series_sum(series, m.start) {
                Some(sum) => {
                    let cur = baseline + sum;
                    known(cur / target * 100.0, format!("{} / {}", fmt_num(cur), fmt_num(*target)))
                }
                None => unknown(),
            }
        }
        Progress::SeriesGoal { series, target, baseline } => {
            if target == baseline {
                return unknown();
            }
            match env.series_last(series) {
                Some(last) => known(
                    (last - baseline) / (target - baseline) * 100.0,
                    format!("{} → {}", fmt_num(last), fmt_num(*target)),
                ),
                None => unknown(),
            }
        }
        Progress::Children => {
            let ks: Vec<(f64, f64)> = children
                .iter()
                .filter(|(_, v)| v.known)
                .map(|(w, v)| (if w.is_finite() && *w > 0.0 { *w } else { 0.0 }, v.pct))
                .collect();
            if ks.is_empty() {
                return unknown();
            }
            let wsum: f64 = ks.iter().map(|x| x.0).sum();
            let pct = if wsum > 0.0 {
                ks.iter().map(|(w, p)| w * p).sum::<f64>() / wsum
            } else {
                ks.iter().map(|x| x.1).sum::<f64>() / ks.len() as f64
            };
            known(pct, String::new())
        }
        Progress::Brain { query } => match env.lore().brain_ratio(query) {
            Some(r) if r.total == 0 => known(0.0, "0 張".into()),
            Some(r) => known(r.done as f64 / r.total as f64 * 100.0, format!("{} / {} 張", r.done, r.total)),
            None => unknown(),
        },
        Progress::Reader { papers, folder } => reader_value(papers, folder.as_deref(), env),
        Progress::Folder { path, done } => folder_value(path, done, env),
    }
}

fn is_pdf(name: &str) -> bool {
    name.to_lowercase().ends_with(".pdf")
}

fn reader_value(papers: &[String], folder: Option<&str>, env: &dyn Env) -> ProgressValue {
    let mut shas: Vec<String> = papers.to_vec();
    if let Some(f) = folder {
        match env.lore().folder_files(f) {
            Some(files) => shas.extend(files.into_iter().filter(|x| is_pdf(&x.name)).map(|x| x.sha256)),
            None => return unknown(),
        }
    }
    let mut seen = BTreeSet::new();
    shas.retain(|s| seen.insert(s.clone()));
    let Some(ratios) = env.lore().reader_ratios(&shas) else {
        return unknown();
    };
    let pcts: Vec<f64> = ratios
        .iter()
        .filter(|(_, r)| r.total > 0)
        .map(|(_, r)| r.done as f64 / r.total as f64 * 100.0)
        .collect();
    let n = pcts.len();
    let finished = pcts.iter().filter(|p| **p >= 90.0).count();
    let pct = if n == 0 { 0.0 } else { pcts.iter().sum::<f64>() / n as f64 };
    known(pct, format!("{finished} 篇讀完 / {n} 篇"))
}

fn folder_value(path: &str, rule: &FolderDone, env: &dyn Env) -> ProgressValue {
    let Some(files) = env.lore().folder_files(path) else {
        return unknown();
    };
    let (n, total) = match rule {
        FolderDone::ReaderUnderstood { min_pct } => {
            let pdfs: Vec<&crate::lore::FileRef> = files.iter().filter(|f| is_pdf(&f.name)).collect();
            let shas: Vec<String> = pdfs.iter().map(|f| f.sha256.clone()).collect();
            let Some(ratios) = env.lore().reader_ratios(&shas) else {
                return unknown();
            };
            let ok: BTreeSet<&str> = ratios
                .iter()
                .filter(|(_, r)| r.total > 0 && r.done as f64 / r.total as f64 * 100.0 >= *min_pct)
                .map(|(s, _)| s.as_str())
                .collect();
            (pdfs.iter().filter(|f| ok.contains(f.sha256.as_str())).count(), pdfs.len())
        }
        FolderDone::Tagged { tag } => {
            let want = tag.trim().to_lowercase();
            let n = files.iter().filter(|f| f.finder_tags.iter().any(|t| t.trim().to_lowercase() == want)).count();
            (n, files.len())
        }
    };
    let pct = if total == 0 { 0.0 } else { n as f64 / total as f64 * 100.0 };
    known(pct, format!("{n} / {total} 個檔案"))
}

/// The deadline as a date; `None` without one or when its anchor is missing.
pub fn due_date(d: &Deadline, anchors: &[Anchor]) -> Option<NaiveDate> {
    match d {
        Deadline::Date { date } => Some(*date),
        Deadline::Relative { anchor, offset_days } => anchors
            .iter()
            .find(|a| a.name == *anchor)
            .and_then(|a| a.date.checked_add_signed(chrono::Duration::days(*offset_days))),
    }
}

/// Done ≥ 100; past `due` → Overdue; below expected − [`BEHIND_MARGIN`] → Behind; else OnTrack.
/// Expected = elapsed ÷ (due − start), clamped 0–100.
pub fn deadline_state(pct: f64, start: NaiveDate, due: NaiveDate, today: NaiveDate) -> DeadlineState {
    if pct >= 100.0 {
        return DeadlineState::Done;
    }
    if today > due {
        return DeadlineState::Overdue;
    }
    let expected = if due <= start {
        100.0
    } else {
        let span = (due - start).num_days() as f64;
        ((today - start).num_days() as f64 / span * 100.0).clamp(0.0, 100.0)
    };
    if pct < expected - BEHIND_MARGIN {
        DeadlineState::Behind
    } else {
        DeadlineState::OnTrack
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lore::{FileRef, Ratio, Suggestion};

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    #[derive(Default)]
    struct FakeLore {
        brain: Option<Ratio>,
        ratios: Vec<(String, Ratio)>,
        files: Option<Vec<FileRef>>,
    }
    impl LoreRead for FakeLore {
        fn brain_ratio(&self, _: &LoreQuery) -> Option<Ratio> {
            self.brain.clone()
        }
        fn reader_ratios(&self, papers: &[String]) -> Option<Vec<(String, Ratio)>> {
            Some(self.ratios.iter().filter(|(s, _)| papers.contains(s)).cloned().collect())
        }
        fn folder_files(&self, _: &str) -> Option<Vec<FileRef>> {
            self.files.clone()
        }
        fn tagged_files(&self, _: &[String], _: usize) -> Option<Vec<FileRef>> {
            None
        }
        fn suggest(&self, _: &str, _: &[String], _: usize) -> Vec<Suggestion> {
            vec![]
        }
        fn record_used(&self, _: &[String]) {}
    }

    struct FakeEnv {
        sum: Option<f64>,
        last: Option<f64>,
        lore: FakeLore,
        anchors: Vec<Anchor>,
        today: NaiveDate,
    }
    impl Default for FakeEnv {
        fn default() -> Self {
            FakeEnv { sum: None, last: None, lore: FakeLore::default(), anchors: vec![], today: d(2026, 12, 2) }
        }
    }
    impl Env for FakeEnv {
        fn series_sum(&self, _: &str, _: Option<NaiveDate>) -> Option<f64> {
            self.sum
        }
        fn series_last(&self, _: &str) -> Option<f64> {
            self.last
        }
        fn lore(&self) -> &dyn LoreRead {
            &self.lore
        }
        fn anchors(&self) -> &[Anchor] {
            &self.anchors
        }
        fn today(&self) -> NaiveDate {
            self.today
        }
    }

    fn ms(id: &str, parent: Option<&str>, weight: f64, progress: Progress) -> Milestone {
        Milestone {
            id: id.into(),
            parent: parent.map(String::from),
            title: id.into(),
            tags: vec![],
            start: None,
            created: d(2026, 11, 1),
            deadline: None,
            weight,
            order: 0,
            done_at: None,
            progress,
        }
    }
    fn r(done: u64, total: u64) -> Ratio {
        Ratio { done, total }
    }
    fn file(sha: &str, name: &str, tags: &[&str]) -> FileRef {
        FileRef {
            sha256: sha.into(),
            path: format!("/x/{name}"),
            name: name.into(),
            finder_tags: tags.iter().map(|s| s.to_string()).collect(),
        }
    }
    fn one(m: Milestone, env: &FakeEnv) -> ProgressValue {
        evaluate(&[m.clone()], env).remove(&m.id).unwrap()
    }

    #[test]
    fn manual_clamped() {
        let env = FakeEnv::default();
        assert_eq!(one(ms("a", None, 1.0, Progress::Manual { pct: 150.0 }), &env).pct, 100.0);
        assert_eq!(one(ms("a", None, 1.0, Progress::Manual { pct: -5.0 }), &env).pct, 0.0);
        let v = one(ms("a", None, 1.0, Progress::Manual { pct: 40.0 }), &env);
        assert!(v.known && v.pct == 40.0 && v.detail.is_empty());
    }

    #[test]
    fn checklist_counts() {
        let env = FakeEnv::default();
        let it = |done| CheckItem { text: "t".into(), done };
        let items = vec![it(true), it(true), it(true), it(false), it(false)];
        let v = one(ms("a", None, 1.0, Progress::Checklist { items }), &env);
        assert_eq!((v.pct, v.detail.as_str()), (60.0, "3 / 5"));
        let v = one(ms("a", None, 1.0, Progress::Checklist { items: vec![] }), &env);
        assert_eq!((v.pct, v.detail.as_str(), v.known), (0.0, "0 / 0", true));
    }

    #[test]
    fn counter_with_baseline() {
        let env = FakeEnv { sum: Some(1640.0), ..Default::default() };
        let p = Progress::Counter { series: "s".into(), target: 4000.0, baseline: 500.0 };
        let v = one(ms("a", None, 1.0, p), &env);
        assert_eq!(v.detail, "2140 / 4000");
        assert!((v.pct - 53.5).abs() < 1e-9);
        let bad = Progress::Counter { series: "s".into(), target: 0.0, baseline: 0.0 };
        assert!(!one(ms("a", None, 1.0, bad), &env).known);
        let none = FakeEnv::default();
        let p = Progress::Counter { series: "s".into(), target: 10.0, baseline: 0.0 };
        assert!(!one(ms("a", None, 1.0, p), &none).known);
    }

    #[test]
    fn series_goal_downwards() {
        let env = FakeEnv { last: Some(72.5), ..Default::default() };
        let p = Progress::SeriesGoal { series: "s".into(), target: 68.0, baseline: 80.0 };
        let v = one(ms("a", None, 1.0, p), &env);
        assert!((v.pct - 62.5).abs() < 1e-9);
        assert_eq!(v.detail, "72.5 → 68");
        let same = Progress::SeriesGoal { series: "s".into(), target: 80.0, baseline: 80.0 };
        assert!(!one(ms("a", None, 1.0, same), &env).known);
    }

    #[test]
    fn children_weighted_skip_unknown() {
        let env = FakeEnv::default();
        let list = vec![
            ms("p", None, 1.0, Progress::Children),
            ms("c1", Some("p"), 3.0, Progress::Manual { pct: 100.0 }),
            ms("c2", Some("p"), 1.0, Progress::Manual { pct: 0.0 }),
            // unknown: Counter without data
            ms("c3", Some("p"), 5.0, Progress::Counter { series: "s".into(), target: 10.0, baseline: 0.0 }),
            ms("z", None, 1.0, Progress::Children),
            ms("z1", Some("z"), 0.0, Progress::Manual { pct: 100.0 }),
            ms("z2", Some("z"), -2.0, Progress::Manual { pct: 50.0 }),
            ms("empty", None, 1.0, Progress::Children),
        ];
        let out = evaluate(&list, &env);
        assert!((out["p"].pct - 75.0).abs() < 1e-9 && out["p"].known);
        assert!((out["z"].pct - 75.0).abs() < 1e-9); // all weights 0 -> plain mean
        assert!(!out["empty"].known);
        assert!(!out["c3"].known);
    }

    #[test]
    fn cycle_does_not_loop() {
        let env = FakeEnv::default();
        let list = vec![
            ms("a", Some("b"), 1.0, Progress::Children),
            ms("b", Some("a"), 1.0, Progress::Children),
            ms("self", Some("self"), 1.0, Progress::Children),
            ms("orphan", Some("nope"), 1.0, Progress::Children),
            ms("leaf", Some("a"), 1.0, Progress::Manual { pct: 10.0 }),
        ];
        let out = evaluate(&list, &env);
        assert_eq!(out.len(), 5);
        assert!(!out["a"].known && !out["b"].known && !out["self"].known && !out["orphan"].known);
        assert_eq!(out["leaf"].pct, 10.0);
    }

    #[test]
    fn brain_ratio_and_zero_total() {
        let q = || Progress::Brain { query: LoreQuery::default() };
        let env = FakeEnv { lore: FakeLore { brain: Some(r(12, 40)), ..Default::default() }, ..Default::default() };
        let v = one(ms("a", None, 1.0, q()), &env);
        assert_eq!((v.pct, v.detail.as_str()), (30.0, "12 / 40 張"));
        let env = FakeEnv { lore: FakeLore { brain: Some(r(0, 0)), ..Default::default() }, ..Default::default() };
        let v = one(ms("a", None, 1.0, q()), &env);
        assert_eq!((v.pct, v.known, v.detail.as_str()), (0.0, true, "0 張"));
    }

    #[test]
    fn brain_missing_is_unknown() {
        let env = FakeEnv::default();
        let v = one(ms("a", None, 1.0, Progress::Brain { query: LoreQuery::default() }), &env);
        assert!(!v.known && v.pct == 0.0);
    }

    #[test]
    fn reader_folder_pdfs_mean() {
        let lore = FakeLore {
            ratios: vec![
                ("p1".into(), r(10, 10)),
                ("f1".into(), r(5, 10)),
                ("f2".into(), r(9, 10)),
                ("f3".into(), r(0, 0)),
            ],
            files: Some(vec![
                file("f1", "a.PDF", &[]),
                file("f2", "b.pdf", &[]),
                file("f3", "c.pdf", &[]),
                file("n1", "notes.txt", &[]),
            ]),
            ..Default::default()
        };
        let env = FakeEnv { lore, ..Default::default() };
        let p = Progress::Reader { papers: vec!["p1".into()], folder: Some("/x".into()) };
        let v = one(ms("a", None, 1.0, p), &env);
        assert!((v.pct - (100.0 + 50.0 + 90.0) / 3.0).abs() < 1e-9);
        assert_eq!(v.detail, "2 篇讀完 / 3 篇");
        // folder unreadable -> unknown
        let env = FakeEnv::default();
        let p = Progress::Reader { papers: vec![], folder: Some("/x".into()) };
        assert!(!one(ms("a", None, 1.0, p), &env).known);
    }

    #[test]
    fn folder_reader_understood_threshold() {
        let lore = FakeLore {
            ratios: vec![("f1".into(), r(5, 10)), ("f2".into(), r(8, 10)), ("f3".into(), r(10, 10))],
            files: Some(vec![
                file("f1", "a.pdf", &[]),
                file("f2", "b.pdf", &[]),
                file("f3", "c.pdf", &[]),
                file("f4", "d.pdf", &[]),
            ]),
            ..Default::default()
        };
        let env = FakeEnv { lore, ..Default::default() };
        let p = Progress::Folder { path: "/x".into(), done: FolderDone::ReaderUnderstood { min_pct: 80.0 } };
        let v = one(ms("a", None, 1.0, p), &env);
        assert_eq!((v.pct, v.detail.as_str()), (50.0, "2 / 4 個檔案"));
    }

    #[test]
    fn folder_tagged_case_insensitive() {
        let lore = FakeLore {
            files: Some(vec![
                file("1", "a.txt", &["Done"]),
                file("2", "b.txt", &[" done "]),
                file("3", "c.txt", &["red"]),
                file("4", "d.txt", &[]),
            ]),
            ..Default::default()
        };
        let env = FakeEnv { lore, ..Default::default() };
        let p = Progress::Folder { path: "/x".into(), done: FolderDone::Tagged { tag: "DONE".into() } };
        let v = one(ms("a", None, 1.0, p), &env);
        assert_eq!((v.pct, v.detail.as_str()), (50.0, "2 / 4 個檔案"));
    }

    #[test]
    fn relative_deadline_from_anchor() {
        let env = FakeEnv { anchors: vec![Anchor { name: "exam".into(), date: d(2026, 12, 20) }], ..Default::default() };
        let mut m = ms("a", None, 1.0, Progress::Manual { pct: 50.0 });
        m.deadline = Some(Deadline::Relative { anchor: "exam".into(), offset_days: -10 });
        let v = one(m, &env);
        assert_eq!(v.due, Some(d(2026, 12, 10)));
        assert!(v.state.is_some());
    }

    #[test]
    fn missing_anchor_no_due() {
        let env = FakeEnv::default();
        let mut m = ms("a", None, 1.0, Progress::Manual { pct: 50.0 });
        m.deadline = Some(Deadline::Relative { anchor: "exam".into(), offset_days: 0 });
        let v = one(m, &env);
        assert_eq!((v.due, v.state), (None, None));
    }

    #[test]
    fn state_done_overdue_behind_ontrack() {
        let (s, due) = (d(2026, 11, 1), d(2026, 12, 11)); // 40 days
        let today = d(2026, 12, 1); // 30 days in: expected 75
        assert_eq!(deadline_state(100.0, s, due, d(2027, 1, 1)), DeadlineState::Done);
        assert_eq!(deadline_state(50.0, s, due, d(2026, 12, 12)), DeadlineState::Overdue);
        assert_eq!(deadline_state(64.0, s, due, today), DeadlineState::Behind);
        assert_eq!(deadline_state(65.0, s, due, today), DeadlineState::OnTrack);
        assert_eq!(deadline_state(0.0, s, due, d(2026, 10, 1)), DeadlineState::OnTrack);
        assert_eq!(deadline_state(0.0, s, due, due), DeadlineState::Behind);
    }

    #[test]
    fn due_before_start_expected_full() {
        let (s, due) = (d(2026, 12, 5), d(2026, 12, 1));
        assert_eq!(deadline_state(80.0, s, due, d(2026, 12, 1)), DeadlineState::Behind);
        assert_eq!(deadline_state(95.0, s, due, d(2026, 12, 1)), DeadlineState::OnTrack);
        assert_eq!(deadline_state(95.0, s, s, s), DeadlineState::OnTrack);
    }
}
