use super::*;
use chrono::Timelike;
use lore_research::http::{Http, MockHttp, Request, Response};
use std::sync::Mutex;

// ───────────────────────────── fakes ─────────────────────────────

struct Shared(Arc<MockHttp>);
#[async_trait]
impl Http for Shared {
    async fn send(&self, req: Request) -> Result<Response, lore_research::Error> {
        self.0.send(req).await
    }
}

#[derive(Default)]
struct FakeModel {
    summarize_calls: Mutex<Vec<usize>>,
    extract_calls: Mutex<u32>,
    extracted: Option<(ExtractRule, String)>,
}
#[async_trait]
impl Summarize for FakeModel {
    async fn summarize(&self, items: &[RawItem], _topic: &str) -> Result<Vec<String>, String> {
        self.summarize_calls.lock().unwrap().push(items.len());
        Ok(items.iter().enumerate().map(|(i, _)| format!("Summary {i}.")).collect())
    }
    async fn extract(&self, _t: &str, _w: &str) -> Result<(ExtractRule, String), String> {
        *self.extract_calls.lock().unwrap() += 1;
        self.extracted.clone().ok_or_else(|| "none".to_string())
    }
}

#[derive(Default)]
struct FakeSinks {
    feeds: Mutex<Vec<(String, Vec<FeedItem>)>>,
    points: Mutex<Vec<(String, Point)>>,
    broken: Mutex<Vec<String>>,
}
impl Sinks for FakeSinks {
    fn feed(&self, folder: &str, items: &[FeedItem]) -> lore_chron::Result<()> {
        self.feeds.lock().unwrap().push((folder.into(), items.to_vec()));
        Ok(())
    }
    fn point(&self, series: &str, p: &Point) -> lore_chron::Result<()> {
        self.points.lock().unwrap().push((series.into(), p.clone()));
        Ok(())
    }
    fn rule_broken(&self, source: &str) -> lore_chron::Result<()> {
        self.broken.lock().unwrap().push(source.into());
        Ok(())
    }
}
impl FakeSinks {
    fn feed_count(&self) -> usize {
        self.feeds.lock().unwrap().iter().map(|(_, v)| v.len()).sum()
    }
}

fn now() -> DateTime<Local> {
    Local.with_ymd_and_hms(2026, 12, 2, 10, 0, 0).unwrap()
}

type Sleeps = Arc<Mutex<Vec<Duration>>>;

fn crawler(dir: &Path, http: MockHttp, policy: Policy) -> (Crawler, Arc<MockHttp>, Sleeps) {
    let http = Arc::new(http);
    let sleeps: Sleeps = Arc::new(Mutex::new(vec![]));
    let s2 = sleeps.clone();
    let c = Crawler::new(Box::new(Shared(http.clone())), dir, policy).with_sleeper(Arc::new(move |d| {
        s2.lock().unwrap().push(d);
        Box::pin(async {})
    }));
    (c, http, sleeps)
}

fn src(id: &str, kind: SourceKind) -> SourceDef {
    SourceDef { id: id.into(), name: format!("Name {id}"), kind, folder: "f".into(), schedule: Schedule::Manual, outputs: Outputs::default(), paused: false, tags: vec![] }
}

fn feed_src(id: &str, url: &str) -> SourceDef {
    src(id, SourceKind::Feed { url: url.into() })
}

const RSS: &str = r#"<?xml version="1.0"?><rss version="2.0"><channel><title>Chan</title>
<item><title>First &amp; best</title><link>https://example.com/1</link><pubDate>Tue, 01 Dec 2026 08:30:00 +0000</pubDate>
<description><![CDATA[<p>SECRETBODY one <b>bold</b></p>]]></description></item>
<item><title>Second</title><link>https://example.com/2</link><description>&lt;p&gt;SECRETBODY two&lt;/p&gt;</description></item>
</channel></rss>"#;

fn rss_mock() -> MockHttp {
    MockHttp::new().on("robots.txt", Response::status(404, "")).on("example.com/feed.xml", Response::ok(RSS))
}

fn small_policy() -> Policy {
    Policy { min_gap: Duration::from_secs(10), ..Policy::default() }
}

fn all_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            all_files(&p, out);
        } else {
            out.push(p);
        }
    }
}

// ───────────────────────────── parsing ─────────────────────────────

