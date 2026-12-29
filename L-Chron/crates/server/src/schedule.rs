//! macOS background schedule (`com.loreforge.lorechron.due.plist`, LaunchAgent) for running
//! `lorechron-cli due` every 15 minutes (N-018, mirroring `scripts/install-chron-schedule.sh`).
//!
//! All `launchctl` / `id` invocations go through [`Runner`]: [`Launchctl`] on macOS in normal
//! runs, [`IsolatedRunner`] or a test fake in tests. Tests never invoke real `launchctl`.

use serde::Serialize;
use std::path::{Path, PathBuf};

/// LaunchAgent label (matches `scripts/install-chron-schedule.sh`).
pub const LABEL: &str = "com.loreforge.lorechron.due";
/// Interval in seconds (15 minutes).
pub const INTERVAL_SECS: u64 = 900;

/// Runs `launchctl` and queries the current numeric UID.
pub trait Runner: Send + Sync {
    /// True when launchd is reachable on this host (macOS).
    fn available(&self) -> bool;
    /// Current user numeric UID for the `gui/<uid>` launchd domain.
    fn uid(&self) -> Result<String, String>;
    /// Execute `launchctl <args>`, returning stdout on success or an error message.
    fn launchctl(&self, args: &[&str]) -> Result<String, String>;
}

/// Real `launchctl` runner (macOS only).
pub struct Launchctl;

impl Runner for Launchctl {
    fn available(&self) -> bool {
        cfg!(target_os = "macos")
    }

    fn uid(&self) -> Result<String, String> {
        if !self.available() {
            return Err("背景排程目前僅支援 macOS".into());
        }
        let out = std::process::Command::new("id")
            .arg("-u")
            .output()
            .map_err(|e| format!("無法取得使用者編號：{e}"))?;
        if !out.status.success() {
            return Err(format!("無法取得使用者編號：{}", String::from_utf8_lossy(&out.stderr).trim()));
        }
        let uid = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if uid.is_empty() || !uid.chars().all(|c| c.is_ascii_digit()) {
            return Err("使用者編號格式異常".into());
        }
        Ok(uid)
    }

    fn launchctl(&self, args: &[&str]) -> Result<String, String> {
        if !self.available() {
            return Err("背景排程目前僅支援 macOS".into());
        }
        let out = std::process::Command::new("launchctl")
            .args(args)
            .output()
            .map_err(|e| format!("無法執行 launchctl：{e}"))?;
        if out.status.success() {
            Ok(String::from_utf8_lossy(&out.stdout).into_owned())
        } else {
            let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
            let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
            let detail = if !err.is_empty() { err } else { stdout };
            Err(if detail.is_empty() {
                format!("launchctl {} 失敗", args.first().copied().unwrap_or(""))
            } else {
                format!("launchctl 失敗：{detail}")
            })
        }
    }
}

/// In-memory no-op runner used when `AppState.isolated` is true (never touches real `launchctl`).
pub struct IsolatedRunner;

impl Runner for IsolatedRunner {
    fn available(&self) -> bool {
        true
    }
    fn uid(&self) -> Result<String, String> {
        Ok("501".into())
    }
    fn launchctl(&self, _args: &[&str]) -> Result<String, String> {
        Ok(String::new())
    }
}

/// Paths used to render and install the LaunchAgent plist.
#[derive(Clone, Debug)]
pub struct Config {
    /// Directory containing `com.loreforge.lorechron.due.plist` (`~/Library/LaunchAgents`).
    pub launch_agents: PathBuf,
    /// Stable copy of `lorechron-cli` outside `target/` (`~/Library/Application Support/LoreChron/bin/lorechron-cli`).
    pub bin_path: PathBuf,
    /// Candidate binary locations copied to `bin_path` if `bin_path` does not exist yet.
    pub candidate_bins: Vec<PathBuf>,
    /// `WorkingDirectory` written to the plist.
    pub working_dir: PathBuf,
    /// `StandardOutPath` and `StandardErrorPath` written to the plist.
    pub log_file: PathBuf,
}

