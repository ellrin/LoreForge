//! `loreshelf` — L-Shelf wave 1 command line.
//!
//! ```text
//! loreshelf-cli scan <dir>...   read-only scan into the local catalog; prints a summary and the report path
//! loreshelf-cli report          path of the latest report
//! loreshelf-cli extract         read the whole text of catalogued PDFs, slides, Word and text files
//!                           into the cache (only what is not read yet; slow, run it in the background)
//! loreshelf-cli terms           build the term pool (words the L-Brain lacks) from that text
//! loreshelf-cli mastered <dir>...  folders whose files the author knows all of (kept in the
//!                           catalog, local only); their terms become known cards
//! loreshelf-cli known-cards [--write]  the terms of those folders the model calls terms → known
//!                           L-Brain cards (without --write: only how many)
//! loreshelf-cli card-titles   Claude Haiku checks those terms once and gives each card its usual
//!                           title (only terms and sentences from papers and slide decks are sent)
//! loreshelf-cli classify [N]    the local model sorts the pool (term / general / name / junk), N terms
//!                           at most; saved per batch, goes on where it stopped; then adds the general
//!                           words and names to the shared ignore list (`ignore-words` below)
//! loreshelf-cli plan [<source> [page]]  歸位 phase A: where each file / folder of the source folders
//!                           should go in the new tree (`<catalog>/filing-plan.json`); a plan only,
//!                           nothing moves. With a source: its rows, 20 a page
//! loreshelf-cli ignore-words [--write]  general words and names → `private/LoreReader/ignore-words.txt`
//!                           (the 「這不是術語」 list every paper reader uses; lines tagged `# L-Shelf`)
//! ```
//!
//! Catalog: `$LORESHELF_HOME`, else `~/Library/Application Support/LoreForge/LoreShelf`;
//! hash cache: `<cache>/LoreForge/shelf/` (`$LOREFORGE_CACHE` overrides the base).

use lore_catalog::report::human;
use lore_catalog::{Catalog, Guard, ScanConfig, store};
use shelf_server::filing_ai::{AUTO_HOURS, Window, local_secs_of_day};
use shelf_server::kbtags::Vocabulary;
use std::path::PathBuf;
use std::process::ExitCode;

const USAGE: &str = "用法：\n  loreshelf-cli scan <資料夾>...   只讀掃描，寫入本機目錄與報告\n  loreshelf-cli report            最新報告的位置\n  loreshelf-cli extract           讀取檔案全文到快取（只補還沒讀的）\n  loreshelf-cli terms             整理候選詞（知識庫還沒有的詞）\n  loreshelf-cli mastered <資料夾>...  這些資料夾的檔案我全懂（裡面的術語會做成已懂的卡）\n  loreshelf-cli known-cards [--write]  把上面那些資料夾的術語做成已懂的知識卡（不加 --write 只算數量）\n  loreshelf-cli study-cards [--write]  正在學的領域（private/shared/learning.json）的詞做成不熟的卡（L-Deck 會跳）\n  loreshelf-cli card-content      用 Claude Haiku 幫已懂的卡寫摘要與說明（基本詞不做卡）\n  loreshelf-cli known-cards --refill [--write]  先前只有原文引句的卡補上摘要與說明，基本詞移到垃圾桶（L-Brain 要開著）\n  loreshelf-cli card-titles       用 Claude Haiku 確認全懂資料夾的術語並給卡片標題（只送論文與簡報裡的詞和句子）\n  loreshelf-cli classify [數量] [--cloud]   本機模型分類候選詞（每批存檔，可中斷續跑；跑完把一般詞寫進忽略清單；--cloud 用 Claude Haiku，只問論文與簡報裡的詞）\n  loreshelf-cli plan [來源資料夾 [頁]]   歸位計畫：每個檔案／資料夾該去新資料夾樹的哪裡（只產生計畫，不搬）\n  loreshelf-cli move <來源資料夾> [--dry]   把規則確定的列搬過去（只改名搬移，不複製不刪除；記在日誌裡）\n  loreshelf-cli undo              復原上一批搬移\n  loreshelf-cli guess [來源資料夾]   規則放不了的檔案問模型（論文只送內容給 Claude，其他只用本機模型）\n  loreshelf-cli labels [--count]  每個檔案 3–5 個英文標籤（同上兩條路；--count 只算數量）\n  loreshelf-cli auto [--local-only] [--ac-only] [--idle-mins 分] [--auto-move] [--notify] [--hours HH:MM-HH:MM]  離峰自動整理（只在 03:00–06:00 做，--hours 可改時段，時間一到就停）：掃描、補讀全文、本機優先標記、同步 Finder 標籤、更新歸位計畫（開啟 auto_move 或 --auto-move 時自動搬移高信心安全項目，每次皆可 undo）\n  loreshelf-cli move <來源資料夾> --model [--dry]   搬模型放的列（先 --dry 看過）\n  loreshelf-cli ignore-words [--write]  一般詞與名稱寫進共用的「這不是術語」清單（不加 --write 只算數量）\n  loreshelf-cli kb-tags [--write] [--sample 數量] [--ids 卡片id,…] [--vocab tags.json]  知識卡的領域與標籤（只從詞彙表選；本機詞做的卡只給本機模型；不加 --write 只列出）";

/// RAII guard: releases this process's hold on the shared local model (`llama-server`) on exit,
/// even when a command returns an error.
struct LlmGuard;

