//! One SSH connection per host, shared by every command, terminal and `git fetch`. A connection for each
//! command had a real server refuse this Mac after a minute: opening a study alone asks a dozen things.

use lb_core::types::HostConfig;
use sha2::{Digest, Sha256};
use std::collections::{HashMap, VecDeque};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};
use tokio::process::Command;
use tokio::sync::{Mutex as Gate, Semaphore, SemaphorePermit};

/// After a refusal nobody knocks again for this long: a guard on the host counts every try.
const REST: Duration = Duration::from_secs(20);
/// At once on one connection; `sshd` takes 10, and open terminals count.
const AT_ONCE: usize = 4;
/// New connections to one host in any minute, whatever asks for them: the last stop when some other part is
/// wrong. Dozens in a minute look like an attack, and a school's firewall shut the author out for hours.
const MOST: usize = 3;
const MINUTE: Duration = Duration::from_secs(60);

/// The folder of the sockets: short, because a socket's path may have 104 characters, and this user's only,
/// because whoever can open a socket has the host.
#[cfg(unix)]
fn folder() -> Option<PathBuf> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt};
    let own = std::fs::metadata(dirs::home_dir()?).ok()?.uid();
    let dir = PathBuf::from(format!("/tmp/lorelab-ssh-{own}"));
    let _ = std::fs::DirBuilder::new().mode(0o700).create(&dir);
    let m = std::fs::symlink_metadata(&dir).ok()?;
    (m.is_dir() && m.uid() == own && m.permissions().mode() & 0o077 == 0).then_some(dir)
}

#[cfg(not(unix))]
fn folder() -> Option<PathBuf> {
    None
}

fn key(host: &HostConfig) -> String {
    let all = [host.user.trim(), host.address.trim(), &host.port.to_string(), host.jump_host.trim(), host.ssh_key_path.trim()].join("\0");
    hex::encode(&Sha256::digest(all)[..10])
}

fn options(all: &[&str]) -> Vec<String> {
    all.iter().flat_map(|o| ["-o".to_string(), o.to_string()]).collect()
}

/// The options that open the connection the others share; empty when there is no safe folder for the socket.
pub fn open_args(host: &HostConfig) -> Vec<String> {
    let Some(dir) = folder() else { return vec![] };
    options(&["ControlMaster=auto", &format!("ControlPath={}/{}", dir.display(), key(host)), "ControlPersist=600", "ServerAliveInterval=15", "ServerAliveCountMax=3"])
}

/// The options that use it and can never open one: ssh would connect by itself when the socket is gone or full.
pub fn use_args(host: &HostConfig) -> Option<Vec<String>> {
    folder().map(|dir| options(&["BatchMode=yes", "ControlMaster=no", &format!("ControlPath={}/{}", dir.display(), key(host)), "ProxyCommand=false"]))
}

pub struct HostGate {
    /// The last refusal. Held while connecting, so that ten commands at the start make one connection.
    refused: Gate<Option<(Instant, String)>>,
    slots: Semaphore,
    /// When the connections of the last minute were opened.
    opened: Mutex<VecDeque<Instant>>,
}

fn gate(key: String) -> Arc<HostGate> {
    static ALL: OnceLock<Mutex<HashMap<String, Arc<HostGate>>>> = OnceLock::new();
    let mut all = ALL.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    all.entry(key).or_insert_with(|| Arc::new(HostGate { refused: Gate::new(None), slots: Semaphore::new(AT_ONCE), opened: Mutex::default() })).clone()
}

pub fn for_host(host: &HostConfig) -> Arc<HostGate> {
    gate(key(host))
}

async fn ssh(before: &[&str], args: &[String], after: &[&str]) -> Result<(), String> {
    let mut c = Command::new("ssh");
    c.args(before).args(args).args(after).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).kill_on_drop(true);
    match tokio::time::timeout(Duration::from_secs(12), c.output()).await {
        Err(_) => Err("連線逾時".into()),
        Ok(Err(e)) => Err(format!("無法執行 ssh：{e}")),
        Ok(Ok(o)) if o.status.success() => Ok(()),
        Ok(Ok(o)) => Err(String::from_utf8_lossy(&o.stderr).trim().to_string()),
    }
}

