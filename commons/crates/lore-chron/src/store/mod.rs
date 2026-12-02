//! P1 — the files under `private/LoreChron/` (docs/l-chron.md §5). Atomic writes (temp file +
//! rename), never overwrite a user's file by accident, deletes go to `trash/`.
//! One writer at a time per data folder: [`Store::lock`].

mod csv;
mod feedmd;
mod fsx;

use crate::types::*;
use crate::{Error, Result};
use chrono::{Datelike, NaiveDate};
use fsx::{format_err, now_secs, plain_name, read_opt, write_atomic};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::path::{Path, PathBuf};

pub struct Store {
    root: PathBuf,
}

/// Held while writing; dropped = released. Other processes (the CLI) wait or give up.
pub struct WriteLock {
    path: PathBuf,
}

impl Drop for WriteLock {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

const LOCK_STALE_SECS: u64 = 60;

#[derive(Serialize, Deserialize, Default)]
struct SeriesFile {
    #[serde(default)]
    series: Vec<SeriesDef>,
}
#[derive(Serialize, Deserialize, Default)]
struct SourcesFile {
    #[serde(default)]
    source: Vec<SourceDef>,
}
#[derive(Serialize, Deserialize, Default)]
struct RemindersFile {
    #[serde(default)]
    reminder: Vec<Reminder>,
}
#[derive(Deserialize)]
struct StarterToml {
    id: String,
    title: String,
    #[serde(default)]
    blurb: String,
}

/// chrono cannot read TOML's native date/time values (`created = 2026-12-02`, which authors
/// write by hand): turn them into strings first.
fn datetimes_to_strings(v: &mut toml::Value) {
    match v {
        toml::Value::Datetime(d) => *v = toml::Value::String(d.to_string()),
        toml::Value::Array(a) => a.iter_mut().for_each(datetimes_to_strings),
        toml::Value::Table(t) => t.iter_mut().for_each(|(_, x)| datetimes_to_strings(x)),
        _ => {}
    }
}

fn read_toml<T: DeserializeOwned>(path: &Path) -> Result<Option<T>> {
    let Some(s) = read_opt(path)? else { return Ok(None) };
    let mut v: toml::Value = toml::from_str(&s).map_err(|e| format_err(path, e))?;
    datetimes_to_strings(&mut v);
    v.try_into().map(Some).map_err(|e| format_err(path, e))
}
fn write_toml<T: Serialize>(path: &Path, v: &T) -> Result<()> {
    let s = toml::to_string_pretty(v).map_err(|e| format_err(path, e))?;
    write_atomic(path, s.as_bytes())
}
fn read_json<T: DeserializeOwned>(path: &Path) -> Result<Option<T>> {
    match read_opt(path)? {
        None => Ok(None),
        Some(s) => serde_json::from_str(&s).map(Some).map_err(|e| format_err(path, e)),
    }
}
fn write_json<T: Serialize>(path: &Path, v: &T) -> Result<()> {
    let mut s = serde_json::to_string_pretty(v).map_err(|e| format_err(path, e))?;
    s.push('\n');
    write_atomic(path, s.as_bytes())
}

fn parse_date(path: &Path, s: &str) -> Result<NaiveDate> {
    NaiveDate::parse_from_str(s.trim(), "%Y-%m-%d").map_err(|e| format_err(path, format!("日期「{s}」：{e}")))
}

/// Iterate `(year, month)` from the month of `from` to the month of `to`.
fn months(from: NaiveDate, to: NaiveDate) -> Vec<(i32, u32)> {
    let mut out = Vec::new();
    let (mut y, mut m) = (from.year(), from.month());
    while (y, m) <= (to.year(), to.month()) {
        out.push((y, m));
        if m == 12 {
            y += 1;
            m = 1;
        } else {
            m += 1;
        }
    }
    out
}

fn entry_order(a: &Entry, b: &Entry) -> std::cmp::Ordering {
    (a.date, a.time, &a.id).cmp(&(b.date, b.time, &b.id))
}

fn read_month_file(path: &Path) -> Result<Vec<Entry>> {
    let Some(text) = read_opt(path)? else { return Ok(vec![]) };
    let mut out = Vec::new();
    for (i, line) in text.lines().enumerate() {
        if line.trim().is_empty() {
            continue;
        }
        out.push(serde_json::from_str::<Entry>(line).map_err(|e| format_err(path, format!("第 {} 行：{e}", i + 1)))?);
    }
    Ok(out)
}

fn write_month_file(path: &Path, list: &mut Vec<Entry>) -> Result<()> {
    if list.is_empty() {
        match std::fs::remove_file(path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
            _ => return Ok(()),
        }
    }
    list.sort_by(entry_order);
    let mut s = String::new();
    for e in list.iter() {
        s.push_str(&serde_json::to_string(e).map_err(|e| format_err(path, e))?);
        s.push('\n');
    }
    write_atomic(path, s.as_bytes())
}

fn value_to_cell(v: &Value) -> Result<String> {
    match v {
        Value::Number(n) => {
            if !n.is_finite() {
                return Err(Error::Invalid("數值必須是有限的數字".into()));
            }
            Ok(n.to_string())
        }
        Value::Names(names) => {
            if let Some(bad) = names.iter().find(|n| n.contains(';')) {
                return Err(Error::Invalid(format!("名稱不可含「;」：{bad}")));
            }
            Ok(names.join(";"))
        }
    }
}
fn cell_to_value(s: &str) -> Value {
    match s.trim().parse::<f64>() {
        Ok(n) if n.is_finite() => Value::Number(n),
        _ if s.is_empty() => Value::Names(vec![]),
        _ => Value::Names(s.split(';').map(str::to_string).collect()),
    }
}

impl Store {
    /// Open the data folder (created if missing, with `projects/`, `inbox/`, `pending/`, `trash/`).
    pub fn open(root: &Path) -> Result<Store> {
        for d in ["projects", "inbox", "pending", "trash"] {
            std::fs::create_dir_all(root.join(d))?;
        }
        Ok(Store { root: root.to_path_buf() })
    }
    pub fn root(&self) -> &Path {
        &self.root
    }
    /// Take the write lock (`.lock` in the root); waits at most `wait_ms`. A lock older than
    /// 60 s is taken over (its owner crashed).
    pub fn lock(&self, wait_ms: u64) -> Result<WriteLock> {
        use std::io::Write;
        let path = self.root.join(".lock");
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(wait_ms);
        loop {
            match std::fs::OpenOptions::new().write(true).create_new(true).open(&path) {
                Ok(mut f) => {
                    let _ = write!(f, "{} {}", std::process::id(), now_secs());
                    return Ok(WriteLock { path });
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                    if Self::lock_is_stale(&path) {
                        let _ = std::fs::remove_file(&path);
                        continue;
                    }
                }
                Err(e) => return Err(e.into()),
            }
            if std::time::Instant::now() >= deadline {
                return Err(Error::Io(std::io::Error::new(std::io::ErrorKind::WouldBlock, "資料夾正被另一個程式寫入，請稍後再試")));
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
    }
    fn lock_is_stale(path: &Path) -> bool {
        let stamp = std::fs::read_to_string(path)
            .ok()
            .and_then(|s| s.split_whitespace().nth(1).and_then(|t| t.parse::<u64>().ok()));
        let stamp = stamp.or_else(|| {
            std::fs::metadata(path).ok()?.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok().map(|d| d.as_secs())
        });
        match stamp {
            Some(t) => now_secs().saturating_sub(t) > LOCK_STALE_SECS,
            None => false,
        }
    }

    // ── path helpers ──
    fn pdir(&self, pid: &str) -> Result<PathBuf> {
        Ok(self.root.join("projects").join(plain_name("專案", pid)?))
    }
    fn month_path(&self, pid: &str, y: i32, m: u32) -> Result<PathBuf> {
        Ok(self.pdir(pid)?.join("entries").join(format!("{y:04}")).join(format!("{m:02}.jsonl")))
    }
    fn series_path(&self, pid: &str, sid: &str) -> Result<PathBuf> {
        Ok(self.pdir(pid)?.join("series").join(format!("{}.csv", plain_name("數值", sid)?)))
    }
    fn layout_dir(&self, pid: &str, lid: &str) -> Result<PathBuf> {
        Ok(self.pdir(pid)?.join("layouts").join(plain_name("版面", lid)?))
    }

    // settings
    pub fn settings(&self) -> Result<Settings> {
        Ok(read_toml(&self.root.join("chron.toml"))?.unwrap_or_default())
    }
    pub fn put_settings(&self, s: &Settings) -> Result<()> {
        write_toml(&self.root.join("chron.toml"), s)
    }

    // projects
    pub fn projects(&self) -> Result<Vec<Project>> {
        let mut out = Vec::new();
        let dir = self.root.join("projects");
        let Ok(rd) = std::fs::read_dir(&dir) else { return Ok(out) };
        for e in rd {
            let p = e?.path().join("project.toml");
            if let Some(proj) = read_toml::<Project>(&p)? {
                out.push(proj);
            }
        }
        out.sort_by(|a, b| (a.order, a.created, &a.id).cmp(&(b.order, b.created, &b.id)));
        Ok(out)
    }
    pub fn project(&self, pid: &str) -> Result<Project> {
        read_toml(&self.pdir(pid)?.join("project.toml"))?.ok_or_else(|| Error::NotFound(format!("專案 {pid}")))
    }
    pub fn put_project(&self, p: &Project) -> Result<()> {
        write_toml(&self.pdir(&p.id)?.join("project.toml"), p)
    }
    /// Move the whole project folder to `trash/<pid>-<stamp>/`.
    pub fn trash_project(&self, pid: &str) -> Result<()> {
        let dir = self.pdir(pid)?;
        if !dir.is_dir() {
            return Err(Error::NotFound(format!("專案 {pid}")));
        }
        let trash = self.root.join("trash");
        std::fs::create_dir_all(&trash)?;
        let mut dest = trash.join(format!("{pid}-{}", now_secs()));
        let mut n = 1;
        while dest.exists() {
            dest = trash.join(format!("{pid}-{}-{n}", now_secs()));
            n += 1;
        }
        std::fs::rename(&dir, &dest)?;
        Ok(())
    }

    // entries (month files)
    /// Entries with `from <= date <= to`, reading only the month files in range, sorted by
    /// date, time, id.
    pub fn entries(&self, pid: &str, from: NaiveDate, to: NaiveDate) -> Result<Vec<Entry>> {
        let mut out = Vec::new();
        for (y, m) in months(from, to) {
            out.extend(read_month_file(&self.month_path(pid, y, m)?)?.into_iter().filter(|e| e.date >= from && e.date <= to));
        }
        out.sort_by(entry_order);
        Ok(out)
    }
    pub fn entry(&self, pid: &str, eid: &str) -> Result<Entry> {
        plain_name("紀錄", eid)?;
        let mut files = self.entry_files(pid)?;
        files.reverse(); // newest month first
        for (path, _, _) in files {
            if read_opt(&path)?.is_some_and(|t| t.contains(eid))
                && let Some(e) = read_month_file(&path)?.into_iter().find(|e| e.id == eid)
            {
                return Ok(e);
            }
        }
        Err(Error::NotFound(format!("紀錄 {eid}")))
    }
    /// Remove `eid` from whichever month file holds it (other than `except`); returns it.
    fn take_entry(&self, pid: &str, eid: &str, except: Option<&Path>) -> Result<Option<Entry>> {
        for (path, _, _) in self.entry_files(pid)? {
            if Some(path.as_path()) == except {
                continue;
            }
            if read_opt(&path)?.is_some_and(|t| t.contains(eid)) {
                let mut list = read_month_file(&path)?;
                if let Some(i) = list.iter().position(|e| e.id == eid) {
                    let e = list.remove(i);
                    write_month_file(&path, &mut list)?;
                    return Ok(Some(e));
                }
            }
        }
        Ok(None)
    }
    /// Insert or replace (by id); moves it between month files when its date changed.
    pub fn put_entry(&self, pid: &str, e: &Entry) -> Result<()> {
        plain_name("紀錄", &e.id)?;
        let target = self.month_path(pid, e.date.year(), e.date.month())?;
        let mut list = read_month_file(&target)?;
        // Write the new place first, then drop the old one: a crash leaves a duplicate, not a loss.
        match list.iter().position(|x| x.id == e.id) {
            Some(i) => list[i] = e.clone(),
            None => list.push(e.clone()),
        }
        write_month_file(&target, &mut list)?;
        self.take_entry(pid, &e.id, Some(&target))?;
        Ok(())
    }
    /// Removed lines are appended to `trash/entries.jsonl` with the project id.
    pub fn delete_entry(&self, pid: &str, eid: &str) -> Result<()> {
        use std::io::Write;
        plain_name("紀錄", eid)?;
        let e = self.take_entry(pid, eid, None)?.ok_or_else(|| Error::NotFound(format!("紀錄 {eid}")))?;
        let mut v = serde_json::to_value(&e).map_err(|x| Error::Invalid(x.to_string()))?;
        if let Some(o) = v.as_object_mut() {
            o.insert("project".into(), serde_json::Value::String(pid.to_string()));
        }
        let trash = self.root.join("trash");
        std::fs::create_dir_all(&trash)?;
        let mut f = std::fs::OpenOptions::new().create(true).append(true).open(trash.join("entries.jsonl"))?;
        writeln!(f, "{v}")?;
        Ok(())
    }
    /// `(month file path, modified time, size)` of every month file: what the index compares.
    pub fn entry_files(&self, pid: &str) -> Result<Vec<(PathBuf, std::time::SystemTime, u64)>> {
        let base = self.pdir(pid)?.join("entries");
        let mut out = Vec::new();
        let Ok(years) = std::fs::read_dir(&base) else { return Ok(out) };
        for y in years {
            let y = y?.path();
            if !y.is_dir() {
                continue;
            }
            for f in std::fs::read_dir(&y)? {
                let p = f?.path();
                if p.extension().is_some_and(|x| x == "jsonl") {
                    let md = std::fs::metadata(&p)?;
                    out.push((p, md.modified()?, md.len()));
                }
            }
        }
        out.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(out)
    }

    // series
    pub fn series_defs(&self, pid: &str) -> Result<Vec<SeriesDef>> {
        Ok(read_toml::<SeriesFile>(&self.pdir(pid)?.join("series.toml"))?.unwrap_or_default().series)
    }
    pub fn put_series_defs(&self, pid: &str, defs: &[SeriesDef]) -> Result<()> {
        write_toml(&self.pdir(pid)?.join("series.toml"), &SeriesFile { series: defs.to_vec() })
    }
    fn read_points(&self, pid: &str, sid: &str) -> Result<Vec<Point>> {
        let path = self.series_path(pid, sid)?;
        let Some(text) = read_opt(&path)? else { return Ok(vec![]) };
        let mut out = Vec::new();
        for (i, r) in csv::parse(&text).into_iter().enumerate() {
            if i == 0 && r.first().is_some_and(|c| c == "date") {
                continue;
            }
            if r.len() < 2 {
                return Err(format_err(&path, format!("第 {} 列欄位不足", i + 1)));
            }
            out.push(Point { date: parse_date(&path, &r[0])?, value: cell_to_value(&r[1]), note: r.get(2).cloned().unwrap_or_default() });
        }
        Ok(out)
    }
    pub fn points(&self, pid: &str, sid: &str, from: NaiveDate, to: NaiveDate) -> Result<Vec<Point>> {
        Ok(self.read_points(pid, sid)?.into_iter().filter(|p| p.date >= from && p.date <= to).collect())
    }
    /// Append (kept sorted by date; several points on one day are allowed).
    pub fn add_point(&self, pid: &str, sid: &str, p: &Point) -> Result<()> {
        let path = self.series_path(pid, sid)?;
        value_to_cell(&p.value)?; // refuse bad values before touching the file
        let mut pts = self.read_points(pid, sid)?;
        let at = pts.iter().rposition(|x| x.date <= p.date).map(|i| i + 1).unwrap_or(0);
        pts.insert(at, p.clone());
        let mut s = String::from("date,value,note\n");
        for x in &pts {
            let c = value_to_cell(&x.value)?;
            s.push_str(&csv::line(&[&x.date.format("%Y-%m-%d").to_string(), &c, &x.note]));
            s.push('\n');
        }
        write_atomic(&path, s.as_bytes())
    }

    // milestones
    pub fn milestones(&self, pid: &str) -> Result<Vec<Milestone>> {
        Ok(read_json(&self.pdir(pid)?.join("milestones.json"))?.unwrap_or_default())
    }
    /// Replace the whole list; refuses a cycle in `parent` or an unknown parent.
    pub fn put_milestones(&self, pid: &str, ms: &[Milestone]) -> Result<()> {
        let ids: std::collections::HashMap<&str, Option<&str>> = ms.iter().map(|m| (m.id.as_str(), m.parent.as_deref())).collect();
        if ids.len() != ms.len() {
            return Err(Error::Invalid("里程碑 id 重複".into()));
        }
        for m in ms {
            if let Some(p) = &m.parent
                && !ids.contains_key(p.as_str())
            {
                return Err(Error::Invalid(format!("里程碑「{}」的上層 {p} 不存在", m.title)));
            }
        }
        for m in ms {
            let mut cur = m.parent.as_deref();
            let mut steps = 0;
            while let Some(c) = cur {
                if c == m.id || steps > ms.len() {
                    return Err(Error::Invalid(format!("里程碑「{}」的上下層形成循環", m.title)));
                }
                cur = ids.get(c).copied().flatten();
                steps += 1;
            }
        }
        write_json(&self.pdir(pid)?.join("milestones.json"), &ms)
    }
    fn progress_path(&self, pid: &str, year: i32) -> Result<PathBuf> {
        Ok(self.pdir(pid)?.join("progress").join(format!("{year:04}.csv")))
    }
    fn read_progress(&self, pid: &str, year: i32) -> Result<Vec<(NaiveDate, String, f64)>> {
        let path = self.progress_path(pid, year)?;
        let Some(text) = read_opt(&path)? else { return Ok(vec![]) };
        let mut out = Vec::new();
        for (i, r) in csv::parse(&text).into_iter().enumerate() {
            if i == 0 && r.first().is_some_and(|c| c == "date") {
                continue;
            }
            if r.len() < 3 {
                return Err(format_err(&path, format!("第 {} 列欄位不足", i + 1)));
            }
            let pct = r[2].trim().parse::<f64>().map_err(|e| format_err(&path, format!("第 {} 列：{e}", i + 1)))?;
            out.push((parse_date(&path, &r[0])?, r[1].clone(), pct));
        }
        Ok(out)
    }
    /// Append `date,milestone,pct` rows to `progress/<YYYY>.csv` (one row per milestone per day;
    /// a second snapshot on the same day replaces the first).
    pub fn snapshot_progress(&self, pid: &str, date: NaiveDate, values: &[(String, f64)]) -> Result<()> {
        if values.iter().any(|(_, v)| !v.is_finite()) {
            return Err(Error::Invalid("百分比必須是有限的數字".into()));
        }
        let mut rows = self.read_progress(pid, date.year())?;
        rows.retain(|r| r.0 != date);
        let at = rows.iter().rposition(|r| r.0 < date).map(|i| i + 1).unwrap_or(0);
        rows.splice(at..at, values.iter().map(|(m, v)| (date, m.clone(), *v)));
        let mut s = String::from("date,milestone,pct\n");
        for (d, m, v) in &rows {
            s.push_str(&csv::line(&[&d.format("%Y-%m-%d").to_string(), m, &v.to_string()]));
            s.push('\n');
        }
        write_atomic(&self.progress_path(pid, date.year())?, s.as_bytes())
    }
    pub fn progress_history(&self, pid: &str, mid: &str, from: NaiveDate, to: NaiveDate) -> Result<Vec<(NaiveDate, f64)>> {
        let mut out = Vec::new();
        for y in from.year()..=to.year() {
            out.extend(self.read_progress(pid, y)?.into_iter().filter(|(d, m, _)| m == mid && *d >= from && *d <= to).map(|(d, _, v)| (d, v)));
        }
        out.sort_by_key(|x| x.0);
        Ok(out)
    }

    // feed
    fn feed_path(&self, pid: &str, folder: &str, y: i32, m: u32) -> Result<PathBuf> {
        Ok(self.pdir(pid)?.join("feed").join(plain_name("資料夾", folder)?).join(format!("{y:04}-{m:02}.md")))
    }
    /// Append under the item's day heading in `feed/<folder>/<YYYY>-<MM>.md`. `folder` must be a
    /// plain name (no `/`, no `..`).
    pub fn feed_append(&self, pid: &str, folder: &str, items: &[FeedItem]) -> Result<()> {
        plain_name("資料夾", folder)?;
        let mut by_month: std::collections::BTreeMap<(i32, u32), Vec<FeedItem>> = Default::default();
        for it in items {
            by_month.entry((it.date.year(), it.date.month())).or_default().push(it.clone());
        }
        for ((y, m), group) in by_month {
            let path = self.feed_path(pid, folder, y, m)?;
            let text = read_opt(&path)?;
            write_atomic(&path, feedmd::insert(text.as_deref(), folder, y, m, &group).as_bytes())?;
        }
        Ok(())
    }
    pub fn feed(&self, pid: &str, folder: &str, year: i32, month: u32) -> Result<Vec<FeedItem>> {
        Ok(read_opt(&self.feed_path(pid, folder, year, month)?)?.map(|t| feedmd::parse(&t)).unwrap_or_default())
    }
    /// Folder names with their months (`YYYY-MM`), newest first.
    pub fn feed_folders(&self, pid: &str) -> Result<Vec<(String, Vec<String>)>> {
        let base = self.pdir(pid)?.join("feed");
        let mut out = Vec::new();
        let Ok(rd) = std::fs::read_dir(&base) else { return Ok(out) };
        for d in rd {
            let d = d?.path();
            if !d.is_dir() {
                continue;
            }
            let mut ms: Vec<String> = std::fs::read_dir(&d)?
                .filter_map(|f| f.ok())
                .filter_map(|f| f.path().file_name()?.to_str()?.strip_suffix(".md").map(String::from))
                .collect();
            ms.sort_by(|a, b| b.cmp(a));
            out.push((d.file_name().unwrap_or_default().to_string_lossy().into_owned(), ms));
        }
        out.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(out)
    }

    // digests
    fn digest_path(&self, pid: &str, period: &DigestPeriod) -> Result<PathBuf> {
        let (year, name) = match period {
            DigestPeriod::Day { date } => (date.year(), date.format("%Y-%m-%d").to_string()),
            DigestPeriod::Week { year, week } => (*year, format!("{year:04}-W{week:02}")),
            DigestPeriod::Month { year, month } => (*year, format!("{year:04}-{month:02}")),
        };
        Ok(self.pdir(pid)?.join("digests").join(format!("{year:04}")).join(format!("{name}.md")))
    }
    pub fn digest(&self, pid: &str, period: &DigestPeriod) -> Result<Option<Digest>> {
        let Some(text) = read_opt(&self.digest_path(pid, period)?)? else { return Ok(None) };
        let (first, rest) = text.split_once('\n').unwrap_or((text.as_str(), ""));
        let inputs = first.trim().strip_prefix("<!-- inputs:").and_then(|s| s.strip_suffix("-->")).map(|s| s.trim().to_string());
        Ok(Some(match inputs {
            Some(inputs) => Digest { period: period.clone(), text: rest.to_string(), inputs },
            None => Digest { period: period.clone(), text, inputs: String::new() },
        }))
    }
    pub fn put_digest(&self, pid: &str, d: &Digest) -> Result<()> {
        if d.inputs.contains("-->") || d.inputs.contains('\n') {
            return Err(Error::Invalid("摘要的來源雜湊不可含換行或「-->」".into()));
        }
        write_atomic(&self.digest_path(pid, &d.period)?, format!("<!-- inputs: {} -->\n{}", d.inputs, d.text).as_bytes())
    }

    // sources, reminders
    pub fn sources(&self, pid: &str) -> Result<Vec<SourceDef>> {
        Ok(read_toml::<SourcesFile>(&self.pdir(pid)?.join("sources.toml"))?.unwrap_or_default().source)
    }
    pub fn put_sources(&self, pid: &str, s: &[SourceDef]) -> Result<()> {
        write_toml(&self.pdir(pid)?.join("sources.toml"), &SourcesFile { source: s.to_vec() })
    }
    pub fn reminders(&self, pid: &str) -> Result<Vec<Reminder>> {
        Ok(read_toml::<RemindersFile>(&self.pdir(pid)?.join("reminders.toml"))?.unwrap_or_default().reminder)
    }
    pub fn put_reminders(&self, pid: &str, r: &[Reminder]) -> Result<()> {
        write_toml(&self.pdir(pid)?.join("reminders.toml"), &RemindersFile { reminder: r.to_vec() })
    }

    // layouts
    pub fn layouts(&self, pid: &str) -> Result<Vec<LayoutMeta>> {
        let mut out = Vec::new();
        let Ok(rd) = std::fs::read_dir(self.pdir(pid)?.join("layouts")) else { return Ok(out) };
        for d in rd {
            // A broken layout folder must not hide the others.
            if let Ok(Some(m)) = read_json::<LayoutMeta>(&d?.path().join("meta.json")) {
                out.push(m);
            }
        }
        out.sort_by(|a, b| (a.round, &a.created, &a.id).cmp(&(b.round, &b.created, &b.id)));
        Ok(out)
    }
    pub fn layout_spec(&self, pid: &str, lid: &str) -> Result<Spec> {
        read_json(&self.layout_dir(pid, lid)?.join("spec.json"))?.ok_or_else(|| Error::NotFound(format!("版面 {lid}")))
    }
    pub fn layout_anchors(&self, pid: &str, lid: &str) -> Result<Vec<HeroAnchor>> {
        Ok(read_json(&self.layout_dir(pid, lid)?.join("anchors.json"))?.unwrap_or_default())
    }
    /// The hero picture file, if the layout has one (`hero.png` or `hero.svg`).
    pub fn layout_hero(&self, pid: &str, lid: &str) -> Result<Option<PathBuf>> {
        let dir = self.layout_dir(pid, lid)?;
        Ok(["hero.png", "hero.svg"].iter().map(|n| dir.join(n)).find(|p| p.is_file()))
    }
    /// Write a layout folder: meta, spec, anchors, and the hero bytes (`png`/`svg`) if any.
    pub fn put_layout(&self, pid: &str, meta: &LayoutMeta, spec: &Spec, anchors: &[HeroAnchor], hero: Option<(&str, &[u8])>) -> Result<()> {
        let dir = self.layout_dir(pid, &meta.id)?;
        if let Some((ext, _)) = hero
            && ext != "png"
            && ext != "svg"
        {
            return Err(Error::Invalid(format!("主視覺格式只收 png 或 svg，不是 {ext}")));
        }
        std::fs::create_dir_all(&dir)?;
        if let Some((ext, bytes)) = hero {
            write_atomic(&dir.join(format!("hero.{ext}")), bytes)?;
            let other = if ext == "png" { "hero.svg" } else { "hero.png" };
            let _ = std::fs::remove_file(dir.join(other));
        }
        write_json(&dir.join("spec.json"), spec)?;
        write_json(&dir.join("anchors.json"), &anchors)?;
        write_json(&dir.join("meta.json"), meta)
    }
    pub fn put_layout_anchors(&self, pid: &str, lid: &str, anchors: &[HeroAnchor]) -> Result<()> {
        let dir = self.layout_dir(pid, lid)?;
        if !dir.is_dir() {
            return Err(Error::NotFound(format!("版面 {lid}")));
        }
        write_json(&dir.join("anchors.json"), &anchors)
    }

    // inbox & pending previews
    fn read_dir_json<T: DeserializeOwned>(dir: PathBuf, key: impl Fn(&T) -> String) -> Result<Vec<T>> {
        let mut out: Vec<T> = Vec::new();
        let Ok(rd) = std::fs::read_dir(dir) else { return Ok(vec![]) };
        for f in rd {
            let p = f?.path();
            if p.extension().is_some_and(|x| x == "json")
                && let Ok(Some(v)) = read_json::<T>(&p)
            {
                out.push(v);
            }
        }
        out.sort_by_key(|v| key(v));
        Ok(out)
    }
    pub fn inbox(&self) -> Result<Vec<InboxItem>> {
        Self::read_dir_json(self.root.join("inbox"), |i: &InboxItem| i.id.clone())
    }
    fn remove_if_exists(path: &Path) -> Result<()> {
        match std::fs::remove_file(path) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        }
    }
    /// Remove an inbox file once it became a preview.
    pub fn take_inbox(&self, id: &str) -> Result<()> {
        Self::remove_if_exists(&self.root.join("inbox").join(format!("{}.json", plain_name("收件匣", id)?)))
    }
    pub fn pending(&self) -> Result<Vec<Preview>> {
        Self::read_dir_json(self.root.join("pending"), |p: &Preview| p.id.clone())
    }
    pub fn put_pending(&self, p: &Preview) -> Result<()> {
        write_json(&self.root.join("pending").join(format!("{}.json", plain_name("預覽", &p.id)?)), p)
    }
    pub fn drop_pending(&self, id: &str) -> Result<()> {
        Self::remove_if_exists(&self.root.join("pending").join(format!("{}.json", plain_name("預覽", id)?)))
    }

    // starters (private first, then private-example; read only)
    /// `(id, project draft, layouts)` of every starter under `starters/`.
    pub fn starters(dirs: &[PathBuf]) -> Result<Vec<Starter>> {
        let mut out: Vec<Starter> = Vec::new();
        for d in dirs {
            let Ok(rd) = std::fs::read_dir(d.join("starters")) else { continue };
            let mut found = Vec::new();
            for e in rd {
                let dir = e?.path();
                if let Ok(Some(t)) = read_toml::<StarterToml>(&dir.join("starter.toml")) {
                    found.push(Starter { id: t.id, title: t.title, blurb: t.blurb, dir });
                }
            }
            found.sort_by(|a, b| a.id.cmp(&b.id));
            for s in found {
                if !out.iter().any(|x| x.id == s.id) {
                    out.push(s);
                }
            }
        }
        Ok(out)
    }
}

/// A starter project folder: `starters/<id>/{starter.toml, milestones.json, series.toml,
/// sources.toml, layouts/<lid>/…}` with synthetic sample entries.
#[derive(Clone, Debug)]
pub struct Starter {
    pub id: String,
    pub title: String,
    pub blurb: String,
    pub dir: PathBuf,
}

#[cfg(test)]
mod tests;