impl Drop for LlmGuard {
    fn drop(&mut self) {
        shelf_server::llm::quit();
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    match run(&args) {
        Ok(out) => {
            if !out.is_empty() {
                println!("{out}");
            }
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("{e}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: &[String]) -> Result<String, String> {
    let catalog_dir = store::default_catalog_dir().ok_or("找不到目錄位置（請設定 LORESHELF_HOME）")?;
    match args.first().map(String::as_str) {
        Some("scan") if args.len() > 1 => {
            let cache_dir = store::default_cache_dir().ok_or("找不到快取位置（請設定 LOREFORGE_CACHE）")?;
            let cfg = ScanConfig { roots: args[1..].iter().map(expand).collect(), catalog_dir, cache_dir, guard: Guard::default() };
            let out = lore_catalog::scan(&cfg).map_err(|e| e.to_string())?;
            Ok(summary(&out))
        }
        Some("extract") => {
            let cache_dir = store::default_cache_dir().ok_or("找不到快取位置（請設定 LOREFORGE_CACHE）")?;
            let t0 = std::time::Instant::now();
            let mut last = 0;
            let f = lore_catalog::fulltext::fill(&catalog_dir, &cache_dir, |done, total| {
                if done == total || done - last >= 25 {
                    last = done;
                    eprintln!("{done} / {total}");
                }
            })
            .map_err(|e| e.to_string())?;
            Ok(format!("讀了 {} 個（有文字 {}），之前已讀 {}，找不到檔案 {}；{} 秒", f.read, f.with_text, f.already, f.missing, t0.elapsed().as_secs()))
        }
        Some("terms") => {
            let cache_dir = store::default_cache_dir().ok_or("找不到快取位置（請設定 LOREFORGE_CACHE）")?;
            terms(&catalog_dir, &cache_dir)
        }
        Some("mastered") => {
            let mut roots = mastered_roots(&catalog_dir);
            for d in args[1..].iter().map(expand) {
                let d = d.canonicalize().map_err(|e| format!("{}: {e}", d.display()))?;
                if !roots.contains(&d) {
                    roots.push(d);
                }
            }
            let b = serde_json::to_vec_pretty(&serde_json::json!({ "roots": roots })).map_err(|e| e.to_string())?;
            store::write_atomic(&catalog_dir.join(MASTERED), &b).map_err(|e| e.to_string())?;
            Ok(format!("全懂的資料夾 {} 個（下次 terms 時套用）", roots.len()))
        }
        Some("known-cards") => {
            let cache_dir = store::default_cache_dir().ok_or("找不到快取位置（請設定 LOREFORGE_CACHE）")?;
            let write = args.iter().any(|a| a == "--write");
            if args.iter().any(|a| a == "--refill") { refill_cards(&cache_dir, write) } else { known_cards_from_mastered(&cache_dir, write) }
        }
        Some("classify") => {
            let cache_dir = store::default_cache_dir().ok_or("找不到快取位置（請設定 LOREFORGE_CACHE）")?;
            let cloud = args.iter().any(|a| a == "--cloud");
            let max = args.iter().skip(1).find(|a| *a != "--cloud").map(|n| n.parse::<usize>().map_err(|_| USAGE.to_string())).transpose()?;
            classify(&cache_dir, max, cloud)
        }
        Some("study-cards") => {
            let cache_dir = store::default_cache_dir().ok_or("找不到快取位置（請設定 LOREFORGE_CACHE）")?;
            study_cards(&cache_dir, args.iter().any(|a| a == "--write"))
        }
        Some("card-content") => {
            let _llm_guard = LlmGuard;
            let cache_dir = store::default_cache_dir().ok_or("找不到快取位置（請設定 LOREFORGE_CACHE）")?;
            let home = lore_home::Home::discover(&std::env::current_dir().unwrap_or_default());
            let llm = shelf_server::llm::Llm::new(home);
            let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?;
            let (asked, answered) = rt.block_on(async {
                let p = llm.provider(shelf_server::llm::TASK_CARD_TITLES).await?;
                shelf_server::cards::write_content(&cache_dir, &*p, |done, total| eprintln!("{done} / {total}")).await
            })?;
            let t = shelf_server::cards::Titles::load(&cache_dir);
            let dropped = t.titles.values().filter(|x| x.written && !x.keep).count();
            Ok(format!("這次寫了 {asked}，答了 {answered}；有內容的卡 {}、當成基本詞不做 {dropped}", t.titles.values().filter(|x| x.written && x.keep).count()))
        }
        Some("card-titles") => {
            let _llm_guard = LlmGuard;
            let cache_dir = store::default_cache_dir().ok_or("找不到快取位置（請設定 LOREFORGE_CACHE）")?;
            let home = lore_home::Home::discover(&std::env::current_dir().unwrap_or_default());
            let llm = shelf_server::llm::Llm::new(home);
            let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?;
            let (asked, answered) = rt.block_on(async {
                let p = llm.provider(shelf_server::llm::TASK_CARD_TITLES).await?;
                shelf_server::cards::run(&cache_dir, &*p, |done, total| eprintln!("{done} / {total}")).await
            })?;
            let t = shelf_server::cards::Titles::load(&cache_dir);
            let keep = t.titles.values().filter(|x| x.keep).count();
            Ok(format!("這次問了 {asked}，答了 {answered}；全部可做卡 {keep}、不做 {}", t.titles.len() - keep))
        }
        Some("plan") => {
            let cache_dir = store::default_cache_dir().ok_or("找不到快取位置（請設定 LOREFORGE_CACHE）")?;
            plan(&catalog_dir, &cache_dir, args.get(1).map(expand), args.get(2).and_then(|n| n.parse().ok()).unwrap_or(1))
        }
        Some("move") => {
            let src = args.get(1).map(expand).ok_or(USAGE)?;
            move_certain(&catalog_dir, &src, args.iter().any(|a| a == "--dry"), args.iter().any(|a| a == "--model"))
        }
        Some("labels") => {
            let cache_dir = store::default_cache_dir().ok_or("找不到快取位置（請設定 LOREFORGE_CACHE）")?;
            labels(&catalog_dir, &cache_dir, args.iter().any(|a| a == "--count"))
        }
        Some("guess") => {
            let cache_dir = store::default_cache_dir().ok_or("找不到快取位置（請設定 LOREFORGE_CACHE）")?;
            let src = args.get(1).filter(|a| !a.starts_with("--")).map(expand);
            guess(&catalog_dir, &cache_dir, src)
        }
        Some("auto") => {
            let cache_dir = store::default_cache_dir().ok_or("找不到快取位置（請設定 LOREFORGE_CACHE）")?;
            auto(&catalog_dir, &cache_dir, &parse_auto_args(&args[1..])?)
        }
        Some("undo") => {
            let (restored, left) = shelf_server::filing::undo_batch(&catalog_dir.join(shelf_server::filing::JOURNAL))?;
            if !restored.is_empty() {
                shelf_server::filing::record_moves_in_catalog(&catalog_dir, &restored, &now_rfc3339());
            }
            Ok(format!("搬回 {} 個；留在原地 {} 個{}", restored.len(), left.len(), left.iter().map(|l| format!("\n  {l}")).collect::<String>()))
        }
        Some("ignore-words") => {
            let cache_dir = store::default_cache_dir().ok_or("找不到快取位置（請設定 LOREFORGE_CACHE）")?;
            let home = lore_home::Home::discover(&std::env::current_dir().unwrap_or_default());
            if args.iter().any(|a| a == "--recheck") {
                recheck_general(&home, &cache_dir, args.iter().any(|a| a == "--write"))
            } else {
                ignore_words(&home, &cache_dir, args.get(1).is_some_and(|a| a == "--write"))
            }
        }
        Some("kb-tags") => {
            let cache_dir = store::default_cache_dir().ok_or("找不到快取位置（請設定 LOREFORGE_CACHE）")?;
            let opt = |name: &str| args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned();
            let sample = opt("--sample").map(|n| n.parse::<usize>().map_err(|_| USAGE.to_string())).transpose()?;
            let ids: Vec<String> = opt("--ids").map(|s| s.split(',').map(|x| x.trim().to_string()).filter(|x| !x.is_empty()).collect()).unwrap_or_default();
            kb_tags(&cache_dir, args.iter().any(|a| a == "--write"), sample, &ids, opt("--vocab").map(|p| expand(&p)))
        }
        Some("report") => Catalog::latest_report(&catalog_dir).map(|p| p.display().to_string()).ok_or_else(|| "還沒有報告；先執行 loreshelf-cli scan <資料夾>".to_string()),
        _ => Err(USAGE.into()),
    }
}

/// The term pool: the catalogue's files (never a sensitive one), the L-Brain's cards, the
/// cached text → `<cache>/terms.json`. Prints counts only.
fn terms(catalog_dir: &std::path::Path, cache_dir: &std::path::Path) -> Result<String, String> {
    use lore_catalog::terms::{self, Source};
    let t0 = std::time::Instant::now();
    let idx = shelf_server::index::Index::load(catalog_dir, &lore_catalog::extract::Extract::dir(cache_dir));
    let roots = mastered_roots(catalog_dir);
    let sources: Vec<Source> = idx
        .entries
        .iter()
        .filter(|e| !e.item.sensitive && !matches!(e.item.kind.as_str(), "project" | "package" | "dataset"))
        .map(|e| Source { id: e.item.id.clone(), cloud_ok: e.item.cloud_ok, mastered: e.paths.iter().any(|p| roots.iter().any(|r| std::path::Path::new(p).starts_with(r))) })
        .collect();
    let home = lore_home::Home::discover(&std::env::current_dir().unwrap_or_default());
    let known = known_cards(&home);
    if known.is_empty() {
        eprintln!("注意：沒有讀到知識庫的卡片（從 LoreForge 資料夾裡執行，或設定 KB_SPACES）；所有詞都會當成知識庫沒有");
    }
    let fulltext = lore_catalog::fulltext::FullText::dir(cache_dir);
    let filters = reader_filters(&home);
    let mut pool = terms::build(&fulltext, &sources, &known, &skip_keys(&home), &filters);
    if let Some(old) = terms::Pool::load(cache_dir) {
        terms::carry_verdicts(&mut pool, &old);
    }
    shelf_server::classify::settle(&mut pool, &filters);
    pool.save(cache_dir).map_err(|e| e.to_string())?;
    let near = pool.terms.iter().filter(|t| t.near_known >= 1).count();
    let cloud = pool.terms.iter().filter(|t| t.cloud_ok).count();
    Ok(format!("讀了 {} 個有文字的檔案；知識庫卡片 {} 張；候選詞 {} 個（其中 {} 個常和你已懂的卡出現在一起，{} 個出現在論文或簡報裡）；{} 秒", pool.files, known.len(), pool.terms.len(), near, cloud, t0.elapsed().as_secs()))
}

/// Where the folders he knows all of are kept (the catalog: local only, never in a repo).
const MASTERED: &str = "mastered.json";

fn mastered_roots(catalog_dir: &std::path::Path) -> Vec<PathBuf> {
    std::fs::read(catalog_dir.join(MASTERED))
        .ok()
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
        .and_then(|v| v["roots"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(PathBuf::from)).collect()))
        .unwrap_or_default()
}

/// The terms of the folders he knows all of (`mastered`) that the model calls terms, as known
/// cards: title, the domains of the cards they sit next to, and the sentences they come from — no
/// file name or path (the L-Brain is a repo). Through L-Brain's API while it runs,
/// else straight into its folder with kb-core.
fn known_cards_from_mastered(cache_dir: &std::path::Path, write: bool) -> Result<String, String> {
    let mut pool = lore_catalog::terms::Pool::load(cache_dir).ok_or("還沒有候選詞；先執行 loreshelf-cli terms")?;
    let home = lore_home::Home::discover(&std::env::current_dir().unwrap_or_default());
    shelf_server::classify::settle(&mut pool, &reader_filters(&home));
    let mine: Vec<&lore_catalog::terms::Term> = pool.terms.iter().filter(|t| t.mastered).collect();
    let waiting = mine.iter().filter(|t| t.verdict.is_none()).count();
    let local_only = mine.iter().filter(|t| t.verdict.as_deref() == Some("term") && !t.cloud_ok).count();
    let titles = shelf_server::cards::Titles::load(cache_dir);
    let unchecked = shelf_server::cards::candidates(&pool).filter(|t| !titles.titles.contains_key(&t.key)).count();
    let unwritten = titles.titles.values().filter(|x| x.keep && !x.written).count();
    // one card per concept: titles sharing a name or an acronym (`SSIM` / `Structural Similarity
    // Index Measure (SSIM)`) are one card under the fullest title; none the KB already has
    let have: std::collections::HashSet<String> = known_cards(&home).iter().flat_map(|k| std::iter::once(&k.title).chain(k.aliases.iter())).flat_map(|x| title_keys(x)).collect();
    let picked: Vec<(&lore_catalog::terms::Term, &shelf_server::cards::Titled)> =
        shelf_server::cards::candidates(&pool).filter_map(|t| titles.titles.get(&t.key).filter(|x| x.keep && x.written && !x.title.contains(" / ")).map(|x| (t, x))).filter(|(_, x)| !title_keys(&x.title).iter().any(|k| have.contains(k))).collect();
    let cards = merge_cards(&picked, &kb_vocab(&home));
    let status = format!("全懂資料夾裡的候選詞 {}：可做成已懂的卡 {} 張（已去重、略過知識庫已有的）；Claude 還沒確認 {unchecked}，還沒寫內容 {unwritten}，模型還沒分類 {waiting}，只出現在非論文檔案而不送雲端的術語 {local_only}", mine.len(), cards.len());
    if !write {
        // LORESHELF_LIST=1: the titles, one per line
        if std::env::var_os("LORESHELF_LIST").is_some() {
            for c in cards.values() {
                println!("{}", c.0);
            }
        }
        return Ok(format!("{status}；加 --write 才會寫進知識庫"));
    }
    let mut made = 0;
    for (title, domains, summary, body) in cards.values() {
        let card = serde_json::json!({ "title": title, "domains": domains, "summary": summary, "body": body, "initial_state": "known", "via": "loreshelf" });
        kb_create(&home, &card)?;
        made += 1;
    }
    Ok(format!("做成已懂的知識卡 {made} 張\n{status}"))
}

/// The fields the author is learning (`private/shared/learning.json`: `{"learning": [...]}`, the
/// model's field names, matched as parts): their terms become 不熟 (learning) cards.
fn learning_fields(home: &lore_home::Home) -> Vec<String> {
    let p = home.shared_file("learning.json");
    let t: serde_json::Value = p.and_then(|p| std::fs::read(p).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
    t.get("learning").and_then(|v| v.as_array()).map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).filter(|x| !x.trim().is_empty()).collect()).unwrap_or_default()
}

/// Cards for the terms of the fields he is learning (author, 2026-11-14): titles and words by
/// Claude for terms found in papers and slide decks, by the local model for the rest; written as
/// 不熟 (learning) cards, which L-Deck's 知識卡輪播 shows. None the KB already has.
fn study_cards(cache_dir: &std::path::Path, write: bool) -> Result<String, String> {
    let home = lore_home::Home::discover(&std::env::current_dir().unwrap_or_default());
    let fields = learning_fields(&home);
    if fields.is_empty() {
        return Err("先在 private/shared/learning.json 寫 {\"learning\": [\"領域\", …]}".into());
    }
    let pool = lore_catalog::terms::Pool::load(cache_dir).ok_or("還沒有候選詞；先執行 loreshelf-cli terms")?;
    let keys: std::collections::HashSet<String> = pool
        .terms
        .iter()
        .filter(|t| !t.mastered && t.verdict.as_deref() == Some("term") && t.field.as_deref().is_some_and(|f| fields.iter().any(|x| f.contains(x.as_str()))))
        .map(|t| t.key.clone())
        .collect();
    let r = {
        let _llm_guard = LlmGuard;
        let llm = shelf_server::llm::Llm::new(home.clone());
        let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?;
        rt.block_on(async {
            let cloud = llm.provider(shelf_server::llm::TASK_CARD_TITLES).await?;
            let local = llm.provider(shelf_server::llm::TASK_CARD_LOCAL).await?;
            let tick = |d: usize, t: usize| eprintln!("{d} / {t}");
            shelf_server::cards::run_for(cache_dir, &*cloud, Some(&keys), false, tick).await?;
            shelf_server::cards::run_for(cache_dir, &*local, Some(&keys), true, tick).await?;
            shelf_server::cards::write_content_for(cache_dir, &*cloud, Some(&keys), false, tick).await?;
            shelf_server::cards::write_content_for(cache_dir, &*local, Some(&keys), true, tick).await
        })
    };
    r?;
    let titles = shelf_server::cards::Titles::load(cache_dir);
    let have: std::collections::HashSet<String> = known_cards(&home).iter().flat_map(|k| std::iter::once(&k.title).chain(k.aliases.iter())).flat_map(|x| title_keys(x)).collect();
    let picked: Vec<(&lore_catalog::terms::Term, &shelf_server::cards::Titled)> = pool
        .terms
        .iter()
        .filter(|t| keys.contains(&t.key))
        .filter_map(|t| titles.titles.get(&t.key).filter(|x| x.keep && x.written && !x.title.contains(" / ")).map(|x| (t, x)))
        .filter(|(_, x)| !title_keys(&x.title).iter().any(|k| have.contains(k)))
        .collect();
    let cards = merge_cards(&picked, &kb_vocab(&home));
    if !write {
        if std::env::var_os("LORESHELF_LIST").is_some() {
            for c in cards.values() {
                println!("{}｜{}", c.0, c.2);
            }
        }
        return Ok(format!("{} 的詞 {}：可做成不熟的卡 {} 張；加 --write 才會寫進知識庫", fields.join("、"), keys.len(), cards.len()));
    }
    let mut made = 0;
    for (title, domains, summary, body) in cards.values() {
        let card = serde_json::json!({ "title": title, "domains": domains, "summary": summary, "body": body, "initial_state": "learning", "via": "loreshelf" });
        kb_create(&home, &card)?;
        made += 1;
    }
    Ok(format!("做成不熟的知識卡 {made} 張（L-Deck 的知識卡輪播會挑它們）"))
}

/// One card per concept: titles sharing a name or an acronym (`SSIM` / `Structural Similarity
/// Index Measure (SSIM)`) are one card under the fullest title, with that title's words.
/// (title, domains, summary, body)
/// Domains are only ever registered ones (`vocab`, the L-Brain's tags.json): a model's free
/// field (「醫學影像」) is mapped to the one domain it names, else left out for `kb-tags`.
fn merge_cards(picked: &[(&lore_catalog::terms::Term, &shelf_server::cards::Titled)], vocab: &Vocabulary) -> std::collections::BTreeMap<usize, (String, Vec<String>, String, String)> {
    let mut group: Vec<usize> = (0..picked.len()).collect();
    fn root(g: &mut [usize], i: usize) -> usize {
        let mut r = i;
        while g[r] != r {
            r = g[r];
        }
        g[i] = r;
        r
    }
    let mut first: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    for (i, (_, x)) in picked.iter().enumerate() {
        for k in title_keys(&x.title) {
            match first.get(&k) {
                Some(&j) => {
                    let (a, b) = (root(&mut group, i), root(&mut group, j));
                    group[a] = b;
                }
                None => {
                    first.insert(k, i);
                }
            }
        }
    }
    // (title, domains, summary, body): the card's own words, from its fullest title's answer
    let mut cards: std::collections::BTreeMap<usize, (String, Vec<String>, String, String)> = std::collections::BTreeMap::new();
    for (i, (t, x)) in picked.iter().enumerate() {
        let c = cards.entry(root(&mut group, i)).or_insert_with(|| (x.title.clone(), Vec::new(), x.summary.clone(), x.body.clone()));
        // the fullest title: one with its acronym, then the longest
        let score = |s: &str| (s.contains('('), s.len());
        if score(&x.title) > score(&c.0) {
            c.0 = x.title.clone();
            c.2 = x.summary.clone();
            c.3 = x.body.clone();
        }
        for d in std::iter::once(&x.field).filter(|f| !f.is_empty()).chain(t.domains.iter()).filter_map(|f| vocab.map_field(f)) {
            if !c.1.contains(&d) {
                c.1.push(d);
            }
        }
    }
    cards
}

/// The names a card title goes by: the title without its brackets, and what is in them
/// (`Structural Similarity Index (SSIM)` → `structural similarity index`, `ssim`).
fn title_keys(title: &str) -> Vec<String> {
    let mut out = Vec::new();
    let (mut base, mut inner, mut depth) = (String::new(), String::new(), 0);
    for c in title.chars() {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                out.push(lore_words::phrase_key(&std::mem::take(&mut inner)));
            }
            _ if depth > 0 => inner.push(c),
            _ => base.push(c),
        }
    }
    out.push(lore_words::phrase_key(&base));
    // spelling apart (`IU-Xray` / `IU X-Ray`)
    let compact: Vec<String> = out.iter().map(|k| k.chars().filter(|c| c.is_alphanumeric()).collect()).collect();
    out.extend(compact);
    out.retain(|k| !k.is_empty());
    out.dedup();
    out
}

