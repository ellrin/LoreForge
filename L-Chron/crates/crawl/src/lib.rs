//! Sources (docs/l-chron.md §9): feeds and pages. Original text lives only in memory: an item
//! becomes a two-or-three-sentence summary (through [`Summarize`]) and a link, written through
//! [`Sinks`]. On disk here only, all under the cache folder: seen-URL hashes (180 days), the
//! ETag of each source, its last run report (`last-runs/`), and per-source lock files.
//!
//! Politeness: robots.txt honoured (crawl-delay too; read once per run), at least
//! [`Policy::min_gap`] per host plus jitter, one request per host at a time, ETag /
//! If-Modified-Since, backoff on 429/503, three failures in a row pause the source until its
//! next run, at most `max_requests` per run, a generic User-Agent with nothing about the author.

use async_trait::async_trait;
use lore_chron::llm::RawItem;
use lore_chron::types::*;
use chrono::{DateTime, Datelike, Duration as ChronoDuration, Local, NaiveDate, NaiveTime, TimeZone};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

mod html;
pub mod robots;

use html::{Tok, Tree};
use robots::Robots;

/// Where results go (the server / CLI write them with lore-chron's Store).
pub trait Sinks: Send + Sync {
    fn feed(&self, folder: &str, items: &[FeedItem]) -> lore_chron::Result<()>;
    fn point(&self, series: &str, p: &Point) -> lore_chron::Result<()>;
    /// A page rule stopped matching; the source page asks the author.
    fn rule_broken(&self, source: &str) -> lore_chron::Result<()>;
}

/// The model side (ch-feed, ch-extract through lore-llm).
#[async_trait]
pub trait Summarize: Send + Sync {
    /// One summary per item, same order.
    async fn summarize(&self, items: &[RawItem], topic: &str) -> Result<Vec<String>, String>;
    /// A new rule when the old one failed: (rule, value found).
    async fn extract(&self, page_text: &str, want: &str) -> Result<(ExtractRule, String), String>;
}

#[derive(Clone, Debug)]
pub struct Policy {
    pub user_agent: String,
    pub min_gap: Duration,
    pub max_requests: u32,
    pub timeout: Duration,
    pub max_body: u64,
}

