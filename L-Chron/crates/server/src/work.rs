//! Background work: `lorechron-cli due` (launchd, every 15 minutes) runs [`run_due`]; the server
//! calls [`refresh_digest`] (digest rebuild) and [`StoreSinks`] (「立刻抓」) from its routes. Every
//! write takes the data folder's write lock; a source never runs twice at once (the crawler's
//! per-source lock file), so the CLI and a 「立刻抓」 click cannot collide.

use crate::llm::Models;
use crate::reminders;
use ch_crawl::{Crawler, Policy, RunReport, Sinks};
use chrono::{DateTime, Datelike, Duration as Days, Local, NaiveDate, Weekday};
use lore_chron::llm::{self as cl, DigestAsk, task};
use lore_chron::store::Store;
use lore_chron::{Digest, DigestPeriod, Entry, FeedItem, Point, SourceKind};
use lore_research::http::ReqwestHttp;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// How long a write waits for the data folder's lock.
const LOCK_WAIT_MS: u64 = crate::LOCK_WAIT_MS;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DueReport {
    pub sources: Vec<RunReport>,
    pub reminders: reminders::SyncReport,
    pub digests: usize,
    pub errors: Vec<String>,
}

/// The crawler with the real HTTP client and the polite default policy.
pub fn crawler(cache: &Path) -> Crawler {
    let policy = Policy::default();
    Crawler::new(Box::new(ReqwestHttp::new(&policy.user_agent, policy.timeout)), cache, policy)
}

/// What is due now: sources whose time has come, the Reminders list, stale digests (yesterday,
/// last week, last month), the crawl cache retention. Safe to run twice.
pub async fn run_due(store: &Store, crawler: &Crawler, models: &Models, now: DateTime<Local>, rem: &(dyn reminders::Runner + Sync)) -> DueReport {
    let mut rep = DueReport::default();
    let today = now.date_naive();
    let projects = match store.projects() {
        Ok(p) => p.into_iter().filter(|p| !p.archived).collect::<Vec<_>>(),
        Err(e) => {
            push_err(&mut rep.errors, e.to_string());
            vec![]
        }
    };

    // 1. due sources, one record of each source's last run (the crawler keeps it)
    for p in &projects {
        for src in store.sources(&p.id).unwrap_or_default() {
            if !ch_crawl::next_due(&src, crawler.last_started(&src.id), now).is_some_and(|t| t <= now) {
                continue;
            }
            let r = crawler.run(&p.id, &src, &StoreSinks::new(store.root(), &p.id), models, now).await;
            if r.busy {
                continue; // somebody else is running it right now
            }
            for e in &r.errors {
                push_err(&mut rep.errors, format!("{}：{e}", src.name));
            }
            rep.sources.push(r);
        }
    }

    // 2. the Reminders list (native app; quietly nothing elsewhere)
    match reminders::sync(store, rem, now.naive_local()) {
        Ok(r) => rep.reminders = r,
        Err(e) => push_err(&mut rep.errors, e),
    }

    // 3. digests: yesterday, last week, last month, per active project
    for p in &projects {
        for per in &last_periods(today) {
            match refresh(store, models, &p.id, per, true, today).await {
                Ok(true) => rep.digests += 1,
                Ok(false) => {}
                Err(e) => push_err(&mut rep.errors, format!("{}：{e}", p.name)),
            }
        }
    }

    // 4. crawl cache retention (reads the seen lists; rewrites one only when it has old lines)
    crawler.purge(now);
    rep
}

fn push_err(errors: &mut Vec<String>, e: String) {
    if !errors.contains(&e) {
        errors.push(e);
    }
}

/// Make the digest of `period` for a project when missing or stale (layered: day from entries
/// and feed, week from day digests, month from week digests). True when one was written.
pub async fn refresh_digest(store: &Store, models: &Models, pid: &str, period: &DigestPeriod) -> Result<bool, String> {
    refresh(store, models, pid, period, true, Local::now().date_naive()).await
}

/// Writes crawl results through the store, one lock per write (opened per write, so it is
/// `Send` for the server's routes).
pub struct StoreSinks {
    data: PathBuf,
    project: String,
}

