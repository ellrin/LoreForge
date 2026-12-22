//! Zero-install local Mac + SSH/SFTP/tmux/rsync/key-wizard backend for L-Lab.
//!
//! Uses only standard OS tools (`ssh`, `ssh-keygen`, `rsync`, `git`, `tmux`,
//! `nvidia-smi`) with strict argv separation and timeouts. Never writes SSH keys
//! inside a git work tree, and never modifies dataset folders during verification.

use async_trait::async_trait;
use lb_core::jobs::{JobSpec, JobStatus};
use lb_core::traits::HostBackend;
use lb_core::types::*;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;
use tokio::process::Command;

const CMD_TIMEOUT: Duration = Duration::from_secs(12);
const SYNC_TIMEOUT: Duration = Duration::from_secs(600);

#[derive(Debug, Clone)]
pub struct SystemHostBackend {
    ssh_dir: PathBuf,
    /// Where jobs keep their files on a host (`lb_core::jobs`).
    jobs_dir: String,
    /// A tmux server of its own (`tmux -L`); `None` = the user's.
    tmux_socket: Option<String>,
}

impl Default for SystemHostBackend {
    fn default() -> Self {
        let ssh_dir = dirs::home_dir()
            .unwrap_or_else(|| PathBuf::from("/tmp"))
            .join(".ssh");
        Self::with_ssh_dir(ssh_dir)
    }
}

impl SystemHostBackend {
    pub fn with_ssh_dir(ssh_dir: PathBuf) -> Self {
        Self { ssh_dir, jobs_dir: "~/.lorelab/jobs".into(), tmux_socket: None }
    }
    /// Jobs in another folder and on a tmux server of their own (tests).
    pub fn with_jobs(mut self, dir: impl Into<String>, socket: &str) -> Self {
        (self.jobs_dir, self.tmux_socket) = (dir.into(), Some(socket.into()));
        self
    }

    fn expand_tilde(&self, p: &str) -> PathBuf {
        if let Some(rest) = p.strip_prefix("~/") {
            if let Some(home) = dirs::home_dir() {
                return home.join(rest);
            }
        } else if p == "~" {
            if let Some(home) = dirs::home_dir() {
                return home;
            }
        }
        PathBuf::from(p)
    }

    fn ssh_args(&self, host: &HostConfig) -> Vec<String> {
        let mut args = vec![
            "-o".into(),
            "BatchMode=yes".into(),
            "-o".into(),
            "ConnectTimeout=6".into(),
            "-o".into(),
            "StrictHostKeyChecking=accept-new".into(),
        ];
        if host.port != 0 && host.port != 22 {
            args.push("-p".into());
            args.push(host.port.to_string());
        }
        if !host.ssh_key_path.trim().is_empty() {
            let expanded = self.expand_tilde(host.ssh_key_path.trim());
            if expanded.exists() {
                args.push("-i".into());
                args.push(expanded.to_string_lossy().into_owned());
            }
        }
        if !host.jump_host.trim().is_empty() {
            args.push("-J".into());
            args.push(host.jump_host.trim().to_string());
        }
        let target = if host.user.trim().is_empty() {
            host.address.trim().to_string()
        } else {
            format!("{}@{}", host.user.trim(), host.address.trim())
        };
        args.push(target);
        args
    }

    async fn run_local(
        &self,
        bin: &str,
        args: &[&str],
        cwd: Option<&Path>,
        timeout: Duration,
    ) -> Result<(i32, String, String), String> {
        let mut cmd = Command::new(bin);
        let cur_path = std::env::var("PATH").unwrap_or_default();
        let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("/tmp"));
        let extra = format!(
            "/opt/homebrew/bin:/usr/local/bin:{}/.local/bin:{}/.cargo/bin:{}/.npm-global/bin",
            home.display(),
            home.display(),
            home.display()
        );
        let full_path = if cur_path.is_empty() {
            extra
        } else {
            format!("{extra}:{cur_path}")
        };
        cmd.args(args)
            .env("PATH", full_path)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        if let Some(d) = cwd {
            cmd.current_dir(d);
        }
        let out = tokio::time::timeout(timeout, cmd.output())
            .await
            .map_err(|_| format!("指令 {bin} 逾時（>{} 秒）", timeout.as_secs()))?
            .map_err(|e| format!("無法執行 {bin}：{e}"))?;
        Ok((
            out.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&out.stdout).into_owned(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        ))
    }

    async fn run_on_host(
        &self,
        host: &HostConfig,
        script: &str,
        timeout: Duration,
    ) -> Result<(i32, String, String), String> {
        if host.kind == HostKind::LocalMac {
            return self.run_local("/bin/sh", &["-c", script], None, timeout).await;
        }
        if host.address.trim().is_empty() {
            return Err("此遠端主機尚未填寫位址".into());
        }
        let mut args = self.ssh_args(host);
        args.push(script.to_string());
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        self.run_local("ssh", &refs, None, timeout).await
    }
}

pub fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', "'\\''"))
}

/// POSIX shell-quote a file or directory path while safely expanding a leading `~` or `~/...`
/// via `$HOME` so remote SSH commands work when `work_root` is `~` or `~/projects`.
pub fn shell_quote_path(s: &str) -> String {
    let trimmed = s.trim();
    if trimmed.is_empty() || trimmed == "~" || trimmed == "~/" {
        "\"$HOME\"".to_string()
    } else if let Some(rest) = trimmed.strip_prefix("~/") {
        format!("\"$HOME\"/{}", shell_quote(rest))
    } else {
        shell_quote(trimmed)
    }
}

