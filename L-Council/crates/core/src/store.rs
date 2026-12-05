//! Package B1: the files of docs/l-council.md §4 under `private/LoreCouncil/meetings/`.
//!
//! Frozen: the name [`FileStore`], [`FileStore::open`], and `impl crate::Store for FileStore`
//! (the trait says what every method does). Tests use temp dirs only.
//!
//! Under `<root>/meetings/<id>/`: `meeting.toml`, `log.jsonl`, `seats/<seat>/buffer.jsonl`,
//! `seats/<seat>/briefs.jsonl`, `queries.jsonl`, `minutes.json`, `parked.json`, `proposals.json`,
//! `view.json`. Lines are only ever appended
//! (one write per line); whole files are written through a temporary file and a rename. A line that
//! does not parse is skipped when reading and remembered for [`Store::warnings`]; it is never
//! thrown away from the file.

use crate::text::{now, valid_id};
use crate::types::*;
use crate::{Error, Result, Store};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};

const MEETING: &str = "meeting.toml";
const LOG: &str = "log.jsonl";
const QUERIES: &str = "queries.jsonl";
const MINUTES: &str = "minutes.json";
const PARKED: &str = "parked.json";
const PROPOSALS: &str = "proposals.json";
const VIEW: &str = "view.json";

/// [`crate::Store`] on disk. `root` is the folder that holds `meetings/` (it need not exist yet).
pub struct FileStore {
    root: PathBuf,
    /// Every call holds this for its whole length: two threads never get the same `seq`, never
    /// read a half-written line, and never lose each other's read-modify-write.
    state: Mutex<State>,
}

#[derive(Default)]
struct State {
    /// The last `seq` given out, per meeting. Read from the files the first time a meeting is
    /// written to, and never lower afterwards in this process.
    seq: HashMap<String, u64>,
    /// What was skipped, per meeting and per file, as of the last time that file was read.
    skipped: HashMap<String, BTreeMap<String, Vec<String>>>,
}

impl State {
    /// Replace what is remembered about one file (nothing = the file read cleanly).
    fn skipped(&mut self, id: &str, file: &str, lines: Vec<String>) {
        let files = self.skipped.entry(id.to_string()).or_default();
        if lines.is_empty() {
            files.remove(file);
        } else {
            files.insert(file.to_string(), lines);
        }
    }
}

impl FileStore {
    pub fn open(root: impl Into<PathBuf>) -> FileStore {
        FileStore { root: root.into(), state: Mutex::new(State::default()) }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The folder of a meeting; `Invalid` when the id could not be a folder name.
    fn dir(&self, id: &str) -> Result<PathBuf> {
        if !valid_id(id) {
            return Err(Error::Invalid(format!("會議的 id 不能用：{id}（只能用小寫英文字母、數字和 -）")));
        }
        Ok(self.root.join("meetings").join(id))
    }

    /// The folder of a meeting that exists (its `meeting.toml` is there), else `NotFound`.
    fn known(&self, id: &str) -> Result<PathBuf> {
        let dir = self.dir(id)?;
        if !dir.join(MEETING).is_file() {
            return Err(Error::NotFound(format!("會議 {id}")));
        }
        Ok(dir)
    }

    /// `seats/<seat>/buffer.jsonl` of a meeting folder, relative to it.
    fn buffer_file(seat: &str) -> Result<String> {
        if !valid_id(seat) {
            return Err(Error::Invalid(format!("座位的 id 不能用：{seat}（只能用小寫英文字母、數字和 -）")));
        }
        Ok(format!("seats/{seat}/buffer.jsonl"))
    }

    /// `seats/<seat>/briefs.jsonl` of a meeting folder, relative to it.
    fn briefs_file(seat: &str) -> Result<String> {
        Ok(Self::buffer_file(seat)?.replace("buffer.jsonl", "briefs.jsonl"))
    }
}

// ── reading and writing one file ───────────────────────

/// Only the counter of a line; lenient on purpose so a line that is damaged elsewhere still
/// counts and its number is never given out again.
#[derive(Deserialize)]
struct SeqOnly {
    #[serde(default)]
    seq: u64,
}

/// The highest `seq` found in the log and in every seat's buffer of a meeting folder.
fn highest_seq(dir: &Path) -> Result<u64> {
    let mut files = vec![dir.join(LOG)];
    match std::fs::read_dir(dir.join("seats")) {
        Ok(rd) => {
            for e in rd {
                let e = e?;
                if e.file_type()?.is_dir() {
                    files.push(e.path().join("buffer.jsonl"));
                }
            }
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    let mut top = 0;
    for f in files {
        let bytes = match std::fs::read(&f) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => continue,
            Err(e) => return Err(e.into()),
        };
        for line in bytes.split(|b| *b == b'\n') {
            if let Ok(SeqOnly { seq }) = serde_json::from_slice(line) {
                top = top.max(seq);
            }
        }
    }
    Ok(top)
}

/// The number the next utterance or buffer part gets.
fn next_seq(st: &State, id: &str, dir: &Path) -> Result<u64> {
    Ok(1 + match st.seq.get(id) {
        Some(n) => *n,
        None => highest_seq(dir)?,
    })
}

fn json_line(v: &impl Serialize) -> Result<String> {
    serde_json::to_string(v).map_err(|e| Error::Io(std::io::Error::other(e)))
}

/// Add one line to the end of a file (made, with its folder, when missing). A last line that was
/// cut off (no line break) is ended first, so the new line is never glued to it. One `write`.
fn append_line(path: &Path, line: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut f = std::fs::OpenOptions::new().read(true).append(true).create(true).open(path)?;
    let mut text = String::with_capacity(line.len() + 2);
    if f.metadata()?.len() > 0 {
        f.seek(SeekFrom::End(-1))?;
        let mut last = [0u8; 1];
        f.read_exact(&mut last)?;
        if last[0] != b'\n' {
            text.push('\n');
        }
    }
    text.push_str(line);
    text.push('\n');
    f.write_all(text.as_bytes())?;
    f.flush()
}

/// The whole file as lines of a given kind. A line that does not parse (also a cut-off last one) is
/// left out and remembered; a blank line is nothing; a missing file is an empty list.
fn read_lines<T: DeserializeOwned>(st: &mut State, id: &str, dir: &Path, file: &str) -> Result<Vec<T>> {
    let bytes = match std::fs::read(dir.join(file)) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            st.skipped(id, file, Vec::new());
            return Ok(Vec::new());
        }
        Err(e) => return Err(e.into()),
    };
    let (mut out, mut bad) = (Vec::new(), Vec::new());
    for (i, raw) in bytes.split(|b| *b == b'\n').enumerate() {
        let Ok(line) = std::str::from_utf8(raw) else {
            bad.push(format!("{file} 第 {} 行讀不懂，已略過。", i + 1));
            continue;
        };
        if line.trim().is_empty() {
            continue;
        }
        match serde_json::from_str::<T>(line) {
            Ok(v) => out.push(v),
            Err(_) => bad.push(format!("{file} 第 {} 行讀不懂，已略過。", i + 1)),
        }
    }
    st.skipped(id, file, bad);
    Ok(out)
}