#[test]
fn parse_rss2() {
    let items = parse_feed(RSS).unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].0, "First & best");
    assert_eq!(items[0].1, "https://example.com/1");
    assert!(items[0].2.is_some());
    assert_eq!(page_text(&items[0].3, 100), "SECRETBODY one bold");
    assert!(items[1].2.is_none());
    assert_eq!(page_text(&items[1].3, 100), "SECRETBODY two");
    assert!(parse_feed("<html><body>no</body></html>").is_err());
}

#[test]
fn parse_atom() {
    let xml = r#"<feed xmlns="http://www.w3.org/2005/Atom"><title>T</title><link href="https://x.org/"/>
<entry><title>One</title><link rel="alternate" href="https://x.org/a?x=1&amp;y=2"/><link rel="self" href="https://x.org/self"/>
<updated>2026-11-30T10:00:00+00:00</updated><published>2026-11-29T09:00:00+00:00</published><summary>Short sum</summary></entry>
<entry><title>Two</title><link href="https://x.org/b"/><updated>2026-12-01T10:00:00Z</updated><content type="html">&lt;p&gt;Long&lt;/p&gt;</content></entry></feed>"#;
    let items = parse_feed(xml).unwrap();
    assert_eq!(items.len(), 2);
    assert_eq!(items[0].1, "https://x.org/a?x=1&y=2");
    assert_eq!(items[0].2.unwrap().with_timezone(&chrono::Utc).format("%Y-%m-%d").to_string(), "2026-11-29");
    assert_eq!(items[0].3, "Short sum");
    assert_eq!(items[1].1, "https://x.org/b");
    assert_eq!(page_text(&items[1].3, 100), "Long");
}

#[test]
fn page_text_drops_scripts_and_entities() {
    let h = "<html><head><style>p{}</style><script>var a='<b>x</b>';</script></head><body><nav>Menu</nav><header>Head</header>\
             <p>Tom &amp; Jerry&nbsp;&#65;&#x42;</p><p>second\n\n  line</p><span>12</span><span>.5</span><footer>Foot</footer><noscript>ns</noscript></body></html>";
    let t = page_text(h, 1000);
    assert_eq!(t, "Tom & Jerry AB second line 12.5");
    assert_eq!(page_text("<p>héllo wörld</p>", 7), "héllo w");
}

#[test]
fn apply_rule_selector_and_regex() {
    let h = r#"<div id="top"><span class="price">Now NT$ 1,234.5 (+1.2%)</span></div><div class="box"><b class="price">9</b><p class="price big">77</p></div>"#;
    let r = |s: Option<&str>, re: Option<&str>| ExtractRule { selector: s.map(Into::into), regex: re.map(Into::into), sample: None, broken: false };
    assert_eq!(apply_rule(h, &r(Some("span.price"), None)).unwrap(), "Now NT$ 1,234.5 (+1.2%)");
    assert_eq!(apply_rule(h, &r(Some("#top .price"), Some(r"([\d,.]+)\s*\("))).unwrap(), "1,234.5");
    assert_eq!(apply_rule(h, &r(Some(".box .big"), None)).unwrap(), "77");
    assert_eq!(apply_rule(h, &r(Some(".box p"), None)).unwrap(), "77");
    assert_eq!(apply_rule(h, &r(Some(".price"), Some(r"\d+"))).unwrap(), "1");
    assert_eq!(apply_rule(h, &r(None, Some(r"\+\d+\.\d%"))).unwrap(), "+1.2%");
    assert!(apply_rule(h, &r(Some(".nothing"), None)).is_none());
    assert!(apply_rule(h, &r(Some("span"), Some("zzz"))).is_none());
}

#[test]
fn number_from_price_text() {
    assert_eq!(parse_number("$1,234.50"), Some(1234.5));
    assert_eq!(parse_number("NT$ 1,234"), Some(1234.0));
    assert_eq!(parse_number("+1.2%"), Some(1.2));
    assert_eq!(parse_number("-3.5%"), Some(-3.5));
    assert_eq!(parse_number("\u{2212}4"), Some(-4.0));
    assert_eq!(parse_number("no digits"), None);
}

// ───────────────────────────── schedule / retention ─────────────────────────────

