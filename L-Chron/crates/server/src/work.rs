//! P8 — background work shared by the server (on open, on a timer while open) and
//! `lorechron-cli due` (launchd). FROZEN signatures. Every function takes the data folder's
//! write lock for its writes and is safe to run twice.
//!
//! Layout of this file: the five frozen functions, a few extra `pub` helpers for the CLI
//! (`run_source`, `purge`, `system_notify`), then the `*_with` generic cores (so tests can
//! pass fakes instead of [`Models`]), then pure helpers (reminders, digests, battery).

use crate::llm::Models;
use async_trait::async_trait;
use lore_chron::index::{Index, ItemKind, Query};
use lore_chron::llm::{self as cl, task, DigestAsk, Prompt, QuickAsk};
use lore_chron::lore::{LocalLore, LoreRead};
use lore_chron::progress::{self, Env};
use lore_chron::store::Store;
use lore_chron::{
    Anchor, Deadline, Digest, DigestPeriod, Entry, FeedItem, Milestone, Point, Project, Reminder, ReminderWhen, Settings, SourceDef,
    SourceKind, Value,
};
use ch_crawl::{Crawler, LocalItems, Policy, Sinks, Summarize};
use chrono::{DateTime, Datelike, Duration as Days, Local, NaiveDate, NaiveDateTime, Weekday};
use lore_research::http::{Http, Request, ReqwestHttp};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

/// How long a write waits for the data folder's lock.
const LOCK_WAIT_MS: u64 = 2000;
/// Name of the global daily-review reminder in the sent log.
const DAILY_REVIEW_KEY: &str = "_daily_review";

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DueReport {
    pub inbox: usize,
    pub sources: Vec<ch_crawl::RunReport>,
    pub reminders: Vec<Nudge>,
    pub digests: usize,
    pub snapshots: usize,
    pub purged_bytes: u64,
    pub errors: Vec<String>,
}

/// A reminder that fired: sent to L-Echo if it runs, else a system notification.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Nudge {
    pub project: String,
    pub text: String,
    /// `lore-ch://…` to open.
    pub link: String,
}

// ───────────────────────────── the frozen functions ─────────────────────────────

/// Everything that is due: inbox → previews, due sources, reminders, stale digests (day
/// digests of yesterday, week of last week, month of last month), today's progress
/// snapshot, crawl cache purge. `ac_only`: skip sources when on battery.
pub async fn run_due(store: &Store, cache: &Path, models: &Models, now: DateTime<Local>, ac_only: bool) -> DueReport {
    let policy = Policy::default();
    let http: Box<dyn Http> = Box::new(ReqwestHttp::new(&policy.user_agent, policy.timeout));
    let lore = LocalLore::discover(Some(lore_home::Home::discover(store.root())));
    run_due_with(store, cache, models, http, &lore, now, ac_only && on_battery()).await
}

/// Inbox items → `pending/` previews (ch-quick). Returns how many. An item whose model call
/// or parse fails stays in the inbox; the error is returned only when nothing was processed.
pub async fn process_inbox(store: &Store, cache: &Path, models: &Models) -> Result<usize, String> {
    process_inbox_with(store, cache, models, Local::now()).await
}

/// Reminders due at `now` and not yet sent today (sent ones are remembered in the cache).
pub fn due_reminders(store: &Store, cache: &Path, now: DateTime<Local>) -> Vec<Nudge> {
    let now = now.naive_local();
    let today = now.date();
    let mut sent = SentLog::load(cache);
    sent.prune(today);
    let mut out = vec![];
    let mut cands = vec![];
    if let Ok(s) = store.settings() {
        cands.extend(daily_review_candidate(&s, now));
    }
    for p in store.projects().unwrap_or_default().iter().filter(|p| !p.archived) {
        let rems = store.reminders(&p.id).unwrap_or_default();
        if rems.is_empty() {
            continue;
        }
        let ms = store.milestones(&p.id).unwrap_or_default();
        cands.extend(project_candidates(p, &rems, &ms, now));
    }
    for c in cands {
        if sent.sent_today(&c.key, today) {
            continue;
        }
        sent.mark(&c.key, today);
        out.push(c.nudge);
    }
    sent.save(cache);
    out
}

