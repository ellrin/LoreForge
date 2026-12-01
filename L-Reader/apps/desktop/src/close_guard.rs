//! Per-window and app-quit unsaved-notes guard for L-Reader desktop app.

use std::collections::HashSet;
use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use std::time::Duration;

use tauri::{AppHandle, Manager};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind, MessageDialogResult};

/// A JSON request to the server at `addr` (in-process or reused); the JSON reply.
pub fn http_json(
    addr: SocketAddr,
    method: &str,
    path: &str,
    body: Option<&serde_json::Value>,
) -> Result<serde_json::Value, String> {
    let body = body.map(|b| b.to_string()).unwrap_or_default();
    let mut s = TcpStream::connect_timeout(&addr, Duration::from_secs(2)).map_err(|e| e.to_string())?;
    let _ = s.set_read_timeout(Some(Duration::from_secs(120)));
    let req = format!(
        "{method} {path} HTTP/1.1\r\nHost: {addr}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    s.write_all(req.as_bytes()).map_err(|e| e.to_string())?;
    let mut resp = String::new();
    s.read_to_string(&mut resp).map_err(|e| e.to_string())?;
    let (head, json) = resp.split_once("\r\n\r\n").ok_or("empty response")?;
    let v: serde_json::Value = serde_json::from_str(json).map_err(|e| format!("{e}: {json}"))?;
    if !head.starts_with("HTTP/1.1 200") {
        return Err(v["error"].as_str().unwrap_or(head).to_string());
    }
    Ok(v)
}

/// The native save panel (also behind the page's "另存新檔（含筆記）" via `lr_server::Saver`).
pub fn save_panel(app: &AppHandle, dir: &Path, name: &str) -> Option<PathBuf> {
    app.dialog()
        .file()
        .set_title("另存新檔（含筆記）")
        .set_directory(dir)
        .set_file_name(name)
        .add_filter("PDF", &["pdf"])
        .blocking_save_file()
        .and_then(|p| p.into_path().ok())
}

/// Tracks per-window close approvals and whole-app quit state so unsaved notes
/// trigger confirmation dialogs without overlapping prompts or affecting other windows.
#[derive(Default)]
pub struct CloseGuard {
    /// Window labels already approved to close.
    decided: Mutex<HashSet<String>>,
    /// Set true once `guard_app_quit` finishes approving quit.
    quitting: AtomicBool,
    /// Prevents overlapping dialogs on repeated `Cmd+W` / `Cmd+Q`.
    asking: AtomicBool,
}

impl CloseGuard {
    /// Whether `WindowEvent::CloseRequested` for `label` should be intercepted.
    pub fn should_intercept_close(&self, is_reader: bool, label: &str) -> bool {
        is_reader
            && !self.quitting.load(Ordering::SeqCst)
            && !self.decided.lock().unwrap().contains(label)
    }

    /// Approve `label` to close without further interception.
    pub fn mark_decided(&self, label: &str) {
        self.decided.lock().unwrap().insert(label.to_string());
    }

    /// Clear any recorded decision for `label` (e.g. after the window is destroyed).
    pub fn forget_window(&self, label: &str) {
        self.decided.lock().unwrap().remove(label);
    }

    /// Whether the application is currently in an approved quit sequence.
    #[cfg(test)]
    pub fn is_quitting(&self) -> bool {
        self.quitting.load(Ordering::SeqCst)
    }
}

/// Filter to windows with a non-empty paper SHA and deduplicate by lowercase SHA,
/// preserving first-seen order.
pub fn deduplicate_targets(windows: Vec<(String, Option<String>)>) -> Vec<(String, String)> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for (label, paper_sha) in windows {
        let Some(sha) = paper_sha.filter(|s| !s.is_empty()) else {
            continue;
        };
        if seen.insert(sha.to_ascii_lowercase()) {
            out.push((label, sha));
        }
    }
    out
}

struct AskingReset(AppHandle);

impl Drop for AskingReset {
    fn drop(&mut self) {
        self.0.state::<CloseGuard>().asking.store(false, Ordering::SeqCst);
    }
}