#[test]
fn next_due_by_schedule() {
    let t = |h, m| NaiveTime::from_hms_opt(h, m, 0).unwrap();
    let mk = |s: Schedule, paused: bool| {
        let mut d = feed_src("x", "https://e.com/f");
        d.schedule = s;
        d.paused = paused;
        d
    };
    let n = now(); // Wednesday 2026-12-02 10:00
    let at = |d: u32, h, m| Local.with_ymd_and_hms(2026, 12, d, h, m, 0).unwrap();
    assert_eq!(next_due(&mk(Schedule::Manual, false), None, n), None);
    assert_eq!(next_due(&mk(Schedule::Daily { at: t(9, 0) }, true), None, n), None, "paused");
    // never ran: today's slot, past = due now, later = waits for it
    assert_eq!(next_due(&mk(Schedule::Daily { at: t(9, 0) }, false), None, n), Some(at(2, 9, 0)));
    assert_eq!(next_due(&mk(Schedule::Daily { at: t(11, 0) }, false), None, n), Some(at(2, 11, 0)));
    // ran at 09:30 today: tomorrow; ran yesterday: today's slot has passed, so due now
    assert_eq!(next_due(&mk(Schedule::Daily { at: t(9, 0) }, false), Some(at(2, 9, 30)), n), Some(at(3, 9, 0)));
    assert_eq!(next_due(&mk(Schedule::Daily { at: t(9, 0) }, false), Some(at(1, 9, 30)), n), Some(at(2, 9, 0)));
    // weekly on Wednesday (2) 09:00 / Monday (0) 09:00
    assert_eq!(next_due(&mk(Schedule::Weekly { weekday: 2, at: t(9, 0) }, false), None, n), Some(at(2, 9, 0)));
    assert_eq!(next_due(&mk(Schedule::Weekly { weekday: 0, at: t(9, 0) }, false), None, n), Some(at(7, 9, 0)));
    assert_eq!(next_due(&mk(Schedule::Weekly { weekday: 6, at: t(9, 0) }, false), Some(n), n), Some(at(6, 9, 0)));
}

fn put(path: &Path, text: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(path, text).unwrap();
}

#[test]
fn purge_removes_old_seen_only() {
    let dir = tempfile::tempdir().unwrap();
    let (c, _, _) = crawler(dir.path(), MockHttp::new(), small_policy());
    put(&dir.path().join("seen/p/s.txt"), "2026-12-01 aaaaaaaaaaaaaaaa\n2025-01-01 bbbbbbbbbbbbbbbb\n");
    put(&dir.path().join("seen/p/old.txt"), "2024-01-01 cccccccccccccccc\n");
    put(&dir.path().join("seen/p/s.meta.json"), "{}");
    assert!(c.purge(now()) > 0);
    assert_eq!(std::fs::read_to_string(dir.path().join("seen/p/s.txt")).unwrap(), "2026-12-01 aaaaaaaaaaaaaaaa\n");
    assert!(!dir.path().join("seen/p/old.txt").exists());
    assert!(dir.path().join("seen/p/s.meta.json").exists());
    assert!(c.cache_size() > 0);
}

#[tokio::test]
async fn forget_source_and_last_run_record() {
    let dir = tempfile::tempdir().unwrap();
    let (c, _, _) = crawler(dir.path(), rss_mock(), small_policy());
    let (m, s) = (FakeModel::default(), FakeSinks::default());
    c.run("p", &feed_src("s1", "https://example.com/feed.xml"), &s, &m, now()).await;
    c.run("p", &feed_src("s2", "https://example.com/feed.xml"), &s, &m, now()).await;
    // one last-run record per source, read back as the report and the start time
    assert_eq!(c.last_run("s1").unwrap().new_items, 2);
    assert_eq!(c.last_started("s1"), Some(now()));
    assert!(c.last_run("nope").is_none());
    assert!(c.forget("p", "s1") > 0);
    assert!(!dir.path().join("seen/p/s1.txt").exists());
    assert!(c.last_run("s1").is_none());
    assert!(dir.path().join("seen/p/s2.txt").exists() && c.last_run("s2").is_some());
}

