//! Multi-window management for L-Reader desktop app.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use tauri::webview::PageLoadEvent;
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder};

pub const TABBING_ID: &str = "io.github.ellrin.lorereader";
pub const READER_PREFIX: &str = "reader-";
/// Safety TTL for in-flight Home/paper reservations in case a navigation never fires `Finished`.
const RESERVATION_TTL: Duration = Duration::from_secs(5);

/// Returns true if `label` identifies a reader window (`"main"` or `"reader-*"`).
/// Non-reader windows such as `"print-*"` return false.
pub fn is_reader_label(label: &str) -> bool {
    label == "main" || label.starts_with(READER_PREFIX)
}

fn is_valid_sha256(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Extracts the `paper` query parameter from `url` if it is a valid 64-char ASCII hex sha256,
/// normalized to lowercase for reliable comparison.
pub fn paper_from_url(url: &url::Url) -> Option<String> {
    url.query_pairs()
        .find(|(k, _)| k == "paper")
        .map(|(_, v)| v.into_owned())
        .filter(|v| is_valid_sha256(v))
        .map(|v| v.to_ascii_lowercase())
}

/// Builds a reader page URL:
/// - `http://{addr}/` when `sha` is `None`
/// - `http://{addr}/?paper={sha}` when `sha` is `Some` and `page` is `None` or `Some(0)`
/// - `http://{addr}/?paper={sha}&page={p}` when `sha` is `Some` and `page` is `Some(p > 0)`
pub fn page_url(addr: SocketAddr, sha: Option<&str>, page: Option<u32>) -> url::Url {
    let mut url = url::Url::parse(&format!("http://{addr}/")).expect("valid socket addr url");
    if let Some(sha) = sha {
        let mut q = url.query_pairs_mut();
        q.append_pair("paper", sha);
        if let Some(p) = page.filter(|p| *p > 0) {
            q.append_pair("page", &p.to_string());
        }
    }
    url
}

/// Logical pixel offset `(dx, dy)` for cascading a new window relative to an anchor window.
/// Returns `(0.0, 0.0)` when `existing_count == 0`, otherwise steps by 28.0 px wrapping every 8.
pub fn cascade_offset(existing_count: usize) -> (f64, f64) {
    if existing_count == 0 {
        return (0.0, 0.0);
    }
    let step = ((existing_count - 1) % 8) + 1;
    let delta = (step as f64) * 28.0;
    (delta, delta)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OpenAction {
    FocusExisting {
        label: String,
        navigate_page: Option<u32>,
    },
    ReuseHome {
        label: String,
    },
    CreateNew {
        label: String,
    },
}

#[derive(Default)]
struct RegistryInner {
    next_id: u64,
    reserved_home: HashMap<String, Instant>,
    pending_papers: HashMap<String, (String, Instant)>,
}

impl RegistryInner {
    fn allocate_label(&mut self) -> String {
        self.next_id += 1;
        format!("{READER_PREFIX}{}", self.next_id)
    }

    fn prune_expired(&mut self, now: Instant) {
        self.reserved_home
            .retain(|_, at| now.saturating_duration_since(*at) < RESERVATION_TTL);
        self.pending_papers
            .retain(|_, (_, at)| now.saturating_duration_since(*at) < RESERVATION_TTL);
    }
}

/// Coordinates reader window labels and in-flight navigation reservations so concurrent
/// open requests (e.g. opening multiple PDFs at once from Finder) never race on the same
/// Home window or duplicate the same paper across two windows.
#[derive(Default)]
pub struct WindowRegistry {
    inner: Mutex<RegistryInner>,
}

impl WindowRegistry {
    fn lock(&self) -> std::sync::MutexGuard<'_, RegistryInner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Allocates the next reader window label (`"reader-1"`, `"reader-2"`, ...).
    pub fn allocate_label(&self) -> String {
        self.lock().allocate_label()
    }

    /// Clears in-flight reservations for `label` once its webview finishes loading a page.
    pub fn on_page_loaded(&self, label: &str) {
        let mut inner = self.lock();
        inner.reserved_home.remove(label);
        inner.pending_papers.remove(label);
    }

    /// Reconciles in-flight reservations against the currently live reader windows and expires
    /// any reservations older than `RESERVATION_TTL`.
    pub fn sync_live(&self, live_windows: &[(String, Option<String>)]) {
        self.sync_live_at(live_windows, Instant::now());
    }

    fn sync_live_at(&self, live_windows: &[(String, Option<String>)], now: Instant) {
        let mut inner = self.lock();
        inner.prune_expired(now);
        let live_map: HashMap<&str, Option<&str>> = live_windows
            .iter()
            .map(|(label, paper)| (label.as_str(), paper.as_deref()))
            .collect();

        inner.reserved_home.retain(|label, _| {
            matches!(live_map.get(label.as_str()), Some(None))
        });
        inner.pending_papers.retain(|label, _| {
            matches!(live_map.get(label.as_str()), Some(None))
        });
    }

    /// Plans how to open `target_sha` (or Home when `None`) given `live_windows`.
    pub fn plan_open(
        &self,
        target_sha: Option<&str>,
        target_page: Option<u32>,
        force_new: bool,
        live_windows: &[(String, Option<String>)],
    ) -> OpenAction {
        self.plan_open_at(target_sha, target_page, force_new, live_windows, Instant::now())
    }

    fn plan_open_at(
        &self,
        target_sha: Option<&str>,
        target_page: Option<u32>,
        force_new: bool,
        live_windows: &[(String, Option<String>)],
        now: Instant,
    ) -> OpenAction {
        let target_sha = target_sha.map(|s| s.to_ascii_lowercase());
        let target_page = target_page.filter(|p| *p > 0);
        let mut inner = self.lock();
        inner.prune_expired(now);

        // Rule 1: Never duplicate a paper that is already open or in-flight in a live window
        // (applies even when `force_new` is true).
        if let Some(sha) = target_sha.as_deref()
            && let Some((label, _)) = live_windows.iter().find(|(label, url_paper)| {
                url_paper
                    .as_deref()
                    .is_some_and(|p| p.eq_ignore_ascii_case(sha))
                    || inner.pending_papers.get(label).is_some_and(|(p, _)| p == sha)
            })
        {
            return OpenAction::FocusExisting {
                label: label.clone(),
                navigate_page: target_page,
            };
        }

        // Rule 2: Reuse an idle, unreserved Home window when opening a paper without `force_new`.
        if !force_new
            && let Some(sha) = target_sha.as_deref()
            && let Some((label, _)) = live_windows.iter().find(|(label, url_paper)| {
                url_paper.is_none()
                    && !inner.pending_papers.contains_key(label)
                    && !inner.reserved_home.contains_key(label)
            })
        {
            inner.reserved_home.insert(label.clone(), now);
            inner
                .pending_papers
                .insert(label.clone(), (sha.to_string(), now));
            return OpenAction::ReuseHome {
                label: label.clone(),
            };
        }

        // Rule 3: Allocate a brand-new reader window (skipping any label already live or tracked).
        let mut label = inner.allocate_label();
        while live_windows.iter().any(|(l, _)| l == &label)
            || inner.pending_papers.contains_key(&label)
            || inner.reserved_home.contains_key(&label)
        {
            label = inner.allocate_label();
        }
        if let Some(sha) = target_sha {
            inner.pending_papers.insert(label.clone(), (sha, now));
        }
        OpenAction::CreateNew { label }
    }

    /// Removes `label` from reservation/pending tracking (e.g. when a window closes or fails to open).
    pub fn forget_window(&self, label: &str) {
        let mut inner = self.lock();
        inner.reserved_home.remove(label);
        inner.pending_papers.remove(label);
    }
}

fn focus_window(w: &WebviewWindow) {
    let _ = w.show();
    let _ = w.unminimize();
    let _ = w.set_focus();
}

/// Extracts the currently loaded paper sha256 from `w`'s URL, if any.
pub fn window_paper(w: &WebviewWindow) -> Option<String> {
    let url = w.url().ok()?;
    paper_from_url(&url)
}

/// Returns all live reader windows, sorted with the focused window first and then by label.
pub fn reader_windows(app: &AppHandle) -> Vec<WebviewWindow> {
    let mut items: Vec<(bool, String, WebviewWindow)> = app
        .webview_windows()
        .into_iter()
        .filter(|(label, _)| is_reader_label(label))
        .map(|(label, w)| (w.is_focused().unwrap_or(false), label, w))
        .collect();
    items.sort_by(|(af, al, _), (bf, bl, _)| bf.cmp(af).then_with(|| al.cmp(bl)));
    items.into_iter().map(|(_, _, w)| w).collect()
}

/// Snapshots `(label, paper_sha)` for every live reader window, ordered with focused first.
pub fn reader_snapshots(app: &AppHandle) -> Vec<(String, Option<String>)> {
    reader_windows(app)
        .into_iter()
        .map(|w| (w.label().to_string(), window_paper(&w)))
        .collect()
}

fn cascaded_position(anchor: &WebviewWindow, cascade_index: usize) -> Option<(f64, f64)> {
    let pos = anchor.outer_position().ok()?;
    let scale = anchor.scale_factor().unwrap_or(1.0);
    let scale = if scale > 0.0 { scale } else { 1.0 };
    let (dx, dy) = cascade_offset(cascade_index);
    let mut x = (pos.x as f64) / scale + dx;
    let mut y = (pos.y as f64) / scale + dy;

    if let Ok(Some(mon)) = anchor.current_monitor() {
        let m_scale = mon.scale_factor();
        let m_scale = if m_scale > 0.0 { m_scale } else { 1.0 };
        let m_x = (mon.position().x as f64) / m_scale;
        let m_y = (mon.position().y as f64) / m_scale;
        let m_w = (mon.size().width as f64) / m_scale;
        let m_h = (mon.size().height as f64) / m_scale;
        let margin = 48.0;
        let max_x = (m_x + m_w - 300.0).max(m_x + margin);
        let max_y = (m_y + m_h - 200.0).max(m_y + margin);
        if x > max_x {
            x = m_x + margin + dx;
        }
        if y > max_y {
            y = m_y + margin + dy;
        }
        x = x.clamp(m_x, max_x);
        y = y.clamp(m_y, max_y);
    }

    Some((x, y))
}

/// Creates a new reader `WebviewWindow` with native title sync, macOS tabbing support, and
/// optional cascade positioning relative to `cascade_from`.
pub fn create_reader_window(
    app: &AppHandle,
    label: &str,
    url: url::Url,
    visible: bool,
    cascade_from: Option<&WebviewWindow>,
    cascade_index: usize,
) -> tauri::Result<WebviewWindow> {
    let mut builder = WebviewWindowBuilder::new(app, label, WebviewUrl::External(url))
        .title("L-Reader")
        .visible(visible)
        .inner_size(1440.0, 900.0)
        .min_inner_size(900.0, 600.0)
        .on_document_title_changed(|w, title| {
            if !title.trim().is_empty() {
                let _ = w.set_title(&title);
            }
        })
        .on_page_load(|w, payload| {
            if payload.event() == PageLoadEvent::Finished {
                w.app_handle()
                    .state::<WindowRegistry>()
                    .on_page_loaded(w.label());
            }
        });

    #[cfg(target_os = "macos")]
    {
        builder = builder.tabbing_identifier(TABBING_ID);
    }

    if cascade_index > 0
        && let Some(anchor) = cascade_from
        && let Some((x, y)) = cascaded_position(anchor, cascade_index)
    {
        builder = builder.position(x, y);
    }

    builder.build()
}

/// Creates the initial Home window at startup, allocating its label from `WindowRegistry`.
pub fn open_initial_window(
    app: &AppHandle,
    addr: SocketAddr,
    visible: bool,
) -> tauri::Result<WebviewWindow> {
    let label = app.state::<WindowRegistry>().allocate_label();
    let url = page_url(addr, None, None);
    create_reader_window(app, &label, url, visible, None, 0)
}

/// Opens or focuses the requested target (`sha`, optional `page`, or Home when `sha` is `None`)
/// on the main thread, using `WindowRegistry` to prevent duplicates and Home-reuse races.
pub fn open_target(
    app: &AppHandle,
    addr: SocketAddr,
    sha: Option<&str>,
    page: Option<u32>,
    force_new: bool,
) {
    let app_handle = app.clone();
    let sha = sha.map(|s| s.to_ascii_lowercase());
    let _ = app.run_on_main_thread(move || {
        let windows = reader_windows(&app_handle);
        let snapshots: Vec<(String, Option<String>)> = windows
            .iter()
            .map(|w| (w.label().to_string(), window_paper(w)))
            .collect();

        let registry = app_handle.state::<WindowRegistry>();
        registry.sync_live(&snapshots);
        let action = registry.plan_open(sha.as_deref(), page, force_new, &snapshots);

        match action {
            OpenAction::FocusExisting {
                label,
                navigate_page,
            } => {
                if let Some(w) = app_handle.get_webview_window(&label) {
                    if let Some(p) = navigate_page
                        && let Some(sha_str) = sha.as_deref()
                    {
                        let target = page_url(addr, Some(sha_str), Some(p));
                        // Jump in-place when the page already holds `sha_str` to preserve zoom/edits.
                        if is_valid_sha256(sha_str) && window_paper(&w).as_deref() == Some(sha_str) {
                            let script = format!(
                                "if (window.LRHost && window.LRHost.S && window.LRHost.S.sha === '{sha_str}') {{ window.LRHost.jumpTo({p}); }} else {{ location.href = '{target}'; }}"
                            );
                            if w.eval(&script).is_err() {
                                let _ = w.navigate(target);
                            }
                        } else {
                            let _ = w.navigate(target);
                        }
                    }
                    focus_window(&w);
                }
            }
            OpenAction::ReuseHome { label } => {
                if let Some(w) = app_handle.get_webview_window(&label) {
                    let target = page_url(addr, sha.as_deref(), page);
                    if let Err(e) = w.navigate(target) {
                        eprintln!("navigate {label}: {e}");
                        registry.forget_window(&label);
                    }
                    focus_window(&w);
                } else {
                    registry.forget_window(&label);
                }
            }
            OpenAction::CreateNew { label } => {
                let target = page_url(addr, sha.as_deref(), page);
                let cascade_from = windows.first();
                // Single linear step (+28, +28) relative to the focused anchor window.
                let cascade_index = usize::from(!windows.is_empty());
                match create_reader_window(
                    &app_handle,
                    &label,
                    target,
                    true,
                    cascade_from,
                    cascade_index,
                ) {
                    Ok(w) => {
                        let _ = w.show();
                        let _ = w.set_focus();
                    }
                    Err(e) => {
                        eprintln!("create window {label}: {e}");
                        registry.forget_window(&label);
                    }
                }
            }
        }
    });
}

/// Focuses the frontmost reader window, or opens a fresh Home window if none exist.
/// The literature of research `pid`: in a window that shows no paper, else in a new one (a paper being
/// read keeps its window).
pub fn open_research(app: &AppHandle, addr: SocketAddr, pid: &str) {
    let mut target = page_url(addr, None, None);
    target.query_pairs_mut().append_pair("research", pid);
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        let windows = reader_windows(&handle);
        if let Some(w) = windows.iter().find(|w| window_paper(w).is_none()) {
            let _ = w.navigate(target);
            focus_window(w);
            return;
        }
        let shown: Vec<(String, Option<String>)> = windows.iter().map(|w| (w.label().to_string(), window_paper(w))).collect();
        let registry = handle.state::<WindowRegistry>();
        registry.sync_live(&shown);
        if let OpenAction::CreateNew { label } = registry.plan_open(None, None, true, &shown) {
            match create_reader_window(&handle, &label, target, true, windows.first(), usize::from(!windows.is_empty())) {
                Ok(w) => focus_window(&w),
                Err(e) => eprintln!("create window {label}: {e}"),
            }
        }
    });
}