impl Default for Policy {
    fn default() -> Self {
        Policy {
            user_agent: "LoreChron/0.1 (personal archive; low rate)".into(),
            min_gap: Duration::from_secs(10),
            max_requests: 20,
            timeout: Duration::from_secs(30),
            max_body: 4 * 1024 * 1024,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct RunReport {
    pub source: String,
    pub started: String,
    pub requests: u32,
    pub new_items: usize,
    pub points: usize,
    pub skipped_seen: usize,
    pub blocked_by_robots: usize,
    pub errors: Vec<String>,
    /// Paused after repeated failures.
    pub paused: bool,
    /// Another run of this source was going; nothing was done and nothing recorded.
    #[serde(default)]
    pub busy: bool,
}

type Sleeper = Arc<dyn Fn(Duration) -> Pin<Box<dyn Future<Output = ()> + Send>> + Send + Sync>;

const SEEN_DAYS: i64 = 180;
const TEXT_MAX: usize = 4000;
/// A lock file older than this belongs to a run that died.
const LOCK_STALE: Duration = Duration::from_secs(30 * 60);

pub struct Crawler {
    http: Box<dyn lore_research::http::Http>,
    cache: PathBuf,
    policy: Policy,
    /// Last request time per host (reserved before sleeping, so concurrent runs queue up).
    last: Mutex<HashMap<String, Instant>>,
    sleeper: Sleeper,
}

/// Per-run mutable state.
struct RunState {
    report: RunReport,
    failures: u32,
    stop: bool,
    robots: HashMap<String, Robots>,
}

impl RunState {
    fn new(source: &str, now: DateTime<Local>) -> RunState {
        RunState { report: RunReport { source: source.to_string(), started: now.to_rfc3339(), ..Default::default() }, failures: 0, stop: false, robots: HashMap::new() }
    }
}

/// An item before it is summarized.
struct Cand {
    title: String,
    url: String,
    published: Option<DateTime<Local>>,
    text: String,
}

/// What the last fetch of a source's URL said (for conditional requests).
#[derive(Default, Serialize, Deserialize, Clone)]
struct Meta {
    url: String,
    #[serde(default)]
    etag: Option<String>,
    #[serde(default)]
    last_modified: Option<String>,
}

/// Held while a source runs (`locks/<source>.lock` in the cache); dropped = released. The
/// server's 「立刻抓」 and `lorechron-cli due` (launchd) cannot run the same source at once.
pub struct SourceLock(PathBuf);

impl SourceLock {
    /// `None` when another run holds it (a lock older than 30 minutes is taken over).
    pub fn take(cache: &Path, source: &str) -> Option<SourceLock> {
        let path = cache.join("locks").join(format!("{}.lock", safe(source)));
        std::fs::create_dir_all(path.parent()?).ok()?;
        for _ in 0..2 {
            match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
                Ok(_) => return Some(SourceLock(path)),
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    let old = std::fs::metadata(&path).and_then(|m| m.modified()).ok().and_then(|t| t.elapsed().ok()).is_some_and(|age| age > LOCK_STALE);
                    if !old || std::fs::remove_file(&path).is_err() {
                        return None;
                    }
                }
                Err(_) => return None,
            }
        }
        None
    }
}

impl Drop for SourceLock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

impl Crawler {
    /// `cache` = `Application Support/LoreChron/` (seen/, last-runs/, locks/ live under it).
    pub fn new(http: Box<dyn lore_research::http::Http>, cache: &Path, policy: Policy) -> Crawler {
        let sleeper: Sleeper = Arc::new(|d| Box::pin(tokio::time::sleep(d)));
        Crawler { http, cache: cache.to_path_buf(), policy, last: Mutex::new(HashMap::new()), sleeper }
    }

    #[cfg(test)]
    fn with_sleeper(mut self, s: Sleeper) -> Crawler {
        self.sleeper = s;
        self
    }

    /// Run one source now, unless another run of it is going (`report.busy`). The report is
    /// also kept as the source's last run.
    pub async fn run(&self, project: &str, src: &SourceDef, sinks: &dyn Sinks, model: &dyn Summarize, now: DateTime<Local>) -> RunReport {
        let mut st = RunState::new(&src.id, now);
        let Some(_lock) = SourceLock::take(&self.cache, &src.id) else {
            st.report.busy = true;
            return st.report;
        };
        match &src.kind {
            SourceKind::Feed { url } => self.run_feed(&mut st, project, src, url, sinks, model, now).await,
            SourceKind::Page { url, rule } => self.run_page(&mut st, project, src, url, rule.as_ref(), sinks, model, now).await,
        }
        self.save_last(&st.report);
        st.report
    }

    /// One polite GET outside a source run (proposing a rule for a page): robots.txt, spacing
    /// and the request cap apply. The body, or why it could not be read.
    pub async fn fetch_text(&self, url: &str) -> Result<String, String> {
        let mut st = RunState::new("", Local::now());
        match self.fetch(&mut st, url, None).await {
            Some(resp) => Ok(resp.text()),
            None if st.report.blocked_by_robots > 0 => Err("這個網站的 robots.txt 不允許讀取這個網址".into()),
            None => Err(st.report.errors.join("；")),
        }
    }

    // ───────────────────────────── source kinds ─────────────────────────────