/// Hand a nudge to L-Echo (`POST /api/lore/nudge {app:"ch", text, link}` on its port from
/// ports.json) or, when L-Echo is not running, a macOS notification. Returns how it went out.
pub async fn deliver(n: &Nudge) -> &'static str {
    if let Some(port) = lore_home::ports::live().get("le").copied() {
        if post_nudge(port, n).await {
            return "echo";
        }
    }
    if system_notify("L-Chron", &n.text) {
        "notification"
    } else {
        "none"
    }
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
    let script = format!("display notification \"{}\" with title \"{}\"", applescript_escape(text), applescript_escape(title));
    std::process::Command::new("osascript").args(["-e", &script]).output().map(|o| o.status.success()).unwrap_or(false)
}

fn applescript_escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"").replace(['\n', '\r'], " ")
}

async fn post_nudge(port: u16, n: &Nudge) -> bool {
    let http = ReqwestHttp::new("LoreChron", Duration::from_secs(3));
    let body = serde_json::json!({ "app": "ch", "text": n.text, "link": n.link });
    let req = Request::post_json(format!("http://127.0.0.1:{port}/api/lore/nudge"), &body);
    match tokio::time::timeout(Duration::from_secs(3), http.send(req)).await {
        Ok(Ok(r)) => (200..300).contains(&r.status),
        _ => false,
    }
}

// ───────────────────────────── seams for tests ─────────────────────────────

/// The one model call the work code makes itself (inbox, digests). [`Models`] is the real one.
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
) -> DueReport {
    let mut rep = DueReport::default();
    let today = now.date_naive();

    // 1. inbox → previews
    match process_inbox_with(store, cache, ai, now).await {
        Ok(n) => rep.inbox = n,
        Err(e) => push_err(&mut rep.errors, e),
    }

    let projects: Vec<Project> = match store.projects() {
        Ok(p) => p.into_iter().filter(|p| !p.archived).collect(),
        Err(e) => {
            push_err(&mut rep.errors, e.to_string());
            vec![]
        }
    };

    // 2. due sources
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

    // 3. reminders
    for n in due_reminders(store, cache, now) {
        deliver(&n).await;
        rep.reminders.push(n);
    }

    // 4. digests: yesterday, last week, last month, per active project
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

    // 5. today's progress snapshot
    for p in &projects {
        match snapshot_progress(store, lore, p, today) {
            Ok(true) => rep.snapshots += 1,
            Ok(false) => {}
            Err(e) => push_err(&mut rep.errors, format!("{}：{e}", p.name)),
        }
    }

    // 6. crawl cache retention, at most once a day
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
    let env = StoreEnv { store, pid: &p.id, anchors: &p.anchors, lore, today };
    let values = progress::evaluate(&ms, &env);
    let rows: Vec<(String, f64)> = ms.iter().filter_map(|m| values.get(&m.id).filter(|v| v.known).map(|v| (m.id.clone(), v.pct))).collect();
    if rows.is_empty() {
        return Ok(false);
    }
    let _g = store.lock(LOCK_WAIT_MS).map_err(|e| e.to_string())?;
    store.snapshot_progress(&p.id, today, &rows).map_err(|e| e.to_string())?;
    Ok(true)
}

/// [`progress::Env`] over the project's files.
struct StoreEnv<'a> {
    store: &'a Store,
    pid: &'a str,
    anchors: &'a [Anchor],
    lore: &'a dyn LoreRead,
    today: NaiveDate,
}

impl Env for StoreEnv<'_> {
    fn series_sum(&self, sid: &str, since: Option<NaiveDate>) -> Option<f64> {
        let from = since.unwrap_or_else(epoch);
        let pts = self.store.points(self.pid, sid, from, self.today).ok()?;
        Some(pts.iter().filter_map(|p| number(&p.value)).sum())
    }
    fn series_last(&self, sid: &str) -> Option<f64> {
        let pts = self.store.points(self.pid, sid, epoch(), self.today).ok()?;
        pts.iter().rev().find_map(|p| number(&p.value))
    }
    fn lore(&self) -> &dyn LoreRead {
        self.lore
    }
    fn anchors(&self) -> &[Anchor] {
        self.anchors
    }
    fn today(&self) -> NaiveDate {
        self.today
    }
}

fn epoch() -> NaiveDate {
    NaiveDate::from_ymd_opt(1970, 1, 1).unwrap_or(NaiveDate::MIN)
}

fn number(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => Some(*n),
        Value::Names(_) => None,
    }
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