/// A small whole file. Missing = the default. One that does not parse is read as the default
/// too, and remembered (the next write replaces it).
fn read_json<T: DeserializeOwned + Default>(st: &mut State, id: &str, dir: &Path, file: &str) -> Result<T> {
    let bytes = match std::fs::read(dir.join(file)) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            st.skipped(id, file, Vec::new());
            return Ok(T::default());
        }
        Err(e) => return Err(e.into()),
    };
    match serde_json::from_slice(&bytes) {
        Ok(v) => {
            st.skipped(id, file, Vec::new());
            Ok(v)
        }
        Err(e) => {
            st.skipped(id, file, vec![format!("{file} 第 {} 行讀不懂，先當作沒有內容。", e.line())]);
            Ok(T::default())
        }
    }
}

/// `meeting.toml`. Broken: remembered, and the meeting cannot be opened (`Error::Format`).
fn read_meeting(st: &mut State, id: &str, dir: &Path) -> Result<Meeting> {
    let path = dir.join(MEETING);
    let bytes = match std::fs::read(&path) {
        Ok(b) => b,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Err(Error::NotFound(format!("會議 {id}"))),
        Err(e) => return Err(e.into()),
    };
    let parsed = std::str::from_utf8(&bytes).map_err(|e| (1, e.to_string())).and_then(|text| {
        toml::from_str::<Meeting>(text).map_err(|e| {
            let at = e.span().map_or(0, |s| s.start.min(text.len()));
            (text.as_bytes()[..at].iter().filter(|b| **b == b'\n').count() + 1, e.message().to_string())
        })
    });
    match parsed {
        Ok(m) => {
            st.skipped(id, MEETING, Vec::new());
            Ok(m)
        }
        Err((line, why)) => {
            st.skipped(id, MEETING, vec![format!("{MEETING} 第 {line} 行讀不懂，這場會議打不開。")]);
            Err(Error::Format { file: MEETING.into(), line, why })
        }
    }
}

// ── the Store ──────────────────────────────────────────

impl Store for FileStore {
    fn create(&self, m: &Meeting) -> Result<()> {
        let mut st = self.lock();
        let dir = self.dir(&m.id)?;
        if dir.join(MEETING).exists() {
            return Err(Error::Conflict(format!("已經有這場會議：{}", m.id)));
        }
        let text = toml::to_string(m).map_err(|e| Error::Invalid(format!("這場會議存不成檔：{e}")))?;
        lore_jobs::write_atomic(&dir.join(MEETING), text.as_bytes())?;
        st.seq.remove(&m.id);
        st.skipped.remove(&m.id);
        Ok(())
    }

    fn meetings(&self) -> Result<Vec<Meeting>> {
        let mut st = self.lock();
        let base = self.root.join("meetings");
        let rd = match std::fs::read_dir(&base) {
            Ok(rd) => rd,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(e) => return Err(e.into()),
        };
        let mut names = Vec::new();
        for e in rd {
            let e = e?;
            if e.file_type()?.is_dir() {
                names.push(e.file_name().to_string_lossy().to_string());
            }
        }
        let mut out = Vec::new();
        for name in names {
            if name.starts_with('.') {
                continue;
            }
            if !valid_id(&name) {
                st.skipped(&name, "meetings", vec![format!("資料夾 {name} 的名稱不能當會議的 id，已略過。")]);
                continue;
            }
            match read_meeting(&mut st, &name, &base.join(&name)) {
                Ok(m) => out.push(m),
                Err(Error::Format { .. }) => {}
                Err(Error::NotFound(_)) => st.skipped(&name, MEETING, vec![format!("{MEETING} 不見了，這場會議已略過。")]),
                Err(e) => st.skipped(&name, MEETING, vec![format!("{MEETING} 讀不了（{e}），這場會議已略過。")]),
            }
        }
        out.sort_by(|a, b| b.created.cmp(&a.created).then_with(|| b.id.cmp(&a.id)));
        Ok(out)
    }

    fn meeting(&self, id: &str) -> Result<Meeting> {
        let mut st = self.lock();
        let dir = self.dir(id)?;
        read_meeting(&mut st, id, &dir)
    }

    fn append_utterance(&self, id: &str, mut u: Utterance) -> Result<Utterance> {
        let mut st = self.lock();
        let dir = self.known(id)?;
        let seq = next_seq(&st, id, &dir)?;
        u.seq = seq;
        if u.at.is_empty() {
            u.at = now();
        }
        append_line(&dir.join(LOG), &json_line(&u)?)?;
        st.seq.insert(id.to_string(), seq);
        Ok(u)
    }

    fn log(&self, id: &str) -> Result<Vec<Utterance>> {
        let mut st = self.lock();
        let dir = self.known(id)?;
        read_lines(&mut st, id, &dir, LOG)
    }

    fn append_part(&self, id: &str, seat: &str, mut part: BufferPart) -> Result<BufferPart> {
        let mut st = self.lock();
        let file = Self::buffer_file(seat)?;
        let dir = self.known(id)?;
        let seq = next_seq(&st, id, &dir)?;
        part.seq = seq;
        if part.at.is_empty() {
            part.at = now();
        }
        append_line(&dir.join(&file), &json_line(&part)?)?;
        st.seq.insert(id.to_string(), seq);
        Ok(part)
    }

    fn buffer(&self, id: &str, seat: &str) -> Result<Vec<BufferPart>> {
        let mut st = self.lock();
        let file = Self::buffer_file(seat)?;
        let dir = self.known(id)?;
        read_lines(&mut st, id, &dir, &file)
    }

