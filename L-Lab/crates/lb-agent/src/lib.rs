//! Guided setup, status detection, and zero-copy context injection for
//! GitHub and the three coding CLI agents (`agy`, `codex`, `claude`) on both
//! the local Mac and remote GPU servers.

pub mod chat;

use async_trait::async_trait;
use lb_core::traits::{AgentBackend, HostBackend};
use lb_core::types::*;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;
use tokio::process::Command;

const PROBE_TIMEOUT: Duration = Duration::from_secs(10);

pub struct SystemAgentBackend {
    hosts: Arc<dyn HostBackend>,
}

impl SystemAgentBackend {
    pub fn new(hosts: Arc<dyn HostBackend>) -> Self {
        Self { hosts }
    }

    async fn run_local(&self, bin: &str, args: &[&str]) -> Result<(i32, String, String), String> {
        let cur_path = std::env::var("PATH").unwrap_or_default();
        let home = std::env::var("HOME").unwrap_or_else(|_| "/tmp".into());
        let extra = format!(
            "/opt/homebrew/bin:/usr/local/bin:{home}/.local/bin:{home}/.cargo/bin:{home}/.npm-global/bin"
        );
        let full_path = if cur_path.is_empty() {
            extra
        } else {
            format!("{extra}:{cur_path}")
        };
        let out = tokio::time::timeout(
            PROBE_TIMEOUT,
            Command::new(bin)
                .args(args)
                .env("PATH", full_path)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .kill_on_drop(true)
                .output(),
        )
        .await
        .map_err(|_| format!("{bin} 逾時"))?
        .map_err(|e| format!("無法執行 {bin}：{e}"))?;
        Ok((
            out.status.code().unwrap_or(-1),
            String::from_utf8_lossy(&out.stdout).into_owned(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
        ))
    }
}

/// What the probe script of [`AgentBackend::detect_agents`] printed: path, version, logged in.
fn parse_probe(out: &str) -> (Option<String>, Option<String>, bool) {
    let (mut bin, mut version, mut auth) = (None, None, false);
    for line in out.lines().map(str::trim).filter(|l| !l.is_empty()) {
        if let Some(b) = line.strip_prefix("BIN:") {
            bin = Some(b.trim().to_string());
        } else if line == "AUTH:ok" {
            auth = true;
        } else if bin.is_some() && version.is_none() {
            version = Some(line.to_string());
        }
    }
    (bin, version, auth)
}

/// Build the structured zero-copy context block injected into any coding agent
/// so the researcher never has to re-explain the plan, host data paths, or last delta.
pub fn build_context_bundle(
    bundle: Option<&StudyBundle>,
    resolved_paths: &[(String, Dataset, Option<DatasetLocation>)],
    req: &AgentRunRequest,
) -> (String, Vec<String>) {
    let mut ctx = String::new();
    let mut labels = Vec::new();

    if let Some(sb) = bundle {
        if req.include_plan {
            if let Some(plan) = sb.plans.last() {
                labels.push(format!("實驗計畫書 v{}", plan.version));
                ctx.push_str(&format!(
                    "## 實驗計畫書（v{}：{}）\n{}\n\n",
                    plan.version, plan.title, plan.markdown
                ));
            }
        }
        if req.include_data_paths && !resolved_paths.is_empty() {
            labels.push(format!("本機／遠端資料路徑（{} 筆）", resolved_paths.len()));
            ctx.push_str("## 本專案於此主機的資料集路徑（唯讀，請勿移動或修改原檔）\n");
            for (alias, ds, loc) in resolved_paths {
                let p = loc
                    .as_ref()
                    .map(|l| l.path.as_str())
                    .unwrap_or("（尚未同步到此主機，請先從資料集頁快取）");
                ctx.push_str(&format!(
                    "- `{alias}`（{}，環境變數 `{}`）：`{p}`\n",
                    ds.name, ds.default_env_var
                ));
            }
            ctx.push('\n');
        }
        if req.include_prev_delta {
            let stats = lb_core::stats::summarize_study(sb, None);
            if !stats.experiments.is_empty() {
                labels.push("前輪實驗數據與變化".into());
                ctx.push_str("## 目前實驗結果摘要\n");
                for e in &stats.experiments {
                    let delta = e
                        .vs_baseline
                        .as_ref()
                        .map(|d| format!("（對基準 {}）", d.formatted_delta))
                        .unwrap_or_default();
                    ctx.push_str(&format!(
                        "- {}「{}」：{}{}（狀態：{:?}）\n",
                        e.exp_id, e.title, e.primary_display, delta, e.status
                    ));
                }
                ctx.push('\n');
            }
        }
    }

    (ctx, labels)
}

#[async_trait]
impl AgentBackend for SystemAgentBackend {
    async fn github_status(&self) -> GithubStatus {
        let gh_res = self.run_local("gh", &["auth", "status"]).await;
        // only "no such program" means not installed; a time-out is not knowing
        let gh_installed = !matches!(&gh_res, Err(e) if e.starts_with("無法執行"));
        let (authenticated, username, detail) = match gh_res {
            Ok((0, out, err)) => {
                let combined = format!("{out}\n{err}");
                let user = combined
                    .lines()
                    .find(|l| l.contains("Logged in to github.com"))
                    .and_then(|l| l.split("account ").nth(1))
                    .and_then(|s| s.split_whitespace().next())
                    .map(String::from);
                (true, user, "GitHub CLI 已登入".into())
            }
            Ok((_, _, err)) => (
                false,
                None,
                err.lines().next().unwrap_or("尚未登入 GitHub").to_string(),
            ),
            Err(_) if !gh_installed => (false, None, "尚未安裝 GitHub CLI（gh），仍可使用 SSH 金鑰連線".into()),
            Err(e) => (false, None, format!("沒有檢查到登入狀態：{e}，請再檢查一次")),
        };

        let ssh_ok = self
            .run_local(
                "ssh",
                &[
                    "-T",
                    "-o",
                    "BatchMode=yes",
                    "-o",
                    "ConnectTimeout=5",
                    "git@github.com",
                ],
            )
            .await
            .is_ok_and(|(_, out, err)| {
                let txt = format!("{out}{err}");
                txt.contains("successfully authenticated")
            });

        let next_step = if authenticated && ssh_ok {
            None
        } else if !gh_installed {
            Some("建議執行 brew install gh 後點擊「圖形登入 GitHub」".into())
        } else if !authenticated {
            Some("點擊「開啟 GitHub 登入」完成瀏覽器授權".into())
        } else {
            Some("將 SSH 公鑰貼到 GitHub 設定，或點「測試 SSH 連線」".into())
        };

        GithubStatus {
            gh_installed,
            authenticated,
            username,
            ssh_ok,
            detail,
            next_step,
        }
    }