// ───────────────────────────── inbox ─────────────────────────────

pub(crate) async fn process_inbox_with<C: Complete>(store: &Store, cache: &Path, ai: &C, now: DateTime<Local>) -> Result<usize, String> {
    let items = store.inbox().map_err(|e| e.to_string())?;
    if items.is_empty() {
        return Ok(0);
    }
    let projects: Vec<Project> = store.projects().map_err(|e| e.to_string())?.into_iter().filter(|p| !p.archived).collect();
    let _ = std::fs::create_dir_all(cache);
    let index = Index::open(&cache.join("index.sqlite")).ok().filter(|i| i.sync(store).is_ok());
    let names: Vec<(String, String)> = projects.iter().map(|p| (p.id.clone(), p.name.clone())).collect();

    let (mut done, mut errors) = (0usize, vec![]);
    for item in items {
        let forced = item.project.as_deref().and_then(|h| resolve_project_hint(h, &names));
        let ask = build_quick_ask(store, index.as_ref(), &projects, &item.text, forced, item_date(&item.at, now));
        let answer = match ai.complete(task::QUICK, &cl::quick_prompt(&ask)).await {
            Ok(a) => a,
            Err(e) => {
                errors.push(e);
                continue; // stays in the inbox
            }
        };
        let mut preview = match cl::quick_parse(&answer, &ask) {
            Ok(p) => p,
            Err(e) => {
                errors.push(format!("收件匣 {}：{e}", item.id));
                continue;
            }
        };
        preview.from = item.from.clone();
        // A stable id makes a second run replace the same preview instead of adding another.
        preview.id = format!("q_{}", item.id.trim_start_matches("i_"));
        let step = (|| -> lore_chron::Result<()> {
            let _g = store.lock(LOCK_WAIT_MS)?;
            store.put_pending(&preview)?;
            store.take_inbox(&item.id)
        })();
        match step {
            Ok(()) => done += 1,
            Err(e) => errors.push(e.to_string()),
        }
    }
    if done == 0 && !errors.is_empty() {
        return Err(errors.join("；"));
    }
    Ok(done)
}

fn item_date(at: &str, now: DateTime<Local>) -> NaiveDate {
    DateTime::parse_from_rfc3339(at).map(|d| d.with_timezone(&Local).date_naive()).unwrap_or_else(|_| now.date_naive())
}

fn build_quick_ask(store: &Store, index: Option<&Index>, projects: &[Project], text: &str, forced: Option<String>, today: NaiveDate) -> QuickAsk {
    // Candidate projects: the named one alone, else Top-5 by the index, else the first five.
    let mut cands: Vec<&Project> = vec![];
    if let Some(f) = &forced {
        cands.extend(projects.iter().find(|p| &p.id == f));
    } else {
        if let Some(ix) = index {
            let q = Query { kinds: &[ItemKind::Project], text, limit: 5, ..Default::default() };
            for h in ix.search(&q).unwrap_or_default() {
                if let Some(p) = projects.iter().find(|p| p.id == h.id) {
                    if !cands.iter().any(|c| c.id == p.id) {
                        cands.push(p);
                    }
                }
            }
        }
        if cands.is_empty() {
            let mut all: Vec<&Project> = projects.iter().collect();
            all.sort_by_key(|p| p.order);
            cands = all.into_iter().take(5).collect();
        }
    }
    let ids: Vec<&str> = cands.iter().map(|p| p.id.as_str()).collect();

    let mut milestones: Vec<(String, String, String)> = vec![];
    if let Some(ix) = index {
        let q = Query { project: forced.as_deref(), kinds: &[ItemKind::Milestone], text, limit: 8, ..Default::default() };
        for h in ix.search(&q).unwrap_or_default() {
            if ids.contains(&h.project.as_str()) {
                milestones.push((h.project, h.id, h.title));
            }
        }
    }
    if milestones.is_empty() {
        for p in &cands {
            for m in store.milestones(&p.id).unwrap_or_default().into_iter().filter(|m| m.done_at.is_none()) {
                if milestones.len() < 8 {
                    milestones.push((p.id.clone(), m.id, m.title));
                }
            }
        }
    }
    let mut series = vec![];
    for p in &cands {
        for s in store.series_defs(&p.id).unwrap_or_default() {
            series.push((p.id.clone(), s.id, s.name, s.kind, s.unit));
        }
    }
    QuickAsk {
        text: text.to_string(),
        today,
        project: forced,
        projects: cands.iter().map(|p| (p.id.clone(), p.name.clone(), p.tags.clone())).collect(),
        milestones,
        series,
    }
}