#[tokio::test]
async fn a_running_source_is_not_run_twice() {
    let dir = tempfile::tempdir().unwrap();
    let (c, h, _) = crawler(dir.path(), rss_mock(), small_policy());
    let (m, s) = (FakeModel::default(), FakeSinks::default());
    let d = feed_src("s1", "https://example.com/feed.xml");
    let lock = SourceLock::take(dir.path(), "s1").expect("free");
    assert!(SourceLock::take(dir.path(), "s1").is_none(), "taken");
    assert!(SourceLock::take(dir.path(), "s2").is_some(), "another source is free");
    let rep = c.run("p", &d, &s, &m, now()).await;
    assert!(rep.busy && rep.errors.is_empty(), "{rep:?}");
    assert!(h.requests().is_empty() && c.last_run("s1").is_none(), "nothing done, nothing recorded");
    drop(lock);
    let rep = c.run("p", &d, &s, &m, now()).await;
    assert!(!rep.busy && rep.new_items == 2);
    assert!(SourceLock::take(dir.path(), "s1").is_some(), "released after the run");
}

// ───────────────────────────── runs ─────────────────────────────

#[tokio::test]
async fn feed_run_summarizes_once_and_writes_no_original_text() {
    let dir = tempfile::tempdir().unwrap();
    let (c, _, _) = crawler(dir.path(), rss_mock(), small_policy());
    let (m, s) = (FakeModel::default(), FakeSinks::default());
    let rep = c.run("p", &feed_src("s1", "https://example.com/feed.xml"), &s, &m, now()).await;
    assert_eq!(rep.new_items, 2, "{rep:?}");
    assert_eq!(*m.summarize_calls.lock().unwrap(), vec![2]);
    let feeds = s.feeds.lock().unwrap();
    let it = &feeds[0].1;
    assert_eq!(it[0].summary, "Summary 0.");
    assert_eq!(it[0].date.to_string(), "2026-12-01");
    assert_eq!(it[1].date.to_string(), "2026-12-02");
    assert_eq!(it[1].time.unwrap().hour(), 10);
    assert_eq!(it[0].url, "https://example.com/1");
    let mut files = vec![];
    all_files(dir.path(), &mut files);
    assert!(!files.is_empty());
    for f in files {
        let t = std::fs::read_to_string(&f).unwrap();
        assert!(!t.contains("SECRETBODY") && !t.contains("bold"), "{f:?}");
    }
    let seen = std::fs::read_to_string(dir.path().join("seen/p/s1.txt")).unwrap();
    assert_eq!(seen.lines().count(), 2);
    assert!(seen.lines().all(|l| l.len() == 10 + 1 + 16 && l.starts_with("2026-12-02 ")));
}

#[tokio::test]
async fn feed_run_skips_seen() {
    let dir = tempfile::tempdir().unwrap();
    let (c, _, _) = crawler(dir.path(), rss_mock(), small_policy());
    let (m, s) = (FakeModel::default(), FakeSinks::default());
    let d = feed_src("s1", "https://example.com/feed.xml");
    c.run("p", &d, &s, &m, now()).await;
    let rep = c.run("p", &d, &s, &m, now()).await;
    assert_eq!(rep.new_items, 0);
    assert_eq!(rep.skipped_seen, 2);
    assert_eq!(m.summarize_calls.lock().unwrap().len(), 1);
    assert_eq!(s.feed_count(), 2);
}

#[tokio::test]
async fn robots_disallow_blocks() {
    let dir = tempfile::tempdir().unwrap();
    let http = MockHttp::new().on("robots.txt", Response::ok("User-agent: *\nDisallow: /feed")).on("feed.xml", Response::ok(RSS));
    let (c, h, _) = crawler(dir.path(), http, small_policy());
    let (m, s) = (FakeModel::default(), FakeSinks::default());
    let rep = c.run("p", &feed_src("s1", "https://example.com/feed.xml"), &s, &m, now()).await;
    assert_eq!(rep.blocked_by_robots, 1);
    assert_eq!(rep.new_items, 0);
    assert_eq!(h.urls(), vec!["https://example.com/robots.txt"]);
    // A server error on robots.txt denies for this run and is not cached.
    let dir2 = tempfile::tempdir().unwrap();
    let http = MockHttp::new().on("robots.txt", Response::status(500, "")).on("feed.xml", Response::ok(RSS));
    let (c, _, _) = crawler(dir2.path(), http, small_policy());
    let rep = c.run("p", &feed_src("s1", "https://example.com/feed.xml"), &s, &m, now()).await;
    assert_eq!(rep.blocked_by_robots, 1);
    assert!(!dir2.path().join("robots").exists(), "robots.txt is read once per run, never kept on disk");
}