    async fn start_github_login(&self) -> LoginGuidance {
        LoginGuidance {
            kind: "github".into(),
            host_id: "mac-local".into(),
            started: false,
            verification_url: Some("https://github.com/login/device".into()),
            device_code: None,
            command_preview: "gh auth login --web --git-protocol ssh".into(),
            message: "請在內建終端機或系統終端執行此指令，瀏覽器完成授權後按「重新檢查」。".into(),
        }
    }

    async fn list_github_repos(&self) -> Result<Vec<GithubRepoItem>, String> {
        let (code, out, err) = self
            .run_local(
                "gh",
                &[
                    "repo",
                    "list",
                    "--limit",
                    "25",
                    "--json",
                    "nameWithOwner,description,isPrivate,sshUrl,defaultBranchRef,updatedAt",
                ],
            )
            .await
            .map_err(|e| format!("{e}。請先安裝 GitHub CLI 並登入（gh auth login）"))?;
        if code != 0 {
            return Err(format!("無法取得 GitHub 倉庫清單（請先登入 gh）：{err}"));
        }
        let raw: Vec<serde_json::Value> =
            serde_json::from_str(&out).map_err(|e| format!("解析倉庫清單失敗：{e}"))?;
        Ok(raw
            .into_iter()
            .map(|v| GithubRepoItem {
                full_name: v["nameWithOwner"].as_str().unwrap_or("").into(),
                description: v["description"].as_str().unwrap_or("").into(),
                private: v["isPrivate"].as_bool().unwrap_or(false),
                ssh_url: v["sshUrl"].as_str().unwrap_or("").into(),
                default_branch: v["defaultBranchRef"]["name"]
                    .as_str()
                    .unwrap_or("main")
                    .into(),
                updated_at: v["updatedAt"]
                    .as_str()
                    .unwrap_or("")
                    .chars()
                    .take(10)
                    .collect(),
            })
            .collect())
    }

