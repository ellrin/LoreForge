//! Static Whitelist Local CLI Executor (`exec_whitelist`).
//! Strictly forbids shell interpolation (`Command::new(bin)` directly), rejects unknown
//! preset IDs, enforces a 30-second timeout, and truncates output safely.

use std::path::PathBuf;
use std::time::{Duration, Instant};

use tokio::process::Command;

use crate::schema::ExecResult;

pub const DEFAULT_TIMEOUT_SECS: u64 = 30;
pub const MAX_OUTPUT_CHARS: usize = 2048;

#[derive(Debug, Clone)]
pub struct PresetSpec {
    pub id: &'static str,
    pub bin: &'static str,
    pub args: &'static [&'static str],
    pub rel_cwd: Option<&'static str>,
}

pub const WHITELIST: &[PresetSpec] = &[
    PresetSpec { id: "kubectl-version", bin: "kubectl", args: &["version", "--client"], rel_cwd: None },
    PresetSpec { id: "minikube-status", bin: "minikube", args: &["status"], rel_cwd: None },
    PresetSpec {
        id: "kuberay-go-test-service",
        bin: "go",
        args: &["test", "-v", "-run", "Service", "./controllers/ray/common/..."],
        rel_cwd: Some("repos/kuberay/ray-operator"),
    },
    PresetSpec { id: "rustc-version", bin: "rustc", args: &["--version"], rel_cwd: None },
];

#[derive(Debug, thiserror::Error)]
pub enum ExecError {
    #[error("不允許的指令 preset（未列入靜態白名單）：{0}")]
    ForbiddenPreset(String),
    #[error("工作目錄不存在：{0}")]
    MissingCwd(String),
    #[error("無法啟動指令：{0}")]
    Spawn(String),
}

pub fn lookup_preset(preset_id: &str) -> Option<&'static PresetSpec> {
    // Reject any shell metacharacters upfront as defense-in-depth.
    if preset_id.chars().any(|c| !(c.is_ascii_alphanumeric() || c == '-' || c == '_')) {
        return None;
    }
    WHITELIST.iter().find(|p| p.id == preset_id)
}

fn truncate_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max).collect();
        out.push_str("\n…[已截斷]");
        out
    }
}

pub async fn run_whitelisted(preset_id: &str, base_dir: PathBuf, timeout_secs: u64) -> Result<ExecResult, ExecError> {
    let spec = lookup_preset(preset_id).ok_or_else(|| ExecError::ForbiddenPreset(preset_id.into()))?;
    let cwd = match spec.rel_cwd {
        Some(rel) => base_dir.join(rel),
        None => base_dir,
    };
    if !cwd.is_dir() {
        return Err(ExecError::MissingCwd(cwd.display().to_string()));
    }

    let started = Instant::now();
    let mut cmd = Command::new(spec.bin);
    cmd.args(spec.args).current_dir(&cwd).kill_on_drop(true);

    let fut = cmd.output();
    match tokio::time::timeout(Duration::from_secs(timeout_secs.min(DEFAULT_TIMEOUT_SECS)), fut).await {
        Ok(Ok(out)) => Ok(ExecResult {
            preset_id: spec.id.into(),
            exit_code: out.status.code().unwrap_or(-1),
            stdout: truncate_chars(&String::from_utf8_lossy(&out.stdout), MAX_OUTPUT_CHARS),
            stderr: truncate_chars(&String::from_utf8_lossy(&out.stderr), MAX_OUTPUT_CHARS),
            timed_out: false,
            duration_ms: started.elapsed().as_millis() as u64,
        }),
        Ok(Err(e)) => Err(ExecError::Spawn(e.to_string())),
        Err(_) => Ok(ExecResult {
            preset_id: spec.id.into(),
            exit_code: 124,
            stdout: String::new(),
            stderr: format!("指令逾時（>{timeout_secs}s）已終止"),
            timed_out: true,
            duration_ms: started.elapsed().as_millis() as u64,
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn blocks_injection_and_unknown_presets() {
        let cwd = std::env::temp_dir();
        assert!(matches!(run_whitelisted("rm -rf /", cwd.clone(), 5).await, Err(ExecError::ForbiddenPreset(_))));
        assert!(matches!(run_whitelisted("kubectl-version;whoami", cwd.clone(), 5).await, Err(ExecError::ForbiddenPreset(_))));
        assert!(matches!(run_whitelisted("$(id)", cwd.clone(), 5).await, Err(ExecError::ForbiddenPreset(_))));
        // Valid safe preset `rustc-version` runs cleanly with zero shell
        let ok = run_whitelisted("rustc-version", cwd, 10).await.unwrap();
        assert_eq!(ok.exit_code, 0);
        assert!(ok.stdout.contains("rustc"));
        assert!(!ok.timed_out);
    }
}