impl Config {
    pub fn plist_path(&self) -> PathBuf {
        self.launch_agents.join(crate::SCHEDULE_PLIST)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct InstallReport {
    pub plist: PathBuf,
    pub bin: PathBuf,
    pub interval_secs: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct UninstallReport {
    pub plist: PathBuf,
    pub removed: bool,
}

/// Escape text for inclusion inside a plist XML `<string>` element.
pub fn xml_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            _ => out.push(ch),
        }
    }
    out
}

/// Render the `com.loreforge.lorechron.due.plist` XML matching `scripts/install-chron-schedule.sh`.
pub fn render_plist(cfg: &Config) -> String {
    let bin = xml_escape(&cfg.bin_path.to_string_lossy());
    let work = xml_escape(&cfg.working_dir.to_string_lossy());
    let log = xml_escape(&cfg.log_file.to_string_lossy());
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>{LABEL}</string>
  <key>ProgramArguments</key>
  <array>
    <string>{bin}</string>
    <string>due</string>
  </array>
  <key>WorkingDirectory</key>
  <string>{work}</string>
  <key>EnvironmentVariables</key>
  <dict>
    <key>PATH</key>
    <string>/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin:/usr/sbin:/sbin</string>
  </dict>
  <key>StartInterval</key>
  <integer>{INTERVAL_SECS}</integer>
  <key>ProcessType</key>
  <string>Background</string>
  <key>LowPriorityIO</key>
  <true/>
  <key>StandardOutPath</key>
  <string>{log}</string>
  <key>StandardErrorPath</key>
  <string>{log}</string>
</dict>
</plist>
"#
    )
}

/// True when the LaunchAgent plist file exists in `launch_agents`.
pub fn is_installed(launch_agents: &Path) -> bool {
    launch_agents.join(crate::SCHEDULE_PLIST).is_file()
}

/// Ensure `cfg.bin_path` exists by copying the first available candidate outside `target/`
/// (cleaning `target/` must not stop the scheduled job).
fn ensure_cli_binary(cfg: &Config) -> Result<(), String> {
    if cfg.bin_path.is_file() {
        return Ok(());
    }
    let Some(src) = cfg.candidate_bins.iter().find(|p| p.is_file()) else {
        return Err("找不到 lorechron-cli 執行檔，請先建置或安裝 L-Chron CLI".into());
    };
    if let Some(parent) = cfg.bin_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("建立排程執行檔目錄失敗：{e}"))?;
    }
    let tmp = cfg.bin_path.with_extension("new");
    std::fs::copy(src, &tmp).map_err(|e| format!("複製 lorechron-cli 失敗：{e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if let Ok(meta) = std::fs::metadata(&tmp) {
            let mut perms = meta.permissions();
            perms.set_mode(perms.mode() | 0o755);
            let _ = std::fs::set_permissions(&tmp, perms);
        }
    }
    std::fs::rename(&tmp, &cfg.bin_path).map_err(|e| format!("安裝 lorechron-cli 失敗：{e}"))?;
    Ok(())
}

