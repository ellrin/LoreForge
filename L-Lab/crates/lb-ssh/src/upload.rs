//! Campus-safe upload transport for `SystemHostBackend`.
//!
//! Safety invariants (campus firewall IP-ban prevention):
//! 1. **Single Shared SSH Connection ONLY**: EVERY remote operation (preflight AND upload)
//!    acquires `mux::for_host(host).enter(host, &self.ssh_args(host)).await?` and executes
//!    strictly via `mux::use_args(host)` (`BatchMode=yes`, `ControlMaster=no`,
//!    `ControlPath=...`, `ProxyCommand=false`). Never spawns per-file `scp` or un-muxed `ssh`.
//! 2. **Zero Automatic Retry**: Any SSH refusal, connection error, or non-zero exit fails
//!    immediately with a clear Traditional Chinese error message.
//! 3. **Safe Shell Quoting**: All remote paths and entry names use POSIX single-quote escaping
//!    (`shell_quote` / `shell_quote_path`).
//! 4. **Zero Temp Archive Files**: `TarStream` streams `tar -czf -` in-process through an
//!    optional token-bucket rate limiter directly into a single `ssh` stdin.

use crate::{mux, shell_quote, shell_quote_path, SystemHostBackend};
use lb_core::types::{HostConfig, HostKind};
use lb_core::upload::{
    scan_local_paths, OverwritePolicy, TransferMode, UploadJob, UploadPreflight, UploadProgress,
};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::Command;

const PREFLIGHT_TIMEOUT: Duration = Duration::from_secs(15);
const STREAM_CHUNK_BYTES: usize = 64 * 1024;
const PROGRESS_INTERVAL: Duration = Duration::from_millis(100);
const CANCEL_POLL_INTERVAL: Duration = Duration::from_millis(40);
const LOW_HEADROOM_WARN_BYTES: u64 = 100 * 1024 * 1024;

/// Build an enriched PATH so macOS GUI `.app` bundles always locate Homebrew/system tools.
fn enriched_path() -> String {
    let cur = std::env::var("PATH").unwrap_or_default();
    let home = dirs::home_dir().unwrap_or_else(|| PathBuf::from("/tmp"));
    let extra = format!(
        "/opt/homebrew/bin:/usr/local/bin:{}/.local/bin:{}/.cargo/bin:{}/.npm-global/bin",
        home.display(),
        home.display(),
        home.display()
    );
    if cur.is_empty() {
        extra
    } else {
        format!("{extra}:{cur}")
    }
}

/// Capabilities of the locally available `rsync` binary (probed once).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RsyncCapabilities {
    /// True on GNU/Homebrew rsync 3.x (`--append-verify` supported); false on macOS `openrsync`.
    pub append_verify: bool,
    /// True on rsync 3.2.4+ (`--old-args` supported so POSIX-quoted remote paths aren't double-escaped).
    pub old_args: bool,
}

/// Detect local `rsync` capabilities once via `--version` and `--help`.
pub fn rsync_capabilities() -> RsyncCapabilities {
    static CAPS: OnceLock<RsyncCapabilities> = OnceLock::new();
    *CAPS.get_or_init(|| {
        let path_env = enriched_path();
        let append_verify = std::process::Command::new("rsync")
            .arg("--version")
            .env("PATH", &path_env)
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .output()
            .ok()
            .filter(|o| o.status.success())
            .is_some_and(|o| {
                let text = String::from_utf8_lossy(&o.stdout);
                !text.contains("openrsync") && text.contains("version 3.")
            });
        let old_args = std::process::Command::new("rsync")
            .arg("--help")
            .env("PATH", &path_env)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .output()
            .ok()
            .is_some_and(|o| {
                let out = String::from_utf8_lossy(&o.stdout);
                let err = String::from_utf8_lossy(&o.stderr);
                out.contains("--old-args") || err.contains("--old-args")
            });
        RsyncCapabilities {
            append_verify,
            old_args,
        }
    })
}

/// Build a safe POSIX `mkdir -p` command for remote destination preparation over muxed SSH.
pub fn build_remote_mkdir_script(remote_dest: &str) -> String {
    format!("mkdir -p {}", shell_quote_path(remote_dest))
}

/// Build argv for `rsync` upload without ever embedding user paths in `--rsync-path`.
pub fn build_rsync_args(
    local_paths: &[PathBuf],
    dest_arg: String,
    bwlimit_kbps: Option<u32>,
    overwrite: OverwritePolicy,
    remote_mux_ssh: Option<&str>,
    caps: RsyncCapabilities,
) -> Vec<String> {
    let mut args: Vec<String> = vec!["-avh".into(), "--partial".into()];
    if caps.append_verify {
        args.push("--append-verify".into());
    }
    if remote_mux_ssh.is_some() && caps.old_args {
        args.push("--old-args".into());
    }
    if overwrite == OverwritePolicy::Skip {
        args.push("--ignore-existing".into());
    }
    if let Some(kbps) = bwlimit_kbps.filter(|&k| k > 0) {
        args.push(format!("--bwlimit={kbps}"));
    }
    args.push("--progress".into());
    if let Some(rsh) = remote_mux_ssh {
        args.push("-e".into());
        args.push(rsh.to_string());
    }
    for p in local_paths {
        args.push(strip_trailing_sep(p).to_string_lossy().into_owned());
    }
    args.push(dest_arg);
    args
}

/// Format `user@host` or `host` target string for SSH/rsync.
fn ssh_target(host: &HostConfig) -> Result<String, String> {
    let addr = host.address.trim();
    if addr.is_empty() {
        return Err("此遠端主機尚未填寫位址".into());
    }
    Ok(if host.user.trim().is_empty() {
        addr.to_string()
    } else {
        format!("{}@{addr}", host.user.trim())
    })
}

/// Build the `-e` SSH transport command string for `rsync` strictly from `mux::use_args`.
pub fn format_rsync_mux_ssh(mux_args: &[String]) -> String {
    mux_args.iter().fold("ssh".to_string(), |line, a| {
        line + " "
            + &if a.contains(char::is_whitespace) {
                shell_quote(a)
            } else {
                a.clone()
            }
    })
}

/// Build ONE single POSIX `sh` script that checks `df -Pk` free space on the
/// destination (or its nearest existing ancestor) and lists conflicting top-level
/// names inside `remote_dest`.
pub fn build_remote_preflight_script(remote_dest: &str, top_names: &[String]) -> String {
    let dest_q = shell_quote_path(remote_dest);
    let mut script = format!(
        "DEST={dest_q}\n\
         CHK=\"$DEST\"\n\
         while [ ! -e \"$CHK\" ] && [ \"$CHK\" != \"/\" ] && [ -n \"$CHK\" ]; do\n\
           NEXT=$(dirname \"$CHK\")\n\
           [ \"$NEXT\" = \"$CHK\" ] && break\n\
           CHK=\"$NEXT\"\n\
         done\n\
         [ -e \"$CHK\" ] || CHK=\"/\"\n\
         echo __DF__\n\
         df -Pk \"$CHK\" 2>/dev/null | tail -n 1\n\
         echo __CONFLICTS__\n"
    );
    if !top_names.is_empty() {
        let quoted_names: Vec<String> = top_names.iter().map(|n| shell_quote(n)).collect();
        script.push_str(&format!(
            "if [ -d \"$DEST\" ]; then\n\
               for n in {}; do\n\
                 [ -e \"$DEST/$n\" ] && printf '%s\\n' \"$n\"\n\
               done\n\
             fi\n",
            quoted_names.join(" ")
        ));
    }
    script
}