/// Runs off the main thread (blocking dialogs). `true` = safe to close/quit for this paper.
fn confirm_paper(
    app: &AppHandle,
    addr: SocketAddr,
    label: &str,
    sha: &str,
    focus_before_prompt: bool,
) -> bool {
    let st = match http_json(addr, "GET", &format!("/api/papers/{sha}/export"), None) {
        Ok(v) => v,
        Err(e) => {
            eprintln!("dirty check: {e}");
            return true;
        }
    };
    if st["dirty"] != true {
        return true;
    }

    if focus_before_prompt {
        let a = app.clone();
        let lbl = label.to_string();
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        if app
            .run_on_main_thread(move || {
                if let Some(w) = a.get_webview_window(&lbl) {
                    let _ = w.show();
                    let _ = w.unminimize();
                    let _ = w.set_focus();
                }
                let _ = tx.send(());
            })
            .is_ok()
        {
            let _ = rx.recv();
        }
    }

    let title = http_json(addr, "GET", &format!("/api/papers/{sha}"), None)
        .ok()
        .and_then(|v| v["paper"]["title"].as_str().map(str::to_string))
        .unwrap_or_default();
    let parent = app.get_webview_window(label);
    let last = st["last"]["path"]
        .as_str()
        .filter(|_| st["last"]["exists"] == true)
        .map(PathBuf::from);
    let (msg, yes) = match &last {
        Some(l) => (
            format!(
                "《{title}》\n→ {}",
                l.file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default()
            ),
            "儲存",
        ),
        None => (format!("《{title}》"), "儲存…"),
    };
    let mut d = app
        .dialog()
        .message(msg)
        .title("儲存筆記到新的 PDF？")
        .kind(MessageDialogKind::Warning)
        .buttons(MessageDialogButtons::YesNoCancelCustom(
            yes.into(),
            "不儲存".into(),
            "取消".into(),
        ));
    if let Some(w) = &parent {
        d = d.parent(w);
    }
    match d.blocking_show_with_result() {
        MessageDialogResult::Custom(b) if b == yes => {
            let target = match last {
                Some(l) => l,
                None => {
                    let dir = PathBuf::from(st["default_dir"].as_str().unwrap_or_default());
                    match save_panel(app, &dir, st["default_name"].as_str().unwrap_or("notes.pdf")) {
                        Some(t) => t,
                        None => return false,
                    }
                }
            };
            if let Err(e) = http_json(
                addr,
                "POST",
                &format!("/api/papers/{sha}/export"),
                Some(&serde_json::json!({ "path": target })),
            ) {
                app.dialog()
                    .message(e)
                    .title("沒有存成")
                    .kind(MessageDialogKind::Error)
                    .blocking_show();
                return false;
            }
            true
        }
        MessageDialogResult::Custom(b) if b == "不儲存" => {
            if let Err(e) = http_json(
                addr,
                "POST",
                &format!("/api/papers/{sha}/export/decline"),
                Some(&serde_json::json!({})),
            ) {
                eprintln!("decline: {e}");
            }
            true
        }
        _ => false,
    }
}

/// Guard closing a single reader window (`Cmd+W` / red close button).
/// Only checks unsaved notes for that window's paper and destroys only that window.
pub fn guard_window_close(
    app: &AppHandle,
    addr: SocketAddr,
    label: String,
    paper_sha: Option<String>,
) {
    let Some(sha) = paper_sha.filter(|s| !s.is_empty()) else {
        let g = app.state::<CloseGuard>();
        g.mark_decided(&label);
        let a = app.clone();
        let _ = app.run_on_main_thread(move || {
            if let Some(w) = a.get_webview_window(&label) {
                let _ = w.destroy();
            }
        });
        return;
    };

    let g = app.state::<CloseGuard>();
    if g.asking.swap(true, Ordering::SeqCst) {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        let reset = AskingReset(app.clone());
        let go = confirm_paper(&app, addr, &label, &sha, false);
        if go {
            app.state::<CloseGuard>().mark_decided(&label);
            drop(reset);
            let a = app.clone();
            let _ = app.run_on_main_thread(move || {
                if let Some(w) = a.get_webview_window(&label) {
                    let _ = w.destroy();
                }
            });
        } else {
            drop(reset);
        }
    });
}