impl StoreSinks {
    pub fn new(data: &Path, project: &str) -> StoreSinks {
        StoreSinks { data: data.to_path_buf(), project: project.to_string() }
    }

    fn locked<T>(&self, f: impl FnOnce(&Store) -> lore_chron::Result<T>) -> lore_chron::Result<T> {
        let store = Store::open(&self.data)?;
        let _lock = store.lock(LOCK_WAIT_MS)?;
        f(&store)
    }
}

impl Sinks for StoreSinks {
    fn feed(&self, folder: &str, items: &[FeedItem]) -> lore_chron::Result<()> {
        self.locked(|s| s.feed_append(&self.project, folder, items))
    }
    fn point(&self, series: &str, p: &Point) -> lore_chron::Result<()> {
        self.locked(|s| s.add_point(&self.project, series, p))
    }
    fn rule_broken(&self, source: &str) -> lore_chron::Result<()> {
        self.locked(|s| {
            let mut all = s.sources(&self.project)?;
            let mut changed = false;
            for src in all.iter_mut().filter(|x| x.id == source) {
                if let SourceKind::Page { rule: Some(r), .. } = &mut src.kind {
                    r.broken = true;
                    changed = true;
                }
            }
            if changed { s.put_sources(&self.project, &all) } else { Ok(()) }
        })
    }
}

// ───────────────────────────── digests ─────────────────────────────

/// Yesterday, last ISO week and last month, as of `today`.
pub(crate) fn last_periods(today: NaiveDate) -> [DigestPeriod; 3] {
    let y = today - Days::days(1);
    let w = (today - Days::days(7)).iso_week();
    let first = today.with_day(1).unwrap_or(today);
    let m = first - Days::days(1);
    [DigestPeriod::Day { date: y }, DigestPeriod::Week { year: w.year(), week: w.week() }, DigestPeriod::Month { year: m.year(), month: m.month() }]
}

/// First and last day (inclusive) of a period.
pub(crate) fn period_range(p: &DigestPeriod) -> Option<(NaiveDate, NaiveDate)> {
    match p {
        DigestPeriod::Day { date } => Some((*date, *date)),
        DigestPeriod::Week { year, week } => {
            let a = NaiveDate::from_isoywd_opt(*year, *week, Weekday::Mon)?;
            Some((a, a + Days::days(6)))
        }
        DigestPeriod::Month { year, month } => {
            let a = NaiveDate::from_ymd_opt(*year, *month, 1)?;
            let next = if *month == 12 { NaiveDate::from_ymd_opt(*year + 1, 1, 1)? } else { NaiveDate::from_ymd_opt(*year, *month + 1, 1)? };
            Some((a, next - Days::days(1)))
        }
    }
}

/// The lower digests a period is made from: a week → its 7 days, a month → the weeks that
/// overlap it, a day → none (it reads entries and feed).
pub(crate) fn lower_periods(p: &DigestPeriod) -> Vec<DigestPeriod> {
    let Some((from, to)) = period_range(p) else { return vec![] };
    match p {
        DigestPeriod::Day { .. } => vec![],
        DigestPeriod::Week { .. } => (0..7).map(|i| DigestPeriod::Day { date: from + Days::days(i) }).collect(),
        DigestPeriod::Month { .. } => {
            let mut out: Vec<DigestPeriod> = vec![];
            let mut d = from;
            while d <= to {
                let w = d.iso_week();
                let per = DigestPeriod::Week { year: w.year(), week: w.week() };
                if !out.contains(&per) {
                    out.push(per);
                }
                d += Days::days(1);
            }
            out
        }
    }
}

fn period_label(p: &DigestPeriod) -> String {
    match p {
        DigestPeriod::Day { date } => date.format("%Y-%m-%d").to_string(),
        DigestPeriod::Week { year, week } => format!("{year}-W{week:02}"),
        DigestPeriod::Month { year, month } => format!("{year}-{month:02}"),
    }
}

