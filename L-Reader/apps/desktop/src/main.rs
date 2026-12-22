// Hide the console window on Windows release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod close_guard;
mod menu;
mod windows;

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tauri::{AppHandle, Manager, RunEvent, WebviewUrl, WebviewWindowBuilder, WindowEvent};

/// Target parsed from a `lore-lr://` URL.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct LinkTarget {
    sha: Option<String>,
    page: Option<u32>,
    /// The literature of a piece of research.
    research: Option<String>,
}

/// PDFs opened from Finder (double-click, "Open With", L-Reader as the default PDF app) and
/// `lore-lr://` links: queued until the server answers, then imported through `/api/papers/import`
/// and opened in a reader window (or focused if already open).
#[derive(Default)]
struct Opener {
    addr: Mutex<Option<SocketAddr>>,
    pending: Mutex<Vec<PathBuf>>,
    /// `lore-lr://` links that arrived before the server did.
    pending_links: Mutex<Vec<LinkTarget>>,
}

/// `v=<segment>` decoded the way a URL path segment is.
fn decode(seg: &str) -> String {
    url::form_urlencoded::parse(format!("v={}", seg.replace('+', "%2B")).as_bytes())
        .next()
        .map(|(_, v)| v.into_owned())
        .unwrap_or_default()
}

/// The target a `lore-lr://` link stands for: `lore-lr://` → Home,
/// `lore-lr://paper/<sha256>?page=<n>` → paper at optional page `n > 0`, `lore-lr://research/<id>` →
/// the literature of that research.
fn link_target(u: &url::Url) -> Option<LinkTarget> {
    if u.scheme() != "lore-lr" {
        return None;
    }
    match u.host_str().unwrap_or("") {
        "" => Some(LinkTarget::default()),
        "research" => {
            let id = u.path().trim_matches('/');
            (!id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')).then(|| LinkTarget { research: Some(id.into()), ..Default::default() })
        }
        "paper" => {
            let sha = decode(u.path().trim_matches('/'));
            if sha.len() != 64 || !sha.bytes().all(|b| b.is_ascii_hexdigit()) {
                return None;
            }
            let page = u
                .query_pairs()
                .find(|(k, _)| k == "page")
                .and_then(|(_, v)| v.parse::<u32>().ok())
                .filter(|n| *n > 0);
            Some(LinkTarget {
                sha: Some(sha.to_ascii_lowercase()),
                page,
                research: None,
            })
        }
        _ => None,
    }
}

fn dispatch_link(app: &AppHandle, addr: SocketAddr, target: LinkTarget) {
    if let Some(pid) = target.research {
        return windows::open_research(app, addr, &pid);
    }
    match target.sha {
        Some(sha) => windows::open_target(app, addr, Some(&sha), target.page, false),
        None => windows::reopen_or_focus(app, addr),
    }
}

fn open_link(app: &AppHandle, u: url::Url) {
    let Some(target) = link_target(&u) else {
        eprintln!("not an L-Reader link: {u}");
        return;
    };
    let st = app.state::<Opener>();
    let Some(addr) = *st.addr.lock().unwrap() else {
        st.pending_links.lock().unwrap().push(target);
        return;
    };
    dispatch_link(app, addr, target);
}

/// POST `{"path": …}` to the import endpoint; the paper's sha256.
fn import_pdf(addr: SocketAddr, path: &Path) -> Result<String, String> {
    let v = close_guard::http_json(
        addr,
        "POST",
        "/api/papers/import",
        Some(&serde_json::json!({ "path": path.to_string_lossy() })),
    )?;
    v["paper"]["sha256"]
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| "no sha256 in reply".into())
}

struct NativeSaver(AppHandle);

impl lr_server::Saver for NativeSaver {
    fn choose(&self, dir: &Path, name: &str) -> Result<Option<PathBuf>, String> {
        Ok(close_guard::save_panel(&self.0, dir, name))
    }
}

struct NativeWindowOpener(AppHandle);

impl lr_server::WindowOpener for NativeWindowOpener {
    fn open(&self, sha: Option<&str>, page: Option<u32>) -> Result<(), String> {
        let addr = (*self.0.state::<Opener>().addr.lock().unwrap())
            .ok_or_else(|| "server not ready".to_string())?;
        windows::open_target(&self.0, addr, sha, page, true);
        Ok(())
    }
}