/// Build the single remote extraction shell command for `TarStream` mode.
///
/// Uses `--skip-old-files` on GNU tar (Linux) so existing files are skipped with
/// exit status 0, and `-k` on BSD tar (macOS).
pub fn build_tar_extract_script(remote_dest: &str, overwrite: OverwritePolicy) -> String {
    let dest_q = shell_quote_path(remote_dest);
    match overwrite {
        OverwritePolicy::Overwrite => format!("mkdir -p {dest_q} && tar -xzf - -C {dest_q}"),
        OverwritePolicy::Skip => format!(
            "mkdir -p {dest_q} && if tar --version 2>/dev/null | grep -qi 'GNU tar'; then tar -xzf - --skip-old-files -C {dest_q}; else tar -xzf - -k -C {dest_q}; fi"
        ),
    }
}

/// Parse available bytes from a `df -Pk` output line (`Filesystem 1024-blocks Used Available Capacity Mounted on`).
pub fn parse_df_pk_available_bytes(line: &str) -> Option<u64> {
    let cols: Vec<&str> = line.split_whitespace().collect();
    if cols.len() < 4 {
        return None;
    }
    // Locate the `NN%` capacity token so filesystem names containing spaces never shift the column index.
    if let Some(pct_idx) = cols.iter().position(|c| c.ends_with('%')) {
        if pct_idx >= 1 {
            if let Ok(kb) = cols[pct_idx - 1].parse::<u64>() {
                return kb.checked_mul(1024);
            }
        }
    }
    cols.get(3)?.parse::<u64>().ok()?.checked_mul(1024)
}

/// Parse `(df_free_bytes, conflicts)` from `build_remote_preflight_script` output.
pub fn parse_preflight_output(out: &str) -> (Option<u64>, Vec<String>) {
    let mut section = "";
    let mut free_bytes = None;
    let mut conflicts = Vec::new();
    for line in out.lines() {
        let trimmed = line.trim();
        if matches!(trimmed, "__DF__" | "__CONFLICTS__") {
            section = trimmed;
            continue;
        }
        if trimmed.is_empty() {
            continue;
        }
        match section {
            "__DF__" if free_bytes.is_none() => {
                free_bytes = parse_df_pk_available_bytes(trimmed);
            }
            "__CONFLICTS__" => {
                conflicts.push(line.trim_end_matches('\r').to_string());
            }
            _ => {}
        }
    }
    (free_bytes, conflicts)
}

/// Strip trailing `/` from a local path while preserving `/`.
fn strip_trailing_sep(path: &Path) -> PathBuf {
    let s = path.to_string_lossy();
    let trimmed = s.trim_end_matches('/');
    if trimmed.is_empty() && s.starts_with('/') {
        PathBuf::from("/")
    } else {
        PathBuf::from(trimmed)
    }
}

/// Build `-C <parent> ./<name>` argument pairs for a single `tar -czf -` invocation.
fn build_tar_source_args(local_paths: &[PathBuf]) -> Result<Vec<String>, String> {
    if local_paths.is_empty() {
        return Err("請至少選擇一個要上傳的本機檔案或資料夾".into());
    }
    let mut args = vec!["-czf".to_string(), "-".to_string()];
    for raw in local_paths {
        let path = strip_trailing_sep(raw);
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|n| !n.is_empty() && *n != "." && *n != "..")
            .ok_or_else(|| format!("不支援上傳無效路徑：{}", raw.display()))?;
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        args.push("-C".into());
        args.push(parent.to_string_lossy().into_owned());
        args.push(format!("./{name}"));
    }
    Ok(args)
}

/// Format a human-readable size string in binary units (B / KB / MB / GB).
fn format_bytes(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = 1024.0 * 1024.0;
    const GIB: f64 = 1024.0 * 1024.0 * 1024.0;
    let b = bytes as f64;
    if b >= GIB {
        format!("{:.2} GB", b / GIB)
    } else if b >= MIB {
        format!("{:.1} MB", b / MIB)
    } else if b >= KIB {
        format!("{:.1} KB", b / KIB)
    } else {
        format!("{bytes} B")
    }
}

/// Clean noisy SSH warnings from stderr and return the most actionable line.
fn clean_stderr(err: &str, fallback: &str) -> String {
    err.lines()
        .map(str::trim)
        .find(|l| !l.is_empty() && !l.starts_with("Warning:"))
        .or_else(|| err.lines().map(str::trim).find(|l| !l.is_empty()))
        .unwrap_or(fallback)
        .to_string()
}

/// Build a concise human-readable command preview for the confirmation dialog.
pub fn build_command_preview(
    host: &HostConfig,
    local_paths: &[PathBuf],
    remote_dest: &str,
    chosen_mode: TransferMode,
    bwlimit_kbps: Option<u32>,
    overwrite: OverwritePolicy,
) -> String {
    let dest_q = shell_quote_path(remote_dest);
    let item_summary = if local_paths.len() == 1 {
        local_paths[0]
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("<item>")
            .to_string()
    } else {
        format!("({} 個項目)", local_paths.len())
    };
    match chosen_mode {
        TransferMode::TarStream => {
            let limit_note = bwlimit_kbps
                .filter(|&k| k > 0)
                .map(|k| format!(" | rate-limit({k} KB/s)"))
                .unwrap_or_default();
            let skip_flag = if overwrite == OverwritePolicy::Skip {
                " --skip-old-files"
            } else {
                ""
            };
            if host.kind == HostKind::LocalMac {
                format!(
                    "tar -czf - {item_summary}{limit_note} | tar -xzf -{skip_flag} -C {dest_q}"
                )
            } else {
                let target = ssh_target(host).unwrap_or_else(|_| host.id.clone());
                format!(
                    "tar -czf - {item_summary}{limit_note} | ssh -o ControlMaster=no {target} 'mkdir -p {dest_q} && tar -xzf -{skip_flag} -C {dest_q}'"
                )
            }
        }
        TransferMode::Rsync | TransferMode::Auto => {
            let mut flags = String::from("-avh --partial");
            if rsync_capabilities().append_verify {
                flags.push_str(" --append-verify");
            }
            if overwrite == OverwritePolicy::Skip {
                flags.push_str(" --ignore-existing");
            }
            if let Some(k) = bwlimit_kbps.filter(|&k| k > 0) {
                flags.push_str(&format!(" --bwlimit={k}"));
            }
            flags.push_str(" --progress");
            if host.kind == HostKind::LocalMac {
                format!("rsync {flags} {item_summary} {dest_q}/")
            } else {
                let target = ssh_target(host).unwrap_or_else(|_| host.id.clone());
                format!("rsync {flags} -e 'ssh -o ControlMaster=no ...' {item_summary} {target}:{dest_q}/")
            }
        }
    }
}