pub fn parse_nvidia_smi(raw: &str) -> Vec<GpuStat> {
    let mut gpus = Vec::new();
    for (idx, line) in raw.lines().enumerate() {
        let parts: Vec<&str> = line.split(',').map(str::trim).collect();
        if parts.len() < 4 {
            continue;
        }
        let name = parts[0].to_string();
        let util_pct = parts[1].parse::<f64>().unwrap_or(0.0);
        let used_mib = parts[2].parse::<f64>().unwrap_or(0.0);
        let total_mib = parts[3].parse::<f64>().unwrap_or(0.0);
        let temp_c = parts.get(4).and_then(|s| s.parse::<f64>().ok());
        gpus.push(GpuStat {
            index: idx,
            name,
            util_pct,
            vram_used_gb: (used_mib / 1024.0 * 10.0).round() / 10.0,
            vram_total_gb: (total_mib / 1024.0 * 10.0).round() / 10.0,
            temp_c,
        });
    }
    gpus
}

pub fn parse_rsync_stats(raw: &str) -> (u64, u64) {
    let mut files = 0u64;
    let mut bytes = 0u64;
    for line in raw.lines() {
        let lower = line.to_ascii_lowercase();
        if lower.contains("number of regular files transferred:")
            || lower.contains("number of files transferred:")
        {
            if let Some(num) = extract_first_u64(line.split(':').nth(1).unwrap_or("")) {
                files = num;
            }
        } else if lower.contains("total transferred file size:") {
            if let Some(num) = extract_first_u64(line.split(':').nth(1).unwrap_or("")) {
                bytes = num;
            }
        }
    }
    (files, bytes)
}

pub fn parse_macos_vm_stat_gb(raw: &str) -> Option<f64> {
    let mut page_size: u64 = 16384;
    let mut active: u64 = 0;
    let mut wired: u64 = 0;
    let mut compressed: u64 = 0;
    for line in raw.lines() {
        let l = line.trim();
        if let Some(pos) = l.find("page size of ") {
            if let Some(n) = extract_first_u64(&l[pos + 13..]) {
                if n > 0 {
                    page_size = n;
                }
            }
        } else if let Some(rest) = l.strip_prefix("Pages active:") {
            active = extract_first_u64(rest).unwrap_or(0);
        } else if let Some(rest) = l.strip_prefix("Pages wired down:") {
            wired = extract_first_u64(rest).unwrap_or(0);
        } else if let Some(rest) = l.strip_prefix("Pages occupied by compressor:") {
            compressed = extract_first_u64(rest).unwrap_or(0);
        }
    }
    let pages = active + wired + compressed;
    if pages == 0 {
        return None;
    }
    let gb = (pages as f64 * page_size as f64) / 1_073_741_824.0;
    Some((gb * 10.0).round() / 10.0)
}

fn extract_first_u64(s: &str) -> Option<u64> {
    let digits: String = s
        .trim()
        .split_whitespace()
        .next()?
        .chars()
        .filter(|c| c.is_ascii_digit())
        .collect();
    digits.parse().ok()
}

/// Parse concrete `Host` entries from an OpenSSH config file (skipping wildcards).
pub fn parse_ssh_config_entries(raw: &str) -> Vec<SshConfigEntry> {
    let mut entries: Vec<SshConfigEntry> = Vec::new();
    let mut active_indices: Vec<usize> = Vec::new();
    for line in raw.lines() {
        let trimmed = line.split('#').next().unwrap_or("").trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut parts = trimmed.splitn(2, |c: char| c.is_whitespace() || c == '=');
        let key = parts.next().unwrap_or("").trim().to_ascii_lowercase();
        let val = parts.next().unwrap_or("").trim().trim_start_matches('=').trim();
        if val.is_empty() {
            continue;
        }
        if key == "host" {
            active_indices.clear();
            for pat in val.split_whitespace() {
                if pat.contains('*') || pat.contains('?') || pat.starts_with('!') {
                    continue;
                }
                let idx = entries.len();
                entries.push(SshConfigEntry {
                    alias: pat.to_string(),
                    host_name: String::new(),
                    user: String::new(),
                    port: 22,
                    identity_file: String::new(),
                    proxy_jump: String::new(),
                });
                active_indices.push(idx);
            }
            continue;
        }
        for &idx in &active_indices {
            let e = &mut entries[idx];
            match key.as_str() {
                "hostname" if e.host_name.is_empty() => e.host_name = val.to_string(),
                "user" if e.user.is_empty() => e.user = val.to_string(),
                "port" if e.port == 22 => {
                    if let Ok(p) = val.parse::<u16>() {
                        if p > 0 {
                            e.port = p;
                        }
                    }
                }
                "identityfile" if e.identity_file.is_empty() => e.identity_file = val.to_string(),
                "proxyjump" if e.proxy_jump.is_empty() => e.proxy_jump = val.to_string(),
                "proxycommand" => {
                    // Preserve alias as host_name so `ssh <alias>` inherits ProxyCommand cleanly.
                    e.host_name = e.alias.clone();
                }
                _ => {}
            }
        }
    }
    entries
}

/// Read local `~/.ssh/config` (and non-managed `~/.ssh/config.d/*.conf`) strictly locally.
pub fn read_local_ssh_config_entries() -> Vec<SshConfigEntry> {
    let Some(home) = dirs::home_dir() else {
        return Vec::new();
    };
    let ssh_dir = home.join(".ssh");
    let mut out = Vec::new();
    let mut seen = std::collections::BTreeSet::new();
    let mut push_file = |path: &Path| {
        if let Ok(raw) = std::fs::read_to_string(path) {
            for e in parse_ssh_config_entries(&raw) {
                if seen.insert(e.alias.clone()) {
                    out.push(e);
                }
            }
        }
    };
    push_file(&ssh_dir.join("config"));
    if let Ok(rd) = std::fs::read_dir(ssh_dir.join("config.d")) {
        let mut files: Vec<PathBuf> = rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| {
                p.is_file()
                    && p.file_name().and_then(|n| n.to_str()) != Some("lorelab.conf")
            })
            .collect();
        files.sort();
        for f in files {
            push_file(&f);
        }
    }
    out
}