fn open_file(app: &AppHandle, path: PathBuf) {
    let st = app.state::<Opener>();
    let Some(addr) = *st.addr.lock().unwrap() else {
        st.pending.lock().unwrap().push(path);
        return;
    };
    let app = app.clone();
    // off the main thread: a large PDF takes a moment to hash and copy
    std::thread::spawn(move || match import_pdf(addr, &path) {
        Ok(sha) => {
            // page = None: opening an already-open PDF jumps to its window without losing page
            windows::open_target(&app, addr, Some(&sha), None, false);
        }
        Err(e) => {
            eprintln!("open {}: {e}", path.display());
            use tauri_plugin_dialog::{DialogExt, MessageDialogKind};
            let name = path.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_else(|| path.display().to_string());
            app.dialog()
                .message(format!("無法開啟「{name}」：\n{e}"))
                .title("L-Reader")
                .kind(MessageDialogKind::Error)
                .show(|_| {});
        }
    });
}

/// An lr-server already answers on `addr` (e.g. `cargo run -p lr-server`).
fn lr_server_at(addr: SocketAddr) -> bool {
    let Ok(mut s) = TcpStream::connect_timeout(&addr, Duration::from_secs(1)) else {
        return false;
    };
    let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
    let req = format!("GET /api/info HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n");
    if s.write_all(req.as_bytes()).is_err() {
        return false;
    }
    let mut body = String::new();
    let _ = s.read_to_string(&mut body);
    body.starts_with("HTTP/1.1 200") && body.contains("\"library\"")
}

/// Printing: print.html opens in its own window; when it has rendered every page at
/// print resolution it calls /api/print/ready and the webview's native print dialog
/// (macOS: the system dialog, any installed printer) is shown on that window.
struct NativePrinter(AppHandle);

impl lr_server::Printer for NativePrinter {
    fn open(&self, url: &str, id: &str) -> Result<(), String> {
        let app = self.0.clone();
        let url = url::Url::parse(url).map_err(|e| e.to_string())?;
        let label = format!("print-{id}");
        self.0
            .run_on_main_thread(move || {
                if let Err(e) = WebviewWindowBuilder::new(&app, label, WebviewUrl::External(url))
                    .title("列印 · L-Reader")
                    .inner_size(820.0, 960.0)
                    .build()
                {
                    eprintln!("print window: {e}");
                }
            })
            .map_err(|e| e.to_string())
    }

    fn ready(&self, id: &str) -> Result<(), String> {
        let app = self.0.clone();
        let label = format!("print-{id}");
        self.0
            .run_on_main_thread(move || match app.get_webview_window(&label) {
                Some(w) => {
                    if let Err(e) = w.print() {
                        eprintln!("print: {e}");
                    }
                }
                None => eprintln!("print: no window {label}"),
            })
            .map_err(|e| e.to_string())
    }
}

/// Started by another Lore app that only needs this server (`open -g -a … --args --background`,
/// lore-engines `os_start`): the window stays hidden until a link arrives or the Dock icon is clicked.
fn started_behind() -> bool {
    std::env::args().any(|a| a == "--background")
}

