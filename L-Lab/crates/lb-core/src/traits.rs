//! Clean async traits isolating SSH/local OS operations and AI CLI agents so all
//! business logic and HTTP routes are 100% testable offline with fakes.

use crate::jobs::{JobSpec, JobStatus};
use crate::types::*;
use crate::upload::{OverwritePolicy, TransferMode, UploadJob, UploadPreflight, UploadProgress};
use async_trait::async_trait;
use std::path::PathBuf;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

#[async_trait]
pub trait HostBackend: Send + Sync {
    async fn probe_metrics(&self, host: &HostConfig) -> HostMetrics;
    async fn diagnose_host(&self, host: &HostConfig) -> DiagnosticReport;

    // SSH Key & Config Wizard
    async fn list_ssh_keys(&self) -> Result<Vec<SshKeyInfo>, String>;
    async fn generate_ssh_key(&self, name: &str, comment: &str) -> Result<SshKeyInfo, String>;
    async fn sync_ssh_config(&self, hosts: &[HostConfig]) -> Result<String, String>;

    // IDE File & Git operations
    async fn list_dir(&self, host: &HostConfig, path: &str) -> Result<Vec<FileEntry>, String>;
    async fn read_file(&self, host: &HostConfig, path: &str) -> Result<String, String>;
    async fn write_file(&self, host: &HostConfig, path: &str, content: &str) -> Result<(), String>;
    async fn search_files(
        &self,
        host: &HostConfig,
        root: &str,
        query: &str,
    ) -> Result<Vec<SearchHit>, String>;
    async fn git_status(&self, host: &HostConfig, repo_dir: &str) -> Result<GitStatusReport, String>;
    async fn git_diff(&self, host: &HostConfig, repo_dir: &str) -> Result<String, String>;
    async fn git_commit(
        &self,
        host: &HostConfig,
        repo_dir: &str,
        message: &str,
    ) -> Result<String, String>;
    async fn git_push(&self, host: &HostConfig, repo_dir: &str) -> Result<String, String>;

    // Command / Terminal / Dataset verify & sync
    async fn exec_command(
        &self,
        host: &HostConfig,
        cwd: Option<&str>,
        command: &str,
    ) -> Result<(i32, String, String), String>;
    async fn verify_dataset_path(
        &self,
        host: &HostConfig,
        path: &str,
    ) -> Result<(u64, u64, String), String>;
    async fn preview_sync(
        &self,
        dataset_id: &str,
        from: &HostConfig,
        from_path: &str,
        to: &HostConfig,
        to_path: &str,
    ) -> Result<SyncPreview, String>;
    async fn run_sync(
        &self,
        from: &HostConfig,
        from_path: &str,
        to: &HostConfig,
        to_path: &str,
    ) -> Result<String, String>;

    // Runs that outlive this app (`crate::jobs`)
    /// Start it; `Ok` only when the session is really there. The same id twice is refused.
    async fn start_job(&self, host: &HostConfig, job: &JobSpec) -> Result<(), String>;
    /// How it is now, with the last `lines` lines of its output. `Err` = the host cannot be asked
    /// (off, no network): not knowing is not a failed job. A job that was never there is `Err` too.
    async fn job_status(&self, host: &HostConfig, id: &str, lines: usize) -> Result<JobStatus, String>;
    /// End it: the command gets an interrupt and ten seconds, then its session is closed.
    async fn stop_job(&self, host: &HostConfig, id: &str) -> Result<(), String>;

    // Campus-safe upload (single shared SSH connection, zero auto-retry)
    async fn preflight_upload(
        &self,
        host: &HostConfig,
        local_paths: &[PathBuf],
        remote_dest: &str,
        mode: TransferMode,
        bwlimit_kbps: Option<u32>,
        overwrite: OverwritePolicy,
    ) -> Result<UploadPreflight, String>;

    async fn run_upload(
        &self,
        host: &HostConfig,
        job: &UploadJob,
        cancel: Arc<AtomicBool>,
        on_progress: Arc<dyn Fn(UploadProgress) + Send + Sync>,
    ) -> Result<UploadProgress, String>;
}

#[async_trait]
pub trait AgentBackend: Send + Sync {
    async fn github_status(&self) -> GithubStatus;
    async fn start_github_login(&self) -> LoginGuidance;
    async fn list_github_repos(&self) -> Result<Vec<GithubRepoItem>, String>;
    async fn clone_github_repo(
        &self,
        host: &HostConfig,
        ssh_url: &str,
        dest_dir: &str,
    ) -> Result<String, String>;

    async fn detect_agents(&self, host: &HostConfig) -> Vec<AgentStatus>;
    async fn start_agent_login(&self, host: &HostConfig, kind: AgentKind) -> LoginGuidance;
    async fn run_agent(
        &self,
        host: &HostConfig,
        req: &AgentRunRequest,
        context_bundle: &str,
        injected_labels: Vec<String>,
    ) -> Result<AgentRunResponse, String>;
}
