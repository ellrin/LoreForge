//! 自動更新 and 有新版: the once-a-day look for a newer CLI, shared by every running app
//! (`lore_llm::cli_updates`), and the update of the CLIs whose switch is on.

use crate::Engines;
use crate::connect::cli_version;
use lore_llm::cli_updates::{self as cu, CLIS, Known, Lock};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::time::Duration;

/// After the start the app is busy opening; then a look every half hour (the file says whether a day has passed).
const FIRST: Duration = Duration::from_secs(20);
const EVERY: Duration = Duration::from_secs(1800);

impl Engines {
    fn updates_file(&self) -> Option<PathBuf> {
        self.updates_dir.as_ref().map(|d| d.join(cu::FILE))
    }

    fn known(&self) -> Known {
        self.updates_file().map(|f| Known::load(&f)).unwrap_or_default()
    }

    fn keep(&self, change: impl FnOnce(&mut Known)) {
        let Some(f) = self.updates_file() else { return };
        let mut k = Known::load(&f);
        change(&mut k);
        if let Err(e) = k.save(&f) {
            eprintln!("lore-engines: {}: {e}", cu::FILE);
        }
    }

    /// The `updates` part of the GET body, one entry per known CLI.
    pub(crate) fn updates_state(&self) -> Value {
        let (known, on) = (self.known(), self.home.engine_settings().updates);
        let of = |cli: &str| {
            let o = known.clis.get(cli).cloned().unwrap_or_default();
            json!({
                "version": o.version, "latest": o.latest, "newer": o.newer(), "auto": on.contains(cli),
                "tell": o.tell.then(|| json!({ "before": o.before, "after": o.after, "error": o.error })),
            })
        };
        CLIS.iter().map(|c| (c.to_string(), of(c))).collect::<serde_json::Map<_, _>>().into()
    }

    /// One app told the author; the others stay silent.
    pub(crate) fn update_told(&self, cli: &str) {
        self.keep(|k| {
            if let Some(o) = k.clis.get_mut(cli) {
                o.tell = false;
            }
        });
    }

    pub(crate) fn note_version(&self, cli: &str, version: &str) {
        self.keep(|k| k.clis.entry(cli.into()).or_default().version = version.into());
    }

    pub(crate) fn watch_updates(&self) {
        if !self.install_routing || self.updates_dir.is_none() || tokio::runtime::Handle::try_current().is_err() {
            return;
        }
        let me = self.clone();
        tokio::spawn(async move {
            tokio::time::sleep(FIRST).await;
            loop {
                me.look_for_updates().await;
                tokio::time::sleep(EVERY).await;
            }
        });
    }

    /// Once a day: which CLIs have a newer version. Each time: update the ones that may update
    /// themselves, when no app has used them for a while.
    pub async fn look_for_updates(&self) {
        let Some(dir) = self.updates_dir.clone() else { return };
        let Some(_lock) = Lock::take(&dir) else { return };
        let now = lore_llm::agy::now();
        if now.saturating_sub(self.known().checked) >= cu::MAX_AGE {
            let mut found = Vec::new();
            for cli in CLIS {
                let Some(bin) = self.cli_bin(cli) else { continue };
                let latest = match cu::package(cli) {
                    Some(p) => self.registry.latest(p).await,
                    None => Ok(String::new()),
                };
                found.push((cli, cli_version(&bin).await, latest));
            }
            // offline: nothing was learnt, the next look tries again
            if found.iter().any(|(c, _, l)| cu::package(c).is_some() && l.is_err()) {
                return;
            }
            self.keep(|k| {
                k.checked = now;
                for (cli, version, latest) in found {
                    let o = k.clis.entry(cli.into()).or_default();
                    o.version = version;
                    o.latest = latest.unwrap_or_default();
                }
            });
        }
        let on = self.home.engine_settings().updates;
        for cli in CLIS.iter().filter(|c| on.contains(**c)) {
            let o = self.known().clis.get(*cli).cloned().unwrap_or_default();
            // a CLI that publishes no version just runs its own update; a failed one waits a day too
            let due = (o.newer() || cu::package(cli).is_none()) && now.saturating_sub(o.ran) >= cu::MAX_AGE;
            if !due || self.cli_bin(cli).is_none() || !cu::quiet(&dir, cli) {
                continue;
            }
            let r = self.update_cli(&json!({ "engine": cli })).await;
            self.keep(|k| {
                let e = k.clis.entry(cli.to_string()).or_default();
                e.ran = now;
                e.error = r.as_ref().err().map(|x| x.error.clone());
                if let Ok(v) = &r {
                    (e.before, e.after) = (v["before"].as_str().unwrap_or("").into(), v["after"].as_str().unwrap_or("").into());
                }
                e.tell = e.error.is_some() || e.before != e.after;
            });
        }
    }
}
