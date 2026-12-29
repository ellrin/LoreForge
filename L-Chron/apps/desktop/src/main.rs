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

/// `lore-ch://project/<id>` or `lore-ch://project/<id>/<view>` → `?p=<id>&view=<view>`.
fn link_query(u: &url::Url) -> Option<String> {
    let host = u.host_str()?;
    let segs: Vec<&str> = u.path().trim_matches('/').split('/').filter(|s| !s.is_empty()).collect();
    // `lore-ch://research/new?about=<text>` → a draft from what he wrote to L-Echo; `research/<id>` → that one
    if let ("research", Some(id)) = (host, segs.first()) {
        if !id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            return None;
        }
        let about = u.query_pairs().find(|(k, _)| k == "about").map(|(_, v)| v.into_owned()).filter(|v| *id == "new" && !v.trim().is_empty());
        let mut q = url::form_urlencoded::Serializer::new(String::new());
        q.append_pair("research", id);
        if let Some(a) = about {
            q.append_pair("about", &a);
        }
        return Some(format!("?{}", q.finish()));
    }
    if host != "project" || segs.is_empty() {
        return None;
    }
    let pid = segs[0];
    if !pid.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
        return None;
    }
    let view = segs.get(1).copied().filter(|v| matches!(*v, "dashboard" | "timeline" | "milestones" | "feed" | "sources" | "settings"));
    Some(match view {
        Some(v) => format!("?p={pid}&view={v}"),
        None => format!("?p={pid}"),
    })
}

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
    if let Some(q) = link_query(&u) {
        if let Ok(target) = url::Url::parse(&format!("http://{addr}/{q}")) {
            if let Some(w) = app.get_webview_window("main") {
                let _ = w.navigate(target);
            }
        }
    }
    show_main(app);
}

// A local build may come from a disposable worktree. In that case the
// builder can name the permanent checkout. Home::discover still gives runtime
// LOREFORGE_HOME and LOREFORGE_PRIVATE priority; the bundle contains no data.
fn repo_app_dir() -> PathBuf {
    app_dir(option_env!("LOREFORGE_BUILD_HOME"))
}

fn app_dir(build_home: Option<&str>) -> PathBuf {
    let p = match build_home.filter(|s| !s.is_empty()) {
        Some(root) => PathBuf::from(root).join("L-Chron"),
        None => PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."),
    };
    p.canonicalize().unwrap_or(p)
}

fn main() {
    tauri::Builder::default()
        .setup(|app| {
            let repo_app = repo_app_dir();
            let web = app
                .path()
                .resource_dir()
                .ok()
                .map(|d| d.join("web"))
                .filter(|w| w.join("index.html").exists())
                .unwrap_or_else(|| repo_app.join("web"));

            let home = lore_home::Home::discover(&repo_app);
            let data = match std::env::var_os("LORECHRON_DATA").filter(|v| !v.is_empty()) {
                Some(d) => PathBuf::from(d),
                None => match home.seed_app("LoreChron") {
                    Ok(Some(d)) => d,
                    Ok(None) => repo_app.join("../private/LoreChron"),
                    Err(e) => {
                        eprintln!("L-Chron: private/LoreChron: {e}");
                        repo_app.join("../private/LoreChron")
                    }
                },
            };
            let cache = dirs::data_dir().unwrap_or_else(std::env::temp_dir).join("LoreChron");
            let shared = ch_server::state(Some(home), data, cache, web);

            let dlg = app.handle().clone();
            let _ = ch_server::PICK_DIALOG.set(std::sync::Arc::new(move |kind: &str| {
                use tauri_plugin_dialog::DialogExt;
                let d = dlg.dialog().file();
                let picked: Vec<tauri_plugin_dialog::FilePath> = match kind {
                    "folder" => d.blocking_pick_folders().unwrap_or_default(),
                    _ => d.blocking_pick_files().unwrap_or_default(),
                };
                picked.into_iter().filter_map(|p| p.into_path().ok()).collect()
            }));

            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
                rt.block_on(async move {
                    match ch_server::bind(shared, 0).await {
                        Ok((addr, serve)) => {
                            let _ = tx.send(Ok(addr));
                            if let Err(e) = serve.await {
                                eprintln!("L-Chron server stopped: {e}");
                            }
                        }
                        Err(e) => {
                            let _ = tx.send(Err(e));
                        }
                    }
                });
            });
            let addr = rx.recv()??;

            let background = is_background(std::env::args());
            let url = url::Url::parse(&format!("http://{addr}/"))?;
            WebviewWindowBuilder::new(app, "main", WebviewUrl::External(url))
                .title("L-Chron")
                .inner_size(1400.0, 900.0)
                .min_inner_size(920.0, 620.0)
                .visible(!background)
                .build()?;

            *app.state::<Links>().addr.lock().unwrap() = Some(addr);
            let pending: Vec<url::Url> = std::mem::take(&mut *app.state::<Links>().pending.lock().unwrap());
            for u in pending {
                open_link(app.handle(), u);
            }
            Ok(())
        })
        .plugin(tauri_plugin_dialog::init())
        .manage(Links::default())
        .build(tauri::generate_context!())
        .expect("error while building L-Chron")
        .run(|app, event| match event {
            RunEvent::Exit => ch_server::llm::Models::quit(),
            #[cfg(target_os = "macos")]
            RunEvent::Reopen { .. } => show_main(app),
            #[cfg(any(target_os = "macos", target_os = "ios"))]
            RunEvent::Opened { urls } => {
                for u in urls.into_iter().filter(|u| u.scheme() == "lore-ch") {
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
    fn app_dir_uses_build_checkout_only_when_requested() {
        assert_eq!(app_dir(None), app_dir(Some("")));
        assert!(app_dir(None).join("web/index.html").is_file());
        let local = std::env::temp_dir().join("chron-checkout");
        assert_eq!(app_dir(local.to_str()), local.join("L-Chron"));
    }

    #[test]
    fn background_flag_detected_in_cli_args() {
        assert!(!is_background(["lorechron"]));
        assert!(!is_background(["--background"]));
        assert!(is_background(["lorechron", "--background"]));
        assert!(is_background(["lorechron", "--other", "--background"]));
        assert!(!is_background(["lorechron", "--background=false"]));
    }

    #[test]
    fn project_links_retain_view_and_reject_traversal() {
        let parse = |s| link_query(&url::Url::parse(s).unwrap());
        assert_eq!(parse("lore-ch://project/p_test/timeline").as_deref(), Some("?p=p_test&view=timeline"));
        assert_eq!(parse("lore-ch://project/p_test/invalid").as_deref(), Some("?p=p_test"));
        assert!(parse("lore-ch://project/a%2fb").is_none());
        assert_eq!(parse("lore-ch://research/p_ab1").as_deref(), Some("?research=p_ab1"));
        assert_eq!(parse("lore-ch://research/new?about=a%20%26%20b").as_deref(), Some("?research=new&about=a+%26+b"));
    }
}