/// One call to L-Brain's API while it runs (ports.json `kb`): (status, body); `None` = not running.
fn kb_api(method: &str, path: &str, body: Option<&serde_json::Value>) -> Option<Result<(u16, serde_json::Value), String>> {
    let port = lore_home::ports::live().get("kb").copied()?;
    Some(kb_api_at(port, method, path, body))
}

/// The cards L-Shelf made before they had words of their own (2026-11-13: quotes as the body,
/// no summary) get their summary and body, or go to the L-Brain's trash when the content
/// pass found them a field basic. Only through L-Brain's API (it must be open).
fn refill_cards(cache_dir: &std::path::Path, write: bool) -> Result<String, String> {
    let home = lore_home::Home::discover(&std::env::current_dir().unwrap_or_default());
    let dir = home.app_dir("KnowledgeBase").map(|d| d.join("nodes")).filter(|d| d.is_dir()).ok_or("找不到知識庫（private/KnowledgeBase）")?;
    let titles = shelf_server::cards::Titles::load(cache_dir);
    let by_key: std::collections::HashMap<String, &shelf_server::cards::Titled> = titles.titles.values().filter(|x| x.written && !x.title.is_empty()).flat_map(|x| title_keys(&x.title).into_iter().map(move |k| (k, x))).collect();
    // dropped titles keep no title: find them by the term key
    let dropped: std::collections::HashSet<String> = titles.titles.iter().filter(|(_, x)| x.written && !x.keep).map(|(k, _)| k.to_lowercase()).collect();
    let (mut fill, mut drop, mut left) = (vec![], vec![], 0);
    for e in std::fs::read_dir(&dir).map_err(|e| e.to_string())?.flatten() {
        let Ok(v) = serde_json::from_slice::<serde_json::Value>(&std::fs::read(e.path()).unwrap_or_default()) else { continue };
        let (summary, body, title) = (v["summary"].as_str().unwrap_or(""), v["body"].as_str().unwrap_or(""), v["title"].as_str().unwrap_or(""));
        // only cards L-Shelf made (their learning log says so) that still have no words of their own
        let id = v["id"].as_str().unwrap_or("");
        if !summary.trim().is_empty() || !(body.trim().is_empty() || body.trim_start().starts_with("> ")) || !made_by_loreshelf(&dir, id) {
            continue;
        }
        let keys = title_keys(title);
        match keys.iter().find_map(|k| by_key.get(k)) {
            Some(x) if x.keep => fill.push((v["id"].as_str().unwrap_or("").to_string(), v["revision"].as_u64(), title.to_string(), x.summary.clone(), x.body.clone())),
            Some(_) => drop.push((v["id"].as_str().unwrap_or("").to_string(), title.to_string())),
            None if keys.iter().any(|k| dropped.contains(k)) => drop.push((v["id"].as_str().unwrap_or("").to_string(), title.to_string())),
            None => left += 1,
        }
    }
    let mut out = format!("要補內容 {} 張、移到垃圾桶 {} 張（{}）、還沒有內容可補 {left} 張", fill.len(), drop.len(), drop.iter().map(|d| d.1.as_str()).collect::<Vec<_>>().join("、"));
    if !write {
        return Ok(format!("{out}；加 --write 才會改"));
    }
    let (mut done, mut trashed) = (0, 0);
    for (id, rev, title, summary, body) in &fill {
        match kb_api("PUT", &format!("/api/nodes/{id}"), Some(&serde_json::json!({ "revision": rev, "summary": summary, "body": body }))).ok_or("L-Brain 沒開：打開它再跑")? {
            Ok((200, _)) => done += 1,
            Ok((s, v)) => eprintln!("〈{title}〉沒改：{s} {}", v["error"].as_str().unwrap_or("")),
            Err(e) => eprintln!("〈{title}〉沒改：{e}"),
        }
    }
    for (id, title) in &drop {
        match kb_api("DELETE", &format!("/api/nodes/{id}"), None).ok_or("L-Brain 沒開：打開它再跑")? {
            Ok((200, _)) => trashed += 1,
            Ok((s, v)) => eprintln!("〈{title}〉沒移：{s} {}", v["error"].as_str().unwrap_or("")),
            Err(e) => eprintln!("〈{title}〉沒移：{e}"),
        }
    }
    out = format!("補好 {done} 張，移到垃圾桶 {trashed} 張（可以從 L-Brain 的垃圾桶救回）");
    Ok(out)
}

/// Did L-Shelf make this card? (`progress/<member>/<id>.json`: `{event: created, via: loreshelf}`)
fn made_by_loreshelf(nodes: &std::path::Path, id: &str) -> bool {
    let Some(progress) = nodes.parent().map(|d| d.join("progress")) else { return false };
    std::fs::read_dir(progress).into_iter().flatten().flatten().any(|m| {
        std::fs::read(m.path().join(format!("{id}.json"))).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok()).is_some_and(|v| {
            v["log"].as_array().is_some_and(|l| l.iter().any(|e| e["event"] == "created" && e["via"] == "loreshelf"))
        })
    })
}

/// One card into the L-Brain: its API while it runs (ports.json `kb`), else kb-core on its folder.
fn kb_create(home: &lore_home::Home, card: &serde_json::Value) -> Result<(), String> {
    // only registered domains (a free one would be a colour of its own in L-Brain)
    let vocab = kb_vocab(home);
    let mut card = card.clone();
    let doms: Vec<serde_json::Value> = card["domains"].as_array().map(|a| a.iter().filter_map(|d| d.as_str().and_then(|d| vocab.map_field(d))).map(serde_json::Value::from).collect()).unwrap_or_default();
    card["domains"] = serde_json::Value::from(doms);
    let card = &card;
    if let Some(port) = lore_home::ports::live().get("kb").copied() {
        // every write names its space: the member's personal one (else the first)
        let mut card = card.clone();
        if card.get("space").is_none() {
            let (_, v) = kb_api("GET", "/api/spaces", None).ok_or("L-Brain 沒開")??;
            let spaces = v["spaces"].as_array().cloned().unwrap_or_default();
            let sp = spaces.iter().find(|x| x["kind"] == "personal" && x["is_member"] == true).or(spaces.first()).and_then(|x| x["id"].as_str()).ok_or("知識庫沒有 space")?;
            card["space"] = serde_json::json!(sp);
        }
        let body = card.to_string();
        let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
        use std::io::{Read, Write};
        let mut s = std::net::TcpStream::connect_timeout(&addr, std::time::Duration::from_secs(3)).map_err(|e| e.to_string())?;
        let req = format!("POST /api/nodes HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len());
        s.write_all(req.as_bytes()).map_err(|e| e.to_string())?;
        let mut out = String::new();
        let _ = s.read_to_string(&mut out);
        return if out.starts_with("HTTP/1.1 200") || out.starts_with("HTTP/1.1 201") { Ok(()) } else { Err(format!("L-Brain：{}", out.lines().next().unwrap_or_default())) };
    }
    let root = home.app_dir("KnowledgeBase").filter(|d| d.join("space.toml").is_file()).ok_or("找不到知識庫（private/KnowledgeBase）")?;
    let mut spaces = lore_store::Spaces::new();
    spaces.mount(&root).map_err(|e| e.to_string())?;
    let member = home.prefs().profile.id.unwrap_or_else(|| "me".into());
    let mut kb = kb_core::KnowledgeBase::open(spaces, &member, kb_core::KbOptions::default()).map_err(|e| e.to_string())?;
    let space = kb.spaces_info().map_err(|e| e.to_string())?.first().map(|s| s.id.clone()).ok_or("知識庫沒有 space")?;
    let fields = kb_core::NodeFields {
        title: card["title"].as_str().map(str::to_string),
        summary: card["summary"].as_str().map(str::to_string),
        domains: card["domains"].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()),
        body: card["body"].as_str().map(str::to_string),
        ..Default::default()
    };
    let state = if card["initial_state"] == "learning" { kb_core::State::Learning } else { kb_core::State::Known };
    kb.create_as(&space, fields, Some("loreshelf"), state).map_err(|e| e.to_string())?;
    Ok(())
}

/// The local model sorts the pool (background priority: it waits while the author uses the model).
/// `cloud`: Claude Haiku instead, for the terms found in papers and slide decks only.
fn classify(cache_dir: &std::path::Path, max: Option<usize>, cloud: bool) -> Result<String, String> {
    let _llm_guard = LlmGuard;
    let home = lore_home::Home::discover(&std::env::current_dir().unwrap_or_default());
    let known = known_cards(&home);
    // the reader's fields: the domains of his cards, most frequent first
    let mut doms: std::collections::BTreeMap<&str, usize> = std::collections::BTreeMap::new();
    for k in &known {
        for d in &k.domains {
            *doms.entry(d.as_str()).or_default() += 1;
        }
    }
    let mut doms: Vec<(&str, usize)> = doms.into_iter().collect();
    doms.sort_by(|a, b| b.1.cmp(&a.1));
    // the prompt reads the fields by name: the zh labels of tags.json
    let vocab = kb_vocab(&home);
    let fields: Vec<String> = doms.into_iter().take(5).map(|d| vocab.label(d.0).to_string()).collect();
    let llm = shelf_server::llm::Llm::new(home.clone());
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?;
    let t0 = std::time::Instant::now();
    let r = rt.block_on(async {
        let p = llm.provider(if cloud { shelf_server::llm::TASK_CARD_TITLES } else { shelf_server::llm::TASK_CLASSIFY }).await?;
        shelf_server::classify::run(cache_dir, &*p, &fields, &reader_filters(&home), max, cloud, |done, total| eprintln!("{done} / {total}")).await
    })?;
    let added = ignore_words(&home, cache_dir, true)?;
    let pool = lore_catalog::terms::Pool::load(cache_dir).unwrap_or_default();
    let count = |v: &str| pool.terms.iter().filter(|t| t.verdict.as_deref() == Some(v)).count();
    Ok(format!(
        "這次問了 {}，答了 {}（{} 批沒有結果）；全部：術語 {}、一般詞 {}、名稱 {}、雜訊 {}，還沒分 {}；{} 秒\n{added}",
        r.asked, r.answered, r.failed_batches, count("term"), count("general"), count("name"), count("junk"), r.left, t0.elapsed().as_secs()
    ))
}

