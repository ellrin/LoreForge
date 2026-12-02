//! P1 — the rebuildable SQLite index (`Application Support/LoreChron/index.sqlite`,
//! docs/l-chron.md §12A-2). Same shape as lore-know's: `item_tags(id, facet, tag, facet_key,
//! tag_key)` with `(facet_key, tag_key)` and `tag_key` indexes, `fts_bi` with
//! `lore_know::tokenize_bilingual` tokens, plus `entries(id, project, date, milestone)`.
//! Items indexed: projects, milestones, entries (text + tags), series names, feed lines.
//! Only month files whose (mtime, size) changed are re-read ([`crate::store::Store::entry_files`]).

use crate::store::Store;
use crate::{Error, Result};
use chrono::NaiveDate;
use rusqlite::types::Value as Sql;
use rusqlite::{Connection, params, params_from_iter};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::Path;

pub struct Index {
    conn: Connection,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ItemKind {
    Project,
    Milestone,
    Entry,
    Series,
    Feed,
}

impl ItemKind {
    fn as_str(self) -> &'static str {
        match self {
            ItemKind::Project => "project",
            ItemKind::Milestone => "milestone",
            ItemKind::Entry => "entry",
            ItemKind::Series => "series",
            ItemKind::Feed => "feed",
        }
    }
    fn parse(s: &str) -> ItemKind {
        match s {
            "project" => ItemKind::Project,
            "milestone" => ItemKind::Milestone,
            "series" => ItemKind::Series,
            "feed" => ItemKind::Feed,
            _ => ItemKind::Entry,
        }
    }
}

/// Tag-first query: hard filter in SQL, then rank, then hydrate at most `limit`.
#[derive(Clone, Debug, Default)]
pub struct Query<'a> {
    pub project: Option<&'a str>,
    pub kinds: &'a [ItemKind],
    /// Every one must match (normalized with `tags::key`; a parent matches its children).
    pub required_tags: &'a [String],
    /// Highest ranking weight.
    pub boost_tags: &'a [String],
    pub text: &'a str,
    pub from: Option<NaiveDate>,
    pub to: Option<NaiveDate>,
    /// Strict cap; 0 = nothing.
    pub limit: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Hit {
    pub kind: ItemKind,
    pub id: String,
    pub project: String,
    pub title: String,
    pub date: Option<NaiveDate>,
    pub score: f64,
}

/// `files_read` / `files_skipped` count month files (entries and feed) only: project,
/// milestone and series files are small and always re-read.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SyncReport {
    pub files_read: usize,
    pub files_skipped: usize,
    pub items: usize,
}

const SCHEMA: &str = r#"
CREATE TABLE IF NOT EXISTS items(
  n INTEGER PRIMARY KEY, kind TEXT NOT NULL, id TEXT NOT NULL, project TEXT NOT NULL,
  title TEXT NOT NULL, date TEXT, src TEXT NOT NULL);
CREATE INDEX IF NOT EXISTS items_src ON items(src);
CREATE INDEX IF NOT EXISTS items_project ON items(project, date);
CREATE TABLE IF NOT EXISTS item_tags(id TEXT NOT NULL, facet TEXT NOT NULL, tag TEXT NOT NULL, facet_key TEXT NOT NULL, tag_key TEXT NOT NULL);
CREATE INDEX IF NOT EXISTS item_tags_id ON item_tags(id);
CREATE INDEX IF NOT EXISTS item_tags_fk_tk ON item_tags(facet_key, tag_key);
CREATE INDEX IF NOT EXISTS item_tags_tk ON item_tags(tag_key);
CREATE VIRTUAL TABLE IF NOT EXISTS fts_bi USING fts5(title_toks, body_toks, tokenize = 'unicode61');
CREATE TABLE IF NOT EXISTS entries(id TEXT NOT NULL, project TEXT NOT NULL, date TEXT NOT NULL, time TEXT NOT NULL, milestone TEXT, src TEXT NOT NULL);
CREATE INDEX IF NOT EXISTS entries_pd ON entries(project, date);
CREATE INDEX IF NOT EXISTS entries_src ON entries(src);
CREATE TABLE IF NOT EXISTS files(path TEXT PRIMARY KEY, mtime INTEGER NOT NULL, size INTEGER NOT NULL, project TEXT NOT NULL);
"#;

fn ix(e: rusqlite::Error) -> Error {
    Error::Index(e.to_string())
}

fn tag_key(text: &str) -> String {
    crate::tags::key(text)
}