    #[allow(clippy::too_many_arguments)]
    async fn run_feed(&self, st: &mut RunState, project: &str, src: &SourceDef, url: &str, sinks: &dyn Sinks, model: &dyn Summarize, now: DateTime<Local>) {
        let meta = self.load_meta(project, &src.id, url);
        let Some(resp) = self.fetch(st, url, meta.as_ref()).await else { return };
        self.remember_meta(project, &src.id, url, &resp);
        let parsed = match parse_feed(&resp.text()) {
            Ok(p) => p,
            Err(e) => {
                st.report.errors.push(format!("feed: {e}"));
                return;
            }
        };
        let cands: Vec<Cand> = parsed.into_iter().map(|(title, url, published, text)| Cand { title, url, published, text: page_text(&text, TEXT_MAX) }).collect();
        self.summarize_and_commit(st, project, src, cands, sinks, model, now).await;
    }

    #[allow(clippy::too_many_arguments)]
    async fn summarize_and_commit(&self, st: &mut RunState, project: &str, src: &SourceDef, cands: Vec<Cand>, sinks: &dyn Sinks, model: &dyn Summarize, now: DateTime<Local>) {
        let (fresh, keys) = self.filter_new(st, project, src, cands, now);
        if fresh.is_empty() {
            return;
        }
        let raws: Vec<RawItem> = fresh.iter().map(|c| RawItem { title: c.title.clone(), url: c.url.clone(), text: c.text.clone() }).collect();
        let sums = match model.summarize(&raws, &src.name).await {
            Ok(s) if s.len() == raws.len() => s,
            Ok(s) => {
                st.report.errors.push(format!("summaries: expected {}, got {}", raws.len(), s.len()));
                return;
            }
            Err(e) => {
                st.report.errors.push(format!("summarize: {e}"));
                return;
            }
        };
        let items: Vec<FeedItem> = fresh.iter().zip(sums).map(|(c, s)| feed_item(c, s, now)).collect();
        self.commit(st, project, src, items, keys, sinks, now);
    }

    #[allow(clippy::too_many_arguments)]
    async fn run_page(&self, st: &mut RunState, project: &str, src: &SourceDef, url: &str, rule: Option<&ExtractRule>, sinks: &dyn Sinks, model: &dyn Summarize, now: DateTime<Local>) {
        let meta = self.load_meta(project, &src.id, url);
        let Some(resp) = self.fetch(st, url, meta.as_ref()).await else { return };
        self.remember_meta(project, &src.id, url, &resp);
        let body = resp.text();
        let by_rule = rule.filter(|r| !r.broken).and_then(|r| apply_rule(&body, r)).and_then(|raw| parse_number(&raw).map(|v| (raw, v)));
        let (raw, value) = match by_rule {
            Some(x) => x,
            None => match model.extract(&page_text(&body, TEXT_MAX), &src.name).await {
                Ok((_, text)) => {
                    // The author must confirm the new rule; it is never stored here.
                    if let Err(e) = sinks.rule_broken(&src.id) {
                        st.report.errors.push(format!("rule_broken: {e}"));
                    }
                    match parse_number(&text) {
                        Some(v) => (text, v),
                        None => {
                            st.report.errors.push(format!("no number in {text:?}"));
                            return;
                        }
                    }
                }
                Err(e) => {
                    st.report.errors.push(format!("extract: {e}"));
                    return;
                }
            },
        };
        if let Some(series) = &src.outputs.series {
            let p = Point { date: now.date_naive(), value: Value::Number(value), note: raw.clone() };
            match sinks.point(series, &p) {
                Ok(()) => st.report.points += 1,
                Err(e) => st.report.errors.push(format!("point: {e}")),
            }
        }
        if src.outputs.feed {
            let item = FeedItem { date: now.date_naive(), time: Some(now.time()), title: src.name.clone(), summary: raw, url: url.to_string() };
            match sinks.feed(&src.folder, &[item]) {
                Ok(()) => st.report.new_items += 1,
                Err(e) => st.report.errors.push(format!("feed: {e}")),
            }
        }
    }

    // ───────────────────────────── seen / commit ─────────────────────────────

