//! P8 — background work shared by the server (on open, on a timer while open) and
//! `lorechron-cli due` (launchd). FROZEN signatures. Every function takes the data folder's
//! write lock for its writes and is safe to run twice.
//!
//! Layout of this file: the frozen functions, a few extra `pub` helpers for the CLI
//! (`run_source`, `purge`, `system_notify`), then the `*_with` generic cores (so tests can
//! pass fakes instead of [`Models`]), then pure helpers (digests, battery). Reminders are in
//! [`crate::reminders`] (native Reminders app).

use crate::llm::Models;
use crate::reminders::{self, Nudge, Osascript};
use async_trait::async_trait;
use lore_chron::llm::{self as cl, task, DigestAsk, Prompt};
use lore_chron::lore::{LocalLore, LoreRead};
use lore_chron::progress;
use lore_chron::rows::StoreEnv;
use lore_chron::store::Store;
use lore_chron::{Digest, DigestPeriod, Entry, FeedItem, Point, Project, SourceDef, SourceKind};
use ch_crawl::{Crawler, LocalItems, Policy, Sinks, Summarize};
use chrono::{DateTime, Datelike, Duration as Days, Local, NaiveDate, Weekday};
use lore_research::http::{Http, ReqwestHttp};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

/// How long a write waits for the data folder's lock.
const LOCK_WAIT_MS: u64 = 2000;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DueReport {
    pub sources: Vec<ch_crawl::RunReport>,
    pub reminders: crate::reminders::SyncReport,
    pub digests: usize,
    pub snapshots: usize,
    pub purged_bytes: u64,
    pub errors: Vec<String>,
}

// ───────────────────────────── the frozen functions ─────────────────────────────

/// Everything that is due: due sources, the Reminders list, stale digests (day
/// digests of yesterday, week of last week, month of last month), today's progress
/// snapshot, crawl cache purge. `ac_only`: skip sources when on battery.
pub async fn run_due(store: &Store, cache: &Path, models: &Models, now: DateTime<Local>, ac_only: bool) -> DueReport {
    let policy = Policy::default();
    let http: Box<dyn Http> = Box::new(ReqwestHttp::new(&policy.user_agent, policy.timeout));
    let lore = LocalLore::discover(Some(lore_home::Home::discover(store.root())));
    run_due_with(store, cache, models, http, &lore, now, ac_only && on_battery(), &Osascript).await
}

/// Reminders whose day is `now`'s (for `/api/today`); nothing is written or remembered.
pub fn due_reminders(store: &Store, now: DateTime<Local>) -> Vec<Nudge> {
    crate::reminders::due_today(store, now.naive_local())
}

/// Make the digest of `period` for a project when missing or stale (layered: day from entries
/// and feed, week from day digests, month from week digests).
pub async fn refresh_digest(store: &Store, models: &Models, pid: &str, period: &DigestPeriod) -> Result<bool, String> {
    refresh_digest_with(store, models, pid, period, true, Local::now().date_naive()).await
}

// ───────────────────────────── extras for the CLI ─────────────────────────────

/// One source now (`lorechron-cli run`), whether or not it is due. The run time is recorded
/// like a scheduled run.
pub async fn run_source(store: &Store, cache: &Path, models: &Models, pid: &str, source: &str, now: DateTime<Local>) -> Result<ch_crawl::RunReport, String> {
    let src = store
        .sources(pid)
        .map_err(|e| e.to_string())?
        .into_iter()
        .find(|s| s.id == source || s.name == source)
        .ok_or_else(|| format!("找不到來源：{source}"))?;
    let policy = Policy::default();
    let http: Box<dyn Http> = Box::new(ReqwestHttp::new(&policy.user_agent, policy.timeout));
    let crawler = Crawler::new(http, cache, policy);
    let sinks = StoreSinks { store, pid };
    let report = crawler.run(pid, &src, &sinks, models, &NoLocal, now).await;
    let mut runs = LastRuns::load(cache);
    runs.set(pid, &src.id, now);
    runs.save(cache);
    Ok(report)
}