    fn replace_buffer(&self, id: &str, seat: &str, parts: &[BufferPart]) -> Result<()> {
        let mut st = self.lock();
        let file = Self::buffer_file(seat)?;
        let dir = self.known(id)?;
        // The counter is read from disk before the old buffer is gone, and never goes down.
        let top = next_seq(&st, id, &dir)? - 1;
        let mut text = String::new();
        for p in parts {
            text.push_str(&json_line(p)?);
            text.push('\n');
        }
        lore_jobs::write_atomic(&dir.join(&file), text.as_bytes())?;
        st.skipped(id, &file, Vec::new());
        st.seq.insert(id.to_string(), parts.iter().map(|p| p.seq).fold(top, u64::max));
        Ok(())
    }

    fn put_brief(&self, id: &str, seat: &str, mut b: Brief) -> Result<Brief> {
        let mut st = self.lock();
        let file = Self::briefs_file(seat)?;
        let dir = self.known(id)?;
        let all: Vec<Brief> = read_lines(&mut st, id, &dir, &file)?;
        b.version = all.iter().filter(|x| x.key == b.key).map(|x| x.version).max().unwrap_or(0) + 1;
        if b.at.is_empty() {
            b.at = crate::text::now();
        }
        append_line(&dir.join(&file), &json_line(&b)?)?;
        Ok(b)
    }

    fn briefs(&self, id: &str, seat: &str) -> Result<Vec<Brief>> {
        let mut st = self.lock();
        let file = Self::briefs_file(seat)?;
        let dir = self.known(id)?;
        let all: Vec<Brief> = read_lines(&mut st, id, &dir, &file)?;
        Ok(crate::fake::latest_briefs(&all))
    }

    fn view(&self, id: &str) -> Result<Option<View>> {
        let mut st = self.lock();
        let dir = self.known(id)?;
        read_json(&mut st, id, &dir, VIEW)
    }

    fn put_view(&self, id: &str, v: &View) -> Result<()> {
        let mut st = self.lock();
        let dir = self.known(id)?;
        lore_jobs::write_json(&dir.join(VIEW), v)?;
        st.skipped(id, VIEW, Vec::new());
        Ok(())
    }

    fn put_query(&self, id: &str, q: &Query) -> Result<()> {
        let _st = self.lock();
        let dir = self.known(id)?;
        append_line(&dir.join(QUERIES), &json_line(q)?)?;
        Ok(())
    }

    fn queries(&self, id: &str) -> Result<Vec<Query>> {
        let mut st = self.lock();
        let dir = self.known(id)?;
        let mut out: Vec<Query> = Vec::new();
        for q in read_lines::<Query>(&mut st, id, &dir, QUERIES)? {
            match out.iter_mut().find(|x| x.id == q.id) {
                Some(x) => *x = q,
                None => out.push(q),
            }
        }
        Ok(out)
    }

    fn minutes(&self, id: &str) -> Result<Minutes> {
        let mut st = self.lock();
        let dir = self.known(id)?;
        read_json(&mut st, id, &dir, MINUTES)
    }

    fn put_minutes(&self, id: &str, m: &Minutes) -> Result<()> {
        let mut st = self.lock();
        let dir = self.known(id)?;
        lore_jobs::write_json(&dir.join(MINUTES), m)?;
        st.skipped(id, MINUTES, Vec::new());
        Ok(())
    }

    fn parked(&self, id: &str) -> Result<Vec<Parked>> {
        let mut st = self.lock();
        let dir = self.known(id)?;
        read_json(&mut st, id, &dir, PARKED)
    }

    fn put_parked(&self, id: &str, p: &[Parked]) -> Result<()> {
        let mut st = self.lock();
        let dir = self.known(id)?;
        lore_jobs::write_json(&dir.join(PARKED), &p)?;
        st.skipped(id, PARKED, Vec::new());
        Ok(())
    }

    fn proposals(&self, id: &str) -> Result<Vec<Proposal>> {
        let mut st = self.lock();
        let dir = self.known(id)?;
        read_json(&mut st, id, &dir, PROPOSALS)
    }

    fn put_proposal(&self, id: &str, p: &Proposal) -> Result<()> {
        let mut st = self.lock();
        let dir = self.known(id)?;
        let mut all: Vec<Proposal> = read_json(&mut st, id, &dir, PROPOSALS)?;
        match all.iter_mut().find(|x| x.id == p.id) {
            Some(x) => *x = p.clone(),
            None => all.push(p.clone()),
        }
        lore_jobs::write_json(&dir.join(PROPOSALS), &all)?;
        st.skipped(id, PROPOSALS, Vec::new());
        Ok(())
    }

    fn warnings(&self, id: &str) -> Vec<String> {
        self.lock().skipped.get(id).map(|files| files.values().flatten().cloned().collect()).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fake::MemStore;
    use crate::sample;
    use std::sync::Arc;

    /// A store over a folder that does not exist yet.
    fn fresh() -> (tempfile::TempDir, FileStore) {
        let t = tempfile::tempdir().unwrap();
        let s = FileStore::open(t.path().join("LoreCouncil"));
        (t, s)
    }

    fn meeting_at(id: &str, created: &str) -> Meeting {
        Meeting { id: id.into(), created: created.into(), ..sample::meeting() }
    }

    fn utterance(seat: &str, text: &str) -> Utterance {
        Utterance::new(seat, UtteranceKind::Say, text)
    }

    fn part(text: &str) -> BufferPart {
        sample::part(BufferSource::Ghost, text)
    }

    fn query(id: &str, state: QueryState) -> Query {
        Query { id: id.into(), seat: "expert-1".into(), question: format!("{id} 是什麼？"), state, answer: String::new(), sources: vec![], at: "2026-12-05T09:00:00Z".into() }
    }

    fn proposal(id: &str, state: ProposalState) -> Proposal {
        let anchor = Anchor { file: "intro.tex".into(), index: 0, hash: "0123456789abcdef".into() };
        Proposal { id: id.into(), seat: "echo".into(), anchor, before: "舊的一段。".into(), after: "新的一段。".into(), ok: true, problems: vec![], state, change: None }
    }

    fn kind(e: &Error) -> &'static str {
        match e {
            Error::NotFound(_) => "NotFound",
            Error::Invalid(_) => "Invalid",
            Error::Conflict(_) => "Conflict",
            Error::Unavailable(_) => "Unavailable",
            Error::Refused(_) => "Refused",
            Error::Format { .. } => "Format",
            Error::Io(_) => "Io",
        }
    }