/// In-process token-bucket rate limiter for `TarStream` uploads.
///
/// Throttles byte throughput to `rate_bps` (bytes/sec) while polling `cancel`
/// in short slices so user cancellation is always responsive.
pub struct TokenBucket {
    rate_bps: f64,
    capacity: f64,
    tokens: f64,
    last_refill: Instant,
}

impl TokenBucket {
    pub fn from_kbps(kbps: u32) -> Option<Self> {
        if kbps == 0 {
            return None;
        }
        let rate_bps = (kbps as f64) * 1024.0;
        let capacity = (rate_bps / 4.0).clamp(STREAM_CHUNK_BYTES as f64, 512.0 * 1024.0);
        Some(Self {
            rate_bps,
            capacity,
            // Start with one chunk so initial stream start isn't stalled unnecessarily.
            tokens: (STREAM_CHUNK_BYTES as f64).min(capacity),
            last_refill: Instant::now(),
        })
    }

    /// Consume `bytes` from the bucket, sleeping asynchronously if needed.
    /// Returns `Err("已取消上傳")` immediately if `cancel` becomes true.
    pub async fn consume(&mut self, bytes: usize, cancel: &AtomicBool) -> Result<(), String> {
        let need = bytes as f64;
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err("已取消上傳".into());
            }
            let now = Instant::now();
            let elapsed = now.saturating_duration_since(self.last_refill).as_secs_f64();
            self.last_refill = now;
            self.tokens = (self.tokens + elapsed * self.rate_bps).min(self.capacity);
            if self.tokens >= need {
                self.tokens -= need;
                return Ok(());
            }
            let deficit = need - self.tokens;
            let wait_secs = deficit / self.rate_bps;
            let sleep_dur = Duration::from_secs_f64(wait_secs.min(0.04));
            tokio::time::sleep(sleep_dur).await;
        }
    }
}

/// Parsed fields from a single `rsync --progress` line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RsyncProgressSample {
    pub file_bytes: u64,
    pub file_pct: u8,
    pub speed_bps: u64,
    pub xfer_num: Option<u64>,
}

fn parse_human_number(raw: &str) -> Option<u64> {
    let cleaned = raw.trim().replace(',', "");
    if cleaned.is_empty() {
        return None;
    }
    let last = cleaned.chars().last()?;
    let (num_str, mult): (&str, f64) = match last {
        'k' | 'K' => (&cleaned[..cleaned.len() - 1], 1024.0),
        'm' | 'M' => (&cleaned[..cleaned.len() - 1], 1024.0 * 1024.0),
        'g' | 'G' => (&cleaned[..cleaned.len() - 1], 1024.0 * 1024.0 * 1024.0),
        't' | 'T' => (&cleaned[..cleaned.len() - 1], 1024.0 * 1024.0 * 1024.0 * 1024.0),
        _ => (cleaned.as_str(), 1.0),
    };
    let val = num_str.parse::<f64>().ok()?;
    if !val.is_finite() || val < 0.0 {
        return None;
    }
    Some((val * mult).round() as u64)
}

fn parse_rsync_speed_bps(token: &str) -> Option<u64> {
    let body = token.strip_suffix("/s")?;
    let (num_part, mult): (&str, f64) = if let Some(s) = body.strip_suffix("GB") {
        (s, 1024.0 * 1024.0 * 1024.0)
    } else if let Some(s) = body.strip_suffix("MB") {
        (s, 1024.0 * 1024.0)
    } else if let Some(s) = body.strip_suffix("kB").or_else(|| body.strip_suffix("KB")) {
        (s, 1024.0)
    } else if let Some(s) = body.strip_suffix('B') {
        (s, 1.0)
    } else {
        return None;
    };
    let val = num_part.trim().replace(',', "").parse::<f64>().ok()?;
    if !val.is_finite() || val < 0.0 {
        return None;
    }
    Some((val * mult).round() as u64)
}

/// Parse an `rsync --progress` status line such as:
/// `         200000 100%  404.86MB/s   00:00:00 (xfer#1, to-check=0/2)`
/// or rsync 3.x:
/// `        1.23M  45%   12.34MB/s    0:00:01 (xfr#3, to-chk=7/10)`
pub fn parse_rsync_progress_line(line: &str) -> Option<RsyncProgressSample> {
    let tokens: Vec<&str> = line.split_whitespace().collect();
    if tokens.len() < 3 {
        return None;
    }
    let pct_tok = tokens[1].strip_suffix('%')?;
    let file_pct = pct_tok.parse::<u8>().ok()?.min(100);
    let file_bytes = parse_human_number(tokens[0])?;
    let speed_bps = parse_rsync_speed_bps(tokens[2]).unwrap_or(0);
    let xfer_num = tokens.iter().find_map(|t| {
        let s = t.trim_start_matches('(').trim_end_matches([',', ')']);
        s.strip_prefix("xfer#")
            .or_else(|| s.strip_prefix("xfr#"))
            .and_then(|n| n.parse::<u64>().ok())
    });
    Some(RsyncProgressSample {
        file_bytes,
        file_pct,
        speed_bps,
        xfer_num,
    })
}