/// The project an inbox item names: by id, else by exact name (then ignoring case and
/// surrounding spaces). `None` = let the model choose.
pub(crate) fn resolve_project_hint(hint: &str, projects: &[(String, String)]) -> Option<String> {
    let h = hint.trim();
    if h.is_empty() {
        return None;
    }
    projects
        .iter()
        .find(|(id, _)| id == h)
        .or_else(|| projects.iter().find(|(_, n)| n == h))
        .or_else(|| projects.iter().find(|(_, n)| n.trim().to_lowercase() == h.to_lowercase()))
        .map(|(id, _)| id.clone())
}

// ───────────────────────────── reminders ─────────────────────────────

/// Which reminders were sent on which day (`reminders-sent.json` in the cache); entries older
/// than 7 days are dropped.
#[derive(Default, Serialize, Deserialize, Debug, PartialEq)]
pub(crate) struct SentLog(BTreeMap<String, NaiveDate>);

impl SentLog {
    fn load(cache: &Path) -> SentLog {
        std::fs::read(cache.join("reminders-sent.json")).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }
    fn save(&self, cache: &Path) {
        write_json_atomic(&cache.join("reminders-sent.json"), self);
    }
    pub(crate) fn sent_today(&self, key: &str, today: NaiveDate) -> bool {
        self.0.get(key) == Some(&today)
    }
    pub(crate) fn mark(&mut self, key: &str, today: NaiveDate) {
        self.0.insert(key.to_string(), today);
    }
    pub(crate) fn prune(&mut self, today: NaiveDate) {
        self.0.retain(|_, d| (today - *d).num_days() <= 7);
    }
}

pub(crate) struct Cand {
    pub key: String,
    pub nudge: Nudge,
}

/// The author's daily review question (`chron.toml` `daily_review`), a global reminder.
pub(crate) fn daily_review_candidate(s: &Settings, now: NaiveDateTime) -> Option<Cand> {
    let at = s.daily_review?;
    (now.time() >= at).then(|| Cand {
        key: DAILY_REVIEW_KEY.into(),
        nudge: Nudge { project: String::new(), text: "今天做了什麼？".into(), link: "lore-ch://".into() },
    })
}

/// A milestone's deadline as a date (same rule as `progress::due_date`, kept here so the
/// reminder logic does not wait on it).
pub(crate) fn deadline_date(d: &Deadline, anchors: &[Anchor]) -> Option<NaiveDate> {
    match d {
        Deadline::Date { date } => Some(*date),
        Deadline::Relative { anchor, offset_days } => anchors.iter().find(|a| &a.name == anchor).map(|a| a.date + Days::days(*offset_days)),
    }
}