/// 歸位 phase A: the plan (settings made once from the home folder), a summary, or one page of rows.
fn plan(catalog_dir: &std::path::Path, cache_dir: &std::path::Path, source: Option<PathBuf>, page: usize) -> Result<String, String> {
    use shelf_server::filing::{self, Settings};
    let settings = match Settings::load(catalog_dir) {
        Some(s) => s,
        None => {
            let home = std::env::var_os("HOME").map(PathBuf::from).ok_or("找不到家目錄")?;
            let s = Settings::default_for(&home);
            let b = serde_json::to_vec_pretty(&s).map_err(|e| e.to_string())?;
            store::write_atomic(&catalog_dir.join(filing::SETTINGS), &b).map_err(|e| e.to_string())?;
            s
        }
    };
    let mut idx = shelf_server::index::Index::load(catalog_dir, &lore_catalog::extract::Extract::dir(cache_dir));
    // the catalogue remembers where a file was seen; only where it is now can move
    for e in &mut idx.entries {
        e.paths.retain(|p| std::fs::symlink_metadata(p).is_ok());
    }
    let made = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs().to_string()).unwrap_or_default();
    let mut p = filing::plan(&idx.entries, &settings, &made);
    shelf_server::filing_ai::apply(&mut p, &shelf_server::filing_ai::Guesses::load(catalog_dir), &settings.topics);
    let b = serde_json::to_vec_pretty(&p).map_err(|e| e.to_string())?;
    store::write_atomic(&catalog_dir.join(filing::PLAN), &b).map_err(|e| e.to_string())?;
    if let Some(src) = source {
        let rows: Vec<&filing::Row> = p.rows.iter().filter(|r| std::path::Path::new(&r.from).starts_with(&src)).collect();
        let pages = rows.len().div_ceil(20).max(1);
        let mut out = format!("{}：{} 列，第 {page} / {pages} 頁\n", src.display(), rows.len());
        for r in rows.iter().skip((page.max(1) - 1) * 20).take(20) {
            let rel = std::path::Path::new(&r.from).strip_prefix(&src).map(|x| x.display().to_string()).unwrap_or_else(|_| r.from.clone());
            let what = if r.files > 1 { format!("{rel}/（{} 個檔）", r.files) } else { rel };
            let to = r.target.clone().unwrap_or_else(|| "（不搬：規則判斷不了）".into());
            let flags = if r.flags.is_empty() { String::new() } else { format!(" [{}]", r.flags.join(", ")) };
            out += &format!("  {what}  →  {to}  ·{}{flags}\n", r.reason);
        }
        return Ok(out);
    }
    let mut out = format!("歸位計畫（只是計畫，沒有搬任何東西）：根資料夾 {}；不動的資料夾 {} 個（{}）\n", settings.root.display(), settings.keep.len(), filing::SETTINGS);
    out += "來源 · 列 · 檔案 · 判斷不了 · 要定主題 · 要英文名\n";
    for (s, n) in filing::summary(&p, &settings.sources) {
        out += &format!("  {s} · {} · {} · {} · {} · {}\n", n[0], n[1], n[2], n[3], n[4]);
    }
    let mut tops: std::collections::BTreeMap<String, usize> = std::collections::BTreeMap::new();
    for r in &p.rows {
        let t = r.target.as_deref().map(|t| t.split('/').take(if t.starts_with("Research") { 3 } else { 2 }).collect::<Vec<_>>().join("/")).unwrap_or_else(|| "（判斷不了）".into());
        *tops.entry(t).or_default() += r.files;
    }
    out += "去向（檔案數）：\n";
    for (t, n) in tops {
        out += &format!("  {t}: {n}\n");
    }
    Ok(out)
}

/// 歸位 phase B (from the command line): the rows of the saved plan under `src` that the rules
/// are sure of, moved as one batch (rename only) and journaled for `undo`.
fn move_certain(catalog_dir: &std::path::Path, src: &std::path::Path, dry: bool, model: bool) -> Result<String, String> {
    use shelf_server::filing::{self, Plan};
    let b = std::fs::read(catalog_dir.join(filing::PLAN)).map_err(|_| "還沒有計畫；先執行 loreshelf-cli plan")?;
    let p: Plan = serde_json::from_slice(&b).map_err(|e| e.to_string())?;
    let rows: Vec<filing::Row> = p.rows.into_iter().filter(|r| std::path::Path::new(&r.from).starts_with(src) && if model { r.flags.iter().any(|f| f == "by-model") && r.target.is_some() } else { filing::certain(r) }).collect();
    let mut out = String::new();
    if dry {
        for r in &rows {
            let to = filing::dest(r, &p.root).map(|d| d.display().to_string()).unwrap_or_default();
            out += &format!("  {}  →  {to}\n", r.from);
        }
        return Ok(format!("{out}{} {} 列（{} 個檔）；沒有搬", if model { "模型放的" } else { "確定的" }, rows.len(), rows.iter().map(|r| r.files).sum::<usize>()));
    }
    let at = now_rfc3339();
    let (batch, skipped) = filing::apply(&rows, &p.root, &catalog_dir.join(filing::JOURNAL), &at);
    if !batch.moves.is_empty() {
        filing::record_moves_in_catalog(catalog_dir, &batch.moves, &at);
    }
    for m in &batch.moves {
        out += &format!("  {}  →  {}\n", m.from, m.to);
    }
    for s in &skipped {
        out += &format!("  沒搬：{s}\n");
    }
    Ok(format!("{out}搬了 {} 列，沒搬 {}（loreshelf-cli undo 可以整批復原）", batch.moves.len(), skipped.len()))
}

/// 歸位 phase D: the files under `src` (default: every source) the rules left open, asked of the
/// models — a paper or deck's text alone to Claude, everything else to the local model — then the
/// plan again with the answers.
fn guess(catalog_dir: &std::path::Path, cache_dir: &std::path::Path, src: Option<PathBuf>) -> Result<String, String> {
    use shelf_server::filing::{self, Plan, Settings, OPEN};
    plan(catalog_dir, cache_dir, None, 1)?;
    let p: Plan = serde_json::from_slice(&std::fs::read(catalog_dir.join(filing::PLAN)).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    let settings = Settings::load(catalog_dir);
    let idx = shelf_server::index::Index::load(catalog_dir, &lore_catalog::extract::Extract::dir(cache_dir));
    let by_id: std::collections::HashMap<&str, &shelf_server::index::Entry> = idx.entries.iter().map(|e| (e.item.id.as_str(), e)).collect();
    let ft_dir = lore_catalog::fulltext::FullText::dir(cache_dir);
    let mut asks = Vec::new();
    let mut seen_ids = std::collections::HashSet::new();
    for r in &p.rows {
        let open = r.target.as_deref().is_none_or(|t| t.contains(OPEN));
        if !open || r.id.is_empty() || r.flags.iter().any(|f| f == "by-model") || src.as_ref().is_some_and(|s| !std::path::Path::new(&r.from).starts_with(s)) {
            continue;
        }
        if !seen_ids.insert(r.id.clone()) {
            continue;
        }
        let Some(e) = by_id.get(r.id.as_str()) else { continue };
        if let Some(a) = ask_of(e, &ft_dir, settings.as_ref()) {
            asks.push(a);
        }
    }
    let (asked, answered) = ask_models(catalog_dir, &asks)?;
    let summary = plan(catalog_dir, cache_dir, None, 1)?;
    Ok(format!("這次問了 {asked}，答了 {answered}\n{}", summary.lines().take(5).collect::<Vec<_>>().join("\n")))
}

/// What a file is asked with: never a secret; personal files stay local (`forced_personal: true`,
/// `cloud: false`); its first text (the whole text's start when the first pages say little); to
/// the cloud only a non-personal paper or deck with enough text.
fn ask_of(e: &shelf_server::index::Entry, ft_dir: &std::path::Path, settings: Option<&shelf_server::filing::Settings>) -> Option<shelf_server::filing_ai::Ask> {
    if e.item.categories.iter().any(|c| c == "secret") || lore_catalog::category::secret_name(&e.item.kind, &e.item.name) {
        return None;
    }
    let mut text = e.text.clone();
    if text.trim().chars().count() < 200 {
        if let Some(ft) = lore_catalog::fulltext::FullText::load(ft_dir, &e.item.id) {
            text = ft.joined().chars().take(3000).collect();
        }
    }
    let forced_personal = e.item.sensitive
        || e.item.categories.iter().any(|c| c == "personal")
        || settings.is_some_and(|s| e.paths.iter().any(|p| s.is_personal(std::path::Path::new(p))))
        || e.paths.iter().any(|p| lore_catalog::tags::read_finder_tags(std::path::Path::new(p)).iter().any(|t| lore_catalog::tags::is_personal_tag(t)));
    let cloud = !forced_personal && e.item.cloud_ok && text.trim().chars().count() >= 200;
    Some(shelf_server::filing_ai::Ask { id: e.item.id.clone(), name: e.item.name.clone(), text, cloud, forced_personal })
}

/// Labels for every catalogued file with something to read (or a project / dataset name), the
/// same two routes as `guess`; the answers also serve the plan.
fn labels(catalog_dir: &std::path::Path, cache_dir: &std::path::Path, count_only: bool) -> Result<String, String> {
    let idx = shelf_server::index::Index::load(catalog_dir, &lore_catalog::extract::Extract::dir(cache_dir));
    let ft_dir = lore_catalog::fulltext::FullText::dir(cache_dir);
    let have = shelf_server::filing_ai::Guesses::load(catalog_dir);
    let settings = shelf_server::filing::Settings::load(catalog_dir);
    let asks: Vec<_> = idx
        .entries
        .iter()
        .filter(|e| !have.guesses.get(&e.item.id).is_some_and(|g| g.reviewed_local))
        .filter(|e| matches!(e.item.kind.as_str(), "pdf" | "document" | "slides" | "text" | "latex" | "spreadsheet" | "code" | "project" | "dataset" | "ebook"))
        .filter_map(|e| ask_of(e, &ft_dir, settings.as_ref()))
        .collect();
    let n_cloud = asks.iter().filter(|a| a.cloud).count();
    if count_only {
        return Ok(format!("還沒有標籤的 {}：Claude（只送內容）{n_cloud}、本機 {}", asks.len(), asks.len() - n_cloud));
    }
    let (asked, answered) = ask_models(catalog_dir, &asks)?;
    Ok(format!("這次問了 {asked}，答了 {answered}"))
}

/// Papers and decks to Claude (their text only), the rest to the local model.
fn ask_models(catalog_dir: &std::path::Path, asks: &[shelf_server::filing_ai::Ask]) -> Result<(usize, usize), String> {
    let _llm_guard = LlmGuard;
    let o = ask_models_mode(catalog_dir, asks, false, &|| None)?;
    Ok((o.asked, o.answered))
}

/// Like [`ask_models`], with `local_only = true` forcing every item onto the local model (`cloud = None`).
/// `left`: how long the models may still be used. Getting a model, and every request, is cut off
/// when it runs out, and the runtime is dropped without waiting for what a cut-off call left behind.
fn ask_models_mode(catalog_dir: &std::path::Path, asks: &[shelf_server::filing_ai::Ask], local_only: bool, left: shelf_server::filing_ai::TimeLeft<'_>) -> Result<shelf_server::filing_ai::Outcome, String> {
    use shelf_server::filing_ai::{self, Outcome, within};
    let _llm_guard = LlmGuard;
    let home = lore_home::Home::discover(&std::env::current_dir().unwrap_or_default());
    let llm = shelf_server::llm::Llm::new(home);
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?;
    let n_cloud = if local_only { 0 } else { asks.iter().filter(|a| a.cloud).count() };
    eprintln!("要問 {}：Claude（只送內容）{n_cloud}、本機 {}", asks.len(), asks.len() - n_cloud);
    let out = rt.block_on(async {
        let time_up = || Outcome { asked: asks.len(), total: asks.len(), stopped: true, ..Outcome::default() };
        let cloud = if local_only || n_cloud == 0 {
            None
        } else {
            match within(left, llm.provider(shelf_server::llm::TASK_FILING_PAPERS)).await {
                None => return Ok(time_up()),
                Some(Ok(p)) => Some(p),
                Some(Err(e)) => {
                    eprintln!("Claude 不能用（{e}），論文也交給本機模型");
                    None
                }
            }
        };
        let Some(local) = within(left, llm.provider(shelf_server::llm::TASK_FILING_FILES)).await else { return Ok(time_up()) };
        let local = local?;
        filing_ai::run_until(catalog_dir, asks, cloud.as_deref(), &*local, |d, t| eprintln!("{d} / {t}"), left).await
    });
    // a cut-off model request may still be waiting for its turn on a worker thread: do not wait for it
    rt.shutdown_background();
    out
}

/// True iff `pmset -g batt` output shows AC power.
fn parse_ac_power(pmset_out: &str) -> bool {
    pmset_out.contains("AC Power")
}

/// Extracts user idle duration in whole seconds from `ioreg -c IOHIDSystem` output (`"HIDIdleTime"` in ns).
fn parse_idle_secs(ioreg_out: &str) -> Option<u64> {
    for line in ioreg_out.lines() {
        let Some((_, rest)) = line.split_once("\"HIDIdleTime\"") else { continue };
        let Some((_, rhs)) = rest.split_once('=') else { continue };
        let digits: String = rhs.trim().chars().take_while(|c| c.is_ascii_digit()).collect();
        if let Ok(ns) = digits.parse::<u64>() {
            return Some(ns / 1_000_000_000);
        }
    }
    None
}

/// Formats a Unix timestamp in seconds as UTC RFC 3339 (`YYYY-MM-DDTHH:MM:SSZ`).
fn format_rfc3339(unix_secs: u64) -> String {
    let days = (unix_secs / 86_400) as i64;
    let sod = unix_secs % 86_400;
    let (hour, min, sec) = (sod / 3600, (sod % 3600) / 60, sod % 60);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = y + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}T{hour:02}:{min:02}:{sec:02}Z")
}

