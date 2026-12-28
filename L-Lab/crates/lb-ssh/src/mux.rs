//! One SSH connection per host, shared by every command, terminal and `git fetch`. A connection for each
//! command had a real server refuse this Mac after a minute: opening a study alone asks a dozen things.

use std::collections::HashMap;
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

/// The options that share the connection; empty when there is no safe folder for the socket.
pub fn args() -> Vec<String> {
    let Some(dir) = folder() else { return vec![] };
    ["ControlMaster=auto".to_string(), format!("ControlPath={}/%C", dir.display()), "ControlPersist=600".into(), "ServerAliveInterval=15".into(), "ServerAliveCountMax=3".into()]
        .into_iter()
        .flat_map(|o| ["-o".to_string(), o])
        .collect()
}

pub struct HostGate {
    /// The last refusal. Held while connecting, so that ten commands at the start make one connection.
    refused: Gate<Option<(Instant, String)>>,
    slots: Semaphore,
}

fn gate(key: String) -> Arc<HostGate> {
    static ALL: OnceLock<Mutex<HashMap<String, Arc<HostGate>>>> = OnceLock::new();
    let mut all = ALL.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    all.entry(key).or_insert_with(|| Arc::new(HostGate { refused: Gate::new(None), slots: Semaphore::new(AT_ONCE) })).clone()
}

pub fn for_host(ssh_args: &[String]) -> Arc<HostGate> {
    gate(ssh_args.join("\0"))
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
    /// A place on the host's connection, made first when there is none. `Err` = what ssh said.
    pub async fn enter(&self, ssh_args: &[String]) -> Result<SemaphorePermit<'_>, String> {
        {
            let mut refused = self.refused.lock().await;
            if let Some((at, why)) = refused.as_ref()
                && at.elapsed() < REST
            {
                return Err(why.clone());
            }
            // asks the socket on this Mac, not the host
            if ssh(&["-O", "check"], ssh_args, &[]).await.is_err() {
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

    #[test]
    fn the_socket_is_short_and_this_users_only() {
        use std::os::unix::fs::PermissionsExt;
        let a = args();
        let path = a.iter().find_map(|x| x.strip_prefix("ControlPath=")).unwrap();
        // %C is 40 characters, and ssh adds 17 while it makes the socket
        assert!(path.len() - 2 + 40 + 17 < 104, "{path}");
        let dir = std::path::Path::new(path).parent().unwrap();
        assert_eq!(std::fs::metadata(dir).unwrap().permissions().mode() & 0o777, 0o700);
    }

    #[tokio::test]
    async fn a_refusal_is_remembered_and_not_tried_again_at_once() {
        // nothing listens on port 1 of this Mac
        let a: Vec<String> = ["-o", "BatchMode=yes", "-o", "ConnectTimeout=2", "-p", "1", "127.0.0.1"].map(String::from).into();
        let g = for_host(&a);
        let first = g.enter(&a).await.err().unwrap();
        let t = Instant::now();
        let all = futures_util::future::join_all((0..8).map(|_| g.enter(&a))).await;
        assert!(all.into_iter().all(|r| r.err().as_ref() == Some(&first)), "{first}");
        assert!(t.elapsed() < Duration::from_millis(20), "eight more asks and no connection: {:?}", t.elapsed());
        assert!(Arc::ptr_eq(&g, &for_host(&a)));
    }
}
