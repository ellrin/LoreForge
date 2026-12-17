//! SQLite index over the items: filter, sort, search, counts. Never the source of truth; it is
//! rebuilt from the items ([`Index::build`]) and kept current by [`Index::upsert`] / [`Index::delete`].
//!
//! Full-text search uses the FTS5 `trigram` tokenizer (CJK has no spaces), as kb-core does;
//! search words shorter than three characters fall back to `LIKE`.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

use rusqlite::types::Value as SqlValue;
use rusqlite::{Connection, params, params_from_iter};
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub use crate::select::tokenize_bilingual;
use crate::select::hits;
use crate::types::*;

const SCHEMA: &str = r#"
DROP TABLE IF EXISTS items; DROP TABLE IF EXISTS item_tags; DROP TABLE IF EXISTS fts; DROP TABLE IF EXISTS fts_bi;
CREATE TABLE items(
  id TEXT PRIMARY KEY, category TEXT NOT NULL, app TEXT NOT NULL, title TEXT NOT NULL, title_key TEXT NOT NULL,
  source TEXT NOT NULL, level TEXT NOT NULL, level_rank INTEGER NOT NULL, entity INTEGER NOT NULL,
  created_at TEXT NOT NULL, updated_at TEXT NOT NULL, used INTEGER NOT NULL, used_at TEXT NOT NULL,
  tag_count INTEGER NOT NULL, body TEXT NOT NULL, triggers_json TEXT NOT NULL, item_json TEXT NOT NULL);
CREATE INDEX items_category ON items(category);
CREATE TABLE item_tags(id TEXT NOT NULL, facet TEXT NOT NULL, tag TEXT NOT NULL, facet_key TEXT NOT NULL, tag_key TEXT NOT NULL);
CREATE INDEX item_tags_id ON item_tags(id);
CREATE INDEX item_tags_ft ON item_tags(facet, tag);
CREATE INDEX item_tags_fk_tk ON item_tags(facet_key, tag_key);
CREATE INDEX item_tags_tk ON item_tags(tag_key);
CREATE VIRTUAL TABLE fts USING fts5(id UNINDEXED, text, tokenize = 'trigram');
CREATE VIRTUAL TABLE fts_bi USING fts5(id UNINDEXED, title_toks, body_toks, tokenize = 'unicode61');
"#;

/// Sort keys of [`Query::sort`]: id and its label. Every key sorts by value, ascending unless
/// [`Query::desc`]; ties by title. For "recent" and "most" keys ask for `desc`.
pub const SORTS: &[(&str, &str)] = &[
    ("title", "名稱"),
    ("created", "最近新增"),
    ("updated", "最近修改"),
    ("used", "使用次數"),
    ("used_at", "最近使用"),
    ("tags", "標籤數"),
    ("level", "階層"),
    ("todo", "待製作在前"),
];

/// What a list asks for. Empty fields do not filter.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Query {
    pub category: Option<String>,
    /// The dashboard section (the category's `app`).
    pub app: Option<String>,
    pub text: String,
    /// Facet → any of these tags; facets all have to match.
    pub tags: BTreeMap<String, Vec<String>>,
    /// `author` · `lore:<app>` · `external:<name>`.
    pub source: Option<String>,
    pub level: Option<String>,
    pub entity: Option<bool>,
    /// One of [`SORTS`]; empty = `title`.
    pub sort: String,
    pub desc: bool,
    /// 0 = no limit.
    pub limit: usize,
    pub offset: usize,
}

/// Structured tag-first bilingual relevance query.
#[derive(Debug, Clone, Default)]
pub struct RelevantQuery<'a> {
    /// Categories to search; empty = all categories.
    pub categories: &'a [&'a str],
    /// Hard filter: item must match every tag (supports `"facet:tag"` or bare `"tag"`).
    pub required_tags: &'a [&'a str],
    /// Soft boost (highest weight in ranking; supports `"facet:tag"` or bare `"tag"`).
    pub boost_tags: &'a [&'a str],
    /// Bilingual EN + CJK text query.
    pub query_text: &'a str,
    /// Skip `entity == false` reference stubs when true.
    pub only_entities: bool,
    /// Strict Top-K cap (e.g. 12). 0 returns empty.
    pub limit: usize,
}

/// One ranked item returned by [`Index::query_relevant`] / [`crate::hub::Hub::query_relevant`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScoredItem {
    pub item: Item,
    pub score: f64,
    pub matched_tags: Vec<String>,
    pub why: Vec<String>,
}

/// Numbers of one category.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Count {
    pub category: String,
    pub total: usize,
    /// Drawable / ordinary items (`entity`).
    pub entities: usize,
    /// To-be-made references (`!entity`).
    pub references: usize,
    /// Source key (as in [`Query::source`]) → items.
    pub by_source: BTreeMap<String, usize>,
    /// Figure level → items (items without a level are not counted).
    pub by_level: BTreeMap<String, usize>,
}

fn db<T>(r: rusqlite::Result<T>) -> Result<T> {
    r.map_err(|e| KnowError::Other(format!("索引出錯：{e}")))
}

fn source_key(s: &Source) -> String {
    if s.kind == "author" { "author".into() } else { format!("{}:{}", s.kind, s.name) }
}

fn level_rank(l: &str) -> i64 {
    match l {
        level::COMPONENT => 0,
        level::MODULE => 1,
        level::FIGURE => 2,
        _ => 3,
    }
}

fn walk_json_strings(v: &Value, out: &mut Vec<String>) {
    match v {
        Value::String(s) => out.push(s.clone()),
        Value::Array(a) => a.iter().for_each(|x| walk_json_strings(x, out)),
        Value::Object(o) => o.values().for_each(|x| walk_json_strings(x, out)),
        _ => {}
    }
}

/// Everything a search looks at: title, string field values, tags, triggers.
fn search_text(i: &Item) -> String {
    let mut parts = vec![i.title.clone()];
    i.fields.values().for_each(|v| walk_json_strings(v, &mut parts));
    parts.extend(i.all_tags().into_iter().map(String::from));
    parts.extend(i.triggers.iter().cloned());
    parts.join("\n")
}

/// Body text excluding the title (fields, tags, triggers) for weighted bilingual FTS5.
fn search_body_only(i: &Item) -> String {
    let mut parts = vec![];
    i.fields.values().for_each(|v| walk_json_strings(v, &mut parts));
    parts.extend(i.all_tags().into_iter().map(String::from));
    parts.extend(i.triggers.iter().cloned());
    parts.join("\n")
}

fn like_escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_")
}