impl SystemHostBackend {
    /// Preflight an upload: scan local paths, resolve transfer mode, and run ONE
    /// single remote command over the shared SSH mux socket (or local `df` for LocalMac)
    /// to check free space and top-level name conflicts. Zero automatic retries.
    pub(crate) async fn upload_preflight(
        &self,
        host: &HostConfig,
        local_paths: &[PathBuf],
        remote_dest: &str,
        mode: TransferMode,
        bwlimit_kbps: Option<u32>,
        overwrite: OverwritePolicy,
    ) -> Result<UploadPreflight, String> {
        let dest = remote_dest.trim();
        if dest.is_empty() {
            return Err("請指定遠端目標資料夾".into());
        }
        let (total_files, total_bytes, has_dir, top_names) = scan_local_paths(local_paths)?;
        let chosen_mode = mode.resolve_mode(total_files, total_bytes, has_dir);

        let (remote_free_bytes, conflicts) = if host.kind == HostKind::LocalMac {
            let expanded_dest = self.expand_tilde(dest);
            let mut probe_dir = expanded_dest.as_path();
            while !probe_dir.exists() {
                match probe_dir.parent() {
                    Some(p) if !p.as_os_str().is_empty() => probe_dir = p,
                    _ => {
                        probe_dir = Path::new("/");
                        break;
                    }
                }
            }
            let probe_str = probe_dir.to_string_lossy().into_owned();
            let free = match self
                .run_local("df", &["-Pk", &probe_str], None, PREFLIGHT_TIMEOUT)
                .await
            {
                Ok((0, out, _)) => out.lines().last().and_then(parse_df_pk_available_bytes),
                _ => None,
            };
            let conflicts: Vec<String> = if expanded_dest.is_dir() {
                top_names
                    .iter()
                    .filter(|name| expanded_dest.join(name).exists())
                    .cloned()
                    .collect()
            } else {
                vec![]
            };
            (free, conflicts)
        } else {
            let target = ssh_target(host)?;
            let gate = mux::for_host(host);
            let _permit = gate
                .enter(host, &self.ssh_args(host))
                .await
                .map_err(|e| format!("無法透過共用 SSH 連線至「{}」：{e}", host.name))?;
            let mut ssh_args = mux::use_args(host).ok_or_else(|| {
                "無法建立安全的 SSH 共用連線控制通道（ControlPath），已中止檢查".to_string()
            })?;
            ssh_args.push(target);
            ssh_args.push(build_remote_preflight_script(dest, &top_names));
            let refs: Vec<&str> = ssh_args.iter().map(String::as_str).collect();
            let (code, out, err) = self
                .run_local("ssh", &refs, None, PREFLIGHT_TIMEOUT)
                .await
                .map_err(|e| format!("遠端上傳前檢查失敗（不自動重試）：{e}"))?;
            if code != 0 {
                let why = clean_stderr(&err, "遠端檢查回傳非零狀態");
                return Err(format!("無法檢查遠端目標目錄（exit {code}）：{why}"));
            }
            parse_preflight_output(&out)
        };

        let fits = remote_free_bytes.map_or(true, |free| free >= total_bytes);
        let mut warnings = Vec::new();
        match remote_free_bytes {
            None => warnings.push("無法偵測遠端剩餘磁碟空間，請自行確認容量充足".into()),
            Some(free) if free < total_bytes => warnings.push(format!(
                "遠端磁碟剩餘空間不足（剩餘 {}，需要 {}）",
                format_bytes(free),
                format_bytes(total_bytes)
            )),
            Some(free) if free.saturating_sub(total_bytes) < LOW_HEADROOM_WARN_BYTES => {
                warnings.push("上傳後遠端磁碟剩餘空間將低於 100 MB".into());
            }
            Some(_) => {}
        }
        if !conflicts.is_empty() {
            match overwrite {
                OverwritePolicy::Skip => warnings.push(format!(
                    "目標目錄已有 {} 個同名項目，將依設定略過不覆蓋",
                    conflicts.len()
                )),
                OverwritePolicy::Overwrite => warnings.push(format!(
                    "目標目錄已有 {} 個同名項目，將會覆蓋原有檔案",
                    conflicts.len()
                )),
            }
        }

        let command_preview =
            build_command_preview(host, local_paths, dest, chosen_mode, bwlimit_kbps, overwrite);

        Ok(UploadPreflight {
            local_paths: local_paths
                .iter()
                .map(|p| p.to_string_lossy().into_owned())
                .collect(),
            total_files,
            total_bytes,
            chosen_mode,
            remote_dest: dest.to_string(),
            remote_free_bytes,
            conflicts,
            fits,
            command_preview,
            warnings,
        })
    }