    /// Split candidates into new ones and the keys to record once they are written.
    fn filter_new(&self, st: &mut RunState, project: &str, src: &SourceDef, cands: Vec<Cand>, now: DateTime<Local>) -> (Vec<Cand>, Vec<String>) {
        let seen = self.load_seen(project, &src.id);
        let mut batch = HashSet::new();
        let mut fresh = Vec::new();
        let mut keys = Vec::new();
        for c in cands {
            let date = c.published.map_or(now.date_naive(), |d| d.date_naive());
            let key = if c.url.trim().is_empty() { hash16(&format!("{}\n{}", c.title, date)) } else { hash16(&canonical(&c.url)) };
            if seen.contains(&key) || !batch.insert(key.clone()) {
                st.report.skipped_seen += 1;
                continue;
            }
            keys.push(key);
            fresh.push(c);
        }
        (fresh, keys)
    }

    #[allow(clippy::too_many_arguments)]
    fn commit(&self, st: &mut RunState, project: &str, src: &SourceDef, items: Vec<FeedItem>, keys: Vec<String>, sinks: &dyn Sinks, now: DateTime<Local>) {
        if items.is_empty() {
            return;
        }
        match sinks.feed(&src.folder, &items) {
            Ok(()) => {
                st.report.new_items += items.len();
                self.add_seen(project, &src.id, &keys, now);
            }
            Err(e) => st.report.errors.push(format!("feed: {e}")),
        }
    }

    fn seen_path(&self, project: &str, source: &str) -> PathBuf {
        self.cache.join("seen").join(safe(project)).join(format!("{}.txt", safe(source)))
    }

    fn meta_path(&self, project: &str, source: &str) -> PathBuf {
        self.cache.join("seen").join(safe(project)).join(format!("{}.meta.json", safe(source)))
    }

    fn last_path(&self, source: &str) -> PathBuf {
        self.cache.join("last-runs").join(format!("{}.json", safe(source)))
    }

    fn load_seen(&self, project: &str, source: &str) -> HashSet<String> {
        let text = std::fs::read_to_string(self.seen_path(project, source)).unwrap_or_default();
        text.lines().filter_map(|l| l.split_whitespace().nth(1).map(str::to_string)).collect()
    }

    fn add_seen(&self, project: &str, source: &str, keys: &[String], now: DateTime<Local>) {
        if keys.is_empty() {
            return;
        }
        let path = self.seen_path(project, source);
        let mut text = std::fs::read_to_string(&path).unwrap_or_default();
        if !text.is_empty() && !text.ends_with('\n') {
            text.push('\n');
        }
        for k in keys {
            text.push_str(&format!("{} {}\n", now.date_naive(), k));
        }
        let _ = write_atomic(&path, text.as_bytes());
    }

    /// The conditional-request headers kept for this source, if they were for this URL.
    fn load_meta(&self, project: &str, source: &str, url: &str) -> Option<Meta> {
        let meta: Meta = serde_json::from_str(&std::fs::read_to_string(self.meta_path(project, source)).ok()?).ok()?;
        (meta.url == url).then_some(meta)
    }

    fn remember_meta(&self, project: &str, source: &str, url: &str, resp: &lore_research::http::Response) {
        let path = self.meta_path(project, source);
        let (etag, last_modified) = (resp.header("etag").map(str::to_string), resp.header("last-modified").map(str::to_string));
        if etag.is_none() && last_modified.is_none() {
            let _ = std::fs::remove_file(&path);
        } else if let Ok(json) = serde_json::to_vec(&Meta { url: url.to_string(), etag, last_modified }) {
            let _ = write_atomic(&path, &json);
        }
    }

    // ───────────────────────────── the last run ─────────────────────────────

    fn save_last(&self, report: &RunReport) {
        if let Ok(json) = serde_json::to_vec(report) {
            let _ = write_atomic(&self.last_path(&report.source), &json);
        }
    }

    /// The report of the last run of a source (the one record both the server and the CLI keep).
    pub fn last_run(&self, source: &str) -> Option<RunReport> {
        serde_json::from_slice(&std::fs::read(self.last_path(source)).ok()?).ok()
    }