#[tokio::test]
async fn min_gap_per_host_across_sources() {
    let dir = tempfile::tempdir().unwrap();
    let http = MockHttp::new().on("robots.txt", Response::status(404, "")).on("/a.xml", Response::ok(RSS)).on("/b.xml", Response::ok(RSS)).on("other.org", Response::ok(RSS));
    let (c, _, sleeps) = crawler(dir.path(), http, small_policy());
    let (m, s) = (FakeModel::default(), FakeSinks::default());
    c.run("p", &feed_src("a", "https://example.com/a.xml"), &s, &m, now()).await;
    c.run("p", &feed_src("b", "https://example.com/b.xml"), &s, &m, now()).await;
    {
        let sl = sleeps.lock().unwrap();
        // run a: robots (first request) free, a.xml waits; run b reads robots.txt again (kept in
        // memory per run only), so robots and b.xml both wait.
        assert_eq!(sl.len(), 3, "{sl:?}");
        assert!(sl.iter().all(|d| *d >= Duration::from_millis(9500) && *d <= Duration::from_secs(13)), "{sl:?}");
    }
    c.run("p", &feed_src("c", "https://other.org/c.xml"), &s, &m, now()).await;
    assert_eq!(sleeps.lock().unwrap().len(), 4, "other host: robots free, its feed waits once; example.com not delayed again");
}

#[tokio::test]
async fn etag_304_gives_no_items() {
    let dir = tempfile::tempdir().unwrap();
    let http = MockHttp::new().on("robots.txt", Response::status(404, "")).seq("feed.xml", vec![Response::ok(RSS).with_header("ETag", "\"v1\"").with_header("Last-Modified", "Mon, 30 Nov 2026 00:00:00 GMT"), Response::status(304, "")]);
    let (c, h, _) = crawler(dir.path(), http, small_policy());
    let (m, s) = (FakeModel::default(), FakeSinks::default());
    let d = feed_src("s1", "https://example.com/feed.xml");
    c.run("p", &d, &s, &m, now()).await;
    let rep = c.run("p", &d, &s, &m, now()).await;
    assert_eq!((rep.new_items, rep.skipped_seen), (0, 0));
    assert!(rep.errors.is_empty(), "{rep:?}");
    let reqs = h.requests();
    let last = reqs.last().unwrap();
    assert!(last.headers.iter().any(|(k, v)| k == "If-None-Match" && v == "\"v1\""));
    assert!(last.headers.iter().any(|(k, v)| k == "If-Modified-Since" && v.contains("30 Nov")));
    assert_eq!(s.feed_count(), 2);
    assert!(dir.path().join("seen/p/s1.meta.json").exists());
}

#[tokio::test]
async fn backoff_on_429_then_pause_after_three_failures() {
    let dir = tempfile::tempdir().unwrap();
    let http = MockHttp::new().on("robots.txt", Response::status(404, "")).seq("feed.xml", vec![Response::status(429, "").with_header("Retry-After", "5"), Response::status(429, ""), Response::status(429, "")]);
    let (c, h, sleeps) = crawler(dir.path(), http, small_policy());
    let (m, s) = (FakeModel::default(), FakeSinks::default());
    let rep = c.run("p", &feed_src("s1", "https://example.com/feed.xml"), &s, &m, now()).await;
    assert!(rep.paused, "{rep:?}");
    assert_eq!(rep.requests, 4); // robots + 3 attempts
    assert_eq!(h.requests().len(), 4);
    assert_eq!(rep.errors.len(), 3);
    assert_eq!(rep.new_items, 0);
    let sl = sleeps.lock().unwrap();
    assert!(sl.contains(&Duration::from_secs(5)), "Retry-After honoured: {sl:?}");
    assert!(sl.iter().any(|d| *d >= Duration::from_secs(20) && *d <= Duration::from_secs(20)), "2^1 x gap backoff: {sl:?}");
}