impl HostGate {
    /// Ask before every new connection. `Err` = this host has had its share for now.
    pub fn count(&self) -> Result<(), String> {
        let mut opened = self.opened.lock().unwrap_or_else(|e| e.into_inner());
        while opened.front().is_some_and(|t| t.elapsed() >= MINUTE) {
            opened.pop_front();
        }
        if let Some(first) = opened.front().filter(|_| opened.len() >= MOST) {
            return Err(format!("一分鐘內已經連了 {MOST} 次，為了不被主機當成攻擊，請等 {} 秒", (MINUTE - first.elapsed()).as_secs() + 1));
        }
        opened.push_back(Instant::now());
        Ok(())
    }

    /// Whether the shared connection is up; asks the socket on this Mac, not the host.
    pub async fn is_open(&self, host: &HostConfig) -> bool {
        match use_args(host) {
            Some(a) => ssh(&["-O", "check"], &a, &[host.address.trim()]).await.is_ok(),
            None => false,
        }
    }

    /// A place on the host's connection, made first when there is none. `Err` = what ssh said.
    pub async fn enter(&self, host: &HostConfig, ssh_args: &[String]) -> Result<SemaphorePermit<'_>, String> {
        {
            let mut refused = self.refused.lock().await;
            if let Some((at, why)) = refused.as_ref()
                && at.elapsed() < REST
            {
                return Err(why.clone());
            }
            if use_args(host).is_none() {
                // nothing to share: the command itself connects
                self.count()?;
            } else if !self.is_open(host).await {
                self.count()?;
                let made = ssh(&[], ssh_args, &["true"]).await;
                *refused = made.as_ref().err().map(|e| (Instant::now(), e.clone()));
                made?;
            }
        }
        self.slots.acquire().await.map_err(|e| e.to_string())
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    fn host(port: u16) -> HostConfig {
        let mut h = lb_core::fake::sample_hosts()[1].clone();
        (h.address, h.user, h.port, h.jump_host, h.ssh_key_path) = ("127.0.0.1".into(), String::new(), port, String::new(), String::new());
        h
    }

    #[test]
    fn the_socket_is_short_and_this_users_only() {
        use std::os::unix::fs::PermissionsExt;
        let (a, b) = (open_args(&host(1)), use_args(&host(1)).unwrap());
        let of = |a: &[String]| a.iter().find_map(|x| x.strip_prefix("ControlPath=")).unwrap().to_string();
        let path = of(&a);
        assert!(path == of(&b) && path != of(&open_args(&host(2))));
        // ssh adds 17 characters while it makes the socket
        assert!(path.len() + 17 < 104, "{path}");
        let dir = std::path::Path::new(&path).parent().unwrap();
        assert_eq!(std::fs::metadata(dir).unwrap().permissions().mode() & 0o777, 0o700);
    }

    #[tokio::test]
    async fn a_refusal_is_remembered_and_not_tried_again_at_once() {
        // nothing listens on port 1 of this Mac
        let h = host(1);
        let mut a: Vec<String> = ["-o", "BatchMode=yes", "-p", "1"].map(String::from).into();
        a.extend(open_args(&h));
        a.push(h.address.clone());
        let g = for_host(&h);
        let first = g.enter(&h, &a).await.err().unwrap();
        let t = Instant::now();
        let all = futures_util::future::join_all((0..8).map(|_| g.enter(&h, &a))).await;
        assert!(all.into_iter().all(|r| r.err().as_ref() == Some(&first)), "{first}");
        assert!(t.elapsed() < Duration::from_millis(20), "eight more asks and no connection: {:?}", t.elapsed());
        assert_eq!(g.opened.lock().unwrap().len(), 1);
    }

    #[test]
    fn no_more_than_three_new_connections_a_minute() {
        let g = for_host(&host(3));
        assert!((0..MOST).all(|_| g.count().is_ok()));
        assert!(for_host(&host(3)).count().unwrap_err().contains("請等"));
        assert!(for_host(&host(4)).count().is_ok(), "each host by itself");
        g.opened.lock().unwrap()[0] -= MINUTE;
        assert!(g.count().is_ok() && g.count().is_err());
    }
}
