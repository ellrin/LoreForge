//! Browser mode: `cargo run --offline -p ct-server` → http://127.0.0.1:7950 (`--port N`).

use std::path::Path;

#[tokio::main]
async fn main() {
    let mut args = std::env::args().skip(1);
    let mut port = ct_server::DEFAULT_PORT;
    while let Some(a) = args.next() {
        if a == "--port" {
            port = args.next().and_then(|p| p.parse().ok()).unwrap_or(port);
        }
    }
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").canonicalize().expect("the app folder");
    let app = ct_server::app(lore_home::Home::discover(&dir), dir.join("web"));
    let (addr, serve) = ct_server::bind(app, port).await.expect("bind ct-server");
    eprintln!("L-Control：http://{addr}");
    serve.await.expect("serve");
}