    async fn clone_github_repo(
        &self,
        host: &HostConfig,
        ssh_url: &str,
        dest_dir: &str,
    ) -> Result<String, String> {
        // `~` is expanded; no folder given = git's own name for it, in the home folder
        let dest = dest_dir.trim();
        let target = if dest.is_empty() { String::new() } else { format!(" {}", lb_ssh::shell_quote_path(dest)) };
        let cmd = format!("git clone -- {}{target}", lb_ssh::shell_quote(ssh_url));
        let (code, _, err) = self.hosts.exec_command(host, Some("~"), &cmd).await?;
        if code != 0 {
            return Err(format!("下載專案失敗：{err}"));
        }
        let place = if dest.is_empty() { "家目錄" } else { dest };
        Ok(format!("已下載至「{}」的 {place}", host.name))
    }

    async fn detect_agents(&self, host: &HostConfig) -> Vec<AgentStatus> {
        let mut results = Vec::new();
        for kind in AgentKind::all() {
            let cli = kind.cli_name();
            // each CLI's own status command; agy has none we know, so it stays unconfirmed
            let check = match kind {
                AgentKind::Claude => "\"$bin\" auth status >/dev/null 2>&1 && echo AUTH:ok; ",
                AgentKind::Codex => "\"$bin\" login status >/dev/null 2>&1 && echo AUTH:ok; ",
                AgentKind::Agy => "",
            };
            let probe = format!(
                "PATH=\"$PATH:/opt/homebrew/bin:/usr/local/bin:$HOME/.cargo/bin:$HOME/.npm-global/bin\"; bin=$(command -v {cli} 2>/dev/null || (test -x \"$HOME/.local/bin/{cli}\" && echo \"$HOME/.local/bin/{cli}\")); \
                 if [ -n \"$bin\" ]; then echo \"BIN:$bin\"; \"$bin\" --version 2>/dev/null | head -n 1; {check}fi; true"
            );
            let (binary_path, version, logged_in, failed) = match self.hosts.exec_command(host, None, &probe).await {
                Ok((0, out, _)) => {
                    let (bin, ver, auth) = parse_probe(&out);
                    (bin, ver, auth, None)
                }
                Ok((code, _, err)) => (None, None, false, Some(format!("exit {code} {}", err.lines().next().unwrap_or("")))),
                Err(e) => (None, None, false, Some(e)),
            };
            let installed = binary_path.is_some();

            let (install_hint, login_hint) = match kind {
                AgentKind::Agy => (
                    Some("請安裝 Antigravity CLI 並確認 agy 在 PATH 或 ~/.local/bin".into()),
                    Some("點擊「引導登入」以帳號完成認證並同步可用模型清單".into()),
                ),
                AgentKind::Codex => (
                    Some("可執行 npm i -g @openai/codex 安裝".into()),
                    Some("點擊「引導登入」完成 OpenAI Codex 帳號驗證".into()),
                ),
                AgentKind::Claude => (
                    Some("可執行 npm i -g @anthropic-ai/claude-code 安裝".into()),
                    Some("點擊「引導登入」完成 Claude 訂閱驗證（不儲存憑證）".into()),
                ),
            };

            results.push(AgentStatus {
                kind,
                name: kind.display_name().into(),
                host_id: host.id.clone(),
                installed,
                version,
                logged_in,
                account_hint: installed.then(|| "已偵測官方 CLI".into()),
                models: vec![],
                binary_path,
                install_hint: (!installed && failed.is_none()).then_some(install_hint.unwrap()),
                detail: match failed {
                    Some(e) => format!("沒有檢查到，請確認連線後重試：{e}"),
                    None if logged_in => "已安裝並登入".into(),
                    None if installed => "已安裝，登入狀態未確認".into(),
                    None => "這台主機尚未安裝此工具".into(),
                },
                login_hint,
            });
        }
        results
    }