    /// When the last run of a source started.
    pub fn last_started(&self, source: &str) -> Option<DateTime<Local>> {
        DateTime::parse_from_rfc3339(&self.last_run(source)?.started).ok().map(|d| d.with_timezone(&Local))
    }

    // ───────────────────────────── polite fetching ─────────────────────────────

    /// Wait for the host's turn: gap plus 0–20 % jitter since its last request.
    async fn wait_turn(&self, host: &str, gap: Duration) {
        let need = gap + gap.mul_f64(jitter_fraction());
        let wait = {
            let mut last = self.last.lock().unwrap_or_else(|e| e.into_inner());
            let now = Instant::now();
            let wait = match last.get(host) {
                Some(t) => need.saturating_sub(now.saturating_duration_since(*t)),
                None => Duration::ZERO,
            };
            last.insert(host.to_string(), now + wait);
            wait
        };
        if !wait.is_zero() {
            (self.sleeper)(wait).await;
        }
    }

    /// One counted request. `None` when the per-run cap is reached.
    async fn send(&self, st: &mut RunState, url: &str, host: &str, gap: Duration, headers: Vec<(String, String)>) -> Option<Result<lore_research::http::Response, String>> {
        if st.report.requests >= self.policy.max_requests {
            st.report.errors.push("request cap reached".into());
            st.stop = true;
            return None;
        }
        self.wait_turn(host, gap).await;
        st.report.requests += 1;
        let mut req = lore_research::http::Request::get(url);
        req.headers = headers;
        req.max_body = Some(self.policy.max_body);
        let r = self.http.send(req).await.map_err(|e| e.to_string());
        self.last.lock().unwrap_or_else(|e| e.into_inner()).insert(host.to_string(), Instant::now());
        Some(r)
    }

    fn fail(&self, st: &mut RunState, msg: String) {
        st.failures += 1;
        st.report.errors.push(msg);
        if st.failures >= 3 {
            st.report.paused = true;
            st.stop = true;
        }
    }

    /// robots.txt of a host, read once per run. A missing file (4xx) allows everything; a
    /// server error or no answer denies for this run.
    async fn robots_for(&self, st: &mut RunState, url: &str, host: &str) -> Option<Robots> {
        if let Some(r) = st.robots.get(host) {
            return Some(r.clone());
        }
        let scheme = url.split("://").next().unwrap_or("https");
        let robots_url = format!("{scheme}://{host}/robots.txt");
        let resp = self.send(st, &robots_url, host, self.policy.min_gap, vec![]).await?;
        let robots = match resp {
            Ok(r) if (200..300).contains(&r.status) => Robots::parse(&r.text(), &self.policy.user_agent),
            Ok(r) if (400..500).contains(&r.status) => Robots::default(),
            Ok(r) => {
                st.report.errors.push(format!("robots.txt: HTTP {}", r.status));
                Robots::deny_all()
            }
            Err(e) => {
                st.report.errors.push(format!("robots.txt: {e}"));
                Robots::deny_all()
            }
        };
        st.robots.insert(host.to_string(), robots.clone());
        Some(robots)
    }

