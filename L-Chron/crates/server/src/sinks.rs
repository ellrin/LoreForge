//! What the crawler writes through and reads from: [`StoreSinks`] (feed lines, points, a broken
//! rule flag, each under the write lock) and [`LoreItems`] (local folders, Lore queries, CSV).

use lore_chron::llm::RawItem;
use lore_chron::lore::LoreRead;
use lore_chron::store::Store;
use lore_chron::types::*;
use chrono::NaiveDate;
use std::path::{Path, PathBuf};

/// How long a sink write waits for the lock.
const WAIT_MS: u64 = crate::LOCK_WAIT_MS;

pub struct StoreSinks {
    pub data: PathBuf,
    pub project: String,
}

impl StoreSinks {
    fn locked<T>(&self, f: impl FnOnce(&Store) -> lore_chron::Result<T>) -> lore_chron::Result<T> {
        let store = Store::open(&self.data)?;
        let _lock = store.lock(WAIT_MS)?;
        f(&store)
    }
}

impl ch_crawl::Sinks for StoreSinks {
    fn feed(&self, folder: &str, items: &[FeedItem]) -> lore_chron::Result<()> {
        self.locked(|s| s.feed_append(&self.project, folder, items))
    }
    fn point(&self, series: &str, p: &Point) -> lore_chron::Result<()> {
        self.locked(|s| s.add_point(&self.project, series, p))
    }
    fn rule_broken(&self, source: &str) -> lore_chron::Result<()> {
        self.locked(|s| {
            let mut all = s.sources(&self.project)?;
            let mut changed = false;
            for src in all.iter_mut().filter(|x| x.id == source) {
                if let SourceKind::Page { rule: Some(r), .. } = &mut src.kind {
                    r.broken = true;
                    changed = true;
                }
            }
            if changed { s.put_sources(&self.project, &all) } else { Ok(()) }
        })
    }
}

/// Items that do not come from the web, read through the Lore readers.
pub struct LoreItems<'a>(pub &'a dyn LoreRead);

impl ch_crawl::LocalItems for LoreItems<'_> {
    fn local_files(&self, path: &str, _since: Option<NaiveDate>) -> Vec<RawItem> {
        // the catalog has no dates: every file is offered, the crawler's seen-list drops old ones
        self.0.folder_files(path).unwrap_or_default().into_iter().map(|f| RawItem { title: f.name, url: f.path, text: f.finder_tags.join(" ") }).collect()
    }

    fn import_rows(&self, format: ImportFormat, path: &str) -> Result<Vec<(NaiveDate, f64, String)>, String> {
        match format {
            ImportFormat::Csv => csv_rows(Path::new(path)),
            ImportFormat::AppleHealth => Err("Apple 健康匯出檔還不能匯入".into()),
        }
    }

    fn lore_items(&self, app: &str, q: &LoreQuery, _since: Option<NaiveDate>) -> Vec<RawItem> {
        // L-Shelf's catalog by tag; the other apps are read through their own readers later
        if app != "ls" || q.tags.is_empty() {
            return vec![];
        }
        self.0.tagged_files(&q.tags, 20).unwrap_or_default().into_iter().map(|f| RawItem { title: f.name, url: f.path, text: f.finder_tags.join(" ") }).collect()
    }
}

/// `date,value[,note]` rows; a header row and bad lines are skipped.
pub fn csv_rows(path: &Path) -> Result<Vec<(NaiveDate, f64, String)>, String> {
    let text = std::fs::read_to_string(path).map_err(|e| format!("讀不到檔案：{e}"))?;
    let mut out = Vec::new();
    for line in text.lines() {
        let mut cols = line.splitn(3, ',');
        let (Some(d), Some(v)) = (cols.next(), cols.next()) else { continue };
        let (Ok(d), Ok(v)) = (NaiveDate::parse_from_str(d.trim(), "%Y-%m-%d"), v.trim().parse::<f64>()) else { continue };
        out.push((d, v, cols.next().unwrap_or("").trim().to_string()));
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_rows_skip_header_and_bad_lines() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("w.csv");
        std::fs::write(&f, "date,value,note\n2026-12-01,60.5,早上\nnot,a,row\n2026-12-02,60.1\n").unwrap();
        let rows = csv_rows(&f).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].2, "早上");
        assert!(csv_rows(&d.path().join("none.csv")).is_err());
    }
}