    async fn start_agent_login(&self, host: &HostConfig, kind: AgentKind) -> LoginGuidance {
        let cli = kind.cli_name();
        let command_preview = match kind {
            AgentKind::Agy => "agy auth login".into(),
            AgentKind::Codex => "codex login".into(),
            AgentKind::Claude => "claude login".into(),
        };
        let message = if host.kind == HostKind::LocalMac {
            format!("請在終端或透過瀏覽器完成 {cli} 授權，登入後點擊「重新檢查」。")
        } else {
            format!(
                "遠端主機無瀏覽器介面：建議使用 SSH 埠轉發或 Device Code 模式執行 `{command_preview}` 完成授權（憑證只留官方 CLI 自身目錄）。"
            )
        };
        LoginGuidance {
            kind: cli.into(),
            host_id: host.id.clone(),
            started: false,
            verification_url: None,
            device_code: None,
            command_preview,
            message,
        }
    }

    async fn run_agent(
        &self,
        host: &HostConfig,
        req: &AgentRunRequest,
        context_bundle: &str,
        injected_labels: Vec<String>,
    ) -> Result<AgentRunResponse, String> {
        if req.work_dir.trim().is_empty() {
            return Err("請先選工作資料夾".into());
        }
        let full_prompt = if context_bundle.is_empty() {
            req.prompt.clone()
        } else {
            format!("{context_bundle}\n## 本次指示\n{}", req.prompt)
        };
        let cli = req.kind.cli_name();
        let cmd = match (req.kind, req.safety_mode) {
            (AgentKind::Agy, AgentSafetyMode::PlanReadOnly) => {
                format!("{cli} -p {} --mode plan", lb_ssh::shell_quote(&full_prompt))
            }
            (AgentKind::Agy, _) => {
                format!("{cli} -p {}", lb_ssh::shell_quote(&full_prompt))
            }
            (AgentKind::Codex, AgentSafetyMode::PlanReadOnly) => {
                format!(
                    "{cli} exec --sandbox read-only {}",
                    lb_ssh::shell_quote(&full_prompt)
                )
            }
            (AgentKind::Codex, _) => {
                format!("{cli} exec {}", lb_ssh::shell_quote(&full_prompt))
            }
            (AgentKind::Claude, AgentSafetyMode::PlanReadOnly) => {
                format!(
                    "{cli} -p {} --permission-mode plan",
                    lb_ssh::shell_quote(&full_prompt)
                )
            }
            (AgentKind::Claude, _) => {
                format!("{cli} -p {}", lb_ssh::shell_quote(&full_prompt))
            }
        };

        let (code, stdout, stderr) = self
            .hosts
            .exec_command(host, Some(&req.work_dir), &cmd)
            .await?;
        if code != 0 {
            return Err(format!(
                "{} 執行未完成（exit {code}）：{}",
                req.kind.display_name(),
                stderr.lines().next().unwrap_or("請確認登入狀態與權限")
            ));
        }

        // no diff because nothing changed and no diff because nobody could look are not the same
        let mut summary = format!("{} 已執行完畢，請檢視下方輸出與變更差異。", req.kind.display_name());
        let diff_preview = match self.hosts.git_diff(host, &req.work_dir).await {
            Ok(d) => d,
            Err(e) => format!("沒有讀到變更：{e}"),
        };
        let changed_files = match self.hosts.git_status(host, &req.work_dir).await {
            Ok(s) if s.is_repo => s.files.into_iter().map(|f| f.path).collect(),
            Ok(_) => {
                summary = format!("{} 已執行完畢。這個資料夾不是 git 倉庫，無法列出改了哪些檔案。", req.kind.display_name());
                Vec::new()
            }
            Err(e) => {
                summary = format!("{} 已執行完畢，但讀不到改了哪些檔案（{e}），請自己查看。", req.kind.display_name());
                Vec::new()
            }
        };

        Ok(AgentRunResponse {
            session_id: format!("agt_{}", chrono::Utc::now().timestamp()),
            kind: req.kind,
            host_id: host.id.clone(),
            summary,
            injected_context: injected_labels,
            stdout,
            diff_preview,
            changed_files,
            command_preview: format!("{cli} (mode={:?}, cwd={})", req.safety_mode, req.work_dir),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lb_core::fake::{sample_datasets, sample_study_bundle};

    #[test]
    fn builds_zero_copy_context_with_plan_paths_and_delta() {
        let bundle = sample_study_bundle();
        let (ds, locs) = sample_datasets();
        let resolved = vec![(
            "train_set".to_string(),
            ds[0].clone(),
            Some(locs[1].clone()),
        )];
        let req = AgentRunRequest {
            kind: AgentKind::Claude,
            host_id: "gpu-01".into(),
            study_id: Some(bundle.study.id.clone()),
            work_dir: "/workspace/ellrin/seg-bench".into(),
            prompt: "補上 E3 外部驗證腳本".into(),
            safety_mode: AgentSafetyMode::WorkspaceEdit,
            include_plan: true,
            include_data_paths: true,
            include_prev_delta: true,
            model: None,
        };
        let (ctx, labels) = build_context_bundle(Some(&bundle), &resolved, &req);
        assert_eq!(labels.len(), 3);
        assert!(ctx.contains("DATA_SEG_BENCH"));
        assert!(ctx.contains("/fastdata/cache/seg_bench_v2"));
        assert!(ctx.contains("Boundary Loss"));
    }

    #[test]
    fn logged_in_only_when_the_cli_said_so() {
        assert_eq!(parse_probe("BIN:/b/claude\n2.1\n"), (Some("/b/claude".into()), Some("2.1".into()), false));
        assert!(parse_probe("BIN:/b/codex\n1\nAUTH:ok\n").2);
        assert_eq!(parse_probe("noise\n"), (None, None, false));
    }

    #[tokio::test]
    async fn an_unreached_host_has_no_missing_tools_and_no_folder_means_no_run() {
        let agents = SystemAgentBackend::new(Arc::new(lb_ssh::SystemHostBackend::with_ssh_dir("unused".into())));
        let mut host = lb_core::fake::sample_hosts()[1].clone();
        host.address = String::new();
        for a in agents.detect_agents(&host).await {
            assert!(!a.logged_in && a.install_hint.is_none() && a.detail.contains("沒有檢查到"), "{a:?}");
        }
        let req = AgentRunRequest { kind: AgentKind::Claude, host_id: host.id.clone(), study_id: None, work_dir: " ".into(), prompt: "x".into(), safety_mode: AgentSafetyMode::PlanReadOnly, include_plan: false, include_data_paths: false, include_prev_delta: false, model: None };
        assert!(agents.run_agent(&host, &req, "", vec![]).await.is_err());
    }
}