/// Reminders of one project that fire on `now`'s day (daily ones from their time on).
pub(crate) fn project_candidates(p: &Project, rems: &[Reminder], ms: &[Milestone], now: NaiveDateTime) -> Vec<Cand> {
    let today = now.date();
    let mut out = vec![];
    for r in rems {
        let key = format!("{}:{}", p.id, r.id);
        let text = |default: String| if r.text.trim().is_empty() { default } else { r.text.clone() };
        let (link, text) = match &r.when {
            ReminderWhen::Daily { at } => {
                if now.time() < *at {
                    continue;
                }
                (format!("lore-ch://project/{}", p.id), text(format!("{}：今天做了什麼？", p.name)))
            }
            ReminderWhen::BeforeDeadline { milestone, days } => {
                let Some(m) = ms.iter().find(|m| &m.id == milestone) else { continue };
                if m.done_at.is_some() {
                    continue;
                }
                let Some(due) = m.deadline.as_ref().and_then(|d| deadline_date(d, &p.anchors)) else { continue };
                if due - Days::days(*days) != today {
                    continue;
                }
                let when = if *days == 0 { "今天到期".to_string() } else { format!("還有 {days} 天到期") };
                (format!("lore-ch://project/{}/timeline?milestone={}", p.id, m.id), text(format!("「{}」{when}", m.title)))
            }
            ReminderWhen::BeforeAnchor { anchor, days } => {
                let Some(a) = p.anchors.iter().find(|a| &a.name == anchor) else { continue };
                if a.date - Days::days(*days) != today {
                    continue;
                }
                let when = if *days == 0 { "就是今天".to_string() } else { format!("還有 {days} 天") };
                (format!("lore-ch://project/{}", p.id), text(format!("{}：「{}」{when}", p.name, a.name)))
            }
        };
        out.push(Cand { key, nudge: Nudge { project: p.id.clone(), text, link } });
    }
    out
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
    fn milestone(id: &str, deadline: Option<Deadline>) -> Milestone {
        Milestone {
            id: id.into(),
            parent: None,
            title: "背完單字".into(),
            tags: vec![],
            start: None,
            created: d(2026, 1, 1),
            deadline,
            weight: 1.0,
            order: 0,
            done_at: None,
            progress: lore_chron::Progress::Manual { pct: 10.0 },
        }
    }
    fn rem(id: &str, when: ReminderWhen, text: &str) -> Reminder {
        Reminder { id: id.into(), when, text: text.into() }
    }

    #[test]
    fn reminder_once_per_day_and_pruned_after_7_days() {
        let mut log = SentLog::default();
        let day0 = d(2026, 12, 1);
        assert!(!log.sent_today("p_a:r_1", day0));
        log.mark("p_a:r_1", day0);
        assert!(log.sent_today("p_a:r_1", day0));
        assert!(!log.sent_today("p_a:r_1", d(2026, 12, 2)), "a new day sends again");
        log.prune(d(2026, 12, 8));
        assert!(log.sent_today("p_a:r_1", day0), "7 days old is kept");
        log.prune(d(2026, 12, 9));
        assert_eq!(log, SentLog::default(), "8 days old is dropped");
        // survives a round trip through the cache file
        let t = tempfile::tempdir().unwrap();
        let mut l = SentLog::default();
        l.mark("k", day0);
        l.save(t.path());
        assert!(SentLog::load(t.path()).sent_today("k", day0));
    }

    #[test]
    fn before_deadline_fires_on_exact_day() {
        let anchors = vec![Anchor { name: "考試日".into(), date: d(2026, 12, 20) }];
        let p = project(anchors);
        let ms = vec![
            milestone("m_date", Some(Deadline::Date { date: d(2026, 12, 10) })),
            milestone("m_rel", Some(Deadline::Relative { anchor: "考試日".into(), offset_days: -5 })), // 12-15
            milestone("m_none", None),
        ];
        let rems = vec![
            rem("r_1", ReminderWhen::BeforeDeadline { milestone: "m_date".into(), days: 3 }, ""),
            rem("r_2", ReminderWhen::BeforeDeadline { milestone: "m_rel".into(), days: 0 }, "今天要交"),
            rem("r_3", ReminderWhen::BeforeDeadline { milestone: "m_none".into(), days: 1 }, ""),
            rem("r_4", ReminderWhen::BeforeAnchor { anchor: "考試日".into(), days: 7 }, ""),
        ];
        let at_noon = |day: NaiveDate| day.and_time(at(12, 0));
        let keys = |day: NaiveDate| project_candidates(&p, &rems, &ms, at_noon(day)).into_iter().map(|c| c.key).collect::<Vec<_>>();
        assert!(keys(d(2026, 12, 6)).is_empty());
        assert_eq!(keys(d(2026, 12, 7)), vec!["p_a:r_1"]);
        assert!(keys(d(2026, 12, 8)).is_empty(), "the day after does not fire");
        assert_eq!(keys(d(2026, 12, 13)), vec!["p_a:r_4"]);
        let c = project_candidates(&p, &rems, &ms, at_noon(d(2026, 12, 15)));
        assert_eq!(c.len(), 1);
        assert_eq!(c[0].nudge.text, "今天要交");
        assert_eq!(c[0].nudge.link, "lore-ch://project/p_a/timeline?milestone=m_rel");
        // a finished milestone no longer reminds
        let mut done = ms.clone();
        done[0].done_at = Some(d(2026, 12, 1));
        assert!(project_candidates(&p, &rems, &done, at_noon(d(2026, 12, 7))).is_empty());
    }

    #[test]
    fn daily_review_from_settings() {
        let mut s = Settings::default();
        let now = d(2026, 12, 2).and_time(at(21, 30));
        assert!(daily_review_candidate(&s, now).is_none(), "never when unset");
        s.daily_review = Some(at(21, 0));
        let c = daily_review_candidate(&s, now).unwrap();
        assert_eq!(c.nudge.project, "");
        assert_eq!(c.nudge.text, "今天做了什麼？");
        assert!(daily_review_candidate(&s, d(2026, 12, 2).and_time(at(20, 59))).is_none(), "not before its time");
        // a project's own daily reminder uses its name
        let p = project(vec![]);
        let r = vec![rem("r_d", ReminderWhen::Daily { at: at(9, 0) }, "")];
        let c = project_candidates(&p, &r, &[], now);
        assert_eq!(c[0].nudge.text, "日語：今天做了什麼？");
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
    fn inbox_project_named_by_id_or_name() {
        let ps = vec![("p_1".to_string(), "日語".to_string()), ("p_2".to_string(), "Gym Plan".to_string())];
        assert_eq!(resolve_project_hint("p_2", &ps).as_deref(), Some("p_2"));
        assert_eq!(resolve_project_hint("日語", &ps).as_deref(), Some("p_1"));
        assert_eq!(resolve_project_hint("  gym plan ", &ps).as_deref(), Some("p_2"));
        assert_eq!(resolve_project_hint("日", &ps), None, "no partial names");
        assert_eq!(resolve_project_hint("", &ps), None);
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

    struct Fake {
        /// Answer for ch-quick.
        quick: Result<String, String>,
    }

    #[async_trait]
    impl Complete for Fake {
        async fn complete(&self, task: &str, _: &Prompt) -> Result<String, String> {
            match task {
                t if t == super::task::QUICK => self.quick.clone(),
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
    async fn process_inbox_makes_pending_and_removes_file() {
        let t = tempfile::tempdir().unwrap();
        let store = Store::open(&t.path().join("data")).unwrap();
        let p = new_project(&store, "日語");
        let item = lore_chron::InboxItem {
            id: "i_test1".into(),
            at: "2026-12-02T09:00:00+08:00".into(),
            text: "今天背了 30 個單字".into(),
            project: Some("日語".into()),
            from: "le".into(),
        };
        std::fs::create_dir_all(store.root().join("inbox")).unwrap();
        std::fs::write(store.root().join("inbox/i_test1.json"), serde_json::to_vec(&item).unwrap()).unwrap();
        // The answer shape is P5's `quick_parse`; adjust this fake if it differs.
        let answer = serde_json::json!({ "project": p.id, "confidence": 0.9, "do": "entry", "text": "背了 30 個單字" }).to_string();
        let ai = Fake { quick: Ok(answer) };
        let n = process_inbox_with(&store, &t.path().join("cache"), &ai, Local::now()).await.unwrap();
        assert_eq!(n, 1);
        assert!(store.inbox().unwrap().is_empty());
        let pend = store.pending().unwrap();
        assert_eq!(pend.len(), 1);
        assert_eq!(pend[0].from, "le");
        // a failing model leaves the item in place
        std::fs::write(store.root().join("inbox/i_test2.json"), serde_json::to_vec(&lore_chron::InboxItem { id: "i_test2".into(), ..item }).unwrap()).unwrap();
        let bad = Fake { quick: Err("沒有可用的模型".into()) };
        assert!(process_inbox_with(&store, &t.path().join("cache"), &bad, Local::now()).await.is_err());
        assert_eq!(store.inbox().unwrap().len(), 1);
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
        let ai = Fake { quick: Err(String::new()) };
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
        let ai = Fake { quick: Err(String::new()) };
        let now = Local::now();
        let rep = run_due_with(&store, &cache, &ai, Box::new(http), &lore_chron::lore::NoLore, now, false).await;
        assert_eq!(rep.sources.len(), 1, "{rep:?}");
        // second run in the same minute: the source is not due again
        let http2 = MockHttp::new();
        let rep2 = run_due_with(&store, &cache, &ai, Box::new(http2), &lore_chron::lore::NoLore, now, false).await;
        assert!(rep2.sources.is_empty());
        // on battery: sources skipped
        let rep3 = run_due_with(&store, &cache, &ai, Box::new(MockHttp::new()), &lore_chron::lore::NoLore, now + Days::hours(5), true).await;
        assert!(rep3.sources.is_empty());
    }
}