/// Write `com.loreforge.lorechron.due.plist` and load it with `launchctl bootstrap`.
pub fn install(cfg: &Config, runner: &dyn Runner) -> Result<InstallReport, String> {
    if !runner.available() {
        return Err("背景排程目前僅支援 macOS".into());
    }
    ensure_cli_binary(cfg)?;
    std::fs::create_dir_all(&cfg.launch_agents).map_err(|e| format!("建立 LaunchAgents 目錄失敗：{e}"))?;
    if let Some(log_dir) = cfg.log_file.parent() {
        std::fs::create_dir_all(log_dir).map_err(|e| format!("建立排程紀錄目錄失敗：{e}"))?;
    }

    let plist_path = cfg.plist_path();
    let tmp_path = plist_path.with_extension("plist.new");
    let xml = render_plist(cfg);
    std::fs::write(&tmp_path, xml).map_err(|e| format!("寫入排程設定檔失敗：{e}"))?;
    std::fs::rename(&tmp_path, &plist_path).map_err(|e| format!("更新排程設定檔失敗：{e}"))?;

    let uid = runner.uid().inspect_err(|_| {
        let _ = std::fs::remove_file(&plist_path);
    })?;
    let domain = format!("gui/{uid}");
    let service = format!("{domain}/{LABEL}");
    let plist_str = plist_path.to_string_lossy().to_string();

    // Unload any previous instance (not loaded yet is expected and ignored).
    let _ = runner.launchctl(&["bootout", &domain, &plist_str]);
    if let Err(e) = runner.launchctl(&["bootstrap", &domain, &plist_str]) {
        let _ = std::fs::remove_file(&plist_path);
        return Err(format!("載入背景排程失敗：{e}"));
    }
    if let Err(e) = runner.launchctl(&["print", &service]) {
        let _ = runner.launchctl(&["bootout", &domain, &plist_str]);
        let _ = std::fs::remove_file(&plist_path);
        return Err(format!("背景排程未正確啟動：{e}"));
    }

    Ok(InstallReport {
        plist: plist_path,
        bin: cfg.bin_path.clone(),
        interval_secs: INTERVAL_SECS,
    })
}