/// Guard quitting the entire application (`Cmd+Q`).
/// Checks each unique open paper across reader windows one by one, focusing each dirty window
/// before showing its dialog. Aborts quit if any prompt is cancelled.
pub fn guard_app_quit(
    app: &AppHandle,
    addr: SocketAddr,
    targets: Vec<(String, Option<String>)>,
) {
    let unique = deduplicate_targets(targets);
    let g = app.state::<CloseGuard>();
    if unique.is_empty() {
        g.quitting.store(true, Ordering::SeqCst);
        app.exit(0);
        return;
    }
    if g.asking.swap(true, Ordering::SeqCst) {
        return;
    }
    let app = app.clone();
    std::thread::spawn(move || {
        let reset = AskingReset(app.clone());
        let mut all_ok = true;
        for (label, sha) in unique {
            if !confirm_paper(&app, addr, &label, &sha, true) {
                all_ok = false;
                break;
            }
        }
        if all_ok {
            app.state::<CloseGuard>().quitting.store(true, Ordering::SeqCst);
            drop(reset);
            let a = app.clone();
            let _ = app.run_on_main_thread(move || a.exit(0));
        } else {
            drop(reset);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_intercept_close_respects_window_type_decided_and_quitting() {
        let g = CloseGuard::default();
        assert!(!g.is_quitting());

        // Reader window is intercepted; non-reader (e.g. print) window is not.
        assert!(g.should_intercept_close(true, "main"));
        assert!(!g.should_intercept_close(false, "print-1"));

        // Deciding a window stops intercepting that label only.
        g.mark_decided("main");
        assert!(!g.should_intercept_close(true, "main"));
        assert!(g.should_intercept_close(true, "reader-2"));

        // Quitting stops intercepting all windows.
        g.quitting.store(true, Ordering::SeqCst);
        assert!(g.is_quitting());
        assert!(!g.should_intercept_close(true, "reader-2"));
        assert!(!g.should_intercept_close(false, "print-1"));
    }

    #[test]
    fn mark_decided_and_forget_window_are_isolated_per_label() {
        let g = CloseGuard::default();

        g.mark_decided("win-a");
        assert!(!g.should_intercept_close(true, "win-a"));
        assert!(g.should_intercept_close(true, "win-b"));

        // Forgetting win-a re-enables the guard if its label is reused, without affecting win-b.
        g.mark_decided("win-b");
        g.forget_window("win-a");
        assert!(g.should_intercept_close(true, "win-a"));
        assert!(!g.should_intercept_close(true, "win-b"));

        // Forgetting an unknown label is a safe no-op.
        g.forget_window("never-existed");
        assert!(!g.should_intercept_close(true, "win-b"));
    }

    #[test]
    fn deduplicate_targets_filters_empty_and_dedups_case_insensitively() {
        let sha_a = "a".repeat(64);
        let sha_a_upper = "A".repeat(64);
        let sha_b = "b".repeat(64);
        let sha_c = "c".repeat(64);

        let input = vec![
            ("win-home".to_string(), None),
            ("win-empty".to_string(), Some(String::new())),
            ("win-1".to_string(), Some(sha_a.clone())),
            ("win-2".to_string(), Some(sha_b.clone())),
            ("win-3".to_string(), Some(sha_a_upper)),
            ("win-4".to_string(), None),
            ("win-5".to_string(), Some(sha_c.clone())),
            ("win-6".to_string(), Some(sha_b.clone())),
        ];

        let deduped = deduplicate_targets(input);
        assert_eq!(
            deduped,
            vec![
                ("win-1".to_string(), sha_a),
                ("win-2".to_string(), sha_b),
                ("win-5".to_string(), sha_c),
            ]
        );
    }

    #[test]
    fn deduplicate_targets_handles_all_empty_or_none() {
        assert!(deduplicate_targets(vec![]).is_empty());
        assert!(deduplicate_targets(vec![
            ("main".to_string(), None),
            ("reader-2".to_string(), Some(String::new())),
        ])
        .is_empty());
    }
}