/// Crawl cache retention (`lorechron-cli purge`). Returns bytes freed.
pub fn purge(cache: &Path, now: DateTime<Local>) -> u64 {
    let policy = Policy::default();
    let http: Box<dyn Http> = Box::new(ReqwestHttp::new(&policy.user_agent, policy.timeout));
    Crawler::new(http, cache, policy).purge(now)
}

/// A macOS notification; false elsewhere or when `osascript` fails.
pub fn system_notify(title: &str, text: &str) -> bool {
    if !cfg!(target_os = "macos") {
        return false;
    }
    let script = format!("display notification {} with title {}", reminders::quote(text), reminders::quote(title));
    std::process::Command::new("osascript").args(["-e", &script]).output().map(|o| o.status.success()).unwrap_or(false)
}

// ───────────────────────────── seams for tests ─────────────────────────────

/// The one model call the work code makes itself (digests). [`Models`] is the real one.
#[async_trait]
pub(crate) trait Complete: Send + Sync {
    async fn complete(&self, task: &str, prompt: &Prompt) -> Result<String, String>;
}

#[async_trait]
impl Complete for Models {
    async fn complete(&self, task: &str, prompt: &Prompt) -> Result<String, String> {
        Models::complete(self, task, prompt).await
    }
}

/// Local, Lore and import sources are not served from here yet (they need L-Shelf's catalog
/// and the import readers); such sources produce no items.
struct NoLocal;

impl LocalItems for NoLocal {
    fn local_files(&self, _: &str, _: Option<NaiveDate>) -> Vec<lore_chron::llm::RawItem> {
        vec![]
    }
    fn import_rows(&self, _: lore_chron::ImportFormat, _: &str) -> Result<Vec<(NaiveDate, f64, String)>, String> {
        Err("這個版本還不能匯入檔案".into())
    }
    fn lore_items(&self, _: &str, _: &lore_chron::LoreQuery, _: Option<NaiveDate>) -> Vec<lore_chron::llm::RawItem> {
        vec![]
    }
}

// ───────────────────────────── run_due ─────────────────────────────

pub(crate) async fn run_due_with<A: Complete + Summarize>(
    store: &Store,
    cache: &Path,
    ai: &A,
    http: Box<dyn Http>,
    lore: &dyn LoreRead,
    now: DateTime<Local>,
    skip_sources: bool,
    rem: &(dyn reminders::Runner + Sync),
) -> DueReport {
    let mut rep = DueReport::default();
    let today = now.date_naive();

    let projects: Vec<Project> = match store.projects() {
        Ok(p) => p.into_iter().filter(|p| !p.archived).collect(),
        Err(e) => {
            push_err(&mut rep.errors, e.to_string());
            vec![]
        }
    };

    // 1. due sources
    let policy = Policy::default();
    let crawler = Crawler::new(http, cache, policy);
    if !skip_sources {
        let mut runs = LastRuns::load(cache);
        let mut all: Vec<(String, SourceDef, Option<DateTime<Local>>)> = vec![];
        for p in &projects {
            for s in store.sources(&p.id).unwrap_or_default().into_iter().filter(|s| !s.paused) {
                let last = runs.get(&p.id, &s.id);
                all.push((p.id.clone(), s, last));
            }
        }
        for (pid, sid) in ch_crawl::due(&all, now) {
            let Some(src) = all.iter().find(|(p, s, _)| *p == pid && s.id == sid).map(|(_, s, _)| s.clone()) else { continue };
            let sinks = StoreSinks { store, pid: &pid };
            let r = crawler.run(&pid, &src, &sinks, ai, &NoLocal, now).await;
            for e in &r.errors {
                push_err(&mut rep.errors, format!("{}：{e}", src.name));
            }
            runs.set(&pid, &sid, now);
            rep.sources.push(r);
        }
        runs.save(cache);
    }

    // 2. the Reminders list (native app; quietly nothing elsewhere)
    match reminders::sync(store, rem, now.naive_local()) {
        Ok(r) => rep.reminders = r,
        Err(e) => push_err(&mut rep.errors, e),
    }

    // 3. digests: yesterday, last week, last month, per active project
    let periods = last_periods(today);
    for p in &projects {
        for per in &periods {
            match refresh_digest_with(store, ai, &p.id, per, true, today).await {
                Ok(true) => rep.digests += 1,
                Ok(false) => {}
                Err(e) => push_err(&mut rep.errors, format!("{}：{e}", p.name)),
            }
        }
    }

    // 4. today's progress snapshot
    for p in &projects {
        match snapshot_progress(store, lore, p, today) {
            Ok(true) => rep.snapshots += 1,
            Ok(false) => {}
            Err(e) => push_err(&mut rep.errors, format!("{}：{e}", p.name)),
        }
    }

    // 5. crawl cache retention, at most once a day
    let mut runs = LastRuns::load(cache);
    if runs.get("_", "purge").map(|t| t.date_naive() != today).unwrap_or(true) {
        rep.purged_bytes = crawler.purge(now);
        runs.set("_", "purge", now);
        runs.save(cache);
    }
    rep
}