fn now_rfc3339() -> String {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
    format_rfc3339(secs)
}

#[cfg(target_os = "macos")]
fn notify_macos(auto_moved: usize, pending: usize) {
    let body = match (auto_moved, pending) {
        (0, p) => format!("有 {p} 筆檔案待確認歸位，請開啟 L-Shelf 查看"),
        (m, 0) => format!("已自動歸位 {m} 筆高信心檔案（可在 L-Shelf 一鍵復原）"),
        (m, p) => format!("已自動歸位 {m} 筆，尚有 {p} 筆待確認歸位，請開啟 L-Shelf 查看"),
    };
    let script = format!("display notification \"{body}\" with title \"L-Shelf\"");
    let _ = std::process::Command::new("osascript").args(["-e", &script]).output();
}

#[cfg(not(target_os = "macos"))]
fn notify_macos(_auto_moved: usize, _pending: usize) {}

/// The options of `auto`; the hours default to [`AUTO_HOURS`] (there is no way to turn them off).
fn parse_auto_args(args: &[String]) -> Result<AutoOpts<'static>, String> {
    let mut o = AutoOpts { local_only: false, ac_only: false, idle_mins: 0, auto_move: false, notify: false, window: AUTO_HOURS, clock: &local_secs_of_day };
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--local-only" => o.local_only = true,
            "--ac-only" => o.ac_only = true,
            "--auto-move" => o.auto_move = true,
            "--notify" => o.notify = true,
            "--idle-mins" => {
                i += 1;
                o.idle_mins = args.get(i).ok_or_else(|| USAGE.to_string())?.parse::<u64>().map_err(|_| USAGE.to_string())?;
            }
            s if s.starts_with("--idle-mins=") => {
                o.idle_mins = s["--idle-mins=".len()..].parse::<u64>().map_err(|_| USAGE.to_string())?;
            }
            "--hours" => {
                i += 1;
                o.window = Window::parse(args.get(i).ok_or_else(|| USAGE.to_string())?)?;
            }
            s if s.starts_with("--hours=") => o.window = Window::parse(&s["--hours=".len()..])?,
            _ => return Err(USAGE.into()),
        }
        i += 1;
    }
    Ok(o)
}

/// What `auto` is told: the options of the command line, the hours it may run in and the clock
/// (seconds since local midnight; tests give their own).
struct AutoOpts<'a> {
    local_only: bool,
    ac_only: bool,
    idle_mins: u64,
    auto_move: bool,
    notify: bool,
    window: Window,
    clock: &'a dyn Fn() -> u32,
}

/// `f` on a thread of its own, unless `left` runs out first: then `None`, and the thread is left
/// behind (the process ends soon after). For the commons steps that have no way to be stopped.
fn within_thread<T: Send + 'static>(left: std::time::Duration, f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    let (tx, rx) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(f());
    });
    match rx.recv_timeout(left) {
        Ok(v) => Some(v),
        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => None,
        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => panic!("離峰整理的一個步驟異常中止"),
    }
}

/// Off-hours automated pipeline, only inside `o.window` (default 03:00–06:00, local time): optional
/// AC power & idle guards, scan, fulltext extraction, local-first AI tagging, Finder tag sync,
/// filing plan refresh, optional high-confidence auto-move (journaled for 1-click undo + catalog
/// path sync), last-auto stamp, and optional macOS notification. Outside the window it does
/// nothing. At the end of the window it stops: no step starts after it, the scan, the extraction
/// and every model request are cut off at it, what is finished stays saved. Always releases
/// local-model RAM on exit.
fn auto(catalog_dir: &std::path::Path, cache_dir: &std::path::Path, o: &AutoOpts<'_>) -> Result<String, String> {
    use shelf_server::filing::{self, Settings};
    use std::time::Duration;
    let clock = o.clock;
    // time left in the window; None = it is over (or never began)
    let left = || o.window.left(clock());
    if left().is_none() {
        eprintln!("現在不在可以執行的時段（{}），不做", o.window.label());
        return Ok(String::new());
    }
    if o.ac_only {
        if let Ok(out) = std::process::Command::new("pmset").args(["-g", "batt"]).output() {
            if out.status.success() && !parse_ac_power(&String::from_utf8_lossy(&out.stdout)) {
                return Ok("未插電，略過本次離峰整理".into());
            }
        }
    }
    if o.idle_mins > 0 {
        if let Ok(out) = std::process::Command::new("ioreg").args(["-c", "IOHIDSystem"]).output() {
            if out.status.success() && parse_idle_secs(&String::from_utf8_lossy(&out.stdout)).is_some_and(|s| s < o.idle_mins.saturating_mul(60)) {
                return Ok(format!("使用中（閒置不足 {} 分鐘），略過本次離峰整理", o.idle_mins));
            }
        }
    }
    let _llm_guard = LlmGuard;
    let t0 = std::time::Instant::now();
    let settings = match Settings::load(catalog_dir) {
        Some(s) => s,
        None => {
            let home = std::env::var_os("HOME").map(PathBuf::from).ok_or("找不到家目錄")?;
            let s = Settings::default_for(&home);
            s.save(catalog_dir)?;
            s
        }
    };
    let moving = (o.auto_move || settings.auto_move) && !settings.root.as_os_str().is_empty();
    // the steps: scan, extraction, models, [Finder tags], plan, [moves]
    let steps_total = 4 + usize::from(settings.sync_finder_tags) + usize::from(moving);
    let mut steps_done = 0usize;
    // set when a step was cut off or not started: what it says of the model step
    let mut model_part: Option<(usize, usize)> = None;
    // The end of the run: the one line to stderr, and what the command prints.
    let stop = |steps_done: usize, model_part: Option<(usize, usize)>, said: String| -> Result<String, String> {
        let part = model_part.map(|(d, t)| format!("（模型標記 {d} / {t} 個檔）")).unwrap_or_default();
        eprintln!("{} 到了，先停；做完 {steps_done} / {steps_total}{part}，下次接著做", o.window.end_label());
        Ok(format!("離峰整理沒做完：{said}"))
    };

    let roots: Vec<PathBuf> = settings.sources.iter().filter(|p| p.is_dir()).cloned().collect();
    let mut scanned = 0u64;
    if !roots.is_empty() {
        let Some(l) = left() else { return stop(steps_done, model_part, "掃描還沒開始".into()) };
        let (cat, cache) = (catalog_dir.to_path_buf(), cache_dir.to_path_buf());
        let r = within_thread(l, move || {
            lore_catalog::scan(&ScanConfig { roots, catalog_dir: cat, cache_dir: cache, guard: Guard::default() }).map(|out| out.report.files).map_err(|e| e.to_string())
        });
        match r {
            Some(r) => scanned = r?,
            None => return stop(steps_done, model_part, "掃描時間到了，沒掃完（下次重掃）".into()),
        }
    }
    steps_done += 1;
    let mut filled = lore_catalog::fulltext::Filled::default();
    if catalog_dir.join("files").is_dir() {
        let Some(l) = left() else { return stop(steps_done, model_part, "補讀全文還沒開始".into()) };
        let (cat, cache) = (catalog_dir.to_path_buf(), cache_dir.to_path_buf());
        // each file's text is saved as soon as it is read
        match within_thread(l, move || lore_catalog::fulltext::fill(&cat, &cache, |_, _| {}).map_err(|e| e.to_string())) {
            Some(r) => filled = r?,
            None => return stop(steps_done, model_part, "補讀全文時間到了（讀完的已存，下次接著讀）".into()),
        }
    }
    steps_done += 1;
    let extract_dir = lore_catalog::extract::Extract::dir(cache_dir);
    let idx = shelf_server::index::Index::load(catalog_dir, &extract_dir);
    let ft_dir = lore_catalog::fulltext::FullText::dir(cache_dir);
    let have = shelf_server::filing_ai::Guesses::load(catalog_dir);
    let asks: Vec<_> = idx
        .entries
        .iter()
        .filter(|e| !have.guesses.get(&e.item.id).is_some_and(|g| g.reviewed_local))
        .filter(|e| matches!(e.item.kind.as_str(), "pdf" | "document" | "slides" | "text" | "latex" | "spreadsheet" | "code" | "project" | "dataset" | "ebook" | "image"))
        .filter_map(|e| ask_of(e, &ft_dir, Some(&settings)))
        .collect();
    let (mut asked, mut answered) = (0, 0);
    if !asks.is_empty() {
        if left().is_none() {
            return stop(steps_done, Some((0, asks.len())), "模型標記還沒開始".into());
        }
        // the models get what is left of the window, asked again before each batch
        let time_left = || Some(left().unwrap_or(Duration::ZERO));
        let m = ask_models_mode(catalog_dir, &asks, o.local_only, &time_left)?;
        (asked, answered) = (m.asked, m.answered);
        if m.stopped {
            model_part = Some((m.done, m.total));
            return stop(steps_done, model_part, format!("模型標記做了 {answered}/{asked}（答完的已存，下次接著問）"));
        }
    }
    steps_done += 1;
    let mut idx = shelf_server::index::Index::load(catalog_dir, &extract_dir);
    let mut synced = 0;
    if settings.sync_finder_tags {
        if left().is_none() {
            return stop(steps_done, model_part, "Finder 標籤還沒開始".into());
        }
        synced = shelf_server::filing_ai::sync_tags_to_disk(&idx.entries, catalog_dir, &settings);
        steps_done += 1;
    }
    if left().is_none() {
        return stop(steps_done, model_part, "歸位計畫還沒更新".into());
    }
    for e in &mut idx.entries {
        e.paths.retain(|p| std::fs::symlink_metadata(p).is_ok());
    }
    let now = now_rfc3339();
    let mut p = filing::plan(&idx.entries, &settings, &now);
    let guesses = shelf_server::filing_ai::Guesses::load(catalog_dir);
    let placed_guesses = shelf_server::filing_ai::Guesses {
        version: guesses.version,
        guesses: guesses
            .guesses
            .iter()
            .filter(|(_, g)| !g.target.is_empty() || g.reviewed_local)
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect(),
    };
    shelf_server::filing_ai::apply(&mut p, &placed_guesses, &settings.topics);
    for r in &mut p.rows {
        let is_pers = settings.is_personal(std::path::Path::new(&r.from)) || (!r.id.is_empty() && guesses.guesses.get(&r.id).is_some_and(|g| g.personal));
        if is_pers && !r.flags.iter().any(|f| f == "personal") {
            r.flags.push("personal".into());
        }
    }
    steps_done += 1;
    let mut auto_moved = 0usize;
    // A batch of moves is never started after the end of the window. Once started, `filing::apply`
    // runs on this thread to its last row (no clock, no timeout, nothing cuts it), journaling each
    // rename, so a started batch is always finished, and then the catalog and the plan follow.
    let moves_allowed = moving && left().is_some();
    if moves_allowed {
        let safe_rows: Vec<filing::Row> = p.rows.iter().filter(|r| filing::auto_movable(r)).cloned().collect();
        if !safe_rows.is_empty() {
            let (batch, _skipped) = filing::apply(&safe_rows, &settings.root, &catalog_dir.join(filing::JOURNAL), &now);
            auto_moved = batch.moves.len();
            if !batch.moves.is_empty() {
                filing::record_moves_in_catalog(catalog_dir, &batch.moves, &now);
                let moved_from: std::collections::HashSet<&str> = batch.moves.iter().map(|m| m.from.as_str()).collect();
                p.rows.retain(|r| !moved_from.contains(r.from.as_str()));
            }
        }
        steps_done += 1;
    }
    filing::save_plan(catalog_dir, &p)?;
    if moving && !moves_allowed {
        // the plan is saved; the moves wait for the next run
        return stop(steps_done, model_part, "歸位計畫已更新，自動歸位留給下次".into());
    }
    filing::write_last_auto(catalog_dir, &now)?;
    if o.notify && (auto_moved > 0 || !p.rows.is_empty()) {
        notify_macos(auto_moved, p.rows.len());
    }
    Ok(format!(
        "離峰整理完成：掃描 {scanned} 個檔、補讀全文 {}（有文字 {}）、模型標記 {answered}/{asked}、同步 Finder 標籤 {synced}、自動歸位 {auto_moved} 筆、待確認歸位 {} 筆；{} 秒",
        filled.read,
        filled.with_text,
        p.rows.len(),
        t0.elapsed().as_secs()
    ))
}