pub fn reopen_or_focus(app: &AppHandle, addr: SocketAddr) {
    if let Some(w) = reader_windows(app).into_iter().next() {
        focus_window(&w);
    } else {
        open_target(app, addr, None, None, true);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sha(byte_hex: &str) -> String {
        byte_hex.repeat(32)
    }

    #[test]
    fn reader_label_classification() {
        assert!(is_reader_label("main"));
        assert!(is_reader_label("reader-1"));
        assert!(is_reader_label("reader-42"));
        assert!(!is_reader_label("print-p1"));
        assert!(!is_reader_label("print-"));
        assert!(!is_reader_label("other"));
        assert!(!is_reader_label(""));
    }

    #[test]
    fn paper_from_url_extracts_and_normalizes() {
        let lower = sha("ab");
        let upper = sha("AB");

        let u_valid = url::Url::parse(&format!("http://127.0.0.1:7890/?paper={lower}&page=4")).unwrap();
        assert_eq!(paper_from_url(&u_valid), Some(lower.clone()));

        let u_upper = url::Url::parse(&format!("http://127.0.0.1:7890/?paper={upper}")).unwrap();
        assert_eq!(paper_from_url(&u_upper), Some(lower));

        let u_short = url::Url::parse("http://127.0.0.1:7890/?paper=abcdef").unwrap();
        assert_eq!(paper_from_url(&u_short), None);

        let u_non_hex = url::Url::parse(&format!("http://127.0.0.1:7890/?paper={}", "zz".repeat(32))).unwrap();
        assert_eq!(paper_from_url(&u_non_hex), None);

        let u_missing = url::Url::parse("http://127.0.0.1:7890/").unwrap();
        assert_eq!(paper_from_url(&u_missing), None);
    }

    #[test]
    fn page_url_formatting() {
        let addr = SocketAddr::from(([127, 0, 0, 1], 7890));
        let s = sha("12");

        assert_eq!(page_url(addr, None, None).as_str(), "http://127.0.0.1:7890/");
        assert_eq!(page_url(addr, None, Some(5)).as_str(), "http://127.0.0.1:7890/");
        assert_eq!(
            page_url(addr, Some(&s), None).as_str(),
            format!("http://127.0.0.1:7890/?paper={s}")
        );
        assert_eq!(
            page_url(addr, Some(&s), Some(7)).as_str(),
            format!("http://127.0.0.1:7890/?paper={s}&page=7")
        );
        assert_eq!(
            page_url(addr, Some(&s), Some(0)).as_str(),
            format!("http://127.0.0.1:7890/?paper={s}")
        );
    }

    #[test]
    fn cascade_offset_steps_and_wraps() {
        assert_eq!(cascade_offset(0), (0.0, 0.0));
        assert_eq!(cascade_offset(1), (28.0, 28.0));
        assert_eq!(cascade_offset(2), (56.0, 56.0));
        assert_eq!(cascade_offset(8), (224.0, 224.0));
        assert_eq!(cascade_offset(9), (28.0, 28.0));
        assert_eq!(cascade_offset(16), (224.0, 224.0));
        assert_eq!(cascade_offset(17), (28.0, 28.0));
    }

    #[test]
    fn plan_open_focuses_existing_without_reload_when_no_page() {
        let reg = WindowRegistry::default();
        let a = sha("aa");
        let live = vec![("reader-1".to_string(), Some(a.clone()))];

        assert_eq!(
            reg.plan_open(Some(&a), None, false, &live),
            OpenAction::FocusExisting {
                label: "reader-1".into(),
                navigate_page: None,
            }
        );
        // page=0 is ignored and treated as no explicit page reload
        assert_eq!(
            reg.plan_open(Some(&a), Some(0), false, &live),
            OpenAction::FocusExisting {
                label: "reader-1".into(),
                navigate_page: None,
            }
        );
    }

    #[test]
    fn plan_open_focuses_existing_with_page() {
        let reg = WindowRegistry::default();
        let a = sha("aa");
        let a_upper = sha("AA");
        let live = vec![("reader-1".to_string(), Some(a))];

        assert_eq!(
            reg.plan_open(Some(&a_upper), Some(5), false, &live),
            OpenAction::FocusExisting {
                label: "reader-1".into(),
                navigate_page: Some(5),
            }
        );
    }

    #[test]
    fn plan_open_focuses_existing_even_when_force_new() {
        let reg = WindowRegistry::default();
        let a = sha("aa");
        let live = vec![("reader-1".to_string(), Some(a.clone()))];

        assert_eq!(
            reg.plan_open(Some(&a), None, true, &live),
            OpenAction::FocusExisting {
                label: "reader-1".into(),
                navigate_page: None,
            }
        );
    }

    #[test]
    fn plan_open_reuses_idle_home_and_prevents_concurrent_race() {
        let reg = WindowRegistry::default();
        let a = sha("aa");
        let b = sha("bb");
        let live = vec![("reader-1".to_string(), None)];

        // First Finder open reuses the idle Home window.
        assert_eq!(
            reg.plan_open(Some(&a), None, false, &live),
            OpenAction::ReuseHome {
                label: "reader-1".into(),
            }
        );

        // Second concurrent Finder open for a different paper before the first finishes
        // navigating must NOT reuse the reserved Home window; it creates a new window
        // without colliding with the already-live "reader-1" label.
        assert_eq!(
            reg.plan_open(Some(&b), None, false, &live),
            OpenAction::CreateNew {
                label: "reader-2".into(),
            }
        );

        // Third concurrent Finder open for the same in-flight paper `a` focuses the
        // window where `a` is already pending.
        assert_eq!(
            reg.plan_open(Some(&a), Some(3), false, &live),
            OpenAction::FocusExisting {
                label: "reader-1".into(),
                navigate_page: Some(3),
            }
        );
    }

    #[test]
    fn plan_open_reuses_main_home_and_allocates_reader_1_for_second() {
        let reg = WindowRegistry::default();
        let a = sha("aa");
        let b = sha("bb");
        let live = vec![("main".to_string(), None)];

        assert_eq!(
            reg.plan_open(Some(&a), None, false, &live),
            OpenAction::ReuseHome {
                label: "main".into(),
            }
        );
        assert_eq!(
            reg.plan_open(Some(&b), None, false, &live),
            OpenAction::CreateNew {
                label: "reader-1".into(),
            }
        );
    }

    #[test]
    fn plan_open_focuses_pending_newly_created_window() {
        let reg = WindowRegistry::default();
        let first_label = reg.allocate_label();
        assert_eq!(first_label, "reader-1");
        let a = sha("aa");
        let b = sha("bb");

        // Home window already occupied by paper `a`.
        let live1 = vec![(first_label.clone(), Some(a))];
        assert_eq!(
            reg.plan_open(Some(&b), None, false, &live1),
            OpenAction::CreateNew {
                label: "reader-2".into(),
            }
        );

        // Before reader-2 finishes loading its URL (still reports None), opening `b` again
        // focuses reader-2 instead of creating reader-3.
        let live2 = vec![
            (first_label, Some(sha("aa"))),
            ("reader-2".to_string(), None),
        ];
        assert_eq!(
            reg.plan_open(Some(&b), None, false, &live2),
            OpenAction::FocusExisting {
                label: "reader-2".into(),
                navigate_page: None,
            }
        );
    }

    #[test]
    fn plan_open_force_new_bypasses_idle_home_and_creates_home() {
        let reg = WindowRegistry::default();
        let home_label = reg.allocate_label();
        assert_eq!(home_label, "reader-1");
        let a = sha("aa");
        let live = vec![(home_label, None)];

        // force_new=true for a new paper creates a new window even though a Home window exists.
        assert_eq!(
            reg.plan_open(Some(&a), None, true, &live),
            OpenAction::CreateNew {
                label: "reader-2".into(),
            }
        );

        // force_new=true with None creates a new Home window.
        assert_eq!(
            reg.plan_open(None, None, true, &live),
            OpenAction::CreateNew {
                label: "reader-3".into(),
            }
        );
    }

    #[test]
    fn forget_window_and_sync_live_clean_up_stale_reservations() {
        let reg = WindowRegistry::default();
        let a = sha("aa");
        let b = sha("bb");
        let c = sha("cc");
        let live_home = vec![("main".to_string(), None)];

        // Reserve "main" for paper `a`.
        assert_eq!(
            reg.plan_open(Some(&a), None, false, &live_home),
            OpenAction::ReuseHome {
                label: "main".into(),
            }
        );

        // Forgetting "main" releases its reservation so it can be reused again.
        reg.forget_window("main");
        assert_eq!(
            reg.plan_open(Some(&b), None, false, &live_home),
            OpenAction::ReuseHome {
                label: "main".into(),
            }
        );

        // Once "main" navigates to `b` (or another paper), sync_live clears pending/reserved.
        reg.sync_live(&[("main".to_string(), Some(b.clone()))]);
        // Now if "main" returns to Home, it is idle and reusable again (not stuck reserved).
        assert_eq!(
            reg.plan_open(Some(&c), None, false, &live_home),
            OpenAction::ReuseHome {
                label: "main".into(),
            }
        );

        // If "main" closes (disappears from live_windows), sync_live removes its reservation.
        reg.sync_live(&[]);
        // Re-appearing as a fresh Home window can be reused immediately.
        assert_eq!(
            reg.plan_open(Some(&a), None, false, &live_home),
            OpenAction::ReuseHome {
                label: "main".into(),
            }
        );
    }

    #[test]
    fn on_page_loaded_and_ttl_prevent_stale_reservations_after_returning_home() {
        let reg = WindowRegistry::default();
        let a = sha("aa");
        let live_home = vec![("reader-1".to_string(), None)];

        // 1. Open paper A on reader-1 (reuses Home), then page load finishes.
        assert_eq!(
            reg.plan_open(Some(&a), None, false, &live_home),
            OpenAction::ReuseHome {
                label: "reader-1".into(),
            }
        );
        reg.on_page_loaded("reader-1");

        // 2. Author reads A, returns to Home (`go(null)`), and re-opens A from Finder:
        // must reuse Home and navigate to A (NOT return FocusExisting without navigating).
        assert_eq!(
            reg.plan_open(Some(&a), None, false, &live_home),
            OpenAction::ReuseHome {
                label: "reader-1".into(),
            }
        );

        // 3. Even if `on_page_loaded` never fired, reservation expires after RESERVATION_TTL.
        let t0 = Instant::now();
        reg.forget_window("reader-1");
        assert_eq!(
            reg.plan_open_at(Some(&a), None, false, &live_home, t0),
            OpenAction::ReuseHome {
                label: "reader-1".into(),
            }
        );
        let t_later = t0 + RESERVATION_TTL + Duration::from_millis(1);
        assert_eq!(
            reg.plan_open_at(Some(&a), None, false, &live_home, t_later),
            OpenAction::ReuseHome {
                label: "reader-1".into(),
            }
        );
    }
}