/// Generate clean managed SSH config content for `~/.ssh/config.d/lorelab.conf`.
pub fn render_ssh_config(hosts: &[HostConfig]) -> String {
    let mut out = String::from("# Managed by L-Lab (LoreForge). Do not store passwords here.\n\n");
    for h in hosts {
        if h.kind == HostKind::LocalMac || h.address.trim().is_empty() {
            continue;
        }
        out.push_str(&format!("Host {}\n", h.id));
        out.push_str(&format!("  HostName {}\n", h.address.trim()));
        if !h.user.trim().is_empty() {
            out.push_str(&format!("  User {}\n", h.user.trim()));
        }
        if h.port != 0 && h.port != 22 {
            out.push_str(&format!("  Port {}\n", h.port));
        }
        if !h.ssh_key_path.trim().is_empty() {
            out.push_str(&format!("  IdentityFile {}\n", h.ssh_key_path.trim()));
            out.push_str("  IdentitiesOnly yes\n");
        }
        if !h.jump_host.trim().is_empty() {
            out.push_str(&format!("  ProxyJump {}\n", h.jump_host.trim()));
        }
        out.push_str("  ServerAliveInterval 30\n  ServerAliveCountMax 4\n\n");
    }
    out
}

fn is_inside_git_tree(path: &Path) -> bool {
    let mut cur = Some(path);
    while let Some(p) = cur {
        if p.join(".git").exists() {
            return true;
        }
        cur = p.parent();
    }
    false
}

#[async_trait]
impl HostBackend for SystemHostBackend {
    async fn probe_metrics(&self, host: &HostConfig) -> HostMetrics {
        let now = chrono::Utc::now().to_rfc3339();
        if host.kind == HostKind::LocalMac {
            let mut ram_used_gb = None;
            let mut ram_total_gb = None;
            let mut disk_used_gb = None;
            let mut disk_total_gb = None;
            let mut active_tmux = Vec::new();
            let mut gpus = Vec::new();

            if let Ok((0, out, _)) = self
                .run_local("sysctl", &["-n", "hw.memsize"], None, CMD_TIMEOUT)
                .await
            {
                if let Ok(bytes) = out.trim().parse::<u64>() {
                    ram_total_gb = Some((bytes as f64 / 1_073_741_824.0 * 10.0).round() / 10.0);
                }
            }
            if let Ok((0, out, _)) = self.run_local("vm_stat", &[], None, CMD_TIMEOUT).await {
                if let Some(used) = parse_macos_vm_stat_gb(&out) {
                    ram_used_gb = Some(match ram_total_gb {
                        Some(tot) => used.min(tot),
                        None => used,
                    });
                }
            }
            let df_target = if Path::new("/System/Volumes/Data").exists() {
                "/System/Volumes/Data"
            } else {
                "/"
            };
            if let Ok((0, out, _)) = self
                .run_local("df", &["-k", df_target], None, CMD_TIMEOUT)
                .await
            {
                if let Some(line) = out.lines().nth(1) {
                    let cols: Vec<&str> = line.split_whitespace().collect();
                    if cols.len() >= 4 {
                        let tot = cols[1].parse::<f64>().unwrap_or(0.0) / 1_048_576.0;
                        let used = cols[2].parse::<f64>().unwrap_or(0.0) / 1_048_576.0;
                        disk_total_gb = Some((tot * 10.0).round() / 10.0);
                        disk_used_gb = Some((used * 10.0).round() / 10.0);
                    }
                }
            }
            if let Ok((0, out, _)) = self
                .run_local("tmux", &["ls", "-F", "#{session_name}"], None, CMD_TIMEOUT)
                .await
            {
                active_tmux = out
                    .lines()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(String::from)
                    .collect();
            }
            if let Ok((0, out, _)) = self
                .run_local("sysctl", &["-n", "machdep.cpu.brand_string"], None, CMD_TIMEOUT)
                .await
            {
                let chip = out.trim();
                if !chip.is_empty() {
                    gpus.push(GpuStat {
                        index: 0,
                        name: format!("{chip} (MPS)"),
                        util_pct: 0.0,
                        vram_used_gb: 0.0,
                        vram_total_gb: ram_total_gb.unwrap_or(16.0),
                        temp_c: None,
                    });
                }
            }

            return HostMetrics {
                host_id: host.id.clone(),
                online: true,
                checked_at: now,
                cpu_pct: None,
                ram_used_gb,
                ram_total_gb,
                disk_used_gb,
                disk_total_gb,
                disk_mount: "/".into(),
                gpus,
                active_tmux,
                error: None,
            };
        }

        let probe_script = concat!(
            "echo __DISK__; df -k ",
            "${HOME:-/} | tail -n 1; ",
            "echo __MEM__; free -m 2>/dev/null | awk '/Mem:/{print $3,$2}'; ",
            "echo __GPU__; command -v nvidia-smi >/dev/null 2>&1 && nvidia-smi --query-gpu=name,utilization.gpu,memory.used,memory.total,temperature.gpu --format=csv,noheader,nounits 2>/dev/null; ",
            "echo __TMUX__; command -v tmux >/dev/null 2>&1 && tmux ls -F '#{session_name}' 2>/dev/null || true"
        );
        match self.run_on_host(host, probe_script, CMD_TIMEOUT).await {
            Ok((0, out, _)) => {
                let mut section = "";
                let mut disk_used_gb = None;
                let mut disk_total_gb = None;
                let mut ram_used_gb = None;
                let mut ram_total_gb = None;
                let mut gpu_lines = String::new();
                let mut active_tmux = Vec::new();
                for line in out.lines() {
                    let t = line.trim();
                    if matches!(t, "__DISK__" | "__MEM__" | "__GPU__" | "__TMUX__") {
                        section = t;
                        continue;
                    }
                    match section {
                        "__DISK__" => {
                            let cols: Vec<&str> = t.split_whitespace().collect();
                            if cols.len() >= 4 {
                                disk_total_gb = Some(
                                    (cols[1].parse::<f64>().unwrap_or(0.0) / 1_048_576.0 * 10.0)
                                        .round()
                                        / 10.0,
                                );
                                disk_used_gb = Some(
                                    (cols[2].parse::<f64>().unwrap_or(0.0) / 1_048_576.0 * 10.0)
                                        .round()
                                        / 10.0,
                                );
                            }
                        }
                        "__MEM__" => {
                            let cols: Vec<&str> = t.split_whitespace().collect();
                            if cols.len() >= 2 {
                                ram_used_gb = Some(
                                    (cols[0].parse::<f64>().unwrap_or(0.0) / 1024.0 * 10.0).round()
                                        / 10.0,
                                );
                                ram_total_gb = Some(
                                    (cols[1].parse::<f64>().unwrap_or(0.0) / 1024.0 * 10.0).round()
                                        / 10.0,
                                );
                            }
                        }
                        "__GPU__" => {
                            if !t.is_empty() {
                                gpu_lines.push_str(t);
                                gpu_lines.push('\n');
                            }
                        }
                        "__TMUX__" => {
                            if !t.is_empty() {
                                active_tmux.push(t.to_string());
                            }
                        }
                        _ => {}
                    }
                }
                HostMetrics {
                    host_id: host.id.clone(),
                    online: true,
                    checked_at: now,
                    cpu_pct: None,
                    ram_used_gb,
                    ram_total_gb,
                    disk_used_gb,
                    disk_total_gb,
                    disk_mount: host.work_root.clone(),
                    gpus: parse_nvidia_smi(&gpu_lines),
                    active_tmux,
                    error: None,
                }
            }
            Ok((_, _, err)) => {
                let clean_err = err
                    .lines()
                    .map(str::trim)
                    .find(|l| !l.is_empty() && !l.starts_with("Warning:"))
                    .or_else(|| err.lines().map(str::trim).find(|l| !l.is_empty()))
                    .unwrap_or("SSH 連線失敗")
                    .to_string();
                HostMetrics {
                    host_id: host.id.clone(),
                    online: false,
                    checked_at: now,
                    cpu_pct: None,
                    ram_used_gb: None,
                    ram_total_gb: None,
                    disk_used_gb: None,
                    disk_total_gb: None,
                    disk_mount: String::new(),
                    gpus: vec![],
                    active_tmux: vec![],
                    error: Some(clean_err),
                }
            }
            Err(e) => HostMetrics {
                host_id: host.id.clone(),
                online: false,
                checked_at: now,
                cpu_pct: None,
                ram_used_gb: None,
                ram_total_gb: None,
                disk_used_gb: None,
                disk_total_gb: None,
                disk_mount: String::new(),
                gpus: vec![],
                active_tmux: vec![],
                error: Some(e),
            },
        }
    }