/// Parse `"facet:tag"` or bare `"tag"` into `(Option<facet>, tag)`.
fn parse_tag_spec(spec: &str) -> Option<(Option<&str>, &str)> {
    let s = spec.trim();
    if s.is_empty() {
        return None;
    }
    if let Some((f, t)) = s.split_once(':') {
        let (f, t) = (f.trim(), t.trim());
        if !f.is_empty() && !t.is_empty() {
            return Some((Some(f), t));
        }
        if !t.is_empty() {
            return Some((None, t));
        }
        return None;
    }
    Some((None, s))
}

/// Normalize `(category, id)` into a full `<category>:<local>` id.
/// Accepts either local id (`"P012"`) or already-prefixed full id (`"pc.patterns:P012"`).
pub(crate) fn normalize_ref(category: &str, id: &str) -> Option<(String, String)> {
    let cat = category.trim();
    let raw = id.trim();
    if cat.is_empty() || raw.is_empty() {
        return None;
    }
    let local = raw.strip_prefix(&format!("{cat}:")).unwrap_or(raw).trim();
    if local.is_empty() || local.starts_with('.') || local.contains(['/', '\\', '\0', ':']) {
        return None;
    }
    if cat.starts_with('.') || cat.contains(['/', '\\', '\0']) {
        return None;
    }
    Some((cat.to_string(), local.to_string()))
}

/// The index.
pub struct Index {
    conn: Connection,
    /// Category id → section, for items of known categories.
    apps: HashMap<String, String>,
    order: Vec<String>,
}

impl Index {
    fn with(conn: Connection) -> Result<Index> {
        db(conn.execute_batch(SCHEMA))?;
        Ok(Index { conn, apps: HashMap::new(), order: vec![] })
    }