fn push_err(errors: &mut Vec<String>, e: String) {
    if !errors.contains(&e) {
        errors.push(e);
    }
}

/// Today's milestone percentages → `progress/<YYYY>.csv` (only values that could be read).
fn snapshot_progress(store: &Store, lore: &dyn LoreRead, p: &Project, today: NaiveDate) -> Result<bool, String> {
    let ms = store.milestones(&p.id).map_err(|e| e.to_string())?;
    if ms.is_empty() {
        return Ok(false);
    }
    let env = StoreEnv { store, pid: &p.id, lore, anchors: &p.anchors, today };
    let values = progress::evaluate(&ms, &env);
    let rows: Vec<(String, f64)> = ms.iter().filter_map(|m| values.get(&m.id).filter(|v| v.known).map(|v| (m.id.clone(), v.pct))).collect();
    if rows.is_empty() {
        return Ok(false);
    }
    let _g = store.lock(LOCK_WAIT_MS).map_err(|e| e.to_string())?;
    store.snapshot_progress(&p.id, today, &rows).map_err(|e| e.to_string())?;
    Ok(true)
}

/// Writes crawl results through the store, one lock per write.
struct StoreSinks<'a> {
    store: &'a Store,
    pid: &'a str,
}

impl Sinks for StoreSinks<'_> {
    fn feed(&self, folder: &str, items: &[FeedItem]) -> lore_chron::Result<()> {
        let _g = self.store.lock(LOCK_WAIT_MS)?;
        self.store.feed_append(self.pid, folder, items)
    }
    fn point(&self, series: &str, p: &Point) -> lore_chron::Result<()> {
        let _g = self.store.lock(LOCK_WAIT_MS)?;
        self.store.add_point(self.pid, series, p)
    }
    fn rule_broken(&self, source: &str) -> lore_chron::Result<()> {
        let _g = self.store.lock(LOCK_WAIT_MS)?;
        let mut all = self.store.sources(self.pid)?;
        let mut changed = false;
        for s in all.iter_mut().filter(|s| s.id == source) {
            if let SourceKind::Page { rule: Some(r), .. } = &mut s.kind {
                r.broken = true;
                changed = true;
            }
        }
        if changed {
            self.store.put_sources(self.pid, &all)?;
        }
        Ok(())
    }
}

/// Last run time of every source (`last_runs.json` in the cache), keyed `<project>/<source>`.
/// Kept here because the crawler's own run log is its private format.
#[derive(Default, Serialize, Deserialize)]
struct LastRuns(BTreeMap<String, String>);

