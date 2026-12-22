//! Reminders in the native macOS Reminders app (docs/l-chron.md §4.7), through `osascript`.
//!
//! One list, 「L-Chron」. Every item carries a marker `[lore-ch:<project>/<reminder or milestone id>]`
//! in its body, so a rerun finds its own items and updates them instead of adding copies.
//! A sync is two scripts: *list* what is in the list (parsed by [`parse_listing`]), then *apply*
//! only the difference ([`diff`] → [`apply_script`]); with nothing changed no second script runs.
//!
//! - deadline reminders (N days before a milestone's deadline) and anchor reminders (N days before
//!   an anchor) become an item due that day at [`REMIND_AT`];
//! - a milestone that is done, or was removed (or lost its deadline), gets its item completed;
//!   so does an item whose reminder was removed from `reminders.toml`;
//! - the daily review (`chron.toml`) and a project's own daily reminder are *rolling* items: the
//!   scripting dictionary of Reminders has no recurrence, so the same item is moved to today at
//!   its time when yesterday's was completed or left open;
//! - an item the author completed by hand is never reopened (except a rolling one on a new day).
//!
//! macOS opens Reminders, with its window, for any script that talks to it. So nothing is asked when
//! the items are the ones of the last sync ([`Runner::last`]), and when something did change the app is
//! started hidden and closed again if it was not open ([`Runner::open`], [`Runner::close`]).
//!
//! The scripts run through a [`Runner`]: [`Osascript`] on macOS, a fake in the tests. Elsewhere
//! [`sync`] skips quietly.

use chrono::{Datelike, Duration as Days, NaiveDate, NaiveDateTime, NaiveTime, Timelike};
use lore_chron::store::Store;
use lore_chron::types::{Anchor, Deadline, ReminderWhen};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// The Reminders list L-Chron writes to.
pub const LIST: &str = "L-Chron";
/// The text of the daily review reminder.
pub const DAILY_REVIEW_TEXT: &str = "今天做了什麼？記到 L-Chron";
/// Marker of the daily review item (project part `_`).
pub const DAILY_REVIEW_MARKER: &str = "_/daily-review";
/// When a deadline or anchor reminder is due on its day.
pub const REMIND_AT: (u32, u32) = (9, 0);

const US: char = '\u{1f}';
const RS: char = '\u{1e}';

/// Runs an AppleScript. [`Osascript`] is the real one.
pub trait Runner {
    /// False where Reminders cannot be reached (not macOS): [`sync`] then does nothing.
    fn available(&self) -> bool;
    /// The script's output, or the error text.
    fn run(&self, script: &str) -> Result<String, String>;
    /// The items of the last finished sync, as [`Runner::keep`] got them.
    fn last(&self) -> Option<String> {
        None
    }
    fn keep(&self, _items: &str) {}
    /// Called before the scripts of one sync; `true` = the app was closed and [`Runner::close`] closes it.
    fn open(&self) -> bool {
        false
    }
    fn close(&self) {}
}

/// `osascript` (macOS only).
pub struct Osascript {
    /// Where the items of the last sync are kept (the cache folder).
    pub state: std::path::PathBuf,
}

impl Runner for Osascript {
    fn available(&self) -> bool {
        cfg!(target_os = "macos")
    }
    fn run(&self, script: &str) -> Result<String, String> {
        if !self.available() {
            return Err("這個系統沒有提醒事項".into());
        }
        let out = std::process::Command::new("osascript").args(["-e", script]).output().map_err(|e| format!("osascript 打不開：{e}"))?;
        if out.status.success() {
            Ok(String::from_utf8_lossy(&out.stdout).into_owned())
        } else {
            Err(format!("提醒事項寫不進去：{}", String::from_utf8_lossy(&out.stderr).trim()))
        }
    }
    fn last(&self) -> Option<String> {
        std::fs::read_to_string(&self.state).ok()
    }
    fn keep(&self, items: &str) {
        let _ = std::fs::write(&self.state, items); // lost: the next sync asks once more
    }
    fn open(&self) -> bool {
        // asking whether it runs does not start it
        if self.run("application \"Reminders\" is running").is_ok_and(|s| s.trim() == "true") {
            return false;
        }
        // -g behind the window in front, -j hidden
        std::process::Command::new("open").args(["-g", "-j", "-a", "Reminders"]).status().is_ok_and(|s| s.success())
    }
    fn close(&self) {
        let _ = self.run("quit application \"Reminders\"");
    }
}