    /// An empty index in a file (rebuilt from scratch each time it is opened: it is only a cache).
    pub fn open(path: &Path) -> Result<Index> {
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d)?;
        }
        Index::with(db(Connection::open(path))?)
    }

    /// An index in memory holding `items`.
    pub fn build(items: &[Item], categories: &[Category]) -> Result<Index> {
        let mut ix = Index::with(db(Connection::open_in_memory())?)?;
        ix.rebuild(items, categories)?;
        Ok(ix)
    }

    /// Replace everything with `items`.
    pub fn rebuild(&mut self, items: &[Item], categories: &[Category]) -> Result<()> {
        db(self.conn.execute_batch(SCHEMA))?;
        self.apps = categories.iter().map(|c| (c.id.clone(), c.app.clone())).collect();
        self.order = categories.iter().map(|c| c.id.clone()).collect();
        let tx = db(self.conn.unchecked_transaction())?;
        for i in items {
            self.write(i)?;
        }
        db(tx.commit())
    }

    fn app_of(&self, category: &str) -> String {
        self.apps.get(category).cloned().unwrap_or_else(|| category.split('.').next().unwrap_or("").to_string())
    }

    fn write(&self, i: &Item) -> Result<()> {
        let body = search_text(i);
        let title_toks = tokenize_bilingual(&i.title).join(" ");
        let body_toks = tokenize_bilingual(&search_body_only(i)).join(" ");
        let triggers_json = serde_json::to_string(&i.triggers).unwrap_or_else(|_| "[]".into());
        let item_json = serde_json::to_string(i).map_err(|e| KnowError::Other(format!("索引序列化失敗：{e}")))?;
        db(self.conn.execute("DELETE FROM items WHERE id = ?1", [&i.id]))?;
        db(self.conn.execute("DELETE FROM item_tags WHERE id = ?1", [&i.id]))?;
        db(self.conn.execute("DELETE FROM fts WHERE id = ?1", [&i.id]))?;
        db(self.conn.execute("DELETE FROM fts_bi WHERE id = ?1", [&i.id]))?;
        db(self.conn.execute(
            "INSERT INTO items(id, category, app, title, title_key, source, level, level_rank, entity, created_at, updated_at, used, used_at, tag_count, body, triggers_json, item_json)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17)",
            params![
                i.id,
                i.category,
                self.app_of(&i.category),
                i.title,
                i.title.to_lowercase(),
                source_key(&i.source),
                i.level,
                level_rank(&i.level),
                i.entity as i64,
                i.created_at,
                i.updated_at,
                i.used as i64,
                i.used_at,
                i.all_tags().len() as i64,
                body,
                triggers_json,
                item_json
            ],
        ))?;
        for (f, tags) in &i.tags {
            let f_key = f.to_lowercase();
            for t in tags {
                let t_key = t.to_lowercase();
                db(self.conn.execute(
                    "INSERT INTO item_tags(id, facet, tag, facet_key, tag_key) VALUES (?1,?2,?3,?4,?5)",
                    params![i.id, f, t, f_key, t_key],
                ))?;
            }
        }
        db(self.conn.execute("INSERT INTO fts(id, text) VALUES (?1,?2)", params![i.id, body]))?;
        db(self.conn.execute("INSERT INTO fts_bi(id, title_toks, body_toks) VALUES (?1,?2,?3)", params![i.id, title_toks, body_toks]))?;
        Ok(())
    }

    /// Add the item or replace the one with its id.
    pub fn upsert(&self, i: &Item) -> Result<()> {
        let tx = db(self.conn.unchecked_transaction())?;
        self.write(i)?;
        db(tx.commit())
    }

    pub fn delete(&self, id: &str) -> Result<()> {
        db(self.conn.execute("DELETE FROM items WHERE id = ?1", [id]))?;
        db(self.conn.execute("DELETE FROM item_tags WHERE id = ?1", [id]))?;
        db(self.conn.execute("DELETE FROM fts WHERE id = ?1", [id]))?;
        db(self.conn.execute("DELETE FROM fts_bi WHERE id = ?1", [id]))?;
        Ok(())
    }

    /// True when `id` is currently present in the index.
    pub fn contains_id(&self, id: &str) -> bool {
        self.conn
            .query_row("SELECT 1 FROM items WHERE id = ?1", [id], |_| Ok(()))
            .is_ok()
    }

    /// Update `used` and `used_at` in SQLite (columns and cached `item_json`). Returns `true` if updated.
    pub(crate) fn set_used(&self, id: &str, used: u64, used_at: &str) -> Result<bool> {
        let raw: Option<String> = match self.conn.query_row("SELECT item_json FROM items WHERE id = ?1", [id], |r| r.get(0)) {
            Ok(s) => Some(s),
            Err(rusqlite::Error::QueryReturnedNoRows) => None,
            Err(e) => return Err(KnowError::Other(format!("索引出錯：{e}"))),
        };
        let Some(raw) = raw else { return Ok(false) };
        let new_json = match serde_json::from_str::<Item>(&raw) {
            Ok(mut item) => {
                item.used = used;
                item.used_at = used_at.to_string();
                serde_json::to_string(&item).unwrap_or(raw)
            }
            Err(_) => raw,
        };
        let n = db(self.conn.execute(
            "UPDATE items SET used = ?1, used_at = ?2, item_json = ?3 WHERE id = ?4",
            params![used as i64, used_at, new_json, id],
        ))?;
        Ok(n > 0)
    }

    /// Increment `used` and update `used_at` in the in-memory/SQLite index for `(category, id)` pairs.
    /// Non-fatal for missing or invalid entries; returns how many entries were updated.
    pub fn record_used(&self, refs: &[(&str, &str)]) -> Result<usize> {
        if refs.is_empty() {
            return Ok(0);
        }
        let stamp = now();
        let mut updated = 0usize;
        let tx = db(self.conn.unchecked_transaction())?;
        for &(cat, raw_id) in refs {
            let Some((c, local)) = normalize_ref(cat, raw_id) else { continue };
            let id = item_id(&c, &local);
            let cur: Option<i64> = match self.conn.query_row("SELECT used FROM items WHERE id = ?1", [&id], |r| r.get(0)) {
                Ok(u) => Some(u),
                Err(rusqlite::Error::QueryReturnedNoRows) => None,
                Err(e) => return Err(KnowError::Other(format!("索引出錯：{e}"))),
            };
            if let Some(u) = cur {
                let next = (u.max(0) as u64) + 1;
                if self.set_used(&id, next, &stamp)? {
                    updated += 1;
                }
            }
        }
        db(tx.commit())?;
        Ok(updated)
    }

    fn filter(q: &Query) -> (String, Vec<SqlValue>) {
        let mut w: Vec<String> = vec![];
        let mut p: Vec<SqlValue> = vec![];
        let mut add = |clause: &str, v: SqlValue| {
            w.push(clause.to_string());
            p.push(v);
        };
        if let Some(c) = &q.category {
            add("category = ?", c.clone().into());
        }
        if let Some(a) = &q.app {
            add("app = ?", a.clone().into());
        }
        if let Some(s) = &q.source {
            add("source = ?", s.clone().into());
        }
        if let Some(l) = &q.level {
            add("level = ?", l.clone().into());
        }
        if let Some(e) = q.entity {
            add("entity = ?", (e as i64).into());
        }
        for (facet, tags) in &q.tags {
            if tags.is_empty() {
                continue;
            }
            let marks = vec!["?"; tags.len()].join(",");
            w.push(format!("EXISTS (SELECT 1 FROM item_tags t WHERE t.id = items.id AND t.facet = ? AND t.tag IN ({marks}))"));
            p.push(facet.clone().into());
            p.extend(tags.iter().map(|t| SqlValue::from(t.clone())));
        }
        for word in q.text.split_whitespace() {
            if word.chars().count() >= 3 {
                w.push("id IN (SELECT id FROM fts WHERE fts MATCH ?)".into());
                p.push(format!("\"{}\"", word.replace('"', "\"\"")).into());
            } else {
                w.push("body LIKE ? ESCAPE '\\'".into());
                p.push(format!("%{}%", like_escape(word)).into());
            }
        }
        let sql = if w.is_empty() { String::new() } else { format!(" WHERE {}", w.join(" AND ")) };
        (sql, p)
    }

    /// Matching item ids in order, and how many match before `limit` / `offset`.
    pub fn query(&self, q: &Query) -> Result<(Vec<String>, usize)> {
        let key = if q.sort.is_empty() { "title" } else { q.sort.as_str() };
        let col = match key {
            "title" => "title_key",
            "created" => "created_at",
            "updated" => "updated_at",
            "used" => "used",
            "used_at" => "used_at",
            "tags" => "tag_count",
            "level" => "level_rank",
            "todo" => "entity",
            other => return Err(KnowError::Invalid(format!("不認得的排序「{other}」"))),
        };
        let (wh, mut params) = Index::filter(q);
        let total: i64 = db(self.conn.query_row(&format!("SELECT COUNT(*) FROM items{wh}"), params_from_iter(params.iter()), |r| r.get(0)))?;
        let dir = if q.desc { "DESC" } else { "ASC" };
        let mut sql = format!("SELECT id FROM items{wh} ORDER BY {col} {dir}, title_key ASC, id ASC");
        if q.limit > 0 {
            sql.push_str(" LIMIT ? OFFSET ?");
            params.push((q.limit as i64).into());
            params.push((q.offset as i64).into());
        } else if q.offset > 0 {
            sql.push_str(" LIMIT -1 OFFSET ?");
            params.push((q.offset as i64).into());
        }
        let mut st = db(self.conn.prepare(&sql))?;
        let rows = db(st.query_map(params_from_iter(params.iter()), |r| r.get::<_, String>(0)))?;
        let ids = db(rows.collect::<rusqlite::Result<Vec<_>>>())?;
        Ok((ids, total as usize))
    }

    fn relevant_hard_filter(q: &RelevantQuery) -> (Vec<String>, Vec<SqlValue>) {
        let mut clauses: Vec<String> = Vec::new();
        let mut params: Vec<SqlValue> = Vec::new();

        let cats: Vec<&str> = q.categories.iter().map(|s| s.trim()).filter(|s| !s.is_empty()).collect();
        if !cats.is_empty() {
            let marks = vec!["?"; cats.len()].join(",");
            clauses.push(format!("items.category IN ({marks})"));
            params.extend(cats.into_iter().map(|c| SqlValue::from(c.to_string())));
        }
        if q.only_entities {
            clauses.push("items.entity = 1".into());
        }
        // Materialize matching IDs once per tag. Correlated EXISTS scans
        // repeated the same facet/prefix search for every candidate.
        for req in q.required_tags {
            let Some((opt_facet, tag)) = parse_tag_spec(req) else { continue };
            let tag_key = tag.to_lowercase();
            let prefix = format!("{}/%", like_escape(&tag_key));
            if let Some(facet) = opt_facet {
                clauses.push(
                    "items.id IN (SELECT t.id FROM item_tags t WHERE t.facet_key = ? AND (t.tag_key = ? OR t.tag_key LIKE ? ESCAPE '\\'))"
                        .into(),
                );
                params.push(facet.to_lowercase().into());
                params.push(tag_key.into());
                params.push(prefix.into());
            } else {
                clauses.push(
                    "items.id IN (SELECT t.id FROM item_tags t WHERE (t.tag_key = ? OR t.tag_key LIKE ? ESCAPE '\\'))"
                        .into(),
                );
                params.push(tag_key.into());
                params.push(prefix.into());
            }
        }
        (clauses, params)
    }

    /// Tag-first bilingual Top-K relevance search.
    ///
    /// Hard-filters by `categories`, `only_entities`, and `required_tags` inside SQLite first,
    /// then scores surviving candidates by:
    /// 1. `boost_tags` match (highest weight),
    /// 2. `triggers` match,
    /// 3. bilingual FTS5 BM25 + token overlap on title/summary/body,
    /// 4. logarithmic usage feedback boost `(used as f64 + 1.0).ln() * 0.35`.
    ///
    /// Hydrates full [`Item`] payloads only for the winning `<= q.limit` rows.
    pub fn query_relevant(&self, q: &RelevantQuery) -> Result<Vec<ScoredItem>> {
        if q.limit == 0 {
            return Ok(vec![]);
        }

        let (hard_clauses, hard_params) = Self::relevant_hard_filter(q);
        let hard_where = if hard_clauses.is_empty() {
            String::new()
        } else {
            format!(" WHERE {}", hard_clauses.join(" AND "))
        };

        struct Cand {
            id: String,
            title_key: String,
            used: u64,
            triggers_json: String,
        }

        // Stage 1: hard-filtered lightweight candidate projection (no item_json loaded yet).
        let cands: Vec<Cand> = {
            let sql = format!("SELECT items.id, items.title_key, items.used, items.triggers_json FROM items{hard_where}");
            let mut st = db(self.conn.prepare(&sql))?;
            let rows = db(st.query_map(params_from_iter(hard_params.iter()), |r| {
                Ok(Cand {
                    id: r.get(0)?,
                    title_key: r.get(1)?,
                    used: r.get::<_, i64>(2)?.max(0) as u64,
                    triggers_json: r.get(3)?,
                })
            }))?;
            db(rows.collect::<rusqlite::Result<Vec<_>>>())?
        };
        if cands.is_empty() {
            return Ok(vec![]);
        }

        // Load tags for surviving candidates in one indexed join.
        let mut tags_by_id: HashMap<String, Vec<(String, String, String, String)>> = HashMap::new();
        {
            let sql = format!(
                "SELECT t.id, t.facet, t.tag, t.facet_key, t.tag_key FROM item_tags t JOIN items ON items.id = t.id{hard_where}"
            );
            let mut st = db(self.conn.prepare(&sql))?;
            let rows = db(st.query_map(params_from_iter(hard_params.iter()), |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                ))
            }))?;
            for row in rows {
                let (id, facet, tag, fk, tk) = db(row)?;
                tags_by_id.entry(id).or_default().push((facet, tag, fk, tk));
            }
        }

        // Stage 2: bilingual FTS5 BM25 + token overlap over surviving candidates.
        let query_text = q.query_text.trim();
        let query_toks = tokenize_bilingual(query_text);
        let query_tok_set: HashSet<&str> = query_toks.iter().map(String::as_str).collect();
        let mut fts_map: HashMap<String, (f64, usize, usize)> = HashMap::new();

        if !query_toks.is_empty() {
            let fts_expr = query_toks
                .iter()
                .take(48)
                .map(|t| format!("\"{}\"", t.replace('"', "\"\"")))
                .collect::<Vec<_>>()
                .join(" OR ");

            let mut fts_params: Vec<SqlValue> = Vec::with_capacity(hard_params.len() + 1);
            fts_params.push(fts_expr.into());
            fts_params.extend(hard_params.iter().cloned());

            let extra_and = if hard_clauses.is_empty() {
                String::new()
            } else {
                format!(" AND {}", hard_clauses.join(" AND "))
            };
            let sql = format!(
                "SELECT fts_bi.id, -bm25(fts_bi, 0.0, 2.5, 1.0), fts_bi.title_toks, fts_bi.body_toks \
                 FROM fts_bi JOIN items ON items.id = fts_bi.id \
                 WHERE fts_bi MATCH ?{extra_and}"
            );
            let mut st = db(self.conn.prepare(&sql))?;
            let rows = db(st.query_map(params_from_iter(fts_params.iter()), |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, f64>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                ))
            }))?;
            for row in rows {
                let (id, bm25_pos, title_toks, body_toks) = db(row)?;
                let title_hits = title_toks.split_whitespace().filter(|t| query_tok_set.contains(t)).count();
                let body_hits = body_toks.split_whitespace().filter(|t| query_tok_set.contains(t)).count();
                fts_map.insert(id, (bm25_pos, title_hits, body_hits));
            }
        }

        // Pre-parse tag specs once.
        let parse_specs = |specs: &[&str]| -> Vec<(Option<String>, String, String)> {
            specs
                .iter()
                .filter_map(|s| {
                    let (f, t) = parse_tag_spec(s)?;
                    Some((f.map(|x| x.to_lowercase()), t.to_lowercase(), s.trim().to_string()))
                })
                .collect()
        };
        let req_specs = parse_specs(q.required_tags);
        let boost_specs = parse_specs(q.boost_tags);

        let match_tag = |item_tags: &[(String, String, String, String)],
                         opt_f: &Option<String>,
                         t_key: &str|
         -> Option<(u8, String)> {
            let prefix = format!("{t_key}/");
            let mut best: Option<(u8, String)> = None;
            for (facet, tag, fk, tk) in item_tags {
                if let Some(want_f) = opt_f {
                    if fk != want_f {
                        continue;
                    }
                }
                let strength = if tk == t_key {
                    if opt_f.is_some() { 3 } else { 2 }
                } else if tk.starts_with(&prefix) {
                    1
                } else {
                    0
                };
                if strength > 0 && best.as_ref().is_none_or(|(b, _)| strength > *b) {
                    best = Some((strength, format!("{facet}:{tag}")));
                }
            }
            best
        };

        // Stage 3: score surviving candidates.
        struct Ranked {
            id: String,
            title_key: String,
            used: u64,
            score: f64,
            matched_tags: Vec<String>,
            why: Vec<String>,
        }

        let mut ranked: Vec<Ranked> = Vec::with_capacity(cands.len());
        let denom = query_toks.len().max(1) as f64;

        for cand in cands {
            let item_tags = tags_by_id.get(&cand.id).map(Vec::as_slice).unwrap_or(&[]);
            let mut matched_tags: Vec<String> = Vec::new();
            let mut why: Vec<String> = Vec::new();
            let mut push_tag = |t: String| {
                if !matched_tags.contains(&t) {
                    matched_tags.push(t);
                }
            };

            // Record required tag matches for transparency.
            for (opt_f, t_key, _) in &req_specs {
                if let Some((_, canon)) = match_tag(item_tags, opt_f, t_key) {
                    push_tag(canon);
                }
            }

            // 1. Boost tags (highest weight).
            let mut boost_tag_score = 0.0_f64;
            for (opt_f, t_key, display) in &boost_specs {
                if let Some((strength, canon)) = match_tag(item_tags, opt_f, t_key) {
                    boost_tag_score += match strength {
                        3 => 8.0,
                        2 => 6.5,
                        _ => 4.5,
                    };
                    push_tag(canon);
                    why.push(format!("tag:{display}"));
                }
            }

            // 2. Triggers match.
            let mut trigger_score = 0.0_f64;
            if !query_text.is_empty() && cand.triggers_json != "[]" {
                if let Ok(triggers) = serde_json::from_str::<Vec<String>>(&cand.triggers_json) {
                    for trig in triggers {
                        let h = hits(query_text, &trig);
                        if h > 0 {
                            trigger_score += 4.0 + (h as f64).ln().min(1.5);
                            why.push(format!("trigger:{}", trig.trim()));
                        }
                    }
                }
            }

            // 3. Bilingual FTS5 BM25 + token overlap + direct tag-in-query match.
            let mut text_score = 0.0_f64;
            if let Some(&(bm25_pos, title_hits, body_hits)) = fts_map.get(&cand.id) {
                let bm25_part = (1.0 + bm25_pos.max(0.0)).ln() * 2.0;
                let overlap_part = (title_hits as f64) * 1.5 + ((body_hits as f64) / denom) * 2.5;
                let fts_total = bm25_part + overlap_part;
                if fts_total > 0.0 {
                    text_score += fts_total;
                    why.push(format!("fts:{fts_total:.2}"));
                }
            }
            if !query_text.is_empty() {
                let mut tag_query_hits = 0usize;
                for (facet, tag, _, _) in item_tags {
                    if tag.chars().count() >= 2 && hits(query_text, tag) > 0 {
                        push_tag(format!("{facet}:{tag}"));
                        if tag_query_hits < 2 {
                            text_score += 1.5;
                            why.push(format!("tag_query:{tag}"));
                            tag_query_hits += 1;
                        }
                    }
                }
            }

            let relevance = boost_tag_score + trigger_score + text_score;
            if !query_text.is_empty() && req_specs.is_empty() && relevance <= 0.0 {
                continue;
            }

            // 4. Logarithmic usage feedback boost (gentle, never drowns relevance).
            let usage_boost = ((cand.used as f64) + 1.0).ln() * 0.35;
            if cand.used > 0 {
                why.push(format!("used:{}", cand.used));
            }

            ranked.push(Ranked {
                id: cand.id,
                title_key: cand.title_key,
                used: cand.used,
                score: relevance + usage_boost,
                matched_tags,
                why,
            });
        }

        ranked.sort_by(|a, b| {
            b.score
                .total_cmp(&a.score)
                .then(b.used.cmp(&a.used))
                .then_with(|| a.title_key.cmp(&b.title_key))
                .then_with(|| a.id.cmp(&b.id))
        });
        ranked.truncate(q.limit);

        // Stage 4: hydrate full Item payloads ONLY for the Top-K winners.
        let mut st = db(self.conn.prepare("SELECT item_json FROM items WHERE id = ?1"))?;
        let mut out: Vec<ScoredItem> = Vec::with_capacity(ranked.len());
        for r in ranked {
            let raw: String = db(st.query_row([&r.id], |row| row.get(0)))?;
            let item: Item = serde_json::from_str(&raw)
                .map_err(|e| KnowError::Other(format!("索引反序列化失敗（{}）：{e}", r.id)))?;
            out.push(ScoredItem {
                item,
                score: r.score,
                matched_tags: r.matched_tags,
                why: r.why,
            });
        }
        Ok(out)
    }

    /// One [`Count`] per category the index was built with (in that order; empty ones too), then
    /// any other category that has items.
    pub fn counts(&self) -> Result<Vec<Count>> {
        let mut by: BTreeMap<String, Count> = BTreeMap::new();
        let mut st = db(self.conn.prepare("SELECT category, entity, source, level FROM items"))?;
        let rows = db(st.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?))))?;
        for row in rows {
            let (c, entity, source, level) = db(row)?;
            let n = by.entry(c.clone()).or_insert_with(|| Count { category: c, ..Default::default() });
            n.total += 1;
            if entity != 0 { n.entities += 1 } else { n.references += 1 }
            *n.by_source.entry(source).or_default() += 1;
            if !level.is_empty() {
                *n.by_level.entry(level).or_default() += 1;
            }
        }
        let mut out: Vec<Count> = vec![];
        for c in &self.order {
            out.push(by.remove(c).unwrap_or_else(|| Count { category: c.clone(), ..Default::default() }));
        }
        out.extend(by.into_values());
        Ok(out)
    }

    /// Facet → tag → number of items, over one category or all.
    pub fn tag_counts(&self, category: Option<&str>) -> Result<BTreeMap<String, BTreeMap<String, usize>>> {
        let mut out: BTreeMap<String, BTreeMap<String, usize>> = BTreeMap::new();
        let (sql, p): (&str, Vec<SqlValue>) = match category {
            Some(c) => ("SELECT t.facet, t.tag, COUNT(*) FROM item_tags t JOIN items i ON i.id = t.id WHERE i.category = ? GROUP BY t.facet, t.tag", vec![c.to_string().into()]),
            None => ("SELECT facet, tag, COUNT(*) FROM item_tags GROUP BY facet, tag", vec![]),
        };
        let mut st = db(self.conn.prepare(sql))?;
        let rows = db(st.query_map(params_from_iter(p.iter()), |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?))))?;
        for row in rows {
            let (f, t, n) = db(row)?;
            out.entry(f).or_default().insert(t, n as usize);
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cat(id: &str, app: &str, format: &str) -> Category {
        Category { id: id.into(), label: id.into(), app: app.into(), format: format.into(), origin: "lore".into(), writable: true, ..Default::default() }
    }

    fn cats() -> Vec<Category> {
        vec![cat("pc.patterns", "pc", format::PATTERN), cat("sc.figures", "sc", format::FIGURE), cat("my.notes", "my", format::NOTE)]
    }

    #[allow(clippy::too_many_arguments)]
    fn it(category: &str, local: &str, title: &str, source: Source, created: &str, updated: &str, used: u64, used_at: &str) -> Item {
        let mut i = Item::new(category, "x", title, source);
        i.id = item_id(category, local);
        i.created_at = created.into();
        i.updated_at = updated.into();
        i.used = used;
        i.used_at = used_at.into();
        i
    }

    fn sample() -> Vec<Item> {
        let mut a = it("my.notes", "a", "banana", Source::author(), "2026-01-03", "2026-01-01", 5, "2026-02-01");
        a.tag(facet::USE, "paper").tag(facet::USE, "slide").tag(facet::KIND, "timeline");
        let mut b = it("my.notes", "b", "Apple", Source::lore("pc"), "2026-01-01", "2026-01-03", 0, "");
        b.tag(facet::USE, "paper");
        let c = it("my.notes", "c", "cherry", Source::external("acme"), "2026-01-02", "2026-01-02", 9, "2026-01-15");
        let mut d = it("sc.figures", "d", "encoder", Source::lore("sc"), "2026-01-04", "2026-01-04", 1, "2026-03-01");
        d.level = level::MODULE.into();
        d.tag(facet::DOMAIN, "ml");
        let mut e = it("sc.figures", "e", "conv", Source::lore("sc"), "2026-01-05", "2026-01-05", 2, "2026-01-01");
        e.level = level::COMPONENT.into();
        e.entity = false;
        e.tag(facet::DOMAIN, "ml").tag(facet::DOMAIN, "web");
        let mut f = it("sc.figures", "f", "method", Source::lore("sc"), "2026-01-06", "2026-01-06", 0, "");
        f.level = level::FIGURE.into();
        vec![a, b, c, d, e, f]
    }

    fn ids(ix: &Index, q: Query) -> Vec<String> {
        ix.query(&q).unwrap().0.into_iter().map(|s| s.rsplit(':').next().unwrap().to_string()).collect()
    }

    fn sorted(ix: &Index, sort: &str, desc: bool) -> Vec<String> {
        ids(ix, Query { category: None, sort: sort.into(), desc, ..Default::default() })
    }

    #[test]
    fn every_sort_key_orders_as_documented() {
        let ix = Index::build(&sample(), &cats()).unwrap();
        assert_eq!(SORTS.len(), 8);
        // title: case-insensitive; ties never needed here
        assert_eq!(sorted(&ix, "title", false), ["b", "a", "c", "e", "d", "f"]);
        assert_eq!(sorted(&ix, "", false), sorted(&ix, "title", false));
        assert_eq!(sorted(&ix, "title", true), ["f", "d", "e", "c", "a", "b"]);
        // dates: ascending = oldest first; desc = the most recent first
        assert_eq!(sorted(&ix, "created", true), ["f", "e", "d", "a", "c", "b"]);
        assert_eq!(sorted(&ix, "updated", true), ["f", "e", "d", "b", "c", "a"]);
        assert_eq!(sorted(&ix, "created", false)[0], "b");
        // use count and last use (never used = empty = first when ascending)
        assert_eq!(sorted(&ix, "used", true), ["c", "a", "e", "d", "b", "f"]);
        assert_eq!(sorted(&ix, "used_at", true), ["d", "a", "c", "e", "b", "f"]);
        // tags: fewest first
        assert_eq!(sorted(&ix, "tags", false), ["c", "f", "b", "d", "e", "a"]);
        assert_eq!(sorted(&ix, "tags", true)[0], "a");
        // level: component < module < figure < no level
        assert_eq!(&sorted(&ix, "level", false)[..3], ["e", "d", "f"]);
        assert_eq!(&sorted(&ix, "level", true)[3..], ["f", "d", "e"]);
        // todo: references first
        assert_eq!(sorted(&ix, "todo", false)[0], "e");
        assert_eq!(sorted(&ix, "todo", true)[5], "e");
        assert!(matches!(ix.query(&Query { sort: "nope".into(), ..Default::default() }), Err(KnowError::Invalid(_))));
        // limit and offset, with the total before them
        let (page, total) = ix.query(&Query { sort: "title".into(), limit: 2, offset: 1, ..Default::default() }).unwrap();
        assert_eq!((page, total), (vec!["my.notes:a".to_string(), "my.notes:c".to_string()], 6));
        let (rest, _) = ix.query(&Query { offset: 4, ..Default::default() }).unwrap();
        assert_eq!(rest.len(), 2);
    }

    #[test]
    fn filters_by_category_tags_source_level_and_entity() {
        let ix = Index::build(&sample(), &cats()).unwrap();
        let q = |f: &dyn Fn(&mut Query)| {
            let mut q = Query { sort: "title".into(), ..Default::default() };
            f(&mut q);
            ids(&ix, q)
        };
        assert_eq!(q(&|q| q.category = Some("sc.figures".into())), ["e", "d", "f"]);
        assert_eq!(q(&|q| q.app = Some("my".into())), ["b", "a", "c"]);
        // any of the tags within a facet, all facets
        assert_eq!(q(&|q| { q.tags.insert(facet::USE.into(), vec!["paper".into(), "book".into()]); }), ["b", "a"]);
        assert_eq!(q(&|q| {
            q.tags.insert(facet::USE.into(), vec!["paper".into()]);
            q.tags.insert(facet::KIND.into(), vec!["timeline".into()]);
        }), ["a"]);
        assert_eq!(q(&|q| { q.tags.insert(facet::USE.into(), vec![]); }).len(), 6);
        assert_eq!(q(&|q| q.source = Some("author".into())), ["a"]);
        assert_eq!(q(&|q| q.source = Some("lore:pc".into())), ["b"]);
        assert_eq!(q(&|q| q.source = Some("external:acme".into())), ["c"]);
        assert_eq!(q(&|q| q.level = Some(level::MODULE.into())), ["d"]);
        assert_eq!(q(&|q| q.entity = Some(false)), ["e"]);
        assert_eq!(q(&|q| { q.entity = Some(true); q.category = Some("sc.figures".into()); }), ["d", "f"]);
        assert_eq!(q(&|q| { q.category = Some("my.notes".into()); q.source = Some("lore:sc".into()); }).len(), 0);
    }

    #[test]
    fn search_finds_latin_and_cjk_text_and_short_queries() {
        let mut a = it("my.notes", "a", "Softmax cross entropy", Source::author(), "", "", 0, "");
        a.set("body", "把分數轉成機率分布，再取對數");
        a.set("list", vec!["alpha", "beta"]);
        a.triggers.push("logit".into());
        let mut b = it("my.notes", "b", "Other", Source::author(), "", "", 0, "");
        b.set("body", "機率");
        b.tag(facet::USE, "slide-deck");
        let c = it("my.notes", "c", "100% sure_thing", Source::author(), "", "", 0, "");
        let ix = Index::build(&[a, b, c], &cats()).unwrap();
        let find = |t: &str| {
            let mut v = ids(&ix, Query { text: t.into(), sort: "title".into(), ..Default::default() });
            v.sort();
            v
        };
        assert_eq!(find("SOFTMAX"), ["a"]);
        assert_eq!(find("cross entropy"), ["a"]);
        assert_eq!(find("機率分布"), ["a"]);
        assert_eq!(find("機率"), ["a", "b"]);
        assert_eq!(find("機"), ["a", "b"]);
        assert_eq!(find("al"), ["a"]);
        assert_eq!(find("beta"), ["a"]);
        assert_eq!(find("logit"), ["a"]);
        assert_eq!(find("slide-deck"), ["b"]);
        assert_eq!(find("%"), ["c"]);
        assert_eq!(find("e_t"), ["c"]);
        assert_eq!(find("\"quote"), Vec::<String>::new());
        assert_eq!(find("zzzz"), Vec::<String>::new());
    }

    #[test]
    fn upsert_and_delete_keep_counts_right() {
        let ix = Index::build(&sample(), &cats()).unwrap();
        let by = |ix: &Index, c: &str| ix.counts().unwrap().into_iter().find(|n| n.category == c).unwrap();
        let n = by(&ix, "sc.figures");
        assert_eq!((n.total, n.entities, n.references), (3, 2, 1));
        assert_eq!((n.by_level[level::MODULE], n.by_level.len(), n.by_source["lore:sc"]), (1, 3, 3));
        assert_eq!(by(&ix, "pc.patterns").total, 0);
        assert_eq!(ix.counts().unwrap().iter().map(|c| c.category.as_str()).collect::<Vec<_>>(), ["pc.patterns", "sc.figures", "my.notes"]);
        // turn the reference into an entity, retitle another, drop a third
        let mut e = sample().remove(4);
        e.entity = true;
        e.title = "renamed".into();
        ix.upsert(&e).unwrap();
        ix.upsert(&e).unwrap();
        ix.delete("sc.figures:f").unwrap();
        ix.delete("sc.figures:missing").unwrap();
        let n = by(&ix, "sc.figures");
        assert_eq!((n.total, n.entities, n.references, n.by_level.len()), (2, 2, 0, 2));
        assert_eq!(ids(&ix, Query { text: "renamed".into(), ..Default::default() }), ["e"]);
        assert!(ids(&ix, Query { text: "conv".into(), ..Default::default() }).is_empty());
        assert_eq!(ix.query(&Query::default()).unwrap().1, 5);
        // an item of a category the index does not know still counts
        ix.upsert(&it("x.acme.w", "1", "w", Source::external("acme"), "", "", 0, "")).unwrap();
        assert_eq!(ix.counts().unwrap().last().unwrap().category, "x.acme.w");
        assert_eq!(ids(&ix, Query { app: Some("x".into()), ..Default::default() }), ["1"]);
        // a file index works too
        let d = tempfile::tempdir().unwrap();
        let f = Index::open(&d.path().join("sub/index.db")).unwrap();
        f.upsert(&e).unwrap();
        assert_eq!(f.query(&Query::default()).unwrap().1, 1);
    }

    #[test]
    fn tag_counts_per_facet() {
        let ix = Index::build(&sample(), &cats()).unwrap();
        let all = ix.tag_counts(None).unwrap();
        assert_eq!(all[facet::USE]["paper"], 2);
        assert_eq!(all[facet::DOMAIN]["ml"], 2);
        assert_eq!(all[facet::DOMAIN]["web"], 1);
        assert_eq!(all[facet::KIND]["timeline"], 1);
        let fig = ix.tag_counts(Some("sc.figures")).unwrap();
        assert_eq!(fig.keys().collect::<Vec<_>>(), [facet::DOMAIN]);
        assert_eq!(fig[facet::DOMAIN].len(), 2);
        assert!(ix.tag_counts(Some("pc.patterns")).unwrap().is_empty());
    }

    #[test]
    fn relevant_query_200_item_bilingual_hub_is_fast_and_tag_first() {
        let categories = vec![
            cat("pc.patterns", "pc", format::PATTERN),
            cat("pc.rules", "pc", format::RULE),
            cat("sc.figures", "sc", format::FIGURE),
            cat("my.notes", "my", format::NOTE),
        ];

        // Build a synthetic 200-item multi-category bilingual EN+CJK hub.
        let mut items: Vec<Item> = Vec::with_capacity(200);
        for i in 0..200usize {
            let (cat_id, domain, kind, use_tag) = match i % 4 {
                0 => ("pc.patterns", "ml", "transition", "paper"),
                1 => ("pc.rules", "systems", "clarity", "paper"),
                2 => ("sc.figures", "vision", "architecture", "slide"),
                _ => ("my.notes", "biology", "summary", "book"),
            };
            let mut item = it(
                cat_id,
                &format!("item{i:03}"),
                &format!("Synthetic {domain} entry {i}"),
                Source::author(),
                "2026-01-01",
                "2026-01-01",
                0,
                "",
            );
            item.tag(facet::DOMAIN, domain);
            item.tag(facet::KIND, kind);
            item.tag(facet::USE, use_tag);
            item.set("body", format!("Generic synthetic description for {domain} topic number {i}."));

            // Seed a rich subset of target items inside pc.patterns + domain:ml.
            if cat_id == "pc.patterns" && i < 48 {
                if i % 8 == 0 {
                    // Top tier: required tag + boost tag + bilingual text + trigger
                    item.title = format!("Attention Encoder Bridge {i} 注意力編碼銜接");
                    item.tag(facet::PLACE, "Method/架構/注意力");
                    item.tag(facet::KIND, "ablation");
                    item.triggers.push("attention".into());
                    item.set("body", "Connects encoder architecture and 注意力機制 ablation analysis.");
                } else if i % 8 == 4 {
                    // Mid tier: required tag + text match, no boost tag
                    item.title = format!("Encoder Note {i}");
                    item.set("body", "Discusses encoder setup without ablation focus.");
                }
            }

            // Plant high-usage distractors in unrelated categories & tags to ensure hard-filter blocks them.
            if cat_id == "my.notes" && i < 20 {
                item.title = format!("Attention Ablation Distractor {i} 注意力編碼");
                item.used = 500;
                item.triggers.push("attention".into());
            }
            if cat_id == "sc.figures" && i < 20 {
                // Reference stub that only_entities should exclude.
                item.entity = false;
                item.tag(facet::DOMAIN, "ml");
                item.tag(facet::KIND, "ablation");
                item.title = format!("Stub Attention Ref {i}");
            }
            items.push(item);
        }
        assert_eq!(items.len(), 200);

        let ix = Index::build(&items, &categories).unwrap();

        let q = RelevantQuery {
            categories: &["pc.patterns", "sc.figures"],
            required_tags: &["domain:ml"],
            boost_tags: &["kind:ablation", "place:Method/架構"],
            query_text: "attention encoder 注意力機制",
            only_entities: true,
            limit: 8,
        };

        // Warm once or measure directly — must stay well under 10ms.
        let t0 = std::time::Instant::now();
        let hits = ix.query_relevant(&q).unwrap();
        let elapsed = t0.elapsed();

        assert!(elapsed.as_millis() < 10, "expected <10ms for 200-item hub, took {elapsed:?}");
        assert!(!hits.is_empty() && hits.len() <= 8, "strict Top-K cap: got {}", hits.len());

        // Every returned item must satisfy categories, only_entities, and required_tags.
        for h in &hits {
            assert!(
                h.item.category == "pc.patterns" || h.item.category == "sc.figures",
                "unexpected category: {}",
                h.item.category
            );
            assert!(h.item.entity, "reference stub leaked: {}", h.item.id);
            assert!(
                h.item.tags.get(facet::DOMAIN).is_some_and(|v| v.iter().any(|t| t == "ml")),
                "unrelated domain leaked: {}",
                h.item.id
            );
            assert!(h.matched_tags.iter().any(|t| t == "domain:ml"));
        }

        // The 6 boosted items (i = 0, 8, 16, 24, 32, 40) must all rank strictly ahead of unboosted items.
        assert_eq!(hits.len(), 8);
        for top in &hits[..6] {
            assert!(
                top.matched_tags.iter().any(|t| t == "kind:ablation"),
                "expected boosted item in top 6, got {} ({:?})",
                top.item.id,
                top.matched_tags
            );
        }
        assert!(hits[5].score > hits[6].score);

        // limit = 0 returns empty immediately.
        let zero = ix.query_relevant(&RelevantQuery { limit: 0, ..q }).unwrap();
        assert!(zero.is_empty());
    }

    #[test]
    fn relevant_query_chinese_matches_chinese_tagged_and_mixed_items() {
        let categories = vec![cat("pc.patterns", "pc", format::PATTERN), cat("my.notes", "my", format::NOTE)];

        let mut zh_tagged_en = it("pc.patterns", "p1", "Loss Convergence Analysis", Source::author(), "", "", 0, "");
        zh_tagged_en.tag(facet::DOMAIN, "深度學習");
        zh_tagged_en.tag(facet::PLACE, "Method/訓練/超參數設定");
        zh_tagged_en.set("body", "Explains gradient scaling and learning rate schedules.");

        let mut mixed = it("my.notes", "n1", "Transformer 訓練穩定性", Source::author(), "", "", 0, "");
        mixed.set("body", "使用 warmup 提升深度學習模型的訓練收斂速度");

        let mut pure_zh = it("my.notes", "n2", "深度學習超參數調整技巧", Source::author(), "", "", 0, "");
        pure_zh.set("body", "批量大小與學習率的經驗法則");

        let mut unrelated = it("my.notes", "n3", "Cooking Recipes", Source::author(), "", "", 20, "");
        unrelated.tag(facet::DOMAIN, "food");
        unrelated.set("body", "Boil pasta for eight minutes.");

        let ix = Index::build(&[zh_tagged_en, mixed, pure_zh, unrelated], &categories).unwrap();

        let res = ix
            .query_relevant(&RelevantQuery {
                categories: &[],
                required_tags: &[],
                boost_tags: &[],
                query_text: "深度學習 訓練",
                only_entities: true,
                limit: 8,
            })
            .unwrap();

        let got_ids: Vec<&str> = res.iter().map(|r| r.item.id.as_str()).collect();
        assert_eq!(got_ids.len(), 3, "only relevant bilingual/Chinese items returned: {got_ids:?}");
        assert!(got_ids.contains(&"pc.patterns:p1"), "Chinese-tagged English item must match");
        assert!(got_ids.contains(&"my.notes:n1"), "mixed EN+CJK item must match");
        assert!(got_ids.contains(&"my.notes:n2"), "pure Chinese item must match");
        assert!(!got_ids.contains(&"my.notes:n3"), "unrelated high-used item must be excluded");
    }

    #[test]
    fn required_facets_intersect_without_duplicates_or_sql_wildcards() {
        let categories = vec![cat("pc.patterns", "pc", format::PATTERN)];
        let items: Vec<_> = ["a_1%", "aa1x", "a_1%"].iter().enumerate().map(|(i, prefix)| {
            let mut x = it("pc.patterns", &format!("p{i}"), "Encoder", Source::author(), "", "", 0, "");
            x.tag(facet::PLACE, &format!("{prefix}/第一層"));
            x.tag(facet::PLACE, &format!("{prefix}/第二層"));
            x.tag(facet::DOMAIN, if i == 2 { "other" } else { "ml" });
            x
        }).collect();
        let ix = Index::build(&items, &categories).unwrap();
        for text in ["", "Encoder"] {
            let hits = ix.query_relevant(&RelevantQuery {
                categories: &[], required_tags: &["domain:ml", "a_1%"], boost_tags: &[],
                query_text: text, only_entities: true, limit: 8,
            }).unwrap();
            assert_eq!(hits.len(), 1);
            assert_eq!(hits[0].item.id, "pc.patterns:p0");
        }
    }

    #[test]
    fn index_record_used_breaks_ties_without_drowning_relevance() {
        let categories = vec![cat("pc.patterns", "pc", format::PATTERN)];
        let mut a = it("pc.patterns", "a", "Shared Topic Pattern", Source::author(), "", "", 0, "");
        a.set("body", "Exact same relevance tokens for retrieval benchmark.");
        let mut b = it("pc.patterns", "b", "Shared Topic Pattern", Source::author(), "", "", 0, "");
        b.set("body", "Exact same relevance tokens for retrieval benchmark.");
        let mut boosted = it("pc.patterns", "c", "Shared Topic Pattern", Source::author(), "", "", 0, "");
        boosted.set("body", "Exact same relevance tokens for retrieval benchmark.");
        boosted.tag(facet::KIND, "preferred");

        let ix = Index::build(&[a, b, boosted], &categories).unwrap();

        // Initially a < b by id tie-break when both have used=0.
        let before = ix
            .query_relevant(&RelevantQuery {
                categories: &["pc.patterns"],
                query_text: "retrieval benchmark",
                limit: 5,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(before[0].item.id, "pc.patterns:a");
        assert_eq!(before[1].item.id, "pc.patterns:b");

        // Record usage on b (plus a missing item, which must be non-fatal).
        let n = ix.record_used(&[("pc.patterns", "b"), ("pc.patterns", "missing"), ("bad/cat", "x")]).unwrap();
        assert_eq!(n, 1);

        let after = ix
            .query_relevant(&RelevantQuery {
                categories: &["pc.patterns"],
                query_text: "retrieval benchmark",
                limit: 5,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(after[0].item.id, "pc.patterns:b", "usage boost must lift b above tied a");
        assert_eq!(after[0].item.used, 1);
        assert!(!after[0].item.used_at.is_empty());

        // Even after many uses on b, a boost_tags match on c still wins (usage never drowns relevance).
        for _ in 0..15 {
            ix.record_used(&[("pc.patterns", "b")]).unwrap();
        }
        let with_boost = ix
            .query_relevant(&RelevantQuery {
                categories: &["pc.patterns"],
                boost_tags: &["kind:preferred"],
                query_text: "retrieval benchmark",
                limit: 5,
                ..Default::default()
            })
            .unwrap();
        assert_eq!(with_boost[0].item.id, "pc.patterns:c");
    }
}