/// `"domain:ml"` → `("domain", "ml")` when the text before `:` is an ASCII word; else `("", whole)`.
fn split_tag(tag: &str) -> (&str, &str) {
    let tag = tag.trim();
    if let Some((f, t)) = tag.split_once(':')
        && !f.is_empty()
        && f.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return (f, t.trim());
    }
    ("", tag)
}

fn like_escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_")
}

fn fmt_date(d: NaiveDate) -> String {
    d.format("%Y-%m-%d").to_string()
}

fn nanos(t: std::time::SystemTime) -> i64 {
    t.duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos() as i64).unwrap_or(0)
}

/// One indexable thing.
struct Item<'a> {
    kind: ItemKind,
    id: &'a str,
    project: &'a str,
    title: &'a str,
    body: &'a str,
    date: Option<NaiveDate>,
    tags: &'a [String],
    src: &'a str,
}

fn add_item(c: &Connection, it: &Item) -> Result<()> {
    c.execute(
        "INSERT INTO items(kind, id, project, title, date, src) VALUES (?1,?2,?3,?4,?5,?6)",
        params![it.kind.as_str(), it.id, it.project, it.title, it.date.map(fmt_date), it.src],
    )
    .map_err(ix)?;
    let n = c.last_insert_rowid();
    let join = |s: &str| lore_know::tokenize_bilingual(s).join(" ");
    c.execute("INSERT INTO fts_bi(rowid, title_toks, body_toks) VALUES (?1,?2,?3)", params![n, join(it.title), join(it.body)]).map_err(ix)?;
    for t in it.tags {
        let (f, text) = split_tag(t);
        if text.is_empty() {
            continue;
        }
        c.execute(
            "INSERT INTO item_tags(id, facet, tag, facet_key, tag_key) VALUES (?1,?2,?3,?4,?5)",
            params![it.id, f, text, f.to_lowercase(), tag_key(text)],
        )
        .map_err(ix)?;
    }
    Ok(())
}

/// Remove every item, entry row and tag that came from `src`.
fn remove_src(c: &Connection, src: &str) -> Result<()> {
    let rows: Vec<(i64, String)> = {
        let mut st = c.prepare_cached("SELECT n, id FROM items WHERE src = ?1").map_err(ix)?;
        st.query_map([src], |r| Ok((r.get(0)?, r.get(1)?))).map_err(ix)?.collect::<rusqlite::Result<_>>().map_err(ix)?
    };
    for (n, id) in rows {
        c.execute("DELETE FROM fts_bi WHERE rowid = ?1", [n]).map_err(ix)?;
        c.execute("DELETE FROM item_tags WHERE id = ?1", [&id]).map_err(ix)?;
    }
    c.execute("DELETE FROM items WHERE src = ?1", [src]).map_err(ix)?;
    c.execute("DELETE FROM entries WHERE src = ?1", [src]).map_err(ix)?;
    Ok(())
}

fn first_line(s: &str) -> String {
    let l = s.lines().find(|l| !l.trim().is_empty()).unwrap_or("").trim();
    l.chars().take(60).collect()
}

/// `(year, month)` of `.../<YYYY>/<MM>.jsonl`.
fn month_of_entry_file(p: &Path) -> Option<(i32, u32)> {
    let m: u32 = p.file_stem()?.to_str()?.parse().ok()?;
    let y: i32 = p.parent()?.file_name()?.to_str()?.parse().ok()?;
    Some((y, m))
}

struct Cand {
    n: i64,
    kind: String,
    id: String,
    project: String,
    date: Option<String>,
    score: f64,
}

