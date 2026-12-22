//! The other Lore apps as L-Course sees them. Everything goes through their own contracts: L-Brain
//! by `lore-cards`, L-Chron by `lore-chron`'s store, L-Reader by its API and files, L-Paper by its
//! start panel. `Lore::none()` (tests, `--mock`) reaches nothing.

use std::path::PathBuf;
use std::time::Duration;

use lore_cards::Brain;
use lore_home::{Home, ports};
use lore_learn::reader::Reader;
use serde_json::Value;

pub struct Lore {
    pub home: Option<Home>,
    pub brain: Brain,
    /// L-Chron's data folder.
    pub chron: Option<PathBuf>,
    pub reader: Option<Reader>,
    /// Addresses pinned by tests, `app id → url`; else the running app's own port.
    pub pinned: Vec<(String, String)>,
    /// The real app: other Lore apps may be started when the author asks for something there.
    pub live: bool,
}

impl Lore {
    pub fn none() -> Lore {
        Lore { home: None, brain: Brain::none(), chron: None, reader: None, pinned: vec![], live: false }
    }

    pub fn system(home: Home) -> Lore {
        let chron = std::env::var_os("LORECHRON_DATA").filter(|v| !v.is_empty()).map(PathBuf::from).or_else(|| home.app_dir("LoreChron"));
        Lore { brain: Brain::system(&home), chron, reader: Reader::discover(&home), pinned: vec![], live: true, home: Some(home) }
    }

    /// Where an app answers now, or `None`. Never starts it.
    pub fn running(&self, app: &str) -> Option<String> {
        if let Some((_, url)) = self.pinned.iter().find(|(a, _)| a == app) {
            return Some(url.clone());
        }
        if !self.live {
            return None;
        }
        ports::live().get(app).map(|p| format!("http://127.0.0.1:{p}"))
    }

    /// Where an app answers, starting it when it is closed. Only for something the author just asked.
    pub async fn reach(&self, app: &'static str, fallback: Option<u16>) -> Result<String, String> {
        if let Some(url) = self.running(app) {
            return Ok(url);
        }
        if !self.live {
            return Err(format!("{} 沒有開", ports::app_name(app)));
        }
        tokio::task::spawn_blocking(move || ports::ensure(app, fallback))
            .await
            .map_err(|e| e.to_string())?
            .map(|p| format!("http://127.0.0.1:{p}"))
            .map_err(|e| format!("{e}。請打開 {} 再試一次", ports::app_name(app)))
    }
}

/// A client for this machine's other apps: no proxy, short waits.
pub fn local_http(secs: u64) -> reqwest::Client {
    reqwest::Client::builder().timeout(Duration::from_secs(secs)).no_proxy().build().unwrap_or_default()
}

/// The JSON of an answer from another Lore app, or its own message.
pub async fn json_of(res: Result<reqwest::Response, reqwest::Error>, app: &str) -> Result<Value, String> {
    let r = res.map_err(|_| format!("{app} 沒有回應"))?;
    let ok = r.status().is_success();
    let v: Value = r.json().await.unwrap_or(Value::Null);
    if ok { Ok(v) } else { Err(v["error"].as_str().map(|m| format!("{app}：{m}")).unwrap_or_else(|| format!("{app} 沒有接受"))) }
}