/// What one Reminders item should be.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Item {
    /// `<project>/<id>` (`_/daily-review` for the global one).
    pub marker: String,
    pub title: String,
    /// `lore-ch://…` to open.
    pub link: String,
    pub project: String,
    pub due: Option<NaiveDateTime>,
    /// Moved to today at its time each day (the daily ones).
    pub roll: bool,
    /// Its milestone is done or gone: complete it.
    pub done: bool,
    /// Its day has passed: not created any more, an existing one is left alone.
    pub stale: bool,
}

impl Item {
    /// `[lore-ch:<marker>]`.
    pub fn tag(&self) -> String {
        tag(&self.marker)
    }
    /// The body written to Reminders: the link, then the marker.
    pub fn body(&self) -> String {
        format!("{}\n{}", self.link, self.tag())
    }
}

fn tag(marker: &str) -> String {
    format!("[lore-ch:{marker}]")
}

/// An item found in the list.
#[derive(Clone, Debug, PartialEq)]
pub struct Existing {
    pub marker: String,
    pub completed: bool,
    pub name: String,
    pub due: Option<NaiveDateTime>,
    pub body: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum Op {
    Create { item: Item },
    /// `reopen`: a rolling item whose last day was completed.
    Update { item: Item, reopen: bool },
    Complete { marker: String },
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SyncReport {
    /// Not macOS: nothing was done.
    pub skipped: bool,
    pub created: usize,
    pub updated: usize,
    pub completed: usize,
}

/// A milestone's deadline as a date.
pub fn deadline_date(d: &Deadline, anchors: &[Anchor]) -> Option<NaiveDate> {
    match d {
        Deadline::Date { date } => Some(*date),
        Deadline::Relative { anchor, offset_days } => anchors.iter().find(|a| &a.name == anchor).map(|a| a.date + Days::days(*offset_days)),
    }
}

/// What the Reminders list should hold at `now`, from the files.
pub fn plan(store: &Store, now: NaiveDateTime) -> Vec<Item> {
    let today = now.date();
    let at_remind = NaiveTime::from_hms_opt(REMIND_AT.0, REMIND_AT.1, 0).unwrap_or_default();
    let mut out = vec![];
    if let Ok(s) = store.settings()
        && let Some(at) = s.daily_review
    {
        out.push(Item { marker: DAILY_REVIEW_MARKER.into(), title: DAILY_REVIEW_TEXT.into(), link: "lore-ch://".into(), project: String::new(), due: Some(today.and_time(at)), roll: true, done: false, stale: false });
    }
    for p in store.projects().unwrap_or_default().iter().filter(|p| !p.archived) {
        let rems = store.reminders(&p.id).unwrap_or_default();
        if rems.is_empty() {
            continue;
        }
        let ms = store.milestones(&p.id).unwrap_or_default();
        for r in &rems {
            let marker = format!("{}/{}", p.id, r.id);
            let text = |default: String| if r.text.trim().is_empty() { default } else { r.text.clone() };
            let mut it = Item { marker, title: String::new(), link: format!("lore-ch://project/{}", p.id), project: p.id.clone(), due: None, roll: false, done: false, stale: false };
            match &r.when {
                ReminderWhen::Daily { at } => {
                    it.title = text(format!("{}：今天做了什麼？", p.name));
                    it.due = Some(today.and_time(*at));
                    it.roll = true;
                }
                ReminderWhen::BeforeDeadline { milestone, days } => {
                    let m = ms.iter().find(|m| &m.id == milestone);
                    let due = m.and_then(|m| m.deadline.as_ref()).and_then(|d| deadline_date(d, &p.anchors));
                    // a finished or removed milestone, or one without a deadline any more: nothing to remind
                    let (Some(m), Some(due)) = (m, due) else {
                        it.done = true;
                        it.title = text(String::new());
                        out.push(it);
                        continue;
                    };
                    let when = if *days == 0 { "今天到期".to_string() } else { format!("還有 {days} 天到期") };
                    it.title = text(format!("「{}」{when}", m.title));
                    it.link = format!("lore-ch://project/{}/timeline?milestone={}", p.id, m.id);
                    let day = due - Days::days(*days);
                    it.due = Some(day.and_time(at_remind));
                    it.done = m.done_at.is_some();
                    it.stale = day < today;
                }
                ReminderWhen::BeforeAnchor { anchor, days } => {
                    let Some(a) = p.anchors.iter().find(|a| &a.name == anchor) else {
                        it.done = true;
                        out.push(it);
                        continue;
                    };
                    let when = if *days == 0 { "就是今天".to_string() } else { format!("還有 {days} 天") };
                    it.title = text(format!("{}：「{}」{when}", p.name, a.name));
                    let day = a.date - Days::days(*days);
                    it.due = Some(day.and_time(at_remind));
                    it.stale = day < today;
                }
            }
            out.push(it);
        }
    }
    out
}

/// What to change in the list so it matches `items`.
pub fn diff(items: &[Item], existing: &[Existing], now: NaiveDateTime) -> Vec<Op> {
    let today = now.date();
    let mut ops = vec![];
    let mut wanted: BTreeSet<&str> = BTreeSet::new();
    for it in items {
        wanted.insert(it.marker.as_str());
        let e = existing.iter().find(|e| e.marker == it.marker);
        if it.done {
            if e.is_some_and(|e| !e.completed) {
                ops.push(Op::Complete { marker: it.marker.clone() });
            }
            continue;
        }
        match e {
            None if it.stale => {}
            None => ops.push(Op::Create { item: it.clone() }),
            Some(e) if e.completed => {
                // the author finished it; only a rolling item comes back on a new day
                if it.roll && e.due.is_none_or(|d| d.date() < today) {
                    ops.push(Op::Update { item: it.clone(), reopen: true });
                }
            }
            Some(_) if it.stale => {}
            Some(e) => {
                if e.name != it.title || e.due != it.due || e.body.trim() != it.body() {
                    ops.push(Op::Update { item: it.clone(), reopen: false });
                }
            }
        }
    }
    // items of reminders, milestones or projects that no longer exist
    for e in existing.iter().filter(|e| !e.completed && !wanted.contains(e.marker.as_str())) {
        ops.push(Op::Complete { marker: e.marker.clone() });
    }
    ops
}

// ───────────────────────────── AppleScript ─────────────────────────────

/// An AppleScript string expression for `s` (quotes escaped, line breaks as `linefeed`).
pub fn quote(s: &str) -> String {
    s.replace('\r', "")
        .split('\n')
        .map(|l| format!("\"{}\"", l.replace('\\', "\\\\").replace('"', "\\\"")))
        .collect::<Vec<_>>()
        .join(" & linefeed & ")
}

const HANDLERS: &str = r#"on mkdate(y, m, d, secs)
	set dt to current date
	set day of dt to 1
	set year of dt to y
	set month of dt to m
	set day of dt to d
	set time of dt to secs
	return dt
end mkdate
on pad(n)
	return text -2 thru -1 of ("0" & (n as string))
end pad
on fmt(dt)
	return ((year of dt) as string) & "-" & my pad(month of dt as integer) & "-" & my pad(day of dt) & " " & my pad(hours of dt) & ":" & my pad(minutes of dt)
end fmt
"#;

/// The script that lists the items of [`LIST`]: one record per item, fields separated by
/// U+001F, records by U+001E: `name, completed, due ("yyyy-MM-dd HH:mm" or empty), body`.
/// (Only items whose body carries a marker are read back by [`parse_listing`].)
pub fn list_script() -> String {
    format!(
        r#"-- lore-ch:list
{HANDLERS}
tell application "Reminders"
	if not (exists list {list}) then return ""
	set us to character id 31
	set rs to character id 30
	set out to ""
	repeat with r in (reminders of list {list})
		set b to body of r
		if b is missing value then set b to ""
		set d to due date of r
		if d is missing value then
			set ds to ""
		else
			set ds to my fmt(d)
		end if
		set out to out & (name of r) & us & ((completed of r) as string) & us & ds & us & b & rs
	end repeat
	return out
end tell"#,
        list = quote(LIST)
    )
}

/// Parse [`list_script`]'s output; items without a marker are not ours and are left out.
pub fn parse_listing(out: &str) -> Vec<Existing> {
    out.split(RS)
        .filter_map(|rec| {
            let f: Vec<&str> = rec.trim_matches(['\n', '\r']).split(US).collect();
            if f.len() < 4 {
                return None;
            }
            let body = f[3..].join(&US.to_string());
            let start = body.find("[lore-ch:")?;
            let end = body[start..].find(']')? + start;
            Some(Existing {
                marker: body[start + "[lore-ch:".len()..end].to_string(),
                completed: f[1].trim() == "true",
                name: f[0].to_string(),
                due: NaiveDateTime::parse_from_str(f[2].trim(), "%Y-%m-%d %H:%M").ok(),
                body,
            })
        })
        .collect()
}

fn date_expr(d: NaiveDateTime) -> String {
    format!("my mkdate({}, {}, {}, {})", d.year(), d.month(), d.day(), d.time().num_seconds_from_midnight())
}

/// The script that makes the list if missing and applies `ops`. Each op is also written as a
/// `-- op {json}` comment line (the test runner reads those; they document the script).
pub fn apply_script(ops: &[Op]) -> String {
    let mut s = String::from("-- lore-ch:apply\n");
    s.push_str(HANDLERS);
    s.push_str(&format!("tell application \"Reminders\"\n\tif not (exists list {l}) then make new list with properties {{name:{l}}}\n\tset L to list {l}\n", l = quote(LIST)));
    for op in ops {
        let json = serde_json::to_string(op).unwrap_or_default().replace('\n', " ");
        s.push_str(&format!("\t-- op {json}\n"));
        match op {
            Op::Create { item } => {
                let due = item.due.map(|d| format!(", due date:{}", date_expr(d))).unwrap_or_default();
                s.push_str(&format!("\tmake new reminder at end of reminders of L with properties {{name:{}, body:{}{due}}}\n", quote(&item.title), quote(&item.body())));
            }
            Op::Update { item, reopen } => {
                s.push_str(&format!("\ttry\n\t\tset r to first reminder of L whose body contains {}\n", quote(&item.tag())));
                s.push_str(&format!("\t\tset name of r to {}\n\t\tset body of r to {}\n", quote(&item.title), quote(&item.body())));
                if *reopen {
                    s.push_str("\t\tset completed of r to false\n");
                }
                if let Some(d) = item.due {
                    s.push_str(&format!("\t\tset due date of r to {}\n", date_expr(d)));
                }
                s.push_str("\tend try\n");
            }
            Op::Complete { marker } => {
                s.push_str(&format!("\ttry\n\t\tset completed of (first reminder of L whose body contains {}) to true\n\tend try\n", quote(&tag(marker))));
            }
        }
    }
    s.push_str("end tell\n");
    s
}

/// Bring the Reminders list in line with the files at `now`. Not macOS: skipped quietly.
/// Run twice in a row, the second run writes nothing.
pub fn sync(store: &Store, runner: &dyn Runner, now: NaiveDateTime) -> Result<SyncReport, String> {
    if !runner.available() {
        return Ok(SyncReport { skipped: true, ..Default::default() });
    }
    let items = plan(store, now);
    let kept = serde_json::to_string(&items).unwrap_or_default();
    let last = runner.last();
    if last.as_ref() == Some(&kept) || (last.is_none() && items.is_empty()) {
        return Ok(SyncReport::default()); // the app is not even opened
    }
    let opened = runner.open();
    let ops = list_and_apply(&items, runner, now);
    if opened {
        runner.close();
    }
    let ops = ops?;
    runner.keep(&kept);
    let mut rep = SyncReport::default();
    for op in &ops {
        match op {
            Op::Create { .. } => rep.created += 1,
            Op::Update { .. } => rep.updated += 1,
            Op::Complete { .. } => rep.completed += 1,
        }
    }
    Ok(rep)
}

fn list_and_apply(items: &[Item], runner: &dyn Runner, now: NaiveDateTime) -> Result<Vec<Op>, String> {
    let ops = diff(items, &parse_listing(&runner.run(&list_script())?), now);
    if !ops.is_empty() {
        runner.run(&apply_script(&ops))?;
    }
    Ok(ops)
}

#[cfg(test)]
mod tests {
    use super::*;
    use lore_chron::types::*;
    use std::cell::RefCell;

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }
    fn at(h: u32, m: u32) -> NaiveTime {
        NaiveTime::from_hms_opt(h, m, 0).unwrap()
    }

    /// Plays the part of the Reminders list: lists what it holds, applies the `-- op` lines.
    struct Fake {
        list: RefCell<Vec<Existing>>,
        runs: RefCell<Vec<String>>,
        macos: bool,
        kept: RefCell<Option<String>>,
        opened: RefCell<Vec<&'static str>>,
    }
    impl Fake {
        fn new() -> Fake {
            Fake { list: RefCell::new(vec![]), runs: RefCell::new(vec![]), macos: true, kept: RefCell::new(None), opened: RefCell::new(vec![]) }
        }
        /// The author ticks an item off in the Reminders app.
        fn tick(&self, marker: &str) {
            self.list.borrow_mut().iter_mut().filter(|e| e.marker == marker).for_each(|e| e.completed = true);
        }
        fn applies(&self) -> usize {
            self.runs.borrow().iter().filter(|s| s.starts_with("-- lore-ch:apply")).count()
        }
    }
    impl Runner for Fake {
        fn available(&self) -> bool {
            self.macos
        }
        fn last(&self) -> Option<String> {
            self.kept.borrow().clone()
        }
        fn keep(&self, items: &str) {
            *self.kept.borrow_mut() = Some(items.into());
        }
        fn open(&self) -> bool {
            self.opened.borrow_mut().push("open");
            true
        }
        fn close(&self) {
            self.opened.borrow_mut().push("close");
        }
        fn run(&self, script: &str) -> Result<String, String> {
            self.runs.borrow_mut().push(script.to_string());
            if script.starts_with("-- lore-ch:list") {
                let mut out = String::new();
                for e in self.list.borrow().iter() {
                    let due = e.due.map(|d| d.format("%Y-%m-%d %H:%M").to_string()).unwrap_or_default();
                    out.push_str(&format!("{}{US}{}{US}{due}{US}{}{RS}", e.name, e.completed, e.body));
                }
                return Ok(out);
            }
            let mut list = self.list.borrow_mut();
            for line in script.lines().filter_map(|l| l.trim().strip_prefix("-- op ")) {
                match serde_json::from_str::<Op>(line).unwrap() {
                    Op::Create { item } => list.push(Existing { marker: item.marker.clone(), completed: false, name: item.title.clone(), due: item.due, body: item.body() }),
                    Op::Update { item, reopen } => {
                        let e = list.iter_mut().find(|e| e.marker == item.marker).unwrap();
                        e.name = item.title.clone();
                        e.due = item.due;
                        e.body = item.body();
                        if reopen {
                            e.completed = false;
                        }
                    }
                    Op::Complete { marker } => list.iter_mut().filter(|e| e.marker == marker).for_each(|e| e.completed = true),
                }
            }
            Ok(String::new())
        }
    }

    fn store_with(anchors: Vec<Anchor>, ms: Vec<Milestone>, rems: Vec<Reminder>) -> (tempfile::TempDir, Store) {
        let t = tempfile::tempdir().unwrap();
        let s = Store::open(&t.path().join("data")).unwrap();
        s.put_project(&Project { id: "p_a".into(), name: "日語".into(), description: String::new(), tags: vec![], created: d(2026, 1, 1), archived: false, order: 0, anchors, layout: None, starter: None, intake: None }).unwrap();
        s.put_milestones("p_a", &ms).unwrap();
        s.put_reminders("p_a", &rems).unwrap();
        (t, s)
    }
    fn ms(id: &str, deadline: Option<Deadline>) -> Milestone {
        Milestone { id: id.into(), parent: None, title: "背完單字".into(), tags: vec![], start: None, created: d(2026, 1, 1), deadline, weight: 1.0, order: 0, done_at: None, progress: Progress::Manual { pct: 10.0 } }
    }
    fn rem(id: &str, when: ReminderWhen, text: &str) -> Reminder {
        Reminder { id: id.into(), when, text: text.into() }
    }
    fn now(y: i32, m: u32, day: u32, h: u32) -> NaiveDateTime {
        d(y, m, day).and_time(at(h, 0))
    }

    #[test]
    fn reminders_script_is_idempotent_by_marker() {
        let anchors = vec![Anchor { name: "考試日".into(), date: d(2026, 12, 20) }];
        let (_t, s) = store_with(
            anchors,
            vec![ms("m_date", Some(Deadline::Date { date: d(2026, 12, 10) }))],
            vec![rem("r_1", ReminderWhen::BeforeDeadline { milestone: "m_date".into(), days: 3 }, ""), rem("r_4", ReminderWhen::BeforeAnchor { anchor: "考試日".into(), days: 7 }, "")],
        );
        let fake = Fake::new();
        let rep = sync(&s, &fake, now(2026, 12, 2, 8)).unwrap();
        assert_eq!((rep.created, rep.updated, rep.completed), (2, 0, 0));
        {
            let list = fake.list.borrow();
            let one = list.iter().find(|e| e.marker == "p_a/r_1").unwrap();
            assert_eq!(one.name, "「背完單字」還有 3 天到期");
            assert_eq!(one.due, Some(now(2026, 12, 7, 9)));
            assert!(one.body.contains("[lore-ch:p_a/r_1]") && one.body.starts_with("lore-ch://project/p_a/timeline?milestone=m_date"));
        }
        // a rerun, and another: nothing is written, nothing duplicated
        for _ in 0..2 {
            assert_eq!(sync(&s, &fake, now(2026, 12, 2, 9)).unwrap(), SyncReport::default());
        }
        assert_eq!((fake.list.borrow().len(), fake.applies()), (2, 1));
        // the deadline moves: the same item is updated, not copied
        s.put_milestones("p_a", &[ms("m_date", Some(Deadline::Date { date: d(2026, 12, 12) }))]).unwrap();
        let rep = sync(&s, &fake, now(2026, 12, 2, 10)).unwrap();
        assert_eq!((rep.created, rep.updated), (0, 1));
        assert_eq!(fake.list.borrow().len(), 2);
        assert_eq!(fake.list.borrow().iter().find(|e| e.marker == "p_a/r_1").unwrap().due, Some(now(2026, 12, 9, 9)));
        // the script itself: the marker is the lookup key, strings are quoted
        let script = apply_script(&[Op::Complete { marker: "p_a/r_1".into() }]);
        assert!(script.contains("whose body contains \"[lore-ch:p_a/r_1]\""), "{script}");
        assert!(script.contains("exists list \"L-Chron\""));
        assert_eq!(quote("a\"b\\c\nd"), "\"a\\\"b\\\\c\" & linefeed & \"d\"");
        // a reminder past its day is not created afterwards
        let (_t2, s2) = store_with(vec![], vec![ms("m_x", Some(Deadline::Date { date: d(2026, 12, 3) }))], vec![rem("r_x", ReminderWhen::BeforeDeadline { milestone: "m_x".into(), days: 3 }, "")]);
        let f2 = Fake::new();
        assert_eq!(sync(&s2, &f2, now(2026, 12, 2, 8)).unwrap().created, 0);
    }

    /// The schedule runs every 15 minutes: Reminders came to the front each time (2026-12-22).
    #[test]
    fn reminders_is_left_alone_when_nothing_changed() {
        let (_t, s) = store_with(vec![], vec![ms("m_1", Some(Deadline::Date { date: d(2026, 12, 10) }))], vec![]);
        let fake = Fake::new();
        for h in 8..12 {
            sync(&s, &fake, now(2026, 12, 2, h)).unwrap();
        }
        assert!(fake.runs.borrow().is_empty() && fake.opened.borrow().is_empty(), "no reminder is set: never opened");
        s.put_reminders("p_a", &[rem("r_1", ReminderWhen::BeforeDeadline { milestone: "m_1".into(), days: 3 }, "")]).unwrap();
        for h in 8..12 {
            sync(&s, &fake, now(2026, 12, 2, h)).unwrap();
        }
        assert_eq!((fake.runs.borrow().len(), fake.opened.borrow().clone()), (2, vec!["open", "close"]), "once: list, then write");
        // the next day nothing is different either
        sync(&s, &fake, now(2026, 12, 3, 8)).unwrap();
        assert_eq!(fake.runs.borrow().len(), 2);
        // taken away: opened once more to tick it off
        s.put_reminders("p_a", &[]).unwrap();
        assert_eq!(sync(&s, &fake, now(2026, 12, 3, 9)).unwrap().completed, 1);
        assert_eq!(sync(&s, &fake, now(2026, 12, 3, 10)).unwrap(), SyncReport::default());
        assert_eq!(fake.opened.borrow().len(), 4);
    }

    #[test]
    fn done_milestone_completes_its_reminder() {
        let (_t, s) = store_with(vec![], vec![ms("m_1", Some(Deadline::Date { date: d(2026, 12, 10) })), ms("m_2", Some(Deadline::Date { date: d(2026, 12, 10) }))], vec![rem("r_1", ReminderWhen::BeforeDeadline { milestone: "m_1".into(), days: 3 }, ""), rem("r_2", ReminderWhen::BeforeDeadline { milestone: "m_2".into(), days: 3 }, "")]);
        let fake = Fake::new();
        sync(&s, &fake, now(2026, 12, 2, 8)).unwrap();
        // m_1 finished, m_2 removed
        let mut m1 = ms("m_1", Some(Deadline::Date { date: d(2026, 12, 10) }));
        m1.done_at = Some(d(2026, 12, 3));
        s.put_milestones("p_a", &[m1]).unwrap();
        let rep = sync(&s, &fake, now(2026, 12, 4, 8)).unwrap();
        assert_eq!(rep.completed, 2);
        assert!(fake.list.borrow().iter().all(|e| e.completed));
        assert_eq!(sync(&s, &fake, now(2026, 12, 4, 9)).unwrap(), SyncReport::default());
        // a reminder deleted from reminders.toml is completed too
        s.put_milestones("p_a", &[ms("m_3", Some(Deadline::Date { date: d(2026, 12, 20) }))]).unwrap();
        s.put_reminders("p_a", &[rem("r_3", ReminderWhen::BeforeDeadline { milestone: "m_3".into(), days: 1 }, "")]).unwrap();
        sync(&s, &fake, now(2026, 12, 5, 8)).unwrap();
        s.put_reminders("p_a", &[]).unwrap();
        assert_eq!(sync(&s, &fake, now(2026, 12, 5, 9)).unwrap().completed, 1);
    }

    #[test]
    fn daily_review_is_recurring() {
        let (_t, s) = store_with(vec![], vec![], vec![]);
        // before it is set: nothing
        let fake = Fake::new();
        assert_eq!(sync(&s, &fake, now(2026, 12, 2, 8)).unwrap(), SyncReport::default());
        s.put_settings(&Settings { daily_review: Some(at(21, 0)), ..Settings::default() }).unwrap();
        sync(&s, &fake, now(2026, 12, 2, 8)).unwrap();
        {
            let l = fake.list.borrow();
            assert_eq!(l.len(), 1);
            assert_eq!((l[0].name.as_str(), l[0].due), ("今天做了什麼？記到 L-Chron", Some(now(2026, 12, 2, 21))));
            assert!(l[0].body.contains("[lore-ch:_/daily-review]"));
        }
        // the author ticks it; the same day it stays done
        fake.tick(DAILY_REVIEW_MARKER);
        assert_eq!(sync(&s, &fake, now(2026, 12, 2, 22)).unwrap(), SyncReport::default());
        // next day the same item comes back, due tomorrow 21:00
        let rep = sync(&s, &fake, now(2026, 12, 3, 8)).unwrap();
        assert_eq!((rep.created, rep.updated), (0, 1));
        let l = fake.list.borrow();
        assert_eq!(l.len(), 1);
        assert!(!l[0].completed);
        assert_eq!(l[0].due, Some(now(2026, 12, 3, 21)));
        drop(l);
        // left open for a day: moved forward, not duplicated
        sync(&s, &fake, now(2026, 12, 4, 8)).unwrap();
        assert_eq!(fake.list.borrow().len(), 1);
        assert_eq!(fake.list.borrow()[0].due, Some(now(2026, 12, 4, 21)));
    }

    #[test]
    fn non_macos_skips_quietly() {
        let (_t, s) = store_with(vec![], vec![], vec![]);
        s.put_settings(&Settings { daily_review: Some(at(21, 0)), ..Settings::default() }).unwrap();
        let fake = Fake { macos: false, ..Fake::new() };
        let rep = sync(&s, &fake, now(2026, 12, 2, 8)).unwrap();
        assert!(rep.skipped);
        assert!(fake.runs.borrow().is_empty(), "no script is run");
        // the real runner is the same on this machine
        if !cfg!(target_os = "macos") {
            assert!(sync(&s, &Osascript { state: "/nonexistent".into() }, now(2026, 12, 2, 8)).unwrap().skipped);
        }
    }

    #[test]
    fn listing_parser_keeps_only_items_with_a_marker() {
        let out = format!("買牛奶{US}false{US}{US}{RS}日語{US}true{US}2026-12-02 21:00{US}lore-ch://\n[lore-ch:_/daily-review]{RS}");
        let got = parse_listing(&out);
        assert_eq!(got.len(), 1);
        assert_eq!((got[0].marker.as_str(), got[0].completed, got[0].due), ("_/daily-review", true, Some(now(2026, 12, 2, 21))));
    }
}