    async fn diagnose_host(&self, host: &HostConfig) -> DiagnosticReport {
        let now = chrono::Utc::now().to_rfc3339();
        let mut steps = Vec::new();

        if host.kind == HostKind::LocalMac {
            steps.push(DiagnosticStep {
                id: "tcp".into(),
                label: "本機狀態".into(),
                ok: true,
                detail: "本機模式，無需網路連線".into(),
                fix_hint: None,
            });
            steps.push(DiagnosticStep {
                id: "ssh".into(),
                label: "SSH 金鑰目錄".into(),
                ok: self.ssh_dir.exists(),
                detail: if self.ssh_dir.exists() {
                    format!("已找到 {}", self.ssh_dir.display())
                } else {
                    "尚未建立 ~/.ssh 目錄".into()
                },
                fix_hint: (!self.ssh_dir.exists()).then(|| "點擊「產生新 SSH 金鑰」將自動建立".into()),
            });
        } else {
            let ssh_ok = self
                .run_on_host(host, "echo ok", CMD_TIMEOUT)
                .await
                .is_ok_and(|(c, out, _)| c == 0 && out.trim() == "ok");

            let direct_tcp_ok = if ssh_ok {
                true
            } else if host.address.trim().is_empty() {
                false
            } else {
                let port = if host.port == 0 { 22 } else { host.port };
                let addr = format!("{}:{}", host.address.trim(), port);
                tokio::time::timeout(Duration::from_secs(4), tokio::net::TcpStream::connect(&addr))
                    .await
                    .is_ok_and(|r| r.is_ok())
            };
            let port_disp = if host.port == 0 { 22 } else { host.port };
            steps.push(DiagnosticStep {
                id: "tcp".into(),
                label: "網路可達".into(),
                ok: direct_tcp_ok,
                detail: if ssh_ok {
                    format!("{}:{} 連線成功", host.address, port_disp)
                } else if direct_tcp_ok {
                    format!("{}:{} TCP 連線成功", host.address, port_disp)
                } else {
                    format!("無法連上 {}:{}", host.address, port_disp)
                },
                fix_hint: (!direct_tcp_ok).then(|| "請檢查 VPN、主機位址、埠號或跳板機設定".into()),
            });

            steps.push(DiagnosticStep {
                id: "ssh".into(),
                label: "SSH 金鑰驗證".into(),
                ok: ssh_ok,
                detail: if ssh_ok {
                    "免密碼金鑰驗證通過".into()
                } else {
                    "SSH 驗證未通過或需要部署公鑰".into()
                },
                fix_hint: (!ssh_ok).then(|| "請先用上方「SSH 金鑰精靈」部署公鑰到這台主機".into()),
            });
        }

        let work = if host.work_root.trim().is_empty() {
            "~".into()
        } else {
            host.work_root.trim().to_string()
        };
        let work_q = shell_quote_path(&work);
        let fs_ok = self
            .run_on_host(host, &format!("test -d {work_q} && test -r {work_q}"), CMD_TIMEOUT)
            .await
            .is_ok_and(|(c, _, _)| c == 0);
        steps.push(DiagnosticStep {
            id: "fs".into(),
            label: "預設目錄可讀".into(),
            ok: fs_ok,
            detail: if fs_ok {
                format!("已驗證目錄 {work}")
            } else {
                format!("找不到或無法讀取 {work}")
            },
            fix_hint: (!fs_ok).then(|| "請確認遠端預設目錄路徑是否正確（預設填 ~ 即可）".into()),
        });

        let tmux_res = self.run_on_host(host, "tmux -V", CMD_TIMEOUT).await;
        let tmux_ok = tmux_res.as_ref().is_ok_and(|(c, _, _)| *c == 0);
        steps.push(DiagnosticStep {
            id: "tmux".into(),
            label: "持久終端（tmux）".into(),
            ok: tmux_ok,
            detail: match tmux_res {
                Ok((0, out, _)) => format!("{} 可用（斷線不中斷訓練）", out.trim()),
                _ => "尚未安裝 tmux".into(),
            },
            fix_hint: (!tmux_ok).then(|| "建議安裝 tmux（macOS: brew install tmux；Linux: apt install tmux）".into()),
        });

        let tools_res = self
            .run_on_host(
                host,
                "for t in git rsync python3 nvidia-smi; do command -v $t >/dev/null 2>&1 && echo $t; done",
                CMD_TIMEOUT,
            )
            .await;
        let found: Vec<String> = match tools_res {
            Ok((0, out, _)) => out.lines().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect(),
            _ => vec![],
        };
        let tools_ok = found.iter().any(|t| t == "git");
        steps.push(DiagnosticStep {
            id: "tools".into(),
            label: "實驗工具偵測".into(),
            ok: tools_ok,
            detail: if found.is_empty() {
                "未偵測到常用工具".into()
            } else {
                format!("已就緒：{}", found.join(" · "))
            },
            fix_hint: (!tools_ok).then(|| "建議安裝 git 與 rsync".into()),
        });

        let all_ok = steps.iter().all(|s| s.ok);
        DiagnosticReport {
            host_id: host.id.clone(),
            all_ok,
            checked_at: now,
            steps,
        }
    }

