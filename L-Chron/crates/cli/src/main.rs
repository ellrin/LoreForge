//! P8 — `lorechron-cli`, run by launchd every 15 minutes (scripts/install-chron-schedule.sh):
//!
//!   lorechron-cli due [--ac-only] [--notify]   run due sources, reminders, digests, the inbox
//!   lorechron-cli run <project> <source>       one source now
//!   lorechron-cli purge                        crawl cache retention
//!   lorechron-cli inbox                        turn inbox items into pending previews
//!   lorechron-cli digest <project> [day|week|month]
//!
//! One-shot: does its work and exits. Takes the data folder's write lock; if L-Chron's server
//! holds it, waits briefly, then skips this run.
//!
//! Flags (any command): `--json` prints the result as JSON. `--ac-only` and `--notify` belong
//! to `due`. Exit codes: 0 ok (also when skipped because the folder is busy), 1 errors in the
//! report, 2 usage. `LORECHRON_DATA` / `LORECHRON_CACHE` override the two folders.

use lore_chron::store::Store;
use lore_chron::DigestPeriod;
use ch_server::llm::Models;
use ch_server::work;
use chrono::Local;
use std::path::PathBuf;

const USAGE: &str = "用法：
  lorechron-cli due [--ac-only] [--notify] [--json]   執行到期的來源、提醒、摘要與收件匣
  lorechron-cli run <專案> <來源> [--json]             立即執行一個來源
  lorechron-cli purge                                 清理抓取快取
  lorechron-cli inbox                                 把收件匣變成待確認預覽
  lorechron-cli digest <專案> [day|week|month]         重做摘要（昨天／上週／上月；不指定則三種都做）";

#[derive(Debug, PartialEq)]
enum Cmd {
    Due,
    Run { project: String, source: String },
    Purge,
    Inbox,
    Digest { project: String, kind: Option<String> },
}

#[derive(Debug, PartialEq, Default)]
struct Flags {
    ac_only: bool,
    notify: bool,
    json: bool,
}

fn parse(args: &[String]) -> Result<(Cmd, Flags), String> {
    let mut flags = Flags::default();
    let mut pos: Vec<&str> = vec![];
    for a in args {
        match a.as_str() {
            "--ac-only" => flags.ac_only = true,
            "--notify" => flags.notify = true,
            "--json" => flags.json = true,
            s if s.starts_with("--") => return Err(format!("不認得的選項：{s}")),
            s => pos.push(s),
        }
    }
    let Some((&name, rest)) = pos.split_first() else { return Err("缺少指令".into()) };
    if name != "due" && (flags.ac_only || flags.notify) {
        return Err("--ac-only、--notify 只用於 due".into());
    }
    let cmd = match (name, rest) {
        ("due", []) => Cmd::Due,
        ("purge", []) => Cmd::Purge,
        ("inbox", []) => Cmd::Inbox,
        ("run", [p, s]) => Cmd::Run { project: p.to_string(), source: s.to_string() },
        ("digest", [p]) => Cmd::Digest { project: p.to_string(), kind: None },
        ("digest", [p, k]) if matches!(*k, "day" | "week" | "month") => Cmd::Digest { project: p.to_string(), kind: Some(k.to_string()) },
        ("due" | "purge" | "inbox" | "run" | "digest", _) => return Err(format!("{name} 的參數不對")),
        (other, _) => return Err(format!("不認得的指令：{other}")),
    };
    Ok((cmd, flags))
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    std::process::exit(dispatch(args));
}

/// Parse, then run. Usage errors return 2 before anything on disk is touched.
fn dispatch(args: Vec<String>) -> i32 {
    let (cmd, flags) = match parse(&args) {
        Ok(x) => x,
        Err(e) => {
            eprintln!("{e}\n{USAGE}");
            return 2;
        }
    };
    let rt = match tokio::runtime::Builder::new_multi_thread().enable_all().build() {
        Ok(r) => r,
        Err(e) => {
            eprintln!("無法啟動：{e}");
            return 1;
        }
    };
    rt.block_on(run(cmd, flags))
}