    /// The page, or `None` when it is not to be read now: blocked by robots, not modified,
    /// failed, or the run was stopped (the reason is in `st.report`).
    async fn fetch(&self, st: &mut RunState, url: &str, meta: Option<&Meta>) -> Option<lore_research::http::Response> {
        if st.stop {
            return None;
        }
        let Some(host) = host_of(url) else {
            st.report.errors.push(format!("bad url {url}"));
            return None;
        };
        let robots = self.robots_for(st, url, &host).await?;
        if !robots.allowed(&path_of(url)) {
            st.report.blocked_by_robots += 1;
            return None;
        }
        let gap = robots.crawl_delay.map_or(self.policy.min_gap, |d| d.max(self.policy.min_gap));
        for attempt in 0..3u32 {
            let mut headers = Vec::new();
            if let Some(m) = meta {
                if let Some(e) = &m.etag {
                    headers.push(("If-None-Match".to_string(), e.clone()));
                }
                if let Some(l) = &m.last_modified {
                    headers.push(("If-Modified-Since".to_string(), l.clone()));
                }
            }
            let resp = match self.send(st, url, &host, gap, headers).await? {
                Ok(r) => r,
                Err(e) => {
                    self.fail(st, format!("{url}: {e}"));
                    return None;
                }
            };
            match resp.status {
                304 => {
                    st.failures = 0;
                    return None;
                }
                200..=299 => {
                    st.failures = 0;
                    return Some(resp);
                }
                429 | 503 => {
                    self.fail(st, format!("{url}: HTTP {}", resp.status));
                    if st.stop || attempt == 2 {
                        return None;
                    }
                    let wait = match resp.header("retry-after").and_then(|v| v.trim().parse::<u64>().ok()) {
                        Some(s) => Duration::from_secs(s.min(120)),
                        None => gap * 2u32.pow(attempt),
                    };
                    (self.sleeper)(wait).await;
                }
                s => {
                    self.fail(st, format!("{url}: HTTP {s}"));
                    return None;
                }
            }
        }
        None
    }

    // ───────────────────────────── retention ─────────────────────────────

    /// Remove seen hashes older than 180 days. Returns bytes freed.
    pub fn purge(&self, now: DateTime<Local>) -> u64 {
        let mut freed = 0u64;
        let today = now.date_naive();
        let Ok(projects) = std::fs::read_dir(self.cache.join("seen")) else { return 0 };
        for p in projects.flatten() {
            let Ok(files) = std::fs::read_dir(p.path()) else { continue };
            for f in files.flatten() {
                let path = f.path();
                if path.extension().and_then(|e| e.to_str()) != Some("txt") {
                    continue;
                }
                let Ok(text) = std::fs::read_to_string(&path) else { continue };
                let old = text.len() as u64;
                let kept: Vec<&str> = text.lines().filter(|l| l.split_whitespace().next().and_then(|d| d.parse::<NaiveDate>().ok()).is_none_or(|d| (today - d).num_days() <= SEEN_DAYS)).collect();
                if kept.is_empty() {
                    if std::fs::remove_file(&path).is_ok() {
                        freed += old;
                    }
                } else if kept.len() != text.lines().count() {
                    let new = kept.join("\n") + "\n";
                    if write_atomic(&path, new.as_bytes()).is_ok() {
                        freed += old.saturating_sub(new.len() as u64);
                    }
                }
            }
        }
        freed
    }

    /// Bytes used by the cache folder.
    pub fn cache_size(&self) -> u64 {
        fn walk(p: &Path) -> u64 {
            let Ok(rd) = std::fs::read_dir(p) else { return 0 };
            rd.flatten()
                .map(|e| match e.metadata() {
                    Ok(m) if m.is_dir() => walk(&e.path()),
                    Ok(m) => m.len(),
                    Err(_) => 0,
                })
                .sum()
        }
        walk(&self.cache)
    }