fn main() {
    tauri::Builder::default()
        .setup(|app| {
            let config = lr_core::Config::load().map_err(|e| e.to_string())?;
            // Bundled app: web/ ships as a resource. `cargo run`: the repository folder.
            let web = app
                .path()
                .resource_dir()
                .ok()
                .map(|dir| dir.join("web"))
                .filter(|w| w.join("index.html").exists())
                .unwrap_or_else(|| lr_server::repo_dir().join("web"));
            let wanted = SocketAddr::from(([127, 0, 0, 1], lr_core::config::DEFAULT_PORT));

            let addr = if lr_server_at(wanted) {
                // Printing / multi-window bridge then use that server's browser fallback.
                wanted
            } else {
                let shared = lr_server::state(config, lr_server::default_workspace(), web, false);
                *shared.printer.lock().unwrap() = Some(Arc::new(NativePrinter(app.handle().clone())));
                *shared.saver.lock().unwrap() = Some(Arc::new(NativeSaver(app.handle().clone())));
                *shared.windows.lock().unwrap() = Some(Arc::new(NativeWindowOpener(app.handle().clone())));
                // The server runs on its own runtime thread for the life of the app.
                let (tx, rx) = std::sync::mpsc::channel();
                std::thread::spawn(move || {
                    let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
                    rt.block_on(async move {
                        // 7890 is what L-Brain links to; another port only if it is taken.
                        let bound = match lr_server::bind(shared.clone(), lr_core::config::DEFAULT_PORT).await {
                            Ok(b) => Ok(b),
                            Err(e) => {
                                eprintln!(
                                    "port {}: {e}; using a free port (links from L-Brain will not reach this window)",
                                    lr_core::config::DEFAULT_PORT
                                );
                                lr_server::bind(shared, 0).await
                            }
                        };
                        match bound {
                            Ok((addr, serve)) => {
                                let _ = tx.send(Ok(addr));
                                if let Err(e) = serve.await {
                                    eprintln!("server stopped: {e}");
                                }
                            }
                            Err(e) => {
                                let _ = tx.send(Err(e));
                            }
                        }
                    });
                });
                rx.recv()??
            };

            windows::open_initial_window(app.handle(), addr, !started_behind())?;
            // files and links Finder handed over while starting up
            lore_home::ports::register("lr", addr.port());
            *app.state::<Opener>().addr.lock().unwrap() = Some(addr);
            let pending: Vec<PathBuf> = std::mem::take(&mut *app.state::<Opener>().pending.lock().unwrap());
            for p in pending {
                open_file(app.handle(), p);
            }
            let links: Vec<LinkTarget> = std::mem::take(&mut *app.state::<Opener>().pending_links.lock().unwrap());
            for link in links {
                dispatch_link(app.handle(), addr, link);
            }
            Ok(())
        })
        .manage(Opener::default())
        .manage(close_guard::CloseGuard::default())
        .manage(windows::WindowRegistry::default())
        .plugin(tauri_plugin_dialog::init())
        .menu(menu::build)
        .on_menu_event(|app, e| {
            if e.id() == menu::MENU_QUIT {
                if let Some(addr) = *app.state::<Opener>().addr.lock().unwrap() {
                    let targets = windows::reader_snapshots(app);
                    close_guard::guard_app_quit(app, addr, targets);
                } else {
                    app.exit(0);
                }
            } else if e.id() == menu::MENU_NEW_WINDOW
                && let Some(addr) = *app.state::<Opener>().addr.lock().unwrap()
            {
                windows::open_target(app, addr, None, None, true);
            }
        })
        .on_window_event(|w, e| match e {
            WindowEvent::CloseRequested { api, .. } => {
                let label = w.label();
                let is_reader = windows::is_reader_label(label);
                let guard = w.app_handle().state::<close_guard::CloseGuard>();
                if guard.should_intercept_close(is_reader, label)
                    && let Some(addr) = *w.app_handle().state::<Opener>().addr.lock().unwrap()
                {
                    api.prevent_close();
                    let paper = w
                        .app_handle()
                        .get_webview_window(label)
                        .and_then(|win| windows::window_paper(&win));
                    close_guard::guard_window_close(w.app_handle(), addr, label.to_string(), paper);
                }
            }
            WindowEvent::Destroyed => {
                let label = w.label();
                w.app_handle().state::<close_guard::CloseGuard>().forget_window(label);
                w.app_handle().state::<windows::WindowRegistry>().forget_window(label);
            }
            _ => {}
        })
        .build(tauri::generate_context!())
        .expect("error while building L-Reader")
        .run(|app, event| {
            // quitting: this app's hold on the shared local model goes (the last user stops it)
            if let RunEvent::Exit = event {
                lr_server::llm::quit();
                return;
            }
            // the Dock icon of an app started behind, or when windows are minimized/closed
            #[cfg(any(target_os = "macos", target_os = "ios"))]
            if let RunEvent::Reopen { .. } = event {
                if let Some(addr) = *app.state::<Opener>().addr.lock().unwrap() {
                    windows::reopen_or_focus(app, addr);
                }
                return;
            }
            #[cfg(any(target_os = "macos", target_os = "ios"))]
            if let RunEvent::Opened { urls } = event {
                for u in urls {
                    if u.scheme() == "lore-lr" {
                        open_link(app, u);
                    } else if let Ok(p) = u.to_file_path() {
                        open_file(app, p);
                    }
                }
            }
            #[cfg(not(any(target_os = "macos", target_os = "ios")))]
            let _ = (app, event);
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(s: &str) -> Option<LinkTarget> {
        link_target(&url::Url::parse(s).unwrap())
    }

    #[test]
    fn info_plist_registers_the_scheme() {
        let plist = include_str!("../Info.plist");
        assert!(plist.contains("CFBundleURLTypes") && plist.contains("<string>lore-lr</string>"));
    }

    #[test]
    fn links_map_to_targets() {
        let sha = "ab".repeat(32);
        assert_eq!(t("lore-lr://"), Some(LinkTarget::default()));
        assert_eq!(t("lore-lr://research/p_ab1").and_then(|t| t.research).as_deref(), Some("p_ab1"));
        assert!(t("lore-lr://research/").is_none());
        assert_eq!(
            t(&format!("lore-lr://paper/{sha}?page=3")),
            Some(LinkTarget { sha: Some(sha.clone()), page: Some(3), research: None })
        );
        assert_eq!(
            t(&format!("lore-lr://paper/{sha}")),
            Some(LinkTarget { sha: Some(sha.clone()), ..Default::default() })
        );
        assert_eq!(
            t(&format!("lore-lr://paper/{sha}?page=0")),
            Some(LinkTarget { sha: Some(sha), ..Default::default() })
        );
        assert_eq!(t("lore-lr://paper/short?page=3"), None);
        assert_eq!(t("lore-lr://paper/"), None);
        assert_eq!(t("lore-kb://paper/x"), None);
    }
}