#[tokio::test]
async fn retry_after_is_capped_and_success_resumes() {
    let dir = tempfile::tempdir().unwrap();
    let http = MockHttp::new().on("robots.txt", Response::status(404, "")).seq("feed.xml", vec![Response::status(503, "").with_header("Retry-After", "9999"), Response::ok(RSS)]);
    let (c, _, sleeps) = crawler(dir.path(), http, small_policy());
    let (m, s) = (FakeModel::default(), FakeSinks::default());
    let rep = c.run("p", &feed_src("s1", "https://example.com/feed.xml"), &s, &m, now()).await;
    assert!(!rep.paused);
    assert_eq!(rep.new_items, 2);
    assert!(sleeps.lock().unwrap().contains(&Duration::from_secs(120)));
}

#[tokio::test]
async fn max_requests_cap() {
    let dir = tempfile::tempdir().unwrap();
    let (c, h, _) = crawler(dir.path(), rss_mock(), Policy { max_requests: 1, ..small_policy() });
    let (m, s) = (FakeModel::default(), FakeSinks::default());
    let rep = c.run("p", &feed_src("s1", "https://example.com/feed.xml"), &s, &m, now()).await;
    assert_eq!(rep.requests, 1);
    assert_eq!(h.requests().len(), 1);
    assert!(rep.errors.iter().any(|e| e.contains("cap")), "{rep:?}");
    assert_eq!(rep.new_items, 0);
}

fn page_src(rule: Option<ExtractRule>) -> SourceDef {
    let mut d = src("pg", SourceKind::Page { url: "https://quotes.example.com/q".into(), rule });
    d.outputs = Outputs { feed: true, series: Some("s_price".into()) };
    d
}

const PAGE: &str = r#"<html><body><div class="quote"><span>1,234.50</span> USD</div></body></html>"#;

#[tokio::test]
async fn page_rule_value_to_point() {
    let dir = tempfile::tempdir().unwrap();
    let http = MockHttp::new().on("robots.txt", Response::status(404, "")).on("/q", Response::ok(PAGE));
    let (c, _, _) = crawler(dir.path(), http, small_policy());
    let (m, s) = (FakeModel::default(), FakeSinks::default());
    let rule = ExtractRule { selector: Some(".quote span".into()), regex: None, sample: None, broken: false };
    let rep = c.run("p", &page_src(Some(rule)), &s, &m, now()).await;
    assert_eq!((rep.points, rep.new_items), (1, 1), "{rep:?}");
    let pts = s.points.lock().unwrap();
    assert_eq!(pts[0].0, "s_price");
    assert_eq!(pts[0].1.value, Value::Number(1234.5));
    assert_eq!(pts[0].1.date.to_string(), "2026-12-02");
    assert_eq!(pts[0].1.note, "1,234.50");
    let feeds = s.feeds.lock().unwrap();
    assert_eq!(feeds[0].1[0].title, "Name pg");
    assert_eq!(feeds[0].1[0].summary, "1,234.50");
    assert_eq!(*m.extract_calls.lock().unwrap(), 0);
    assert!(s.broken.lock().unwrap().is_empty());
}

#[tokio::test]
async fn page_rule_broken_asks_model_and_flags() {
    let dir = tempfile::tempdir().unwrap();
    let http = MockHttp::new().on("robots.txt", Response::status(404, "")).on("/q", Response::ok(PAGE));
    let (c, _, _) = crawler(dir.path(), http, small_policy());
    let new_rule = ExtractRule { selector: Some(".quote span".into()), regex: None, sample: Some("1,234.50".into()), broken: false };
    let m = FakeModel { extracted: Some((new_rule, "98.6%".into())), ..Default::default() };
    let s = FakeSinks::default();
    let old = ExtractRule { selector: Some(".gone".into()), regex: None, sample: None, broken: false };
    let rep = c.run("p", &page_src(Some(old)), &s, &m, now()).await;
    assert_eq!(*m.extract_calls.lock().unwrap(), 1);
    assert_eq!(*s.broken.lock().unwrap(), vec!["pg".to_string()]);
    assert_eq!(rep.points, 1);
    assert_eq!(s.points.lock().unwrap()[0].1.value, Value::Number(98.6));
    // No rule at all behaves the same way.
    let rep = c.run("p", &page_src(None), &s, &m, now()).await;
    assert_eq!(rep.points, 1);
    assert_eq!(*m.extract_calls.lock().unwrap(), 2);
}
