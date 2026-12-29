#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::net::SocketAddr;
use std::path::PathBuf;
use std::sync::Mutex;

use tauri::{
    AppHandle, DragDropEvent, Manager, RunEvent, WebviewUrl, WebviewWindowBuilder, WindowEvent,
};

#[derive(Default)]
struct Links {
    addr: Mutex<Option<SocketAddr>>,
    pending: Mutex<Vec<url::Url>>,
}

/// `lore-lb://study/<sid>` or `lore-lb://study/<sid>/exp/<eid>` -> `/?study=<sid>&exp=<eid>`;
/// `lore-lb://research/<pid>` -> `/?research=<pid>` (the experiments of that research).
fn link_query(u: &url::Url) -> Option<String> {
    let host = u.host_str()?;
    let segs: Vec<&str> = u
        .path()
        .trim_matches('/')
        .split('/')
        .filter(|s| !s.is_empty())
        .collect();
    if !matches!(host, "study" | "research") || segs.is_empty() {
        return None;
    }
    let sid = segs[0];
    if !sid
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return None;
    }
    if host == "research" {
        return Some(format!("?research={sid}"));
    }
    if segs.len() >= 3 && segs[1] == "exp" {
        let eid = segs[2];
        return Some(format!("?study={sid}&exp={eid}"));
    }
    Some(format!("?study={sid}"))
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
    let q = link_query(&u).unwrap_or_default();
    let Ok(target) = url::Url::parse(&format!("http://{addr}/{q}")) else {
        return;
    };
    if let Some(w) = app.get_webview_window("main") {
        let _ = w.navigate(target);
        let _ = w.show();
        let _ = w.unminimize();
        let _ = w.set_focus();
    }
}

fn repo_app_dir() -> PathBuf {
    let p = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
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
            let launch = lb_server::parse_launch_flags(
                std::env::args().skip(1),
                std::env::var("LORELAB_MOCK").ok().as_deref(),
            );
            let shared = if launch.mock {
                let tmp = std::env::temp_dir().join(format!("lorelab-mock-{}", std::process::id()));
                lb_server::mock_state(
                    Some(home),
                    tmp.join("private"),
                    tmp.join("local"),
                    web,
                    None,
                )?
            } else {
                let data = match std::env::var_os("LORELAB_DATA").filter(|v| !v.is_empty()) {
                    Some(d) => PathBuf::from(d),
                    None => match home.seed_app("LoreLab") {
                        Ok(Some(d)) => d,
                        _ => repo_app.join("../private/LoreLab"),
                    },
                };
                let local = dirs::data_dir()
                    .unwrap_or_else(std::env::temp_dir)
                    .join("LoreLab");
                lb_server::live_state(Some(home), data, local, web)?
            };

            let dlg = app.handle().clone();
            let _ = lb_server::PICK_LOCAL_DIALOG.set(std::sync::Arc::new(move |kind: &str| {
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
                    match lb_server::bind(shared, 0).await {
                        Ok((addr, serve)) => {
                            let _ = tx.send(Ok(addr));
                            if let Err(e) = serve.await {
                                eprintln!("L-Lab server stopped: {e}");
                            }
                        }
                        Err(e) => {
                            let _ = tx.send(Err(e));
                        }
                    }
                });
            });
            let addr = rx.recv()??;

            let url = url::Url::parse(&format!("http://{addr}/"))?;
            let window = WebviewWindowBuilder::new(app, "main", WebviewUrl::External(url))
                .title("L-Lab")
                .inner_size(1440.0, 900.0)
                .min_inner_size(920.0, 620.0)
                .visible(!launch.background)
                .build()?;

            // Forward native OS file drag-and-drop to the WebView as lightweight DOM CustomEvents
            // carrying exact filesystem paths (zero browser FileReader memory overhead).
            let drag_handle = app.handle().clone();
            window.on_window_event(move |event| {
                let WindowEvent::DragDrop(ev) = event else {
                    return;
                };
                let Some(w) = drag_handle.get_webview_window("main") else {
                    return;
                };
                let scale = w.scale_factor().unwrap_or(1.0).max(0.5);
                let script = match ev {
                    DragDropEvent::Enter { paths, position } => {
                        lb_server::uploads::drag_event_script(
                            "enter",
                            paths,
                            position.x / scale,
                            position.y / scale,
                        )
                    }
                    DragDropEvent::Over { position } => lb_server::uploads::drag_event_script(
                        "over",
                        &[],
                        position.x / scale,
                        position.y / scale,
                    ),
                    DragDropEvent::Leave => {
                        lb_server::uploads::drag_event_script("leave", &[], 0.0, 0.0)
                    }
                    DragDropEvent::Drop { paths, position } => {
                        lb_server::uploads::drag_event_script(
                            "drop",
                            paths,
                            position.x / scale,
                            position.y / scale,
                        )
                    }
                    _ => return,
                };
                let _ = w.eval(&script);
            });

            *app.state::<Links>().addr.lock().unwrap() = Some(addr);
            let pending: Vec<url::Url> =
                std::mem::take(&mut *app.state::<Links>().pending.lock().unwrap());
            for u in pending {
                open_link(app.handle(), u);
            }
            Ok(())
        })
        .plugin(tauri_plugin_dialog::init())
        .manage(Links::default())
        .build(tauri::generate_context!())
        .expect("error while building L-Lab")
        .run(|app, event| {
            // quitting: this app's hold on the shared local model goes (the last user stops it)
            if let RunEvent::Exit = event {
                lb_server::quit();
                return;
            }
            #[cfg(any(target_os = "macos", target_os = "ios"))]
            if let RunEvent::Opened { urls } = event {
                for u in urls.into_iter().filter(|u| u.scheme() == "lore-lb") {
                    open_link(app, u);
                }
                return;
            }
            #[cfg(target_os = "macos")]
            if let RunEvent::Reopen {
                has_visible_windows,
                ..
            } = event
            {
                if !has_visible_windows {
                    show_main_window(app);
                } else if let Some(w) = app.get_webview_window("main") {
                    let _ = w.set_focus();
                }
                return;
            }
            #[cfg(not(target_os = "macos"))]
            let _ = (app, event);
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn background_flag_and_link_query_work() {
        let flags = lb_server::parse_launch_flags(["--background"], None);
        assert!(flags.background);
        assert!(!flags.mock);

        let u = url::Url::parse("lore-lb://study/study_123").unwrap();
        assert_eq!(link_query(&u).as_deref(), Some("?study=study_123"));
    }
}