/// Unload the LaunchAgent and delete `com.loreforge.lorechron.due.plist` (idempotent).
pub fn uninstall(cfg: &Config, runner: &dyn Runner) -> Result<UninstallReport, String> {
    if !runner.available() {
        return Err("背景排程目前僅支援 macOS".into());
    }
    let plist_path = cfg.plist_path();
    let uid = runner.uid()?;
    let domain = format!("gui/{uid}");
    let service = format!("{domain}/{LABEL}");
    let plist_str = plist_path.to_string_lossy().to_string();

    if plist_path.is_file() {
        let _ = runner.launchctl(&["bootout", &domain, &plist_str]);
    } else {
        let _ = runner.launchctl(&["bootout", &service]);
    }

    let removed = if plist_path.is_file() {
        std::fs::remove_file(&plist_path).map_err(|e| format!("移除排程設定檔失敗：{e}"))?;
        true
    } else {
        false
    };

    Ok(UninstallReport { plist: plist_path, removed })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    struct Fake {
        available: bool,
        uid: String,
        fail_on: Option<String>,
        calls: Mutex<Vec<Vec<String>>>,
    }

    impl Fake {
        fn new() -> Self {
            Self { available: true, uid: "501".into(), fail_on: None, calls: Mutex::new(vec![]) }
        }
        fn calls(&self) -> Vec<Vec<String>> {
            self.calls.lock().unwrap().clone()
        }
    }

    impl Runner for Fake {
        fn available(&self) -> bool {
            self.available
        }
        fn uid(&self) -> Result<String, String> {
            Ok(self.uid.clone())
        }
        fn launchctl(&self, args: &[&str]) -> Result<String, String> {
            self.calls.lock().unwrap().push(args.iter().map(|s| (*s).to_string()).collect());
            if let Some(sub) = &self.fail_on
                && args.first().copied() == Some(sub.as_str())
            {
                return Err(format!("mock failure on {sub}"));
            }
            Ok(String::new())
        }
    }

    fn cfg_in(dir: &Path) -> Config {
        Config {
            launch_agents: dir.join("LaunchAgents"),
            bin_path: dir.join("app-support/bin/lorechron-cli"),
            candidate_bins: vec![],
            working_dir: dir.join("repo"),
            log_file: dir.join("logs/due.log"),
        }
    }

    #[test]
    fn render_plist_escapes_xml_and_matches_contract() {
        let cfg = Config {
            launch_agents: PathBuf::from("/tmp/la"),
            bin_path: PathBuf::from("/tmp/a&b/lorechron-cli"),
            candidate_bins: vec![],
            working_dir: PathBuf::from("/tmp/<work>"),
            log_file: PathBuf::from("/tmp/due.log"),
        };
        let xml = render_plist(&cfg);
        assert!(xml.contains("<string>com.loreforge.lorechron.due</string>"));
        assert!(xml.contains("<string>/tmp/a&amp;b/lorechron-cli</string>"));
        assert!(xml.contains("<string>due</string>"));
        assert!(xml.contains("<string>/tmp/&lt;work&gt;</string>"));
        assert!(xml.contains("<integer>900</integer>"));
    }

    #[test]
    fn install_copies_candidate_writes_plist_and_bootstraps() {
        let dir = tempfile::tempdir().unwrap();
        let src_bin = dir.path().join("built/lorechron-cli");
        std::fs::create_dir_all(src_bin.parent().unwrap()).unwrap();
        std::fs::write(&src_bin, b"#!/bin/sh\necho due\n").unwrap();

        let mut cfg = cfg_in(dir.path());
        cfg.candidate_bins = vec![src_bin];
        let fake = Fake::new();

        let rep = install(&cfg, &fake).unwrap();
        assert_eq!(rep.interval_secs, 900);
        assert!(cfg.bin_path.is_file());
        assert!(is_installed(&cfg.launch_agents));
        let xml = std::fs::read_to_string(&rep.plist).unwrap();
        assert!(xml.contains(&cfg.bin_path.to_string_lossy().to_string()));

        let calls = fake.calls();
        assert_eq!(calls.len(), 3);
        assert_eq!(calls[0][0], "bootout");
        assert_eq!(calls[1][0], "bootstrap");
        assert_eq!(calls[1][1], "gui/501");
        assert_eq!(calls[2], vec!["print", "gui/501/com.loreforge.lorechron.due"]);
    }

    #[test]
    fn install_fails_clearly_when_cli_binary_missing() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = cfg_in(dir.path());
        let fake = Fake::new();

        let err = install(&cfg, &fake).unwrap_err();
        assert!(err.contains("lorechron-cli"), "{err}");
        assert!(!is_installed(&cfg.launch_agents));
        assert!(fake.calls().is_empty());
    }

    #[test]
    fn install_cleans_up_plist_if_bootstrap_fails() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = cfg_in(dir.path());
        std::fs::create_dir_all(cfg.bin_path.parent().unwrap()).unwrap();
        std::fs::write(&cfg.bin_path, b"bin").unwrap();

        let fake = Fake { fail_on: Some("bootstrap".into()), ..Fake::new() };
        let err = install(&cfg, &fake).unwrap_err();
        assert!(err.contains("載入背景排程失敗"), "{err}");
        assert!(!is_installed(&cfg.launch_agents), "plist must not remain if bootstrap failed");
    }

    #[test]
    fn uninstall_boots_out_and_removes_plist_idempotently() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = cfg_in(dir.path());
        std::fs::create_dir_all(cfg.bin_path.parent().unwrap()).unwrap();
        std::fs::write(&cfg.bin_path, b"bin").unwrap();
        let fake = Fake::new();

        install(&cfg, &fake).unwrap();
        assert!(is_installed(&cfg.launch_agents));

        let rep = uninstall(&cfg, &fake).unwrap();
        assert!(rep.removed);
        assert!(!is_installed(&cfg.launch_agents));

        let rep2 = uninstall(&cfg, &fake).unwrap();
        assert!(!rep2.removed);
        let calls = fake.calls();
        assert_eq!(calls.last().unwrap(), &vec!["bootout", "gui/501/com.loreforge.lorechron.due"]);
    }

    #[test]
    fn non_macos_returns_clear_error_without_running_launchctl() {
        let dir = tempfile::tempdir().unwrap();
        let cfg = cfg_in(dir.path());
        let fake = Fake { available: false, ..Fake::new() };
        assert!(install(&cfg, &fake).unwrap_err().contains("macOS"));
        assert!(uninstall(&cfg, &fake).unwrap_err().contains("macOS"));
        assert!(fake.calls().is_empty());
    }
}