impl LastRuns {
    fn path(cache: &Path) -> std::path::PathBuf {
        cache.join("last_runs.json")
    }
    fn load(cache: &Path) -> LastRuns {
        std::fs::read(Self::path(cache)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }
    fn save(&self, cache: &Path) {
        write_json_atomic(&Self::path(cache), self);
    }
    fn get(&self, pid: &str, sid: &str) -> Option<DateTime<Local>> {
        let t = self.0.get(&format!("{pid}/{sid}"))?;
        DateTime::parse_from_rfc3339(t).ok().map(|d| d.with_timezone(&Local))
    }
    fn set(&mut self, pid: &str, sid: &str, at: DateTime<Local>) {
        self.0.insert(format!("{pid}/{sid}"), at.to_rfc3339());
    }
}

fn write_json_atomic<T: Serialize>(path: &Path, v: &T) {
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let tmp = path.with_extension("tmp");
    if let Ok(b) = serde_json::to_vec_pretty(v) {
        if std::fs::write(&tmp, b).is_ok() {
            let _ = std::fs::rename(&tmp, path);
        }
    }
}

// ───────────────────────────── battery ─────────────────────────────

/// `pmset -g batt` says `Now drawing from 'Battery Power'` when unplugged.
pub(crate) fn parse_on_battery(pmset_out: &str) -> bool {
    pmset_out.contains("Battery Power")
}

/// True only on a Mac running on battery; other systems count as AC.
fn on_battery() -> bool {
    if !cfg!(target_os = "macos") {
        return false;
    }
    std::process::Command::new("pmset")
        .args(["-g", "batt"])
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| parse_on_battery(&String::from_utf8_lossy(&o.stdout)))
        .unwrap_or(false)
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

/// `title: from → to %` for milestones whose snapshots moved in the period, and the ones done.
fn progress_lines(store: &Store, pid: &str, from: NaiveDate, to: NaiveDate) -> Vec<String> {
    let mut out = vec![];
    for m in store.milestones(pid).unwrap_or_default() {
        if m.done_at.is_some_and(|d| d >= from && d <= to) {
            out.push(format!("完成：{}", m.title));
            continue;
        }
        let hist = store.progress_history(pid, &m.id, from - Days::days(60), to).unwrap_or_default();
        let before = hist.iter().rev().find(|(d, _)| *d < from).map(|(_, v)| *v);
        let after = hist.iter().rev().find(|(d, _)| *d >= from && *d <= to).map(|(_, v)| *v);
        if let (Some(b), Some(a)) = (before, after) {
            if (a - b).abs() >= 0.5 {
                out.push(format!("{}: {:.0} → {:.0} %", m.title, b, a));
            }
        }
    }
    out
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
pub(crate) async fn refresh_digest_with<C: Complete>(
    store: &Store,
    ai: &C,
    pid: &str,
    period: &DigestPeriod,
    make_lower: bool,
    today: NaiveDate,
) -> Result<bool, String> {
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
                    let r = Box::pin(refresh_digest_with(store, ai, pid, &lower, lower_make, today)).await;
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
    let answer = ai.complete(task::DIGEST, &cl::digest_prompt(&ask)).await?;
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
    use lore_chron::Anchor;

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }
    fn at(h: u32, m: u32) -> NaiveTime {
        NaiveTime::from_hms_opt(h, m, 0).unwrap()
    }
    fn project(anchors: Vec<Anchor>) -> Project {
        Project {
            id: "p_a".into(),
            name: "日語".into(),
            description: String::new(),
            tags: vec![],
            created: d(2026, 1, 1),
            archived: false,
            order: 0,
            anchors,
            layout: None,
            starter: None,
            intake: None,
        }
    }
    #[test]
    fn battery_detection_parses_pmset() {
        let batt = "Now drawing from 'Battery Power'\n -InternalBattery-0 (id=1) 62%; discharging; 3:10 remaining present: true";
        let ac = "Now drawing from 'AC Power'\n -InternalBattery-0 (id=1) 100%; charged; 0:00 remaining present: true";
        assert!(parse_on_battery(batt));
        assert!(!parse_on_battery(ac));
        assert!(!parse_on_battery(""));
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
            time: (i == 0).then(|| at(8, 5)),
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

    // ── need the other packages (P1 store/index, P2 progress, P4 crawler, P5 prompts) ──

    struct NoRem;
    impl reminders::Runner for NoRem {
        fn available(&self) -> bool {
            false
        }
        fn run(&self, _: &str) -> Result<String, String> {
            Err(String::new())
        }
    }

    struct Fake;

    #[async_trait]
    impl Complete for Fake {
        async fn complete(&self, task: &str, _: &Prompt) -> Result<String, String> {
            match task {
                _ => Ok("昨天讀了兩章。".into()),
            }
        }
    }

    #[async_trait]
    impl Summarize for Fake {
        async fn summarize(&self, items: &[lore_chron::llm::RawItem], _: &str) -> Result<Vec<String>, String> {
            Ok(items.iter().map(|_| "摘要一。摘要二。".to_string()).collect())
        }
        async fn search(&self, _: &str, _: u32) -> Result<Vec<(String, String, String)>, String> {
            Ok(vec![])
        }
        async fn extract(&self, _: &str, _: &str) -> Result<(lore_chron::ExtractRule, String), String> {
            Err("fake".into())
        }
    }

    fn new_project(store: &Store, name: &str) -> Project {
        let mut p = project(vec![]);
        p.id = lore_chron::ids::new(lore_chron::ids::PROJECT);
        p.name = name.into();
        store.put_project(&p).unwrap();
        p
    }

    #[tokio::test]
    async fn refresh_digest_skips_unchanged() {
        let t = tempfile::tempdir().unwrap();
        let store = Store::open(&t.path().join("data")).unwrap();
        let p = new_project(&store, "日語");
        let day = d(2026, 12, 1);
        let e = Entry {
            id: lore_chron::ids::new(lore_chron::ids::ENTRY),
            date: day,
            time: None,
            text: "讀了兩章".into(),
            tags: vec![],
            refs: vec![],
            milestone: None,
            values: Default::default(),
            origin: Default::default(),
        };
        store.put_entry(&p.id, &e).unwrap();
        let ai = Fake;
        let per = DigestPeriod::Day { date: day };
        let today = d(2026, 12, 2);
        assert!(refresh_digest_with(&store, &ai, &p.id, &per, true, today).await.unwrap());
        assert!(!refresh_digest_with(&store, &ai, &p.id, &per, true, today).await.unwrap(), "same inputs: skipped");
        let mut e2 = e.clone();
        e2.text = "讀了三章".into();
        store.put_entry(&p.id, &e2).unwrap();
        assert!(refresh_digest_with(&store, &ai, &p.id, &per, true, today).await.unwrap(), "changed inputs: remade");
        // a week over that day makes from the day digest, and an empty day makes nothing
        let wk = DigestPeriod::Week { year: 2026, week: 49 };
        assert!(refresh_digest_with(&store, &ai, &p.id, &wk, true, today).await.unwrap());
        assert!(!refresh_digest_with(&store, &ai, &p.id, &DigestPeriod::Day { date: d(2026, 12, 5) }, true, today).await.unwrap());
    }

    #[tokio::test]
    async fn run_due_end_to_end_with_fakes() {
        use lore_research::http::{MockHttp, Response};
        let t = tempfile::tempdir().unwrap();
        let store = Store::open(&t.path().join("data")).unwrap();
        let cache = t.path().join("cache");
        let p = new_project(&store, "新聞");
        let src = SourceDef {
            id: lore_chron::ids::new(lore_chron::ids::SOURCE),
            name: "測試來源".into(),
            kind: SourceKind::Feed { url: "https://example.com/feed.xml".into() },
            folder: "news".into(),
            schedule: lore_chron::Schedule::Hours { hours: 1 },
            outputs: Default::default(),
            paused: false,
            tags: vec![],
        };
        store.put_sources(&p.id, std::slice::from_ref(&src)).unwrap();
        let rss = r#"<rss version="2.0"><channel><item><title>甲</title><link>https://example.com/a</link><description>內文</description></item></channel></rss>"#;
        let http = MockHttp::new().on("robots.txt", Response::status(404, "")).on("feed.xml", Response::ok(rss));
        let ai = Fake;
        let now = Local::now();
        let rep = run_due_with(&store, &cache, &ai, Box::new(http), &lore_chron::lore::NoLore, now, false, &NoRem).await;
        assert_eq!(rep.sources.len(), 1, "{rep:?}");
        // second run in the same minute: the source is not due again
        let http2 = MockHttp::new();
        let rep2 = run_due_with(&store, &cache, &ai, Box::new(http2), &lore_chron::lore::NoLore, now, false, &NoRem).await;
        assert!(rep2.sources.is_empty());
        // on battery: sources skipped
        let rep3 = run_due_with(&store, &cache, &ai, Box::new(MockHttp::new()), &lore_chron::lore::NoLore, now + Days::hours(5), true, &NoRem).await;
        assert!(rep3.sources.is_empty());
    }
}
