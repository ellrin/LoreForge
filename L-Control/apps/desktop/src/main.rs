#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Mutex;

use tauri::{AppHandle, Manager, RunEvent, WebviewUrl, WebviewWindowBuilder};

#[derive(Default)]
struct Links {
    addr: Mutex<Option<SocketAddr>>,
    pending: Mutex<Vec<url::Url>>,
}

/// Whether the app was launched with `--background` (no visible window until reopened or linked).
fn is_background<I, S>(args: I) -> bool
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    args.into_iter().skip(1).any(|a| a.as_ref() == "--background")
}

/// Map a `lore-ct://` deep link to an in-app hash fragment (`#apps`, `#apps/<id>`, `#ai`, `#backup`, `#look`).
/// Returns `None` for bare `lore-ct://` (focus only, keeping the current tab) or unknown/unsafe paths.
fn link_fragment(u: &url::Url) -> Option<String> {
    if u.scheme() != "lore-ct" {
        return None;
    }
    let host = u.host_str().unwrap_or("");
    let segs: Vec<&str> = u.path().trim_matches('/').split('/').filter(|s| !s.is_empty()).collect();
    let (tab, rest) = if !host.is_empty() {
        (host, segs.as_slice())
    } else if let Some((first, tail)) = segs.split_first() {
        (*first, tail)
    } else {
        return None;
    };
    match tab {
        "apps" | "app" => match rest {
            [] => Some("#apps".into()),
            [id] if ct_server::steps::APPS.iter().any(|a| a.id == *id) => Some(format!("#apps/{id}")),
            _ => None,
        },
        "ai" | "backup" | "look" if rest.is_empty() => Some(format!("#{tab}")),
        _ => None,
    }
}

fn show_main(app: &AppHandle) {
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

fn open_link(app: &AppHandle, u: url::Url) {
    if u.scheme() != "lore-ct" {
        return;
    }
    let st = app.state::<Links>();
    let Some(addr) = *st.addr.lock().unwrap() else {
        st.pending.lock().unwrap().push(u);
        return;
    };
    if let Some(frag) = link_fragment(&u)
        && let Ok(target) = url::Url::parse(&format!("http://{addr}/{frag}"))
        && let Some(w) = app.get_webview_window("main")
    {
        let _ = w.navigate(target);
    }
    show_main(app);
}

fn main() {
    let background = is_background(std::env::args());
    tauri::Builder::default()
        .manage(Links::default())
        .setup(move |app| {
            let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
            let repo = repo.canonicalize().unwrap_or(repo);
            let web = app.path().resource_dir().ok().map(|d| d.join("web")).filter(|w| w.join("index.html").exists()).unwrap_or_else(|| repo.join("web"));
            let state = ct_server::app(lore_home::Home::discover(&repo), web);
            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
                rt.block_on(async move {
                    match ct_server::bind(state, 0).await {
                        Ok((addr, serve)) => {
                            let _ = tx.send(Ok(addr));
                            if let Err(e) = serve.await {
                                eprintln!("L-Control server stopped: {e}");
                            }
                        }
                        Err(e) => {
                            let _ = tx.send(Err(e));
                        }
                    }
                });
            });
            let addr = rx.recv()??;
            WebviewWindowBuilder::new(app, "main", WebviewUrl::External(url::Url::parse(&format!("http://{addr}/"))?))
                .title("L-Control")
                .inner_size(1280.0, 820.0)
                .min_inner_size(760.0, 560.0)
                .visible(!background)
                .build()?;

            *app.state::<Links>().addr.lock().unwrap() = Some(addr);
            let pending: Vec<url::Url> = std::mem::take(&mut *app.state::<Links>().pending.lock().unwrap());
            for u in pending {
                open_link(app.handle(), u);
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error while building L-Control")
        .run(|app, event| match event {
            #[cfg(target_os = "macos")]
            RunEvent::Reopen { .. } => show_main(app),
            #[cfg(any(target_os = "macos", target_os = "ios"))]
            RunEvent::Opened { urls } => {
                for u in urls.into_iter().filter(|u| u.scheme() == "lore-ct") {
                    open_link(app, u);
                }
            }
            _ => {
                let _ = app;
            }
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn background_flag_detected_in_cli_args() {
        assert!(!is_background(["lorecontrol"]));
        assert!(!is_background(["--background"]));
        assert!(is_background(["lorecontrol", "--background"]));
        assert!(is_background(["lorecontrol", "--other", "--background"]));
        assert!(!is_background(["lorecontrol", "--background=false"]));
    }

    #[test]
    fn deep_links_route_to_valid_tabs_and_apps_only() {
        let parse = |s: &str| link_fragment(&url::Url::parse(s).unwrap());
        assert_eq!(parse("lore-ct://"), None);
        assert_eq!(parse("lore-ct://apps").as_deref(), Some("#apps"));
        assert_eq!(parse("lore-ct://apps/pc").as_deref(), Some("#apps/pc"));
        assert_eq!(parse("lore-ct://app/le").as_deref(), Some("#apps/le"));
        assert_eq!(parse("lore-ct://ai").as_deref(), Some("#ai"));
        assert_eq!(parse("lore-ct://backup").as_deref(), Some("#backup"));
        assert_eq!(parse("lore-ct://look").as_deref(), Some("#look"));
        assert_eq!(parse("lore-ct:///backup").as_deref(), Some("#backup"));
        assert_eq!(parse("lore-ct:///apps/crs").as_deref(), Some("#apps/crs"));
        // Unknown apps, extra segments, traversal, and other schemes are rejected.
        assert_eq!(parse("lore-ct://apps/nope"), None);
        assert_eq!(parse("lore-ct://apps/a%2fb"), None);
        assert_eq!(parse("lore-ct://apps/pc/extra"), None);
        assert_eq!(parse("lore-ct://backup/extra"), None);
        assert_eq!(parse("lore-ct://unknown"), None);
        assert_eq!(parse("https://example.com/backup"), None);
    }
}