/// The ignore list every reader of papers uses (L-Reader's 「這不是術語」, also read by
/// L-Paper and lore-learn).
fn ignore_file(home: &lore_home::Home) -> Option<PathBuf> {
    home.app_dir("LoreReader").filter(|d| d.is_dir()).map(|d| d.join("ignore-words.txt"))
}

/// The word filters with the author's ignore list.
fn reader_filters(home: &lore_home::Home) -> lore_words::Filters {
    ignore_file(home).map(|p| lore_words::Filters::with_file(&p)).unwrap_or_default()
}

/// Keys that never enter the pool: the ignore list and my-vocab (words of his own papers).
fn skip_keys(home: &lore_home::Home) -> std::collections::HashSet<String> {
    let mut out = std::collections::HashSet::new();
    if let Some(p) = ignore_file(home) {
        for l in lore_words::read_lines(&p) {
            let l = l.split('#').next().unwrap_or("").trim().to_string();
            if !l.is_empty() {
                out.insert(lore_words::phrase_key(&l));
            }
        }
    }
    let vocab = home.shared_dir().map(|d| d.join("my-vocab.json")).and_then(|p| std::fs::read(p).ok()).and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok());
    for e in vocab.iter().flat_map(|v| v["entries"].as_array().into_iter().flatten()) {
        if let Some(k) = e["key"].as_str() {
            out.insert(k.to_string());
        }
    }
    out
}

/// General words and names of the pool → the shared ignore list (appended, tagged).
fn ignore_words(home: &lore_home::Home, cache_dir: &std::path::Path, write: bool) -> Result<String, String> {
    let mut pool = lore_catalog::terms::Pool::load(cache_dir).ok_or("還沒有候選詞；先執行 loreshelf-cli terms")?;
    let path = ignore_file(home).ok_or("找不到 private/LoreReader（從 LoreForge 資料夾裡執行）")?;
    let filters = reader_filters(home);
    shelf_server::classify::settle(&mut pool, &filters);
    let cur = std::fs::read_to_string(&path).unwrap_or_default();
    let lines = shelf_server::classify::ignore_lines(&pool, &filters, &cur);
    if !write || lines.is_empty() {
        return Ok(format!("可加進「這不是術語」清單的一般詞與名稱 {} 個{}", lines.len(), if write { "" } else { "；加 --write 才會寫入" }));
    }
    let mut out = cur.trim_end().to_string();
    if !out.is_empty() {
        out.push('\n');
    }
    out += &lines.join("\n");
    out.push('\n');
    store::write_atomic(&path, out.as_bytes()).map_err(|e| e.to_string())?;
    Ok(format!("「這不是術語」清單加了 {} 個一般詞與名稱（標 {}）", lines.len(), shelf_server::classify::IGNORE_TAG))
}

/// The words the model called general under the old rule (field basics counted as general) that
/// are not everyday words (author, 2026-11-14: only what an ordinary middle schooler knows): asked
/// again by `classify`, and taken off the shared ignore list meanwhile (only `# L-Shelf` lines).
fn recheck_general(home: &lore_home::Home, cache_dir: &std::path::Path, write: bool) -> Result<String, String> {
    let mut pool = lore_catalog::terms::Pool::load(cache_dir).ok_or("還沒有候選詞；先執行 loreshelf-cli terms")?;
    let path = ignore_file(home).ok_or("找不到 private/LoreReader（從 LoreForge 資料夾裡執行）")?;
    let filters = lore_words::Filters::default();
    let again: std::collections::HashSet<String> = pool.terms.iter().filter(|t| t.verdict.as_deref() == Some("general") && !filters.is_everyday(&t.label)).map(|t| lore_words::phrase_key(&t.label)).collect();
    let cur = std::fs::read_to_string(&path).unwrap_or_default();
    let tag = shelf_server::classify::IGNORE_TAG;
    let kept: Vec<&str> = cur.lines().filter(|l| !(l.contains(tag) && again.contains(&lore_words::phrase_key(l.split('#').next().unwrap_or("").trim())))).collect();
    let removed = cur.lines().count() - kept.len();
    if !write {
        return Ok(format!("要重新判斷的詞 {}（清單上拿掉 {removed} 行）；加 --write 才會改", again.len()));
    }
    for t in pool.terms.iter_mut().filter(|t| t.verdict.as_deref() == Some("general") && again.contains(&lore_words::phrase_key(&t.label))) {
        t.verdict = None;
        t.field = None;
    }
    pool.save(cache_dir).map_err(|e| e.to_string())?;
    store::write_atomic(&path, (kept.join("\n") + "\n").as_bytes()).map_err(|e| e.to_string())?;
    Ok(format!("{} 個詞等 classify 重新判斷；清單拿掉 {removed} 行", again.len()))
}

/// The L-Brain's cards (titles, aliases, domains) and the member's state of each, read from
/// its folders (`KB_SPACES`, else `private/KnowledgeBase`); never written.
fn known_cards(home: &lore_home::Home) -> Vec<lore_catalog::terms::Known> {
    let spaces: Vec<PathBuf> = match std::env::var("KB_SPACES") {
        Ok(v) if !v.is_empty() => v.split(':').map(PathBuf::from).collect(),
        _ => home.app_dir("KnowledgeBase").into_iter().collect(),
    };
    let member = std::env::var("KB_MEMBER").ok().or_else(|| home.prefs().profile.id).unwrap_or_else(|| "me".into());
    let mut out = Vec::new();
    for root in spaces.into_iter().filter(|d| d.join("space.toml").is_file()) {
        let Ok(rd) = std::fs::read_dir(root.join("nodes")) else { continue };
        for f in rd.flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "json")) {
            let Some(v) = std::fs::read(&f).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok()) else { continue };
            let strs = |k: &str| v[k].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default();
            let (Some(id), Some(title)) = (v["id"].as_str(), v["title"].as_str()) else { continue };
            let state = std::fs::read(root.join("progress").join(&member).join(format!("{id}.json"))).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok()).and_then(|p| p["state"].as_str().map(str::to_string)).unwrap_or_default();
            out.push(lore_catalog::terms::Known { title: title.to_string(), aliases: strs("aliases"), domains: strs("domains"), state });
        }
    }
    out
}

/// The L-Brain's registered domains and tags (`private/KnowledgeBase/tags.json`; empty
/// when there is none).
fn kb_vocab(home: &lore_home::Home) -> Vocabulary {
    home.app_dir("KnowledgeBase").and_then(|d| Vocabulary::load(&d.join("tags.json")).ok()).unwrap_or_default()
}

/// Where L-Brain writes go: its API while it runs, else kb-core on its folder.
enum KbTarget {
    Api(u16),
    Folder { root: PathBuf, member: String },
}

fn kb_target(home: &lore_home::Home) -> Result<KbTarget, String> {
    if let Some(port) = lore_home::ports::live().get("kb").copied() {
        return Ok(KbTarget::Api(port));
    }
    let root = home.app_dir("KnowledgeBase").filter(|d| d.join("space.toml").is_file()).ok_or("找不到知識庫（private/KnowledgeBase）")?;
    Ok(KbTarget::Folder { root, member: home.prefs().profile.id.unwrap_or_else(|| "me".into()) })
}

/// One call to an L-Brain on `port`: (status, body).
fn kb_api_at(port: u16, method: &str, path: &str, body: Option<&serde_json::Value>) -> Result<(u16, serde_json::Value), String> {
    use std::io::{Read, Write};
    let addr = std::net::SocketAddr::from(([127, 0, 0, 1], port));
    let mut s = std::net::TcpStream::connect_timeout(&addr, std::time::Duration::from_secs(3)).map_err(|e| e.to_string())?;
    let b = body.map(|b| b.to_string()).unwrap_or_default();
    let req = format!("{method} {path} HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{b}", b.len());
    s.write_all(req.as_bytes()).map_err(|e| e.to_string())?;
    let mut out = String::new();
    let _ = s.read_to_string(&mut out);
    let status = out.split_whitespace().nth(1).and_then(|c| c.parse().ok()).unwrap_or(0);
    let json = out.split_once("\r\n\r\n").and_then(|(_, b)| serde_json::from_str(b.trim()).ok()).unwrap_or(serde_json::Value::Null);
    Ok((status, json))
}

/// The cards of an L-Brain folder (read only), with their revision.
fn read_cards(nodes: &std::path::Path) -> Vec<(shelf_server::kbtags::Card, u64)> {
    let mut out = Vec::new();
    for f in std::fs::read_dir(nodes).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "json")) {
        let Some(v) = std::fs::read(&f).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok()) else { continue };
        let strs = |k: &str| -> Vec<String> { v[k].as_array().map(|a| a.iter().filter_map(|x| x.as_str().map(str::to_string)).collect()).unwrap_or_default() };
        let (Some(id), Some(title)) = (v["id"].as_str(), v["title"].as_str()) else { continue };
        let s = |k: &str| v[k].as_str().unwrap_or("").to_string();
        out.push((shelf_server::kbtags::Card { id: id.into(), title: title.into(), summary: s("summary"), body: s("body"), domains: strs("domains"), tags: strs("tags"), local_only: false }, v["revision"].as_u64().unwrap_or(0)));
    }
    out.sort_by(|a, b| a.0.id.cmp(&b.0.id));
    out
}

