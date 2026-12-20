use std::path::PathBuf;

use crs_core::{CourseStore, LogRotator, migrate_legacy_save, validate_legacy_pack_dir};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("version") => println!("crs-cli {}", env!("CARGO_PKG_VERSION")),
        Some("validate") => {
            let Some(dir) = args.get(1) else {
                eprintln!("用法：crs-cli validate <pack_dir>");
                std::process::exit(2);
            };
            match validate_legacy_pack_dir(&PathBuf::from(dir)) {
                Ok((district, report)) => {
                    println!(
                        "特區：{}（{} 建築，{} 詞條）| 12 道門禁：{}（{} 條訊息）",
                        district.district_id,
                        district.buildings.len(),
                        district.term_count,
                        if report.passed { "PASS" } else { "FAIL" },
                        report.issues.len()
                    );
                    for iss in &report.issues {
                        println!("  [{}] {} @ {} — {}", iss.severity, iss.gate, iss.location, iss.message);
                    }
                    if !report.passed {
                        std::process::exit(1);
                    }
                }
                Err(e) => {
                    eprintln!("驗證失敗：{e}");
                    std::process::exit(1);
                }
            }
        }
        Some("migrate") => {
            if args.len() < 5 {
                eprintln!("用法：crs-cli migrate <store_dir> <member_id> <pack_id> <legacy_save.json>");
                std::process::exit(2);
            }
            let store = CourseStore::new(&args[1]);
            let mut state = store.load_player(&args[2]).expect("load player");
            let raw = std::fs::read_to_string(&args[4]).expect("read legacy save");
            migrate_legacy_save(&mut state, &args[3], &raw).expect("migrate");
            store.save_player(&state, None).expect("save migrated player");
            println!("已完成遷移：member={} pack={} xp={}", state.member_id, args[3], state.xp);
        }
        Some("prune-logs") => {
            let log_dir = args
                .get(1)
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("/tmp/l-course-logs"));
            let rot = LogRotator::new(log_dir);
            let removed = rot.prune().expect("prune logs");
            println!("已清理 {removed} 個過期／超額日誌檔");
        }
        _ => println!("crs-cli: validate <pack_dir> | migrate <store> <member> <pack> <file> | prune-logs [dir] | version"),
    }
}
