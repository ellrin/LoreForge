//! `lorechron-cli due`, run by launchd every 15 minutes (scripts/install-chron-schedule.sh): runs
//! the sources whose time has come, syncs reminders to the Reminders app, remakes stale digests.
//! `lorechron-cli research` (L-Deck) prints what `GET /api/research` answers and writes nothing.
//! One-shot; each write takes the data folder's write lock. Exit codes: 0 ok, 1 errors in the
//! report, 2 usage. `LORECHRON_DATA` / `LORECHRON_CACHE` override the two folders.

use ch_server::{llm::Models, reminders::Osascript, work};
use chrono::Local;
use lore_chron::{research::Research, store::Store};
use serde_json::json;
use std::path::{Path, PathBuf};

const USAGE: &str = "用法：lorechron-cli due        執行到期的來源、提醒（寫進「提醒事項」）與摘要\n      lorechron-cli research   印出研究進度（JSON，只讀）";

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    std::process::exit(dispatch(&args));
}

/// Usage errors return 2 before anything on disk is touched.
fn dispatch(args: &[String]) -> i32 {
    if args == ["research"] {
        return research();
    }
    if args != ["due"] {
        eprintln!("{USAGE}");
        return 2;
    }
    match tokio::runtime::Builder::new_multi_thread().enable_all().build() {
        Ok(rt) => rt.block_on(due()),
        Err(e) => {
            eprintln!("無法啟動：{e}");
            1
        }
    }
}

fn env_path(k: &str) -> Option<PathBuf> {
    std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// lore-home finds LoreForge from the working directory (launchd and L-Deck set it) or the executable.
fn home() -> lore_home::Home {
    let start = std::env::current_dir().ok().into_iter().chain(std::env::current_exe().ok()).find(|p| lore_home::Home::discover(p).root.is_some());
    lore_home::Home::discover(&start.unwrap_or_else(|| PathBuf::from(".")))
}

fn research() -> i32 {
    // Not `research::data_dir`: that one makes the folder from the example when it is missing.
    let data = env_path("LORECHRON_DATA").or_else(|| home().app_dir("LoreChron"));
    match research_json(data.as_deref()) {
        Ok(json) => {
            println!("{json}");
            0
        }
        Err(e) => {
            eprintln!("讀不到研究：{e}");
            1
        }
    }
}

/// The body of `GET /api/research`. A folder without `projects/` is not opened (opening makes it).
fn research_json(data: Option<&Path>) -> lore_chron::Result<String> {
    let list = match data.filter(|d| d.join("projects").is_dir()) {
        Some(d) => Research::at(d)?.list()?,
        None => Vec::new(),
    };
    Ok(json!({ "research": list }).to_string())
}

async fn due() -> i32 {
    let home = home();
    let data = env_path("LORECHRON_DATA").or_else(|| home.seed_app("LoreChron").ok().flatten().or_else(|| home.app_dir("LoreChron")));
    let cache = env_path("LORECHRON_CACHE").or_else(|| dirs::data_dir().map(|d| d.join("LoreChron")));
    let (Some(data), Some(cache)) = (data, cache) else {
        eprintln!("找不到資料或快取資料夾（可用 LORECHRON_DATA、LORECHRON_CACHE 指定）");
        return 1;
    };
    let _ = std::fs::create_dir_all(&cache);
    let store = match Store::open(&data) {
        Ok(s) => s,
        Err(e) => {
            eprintln!("打不開資料夾 {}：{e}", data.display());
            return 1;
        }
    };
    let rep = work::run_due(&store, &work::crawler(&cache), &Models::new(Some(home), &data), Local::now(), &Osascript { state: cache.join("reminders.json") }).await;
    let new_items: usize = rep.sources.iter().map(|r| r.new_items).sum();
    println!("來源 {}（新動態 {}）・提醒 新增 {} 更新 {} 完成 {}・摘要 {}", rep.sources.len(), new_items, rep.reminders.created, rep.reminders.updated, rep.reminders.completed, rep.digests);
    for e in &rep.errors {
        eprintln!("錯誤：{e}");
    }
    i32::from(!rep.errors.is_empty())
}

#[cfg(test)]
mod tests {
    use super::{dispatch, research_json};
    use lore_chron::research::{New, Research};

    #[test]
    fn other_commands_are_usage_errors() {
        let a = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        for bad in [&[][..], &["bogus"], &["due", "--ac-only"], &["run", "p", "s"], &["purge"], &["research", "x"]] {
            assert_eq!(dispatch(&a(bad)), 2, "{bad:?}");
        }
    }

    #[test]
    fn research_prints_the_list_and_makes_nothing() {
        let tmp = tempfile::tempdir().unwrap();
        let empty = r#"{"research":[]}"#;
        assert_eq!(research_json(None).unwrap(), empty);
        let dir = tmp.path().join("LoreChron");
        assert_eq!(research_json(Some(&dir)).unwrap(), empty);
        assert!(!dir.exists());

        let new: New = serde_json::from_value(serde_json::json!({ "name": "街樹降溫", "question": "街樹讓路面降溫多少？" })).unwrap();
        let r = Research::at(&dir).unwrap();
        let p = r.create(&new, chrono::NaiveDate::from_ymd_opt(2026, 12, 1).unwrap()).unwrap();
        let out: serde_json::Value = serde_json::from_str(&research_json(Some(&dir)).unwrap()).unwrap();
        let c = &out["research"][0];
        assert_eq!((c["id"].as_str(), c["name"].as_str(), c["next"].as_str()), (Some(p.id.as_str()), Some("街樹降溫"), Some("plan")));
        assert!(c["pct"].is_number() && c.get("due").is_some() && c.get("question").is_some());
    }
}