/// Every card's domains and 2–4 tags from the vocabulary (`--vocab`, default the KB's own
/// tags.json), on Claude Haiku (the local model only when Haiku is unavailable). Without `--write` only a list; with it, the vocabulary goes into tags.json and
/// each card is edited through L-Brain (its API with the card's revision, else kb-core).
fn kb_tags(cache_dir: &std::path::Path, write: bool, sample: Option<usize>, ids: &[String], vocab_file: Option<PathBuf>) -> Result<String, String> {
    use shelf_server::kbtags;
    let _llm_guard = LlmGuard;
    let home = lore_home::Home::discover(&std::env::current_dir().unwrap_or_default());
    let kb_dir = home.app_dir("KnowledgeBase").filter(|d| d.join("nodes").is_dir()).ok_or("找不到知識庫（private/KnowledgeBase）")?;
    let vocab = match &vocab_file {
        Some(p) => Vocabulary::load(p)?,
        None => kb_vocab(&home),
    };
    if vocab.tags.is_empty() {
        return Err("詞彙表沒有標籤（--vocab 指定一個 tags.json，或先在知識庫的 tags.json 寫好領域與標籤）".into());
    }
    let _ = cache_dir;
    let mut cards = read_cards(&kb_dir.join("nodes"));
    if !ids.is_empty() {
        cards.retain(|(c, _)| ids.contains(&c.id));
    } else if let Some(n) = sample.filter(|&n| n > 0 && n < cards.len()) {
        // spread over the list, local-only ones included
        let step = cards.len() as f64 / n as f64;
        cards = (0..n).map(|i| cards[(i as f64 * step) as usize].clone()).collect();
    }
    eprintln!("卡片 {}", cards.len());
    let llm = shelf_server::llm::Llm::new(home.clone());
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| e.to_string())?;
    let list: Vec<kbtags::Card> = cards.iter().map(|(c, _)| c.clone()).collect();
    let got = rt.block_on(async {
        // every card to Claude Haiku (author, 2026-11-14); the local model only when Haiku is not there
        let (cloud, local) = match llm.provider(shelf_server::llm::TASK_CARD_TITLES).await {
            Ok(p) => (Some(p), None),
            Err(e) => {
                eprintln!("Claude 不能用（{e}）：改用本機模型");
                (None, Some(llm.provider(shelf_server::llm::TASK_CARD_LOCAL).await?))
            }
        };
        kbtags::run(&list, &vocab, cloud.as_deref(), local.as_deref(), |d, t| eprintln!("{d} / {t}")).await
    })?;
    let missing: Vec<&kbtags::Card> = list.iter().filter(|c| !got.contains_key(&c.id)).collect();
    let mut out = String::new();
    for c in &list {
        let Some(t) = got.get(&c.id) else { continue };
        let doms: Vec<String> = t.domains.iter().map(|d| format!("{}（{d}）", vocab.label(d))).collect();
        out += &format!("{} · {} · {} → {} | {}\n", c.id, if t.by == "cloud" { "Claude" } else { "本機" }, c.title, doms.join("、"), t.tags.join("、"));
    }
    let left = if missing.is_empty() { String::new() } else { format!("；沒有可用答案 {}（{}）", missing.len(), missing.iter().map(|c| c.id.as_str()).collect::<Vec<_>>().join("、")) };
    if !write {
        return Ok(format!("{out}有答案 {} 張{left}；加 --write 才會寫進知識庫", got.len()));
    }
    let revs: std::collections::HashMap<&str, u64> = cards.iter().map(|(c, r)| (c.id.as_str(), *r)).collect();
    let writes: Vec<(String, u64, kbtags::Tagged)> = got.iter().map(|(id, t)| (id.clone(), revs.get(id.as_str()).copied().unwrap_or(0), t.clone())).collect();
    let (done, failed) = write_tags(&kb_target(&home)?, &vocab, &writes)?;
    Ok(format!("{out}寫了 {done} 張{}{left}", if failed.is_empty() { String::new() } else { format!("；沒寫成 {}（{}）", failed.len(), failed.join("；")) }))
}

/// The vocabulary into tags.json, then each card's domains and tags (with the revision it was
/// read at: a card edited meanwhile is left alone). Returns (written, failures).
fn write_tags(target: &KbTarget, vocab: &Vocabulary, cards: &[(String, u64, shelf_server::kbtags::Tagged)]) -> Result<(usize, Vec<String>), String> {
    let mut failed = Vec::new();
    let mut done = 0;
    match target {
        KbTarget::Api(port) => {
            match kb_api_at(*port, "PUT", "/api/tags", Some(&vocab.to_json()))? {
                (200, _) => {}
                (s, v) => return Err(format!("tags.json 沒寫成：{s} {}", v["error"].as_str().unwrap_or(""))),
            }
            for (id, rev, t) in cards {
                match kb_api_at(*port, "PUT", &format!("/api/nodes/{id}"), Some(&serde_json::json!({ "revision": rev, "domains": t.domains, "tags": t.tags }))) {
                    Ok((200, _)) => done += 1,
                    Ok((s, v)) => failed.push(format!("{id} {s} {}", v["error"].as_str().unwrap_or(""))),
                    Err(e) => failed.push(format!("{id} {e}")),
                }
            }
        }
        KbTarget::Folder { root, member } => {
            let mut spaces = lore_store::Spaces::new();
            spaces.mount(root).map_err(|e| e.to_string())?;
            let mut kb = kb_core::KnowledgeBase::open(spaces, member, kb_core::KbOptions::default()).map_err(|e| e.to_string())?;
            let space = kb.spaces_info().map_err(|e| e.to_string())?.first().map(|s| s.id.clone()).ok_or("知識庫沒有 space")?;
            let info = |m: &std::collections::BTreeMap<String, String>| m.iter().map(|(k, l)| (k.clone(), kb_core::tags::TagInfo { label: Some(l.clone()), node: None })).collect();
            kb.set_vocabulary(&space, info(&vocab.domains), info(&vocab.tags)).map_err(|e| format!("tags.json 沒寫成：{e}"))?;
            for (id, rev, t) in cards {
                let f = kb_core::NodeFields { domains: Some(t.domains.clone()), tags: Some(t.tags.clone()), ..Default::default() };
                match kb.update(id, f, Some(*rev)) {
                    Ok(_) => done += 1,
                    Err(e) => failed.push(format!("{id} {e}")),
                }
            }
        }
    }
    Ok((done, failed))
}

fn expand(s: &String) -> PathBuf {
    match s.strip_prefix("~/") {
        Some(rest) => std::env::var_os("HOME").map(|h| PathBuf::from(h).join(rest)).unwrap_or_else(|| PathBuf::from(s)),
        None => PathBuf::from(s),
    }
}

