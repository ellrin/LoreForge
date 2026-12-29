// Hide the console window on Windows release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::io::{Read, Write};
use std::net::{SocketAddr, TcpStream};
use std::sync::Mutex;
use std::time::Duration;

use tauri::{AppHandle, Manager, RunEvent, WebviewUrl, WebviewWindowBuilder};

/// `lore-kb://node/<id>` links (L-Deck's card widget, other apps): queued until the
/// window exists, then the window goes to that card. macOS starts the app for them.
#[derive(Default)]
struct Links {
    addr: Mutex<Option<SocketAddr>>,
    pending: Mutex<Vec<url::Url>>,
}

/// The page hash a `lore-kb://` link stands for: `node/<id>` → `#/node/<id>`, `research/<id>` →
/// `#/research/<id>` (what a piece of research needs to know).
fn link_hash(u: &url::Url) -> Option<String> {
    let id = u.path().trim_matches('/');
    let host = u.host_str()?;
    let ok = matches!(host, "node" | "pending" | "research") && !id.is_empty() && id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    ok.then(|| format!("#/{host}/{id}"))
}

/// Started by another Lore app that only needs this server (`open -g -a … --args --background`):
/// the window stays hidden until a link arrives or the Dock icon is clicked.
fn is_background<I, S>(args: I) -> bool
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    args.into_iter().skip(1).any(|a| a.as_ref() == "--background")
}

fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

fn open_link(app: &AppHandle, u: url::Url) {
    let st = app.state::<Links>();
    let Some(addr) = *st.addr.lock().unwrap() else {
        st.pending.lock().unwrap().push(u);
        return;
    };
    if let Some(hash) = link_hash(&u) {
        if let Ok(target) = url::Url::parse(&format!("http://{addr}/{hash}"))
            && let Some(w) = app.get_webview_window("main")
        {
            let _ = w.navigate(target);
        }
        show_main(app);
        return;
    }
    if u.host_str().is_none_or(str::is_empty) && u.path().trim_matches('/').is_empty() {
        show_main(app);
    } else {
        eprintln!("not a card link: {u}");
    }
}

/// A kb-server already answers on `addr` (e.g. started at login by launchd).
fn kb_server_at(addr: SocketAddr) -> bool {
    let Ok(mut s) = TcpStream::connect_timeout(&addr, Duration::from_secs(1)) else { return false };
    let _ = s.set_read_timeout(Some(Duration::from_secs(2)));
    let req = format!("GET /api/health HTTP/1.1\r\nHost: {addr}\r\nConnection: close\r\n\r\n");
    if s.write_all(req.as_bytes()).is_err() {
        return false;
    }
    let mut body = String::new();
    let _ = s.read_to_string(&mut body);
    body.starts_with("HTTP/1.1 200") && body.contains("\"member\"")
}

fn main() {
    tauri::Builder::default()
        .setup(|app| {
            let mut config = kb_server::Config::load(&[])?;
            // Bundled app: web/ ships as a resource. `cargo run`: the repository folder.
            if let Some(web) = app.path().resource_dir().ok().map(|d| d.join("web")).filter(|w| w.join("index.html").exists()) {
                config.web = web;
            }
            let wanted = SocketAddr::from(([127, 0, 0, 1], config.port));

            let addr = if kb_server_at(wanted) {
                wanted
            } else {
                let opts = kb_core::KbOptions { index_path: kb_server::default_index_path(&config), ..Default::default() };
                let kb = kb_server::open(&config, opts)?;
                // The server (and the reminder scheduler) runs on its own runtime thread.
                let (tx, rx) = std::sync::mpsc::channel();
                std::thread::spawn(move || {
                    let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
                    rt.block_on(async move {
                        match kb_server::bind(config, kb).await {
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

            lore_home::ports::register("kb", addr.port());
            let url = url::Url::parse(&format!("http://{addr}/"))?;
            WebviewWindowBuilder::new(app, "main", WebviewUrl::External(url))
                .title("L-Brain")
                .visible(!is_background(std::env::args()))
                .inner_size(1360.0, 880.0)
                .min_inner_size(900.0, 600.0)
                .build()?;
            // links macOS handed over while starting up
            *app.state::<Links>().addr.lock().unwrap() = Some(addr);
            let pending: Vec<url::Url> = std::mem::take(&mut *app.state::<Links>().pending.lock().unwrap());
            for u in pending {
                open_link(app.handle(), u);
            }
            Ok(())
        })
        .manage(Links::default())
        .build(tauri::generate_context!())
        .expect("error while building L-Brain")
        .run(|app, event| {
            // quitting: this app's hold on the shared local model goes (the last user stops it)
            if let RunEvent::Exit = event {
                kb_server::llm::quit();
                return;
            }
            // Clicking the Dock icon of a background-started app unhides and focuses the window.
            #[cfg(target_os = "macos")]
            if let RunEvent::Reopen { .. } = event {
                show_main(app);
                return;
            }
            #[cfg(any(target_os = "macos", target_os = "ios"))]
            if let RunEvent::Opened { urls } = event {
                for u in urls.into_iter().filter(|u| u.scheme() == "lore-kb") {
                    open_link(app, u);
                }
            }
            #[cfg(not(any(target_os = "macos", target_os = "ios")))]
            let _ = (app, event);
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn link_hash_and_plist() {
        let h = |s: &str| link_hash(&url::Url::parse(s).unwrap());
        assert_eq!(h("lore-kb://node/abc-1"), Some("#/node/abc-1".into()));
        assert_eq!(h("lore-kb://research/p_ab1"), Some("#/research/p_ab1".into()));
        assert_eq!(h("lore-kb://node/"), None);
        assert_eq!(h("lore-kb://pending/p01abc"), Some("#/pending/p01abc".into()));
        assert_eq!(h("lore-kb://other/x"), None);
        let plist = include_str!("../Info.plist");
        assert!(plist.contains("CFBundleURLTypes") && plist.contains("<string>lore-kb</string>"));
    }

    #[test]
    fn background_cli_flag_is_detected() {
        assert!(is_background(["knowledgebase", "--background"]));
        assert!(is_background(["knowledgebase", "--foo", "--background"]));
        assert!(!is_background(["knowledgebase"]));
        assert!(!is_background(["--background"]));
    }
}