    async fn list_ssh_keys(&self) -> Result<Vec<SshKeyInfo>, String> {
        if !self.ssh_dir.exists() {
            return Ok(vec![]);
        }
        let mut out = Vec::new();
        let entries = std::fs::read_dir(&self.ssh_dir).map_err(|e| format!("無法讀取 ~/.ssh：{e}"))?;
        for entry in entries.flatten() {
            let path = entry.path();
            if path.extension().and_then(|s| s.to_str()) != Some("pub") {
                continue;
            }
            let pub_line = std::fs::read_to_string(&path).unwrap_or_default().trim().to_string();
            let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("key").to_string();
            let algo = pub_line.split_whitespace().next().unwrap_or("ssh").to_uppercase();
            let fp = match self
                .run_local("ssh-keygen", &["-lf", &path.to_string_lossy()], None, CMD_TIMEOUT)
                .await
            {
                Ok((0, fp_out, _)) => fp_out
                    .split_whitespace()
                    .nth(1)
                    .unwrap_or("unknown")
                    .to_string(),
                _ => "無法讀取指紋".into(),
            };
            let priv_path = path.with_extension("");
            out.push(SshKeyInfo {
                name: stem,
                public_path: path.to_string_lossy().into_owned(),
                private_path: priv_path.to_string_lossy().into_owned(),
                algorithm: algo,
                fingerprint: fp,
                public_key_line: pub_line,
            });
        }
        out.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(out)
    }