fn env_path(k: &str) -> Option<PathBuf> {
    std::env::var_os(k).filter(|v| !v.is_empty()).map(PathBuf::from)
}

async fn run(cmd: Cmd, flags: Flags) -> i32 {
    // Where things are: lore-home finds LoreForge from the working directory (launchd sets it)
    // or from the executable; the cache is the OS data dir.
    let start = std::env::current_dir().ok().into_iter().chain(std::env::current_exe().ok()).find(|p| lore_home::Home::discover(p).root.is_some());
    let home = lore_home::Home::discover(&start.unwrap_or_else(|| PathBuf::from(".")));
    let data = match env_path("LORECHRON_DATA") {
        Some(d) => d,
        None => match home.seed_app("LoreChron").ok().flatten().or_else(|| home.app_dir("LoreChron")) {
            Some(d) => d,
            None => {
                eprintln!("找不到 LoreForge 資料夾（可用 LORECHRON_DATA 指定）");
                return 1;
            }
        },
    };
    let Some(cache) = env_path("LORECHRON_CACHE").or_else(|| dirs::data_dir().map(|d| d.join("LoreChron"))) else {
        eprintln!("找不到快取資料夾");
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
    // Busy check: if the server is writing, skip this run quietly. The work functions take
    // the lock themselves for each write, so it is released again right away.
    match store.lock(2000) {
        Ok(g) => drop(g),
        Err(_) => {
            println!("L-Chron 正在寫入資料，這次略過。");
            return 0;
        }
    }
    let models = Models::new(Some(home), &data);
    let now = Local::now();

    match cmd {
        Cmd::Due => {
            let ac_only = flags.ac_only || store.settings().map(|s| s.ac_only).unwrap_or(false);
            let rep = work::run_due(&store, &cache, &models, now, ac_only).await;
            let src_errors = rep.sources.iter().any(|r| !r.errors.is_empty());
            let new_items: usize = rep.sources.iter().map(|r| r.new_items).sum();
            if flags.json {
                println!("{}", serde_json::to_string_pretty(&rep).unwrap_or_default());
            } else {
                println!(
                    "收件匣 {}・來源 {}（新動態 {}）・提醒 {}・摘要 {}・快照 {}・清掉 {} 位元組",
                    rep.inbox,
                    rep.sources.len(),
                    new_items,
                    rep.reminders.len(),
                    rep.digests,
                    rep.snapshots,
                    rep.purged_bytes
                );
                for e in &rep.errors {
                    eprintln!("錯誤：{e}");
                }
            }
            if flags.notify {
                let msg = summary(&rep, new_items);
                if !msg.is_empty() {
                    work::system_notify("L-Chron", &msg);
                }
            }
            if rep.errors.is_empty() && !src_errors { 0 } else { 1 }
        }
        Cmd::Run { project, source } => {
            let Some(pid) = find_project(&store, &project) else {
                eprintln!("找不到專案：{project}");
                return 1;
            };
            match work::run_source(&store, &cache, &models, &pid, &source, now).await {
                Ok(r) => {
                    if flags.json {
                        println!("{}", serde_json::to_string_pretty(&r).unwrap_or_default());
                    } else {
                        println!("新動態 {}・數值 {}・略過 {}", r.new_items, r.points, r.skipped_seen);
                        for e in &r.errors {
                            eprintln!("錯誤：{e}");
                        }
                    }
                    if r.errors.is_empty() { 0 } else { 1 }
                }
                Err(e) => {
                    eprintln!("{e}");
                    1
                }
            }
        }
        Cmd::Purge => {
            let n = work::purge(&cache, now);
            println!("清掉 {n} 位元組");
            0
        }
        Cmd::Inbox => match work::process_inbox(&store, &cache, &models).await {
            Ok(n) => {
                println!("{n} 筆收件匣已變成待確認預覽");
                0
            }
            Err(e) => {
                eprintln!("{e}");
                1
            }
        },
        Cmd::Digest { project, kind } => {
            let Some(pid) = find_project(&store, &project) else {
                eprintln!("找不到專案：{project}");
                return 1;
            };
            let mut code = 0;
            for per in digest_periods(now.date_naive(), kind.as_deref()) {
                match work::refresh_digest(&store, &models, &pid, &per).await {
                    Ok(true) => println!("已更新摘要"),
                    Ok(false) => println!("摘要沒有變動"),
                    Err(e) => {
                        eprintln!("{e}");
                        code = 1;
                    }
                }
            }
            code
        }
    }
}

fn find_project(store: &Store, hint: &str) -> Option<String> {
    let ps = store.projects().ok()?;
    ps.iter().find(|p| p.id == hint).or_else(|| ps.iter().find(|p| p.name == hint)).map(|p| p.id.clone())
}

/// Yesterday / last week / last month, or just the one asked for.
fn digest_periods(today: chrono::NaiveDate, kind: Option<&str>) -> Vec<DigestPeriod> {
    use chrono::{Datelike, Duration};
    let y = today - Duration::days(1);
    let w = (today - Duration::days(7)).iso_week();
    let m = today.with_day(1).unwrap_or(today) - Duration::days(1);
    let all = [
        ("day", DigestPeriod::Day { date: y }),
        ("week", DigestPeriod::Week { year: w.year(), week: w.week() }),
        ("month", DigestPeriod::Month { year: m.year(), month: m.month() }),
    ];
    all.into_iter().filter(|(k, _)| kind.is_none_or(|x| x == *k)).map(|(_, p)| p).collect()
}

/// One line for `--notify`; empty when nothing happened.
fn summary(rep: &work::DueReport, new_items: usize) -> String {
    let mut parts = vec![];
    if new_items > 0 {
        parts.push(format!("新增 {new_items} 則動態"));
    }
    if rep.inbox > 0 {
        parts.push(format!("{} 筆待確認", rep.inbox));
    }
    if rep.digests > 0 {
        parts.push(format!("更新 {} 篇摘要", rep.digests));
    }
    if !rep.errors.is_empty() {
        parts.push(format!("{} 個錯誤", rep.errors.len()));
    }
    parts.join("・")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn a(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn cli_usage_exit_code_2() {
        assert_eq!(dispatch(a(&[])), 2);
        assert_eq!(dispatch(a(&["bogus"])), 2);
        assert_eq!(dispatch(a(&["due", "--nope"])), 2);
        assert_eq!(dispatch(a(&["run", "only-one"])), 2);
        assert_eq!(dispatch(a(&["digest", "p", "year"])), 2);
        assert_eq!(dispatch(a(&["purge", "--notify"])), 2);
    }

    #[test]
    fn parses_commands_and_flags() {
        assert_eq!(parse(&a(&["due", "--ac-only", "--notify"])).unwrap(), (Cmd::Due, Flags { ac_only: true, notify: true, json: false }));
        assert_eq!(parse(&a(&["--json", "run", "日語", "src_1"])).unwrap().0, Cmd::Run { project: "日語".into(), source: "src_1".into() });
        assert_eq!(parse(&a(&["digest", "p", "week"])).unwrap().0, Cmd::Digest { project: "p".into(), kind: Some("week".into()) });
    }

    #[test]
    fn digest_periods_pick_the_asked_kind() {
        let t = chrono::NaiveDate::from_ymd_opt(2026, 12, 2).unwrap();
        assert_eq!(digest_periods(t, None).len(), 3);
        assert_eq!(digest_periods(t, Some("week")), vec![DigestPeriod::Week { year: 2026, week: 48 }]);
    }
}