impl Index {
    pub fn open(path: &Path) -> Result<Index> {
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d)?;
        }
        Self::with(Connection::open(path).map_err(ix)?)
    }
    pub fn open_in_memory() -> Result<Index> {
        Self::with(Connection::open_in_memory().map_err(ix)?)
    }
    fn with(conn: Connection) -> Result<Index> {
        conn.execute_batch(SCHEMA).map_err(ix)?;
        Ok(Index { conn })
    }

    /// Bring the index up to date with the files, re-reading only what changed.
    pub fn sync(&self, store: &Store) -> Result<SyncReport> {
        let c = &self.conn;
        let tx = c.unchecked_transaction().map_err(ix)?;
        let mut rep = SyncReport::default();
        let projects = store.projects()?;
        let live: HashSet<&str> = projects.iter().map(|p| p.id.as_str()).collect();

        // Projects that disappeared (deleted or trashed).
        let known: Vec<String> = {
            let mut st = c.prepare("SELECT project FROM items UNION SELECT project FROM files").map_err(ix)?;
            st.query_map([], |r| r.get(0)).map_err(ix)?.collect::<rusqlite::Result<_>>().map_err(ix)?
        };
        for pid in known.iter().filter(|p| !live.contains(p.as_str())) {
            for tbl in ["items", "entries"] {
                let srcs: Vec<String> = {
                    let mut st = c.prepare(&format!("SELECT DISTINCT src FROM {tbl} WHERE project = ?1")).map_err(ix)?;
                    st.query_map([pid], |r| r.get(0)).map_err(ix)?.collect::<rusqlite::Result<_>>().map_err(ix)?
                };
                for s in srcs {
                    remove_src(c, &s)?;
                }
            }
            c.execute("DELETE FROM files WHERE project = ?1", [pid]).map_err(ix)?;
        }

        for p in &projects {
            let pid = p.id.as_str();
            // Small files: always re-read.
            let meta = format!("meta:{pid}");
            remove_src(c, &meta)?;
            add_item(c, &Item { kind: ItemKind::Project, id: pid, project: pid, title: &p.name, body: &p.description, date: Some(p.created), tags: &p.tags, src: &meta })?;
            for m in store.milestones(pid)? {
                add_item(c, &Item { kind: ItemKind::Milestone, id: &m.id, project: pid, title: &m.title, body: "", date: Some(m.created), tags: &m.tags, src: &meta })?;
            }
            for s in store.series_defs(pid)? {
                add_item(c, &Item { kind: ItemKind::Series, id: &s.id, project: pid, title: &s.name, body: &s.unit, date: None, tags: &s.tags, src: &meta })?;
            }

            // Month files: only the changed ones.
            let mut seen: HashSet<String> = HashSet::new();
            let mut files: Vec<(String, std::time::SystemTime, u64, MonthKind)> = Vec::new();
            for (path, mt, size) in store.entry_files(pid)? {
                files.push((format!("entry:{}", path.display()), mt, size, MonthKind::Entry(path)));
            }
            for (folder, ms) in store.feed_folders(pid)? {
                for m in ms {
                    let path = store.root().join("projects").join(pid).join("feed").join(&folder).join(format!("{m}.md"));
                    let Ok(md) = std::fs::metadata(&path) else { continue };
                    let Some((y, mo)) = m.split_once('-').and_then(|(y, mo)| Some((y.parse::<i32>().ok()?, mo.parse::<u32>().ok()?))) else { continue };
                    files.push((format!("feed:{}", path.display()), md.modified()?, md.len(), MonthKind::Feed(folder.clone(), y, mo)));
                }
            }
            for (key, mt, size, kind) in files {
                seen.insert(key.clone());
                let old: Option<(i64, i64)> =
                    c.query_row("SELECT mtime, size FROM files WHERE path = ?1", [&key], |r| Ok((r.get(0)?, r.get(1)?))).ok();
                if old == Some((nanos(mt), size as i64)) {
                    rep.files_skipped += 1;
                    continue;
                }
                remove_src(c, &key)?;
                match kind {
                    MonthKind::Entry(path) => {
                        let Some((y, m)) = month_of_entry_file(&path) else { continue };
                        let first = NaiveDate::from_ymd_opt(y, m, 1).ok_or_else(|| Error::Index(format!("月檔名稱不對：{}", path.display())))?;
                        let last = if m == 12 { NaiveDate::from_ymd_opt(y, 12, 31) } else { NaiveDate::from_ymd_opt(y, m + 1, 1).and_then(|d| d.pred_opt()) }.unwrap_or(first);
                        for e in store.entries(pid, first, last)? {
                            let title = first_line(&e.text);
                            let body = format!("{}\n{}", e.text, e.refs.join(" "));
                            add_item(c, &Item { kind: ItemKind::Entry, id: &e.id, project: pid, title: &title, body: &body, date: Some(e.date), tags: &e.tags, src: &key })?;
                            c.execute(
                                "INSERT INTO entries(id, project, date, time, milestone, src) VALUES (?1,?2,?3,?4,?5,?6)",
                                params![e.id, pid, fmt_date(e.date), e.time.map(|t| t.format("%H:%M:%S").to_string()).unwrap_or_default(), e.milestone, key],
                            )
                            .map_err(ix)?;
                        }
                    }
                    MonthKind::Feed(folder, y, mo) => {
                        use sha2::{Digest, Sha256};
                        let mut ids = HashSet::new();
                        for it in store.feed(pid, &folder, y, mo)? {
                            let h = Sha256::digest(format!("{pid}|{folder}|{}|{:?}|{}|{}", it.date, it.time, it.title, it.url));
                            let id = format!("f_{}", &hex::encode(h)[..16]);
                            if !ids.insert(id.clone()) {
                                continue;
                            }
                            add_item(c, &Item { kind: ItemKind::Feed, id: &id, project: pid, title: &it.title, body: &it.summary, date: Some(it.date), tags: &[], src: &key })?;
                        }
                    }
                }
                c.execute(
                    "INSERT INTO files(path, mtime, size, project) VALUES (?1,?2,?3,?4) ON CONFLICT(path) DO UPDATE SET mtime=excluded.mtime, size=excluded.size, project=excluded.project",
                    params![key, nanos(mt), size as i64, pid],
                )
                .map_err(ix)?;
                rep.files_read += 1;
            }
            // Month files that vanished.
            let gone: Vec<String> = {
                let mut st = c.prepare("SELECT path FROM files WHERE project = ?1").map_err(ix)?;
                st.query_map([pid], |r| r.get::<_, String>(0)).map_err(ix)?.collect::<rusqlite::Result<Vec<_>>>().map_err(ix)?.into_iter().filter(|k| !seen.contains(k)).collect()
            };
            for k in gone {
                remove_src(c, &k)?;
                c.execute("DELETE FROM files WHERE path = ?1", [&k]).map_err(ix)?;
            }
        }
        rep.items = c.query_row("SELECT COUNT(*) FROM items", [], |r| r.get::<_, i64>(0)).map_err(ix)? as usize;
        tx.commit().map_err(ix)?;
        Ok(rep)
    }

    /// Drop everything and read all files again.
    pub fn rebuild(&self, store: &Store) -> Result<SyncReport> {
        let tx = self.conn.unchecked_transaction().map_err(ix)?;
        for t in ["items", "item_tags", "fts_bi", "entries", "files"] {
            self.conn.execute(&format!("DELETE FROM {t}"), []).map_err(ix)?;
        }
        tx.commit().map_err(ix)?;
        self.sync(store)
    }

    /// The SQL conditions every candidate must satisfy (table `items`).
    fn hard(q: &Query, req: &[(String, String)]) -> (String, Vec<Sql>) {
        let mut cl: Vec<String> = Vec::new();
        let mut ps: Vec<Sql> = Vec::new();
        if let Some(p) = q.project {
            cl.push("items.project = ?".into());
            ps.push(p.to_string().into());
        }
        if !q.kinds.is_empty() {
            let list = q.kinds.iter().map(|k| format!("'{}'", k.as_str())).collect::<Vec<_>>().join(",");
            cl.push(format!("items.kind IN ({list})"));
        }
        if let Some(d) = q.from {
            cl.push("items.date >= ?".into());
            ps.push(fmt_date(d).into());
        }
        if let Some(d) = q.to {
            cl.push("items.date <= ?".into());
            ps.push(fmt_date(d).into());
        }
        for (f, k) in req {
            let (sql, p) = Self::tag_cond(f, k);
            cl.push(format!("EXISTS (SELECT 1 FROM item_tags t WHERE t.id = items.id AND {sql})"));
            ps.extend(p);
        }
        (if cl.is_empty() { "1=1".into() } else { cl.join(" AND ") }, ps)
    }

    /// Condition on alias `t`: the key itself or anything under it (`key/…`).
    fn tag_cond(facet_key: &str, key: &str) -> (String, Vec<Sql>) {
        let mut sql = "(t.tag_key = ? OR t.tag_key LIKE ? ESCAPE '\\')".to_string();
        let mut ps: Vec<Sql> = vec![key.to_string().into(), format!("{}/%", like_escape(key)).into()];
        if !facet_key.is_empty() {
            sql.push_str(" AND t.facet_key = ?");
            ps.push(facet_key.to_string().into());
        }
        (sql, ps)
    }

    fn parse_specs(tags: &[String]) -> Vec<(String, String)> {
        tags.iter()
            .filter_map(|t| {
                let (f, text) = split_tag(t);
                let k = tag_key(text);
                (!k.is_empty()).then(|| (f.to_lowercase(), k))
            })
            .collect()
    }

    pub fn search(&self, q: &Query) -> Result<Vec<Hit>> {
        if q.limit == 0 {
            return Ok(vec![]);
        }
        let c = &self.conn;
        let req = Self::parse_specs(q.required_tags);
        let boost = Self::parse_specs(q.boost_tags);
        let toks: Vec<String> = lore_know::tokenize_bilingual(q.text).into_iter().take(48).collect();
        let fts = toks.iter().map(|t| format!("\"{}\"", t.replace('"', "\"\""))).collect::<Vec<_>>().join(" OR ");
        let (hard, hard_ps) = Self::hard(q, &req);
        // With only text to go on, text is the filter; with tags, it only ranks.
        let text_filter = !toks.is_empty() && req.is_empty() && boost.is_empty();
        let text_score = |b: f64| 3.0 * b / (1.0 + b); // < 3, so one boosted tag (4) always wins

        let mut cands: HashMap<i64, Cand> = HashMap::new();
        let from_row = |r: &rusqlite::Row| -> rusqlite::Result<Cand> {
            Ok(Cand { n: r.get(0)?, kind: r.get(1)?, id: r.get(2)?, project: r.get(3)?, date: r.get(4)?, score: 0.0 })
        };
        let fts_sql = format!(
            "SELECT items.n, items.kind, items.id, items.project, items.date, -bm25(fts_bi, 5.0, 1.0) \
             FROM fts_bi JOIN items ON items.n = fts_bi.rowid WHERE fts_bi MATCH ? AND {hard}"
        );
        let mut fts_ps: Vec<Sql> = vec![fts.clone().into()];
        fts_ps.extend(hard_ps.iter().cloned());
        if text_filter {
            let mut st = c.prepare(&fts_sql).map_err(ix)?;
            let rows = st
                .query_map(params_from_iter(fts_ps.iter()), |r| {
                    let mut cd = from_row(r)?;
                    cd.score = text_score(r.get::<_, f64>(5)?.max(0.0));
                    Ok(cd)
                })
                .map_err(ix)?;
            for r in rows {
                let cd = r.map_err(ix)?;
                cands.insert(cd.n, cd);
            }
        } else {
            let mut st = c.prepare(&format!("SELECT items.n, items.kind, items.id, items.project, items.date FROM items WHERE {hard}")).map_err(ix)?;
            let rows = st.query_map(params_from_iter(hard_ps.iter()), from_row).map_err(ix)?;
            for r in rows {
                let cd = r.map_err(ix)?;
                cands.insert(cd.n, cd);
            }
            if !toks.is_empty() && !cands.is_empty() {
                let mut st = c.prepare(&fts_sql).map_err(ix)?;
                let rows = st.query_map(params_from_iter(fts_ps.iter()), |r| Ok((r.get::<_, i64>(0)?, r.get::<_, f64>(5)?))).map_err(ix)?;
                for r in rows {
                    let (n, b) = r.map_err(ix)?;
                    if let Some(cd) = cands.get_mut(&n) {
                        cd.score += text_score(b.max(0.0));
                    }
                }
            }
        }
        for (f, k) in &boost {
            let (cond, cps) = Self::tag_cond(f, k);
            let mut ps = hard_ps.clone();
            ps.extend(cps);
            let sql = format!("SELECT DISTINCT items.n FROM items JOIN item_tags t ON t.id = items.id WHERE {hard} AND {cond}");
            let mut st = c.prepare(&sql).map_err(ix)?;
            let rows = st.query_map(params_from_iter(ps.iter()), |r| r.get::<_, i64>(0)).map_err(ix)?;
            for r in rows {
                if let Some(cd) = cands.get_mut(&r.map_err(ix)?) {
                    cd.score += 4.0;
                }
            }
        }

        // Rank (score, then newest first, then id), keep the top `limit`, hydrate only those.
        let mut v: Vec<Cand> = cands.into_values().collect();
        v.sort_by(|a, b| {
            b.score.partial_cmp(&a.score).unwrap_or(std::cmp::Ordering::Equal).then_with(|| b.date.cmp(&a.date)).then_with(|| b.id.cmp(&a.id))
        });
        v.truncate(q.limit);
        let mut out = Vec::with_capacity(v.len());
        for cd in v {
            let title: String = c.query_row("SELECT title FROM items WHERE n = ?1", [cd.n], |r| r.get(0)).map_err(ix)?;
            out.push(Hit {
                kind: ItemKind::parse(&cd.kind),
                id: cd.id,
                project: cd.project,
                title,
                date: cd.date.and_then(|d| NaiveDate::parse_from_str(&d, "%Y-%m-%d").ok()),
                score: cd.score,
            });
        }
        Ok(out)
    }

    /// Entry ids of a project in a date range, by the `entries` table only (no file reads).
    pub fn entry_ids(&self, project: &str, from: NaiveDate, to: NaiveDate, milestone: Option<&str>) -> Result<Vec<String>> {
        let mut st = self
            .conn
            .prepare(
                "SELECT id FROM entries WHERE project = ?1 AND date >= ?2 AND date <= ?3 AND (?4 IS NULL OR milestone = ?4) ORDER BY date, time, id",
            )
            .map_err(ix)?;
        let rows = st.query_map(params![project, fmt_date(from), fmt_date(to), milestone], |r| r.get(0)).map_err(ix)?;
        rows.collect::<rusqlite::Result<_>>().map_err(ix)
    }

    /// Every distinct tag with its use count, most used first (what `ch-draft` may pick from).
    pub fn tags(&self, limit: usize) -> Result<Vec<(String, u64)>> {
        let mut st = self
            .conn
            .prepare(
                "SELECT MIN(CASE WHEN facet = '' THEN tag ELSE facet || ':' || tag END) AS name, COUNT(DISTINCT id) AS c \
                 FROM item_tags GROUP BY facet_key, tag_key ORDER BY c DESC, name LIMIT ?1",
            )
            .map_err(ix)?;
        let rows = st.query_map([limit as i64], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)? as u64))).map_err(ix)?;
        rows.collect::<rusqlite::Result<_>>().map_err(ix)
    }
}

