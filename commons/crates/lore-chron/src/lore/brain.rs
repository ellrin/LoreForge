//! L-Brain through kb-core's sqlite index, opened READ ONLY. Only SQL counts and Top-K rows;
//! card files are never read. (Never `kb_core::index::Index::open`: it recreates the schema.)

use super::{Ratio, Suggestion};
use rusqlite::types::Value;
use rusqlite::{Connection, OpenFlags, params_from_iter};
use std::collections::HashMap;
use std::path::Path;

pub fn open_ro(path: &Path) -> Option<Connection> {
    if !path.is_file() {
        return None;
    }
    Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX).ok()
}

fn like_escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_")
}

/// `(col = ? OR col LIKE ? ESCAPE '\')` per key, OR-ed: the key itself or anything below it.
fn tag_pred(col: &str, keys: &[String], args: &mut Vec<Value>) -> String {
    let mut parts = vec![];
    for k in keys {
        parts.push(format!("({col} = ? OR {col} LIKE ? ESCAPE '\\')"));
        args.push(k.clone().into());
        args.push(format!("{}/%", like_escape(k)).into());
    }
    format!("({})", parts.join(" OR "))
}

fn marks(n: usize) -> String {
    vec!["?"; n].join(",")
}

/// Known / all of the cards matching any tag key (children included) or id, of these kinds.
/// `None` when the query selects nothing at all (no tags, ids or kinds) or the index is unreadable.
pub fn ratio(conn: &Connection, member: &str, keys: &[String], kinds: &[String], ids: &[String]) -> Option<Ratio> {
    if keys.is_empty() && ids.is_empty() && kinds.is_empty() {
        return None;
    }
    let mut args: Vec<Value> = vec![member.to_string().into()];
    let mut sel: Vec<String> = vec![];
    if !keys.is_empty() {
        let p = tag_pred("tag", keys, &mut args);
        sel.push(format!("n.id IN (SELECT id FROM node_tags WHERE {p})"));
        let p = tag_pred("domain", keys, &mut args);
        sel.push(format!("n.id IN (SELECT id FROM node_domains WHERE {p})"));
    }
    if !ids.is_empty() {
        sel.push(format!("n.id IN ({})", marks(ids.len())));
        args.extend(ids.iter().map(|i| Value::from(i.clone())));
    }
    let mut where_ = if sel.is_empty() { "1=1".to_string() } else { format!("({})", sel.join(" OR ")) };
    if !kinds.is_empty() {
        where_.push_str(&format!(" AND n.kind IN ({})", marks(kinds.len())));
        args.extend(kinds.iter().map(|i| Value::from(i.clone())));
    }
    let sql = format!(
        "SELECT count(*), coalesce(sum(CASE WHEN p.state = 'known' THEN 1 ELSE 0 END), 0) \
         FROM nodes n LEFT JOIN progress p ON p.id = n.id AND p.member = ? WHERE {where_}"
    );
    let (total, done): (i64, i64) = conn.query_row(&sql, params_from_iter(args), |r| Ok((r.get(0)?, r.get(1)?))).ok()?;
    Some(Ratio { done: done as u64, total: total as u64 })
}

/// FTS5 match over title and summary: quoted phrases (trigram needs three characters), OR-ed.
fn fts_match(text: &str) -> Option<String> {
    let mut words: Vec<String> = vec![];
    for w in text.split_whitespace() {
        let w = w.trim_matches(|c: char| c.is_ascii_punctuation());
        if w.chars().count() >= 3 && !words.iter().any(|x| x == w) {
            words.push(w.to_string());
        }
    }
    words.truncate(8);
    if words.is_empty() {
        return None;
    }
    let q: Vec<String> = words.iter().map(|w| format!("\"{}\"", w.replace('"', "\"\""))).collect();
    Some(format!("{{title summary}} : ({})", q.join(" OR ")))
}

/// Top-`k` cards: a tag hit counts 1.0, a full-text hit up to 0.5 by rank. Only the winners'
/// titles are read.
pub fn suggest(conn: &Connection, text: &str, keys: &[String], k: usize) -> Vec<Suggestion> {
    if k == 0 {
        return vec![];
    }
    let cap = (k * 3).max(12) as i64;
    let mut score: HashMap<String, f64> = HashMap::new();
    if !keys.is_empty() {
        let mut args: Vec<Value> = vec![];
        let t = tag_pred("tag", keys, &mut args);
        let d = tag_pred("domain", keys, &mut args);
        args.push(cap.into());
        let sql = format!(
            "SELECT n.id FROM nodes n WHERE n.id IN (SELECT id FROM node_tags WHERE {t}) \
             OR n.id IN (SELECT id FROM node_domains WHERE {d}) ORDER BY n.updated_utc DESC LIMIT ?"
        );
        if let Ok(mut st) = conn.prepare(&sql)
            && let Ok(rows) = st.query_map(params_from_iter(args), |r| r.get::<_, String>(0))
        {
            for id in rows.flatten() {
                score.insert(id, 1.0);
            }
        }
    }
    if let Some(m) = fts_match(text)
        && let Ok(mut st) = conn.prepare("SELECT id FROM fts WHERE fts MATCH ?1 ORDER BY bm25(fts) LIMIT ?2")
        && let Ok(rows) = st.query_map(rusqlite::params![m, cap], |r| r.get::<_, String>(0))
    {
        for (rank, id) in rows.flatten().enumerate() {
            *score.entry(id).or_default() += 0.5 / (1.0 + rank as f64);
        }
    }
    let mut ranked: Vec<(String, f64)> = score.into_iter().collect();
    ranked.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal).then_with(|| a.0.cmp(&b.0)));
    ranked.truncate(k);
    if ranked.is_empty() {
        return vec![];
    }
    let sql = format!("SELECT id, title FROM nodes WHERE id IN ({})", marks(ranked.len()));
    let titles: HashMap<String, String> = match conn.prepare(&sql) {
        Ok(mut st) => st.query_map(params_from_iter(ranked.iter().map(|r| r.0.clone())), |r| Ok((r.get(0)?, r.get(1)?))).map(|rows| rows.flatten().collect()).unwrap_or_default(),
        Err(_) => HashMap::new(),
    };
    ranked
        .into_iter()
        .filter_map(|(id, s)| {
            let title = titles.get(&id)?.clone();
            Some(Suggestion { url: format!("lore-kb://node/{id}"), title, app: "kb".into(), score: s })
        })
        .collect()
}
