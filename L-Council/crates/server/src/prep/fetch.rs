//! Stages 4 and 5 of 會前閱讀: `download` (the open-access PDFs of the picked papers into the
//! downloads folder, each paper once) and `reader` (hand them to L-Reader so the author can read
//! them too; when it is closed they are listed as waiting).

use super::types::*;
use super::{Env, Progress};
use lore_research::{Client, import_into_reader};
use serde_json::json;
use std::path::PathBuf;

/// Stage `download`. A paper that cannot be had (not open access, no network, not a PDF, too
/// large…) is in `missing` with its title and why; the job goes on with its abstract.
pub async fn download(env: &Env<'_>, r: &RankOut, progress: Progress<'_>) -> DownloadOut {
    let client = Client::with_http(env.cfg.clone(), env.deps.http.clone());
    let mut out = DownloadOut::default();
    for p in &r.papers {
        let rec = &p.record;
        let miss = |reason: String| Missing { key: p.key.clone(), title: rec.title.clone(), reason };
        if !rec.open_access() {
            out.missing.push(miss("不是開放取用，沒有下載".into()));
        } else if out.offline {
            out.missing.push(miss("沒有網路".into()));
        } else {
            match client.download(rec, &env.deps.downloads).await {
                Ok(d) => {
                    out.files.insert(p.key.clone(), d.path.to_string_lossy().to_string());
                }
                Err(e) if e.is_offline() => {
                    out.offline = true;
                    out.missing.push(miss("沒有網路".into()));
                }
                Err(e) => out.missing.push(miss(e.to_string())),
            }
        }
        progress(json!({ "downloaded": out.files.len(), "missing": out.missing.len() }));
    }
    if out.offline {
        out.warnings.push("下載到一半沒有網路，後面的論文沒有下載。".into());
    }
    out
}

/// Stage `reader`: L-Reader's address while it runs (`None` = closed). Never fails: what L-Reader
/// did not take is listed (`waiting`: it was not there; `refused`: it said no).
pub async fn reader(env: &Env<'_>, d: &DownloadOut, r: &RankOut, progress: Progress<'_>) -> ReaderOut {
    let mut out = ReaderOut { state: "none".into(), ..Default::default() };
    let title_of = |key: &str| r.paper(key).map(|p| p.record.title.clone()).unwrap_or_default();
    let mut files: Vec<(String, PathBuf)> = Vec::new();
    for (key, path) in &d.files {
        let path = PathBuf::from(path);
        if path.is_file() {
            files.push((key.clone(), path));
        } else {
            out.refused.push(Refused { key: key.clone(), title: title_of(key), path: path.to_string_lossy().to_string(), reason: "檔案不見了，請重新下載".into() });
        }
    }
    let key_of = |p: &PathBuf| files.iter().find(|(_, f)| f == p).map(|(k, _)| k.clone()).unwrap_or_default();
    let waiting = |key: String, path: &PathBuf| Waiting { title: title_of(&key), key, path: path.to_string_lossy().to_string() };
    if !files.is_empty() {
        match (env.deps.reader)() {
            None => {
                out.waiting = files.iter().map(|(k, p)| waiting(k.clone(), p)).collect();
                out.warnings.push(format!("L-Reader 沒有開啟：{} 篇等它開啟後再放進書庫。", out.waiting.len()));
            }
            Some(base) => {
                let paths: Vec<PathBuf> = files.iter().map(|(_, p)| p.clone()).collect();
                let rep = import_into_reader(&*env.deps.http, &base, &paths).await;
                out.imported = rep.imported.len();
                for p in &rep.pending {
                    out.waiting.push(waiting(key_of(p), p));
                }
                for (p, why) in rep.failed {
                    let key = key_of(&p);
                    out.refused.push(Refused { title: title_of(&key), key, path: p.to_string_lossy().to_string(), reason: why });
                }
                if !out.waiting.is_empty() {
                    out.warnings.push(format!("L-Reader 沒有回應：{} 篇等它開啟後再放進書庫。", out.waiting.len()));
                }
            }
        }
    }
    for x in &out.refused {
        out.warnings.push(format!("「{}」沒有放進 L-Reader：{}", x.title, x.reason));
    }
    out.state = if out.waiting.is_empty() && out.imported > 0 { "imported" } else if out.waiting.is_empty() { "none" } else { "waiting" }.into();
    progress(json!({ "imported": out.imported, "waiting": out.waiting.len() }));
    out
}