    fn files(dir: &Path) -> Vec<String> {
        let mut out: Vec<String> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().file_name().to_string_lossy().to_string()).collect();
        out.sort();
        out
    }

    // ── step 1 ─────────────────────────────────────────

    #[test]
    fn a_meeting_round_trips_and_lists_newest_first() {
        let (t, s) = fresh();
        assert!(s.meetings().unwrap().is_empty(), "no folder yet is an empty list");
        let a = meeting_at("m1", "2026-12-05T09:00:00Z");
        let b = Meeting { prep: Some("job1".into()), purpose: "兩行\n的目的".into(), ..meeting_at("m2", "2026-12-05T10:00:00Z") };
        let c = meeting_at("m3", "2026-12-04T08:00:00Z");
        for m in [&a, &b, &c] {
            s.create(m).unwrap();
        }
        assert_eq!(s.meeting("m1").unwrap(), a);
        assert_eq!(s.meeting("m2").unwrap(), b);
        let ids: Vec<String> = s.meetings().unwrap().into_iter().map(|m| m.id).collect();
        assert_eq!(ids, ["m2", "m1", "m3"]);
        // the file is where §4 says it is, and it is toml
        let on_disk = std::fs::read_to_string(t.path().join("LoreCouncil/meetings/m2/meeting.toml")).unwrap();
        assert!(on_disk.contains("id = \"m2\"") && on_disk.contains("prep = \"job1\""), "{on_disk}");
        // a second store over the same folder sees the same
        assert_eq!(FileStore::open(t.path().join("LoreCouncil")).meetings().unwrap().len(), 3);
        // the same created time: the later id first
        s.create(&meeting_at("m9", "2026-12-05T10:00:00Z")).unwrap();
        let ids: Vec<String> = s.meetings().unwrap().into_iter().map(|m| m.id).collect();
        assert_eq!(ids, ["m9", "m2", "m1", "m3"]);
        // a meeting that is already there is a conflict and stays as it was
        assert_eq!(kind(&s.create(&Meeting { purpose: "別的".into(), ..a.clone() }).unwrap_err()), "Conflict");
        assert_eq!(s.meeting("m1").unwrap(), a);
        // unknown: not found, for the meeting and for everything inside it
        assert_eq!(kind(&s.meeting("m7").unwrap_err()), "NotFound");
        assert_eq!(kind(&s.log("m7").unwrap_err()), "NotFound");
        assert_eq!(kind(&s.append_utterance("m7", utterance("author", "x")).unwrap_err()), "NotFound");
        assert!(!t.path().join("LoreCouncil/meetings/m7").exists(), "a failed write makes no folder");
    }

    #[test]
    fn ids_that_are_not_folder_names_are_refused() {
        let (t, s) = fresh();
        s.create(&meeting_at("m1", "2026-12-05T09:00:00Z")).unwrap();
        for bad in ["", "..", "../x", "a/b", "A", "-m", "m 1", ".hidden", &"a".repeat(41)] {
            assert_eq!(kind(&s.create(&meeting_at(bad, "2026-12-05T09:00:00Z")).unwrap_err()), "Invalid", "create {bad:?}");
            assert_eq!(kind(&s.meeting(bad).unwrap_err()), "Invalid", "meeting {bad:?}");
            assert_eq!(kind(&s.log(bad).unwrap_err()), "Invalid", "log {bad:?}");
            assert_eq!(kind(&s.append_utterance(bad, utterance("author", "x")).unwrap_err()), "Invalid", "append {bad:?}");
            assert_eq!(kind(&s.put_minutes(bad, &Minutes::default()).unwrap_err()), "Invalid", "minutes {bad:?}");
            assert_eq!(kind(&s.append_part("m1", bad, part("x")).unwrap_err()), "Invalid", "part seat {bad:?}");
            assert_eq!(kind(&s.buffer("m1", bad).unwrap_err()), "Invalid", "buffer seat {bad:?}");
            assert_eq!(kind(&s.replace_buffer("m1", bad, &[]).unwrap_err()), "Invalid", "replace seat {bad:?}");
        }
        // nothing was written outside the meeting's own folder
        assert_eq!(files(t.path()), ["LoreCouncil"]);
        assert_eq!(files(&t.path().join("LoreCouncil")), ["meetings"]);
        assert_eq!(files(&t.path().join("LoreCouncil/meetings")), ["m1"]);
        assert_eq!(files(&t.path().join("LoreCouncil/meetings/m1")), ["meeting.toml"]);
    }

    // ── step 2 ─────────────────────────────────────────

    #[test]
    fn the_counter_is_shared_and_survives_reopening() {
        let (t, s) = fresh();
        s.create(&meeting_at("m1", "2026-12-05T09:00:00Z")).unwrap();
        s.create(&meeting_at("m2", "2026-12-05T10:00:00Z")).unwrap();
        let u1 = s.append_utterance("m1", utterance("author", "第一句。")).unwrap();
        let p1 = s.append_part("m1", "expert-1", part("資料一")).unwrap();
        let p2 = s.append_part("m1", "expert-2", part("資料二")).unwrap();
        let u2 = s.append_utterance("m1", Utterance { at: "2026-12-05T09:05:00Z".into(), ..utterance("expert-1", "第二句。") }).unwrap();
        assert_eq!([u1.seq, p1.seq, p2.seq, u2.seq], [1, 2, 3, 4]);
        assert!(!u1.at.is_empty() && !p1.at.is_empty(), "an empty `at` is filled");
        assert_eq!(u2.at, "2026-12-05T09:05:00Z", "a given `at` is kept");
        // another meeting has its own counter
        assert_eq!(s.append_utterance("m2", utterance("author", "別場。")).unwrap().seq, 1);
        // what comes back is what was written
        assert_eq!(s.log("m1").unwrap(), [u1.clone(), u2.clone()]);
        assert_eq!(s.buffer("m1", "expert-1").unwrap(), [p1.clone()]);
        assert_eq!(s.buffer("m1", "expert-2").unwrap(), [p2.clone()]);
        assert!(s.buffer("m1", "expert-3").unwrap().is_empty());
        // a new store over the same files goes on from the highest number anywhere
        let again = FileStore::open(t.path().join("LoreCouncil"));
        let p3 = again.append_part("m1", "expert-3", part("資料三")).unwrap();
        let u3 = again.append_utterance("m1", utterance("author", "第三句。")).unwrap();
        assert_eq!([p3.seq, u3.seq], [5, 6]);
        assert_eq!(again.append_utterance("m2", utterance("author", "別場二。")).unwrap().seq, 2);
        // …also when the highest number is in a buffer, not in the log
        let (t2, s2) = fresh();
        s2.create(&meeting_at("m1", "2026-12-05T09:00:00Z")).unwrap();
        s2.append_part("m1", "expert-1", part("a")).unwrap();
        s2.append_part("m1", "expert-1", part("b")).unwrap();
        assert_eq!(FileStore::open(t2.path().join("LoreCouncil")).append_utterance("m1", utterance("author", "x")).unwrap().seq, 3);
    }

    #[test]
    fn two_threads_never_get_the_same_seq() {
        let (_t, s) = fresh();
        s.create(&meeting_at("m1", "2026-12-05T09:00:00Z")).unwrap();
        let s = Arc::new(s);
        let handles: Vec<_> = (0..4)
            .map(|n| {
                let s = s.clone();
                std::thread::spawn(move || {
                    let mut got = Vec::new();
                    for i in 0..25 {
                        if (n + i) % 2 == 0 {
                            got.push(s.append_utterance("m1", utterance("author", &format!("t{n}-{i}"))).unwrap().seq);
                        } else {
                            got.push(s.append_part("m1", &format!("expert-{}", n % 2 + 1), part(&format!("t{n}-{i}"))).unwrap().seq);
                        }
                    }
                    got
                })
            })
            .collect();
        let mut all: Vec<u64> = handles.into_iter().flat_map(|h| h.join().unwrap()).collect();
        all.sort_unstable();
        assert_eq!(all, (1..=100).collect::<Vec<u64>>(), "every number once, none skipped");
        // and what is on disk holds the same numbers, every line whole
        let mut on_disk: Vec<u64> = s.log("m1").unwrap().iter().map(|u| u.seq).collect();
        for seat in ["expert-1", "expert-2"] {
            on_disk.extend(s.buffer("m1", seat).unwrap().iter().map(|p| p.seq));
        }
        on_disk.sort_unstable();
        assert_eq!(on_disk, all);
        assert!(s.warnings("m1").is_empty());
    }

    // ── step 3 ─────────────────────────────────────────

    #[test]
    fn replacing_a_buffer_keeps_the_seq_of_its_parts() {
        let (t, s) = fresh();
        s.create(&meeting_at("m1", "2026-12-05T09:00:00Z")).unwrap();
        let parts: Vec<BufferPart> = (0..4).map(|i| s.append_part("m1", "expert-1", part(&format!("段{i}"))).unwrap()).collect();
        assert_eq!(parts.iter().map(|p| p.seq).collect::<Vec<_>>(), [1, 2, 3, 4]);
        // 整理: the two oldest become one summary that keeps the seq of the newest of them
        let summary = BufferPart { id: "sum1".into(), seq: 2, at: "2026-12-05T09:30:00Z".into(), source: BufferSource::Summary, text: "前兩段的整理".into(), tokens: 6 };
        let kept = vec![summary, parts[2].clone(), parts[3].clone()];
        s.replace_buffer("m1", "expert-1", &kept).unwrap();
        assert_eq!(s.buffer("m1", "expert-1").unwrap(), kept);
        // the next number is still above everything given out, in this store and in a new one
        assert_eq!(s.append_utterance("m1", utterance("author", "x")).unwrap().seq, 5);
        assert_eq!(FileStore::open(t.path().join("LoreCouncil")).append_part("m1", "expert-1", part("y")).unwrap().seq, 6);
        // a replacement that holds nothing is an empty buffer; the file stays (no leftovers beside it)
        s.replace_buffer("m1", "expert-2", &[]).unwrap();
        assert!(s.buffer("m1", "expert-2").unwrap().is_empty());
        assert_eq!(files(&t.path().join("LoreCouncil/meetings/m1/seats/expert-1")), ["buffer.jsonl"]);
        // the buffer of a seat that has none yet can be written whole as well
        s.replace_buffer("m1", "expert-3", &kept[..1]).unwrap();
        assert_eq!(s.buffer("m1", "expert-3").unwrap(), kept[..1]);
        assert_eq!(kind(&s.replace_buffer("m9", "expert-1", &[]).unwrap_err()), "NotFound");
    }

    #[test]
    fn queries_keep_the_latest_state_per_id() {
        let (t, s) = fresh();
        s.create(&meeting_at("m1", "2026-12-05T09:00:00Z")).unwrap();
        assert!(s.queries("m1").unwrap().is_empty());
        s.put_query("m1", &query("q1", QueryState::Open)).unwrap();
        s.put_query("m1", &query("q2", QueryState::Open)).unwrap();
        s.put_query("m1", &query("q1", QueryState::Running)).unwrap();
        let done = Query { answer: "查到的。".into(), sources: vec![Source { url: "https://example.org/a".into(), title: "頁面".into() }], ..query("q1", QueryState::Done) };
        s.put_query("m1", &done).unwrap();
        // the latest of each id, in the order the ids first appeared
        assert_eq!(s.queries("m1").unwrap(), [done.clone(), query("q2", QueryState::Open)]);
        // every state is a line of its own on disk
        let text = std::fs::read_to_string(t.path().join("LoreCouncil/meetings/m1/queries.jsonl")).unwrap();
        assert_eq!(text.lines().count(), 4);
        assert_eq!(FileStore::open(t.path().join("LoreCouncil")).queries("m1").unwrap().len(), 2);
        assert_eq!(kind(&s.put_query("m9", &done).unwrap_err()), "NotFound");
    }

    #[test]
    fn small_files_round_trip_and_default_when_missing() {
        let (t, s) = fresh();
        s.create(&meeting_at("m1", "2026-12-05T09:00:00Z")).unwrap();
        // nothing written yet: defaults, never an error
        assert_eq!(s.minutes("m1").unwrap(), Minutes::default());
        assert!(s.parked("m1").unwrap().is_empty() && s.proposals("m1").unwrap().is_empty());
        assert!(s.log("m1").unwrap().is_empty() && s.buffer("m1", "expert-1").unwrap().is_empty());
        // minutes
        let minutes = Minutes {
            items: vec![MinuteItem { at: "2026-12-05T09:10:00Z".into(), text: "談了兩則。".into(), refs: vec![1, 2] }],
            contradictions: vec![Contradiction { a: 1, b: 2, note: "前後不一致".into() }],
            upto: 2,
        };
        s.put_minutes("m1", &minutes).unwrap();
        assert_eq!(s.minutes("m1").unwrap(), minutes);
        s.put_minutes("m1", &Minutes::default()).unwrap();
        assert_eq!(s.minutes("m1").unwrap(), Minutes::default());
        // parked: the whole list is replaced
        let waiting = |t: &str| Parked { term: t.into(), context: "一句話。".into(), seq: 3, state: ParkedState::Waiting, draft: None };
        let drafted = Parked { state: ParkedState::Drafted, draft: Some(sample::draft("遮蔭")), ..waiting("遮蔭") };
        s.put_parked("m1", &[waiting("熱島"), drafted.clone()]).unwrap();
        assert_eq!(s.parked("m1").unwrap(), [waiting("熱島"), drafted.clone()]);
        s.put_parked("m1", &[drafted.clone()]).unwrap();
        assert_eq!(s.parked("m1").unwrap(), [drafted]);
        s.put_parked("m1", &[]).unwrap();
        assert!(s.parked("m1").unwrap().is_empty());
        // proposals: new ones go to the end, one with a known id replaces it where it stands
        s.put_proposal("m1", &proposal("p1", ProposalState::Open)).unwrap();
        s.put_proposal("m1", &proposal("p2", ProposalState::Open)).unwrap();
        let applied = Proposal { change: Some("c1".into()), ..proposal("p1", ProposalState::Applied) };
        s.put_proposal("m1", &applied).unwrap();
        assert_eq!(s.proposals("m1").unwrap(), [applied, proposal("p2", ProposalState::Open)]);
        // all of it is still there for a new store, and the folder holds only §4's files
        let again = FileStore::open(t.path().join("LoreCouncil"));
        assert_eq!(again.proposals("m1").unwrap().len(), 2);
        assert_eq!(files(&t.path().join("LoreCouncil/meetings/m1")), ["meeting.toml", "minutes.json", "parked.json", "proposals.json"]);
        for put in [s.put_minutes("m9", &minutes).unwrap_err(), s.put_parked("m9", &[]).unwrap_err(), s.put_proposal("m9", &proposal("p", ProposalState::Open)).unwrap_err(), s.minutes("m9").unwrap_err()] {
            assert_eq!(kind(&put), "NotFound");
        }
    }

    // ── step 4 ─────────────────────────────────────────

    #[test]
    fn a_broken_line_is_skipped_and_reported() {
        let (t, s) = fresh();
        s.create(&meeting_at("m1", "2026-12-05T09:00:00Z")).unwrap();
        let dir = t.path().join("LoreCouncil/meetings/m1");
        let u1 = s.append_utterance("m1", utterance("author", "好的一行。")).unwrap();
        assert!(s.warnings("m1").is_empty());
        // a line that is not json, a blank line, and a last line that was cut off
        let mut f = std::fs::OpenOptions::new().append(true).open(dir.join("log.jsonl")).unwrap();
        f.write_all(b"\xff not json at all\n\n{\"seq\":9,\"seat\":\"expert-1\",\"at\":\"2026-12-05T09:00:01Z\",\"kind\":\"sa").unwrap();
        drop(f);
        assert_eq!(s.log("m1").unwrap(), [u1.clone()]);
        assert_eq!(s.warnings("m1"), ["log.jsonl 第 2 行讀不懂，已略過。", "log.jsonl 第 4 行讀不懂，已略過。"]);
        // reading again does not pile the warnings up
        s.log("m1").unwrap();
        assert_eq!(s.warnings("m1").len(), 2);
        // the next line is not glued to the cut-off one, and the bad lines stay in the file
        let u2 = s.append_utterance("m1", utterance("expert-1", "後來的一行。")).unwrap();
        assert_eq!(s.log("m1").unwrap(), [u1, u2.clone()]);
        assert_eq!(s.warnings("m1").len(), 2);
        assert_eq!(std::fs::read(dir.join("log.jsonl")).unwrap().iter().filter(|b| **b == b'\n').count(), 5);
        // a buffer and the queries are read the same way, each warning names its own file
        std::fs::create_dir_all(dir.join("seats/expert-1")).unwrap();
        let p = s.append_part("m1", "expert-1", part("資料")).unwrap();
        let mut f = std::fs::OpenOptions::new().append(true).open(dir.join("seats/expert-1/buffer.jsonl")).unwrap();
        f.write_all(b"{oops}\n").unwrap();
        drop(f);
        assert_eq!(s.buffer("m1", "expert-1").unwrap(), [p]);
        s.put_query("m1", &query("q1", QueryState::Open)).unwrap();
        let mut f = std::fs::OpenOptions::new().append(true).open(dir.join("queries.jsonl")).unwrap();
        f.write_all(b"[]\n").unwrap();
        drop(f);
        assert_eq!(s.queries("m1").unwrap().len(), 1);
        let w = s.warnings("m1");
        assert!(w.contains(&"seats/expert-1/buffer.jsonl 第 2 行讀不懂，已略過。".to_string()), "{w:?}");
        assert!(w.contains(&"queries.jsonl 第 2 行讀不懂，已略過。".to_string()), "{w:?}");
        assert_eq!(w.len(), 4);
        // a number on a damaged line is still never given out again
        std::fs::write(dir.join("log.jsonl"), "{\"seq\": 40, \"damaged\": true}\n").unwrap();
        assert_eq!(FileStore::open(t.path().join("LoreCouncil")).append_utterance("m1", utterance("author", "x")).unwrap().seq, 41);
        // a small file that cannot be read is an empty value with a warning, not an error
        std::fs::write(dir.join("parked.json"), "[\n {\"term\": \n").unwrap();
        assert!(s.parked("m1").unwrap().is_empty());
        assert!(s.warnings("m1").iter().any(|l| l.starts_with("parked.json 第 ")), "{:?}", s.warnings("m1"));
        s.put_parked("m1", &[]).unwrap();
        assert!(!s.warnings("m1").iter().any(|l| l.starts_with("parked.json")), "a write clears it");
        // a meeting whose meeting.toml is broken, missing, or whose folder is no id is left out of the list
        s.create(&meeting_at("m2", "2026-12-05T10:00:00Z")).unwrap();
        std::fs::write(t.path().join("LoreCouncil/meetings/m2/meeting.toml"), "id = \n").unwrap();
        std::fs::create_dir_all(t.path().join("LoreCouncil/meetings/m3")).unwrap();
        std::fs::create_dir_all(t.path().join("LoreCouncil/meetings/Bad Name")).unwrap();
        std::fs::create_dir_all(t.path().join("LoreCouncil/meetings/.hidden")).unwrap();
        let ids: Vec<String> = s.meetings().unwrap().into_iter().map(|m| m.id).collect();
        assert_eq!(ids, ["m1"]);
        assert_eq!(s.warnings("m2"), ["meeting.toml 第 1 行讀不懂，這場會議打不開。"]);
        assert_eq!(s.warnings("m3"), ["meeting.toml 不見了，這場會議已略過。"]);
        assert_eq!(s.warnings("Bad Name").len(), 1);
        assert_eq!(kind(&s.meeting("m2").unwrap_err()), "Format");
        assert_eq!(kind(&s.meeting("m3").unwrap_err()), "NotFound");
        // mended, it is listed again and the warning is gone
        std::fs::write(t.path().join("LoreCouncil/meetings/m2/meeting.toml"), toml::to_string(&meeting_at("m2", "2026-12-05T10:00:00Z")).unwrap()).unwrap();
        assert_eq!(s.meetings().unwrap().len(), 2);
        assert!(s.warnings("m2").is_empty());
    }

    #[test]
    fn a_seat_s_notes_keep_every_version_and_give_the_latest() {
        fn run(s: &dyn Store) -> Vec<String> {
            let mut out = Vec::new();
            let b = |key: &str, text: &str| Brief { at: "2026-12-05T09:00:00Z".into(), ..Brief::new(key, text, "stamp", 7) };
            out.push(format!("{:?}", s.briefs("m1", "expert-1").unwrap()));
            for (seat, key, text) in [("expert-1", "method.tex", "方法一"), ("expert-1", Brief::OVERALL, "全篇一"), ("expert-2", "method.tex", "別席"), ("expert-1", "method.tex", "方法二")] {
                let put = s.put_brief("m1", seat, b(key, text)).unwrap();
                out.push(format!("{seat} {:?} v{} {} {}", put.key, put.version, put.text, put.tokens));
            }
            // the latest of each key, keys in the order they first appeared; the other seat's are its own
            out.push(format!("{:?}", s.briefs("m1", "expert-1").unwrap().iter().map(|b| (b.key.clone(), b.version, b.text.clone(), b.stamp.clone(), b.upto)).collect::<Vec<_>>()));
            out.push(format!("{:?}", s.briefs("m1", "expert-2").unwrap().iter().map(|b| (b.version, b.text.clone())).collect::<Vec<_>>()));
            out.push(format!("{}", s.put_brief("m7", "expert-1", b("a.tex", "x")).is_err()));
            out.push(format!("{:?}", s.view("m1").unwrap()));
            s.put_view("m1", &View { file: "method.tex".into(), first: 2, last: 4, current: 3 }).unwrap();
            s.put_view("m1", &View { file: "results.tex".into(), first: 0, last: 1, current: 0 }).unwrap();
            out.push(format!("{:?}", s.view("m1").unwrap()));
            out
        }
        let (t, s) = fresh();
        s.create(&meeting_at("m1", "2026-12-05T08:00:00Z")).unwrap();
        let on_disk = run(&s);
        assert!(on_disk[4].contains("v2 方法二"), "{on_disk:?}");
        assert!(on_disk[5].contains(r#"("method.tex", 2, "方法二", "stamp", 7), ("", 1, "全篇一", "stamp", 7)"#), "{on_disk:?}");
        assert!(on_disk.last().unwrap().contains(r#"file: "results.tex""#));
        // every version stays in the file, and a store opened again reads the same
        let file = std::fs::read_to_string(t.path().join("LoreCouncil/meetings/m1/seats/expert-1/briefs.jsonl")).unwrap();
        assert_eq!(file.lines().count(), 3);
        let again = FileStore::open(t.path().join("LoreCouncil"));
        assert_eq!(again.briefs("m1", "expert-1").unwrap().len(), 2);
        assert_eq!(again.view("m1").unwrap().map(|v| v.file), Some("results.tex".into()));
        assert_eq!(again.put_brief("m1", "expert-1", Brief::new("method.tex", "方法三", "s", 9)).unwrap().version, 3);
        // the fake answers the same
        let mem = crate::fake::MemStore::new();
        mem.create(&meeting_at("m1", "2026-12-05T08:00:00Z")).unwrap();
        assert_eq!(run(&mem), on_disk);
    }

    // ── step 5 ─────────────────────────────────────────

    /// The same calls, in the same order; every answer written down so two stores can be compared.
    /// Times that the store fills in are never printed (they differ between runs).
    fn run(s: &dyn Store) -> Vec<String> {
        fn show<T: std::fmt::Debug>(out: &mut Vec<String>, what: &str, r: Result<T>) {
            out.push(match r {
                Ok(v) => format!("{what}: {v:?}"),
                Err(e) => format!("{what}: Err {}", kind(&e)),
            });
        }
        let mut out = Vec::new();
        let at = |n: u32| format!("2026-12-05T09:{n:02}:00Z");
        let u = |seat: &str, text: &str, n: u32| Utterance { at: at(n), ..Utterance::new(seat, UtteranceKind::Say, text) };
        let b = |text: &str, n: u32| BufferPart { at: at(n), ..sample::part(BufferSource::Ghost, text) };
        let b = |text: &str, n: u32| BufferPart { id: format!("b-{text}"), ..b(text, n) };

        show(&mut out, "empty list", s.meetings());
        for (id, h) in [("m1", 0), ("m2", 1), ("m3", 2)] {
            show(&mut out, "create", s.create(&meeting_at(id, &format!("2026-12-05T0{h}:00:00Z"))));
        }
        show(&mut out, "create again", s.create(&meeting_at("m2", "2026-12-06T00:00:00Z")));
        show(&mut out, "create bad id", s.create(&meeting_at("../m4", "2026-12-06T00:00:00Z")));
        show(&mut out, "meeting m1", s.meeting("m1"));
        show(&mut out, "meeting unknown", s.meeting("m7"));
        show(&mut out, "meetings", s.meetings());

        show(&mut out, "u1", s.append_utterance("m1", u("author", "第一句。", 1)));
        show(&mut out, "p1", s.append_part("m1", "expert-1", b("資料一", 2)));
        show(&mut out, "p2", s.append_part("m1", "expert-2", b("資料二", 3)));
        show(&mut out, "u2", s.append_utterance("m1", u("expert-1", "第二句。", 4)));
        show(&mut out, "p3", s.append_part("m1", "expert-1", b("資料三", 5)));
        show(&mut out, "p3b", s.append_part("m1", "expert-1", b("資料三之二", 5)));
        show(&mut out, "other meeting", s.append_utterance("m2", u("author", "別場。", 6)));
        show(&mut out, "to unknown meeting", s.append_utterance("m7", u("author", "沒有。", 7)));
        show(&mut out, "to unknown meeting (part)", s.append_part("m7", "expert-1", b("沒有", 7)));
        // an empty `at` is filled with something
        match s.append_utterance("m3", Utterance::new("author", UtteranceKind::Focus, "移到這一段。")) {
            Ok(x) => out.push(format!("filled: seq {} at-set {}", x.seq, !x.at.is_empty())),
            Err(e) => out.push(format!("filled: Err {}", kind(&e))),
        }
        match s.append_part("m3", "scribe", sample::part(BufferSource::Prep, "沒有時間的一段")) {
            Ok(x) => out.push(format!("filled part: seq {} at-set {}", x.seq, !x.at.is_empty())),
            Err(e) => out.push(format!("filled part: Err {}", kind(&e))),
        }
        show(&mut out, "log m1", s.log("m1"));
        show(&mut out, "log m2", s.log("m2"));
        show(&mut out, "buffer expert-1", s.buffer("m1", "expert-1"));
        show(&mut out, "buffer expert-2", s.buffer("m1", "expert-2"));
        show(&mut out, "buffer nobody", s.buffer("m1", "expert-9"));
        show(&mut out, "log unknown", s.log("m7"));
        show(&mut out, "buffer unknown", s.buffer("m7", "expert-1"));

        // 整理, then the counter goes on
        let old = s.buffer("m1", "expert-1").unwrap_or_default();
        let folded = BufferPart { id: "sum".into(), seq: old[1].seq, at: at(8), source: BufferSource::Summary, text: "前兩段".into(), tokens: 3 };
        show(&mut out, "replace", s.replace_buffer("m1", "expert-1", &[folded, old[2].clone()]));
        show(&mut out, "buffer after replace", s.buffer("m1", "expert-1"));
        show(&mut out, "u3", s.append_utterance("m1", u("author", "第三句。", 9)));
        show(&mut out, "replace with nothing", s.replace_buffer("m1", "expert-2", &[]));
        show(&mut out, "buffer emptied", s.buffer("m1", "expert-2"));
        show(&mut out, "p4", s.append_part("m1", "expert-2", b("資料四", 10)));
        show(&mut out, "replace unknown", s.replace_buffer("m7", "expert-1", &[]));

        // queries
        show(&mut out, "queries empty", s.queries("m1"));
        let q = |id: &str, state: QueryState| Query { at: at(11), ..query(id, state) };
        for (id, state) in [("q1", QueryState::Open), ("q2", QueryState::Open), ("q1", QueryState::Running), ("q3", QueryState::Failed), ("q1", QueryState::Done)] {
            show(&mut out, "put_query", s.put_query("m1", &q(id, state)));
        }
        show(&mut out, "queries", s.queries("m1"));
        show(&mut out, "queries m2", s.queries("m2"));
        show(&mut out, "put_query unknown", s.put_query("m7", &q("q1", QueryState::Open)));

        // small files
        show(&mut out, "minutes default", s.minutes("m1"));
        let minutes = Minutes { items: vec![MinuteItem { at: at(12), text: "談了三則。".into(), refs: vec![1, 3, 4] }], contradictions: vec![Contradiction { a: 1, b: 4, note: "不一致".into() }], upto: 4 };
        show(&mut out, "put_minutes", s.put_minutes("m1", &minutes));
        show(&mut out, "minutes", s.minutes("m1"));
        show(&mut out, "minutes m2", s.minutes("m2"));
        show(&mut out, "parked default", s.parked("m1"));
        let parked = |t: &str, state| Parked { term: t.into(), context: format!("{t} 出現的一句。"), seq: 3, state, draft: None };
        show(&mut out, "put_parked", s.put_parked("m1", &[parked("熱島", ParkedState::Waiting), Parked { draft: Some(sample::draft("遮蔭")), ..parked("遮蔭", ParkedState::Drafted) }]));
        show(&mut out, "parked", s.parked("m1"));
        show(&mut out, "put_parked fewer", s.put_parked("m1", &[parked("遮蔭", ParkedState::Saved)]));
        show(&mut out, "parked again", s.parked("m1"));
        show(&mut out, "proposals default", s.proposals("m1"));
        for (id, state) in [("p1", ProposalState::Open), ("p2", ProposalState::Open), ("p1", ProposalState::Rejected), ("p3", ProposalState::Stale)] {
            show(&mut out, "put_proposal", s.put_proposal("m1", &proposal(id, state)));
        }
        show(&mut out, "proposals", s.proposals("m1"));
        show(&mut out, "put_proposal unknown", s.put_proposal("m7", &proposal("p1", ProposalState::Open)));
        show(&mut out, "parked unknown", s.parked("m7"));

        out.push(format!("warnings: {:?} {:?}", s.warnings("m1"), s.warnings("m7")));
        show(&mut out, "meetings at the end", s.meetings());
        out
    }

    #[test]
    fn the_file_store_behaves_like_the_fake() {
        let (_t, file) = fresh();
        let (fake, real) = (run(&MemStore::new()), run(&file));
        assert!(fake.len() > 60, "the sequence is long enough to mean something: {}", fake.len());
        for (i, (a, b)) in fake.iter().zip(&real).enumerate() {
            assert_eq!(a, b, "step {i} differs");
        }
        assert_eq!(fake.len(), real.len());
        // and a new store over the same files gives the same answers to the reads
        let again = FileStore::open(_t.path().join("LoreCouncil"));
        assert_eq!(again.log("m1").unwrap().len(), 3);
        assert_eq!(again.queries("m1").unwrap().len(), 3);
    }
}