    async fn generate_ssh_key(&self, name: &str, comment: &str) -> Result<SshKeyInfo, String> {
        let safe_name = name.trim();
        if safe_name.is_empty()
            || !safe_name
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            return Err("金鑰名稱僅限英數字、底線與連字號".into());
        }
        if is_inside_git_tree(&self.ssh_dir) {
            return Err("安全防護：拒絕在 Git 倉庫內建立 SSH 私鑰".into());
        }
        std::fs::create_dir_all(&self.ssh_dir).map_err(|e| format!("無法建立 ~/.ssh：{e}"))?;
        let target = self.ssh_dir.join(safe_name);
        if target.exists() {
            return Err(format!("金鑰 {safe_name} 已存在，請改用別的名稱"));
        }
        let target_str = target.to_string_lossy().into_owned();
        let (code, _, err) = self
            .run_local(
                "ssh-keygen",
                &["-t", "ed25519", "-N", "", "-C", comment.trim(), "-f", &target_str],
                None,
                CMD_TIMEOUT,
            )
            .await?;
        if code != 0 {
            return Err(format!("建立金鑰失敗：{err}"));
        }
        let keys = self.list_ssh_keys().await?;
        keys.into_iter()
            .find(|k| k.name == safe_name)
            .ok_or_else(|| "金鑰已建立但讀取公鑰失敗".into())
    }

    async fn sync_ssh_config(&self, hosts: &[HostConfig]) -> Result<String, String> {
        if is_inside_git_tree(&self.ssh_dir) {
            return Err("安全防護：拒絕在 Git 倉庫內寫入 SSH 設定".into());
        }
        let conf_d = self.ssh_dir.join("config.d");
        std::fs::create_dir_all(&conf_d).map_err(|e| format!("無法建立 config.d：{e}"))?;
        let managed = conf_d.join("lorelab.conf");
        let body = render_ssh_config(hosts);
        std::fs::write(&managed, body).map_err(|e| format!("無法寫入 lorelab.conf：{e}"))?;

        let main_cfg = self.ssh_dir.join("config");
        let include_line = "Include config.d/lorelab.conf";
        let existing = std::fs::read_to_string(&main_cfg).unwrap_or_default();
        if !existing.lines().any(|l| l.trim() == include_line) {
            if main_cfg.exists() {
                let _ = std::fs::copy(&main_cfg, self.ssh_dir.join("config.lorelab.bak"));
            }
            let updated = format!("{include_line}\n\n{existing}");
            std::fs::write(&main_cfg, updated).map_err(|e| format!("無法更新 ~/.ssh/config：{e}"))?;
        }
        Ok(format!("已安全寫入 {}", managed.display()))
    }

    async fn list_dir(&self, host: &HostConfig, path: &str) -> Result<Vec<FileEntry>, String> {
        if host.kind == HostKind::LocalMac {
            let root = self.expand_tilde(path);
            let mut entries = Vec::new();
            let rd = std::fs::read_dir(&root).map_err(|e| format!("讀不到資料夾 {path}：{e}"))?;
            for item in rd.flatten() {
                let name = item.file_name().to_string_lossy().into_owned();
                if name == ".DS_Store" || name == ".git" || name == "target" || name == "node_modules" {
                    continue;
                }
                let meta = item.metadata().ok();
                let is_dir = meta.as_ref().is_some_and(|m| m.is_dir());
                let size = meta.as_ref().map(|m| m.len()).unwrap_or(0);
                entries.push(FileEntry {
                    name,
                    path: item.path().to_string_lossy().into_owned(),
                    is_dir,
                    size,
                    modified: None,
                });
            }
            entries.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then(a.name.cmp(&b.name)));
            return Ok(entries);
        }

        let pq = shell_quote_path(path);
        let cmd = format!(
            "cd {pq} && for f in * .[!.]*; do [ -e \"$f\" ] || continue; if [ -d \"$f\" ]; then printf 'D\\t%s\\n' \"$f\"; else printf 'F\\t%s\\n' \"$f\"; fi; done"
        );
        let (code, out, err) = self.run_on_host(host, &cmd, CMD_TIMEOUT).await?;
        if code != 0 {
            let clean_err = err
                .lines()
                .map(str::trim)
                .find(|l| !l.is_empty() && !l.starts_with("Warning:"))
                .unwrap_or("無法列出遠端目錄");
            return Err(format!("無法列出遠端目錄：{clean_err}"));
        }
        let base = path.trim().trim_end_matches('/');
        let mut entries = Vec::new();
        for line in out.lines() {
            let Some((kind, name)) = line.split_once('\t') else {
                continue;
            };
            let name = name.trim();
            if name.is_empty()
                || matches!(
                    name,
                    "." | ".." | ".git" | ".DS_Store" | "node_modules" | "target" | "__pycache__"
                )
            {
                continue;
            }
            let is_dir = kind == "D";
            let full = if base.is_empty() || base == "/" {
                format!("/{name}")
            } else {
                format!("{base}/{name}")
            };
            entries.push(FileEntry {
                name: name.to_string(),
                path: full,
                is_dir,
                size: 0,
                modified: None,
            });
        }
        entries.sort_by(|a, b| b.is_dir.cmp(&a.is_dir).then(a.name.cmp(&b.name)));
        Ok(entries)
    }

    async fn read_file(&self, host: &HostConfig, path: &str) -> Result<String, String> {
        if host.kind == HostKind::LocalMac {
            let p = self.expand_tilde(path);
            let bytes = std::fs::read(&p).map_err(|e| format!("無法讀取 {path}：{e}"))?;
            if bytes.len() > 2 * 1024 * 1024 {
                return Err("檔案超過 2 MB，不直接在編輯器載入全文".into());
            }
            return Ok(String::from_utf8_lossy(&bytes).into_owned());
        }
        let cmd = format!("head -c 2097152 {}", shell_quote_path(path));
        let (code, out, err) = self.run_on_host(host, &cmd, CMD_TIMEOUT).await?;
        if code != 0 {
            return Err(format!("無法讀取遠端檔案：{err}"));
        }
        Ok(out)
    }

    async fn write_file(
        &self,
        host: &HostConfig,
        path: &str,
        content: &str,
    ) -> Result<(), String> {
        if host.kind == HostKind::LocalMac {
            let p = self.expand_tilde(path);
            lb_core::store::atomic_write(&p, content.as_bytes())
                .map_err(|e| format!("寫入失敗：{e}"))?;
            return Ok(());
        }
        // Remote write via stdin over ssh (auto-create parent dir if needed)
        let mut args = self.ssh_args(host);
        let pq = shell_quote_path(path);
        args.push(format!("mkdir -p \"$(dirname {pq})\" && cat > {pq}"));
        let mut cmd = Command::new("ssh");
        cmd.args(&args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .kill_on_drop(true);
        let mut child = cmd.spawn().map_err(|e| format!("無法啟動 ssh：{e}"))?;
        if let Some(mut stdin) = child.stdin.take() {
            use tokio::io::AsyncWriteExt;
            stdin
                .write_all(content.as_bytes())
                .await
                .map_err(|e| format!("寫入遠端失敗：{e}"))?;
        }
        let out = tokio::time::timeout(CMD_TIMEOUT, child.wait_with_output())
            .await
            .map_err(|_| "遠端寫入逾時".to_string())?
            .map_err(|e| format!("遠端寫入錯誤：{e}"))?;
        if !out.status.success() {
            return Err(String::from_utf8_lossy(&out.stderr).into_owned());
        }
        Ok(())
    }

    async fn search_files(
        &self,
        host: &HostConfig,
        root: &str,
        query: &str,
    ) -> Result<Vec<SearchHit>, String> {
        if query.trim().is_empty() {
            return Ok(vec![]);
        }
        let root_q = shell_quote_path(root);
        let script = format!(
            "if command -v rg >/dev/null 2>&1; then rg -n --max-count 40 -F {} {root_q} 2>/dev/null; else grep -rn -F {} {root_q} 2>/dev/null | head -n 40; fi",
            shell_quote(query),
            shell_quote(query),
        );
        let (_, out, _) = self.run_on_host(host, &script, CMD_TIMEOUT).await?;
        let mut hits = Vec::new();
        for line in out.lines().take(50) {
            let mut parts = line.splitn(3, ':');
            if let (Some(p), Some(ln), Some(txt)) = (parts.next(), parts.next(), parts.next()) {
                hits.push(SearchHit {
                    path: p.to_string(),
                    line: ln.parse().unwrap_or(1),
                    text: txt.trim().to_string(),
                });
            }
        }
        Ok(hits)
    }

    async fn git_status(&self, host: &HostConfig, repo_dir: &str) -> Result<GitStatusReport, String> {
        let dir = if host.kind == HostKind::LocalMac {
            self.expand_tilde(repo_dir).to_string_lossy().into_owned()
        } else {
            repo_dir.to_string()
        };
        let script = format!(
            "cd {} && git rev-parse --is-inside-work-tree >/dev/null 2>&1 || exit 3; \
             git branch --show-current; git rev-parse --short HEAD 2>/dev/null || echo none; \
             echo __ST__; git status --porcelain",
            shell_quote_path(&dir)
        );
        let (code, out, _) = self.run_on_host(host, &script, CMD_TIMEOUT).await?;
        if code != 0 {
            return Ok(GitStatusReport {
                is_repo: false,
                branch: String::new(),
                head_sha: String::new(),
                dirty: false,
                ahead: 0,
                behind: 0,
                files: vec![],
            });
        }
        let mut lines = out.lines();
        let branch = lines.next().unwrap_or("").trim().to_string();
        let head_sha = lines.next().unwrap_or("").trim().to_string();
        let mut files = Vec::new();
        let mut in_st = false;
        for l in lines {
            if l.trim() == "__ST__" {
                in_st = true;
                continue;
            }
            if in_st && l.len() >= 4 {
                files.push(GitFileStatus {
                    code: l[..2].trim().to_string(),
                    path: l[3..].trim().to_string(),
                });
            }
        }
        Ok(GitStatusReport {
            is_repo: true,
            branch,
            head_sha,
            dirty: !files.is_empty(),
            ahead: 0,
            behind: 0,
            files,
        })
    }

    async fn git_diff(&self, host: &HostConfig, repo_dir: &str) -> Result<String, String> {
        let dir = if host.kind == HostKind::LocalMac {
            self.expand_tilde(repo_dir).to_string_lossy().into_owned()
        } else {
            repo_dir.to_string()
        };
        let script = format!("cd {} && git diff | head -c 100000", shell_quote_path(&dir));
        let (_, out, _) = self.run_on_host(host, &script, CMD_TIMEOUT).await?;
        Ok(out)
    }

    async fn git_commit(
        &self,
        host: &HostConfig,
        repo_dir: &str,
        message: &str,
    ) -> Result<String, String> {
        if message.trim().is_empty() {
            return Err("請輸入提交說明".into());
        }
        let diff = self.git_diff(host, repo_dir).await.unwrap_or_default();
        if lore_gitsync::vcs::secret_like(&diff).is_some() {
            return Err("安全防護：變更內容疑似包含金鑰或 Token，已阻止提交".into());
        }
        let dir = if host.kind == HostKind::LocalMac {
            self.expand_tilde(repo_dir).to_string_lossy().into_owned()
        } else {
            repo_dir.to_string()
        };
        let script = format!(
            "cd {} && git add -A && git commit -m {} && git rev-parse --short HEAD",
            shell_quote_path(&dir),
            shell_quote(message.trim())
        );
        let (code, out, err) = self.run_on_host(host, &script, CMD_TIMEOUT).await?;
        if code != 0 {
            return Err(format!("提交失敗：{err}"));
        }
        let sha = out.lines().last().unwrap_or("").trim();
        Ok(format!("已建立版本快照 {sha}"))
    }

    async fn git_push(&self, host: &HostConfig, repo_dir: &str) -> Result<String, String> {
        let dir = if host.kind == HostKind::LocalMac {
            self.expand_tilde(repo_dir).to_string_lossy().into_owned()
        } else {
            repo_dir.to_string()
        };
        let script = format!("cd {} && git push", shell_quote_path(&dir));
        let (code, out, err) = self.run_on_host(host, &script, Duration::from_secs(30)).await?;
        if code != 0 {
            return Err(format!("推送失敗：{err}"));
        }
        Ok(if out.trim().is_empty() {
            "已推送至遠端 GitHub".into()
        } else {
            out.trim().to_string()
        })
    }

    async fn exec_command(
        &self,
        host: &HostConfig,
        cwd: Option<&str>,
        command: &str,
    ) -> Result<(i32, String, String), String> {
        let script = match cwd.filter(|c| !c.trim().is_empty()) {
            Some(d) => {
                let d_exp = if host.kind == HostKind::LocalMac {
                    self.expand_tilde(d).to_string_lossy().into_owned()
                } else {
                    d.to_string()
                };
                format!("cd {} && {command}", shell_quote_path(&d_exp))
            }
            None => command.to_string(),
        };
        self.run_on_host(host, &script, Duration::from_secs(30)).await
    }

    async fn verify_dataset_path(
        &self,
        host: &HostConfig,
        path: &str,
    ) -> Result<(u64, u64, String), String> {
        let p = if host.kind == HostKind::LocalMac {
            self.expand_tilde(path).to_string_lossy().into_owned()
        } else {
            path.to_string()
        };
        // Strictly read-only manifest check: count + total size + top-level entries hash.
        let pq = shell_quote_path(&p);
        let script = format!(
            "test -d {pq} || exit 2; \
             cnt=$(find {pq} -type f 2>/dev/null | wc -l | tr -d ' '); \
             sz=$(du -sk {pq} 2>/dev/null | awk '{{print $1}}'); \
             ls -1 {pq} 2>/dev/null | head -n 50; echo \"__META__:$cnt:$sz\"",
        );
        let (code, out, _) = self.run_on_host(host, &script, Duration::from_secs(30)).await?;
        if code != 0 {
            return Err(format!("找不到資料集路徑：{path}"));
        }
        let mut count = 0u64;
        let mut bytes = 0u64;
        let mut hasher = Sha256::new();
        for line in out.lines() {
            if let Some(meta) = line.strip_prefix("__META__:") {
                let mut parts = meta.split(':');
                count = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
                bytes = parts.next().and_then(|s| s.parse::<u64>().ok()).unwrap_or(0) * 1024;
            } else {
                hasher.update(line.as_bytes());
                hasher.update(b"\n");
            }
        }
        let digest = hex::encode(hasher.finalize());
        Ok((count, bytes, format!("sha256:{}", &digest[..12])))
    }

    async fn preview_sync(
        &self,
        dataset_id: &str,
        from: &HostConfig,
        from_path: &str,
        to: &HostConfig,
        to_path: &str,
    ) -> Result<SyncPreview, String> {
        let src = format_rsync_endpoint(from, from_path);
        let dst = format_rsync_endpoint(to, to_path);
        let preview_cmd = format!("rsync -avh --partial --info=progress2 {src}/ {dst}/");
        let (code, out, err) = self
            .run_local(
                "rsync",
                &["-an", "--stats", &format!("{src}/"), &format!("{dst}/")],
                None,
                Duration::from_secs(30),
            )
            .await?;
        if code != 0 {
            return Err(format!("同步預覽失敗（尚未傳輸任何檔案）：{err}"));
        }
        let (files, bytes) = parse_rsync_stats(&out);
        let dst_metrics = self.probe_metrics(to).await;
        let dest_free_bytes = match (dst_metrics.disk_total_gb, dst_metrics.disk_used_gb) {
            (Some(tot), Some(used)) => Some(((tot - used).max(0.0) * 1_073_741_824.0) as u64),
            _ => None,
        };
        let fits = dest_free_bytes.is_none_or(|free| free > bytes + 1_073_741_824);
        let mut warnings = Vec::new();
        if !fits {
            warnings.push("目標主機剩餘磁碟空間不足，請先釋放快取或更換目標路徑。".into());
        }
        Ok(SyncPreview {
            dataset_id: dataset_id.to_string(),
            from_host: from.name.clone(),
            to_host: to.name.clone(),
            from_path: from_path.to_string(),
            to_path: to_path.to_string(),
            files_to_copy: files,
            bytes_to_copy: bytes,
            dest_free_bytes,
            fits,
            command_preview: preview_cmd,
            warnings,
        })
    }

    async fn run_sync(
        &self,
        from: &HostConfig,
        from_path: &str,
        to: &HostConfig,
        to_path: &str,
    ) -> Result<String, String> {
        let src = format_rsync_endpoint(from, from_path);
        let dst = format_rsync_endpoint(to, to_path);
        let (code, out, err) = self
            .run_local(
                "rsync",
                &["-avh", "--partial", "--stats", &format!("{src}/"), &format!("{dst}/")],
                None,
                SYNC_TIMEOUT,
            )
            .await?;
        if code != 0 {
            return Err(format!("同步中斷：{err}"));
        }
        let (files, bytes) = parse_rsync_stats(&out);
        Ok(format!(
            "同步完成：共傳輸 {files} 個檔案（{:.2} GB）至「{}」",
            bytes as f64 / 1_073_741_824.0,
            to.name
        ))
    }

    async fn start_job(&self, _host: &HostConfig, _job: &JobSpec) -> Result<(), String> {
        Err("還沒有".into())
    }

    async fn job_status(&self, _host: &HostConfig, _id: &str, _lines: usize) -> Result<JobStatus, String> {
        Err("還沒有".into())
    }

    async fn stop_job(&self, _host: &HostConfig, _id: &str) -> Result<(), String> {
        Err("還沒有".into())
    }
}