    /// Forget everything cached for one source (seen hashes, ETag, last run).
    pub fn forget(&self, project: &str, source: &str) -> u64 {
        let mut freed = 0;
        for p in [self.seen_path(project, source), self.meta_path(project, source), self.last_path(source)] {
            let len = std::fs::metadata(&p).map_or(0, |m| m.len());
            if std::fs::remove_file(&p).is_ok() {
                freed += len;
            }
        }
        freed
    }
}

/// When a source runs next: `None` for manual and paused ones. A time in the past means it is
/// due now (also a slot missed while the machine was off). Never ran: today's slot counts.
/// Weekly `weekday`: 0 = Monday … 6 = Sunday.
pub fn next_due(def: &SourceDef, last: Option<DateTime<Local>>, now: DateTime<Local>) -> Option<DateTime<Local>> {
    if def.paused {
        return None;
    }
    let midnight = Local.from_local_datetime(&now.date_naive().and_time(NaiveTime::MIN)).earliest().unwrap_or(now - ChronoDuration::days(1));
    let after = last.unwrap_or(midnight - ChronoDuration::seconds(1));
    let slot = |day_ok: &dyn Fn(NaiveDate) -> bool, at: NaiveTime| {
        (0..=8).find_map(|i| {
            let d = after.date_naive() + ChronoDuration::days(i);
            if !day_ok(d) {
                return None;
            }
            let t = Local.from_local_datetime(&d.and_time(at)).earliest()?;
            (t > after).then_some(t)
        })
    };
    match &def.schedule {
        Schedule::Manual => None,
        Schedule::Daily { at } => slot(&|_| true, *at),
        Schedule::Weekly { weekday, at } => slot(&|d| d.weekday().num_days_from_monday() == u32::from(*weekday), *at),
    }
}

// ───────────────────────────── helpers ─────────────────────────────

fn feed_item(c: &Cand, summary: String, now: DateTime<Local>) -> FeedItem {
    let when = c.published.unwrap_or(now);
    FeedItem { date: when.date_naive(), time: Some(when.time()), title: c.title.clone(), summary, url: c.url.clone() }
}

fn hash16(s: &str) -> String {
    hex::encode(Sha256::digest(s.as_bytes()))[..16].to_string()
}

fn canonical(url: &str) -> String {
    let u = url.trim().split('#').next().unwrap_or("");
    u.trim_end_matches('/').to_string()
}

/// File-name safe form of an id or host.
fn safe(s: &str) -> String {
    let t: String = s.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.') { c } else { '_' }).collect();
    if t.is_empty() || t.chars().all(|c| c == '.') { "_".into() } else { t }
}

fn host_of(url: &str) -> Option<String> {
    let rest = url.split_once("://")?.1;
    let h = rest.split(['/', '?', '#']).next()?;
    let h = h.rsplit('@').next()?.to_ascii_lowercase();
    if h.is_empty() { None } else { Some(h) }
}

fn path_of(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |x| x.1);
    match rest.find(['/', '?']) {
        Some(i) if rest.as_bytes()[i] == b'/' => rest[i..].split('#').next().unwrap_or("/").to_string(),
        Some(i) => format!("/{}", rest[i..].split('#').next().unwrap_or("")),
        None => "/".into(),
    }
}

fn jitter_fraction() -> f64 {
    use std::sync::atomic::{AtomicU32, Ordering};
    static N: AtomicU32 = AtomicU32::new(0);
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos());
    let x = nanos.wrapping_mul(2654435761).wrapping_add(N.fetch_add(1, Ordering::Relaxed).wrapping_mul(40503));
    f64::from(x % 2001) / 10000.0
}

fn write_atomic(path: &Path, data: &[u8]) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension(format!("tmp{}", std::process::id()));
    std::fs::write(&tmp, data)?;
    std::fs::rename(&tmp, path)
}

/// First number in a text: strips thousands separators, currency signs and `%`.
pub fn parse_number(s: &str) -> Option<f64> {
    let re = regex::Regex::new(r"([-+\u{2212}])?\s?(\d[\d,]*(?:\.\d+)?)").ok()?;
    let c = re.captures(s)?;
    let digits = c[2].replace(',', "");
    let v: f64 = digits.trim_end_matches('.').parse().ok()?;
    Some(if matches!(c.get(1).map(|m| m.as_str()), Some("-") | Some("\u{2212}")) { -v } else { v })
}