fn clip(s: &str, max: usize) -> String {
    let s = s.trim();
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let mut t: String = s.chars().take(max).collect();
        t.push('…');
        t
    }
}

/// A day's entries as prompt lines: at most 80, each at most 400 characters.
pub(crate) fn entry_lines(entries: &[Entry]) -> Vec<String> {
    entries
        .iter()
        .take(80)
        .map(|e| match e.time {
            Some(t) => format!("{} {}", t.format("%H:%M"), clip(&e.text, 400)),
            None => clip(&e.text, 400),
        })
        .collect()
}

/// Feed items dated within `from..=to`, reading only the month files that overlap.
fn feed_in_range(store: &Store, pid: &str, from: NaiveDate, to: NaiveDate, cap: usize) -> Vec<FeedItem> {
    let mut out = vec![];
    for (folder, months) in store.feed_folders(pid).unwrap_or_default() {
        for ym in months {
            let Some((y, m)) = ym.split_once('-').and_then(|(y, m)| Some((y.parse::<i32>().ok()?, m.parse::<u32>().ok()?))) else { continue };
            let Some((a, b)) = period_range(&DigestPeriod::Month { year: y, month: m }) else { continue };
            if b < from || a > to {
                continue;
            }
            out.extend(store.feed(pid, &folder, y, m).unwrap_or_default().into_iter().filter(|i| i.date >= from && i.date <= to));
        }
    }
    out.sort_by_key(|i| (i.date, i.time));
    out.truncate(cap);
    out
}

/// The milestones finished in the period.
fn progress_lines(store: &Store, pid: &str, from: NaiveDate, to: NaiveDate) -> Vec<String> {
    store.milestones(pid).unwrap_or_default().into_iter().filter(|m| m.done_at.is_some_and(|d| d >= from && d <= to)).map(|m| format!("完成：{}", m.title)).collect()
}

/// Strip a code fence a model may wrap its text in.
fn clean_answer(a: &str) -> String {
    let t = a.trim();
    let t = t.strip_prefix("```").map(|r| r.split_once('\n').map(|x| x.1).unwrap_or(r)).unwrap_or(t);
    t.strip_suffix("```").unwrap_or(t).trim().to_string()
}

/// `make_lower`: when true, lower digests of a week are refreshed too (made when missing,
/// remade when stale); when false (a month's weeks) a missing one is made from the day digests
/// that already exist, and existing ones are used as they are. `today` bounds which lower
/// periods are worth making.
async fn refresh(store: &Store, models: &Models, pid: &str, period: &DigestPeriod, make_lower: bool, today: NaiveDate) -> Result<bool, String> {
    let project = store.project(pid).map_err(|e| e.to_string())?;
    let (from, to) = period_range(period).ok_or_else(|| "日期不正確".to_string())?;

    let mut lines = vec![];
    let mut feed = vec![];
    match period {
        DigestPeriod::Day { date } => {
            lines = entry_lines(&store.entries(pid, *date, *date).map_err(|e| e.to_string())?);
            feed = feed_in_range(store, pid, *date, *date, 40);
        }
        _ => {
            for lower in lower_periods(period) {
                let start = period_range(&lower).map(|r| r.0).unwrap_or(from);
                if start > today {
                    continue;
                }
                let mut d = store.digest(pid, &lower).map_err(|e| e.to_string())?;
                if make_lower || d.is_none() {
                    // Week → days (which have nothing below); month → weeks, made from days that exist.
                    let lower_make = matches!(lower, DigestPeriod::Day { .. });
                    let r = Box::pin(refresh(store, models, pid, &lower, lower_make, today)).await;
                    if let Err(e) = r {
                        if d.is_none() {
                            return Err(e);
                        }
                    }
                    d = store.digest(pid, &lower).map_err(|e| e.to_string())?;
                }
                if let Some(d) = d {
                    lines.push(format!("{}：{}", period_label(&lower), d.text.trim()));
                }
            }
        }
    }
    let progress = progress_lines(store, pid, from, to);
    if lines.is_empty() && feed.is_empty() && progress.is_empty() {
        return Ok(false);
    }
    let ask = DigestAsk { project: project.name.clone(), period: period.clone(), lines, feed, progress };
    let hash = cl::digest_inputs_hash(&ask);
    if store.digest(pid, period).map_err(|e| e.to_string())?.is_some_and(|d| d.inputs == hash) {
        return Ok(false);
    }
    let answer = models.complete(task::DIGEST, &cl::digest_prompt(&ask)).await?;
    let text = clean_answer(&answer);
    if text.is_empty() {
        return Err("模型沒有回傳摘要".into());
    }
    let _g = store.lock(LOCK_WAIT_MS).map_err(|e| e.to_string())?;
    store.put_digest(pid, &Digest { period: period.clone(), text, inputs: hash }).map_err(|e| e.to_string())?;
    Ok(true)
}