    /// Execute an upload job using either `TarStream` (single compressed stream over
    /// one shared SSH channel) or `Rsync` (resumable single rsync over the same shared
    /// ControlMaster socket). Zero automatic retries.
    pub(crate) async fn upload_run(
        &self,
        host: &HostConfig,
        job: &UploadJob,
        cancel: Arc<AtomicBool>,
        on_progress: Arc<dyn Fn(UploadProgress) + Send + Sync>,
    ) -> Result<UploadProgress, String> {
        if cancel.load(Ordering::Relaxed) {
            return Err("已取消上傳".into());
        }
        let dest = job.remote_dest.trim();
        if dest.is_empty() {
            return Err("請指定遠端目標資料夾".into());
        }
        let local_paths: Vec<PathBuf> = job.local_paths.iter().map(PathBuf::from).collect();
        let (total_files, total_bytes, has_dir, _) = scan_local_paths(&local_paths)?;
        let mode = match job.resolved_mode {
            TransferMode::Auto => job.mode.resolve_mode(total_files, total_bytes, has_dir),
            explicit => explicit,
        };

        match mode {
            TransferMode::TarStream => {
                self.run_tar_stream_upload(
                    host,
                    &local_paths,
                    dest,
                    total_files,
                    total_bytes,
                    job.bwlimit_kbps,
                    job.overwrite,
                    cancel,
                    on_progress,
                )
                .await
            }
            TransferMode::Rsync | TransferMode::Auto => {
                self.run_rsync_upload(
                    host,
                    &local_paths,
                    dest,
                    total_files,
                    total_bytes,
                    job.bwlimit_kbps,
                    job.overwrite,
                    cancel,
                    on_progress,
                )
                .await
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn run_tar_stream_upload(
        &self,
        host: &HostConfig,
        local_paths: &[PathBuf],
        remote_dest: &str,
        total_files: u64,
        total_bytes: u64,
        bwlimit_kbps: Option<u32>,
        overwrite: OverwritePolicy,
        cancel: Arc<AtomicBool>,
        on_progress: Arc<dyn Fn(UploadProgress) + Send + Sync>,
    ) -> Result<UploadProgress, String> {
        let tar_args = build_tar_source_args(local_paths)?;
        let path_env = enriched_path();

        // Keep mux permit alive for the duration of the single remote SSH channel.
        let gate;
        let _permit;
        let mut recv_cmd = if host.kind == HostKind::LocalMac {
            let expanded = self.expand_tilde(remote_dest);
            std::fs::create_dir_all(&expanded)
                .map_err(|e| format!("無法建立目標資料夾 {}：{e}", expanded.display()))?;
            let mut c = Command::new("tar");
            c.arg("-xzf").arg("-");
            if overwrite == OverwritePolicy::Skip {
                c.arg("-k");
            }
            c.arg("-C").arg(&expanded);
            c
        } else {
            let target = ssh_target(host)?;
            gate = mux::for_host(host);
            _permit = gate
                .enter(host, &self.ssh_args(host))
                .await
                .map_err(|e| format!("無法透過共用 SSH 連線至「{}」：{e}", host.name))?;
            let mut ssh_args = mux::use_args(host).ok_or_else(|| {
                "無法建立安全的 SSH 共用連線控制通道（ControlPath），已中止上傳".to_string()
            })?;
            ssh_args.push(target);
            ssh_args.push(build_tar_extract_script(remote_dest, overwrite));
            let mut c = Command::new("ssh");
            c.args(&ssh_args);
            c
        };

        recv_cmd
            .env("PATH", &path_env)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .kill_on_drop(true);

        let mut tar_cmd = Command::new("tar");
        tar_cmd
            .args(&tar_args)
            .env("PATH", &path_env)
            .env("COPYFILE_DISABLE", "1")
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);

        let mut recv_child = recv_cmd
            .spawn()
            .map_err(|e| format!("無法啟動遠端接收串流：{e}"))?;
        let mut tar_child = match tar_cmd.spawn() {
            Ok(c) => c,
            Err(e) => {
                let _ = recv_child.start_kill();
                let _ = recv_child.wait().await;
                return Err(format!("無法啟動本機 tar 打包程式：{e}"));
            }
        };

        let mut tar_stdout = tar_child
            .stdout
            .take()
            .ok_or_else(|| "無法取得 tar 輸出串流".to_string())?;
        let mut recv_stdin = recv_child
            .stdin
            .take()
            .ok_or_else(|| "無法取得接收端輸入串流".to_string())?;
        let tar_stderr_pipe = tar_child.stderr.take();
        let recv_stderr_pipe = recv_child.stderr.take();

        // Drain stderr pipes concurrently so neither child can block on a full pipe.
        let tar_err_task = tokio::spawn(async move {
            let mut buf = Vec::new();
            if let Some(mut s) = tar_stderr_pipe {
                let _ = s.read_to_end(&mut buf).await;
            }
            String::from_utf8_lossy(&buf).into_owned()
        });
        let recv_err_task = tokio::spawn(async move {
            let mut buf = Vec::new();
            if let Some(mut s) = recv_stderr_pipe {
                let _ = s.read_to_end(&mut buf).await;
            }
            String::from_utf8_lossy(&buf).into_owned()
        });

        let mut bucket = bwlimit_kbps.and_then(TokenBucket::from_kbps);
        let mut chunk = vec![0u8; STREAM_CHUNK_BYTES];
        let started = Instant::now();
        let mut last_emit = Instant::now() - PROGRESS_INTERVAL;
        let mut streamed_bytes: u64 = 0;
        let mut pump_err: Option<String> = None;

        on_progress(UploadProgress {
            files_done: 0,
            files_total: total_files,
            bytes_done: 0,
            bytes_total: total_bytes,
            pct: 0.0,
            speed_bps: 0,
        });

        loop {
            if cancel.load(Ordering::Relaxed) {
                pump_err = Some("已取消上傳".into());
                break;
            }
            let read_res = tokio::select! {
                r = tar_stdout.read(&mut chunk) => Some(r),
                _ = tokio::time::sleep(CANCEL_POLL_INTERVAL) => None,
            };
            let n = match read_res {
                None => continue,
                Some(Ok(0)) => break,
                Some(Ok(n)) => n,
                Some(Err(e)) => {
                    pump_err = Some(format!("讀取打包串流失敗：{e}"));
                    break;
                }
            };

            if let Some(ref mut tb) = bucket {
                if let Err(e) = tb.consume(n, &cancel).await {
                    pump_err = Some(e);
                    break;
                }
            }
            if cancel.load(Ordering::Relaxed) {
                pump_err = Some("已取消上傳".into());
                break;
            }

            if let Err(e) = recv_stdin.write_all(&chunk[..n]).await {
                pump_err = Some(format!("寫入上傳串流中斷：{e}"));
                break;
            }

            streamed_bytes = streamed_bytes.saturating_add(n as u64);
            if last_emit.elapsed() >= PROGRESS_INTERVAL {
                last_emit = Instant::now();
                let elapsed = started.elapsed().as_secs_f64().max(0.001);
                let speed_bps = (streamed_bytes as f64 / elapsed) as u64;
                let bytes_done = if total_bytes > 0 {
                    streamed_bytes.min(total_bytes.saturating_sub(1))
                } else {
                    0
                };
                let pct = if total_bytes > 0 {
                    ((bytes_done as f64 / total_bytes as f64) * 100.0).clamp(0.0, 99.0)
                } else {
                    50.0
                };
                let files_done = if total_bytes > 0 {
                    ((total_files as f64) * (pct / 100.0)).floor() as u64
                } else {
                    0
                };
                on_progress(UploadProgress {
                    files_done: files_done.min(total_files),
                    files_total: total_files,
                    bytes_done,
                    bytes_total: total_bytes,
                    pct,
                    speed_bps,
                });
            }
        }

        // Close stdin so receiver sees clean EOF (or tear down both on error/cancel).
        let _ = recv_stdin.shutdown().await;
        drop(recv_stdin);

        if let Some(err_msg) = pump_err {
            let _ = tar_child.start_kill();
            let _ = recv_child.start_kill();
            let _ = tar_child.wait().await;
            let _ = recv_child.wait().await;
            let recv_err = recv_err_task.await.unwrap_or_default();
            let _ = tar_err_task.await;
            if err_msg == "已取消上傳" {
                return Err(err_msg);
            }
            let detail = clean_stderr(&recv_err, &err_msg);
            return Err(format!("串流上傳失敗（不自動重試）：{detail}"));
        }

        let (tar_status, recv_status) = tokio::join!(tar_child.wait(), recv_child.wait());
        let tar_err = tar_err_task.await.unwrap_or_default();
        let recv_err = recv_err_task.await.unwrap_or_default();

        if cancel.load(Ordering::Relaxed) {
            return Err("已取消上傳".into());
        }

        let tar_ok = tar_status
            .map_err(|e| format!("等待本機 tar 結束失敗：{e}"))?
            .success();
        let recv_ok = recv_status
            .map_err(|e| format!("等待遠端接收結束失敗：{e}"))?
            .success();

        if !recv_ok {
            let why = clean_stderr(&recv_err, "遠端解包或連線異常中斷");
            return Err(format!("遠端接收串流失敗（不自動重試）：{why}"));
        }
        if !tar_ok {
            let why = clean_stderr(&tar_err, "本機打包程序失敗");
            return Err(format!("本機打包失敗（不自動重試）：{why}"));
        }

        let elapsed = started.elapsed().as_secs_f64().max(0.001);
        let speed_bps = (total_bytes.max(streamed_bytes) as f64 / elapsed) as u64;
        let done = UploadProgress {
            files_done: total_files,
            files_total: total_files,
            bytes_done: total_bytes,
            bytes_total: total_bytes,
            pct: 100.0,
            speed_bps,
        };
        on_progress(done.clone());
        Ok(done)
    }

    #[allow(clippy::too_many_arguments)]
    async fn run_rsync_upload(
        &self,
        host: &HostConfig,
        local_paths: &[PathBuf],
        remote_dest: &str,
        total_files: u64,
        total_bytes: u64,
        bwlimit_kbps: Option<u32>,
        overwrite: OverwritePolicy,
        cancel: Arc<AtomicBool>,
        on_progress: Arc<dyn Fn(UploadProgress) + Send + Sync>,
    ) -> Result<UploadProgress, String> {
        let caps = rsync_capabilities();

        // Keep mux permit alive while preparing remote dir and running rsync over the single ControlMaster socket.
        let gate;
        let _permit;
        let (remote_mux_ssh, dest_arg) = if host.kind == HostKind::LocalMac {
            let expanded = self.expand_tilde(remote_dest);
            std::fs::create_dir_all(&expanded)
                .map_err(|e| format!("無法建立目標資料夾 {}：{e}", expanded.display()))?;
            let s = expanded.to_string_lossy();
            (None, format!("{}/", s.trim_end_matches('/')))
        } else {
            let target = ssh_target(host)?;
            gate = mux::for_host(host);
            _permit = gate
                .enter(host, &self.ssh_args(host))
                .await
                .map_err(|e| format!("無法透過共用 SSH 連線至「{}」：{e}", host.name))?;
            let mux_args = mux::use_args(host).ok_or_else(|| {
                "無法建立安全的 SSH 共用連線控制通道（ControlPath），已中止上傳".to_string()
            })?;
            if cancel.load(Ordering::Relaxed) {
                return Err("已取消上傳".into());
            }

            // Prepare remote directory safely via POSIX-quoted `mkdir -p` over the SAME mux socket
            // (never via `--rsync-path`, which macOS openrsync strips quotes from). Zero retry.
            let mut mkdir_args = mux_args.clone();
            mkdir_args.push(target.clone());
            mkdir_args.push(build_remote_mkdir_script(remote_dest));
            let mkdir_refs: Vec<&str> = mkdir_args.iter().map(String::as_str).collect();
            let (code, _, err) = self
                .run_local("ssh", &mkdir_refs, None, PREFLIGHT_TIMEOUT)
                .await
                .map_err(|e| format!("建立遠端目標目錄失敗（不自動重試）：{e}"))?;
            if code != 0 {
                let why = clean_stderr(&err, "遠端建立目錄失敗");
                return Err(format!("無法建立遠端目標目錄（exit {code}，不自動重試）：{why}"));
            }
            if cancel.load(Ordering::Relaxed) {
                return Err("已取消上傳".into());
            }

            let rsh = format_rsync_mux_ssh(&mux_args);
            let dest_q = shell_quote_path(remote_dest);
            (Some(rsh), format!("{target}:{dest_q}/"))
        };

        let args = build_rsync_args(
            local_paths,
            dest_arg,
            bwlimit_kbps,
            overwrite,
            remote_mux_ssh.as_deref(),
            caps,
        );

        let mut cmd = Command::new("rsync");
        cmd.args(&args)
            .env("PATH", enriched_path())
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);

        let mut child = cmd
            .spawn()
            .map_err(|e| format!("無法啟動 rsync：{e}"))?;

        let mut stdout = child
            .stdout
            .take()
            .ok_or_else(|| "無法取得 rsync 輸出".to_string())?;
        let stderr_pipe = child.stderr.take();
        let err_task = tokio::spawn(async move {
            let mut buf = Vec::new();
            if let Some(mut s) = stderr_pipe {
                let _ = s.read_to_end(&mut buf).await;
            }
            String::from_utf8_lossy(&buf).into_owned()
        });

        let started = Instant::now();
        let mut last_emit = Instant::now() - PROGRESS_INTERVAL;
        let mut completed_bytes: u64 = 0;
        let mut current_file_bytes: u64;
        let mut files_done: u64 = 0;
        let mut last_speed_bps: u64 = 0;
        let mut line_buf = String::new();
        let mut read_buf = [0u8; 4096];

        on_progress(UploadProgress {
            files_done: 0,
            files_total: total_files,
            bytes_done: 0,
            bytes_total: total_bytes,
            pct: 0.0,
            speed_bps: 0,
        });

        let mut cancelled = false;
        loop {
            if cancel.load(Ordering::Relaxed) {
                cancelled = true;
                break;
            }
            let read_res = tokio::select! {
                r = stdout.read(&mut read_buf) => Some(r),
                _ = tokio::time::sleep(CANCEL_POLL_INTERVAL) => None,
            };
            let n = match read_res {
                None => continue,
                Some(Ok(0)) => break,
                Some(Ok(n)) => n,
                Some(Err(_)) => break,
            };

            let chunk_str = String::from_utf8_lossy(&read_buf[..n]);
            for ch in chunk_str.chars() {
                if ch == '\r' || ch == '\n' {
                    if let Some(sample) = parse_rsync_progress_line(&line_buf) {
                        last_speed_bps = sample.speed_bps;
                        if sample.xfer_num.is_some() || sample.file_pct == 100 {
                            if sample.xfer_num.is_some() {
                                completed_bytes = completed_bytes.saturating_add(sample.file_bytes);
                                current_file_bytes = 0;
                                if let Some(xf) = sample.xfer_num {
                                    files_done = files_done.max(xf);
                                }
                            } else {
                                current_file_bytes = sample.file_bytes;
                            }
                        } else {
                            current_file_bytes = sample.file_bytes;
                        }
                        if last_emit.elapsed() >= PROGRESS_INTERVAL {
                            last_emit = Instant::now();
                            let bytes_done = completed_bytes
                                .saturating_add(current_file_bytes)
                                .min(total_bytes);
                            let pct = if total_bytes > 0 {
                                ((bytes_done as f64 / total_bytes as f64) * 100.0).clamp(0.0, 99.0)
                            } else {
                                50.0
                            };
                            on_progress(UploadProgress {
                                files_done: files_done.min(total_files),
                                files_total: total_files,
                                bytes_done,
                                bytes_total: total_bytes,
                                pct,
                                speed_bps: last_speed_bps,
                            });
                        }
                    }
                    line_buf.clear();
                } else {
                    line_buf.push(ch);
                }
            }
        }

        if cancelled || cancel.load(Ordering::Relaxed) {
            let _ = child.start_kill();
            let _ = child.wait().await;
            let _ = err_task.await;
            return Err("已取消上傳".into());
        }

        let status = child
            .wait()
            .await
            .map_err(|e| format!("等待 rsync 結束失敗：{e}"))?;
        let stderr_text = err_task.await.unwrap_or_default();

        if !status.success() {
            let code = status.code().unwrap_or(-1);
            let why = clean_stderr(&stderr_text, "rsync 傳輸異常中斷");
            return Err(format!("rsync 上傳失敗（exit {code}，不自動重試）：{why}"));
        }

        let elapsed = started.elapsed().as_secs_f64().max(0.001);
        let speed_bps = if last_speed_bps > 0 {
            last_speed_bps
        } else {
            (total_bytes as f64 / elapsed) as u64
        };
        let done = UploadProgress {
            files_done: total_files,
            files_total: total_files,
            bytes_done: total_bytes,
            bytes_total: total_bytes,
            pct: 100.0,
            speed_bps,
        };
        on_progress(done.clone());
        Ok(done)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lb_core::traits::HostBackend;
    use lb_core::upload::UploadStatus;
    use std::sync::Mutex;

    fn local_mac_host() -> HostConfig {
        lb_core::fake::sample_hosts()[0].clone()
    }

    fn make_job(
        host: &HostConfig,
        local_paths: &[PathBuf],
        remote_dest: &Path,
        mode: TransferMode,
        bwlimit_kbps: Option<u32>,
        overwrite: OverwritePolicy,
    ) -> UploadJob {
        UploadJob {
            id: "up_test".into(),
            host_id: host.id.clone(),
            host_name: host.name.clone(),
            local_paths: local_paths
                .iter()
                .map(|p| p.to_string_lossy().into_owned())
                .collect(),
            remote_dest: remote_dest.to_string_lossy().into_owned(),
            mode,
            resolved_mode: mode,
            bwlimit_kbps,
            scheduled_at: None,
            overwrite,
            status: UploadStatus::Running,
            created_at: "2026-12-29T00:00:00Z".into(),
            started_at: Some("2026-12-29T00:00:01Z".into()),
            ended_at: None,
            progress: UploadProgress::default(),
            error: None,
            command_preview: String::new(),
        }
    }

    #[test]
    fn parses_df_pk_and_preflight_sections() {
        let mac_line = "/dev/disk3s5 976490576 412000000 500000000 46% /System/Volumes/Data";
        assert_eq!(parse_df_pk_available_bytes(mac_line), Some(500_000_000 * 1024));

        let spaced_fs = "nas volume 1048576 2048 1046528 1% /mnt/my data";
        assert_eq!(parse_df_pk_available_bytes(spaced_fs), Some(1_046_528 * 1024));

        let out = "__DF__\n/dev/sda1 1000 200 800 20% /data\n__CONFLICTS__\nfoo.txt\nmy dir\n";
        let (free, conflicts) = parse_preflight_output(out);
        assert_eq!(free, Some(800 * 1024));
        assert_eq!(conflicts, vec!["foo.txt".to_string(), "my dir".to_string()]);
    }

    #[test]
    fn parses_openrsync_and_rsync3_progress_lines() {
        let openrsync = "         200000 100%  404.86MB/s   00:00:00 (xfer#1, to-check=0/2)";
        let s1 = parse_rsync_progress_line(openrsync).unwrap();
        assert_eq!(s1.file_bytes, 200_000);
        assert_eq!(s1.file_pct, 100);
        assert!(s1.speed_bps > 400 * 1024 * 1024);
        assert_eq!(s1.xfer_num, Some(1));

        let rsync3 = "        1.50M  45%   12.50kB/s    0:00:05 (xfr#3, to-chk=7/10)";
        let s2 = parse_rsync_progress_line(rsync3).unwrap();
        assert_eq!(s2.file_bytes, (1.5 * 1024.0 * 1024.0) as u64);
        assert_eq!(s2.file_pct, 45);
        assert_eq!(s2.speed_bps, (12.5 * 1024.0) as u64);
        assert_eq!(s2.xfer_num, Some(3));

        assert!(parse_rsync_progress_line("Transfer starting: 2 files").is_none());
    }

    #[test]
    fn remote_scripts_quote_paths_safely_and_rsync_uses_mux_only() {
        let pre = build_remote_preflight_script(
            "~/data/it's $(rm -rf /)",
            &["a b.txt".into(), "x'$(id)".into()],
        );
        assert!(pre.contains("DEST=\"$HOME\"/'data/it'\\''s $(rm -rf /)'"), "{pre}");
        assert!(pre.contains("'a b.txt'"), "{pre}");
        assert!(pre.contains("'x'\\''$(id)'"), "{pre}");

        let skip_tar = build_tar_extract_script("~/out dir", OverwritePolicy::Skip);
        assert!(skip_tar.contains("--skip-old-files"));
        assert!(skip_tar.contains("-k"));
        assert!(skip_tar.contains("\"$HOME\"/'out dir'"));

        let ow_tar = build_tar_extract_script("/tmp/my'dest", OverwritePolicy::Overwrite);
        assert!(ow_tar.contains("mkdir -p '/tmp/my'\\''dest' && tar -xzf - -C '/tmp/my'\\''dest'"));

        let host = lb_core::fake::sample_hosts()[1].clone();
        let mux_args = mux::use_args(&host).unwrap();
        let rsh = format_rsync_mux_ssh(&mux_args);
        assert!(rsh.starts_with("ssh "));
        assert!(rsh.contains("BatchMode=yes"));
        assert!(rsh.contains("ControlMaster=no"));
        assert!(rsh.contains("ControlPath="));
        assert!(rsh.contains("ProxyCommand=false"));
        assert!(!rsh.contains("scp"));

        // Safe remote mkdir quoting (hostile semicolons, spaces, apostrophes)
        assert_eq!(
            build_remote_mkdir_script("~/a b; echo PWNED"),
            "mkdir -p \"$HOME\"/'a b; echo PWNED'"
        );
        assert_eq!(
            build_remote_mkdir_script("/data/it's $(id)"),
            "mkdir -p '/data/it'\\''s $(id)'"
        );

        // Rsync arg builder MUST NEVER pass `--rsync-path` with user paths; passes `--old-args` when supported.
        let hostile_dest = format!("ellrin@gpu:{}/", shell_quote_path("~/a b; echo PWNED"));
        let args_rsync3 = build_rsync_args(
            &[PathBuf::from("/tmp/src_dir/")],
            hostile_dest.clone(),
            Some(5120),
            OverwritePolicy::Skip,
            Some(&rsh),
            RsyncCapabilities {
                append_verify: true,
                old_args: true,
            },
        );
        assert!(!args_rsync3.iter().any(|a| a.contains("--rsync-path")), "{args_rsync3:?}");
        assert!(args_rsync3.contains(&"--append-verify".to_string()));
        assert!(args_rsync3.contains(&"--old-args".to_string()));
        assert!(args_rsync3.contains(&"--ignore-existing".to_string()));
        assert!(args_rsync3.contains(&"--bwlimit=5120".to_string()));
        assert!(args_rsync3.contains(&rsh));
        assert!(args_rsync3.contains(&"/tmp/src_dir".to_string()));

        let args_openrsync = build_rsync_args(
            &[PathBuf::from("/tmp/file.bin")],
            hostile_dest,
            None,
            OverwritePolicy::Overwrite,
            Some(&rsh),
            RsyncCapabilities {
                append_verify: false,
                old_args: false,
            },
        );
        assert!(!args_openrsync.iter().any(|a| a.contains("--rsync-path")));
        assert!(!args_openrsync.contains(&"--append-verify".to_string()));
        assert!(!args_openrsync.contains(&"--old-args".to_string()));
        assert!(!args_openrsync.contains(&"--ignore-existing".to_string()));
    }

    #[tokio::test]
    async fn token_bucket_throttles_and_respects_cancel() {
        // 64 KB/s with initial burst of 64 KiB -> first 64 KiB passes immediately,
        // next 16 KiB must wait ~250ms.
        let mut tb = TokenBucket::from_kbps(64).unwrap();
        let cancel = AtomicBool::new(false);
        tb.consume(64 * 1024, &cancel).await.unwrap();
        let t0 = Instant::now();
        tb.consume(16 * 1024, &cancel).await.unwrap();
        assert!(
            t0.elapsed() >= Duration::from_millis(180),
            "expected throttle delay, got {:?}",
            t0.elapsed()
        );

        // Pre-cancelled fails immediately.
        cancel.store(true, Ordering::Relaxed);
        let err = tb.consume(16 * 1024, &cancel).await.unwrap_err();
        assert!(err.contains("取消"));
    }

    #[tokio::test]
    async fn local_tar_stream_upload_handles_multi_parent_skip_overwrite_and_progress() {
        let tmp = tempfile::tempdir().unwrap();
        let src1 = tmp.path().join("src1");
        let src2 = tmp.path().join("src2");
        let dst = tmp.path().join("dest/nested");
        std::fs::create_dir_all(src1.join("batch/sub")).unwrap();
        std::fs::create_dir_all(&src2).unwrap();
        std::fs::write(src1.join("batch/a.txt"), "NEW_A").unwrap();
        std::fs::write(src1.join("batch/sub/b.txt"), "NEW_B").unwrap();
        std::fs::write(src2.join("single.bin"), vec![42u8; 4096]).unwrap();

        // Pre-populate conflicting file in dest to verify Skip vs Overwrite.
        std::fs::create_dir_all(dst.join("batch")).unwrap();
        std::fs::write(dst.join("batch/a.txt"), "KEEP_OLD").unwrap();

        let backend = SystemHostBackend::with_ssh_dir(tmp.path().join("ssh"));
        let mac = local_mac_host();
        let sources = vec![src1.join("batch"), src2.join("single.bin")];

        // Preflight detects conflict and local disk space.
        let pre = backend
            .preflight_upload(
                &mac,
                &sources,
                dst.to_str().unwrap(),
                TransferMode::TarStream,
                None,
                OverwritePolicy::Skip,
            )
            .await
            .unwrap();
        assert_eq!(pre.total_files, 3);
        assert_eq!(pre.chosen_mode, TransferMode::TarStream);
        assert_eq!(pre.conflicts, vec!["batch".to_string()]);
        assert!(pre.remote_free_bytes.is_some());
        assert!(pre.fits);

        // Upload with OverwritePolicy::Skip preserves KEEP_OLD while extracting new files.
        let seen = Arc::new(Mutex::new(Vec::<UploadProgress>::new()));
        let seen_cb = Arc::clone(&seen);
        let job_skip = make_job(&mac, &sources, &dst, TransferMode::TarStream, None, OverwritePolicy::Skip);
        let done = backend
            .run_upload(
                &mac,
                &job_skip,
                Arc::new(AtomicBool::new(false)),
                Arc::new(move |p| seen_cb.lock().unwrap().push(p)),
            )
            .await
            .unwrap();
        assert_eq!(done.pct, 100.0);
        assert_eq!(done.files_done, 3);
        assert!(!seen.lock().unwrap().is_empty());
        assert_eq!(std::fs::read_to_string(dst.join("batch/a.txt")).unwrap(), "KEEP_OLD");
        assert_eq!(std::fs::read_to_string(dst.join("batch/sub/b.txt")).unwrap(), "NEW_B");
        assert_eq!(std::fs::read(dst.join("single.bin")).unwrap().len(), 4096);

        // Upload with OverwritePolicy::Overwrite replaces KEEP_OLD with NEW_A.
        let job_ow = make_job(
            &mac,
            &sources,
            &dst,
            TransferMode::TarStream,
            None,
            OverwritePolicy::Overwrite,
        );
        backend
            .run_upload(
                &mac,
                &job_ow,
                Arc::new(AtomicBool::new(false)),
                Arc::new(|_| {}),
            )
            .await
            .unwrap();
        assert_eq!(std::fs::read_to_string(dst.join("batch/a.txt")).unwrap(), "NEW_A");
    }

    #[tokio::test]
    async fn local_rsync_upload_handles_skip_overwrite_and_progress() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("src");
        let dst = tmp.path().join("dst");
        std::fs::create_dir_all(src.join("folder")).unwrap();
        std::fs::create_dir_all(dst.join("folder")).unwrap();
        std::fs::write(src.join("folder/keep.txt"), "NEW_CONTENT_UPDATED").unwrap();
        std::fs::write(src.join("folder/added.txt"), vec![7u8; 8192]).unwrap();
        std::fs::write(dst.join("folder/keep.txt"), "OLD_CONTENT").unwrap();

        let backend = SystemHostBackend::with_ssh_dir(tmp.path().join("ssh"));
        let mac = local_mac_host();
        let sources = vec![src.join("folder")];

        let seen = Arc::new(Mutex::new(Vec::<UploadProgress>::new()));
        let seen_cb = Arc::clone(&seen);
        let job_skip = make_job(&mac, &sources, &dst, TransferMode::Rsync, Some(50_000), OverwritePolicy::Skip);
        let done = backend
            .run_upload(
                &mac,
                &job_skip,
                Arc::new(AtomicBool::new(false)),
                Arc::new(move |p| seen_cb.lock().unwrap().push(p)),
            )
            .await
            .unwrap();
        assert_eq!(done.pct, 100.0);
        assert_eq!(done.files_done, 2);
        assert!(!seen.lock().unwrap().is_empty());
        assert_eq!(std::fs::read_to_string(dst.join("folder/keep.txt")).unwrap(), "OLD_CONTENT");
        assert_eq!(std::fs::read(dst.join("folder/added.txt")).unwrap().len(), 8192);

        let job_ow = make_job(&mac, &sources, &dst, TransferMode::Rsync, None, OverwritePolicy::Overwrite);
        backend
            .run_upload(
                &mac,
                &job_ow,
                Arc::new(AtomicBool::new(false)),
                Arc::new(|_| {}),
            )
            .await
            .unwrap();
        assert_eq!(
            std::fs::read_to_string(dst.join("folder/keep.txt")).unwrap(),
            "NEW_CONTENT_UPDATED"
        );
    }

    #[tokio::test]
    async fn upload_cancellation_stops_tar_stream_and_rsync_cleanly() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("big.bin");
        let dst = tmp.path().join("dst");
        // Incompressible pseudo-random bytes so gzipped stream stays ~512 KiB and triggers rate limiter.
        let mut data = vec![0u8; 512 * 1024];
        let mut state: u64 = 0x1234_5678_9abc_def0;
        for b in &mut data {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
            *b = (state >> 32) as u8;
        }
        std::fs::write(&src, &data).unwrap();

        let backend = SystemHostBackend::with_ssh_dir(tmp.path().join("ssh"));
        let mac = local_mac_host();

        // Cancel TarStream mid-flight while rate-limited to 32 KB/s.
        let cancel = Arc::new(AtomicBool::new(false));
        let c2 = Arc::clone(&cancel);
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(80)).await;
            c2.store(true, Ordering::Relaxed);
        });
        let job_tar = make_job(&mac, &[src.clone()], &dst, TransferMode::TarStream, Some(32), OverwritePolicy::Overwrite);
        let err = backend
            .run_upload(&mac, &job_tar, cancel, Arc::new(|_| {}))
            .await
            .unwrap_err();
        assert!(err.contains("取消"), "{err}");

        // Pre-cancelled Rsync fails immediately without transferring.
        let job_rsync = make_job(&mac, &[src], &dst, TransferMode::Rsync, None, OverwritePolicy::Overwrite);
        let err = backend
            .run_upload(&mac, &job_rsync, Arc::new(AtomicBool::new(true)), Arc::new(|_| {}))
            .await
            .unwrap_err();
        assert!(err.contains("取消"), "{err}");
    }

    #[tokio::test]
    async fn remote_host_without_address_fails_immediately_with_zero_network() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("a.txt");
        std::fs::write(&src, "hi").unwrap();
        let backend = SystemHostBackend::with_ssh_dir(tmp.path().join("ssh"));
        let mut remote = lb_core::fake::sample_hosts()[1].clone();
        remote.address = String::new();

        let err = backend
            .preflight_upload(&remote, &[src.clone()], "~/dest", TransferMode::Auto, None, OverwritePolicy::Skip)
            .await
            .unwrap_err();
        assert!(err.contains("位址"), "{err}");

        let job = make_job(&remote, &[src], Path::new("~/dest"), TransferMode::TarStream, None, OverwritePolicy::Skip);
        let err = backend
            .run_upload(&remote, &job, Arc::new(AtomicBool::new(false)), Arc::new(|_| {}))
            .await
            .unwrap_err();
        assert!(err.contains("位址"), "{err}");
    }
}