enum MonthKind {
    Entry(std::path::PathBuf),
    Feed(String, i32, u32),
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::*;
    use chrono::NaiveDate;
    use std::collections::BTreeMap;

    fn d(y: i32, m: u32, day: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, day).unwrap()
    }
    fn setup() -> (tempfile::TempDir, Store) {
        let dir = tempfile::tempdir().unwrap();
        let s = Store::open(dir.path()).unwrap();
        s.put_project(&Project {
            id: "p_a".into(),
            name: "日文 N1".into(),
            description: "學日文".into(),
            tags: vec!["domain:japanese".into()],
            created: d(2026, 12, 1),
            archived: false,
            order: 0,
            anchors: vec![],
            layout: None,
            starter: None,
            intake: None,
        })
        .unwrap();
        (dir, s)
    }
    fn entry(id: &str, date: NaiveDate, text: &str, tags: &[&str]) -> Entry {
        Entry {
            id: id.into(),
            date,
            time: None,
            text: text.into(),
            tags: tags.iter().map(|t| t.to_string()).collect(),
            refs: vec![],
            milestone: None,
            values: BTreeMap::new(),
            origin: Origin::Manual,
        }
    }
    fn strs(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }
    fn ids(h: &[Hit]) -> Vec<&str> {
        h.iter().map(|x| x.id.as_str()).collect()
    }

    #[test]
    fn sync_rereads_only_changed_month() {
        let (_d, s) = setup();
        s.put_entry("p_a", &entry("e_1", d(2026, 3, 5), "march", &[])).unwrap();
        s.put_entry("p_a", &entry("e_2", d(2026, 4, 5), "april", &[])).unwrap();
        let ix = Index::open_in_memory().unwrap();
        let r = ix.sync(&s).unwrap();
        assert_eq!((r.files_read, r.files_skipped), (2, 0));
        let r = ix.sync(&s).unwrap();
        assert_eq!((r.files_read, r.files_skipped), (0, 2));
        s.put_entry("p_a", &entry("e_3", d(2026, 4, 6), "another april entry", &[])).unwrap();
        let r = ix.sync(&s).unwrap();
        assert_eq!((r.files_read, r.files_skipped), (1, 1));
        assert_eq!(r.items, 1 + 3);
        // A month file that vanished takes its items with it.
        std::fs::remove_file(s.root().join("projects/p_a/entries/2026/03.jsonl")).unwrap();
        let r = ix.sync(&s).unwrap();
        assert_eq!((r.files_read, r.items), (0, 3));
        assert!(ix.entry_ids("p_a", d(2026, 1, 1), d(2026, 12, 31), None).unwrap().iter().all(|i| i != "e_1"));
    }

    #[test]
    fn search_tag_first_hard_filter() {
        let (_d, s) = setup();
        s.put_entry("p_a", &entry("e_1", d(2026, 3, 5), "文法 練習", &["domain:grammar"])).unwrap();
        s.put_entry("p_a", &entry("e_2", d(2026, 3, 6), "文法 單字", &["domain:vocab", "kind:drill"])).unwrap();
        s.put_entry("p_a", &entry("e_3", d(2026, 3, 7), "沒有標籤", &[])).unwrap();
        let ix = Index::open_in_memory().unwrap();
        ix.sync(&s).unwrap();
        let req = strs(&["domain:vocab"]);
        let h = ix.search(&Query { required_tags: &req, limit: 10, ..Default::default() }).unwrap();
        assert_eq!(ids(&h), ["e_2"]);
        // facet matters; bare tag matches any facet
        let wrong = strs(&["kind:vocab"]);
        assert!(ix.search(&Query { required_tags: &wrong, limit: 10, ..Default::default() }).unwrap().is_empty());
        let bare = strs(&["Vocab"]);
        assert_eq!(ids(&ix.search(&Query { required_tags: &bare, limit: 10, ..Default::default() }).unwrap()), ["e_2"]);
        // boost ranks, does not filter
        let boost = strs(&["domain:grammar"]);
        let kinds = [ItemKind::Entry];
        let h = ix.search(&Query { kinds: &kinds, boost_tags: &boost, limit: 10, ..Default::default() }).unwrap();
        assert_eq!(h.len(), 3);
        assert_eq!(h[0].id, "e_1");
        assert!(h[0].score >= 4.0 && h[1].score < 4.0);
        // date range + project
        let h = ix.search(&Query { project: Some("p_a"), kinds: &kinds, from: Some(d(2026, 3, 6)), to: Some(d(2026, 3, 6)), limit: 10, ..Default::default() }).unwrap();
        assert_eq!(ids(&h), ["e_2"]);
        assert!(ix.search(&Query { project: Some("p_zzz"), limit: 10, ..Default::default() }).unwrap().is_empty());
    }

    #[test]
    fn search_chinese_and_english() {
        let (_d, s) = setup();
        s.put_entry("p_a", &entry("e_1", d(2026, 3, 5), "今天背了五十個日文單字", &[])).unwrap();
        s.put_entry("p_a", &entry("e_2", d(2026, 3, 6), "Learned Rust ownership and borrowing", &[])).unwrap();
        s.put_entry("p_a", &entry("e_3", d(2026, 3, 7), "去跑步", &[])).unwrap();
        let ix = Index::open_in_memory().unwrap();
        ix.sync(&s).unwrap();
        let kinds = [ItemKind::Entry];
        let q = |text: &str| ix.search(&Query { kinds: &kinds, text, limit: 10, ..Default::default() }).unwrap();
        assert_eq!(ids(&q("單字")), ["e_1"]);
        assert_eq!(ids(&q("OWNERSHIP")), ["e_2"]);
        assert_eq!(ids(&q("rust 跑步")).len(), 2);
        assert!(q("不存在的詞").is_empty());
        // project name is searchable too
        let h = ix.search(&Query { text: "日文", limit: 10, ..Default::default() }).unwrap();
        assert!(h.iter().any(|x| x.kind == ItemKind::Project));
    }

    #[test]
    fn search_limit_strict() {
        let (_d, s) = setup();
        for i in 0..20u32 {
            s.put_entry("p_a", &entry(&format!("e_{i:02}"), d(2026, 3, 1 + i), "same words here", &["domain:x"])).unwrap();
        }
        let ix = Index::open_in_memory().unwrap();
        ix.sync(&s).unwrap();
        let req = strs(&["domain:x"]);
        assert_eq!(ix.search(&Query { required_tags: &req, limit: 5, ..Default::default() }).unwrap().len(), 5);
        assert_eq!(ix.search(&Query { text: "words", limit: 12, ..Default::default() }).unwrap().len(), 12);
        assert!(ix.search(&Query { required_tags: &req, limit: 0, ..Default::default() }).unwrap().is_empty());
        // recency breaks ties: newest first
        let h = ix.search(&Query { required_tags: &req, limit: 2, ..Default::default() }).unwrap();
        assert_eq!(ids(&h), ["e_19", "e_18"]);
    }

    #[test]
    fn entry_ids_without_reading_files() {
        let (_d, s) = setup();
        let mut e = entry("e_1", d(2026, 3, 5), "a", &[]);
        e.milestone = Some("m_x".into());
        s.put_entry("p_a", &e).unwrap();
        s.put_entry("p_a", &entry("e_2", d(2026, 3, 6), "b", &[])).unwrap();
        s.put_entry("p_a", &entry("e_3", d(2026, 5, 6), "c", &[])).unwrap();
        let ix = Index::open_in_memory().unwrap();
        ix.sync(&s).unwrap();
        // Corrupt the files: answering must not touch them.
        for (p, _, _) in s.entry_files("p_a").unwrap() {
            std::fs::write(p, "###").unwrap();
        }
        assert_eq!(ix.entry_ids("p_a", d(2026, 3, 1), d(2026, 3, 31), None).unwrap(), ["e_1", "e_2"]);
        assert_eq!(ix.entry_ids("p_a", d(2026, 3, 1), d(2026, 12, 31), Some("m_x")).unwrap(), ["e_1"]);
        assert!(ix.entry_ids("p_other", d(2026, 1, 1), d(2026, 12, 31), None).unwrap().is_empty());
    }

    #[test]
    fn parent_tag_matches_children() {
        let (_d, s) = setup();
        s.put_entry("p_a", &entry("e_1", d(2026, 3, 5), "a", &["domain:Deep Learning/CNN"])).unwrap();
        s.put_entry("p_a", &entry("e_2", d(2026, 3, 6), "b", &["domain:deep-learning"])).unwrap();
        s.put_entry("p_a", &entry("e_3", d(2026, 3, 7), "c", &["domain:deep-learningx"])).unwrap();
        s.put_entry("p_a", &entry("e_4", d(2026, 3, 8), "d", &["domain:machine_learning"])).unwrap();
        let ix = Index::open_in_memory().unwrap();
        ix.sync(&s).unwrap();
        let q = |t: &[&str]| {
            let req = strs(t);
            let mut v: Vec<String> = ix.search(&Query { required_tags: &req, limit: 10, ..Default::default() }).unwrap().into_iter().map(|h| h.id).collect();
            v.sort();
            v
        };
        assert_eq!(q(&["deep_learning"]), ["e_1", "e_2"]);
        assert_eq!(q(&["domain:deep-learning/cnn"]), ["e_1"]);
        assert_eq!(q(&["Machine Learning"]), ["e_4"]);
        let tags = ix.tags(10).unwrap();
        assert!(tags.iter().any(|(t, c)| t == "domain:japanese" && *c == 1));
        assert_eq!(ix.tags(2).unwrap().len(), 2);
    }

    #[test]
    fn rebuild_equals_sync() {
        let (_d, s) = setup();
        s.put_entry("p_a", &entry("e_1", d(2026, 3, 5), "alpha 單字", &["domain:x"])).unwrap();
        s.put_entry("p_a", &entry("e_2", d(2026, 4, 5), "beta", &["domain:y"])).unwrap();
        s.feed_append("p_a", "news", &[FeedItem { date: d(2026, 4, 1), time: None, title: "headline".into(), summary: "about alpha".into(), url: "https://e.com".into() }]).unwrap();
        s.put_series_defs(
            "p_a",
            &[SeriesDef { id: "s_1".into(), name: "背字".into(), unit: "字".into(), kind: SeriesKind::Count, period: Period::Week, aggregate: Aggregate::Sum, tags: vec!["domain:x".into()] }],
        )
        .unwrap();
        let inc = Index::open_in_memory().unwrap();
        inc.sync(&s).unwrap();
        s.put_entry("p_a", &entry("e_3", d(2026, 3, 9), "gamma alpha extra", &["domain:x", "kind:z"])).unwrap();
        s.delete_entry("p_a", "e_2").unwrap();
        inc.sync(&s).unwrap();
        let full = Index::open_in_memory().unwrap();
        full.sync(&s).unwrap();
        let re = Index::open_in_memory().unwrap();
        re.sync(&s).unwrap();
        let r = re.rebuild(&s).unwrap();
        assert_eq!(r.files_skipped, 0);
        let snap = |ix: &Index| {
            let mut out = Vec::new();
            for text in ["alpha", "單字", "headline", ""] {
                let h = ix.search(&Query { text, limit: 50, ..Default::default() }).unwrap();
                out.push(h.into_iter().map(|x| (x.kind, x.id, x.title, x.score)).collect::<Vec<_>>());
            }
            (out, ix.tags(50).unwrap(), ix.entry_ids("p_a", d(2026, 1, 1), d(2026, 12, 31), None).unwrap())
        };
        assert_eq!(snap(&inc), snap(&full));
        assert_eq!(snap(&re), snap(&full));
        assert_eq!(inc.sync(&s).unwrap().items, full.sync(&s).unwrap().items);
        // trashing a project removes everything of it
        s.trash_project("p_a").unwrap();
        assert_eq!(inc.sync(&s).unwrap().items, 0);
        assert!(inc.tags(10).unwrap().is_empty());
    }

    #[test]
    fn file_index_persists() {
        let (_d, s) = setup();
        s.put_entry("p_a", &entry("e_1", d(2026, 3, 5), "keep", &[])).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub/index.sqlite");
        {
            Index::open(&path).unwrap().sync(&s).unwrap();
        }
        let ix = Index::open(&path).unwrap();
        let r = ix.sync(&s).unwrap();
        assert_eq!((r.files_read, r.files_skipped), (0, 1));
        assert_eq!(ix.entry_ids("p_a", d(2026, 3, 1), d(2026, 3, 31), None).unwrap(), ["e_1"]);
    }
}