// ───────────────────────────── tests ─────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::NaiveTime;
    use lore_chron::{Project, SourceDef};
    use lore_research::http::{MockHttp, Response};

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }

    #[test]
    fn digest_layers_choose_inputs() {
        // A day reads entries, not digests.
        assert!(lower_periods(&DigestPeriod::Day { date: d(2026, 12, 1) }).is_empty());
        // ISO week 49 of 2026 is Mon 2026-11-30 .. Sun 2026-12-06.
        let wk = lower_periods(&DigestPeriod::Week { year: 2026, week: 49 });
        assert_eq!(wk.len(), 7);
        assert_eq!(wk[0], DigestPeriod::Day { date: d(2026, 11, 30) });
        assert_eq!(wk[6], DigestPeriod::Day { date: d(2026, 12, 6) });
        // November 2026 touches weeks 44 (Nov 1 is a Sunday) through 49 (Nov 30).
        let mo = lower_periods(&DigestPeriod::Month { year: 2026, month: 11 });
        assert_eq!(mo.first(), Some(&DigestPeriod::Week { year: 2026, week: 44 }));
        assert_eq!(mo.last(), Some(&DigestPeriod::Week { year: 2026, week: 49 }));
        assert_eq!(mo.len(), 6);
        // Year boundary: Jan 2027 starts in ISO week 53 of 2026.
        let jan = lower_periods(&DigestPeriod::Month { year: 2027, month: 1 });
        assert_eq!(jan[0], DigestPeriod::Week { year: 2026, week: 53 });
        // What `due` asks for on 2026-12-02: yesterday, last week, last month.
        assert_eq!(
            last_periods(d(2026, 12, 2)),
            [DigestPeriod::Day { date: d(2026, 12, 1) }, DigestPeriod::Week { year: 2026, week: 48 }, DigestPeriod::Month { year: 2026, month: 11 }]
        );
        assert_eq!(last_periods(d(2027, 1, 5))[2], DigestPeriod::Month { year: 2026, month: 12 });
    }

    #[test]
    fn entry_lines_are_capped() {
        let e = |i: usize, text: String| Entry {
            id: format!("e_{i}"),
            date: d(2026, 12, 1),
            time: (i == 0).then(|| NaiveTime::from_hms_opt(8, 5, 0).unwrap()),
            text,
            tags: vec![],
            refs: vec![],
            milestone: None,
            values: Default::default(),
            origin: Default::default(),
        };
        let es: Vec<Entry> = (0..100).map(|i| e(i, "字".repeat(500))).collect();
        let lines = entry_lines(&es);
        assert_eq!(lines.len(), 80);
        assert!(lines[0].starts_with("08:05 "));
        assert_eq!(lines[1].chars().count(), 401);
    }

    #[test]
    fn clean_answer_strips_fences() {
        assert_eq!(clean_answer("```\n今天讀了書。\n```"), "今天讀了書。");
        assert_eq!(clean_answer(" 今天讀了書。 "), "今天讀了書。");
    }

    fn new_project(store: &Store, name: &str) -> Project {
        let p = Project {
            id: lore_chron::ids::new(lore_chron::ids::PROJECT),
            name: name.into(),
            description: String::new(),
            tags: vec![],
            created: d(2026, 1, 1),
            archived: false,
            order: 0,
            anchors: vec![],
            layout: None,
            starter: None,
            intake: None,
        };
        store.put_project(&p).unwrap();
        p
    }

    fn entry(text: &str, day: NaiveDate) -> Entry {
        Entry { id: lore_chron::ids::new(lore_chron::ids::ENTRY), date: day, time: None, text: text.into(), tags: vec![], refs: vec![], milestone: None, values: Default::default(), origin: Default::default() }
    }

    #[tokio::test]
    async fn refresh_digest_skips_unchanged() {
        let t = tempfile::tempdir().unwrap();
        let store = Store::open(&t.path().join("data")).unwrap();
        let p = new_project(&store, "日語");
        let day = d(2026, 12, 1);
        let e = entry("讀了兩章", day);
        store.put_entry(&p.id, &e).unwrap();
        let ai = Models::scripted(&[(task::DIGEST, &["昨天讀了兩章。"][..])]);
        let per = DigestPeriod::Day { date: day };
        let today = d(2026, 12, 2);
        assert!(refresh(&store, &ai, &p.id, &per, true, today).await.unwrap());
        assert!(!refresh(&store, &ai, &p.id, &per, true, today).await.unwrap(), "same inputs: skipped");
        let mut e2 = e.clone();
        e2.text = "讀了三章".into();
        store.put_entry(&p.id, &e2).unwrap();
        assert!(refresh(&store, &ai, &p.id, &per, true, today).await.unwrap(), "changed inputs: remade");
        // a week over that day makes from the day digest, and an empty day makes nothing
        let wk = DigestPeriod::Week { year: 2026, week: 49 };
        assert!(refresh(&store, &ai, &p.id, &wk, true, today).await.unwrap());
        assert!(!refresh(&store, &ai, &p.id, &DigestPeriod::Day { date: d(2026, 12, 5) }, true, today).await.unwrap());
    }

    struct NoRem;
    impl reminders::Runner for NoRem {
        fn available(&self) -> bool {
            false
        }
        fn run(&self, _: &str) -> Result<String, String> {
            Err(String::new())
        }
    }

    #[tokio::test]
    async fn run_due_runs_what_is_due_once() {
        let t = tempfile::tempdir().unwrap();
        let store = Store::open(&t.path().join("data")).unwrap();
        let cache = t.path().join("cache");
        let p = new_project(&store, "新聞");
        let src = |name: &str, schedule| SourceDef {
            id: lore_chron::ids::new(lore_chron::ids::SOURCE),
            name: name.into(),
            kind: SourceKind::Feed { url: "https://example.com/feed.xml".into() },
            folder: "news".into(),
            schedule,
            outputs: Default::default(),
            paused: false,
            tags: vec![],
        };
        let daily = src("每天", lore_chron::Schedule::Daily { at: NaiveTime::from_hms_opt(0, 0, 0).unwrap() });
        let manual = src("手動", lore_chron::Schedule::Manual);
        store.put_sources(&p.id, &[daily.clone(), manual]).unwrap();
        let rss = r#"<rss version="2.0"><channel><item><title>甲</title><link>https://example.com/a</link><description>內文</description></item></channel></rss>"#;
        let http = MockHttp::new().on("robots.txt", Response::status(404, "")).on("feed.xml", Response::ok(rss));
        let c = Crawler::new(Box::new(http), &cache, Policy { min_gap: std::time::Duration::ZERO, ..Policy::default() });
        let ai = Models::scripted(&[(task::FEED, &[r#"{"summaries":["甲的摘要。"]}"#][..]), (task::DIGEST, &["摘要。"][..])]);
        let now = Local::now();
        let rep = run_due(&store, &c, &ai, now, &NoRem).await;
        assert_eq!(rep.sources.len(), 1, "only the daily one is due: {rep:?}");
        assert_eq!(rep.sources[0].new_items, 1);
        assert_eq!(c.last_run(&daily.id).unwrap().new_items, 1, "the one last-run record");
        // again at once: it ran today, so it is not due again
        let rep2 = run_due(&store, &c, &ai, now, &NoRem).await;
        assert!(rep2.sources.is_empty(), "{rep2:?}");
    }
}