/// Parse RSS 2.0 or Atom into (title, url, published, text).
pub fn parse_feed(xml: &str) -> Result<Vec<(String, String, Option<DateTime<Local>>, String)>, String> {
    #[derive(Default)]
    struct Item {
        title: String,
        url: String,
        published: Option<DateTime<Local>>,
        updated: Option<DateTime<Local>>,
        desc: String,
        content: String,
    }
    fn date(s: &str) -> Option<DateTime<Local>> {
        let s = s.trim();
        DateTime::parse_from_rfc2822(s).or_else(|_| DateTime::parse_from_rfc3339(s)).ok().map(|d| d.with_timezone(&Local))
    }
    let mut is_feed = false;
    let mut items = Vec::new();
    let mut cur: Option<Item> = None;
    // (element name, accumulated text)
    let mut stack: Vec<(String, String)> = Vec::new();
    let add = |stack: &mut Vec<(String, String)>, s: &str| {
        if let Some((_, t)) = stack.last_mut() {
            t.push_str(s);
        }
    };
    for t in html::tokenize(xml, false) {
        match t {
            Tok::Text(x) => add(&mut stack, &html::decode_entities(x)),
            Tok::CData(x) => add(&mut stack, x),
            Tok::Open { name, attrs, empty } => {
                if matches!(name.as_str(), "rss" | "feed" | "rdf:rdf") {
                    is_feed = true;
                }
                if matches!(name.as_str(), "item" | "entry") {
                    cur = Some(Item::default());
                }
                if name == "link"
                    && let Some(it) = cur.as_mut()
                {
                    let get = |k: &str| attrs.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str());
                    if let Some(h) = get("href")
                        && it.url.is_empty()
                        && get("rel").is_none_or(|r| r == "alternate")
                    {
                        it.url = h.trim().to_string();
                    }
                }
                if !empty {
                    stack.push((name, String::new()));
                }
            }
            Tok::Close(name) => {
                let Some(pos) = stack.iter().rposition(|(n, _)| *n == name) else { continue };
                stack.truncate(pos + 1);
                let (_, text) = stack.pop().unwrap_or_default();
                // Nested markup (xhtml content) still reaches the enclosing element's text.
                add(&mut stack, &text);
                if matches!(name.as_str(), "item" | "entry") {
                    if let Some(it) = cur.take() {
                        let body = if it.content.trim().is_empty() { it.desc } else { it.content };
                        items.push((html::collapse_ws(&it.title), it.url, it.published.or(it.updated), body));
                    }
                    continue;
                }
                let Some(it) = cur.as_mut() else { continue };
                let tx = text.trim();
                match name.as_str() {
                    "title" => it.title = tx.to_string(),
                    "link" if it.url.is_empty() && !tx.is_empty() => it.url = tx.to_string(),
                    "pubdate" | "published" | "dc:date" => it.published = date(tx),
                    "updated" => it.updated = date(tx),
                    "description" | "summary" => it.desc = text,
                    "content:encoded" | "content" => it.content = text,
                    _ => {}
                }
            }
        }
    }
    if !is_feed {
        return Err("not an RSS or Atom feed".into());
    }
    Ok(items)
}

/// Visible text of an HTML page (scripts, styles, nav dropped), cut to `max` chars.
pub fn page_text(html: &str, max: usize) -> String {
    let tree = Tree::parse(html);
    let t = tree.text(0, &["script", "style", "nav", "header", "footer", "noscript"]);
    if t.chars().count() <= max { t } else { t.chars().take(max).collect() }
}

/// Apply a rule to a page: CSS-like selector (tag, `.class`, `#id`, descendant) and/or a regex
/// with one group. `None` when it does not match.
pub fn apply_rule(html: &str, rule: &ExtractRule) -> Option<String> {
    let tree = Tree::parse(html);
    let base = match rule.selector.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        Some(sel) => tree.text(tree.select_first(sel)?, &["script", "style"]),
        None => tree.text(0, &["script", "style", "nav", "header", "footer", "noscript"]),
    };
    match rule.regex.as_deref().filter(|r| !r.is_empty()) {
        Some(re) => {
            let c = regex::Regex::new(re).ok()?.captures(&base)?;
            Some(c.get(1).or_else(|| c.get(0))?.as_str().trim().to_string())
        }
        None if rule.selector.is_some() && !base.is_empty() => Some(base),
        None => None,
    }
}

#[cfg(test)]
mod tests;
