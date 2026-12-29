#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Mutex;

use crs_server::{AppState, build_router_with_assets};
use tauri::{AppHandle, Manager, RunEvent, WebviewUrl, WebviewWindowBuilder};

#[derive(Default)]
struct Links {
    addr: Mutex<Option<SocketAddr>>,
    pending: Mutex<Vec<url::Url>>,
}

fn repo_app_dir() -> PathBuf {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    p.canonicalize().unwrap_or(p)
}

/// `lore-crs://district/<id>` → the course; `…/review` → its review; `…/paper/<id>` → that new paper; `lore-crs://lecture/<id>` → that
/// lesson; `lore-crs://research/<id>` → a course for that research; anything else → the academy.
fn page_of(u: &url::Url) -> String {
    let safe = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    let path: Vec<&str> = u.path().trim_matches('/').split('/').collect();
    match (u.host_str().unwrap_or_default(), path.as_slice()) {
        ("district", [id]) if safe(id) => format!("?district={id}"),
        ("district", [id, "review" | "alert", ..]) if safe(id) => format!("?district={id}&go=review"),
        ("district", [id, _, step, ..]) if safe(id) && safe(step) => format!("?district={id}&step={step}"),
        ("lecture", [id]) if safe(id) => format!("?lecture={id}"),
        ("research", [id]) if safe(id) => format!("?research={id}"),
        _ => String::new(),
    }
}

fn is_background_args<I, S>(args: I) -> bool
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    args.into_iter().any(|a| a.as_ref() == "--background")
}

/// Started by another Lore app that only needs this server (`open -g -a … --args --background`):
/// the window stays hidden until a `lore-crs://` link arrives or the Dock icon is clicked.
fn started_behind() -> bool {
    is_background_args(std::env::args().skip(1))
}

fn show_main_window(app: &AppHandle) {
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
    let query = page_of(&u);
    let Ok(target) = url::Url::parse(&format!("http://{addr}/{query}")) else {
        return;
    };
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.navigate(target);
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

fn main() {
    tauri::Builder::default()
        .manage(Links::default())
        .setup(|app| {
            let repo_app = repo_app_dir();
            let res_dir = app.path().resource_dir().ok();

            let web_dir = res_dir
                .as_ref()
                .map(|d| d.join("web"))
                .filter(|p| p.join("index.html").exists())
                .unwrap_or_else(|| repo_app.join("web/dist"));

            let art_dir = res_dir
                .as_ref()
                .map(|d| d.join("art-assets"))
                .filter(|p| p.is_dir())
                .unwrap_or_else(|| repo_app.join("docs/art/assets"));

            let packs_dir = res_dir
                .as_ref()
                .map(|d| d.join("packs"))
                .filter(|p| p.is_dir())
                .unwrap_or_else(|| repo_app.join("packs"));

            let home = lore_home::Home::discover(&repo_app);
            let store_dir = match std::env::var_os("LORECOURSE_DATA").filter(|v| !v.is_empty()) {
                Some(d) => PathBuf::from(d),
                None => home
                    .seed_app("LoreCourse")
                    .ok()
                    .flatten()
                    .or_else(|| home.app_dir("LoreCourse"))
                    .unwrap_or_else(|| dirs::data_dir().unwrap_or_else(std::env::temp_dir).join("LoreCourse")),
            };
            let packs_dir = crs_server::packs_dir(&store_dir, packs_dir);
            let member_id = home
                .prefs()
                .profile
                .id
                .filter(|s| !s.trim().is_empty())
                .unwrap_or_else(|| "ellrin".into());
            let log_dir = dirs::cache_dir()
                .unwrap_or_else(std::env::temp_dir)
                .join("LoreForge/course/logs");

            let state = AppState::new(store_dir, packs_dir, log_dir, member_id, false).with_home(home);
            let background = state.clone();
            let router = build_router_with_assets(state, Some(web_dir), Some(art_dir));

            let (tx, rx) = std::sync::mpsc::channel();
            std::thread::spawn(move || {
                let rt = tokio::runtime::Runtime::new().expect("tokio runtime");
                rt.block_on(async move {
                    let listener = match tokio::net::TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 7910))).await {
                        Ok(l) => l,
                        Err(_) => match tokio::net::TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], 0))).await {
                            Ok(l) => l,
                            Err(e) => {
                                let _ = tx.send(Err(e.to_string()));
                                return;
                            }
                        },
                    };
                    let addr = match listener.local_addr() {
                        Ok(a) => a,
                        Err(e) => {
                            let _ = tx.send(Err(e.to_string()));
                            return;
                        }
                    };
                    lore_home::ports::register("crs", addr.port());
                    crs_server::start_background(&background);
                    let _ = tx.send(Ok(addr));
                    if let Err(e) = axum::serve(listener, router).await {
                        eprintln!("L-Course server stopped: {e}");
                    }
                });
            });

            let addr = rx
                .recv()
                .map_err(|e| format!("server init channel failed: {e}"))?
                .map_err(|e| format!("server bind failed: {e}"))?;

            let boot_ts = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_secs())
                .unwrap_or(0);
            let url = url::Url::parse(&format!("http://{addr}/?v={boot_ts}"))?;
            WebviewWindowBuilder::new(app, "main", WebviewUrl::External(url))
                .title("L-Course")
                .inner_size(1440.0, 900.0)
                .min_inner_size(1024.0, 680.0)
                .transparent(false)
                .visible(!started_behind())
                .build()?;

            *app.state::<Links>().addr.lock().unwrap() = Some(addr);
            let pending: Vec<url::Url> = std::mem::take(&mut *app.state::<Links>().pending.lock().unwrap());
            for u in pending {
                open_link(app.handle(), u);
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("error building L-Course desktop app")
        .run(|app, event| {
            #[cfg(target_os = "macos")]
            match event {
                RunEvent::Opened { urls } => {
                    for u in urls.into_iter().filter(|u| u.scheme() == "lore-crs") {
                        open_link(app, u);
                    }
                }
                RunEvent::Reopen { has_visible_windows, .. } => {
                    if !has_visible_windows {
                        show_main_window(app);
                    } else if let Some(w) = app.get_webview_window("main") {
                        let _ = w.set_focus();
                    }
                }
                _ => {}
            }
            #[cfg(not(target_os = "macos"))]
            let _ = (app, event);
        });
}

#[cfg(test)]
mod tests {
    use super::{is_background_args, page_of};

    #[test]
    fn background_flag_is_detected() {
        assert!(is_background_args(["--background"]));
        assert!(is_background_args(["--other", "--background"]));
        assert!(!is_background_args(["--other"]));
        assert!(!is_background_args(Vec::<&str>::new()));
    }

    #[test]
    fn links_open_the_right_page() {
        let p = |s: &str| page_of(&url::Url::parse(s).unwrap());
        assert_eq!(p("lore-crs://hub"), "");
        assert_eq!(p("lore-crs://research/p_ab1"), "?research=p_ab1");
        assert_eq!(p("lore-crs://district/k8s-campaign"), "?district=k8s-campaign");
        assert_eq!(p("lore-crs://district/k8s-campaign/review"), "?district=k8s-campaign&go=review");
        assert_eq!(p("lore-crs://district/k8s-campaign/stage/k8s-07"), "?district=k8s-campaign&step=k8s-07");
        assert_eq!(p("lore-crs://lecture/doc-k8s-01"), "?lecture=doc-k8s-01");
        assert_eq!(p("lore-crs://district/a%26b"), "");
    }
}