fn summary(out: &lore_catalog::ScanOutcome) -> String {
    let r = &out.report;
    let skipped: u64 = r.skipped_counts.values().sum();
    format!(
        "檔案 {}（{}），不同內容 {}\n重複 {} 組，多佔 {}\n在掃描的資料夾內只有一份：{}\n專案 {} 個、套件 {} 個、資料集 {} 個（各算一筆）；略過 {} 個\n報告：{}",
        r.files,
        human(r.bytes),
        r.contents,
        r.duplicate_groups,
        human(r.wasted_bytes),
        r.single_copy_count,
        r.projects.len(),
        r.packages.len(),
        r.datasets.len(),
        skipped,
        out.report_md.display()
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usage_and_expand() {
        assert!(run(&["nope".into()]).unwrap_err().contains("loreshelf-cli scan"));
        assert!(run(&["scan".into()]).is_err(), "scan needs a folder");
        if let Some(h) = std::env::var_os("HOME") {
            assert_eq!(expand(&"~/x".to_string()), PathBuf::from(h).join("x"));
        }
        assert_eq!(expand(&"/a/b".to_string()), PathBuf::from("/a/b"));
    }

    #[test]
    fn a_card_title_goes_by_its_name_and_its_acronym() {
        assert_eq!(title_keys("Structural Similarity Index (SSIM)"), vec!["ssim", "structural similarity index", "ssim", "structuralsimilarityindex"]);
        assert_eq!(title_keys("SSIM"), vec!["ssim"]);
        assert!(title_keys("IU X-Ray").contains(&"iuxray".to_string()) && title_keys("IU-Xray").contains(&"iuxray".to_string()));
        assert_eq!(title_keys("CPAB (Continuous Piecewise-Affine Based) Transformations")[1], "cpab transformation");
    }

    fn test_vocab() -> Vocabulary {
        Vocabulary::from_json(&serde_json::json!({
            "domains": { "alpha": { "label": "甲學分析" }, "beta": { "label": "乙學" } },
            "tags": { "alpha/one": { "label": "一" }, "beta/two": { "label": "二" } }
        }))
    }

    fn term(key: &str, domains: &[&str]) -> lore_catalog::terms::Term {
        lore_catalog::terms::Term { key: key.into(), label: key.into(), files: 1, count: 1, score: 0.0, cloud_ok: true, examples: vec![], near: vec![], near_known: 0, domains: domains.iter().map(|d| d.to_string()).collect(), mastered: true, verdict: Some("term".into()), field: None }
    }

    /// L-Shelf's cards only carry registered domains: a free field maps to the one it names.
    #[test]
    fn made_cards_only_get_registered_domains() {
        let titled = |t: &str, field: &str| shelf_server::cards::Titled { keep: true, title: t.into(), field: field.into(), written: true, ..Default::default() };
        let (t1, t2) = (term("dice", &["乙學", "影像評估"]), term("iou", &["alpha"]));
        let (x1, x2) = (titled("Dice", "甲學"), titled("IoU", "影像評估"));
        let cards = merge_cards(&[(&t1, &x1), (&t2, &x2)], &test_vocab());
        let doms: Vec<Vec<String>> = cards.values().map(|c| c.1.clone()).collect();
        assert_eq!(doms, vec![vec!["alpha".to_string(), "beta".to_string()], vec!["alpha".to_string()]]);
        assert!(cards.values().all(|c| c.1.iter().all(|d| test_vocab().domains.contains_key(d))));
    }

    /// kb-tags writes through kb-core when L-Brain is not running: tags.json gets the
    /// vocabulary, cards their domains and tags with their revision (a stale one is left alone).
    #[test]
    fn kb_tags_writes_through_kb_core() {
        let t = tempfile::tempdir().unwrap();
        let root = t.path().join("kb");
        std::fs::create_dir_all(root.join("nodes")).unwrap();
        std::fs::write(root.join("space.toml"), "id = \"personal\"\nname = \"test\"\nkind = \"personal\"\nmembers = [\"ellrin\"]\n").unwrap();
        let mut spaces = lore_store::Spaces::new();
        spaces.mount(&root).unwrap();
        let mut kb = kb_core::KnowledgeBase::open(spaces, "ellrin", kb_core::KbOptions::default()).unwrap();
        let mk = |kb: &mut kb_core::KnowledgeBase, title: &str| kb.create("personal", kb_core::NodeFields { title: Some(title.into()), domains: Some(vec!["自由領域".into()]), ..Default::default() }, None).unwrap();
        let (a, b) = (mk(&mut kb, "Synthetic A"), mk(&mut kb, "Synthetic B"));
        drop(kb);
        let cards = read_cards(&root.join("nodes"));
        assert_eq!(cards.len(), 2);
        let tag = |d: &str, t: &str| shelf_server::kbtags::Tagged { domains: vec![d.into()], tags: vec![t.into()], by: "cloud" };
        let target = KbTarget::Folder { root: root.clone(), member: "ellrin".into() };
        let (done, failed) = write_tags(&target, &test_vocab(), &[(a.id.clone(), a.revision, tag("alpha", "alpha/one")), (b.id.clone(), b.revision + 7, tag("beta", "beta/two"))]).unwrap();
        assert_eq!((done, failed.len()), (1, 1), "{failed:?}");
        let card: serde_json::Value = serde_json::from_slice(&std::fs::read(root.join("nodes").join(format!("{}.json", a.id))).unwrap()).unwrap();
        assert_eq!(card["domains"], serde_json::json!(["alpha"]));
        assert_eq!(card["tags"], serde_json::json!(["alpha/one"]));
        assert_eq!(card["revision"], a.revision + 1);
        let tags: serde_json::Value = serde_json::from_slice(&std::fs::read(root.join("tags.json")).unwrap()).unwrap();
        assert_eq!(tags["domains"]["alpha"]["label"], "甲學分析");
        assert_eq!(tags["tags"]["beta/two"]["label"], "二");
    }

    #[test]
    fn scan_through_the_library_with_temp_dirs() {
        let t = tempfile::tempdir().unwrap();
        let base = t.path().canonicalize().unwrap();
        std::fs::create_dir_all(base.join("in/sub")).unwrap();
        std::fs::write(base.join("in/a.txt"), "ellrin").unwrap();
        std::fs::write(base.join("in/sub/b.txt"), "ellrin").unwrap();
        let cfg = ScanConfig {
            roots: vec![base.join("in")],
            catalog_dir: base.join("catalog"),
            cache_dir: base.join("cache"),
            guard: Guard { cloud: vec![], forbidden: vec![] },
        };
        let out = lore_catalog::scan(&cfg).unwrap();
        let s = summary(&out);
        assert!(s.contains("重複 1 組") && s.contains("報告："), "{s}");
        assert_eq!(Catalog::latest_report(&base.join("catalog")), Some(out.report_md));
    }

    #[test]
    fn power_and_idle_parsers_handle_macos_output() {
        let ac = "Now drawing from 'AC Power'\n -InternalBattery-0 (id=12345)\t100%; charged; 0:00 remaining present: true\n";
        let batt = "Now drawing from 'Battery Power'\n -InternalBattery-0 (id=12345)\t78%; discharging; 4:12 remaining present: true\n";
        assert!(parse_ac_power(ac));
        assert!(!parse_ac_power(batt));
        assert!(!parse_ac_power(""));

        let ioreg = "+-o IOHIDSystem  <class IOHIDSystem, id 0x100000400, registered, matched, active>\n    {\n      \"HIDIdleTime\" = 1850000000000\n    }\n";
        assert_eq!(parse_idle_secs(ioreg), Some(1850));
        assert_eq!(parse_idle_secs("      \"HIDIdleTime\" = 0\n"), Some(0));
        assert_eq!(parse_idle_secs("no idle field"), None);

        assert_eq!(format_rfc3339(0), "1970-01-01T00:00:00Z");
        assert_eq!(format_rfc3339(1_709_251_199), "2024-02-29T23:59:59Z");
    }

    #[test]
    fn ask_of_allows_personal_for_local_only_and_skips_secrets() {
        let t = tempfile::tempdir().unwrap();
        let base = t.path();
        let ft_dir = base.join("fulltext");
        let settings = shelf_server::filing::Settings {
            root: base.join("Shelf"),
            personal: vec![base.join("PersonalVault")],
            ..Default::default()
        };
        let long_text = "medical image registration evaluation ".repeat(10);
        assert!(long_text.chars().count() >= 200);

        let mut pem = shelf_server::index::Entry::synthetic("sec1", None, None, "2026-01-01T00:00:00Z");
        pem.item.kind = "other".into();
        pem.item.name = "ellrin_key.pem".into();
        pem.paths = vec![base.join("Downloads/ellrin_key.pem").display().to_string()];
        assert!(ask_of(&pem, &ft_dir, Some(&settings)).is_none());

        let mut token = shelf_server::index::Entry::synthetic("sec2", None, None, "2026-01-01T00:00:00Z");
        token.item.kind = "text".into();
        token.item.name = "github_token.txt".into();
        token.paths = vec![base.join("Downloads/github_token.txt").display().to_string()];
        assert!(ask_of(&token, &ft_dir, Some(&settings)).is_none());

        let mut sec_cat = shelf_server::index::Entry::synthetic("sec3", None, None, "2026-01-01T00:00:00Z");
        sec_cat.item.categories = vec!["pdf".into(), "secret".into()];
        assert!(ask_of(&sec_cat, &ft_dir, Some(&settings)).is_none());

        let mut personal_paper = shelf_server::index::Entry::synthetic("p1", None, None, "2026-01-01T00:00:00Z");
        personal_paper.item.kind = "pdf".into();
        personal_paper.item.name = "ellrin_paper.pdf".into();
        personal_paper.item.categories = vec!["pdf".into(), "paper".into()];
        personal_paper.item.cloud_ok = true;
        personal_paper.text = long_text.clone();
        personal_paper.paths = vec![base.join("PersonalVault/ellrin_paper.pdf").display().to_string()];
        let ask_p = ask_of(&personal_paper, &ft_dir, Some(&settings)).expect("personal file should still be asked locally");
        assert!(!ask_p.cloud);
        assert!(ask_p.forced_personal);

        let mut sensitive_id = shelf_server::index::Entry::synthetic("p2", None, None, "2026-01-01T00:00:00Z");
        sensitive_id.item.kind = "pdf".into();
        sensitive_id.item.name = "daidai_id.pdf".into();
        sensitive_id.item.sensitive = true;
        sensitive_id.paths = vec![base.join("Downloads/daidai_id.pdf").display().to_string()];
        let ask_s = ask_of(&sensitive_id, &ft_dir, Some(&settings)).expect("sensitive non-secret should be asked locally");
        assert!(!ask_s.cloud);
        assert!(ask_s.forced_personal);

        let mut normal_paper = shelf_server::index::Entry::synthetic("n1", None, None, "2026-01-01T00:00:00Z");
        normal_paper.item.kind = "pdf".into();
        normal_paper.item.name = "daidai_survey.pdf".into();
        normal_paper.item.categories = vec!["pdf".into(), "paper".into()];
        normal_paper.item.cloud_ok = true;
        normal_paper.text = long_text;
        normal_paper.paths = vec![base.join("Downloads/daidai_survey.pdf").display().to_string()];
        let ask_n = ask_of(&normal_paper, &ft_dir, Some(&settings)).expect("normal paper should be asked");
        assert!(ask_n.cloud);
        assert!(!ask_n.forced_personal);
    }

    #[test]
    fn auto_with_auto_move_moves_safe_rows_updates_catalog_and_keeps_uncertain_rows() {
        let t = tempfile::tempdir().unwrap();
        let base = t.path().canonicalize().unwrap();
        let downloads = base.join("Downloads");
        let root = base.join("Shelf");
        let catalog = base.join("catalog");
        let cache = base.join("cache");
        let bundle_dir = downloads.join("private_box");
        std::fs::create_dir_all(&bundle_dir).unwrap();

        let installer = downloads.join("ellrin_tool.dmg");
        let unknown = downloads.join("mystery.xyz");
        let bundle_item = bundle_dir.join("daidai_box.bin");
        std::fs::write(&installer, b"dmg-installer-bytes").unwrap();
        std::fs::write(&unknown, b"unknown-bytes").unwrap();
        std::fs::write(&bundle_item, b"bundle-bytes").unwrap();

        let settings = shelf_server::filing::Settings {
            root: root.clone(),
            sources: vec![downloads.clone()],
            bundle: vec![bundle_dir.clone()],
            personal: vec![bundle_dir.clone()],
            sync_finder_tags: false,
            auto_move: true,
            ..Default::default()
        };
        std::fs::create_dir_all(&catalog).unwrap();
        settings.save(&catalog).unwrap();

        let msg = auto(&catalog, &cache, &opts(&|| hm(4, 0))).unwrap();
        assert!(msg.contains("自動歸位 1 筆"), "{msg}");

        let moved_dest = root.join("Software/Installers/ellrin_tool.dmg");
        assert!(moved_dest.exists(), "safe installer should auto-move");
        assert!(!installer.exists(), "original installer path should be moved");
        assert!(unknown.exists(), "unknown file must stay pending");
        assert!(bundle_item.exists(), "bundle must never auto-move");

        // Catalog record already points to the moved path.
        let installer_id = lore_catalog::hash::sha256_bytes(b"dmg-installer-bytes");
        let rec = lore_catalog::record::FileRecord::load(&catalog.join("files"), &installer_id).unwrap();
        assert_eq!(rec.seen_at[0].path, moved_dest.display().to_string());

        // Pending plan keeps only the unmoved rows.
        let p = shelf_server::filing::load_plan(&catalog).unwrap();
        assert_eq!(p.rows.len(), 2, "unknown + bundle should remain pending: {:#?}", p.rows);
        assert!(shelf_server::filing::has_undo(&catalog));

        // Undo restores installer and syncs catalog back.
        let (restored, left) = shelf_server::filing::undo_batch(&catalog.join(shelf_server::filing::JOURNAL)).unwrap();
        assert_eq!((restored.len(), left.len()), (1, 0));
        shelf_server::filing::record_moves_in_catalog(&catalog, &restored, "2026-02-02T00:00:00Z");
        assert!(installer.exists() && !moved_dest.exists());
        let rec_back = lore_catalog::record::FileRecord::load(&catalog.join("files"), &installer_id).unwrap();
        assert_eq!(rec_back.seen_at[0].path, installer.display().to_string());
    }

    fn hm(h: u32, m: u32) -> u32 {
        h * 3600 + m * 60
    }

    fn opts<'a>(clock: &'a dyn Fn() -> u32) -> AutoOpts<'a> {
        AutoOpts { local_only: true, ac_only: false, idle_mins: 0, auto_move: false, notify: false, window: AUTO_HOURS, clock }
    }

    /// Synthetic Downloads with one installer (safe to move), `auto_move` on, no models needed.
    fn moving_fixture(base: &std::path::Path) -> (PathBuf, PathBuf, PathBuf) {
        let (downloads, root, catalog, cache) = (base.join("Downloads"), base.join("Shelf"), base.join("catalog"), base.join("cache"));
        std::fs::create_dir_all(&downloads).unwrap();
        let installer = downloads.join("daidai_tool.dmg");
        std::fs::write(&installer, b"dmg-bytes").unwrap();
        std::fs::create_dir_all(&catalog).unwrap();
        let settings = shelf_server::filing::Settings { root, sources: vec![downloads], sync_finder_tags: false, auto_move: true, ..Default::default() };
        settings.save(&catalog).unwrap();
        (catalog, cache, installer)
    }

    #[test]
    fn auto_does_nothing_outside_its_hours() {
        let t = tempfile::tempdir().unwrap();
        let base = t.path().canonicalize().unwrap();
        let (catalog, cache, installer) = moving_fixture(&base);
        for now in [hm(10, 0), hm(2, 59), hm(6, 0)] {
            let calls = std::cell::Cell::new(0);
            let clock = || {
                calls.set(calls.get() + 1);
                now
            };
            assert_eq!(auto(&catalog, &cache, &opts(&clock)), Ok(String::new()), "{now}");
            assert_eq!(calls.get(), 1, "only the clock was looked at");
        }
        assert!(installer.exists(), "nothing moved");
        assert!(!cache.exists(), "nothing scanned or read");
        assert!(!catalog.join("files").exists() && !catalog.join(shelf_server::filing::PLAN).exists() && !shelf_server::filing::has_undo(&catalog));
        // the line it prints names the real window
        assert_eq!(Window::parse("23:00-05:00").unwrap().label(), "23:00–05:00");
    }

    #[test]
    fn auto_stops_before_the_moves_when_the_window_ends() {
        // a clock that is inside the window for the first `ok` looks, and past its end after
        let run_with = |ok: usize| {
            let t = tempfile::tempdir().unwrap();
            let base = t.path().canonicalize().unwrap();
            let (catalog, cache, installer) = moving_fixture(&base);
            let calls = std::cell::Cell::new(0usize);
            let clock = || {
                calls.set(calls.get() + 1);
                if calls.get() <= ok { hm(5, 59) } else { hm(6, 0) }
            };
            let out = auto(&catalog, &cache, &opts(&clock)).unwrap();
            (out, calls.get(), installer.exists(), catalog.join(shelf_server::filing::PLAN).exists(), catalog.join("files").is_dir())
        };
        // the whole run: how many times the clock is looked at, the last look being the one before the moves
        let (out, looks, still_there, ..) = run_with(usize::MAX);
        assert!(out.contains("離峰整理完成") && out.contains("自動歸位 1 筆") && !still_there, "{out}");
        // the window ends just before that last look: the plan is saved, nothing moves
        let (out, _, still_there, plan_saved, _) = run_with(looks - 1);
        assert!(out.contains("沒做完") && still_there && plan_saved, "{out}");
        // ends before the scan: nothing at all
        let (out, _, still_there, plan_saved, scanned) = run_with(1);
        assert!(out.contains("沒做完") && still_there && !plan_saved && !scanned, "{out}");
    }

    #[test]
    fn a_step_that_cannot_be_stopped_is_left_behind_at_the_end_of_the_window() {
        assert_eq!(within_thread(std::time::Duration::from_secs(5), || 7), Some(7));
        let t0 = std::time::Instant::now();
        assert_eq!(within_thread(std::time::Duration::from_millis(50), || std::thread::sleep(std::time::Duration::from_secs(3))), None);
        assert!(t0.elapsed() < std::time::Duration::from_secs(2));
    }

    #[test]
    fn the_hours_option_defaults_to_three_to_six_and_cannot_be_turned_off() {
        let a = |v: &[&str]| parse_auto_args(&v.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        assert_eq!(a(&["--local-only", "--ac-only", "--idle-mins", "20", "--notify"]).unwrap().window, AUTO_HOURS);
        assert_eq!(a(&[]).unwrap().window.label(), "03:00–06:00");
        assert_eq!(a(&["--hours", "23:00-05:00"]).unwrap().window.label(), "23:00–05:00");
        assert_eq!(a(&["--hours=01:30-04:00"]).unwrap().window.label(), "01:30–04:00");
        for bad in [&["--hours"][..], &["--hours", "always"], &["--hours", "03:00-03:00"], &["--hours", "any"], &["--hours="]] {
            assert!(a(bad).is_err(), "{bad:?}");
        }
        assert!(a(&["--idle-mins", "x"]).is_err() && a(&["--nope"]).is_err());
    }
}