fn format_rsync_endpoint(host: &HostConfig, path: &str) -> String {
    let trimmed = path.trim_end_matches('/');
    if host.kind == HostKind::LocalMac {
        trimmed.to_string()
    } else if host.user.trim().is_empty() {
        format!("{}:{}", host.address.trim(), trimmed)
    } else {
        format!("{}@{}:{}", host.user.trim(), host.address.trim(), trimmed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_nvidia_smi_and_rsync_stats() {
        let gpus = parse_nvidia_smi("NVIDIA RTX 4090, 84, 19660, 24576, 67\nNVIDIA RTX 4090, 6, 1433, 24576, 38\n");
        assert_eq!(gpus.len(), 2);
        assert_eq!(gpus[0].util_pct, 84.0);
        assert_eq!(gpus[0].vram_total_gb, 24.0);

        let stats = "Number of regular files transferred: 3,600\nTotal transferred file size: 16,400,000,000 bytes\n";
        let (f, b) = parse_rsync_stats(stats);
        assert_eq!(f, 3600);
        assert_eq!(b, 16_400_000_000);
    }

    #[test]
    fn renders_clean_ssh_config_excluding_local_mac() {
        let hosts = lb_core::fake::sample_hosts();
        let cfg = render_ssh_config(&hosts);
        assert!(!cfg.contains("Host mac-local"));
        assert!(cfg.contains("Host gpu-01"));
        assert!(cfg.contains("HostName gpu-01.example.local"));
        assert!(cfg.contains("IdentitiesOnly yes"));
    }

    #[test]
    fn parses_ssh_config_entries_with_custom_ports_and_jump_host() {
        let raw = r#"
Host *
  ServerAliveInterval 60

Host gpu-box
  HostName 10.0.0.5
  User trainer
  Port 2222
  IdentityFile ~/.ssh/id_ed25519
  ProxyJump bastion
"#;
        let entries = parse_ssh_config_entries(raw);
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].alias, "gpu-box");
        assert_eq!(entries[0].host_name, "10.0.0.5");
        assert_eq!(entries[0].user, "trainer");
        assert_eq!(entries[0].port, 2222);
        assert_eq!(entries[0].identity_file, "~/.ssh/id_ed25519");
        assert_eq!(entries[0].proxy_jump, "bastion");
    }

    #[test]
    fn shell_quote_path_expands_tilde_safely() {
        assert_eq!(shell_quote_path("~"), "\"$HOME\"");
        assert_eq!(shell_quote_path("~/"), "\"$HOME\"");
        assert_eq!(shell_quote_path(""), "\"$HOME\"");
        assert_eq!(shell_quote_path("~/projects/seg bench"), "\"$HOME\"/'projects/seg bench'");
        assert_eq!(shell_quote_path("/data/my'dir"), "'/data/my'\\''dir'");
    }

    #[tokio::test]
    async fn refuses_generating_ssh_key_inside_git_repo() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join(".git")).unwrap();
        let backend = SystemHostBackend::with_ssh_dir(dir.path().join("keys"));
        let err = backend.generate_ssh_key("test_key", "ellrin").await.unwrap_err();
        assert!(err.contains("安全防護"));
    }
}
