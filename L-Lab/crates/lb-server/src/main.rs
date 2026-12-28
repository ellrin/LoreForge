//! Browser mode CLI for L-Lab:
//!   `cargo run --offline -p lb-server`                    -> http://127.0.0.1:7920
//!   `cargo run --offline -p lb-server -- --mock --port 7920` -> synthetic demo mode

use std::path::{Path, PathBuf};

#[tokio::main]
async fn main() {
    let mut mock = false;
    let mut port = lb_server::DEFAULT_PORT;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--mock" | "--demo" => mock = true,
            "--port" => {
                if let Some(p) = args.next().and_then(|v| v.parse::<u16>().ok()) {
                    port = p;
                }
            }
            _ => {}
        }
    }

    let app_dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap_or_else(|_| PathBuf::from("."));
    let web = app_dir.join("web");
    let home = lore_home::Home::discover(&app_dir);

    let shared = if mock {
        let tmp = std::env::temp_dir().join(format!("lorelab-mock-{}", std::process::id()));
        lb_server::mock_state(
            Some(home),
            tmp.join("private"),
            tmp.join("local"),
            web,
            None,
        )
        .expect("init mock state")
    } else {
        let data = match std::env::var_os("LORELAB_DATA").filter(|v| !v.is_empty()) {
            Some(d) => PathBuf::from(d),
            None => match home.seed_app("LoreLab") {
                Ok(Some(d)) => d,
                _ => app_dir.join("../private/LoreLab"),
            },
        };
        let local = dirs::data_dir()
            .unwrap_or_else(std::env::temp_dir)
            .join("LoreLab");
        lb_server::live_state(Some(home), data, local, web).expect("init live state")
    };

    let (addr, serve) = lb_server::bind(shared, port)
        .await
        .expect("bind lb-server");
    eprintln!(
        "L-Lab 伺服器啟動於 http://{addr} ({})",
        if mock { "合成模擬模式" } else { "本機正式模式" }
    );
    if let Err(e) = serve.await {
        eprintln!("L-Lab 伺服器停止：{e}");
    }
    lb_server::quit();
}
