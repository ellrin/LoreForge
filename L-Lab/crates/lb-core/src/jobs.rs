//! A run that outlives this app: a command in its own tmux session on a host (this Mac, or a Linux
//! machine through SSH), everything it says and how it ended kept in files there.
//!
//! On the host, `<jobs dir>/<id>/` (default `~/.lorelab/jobs/<id>/`, made by `start_job`):
//!
//! | file | what |
//! |---|---|
//! | `run.sh` | the script tmux runs: `cd` to the folder, the environment, the command |
//! | `out.log` | stdout and stderr together, in order |
//! | `started`, `ended` | UTC, RFC 3339 |
//! | `exit` | the command's exit code, written last |
//! | `out/` | `$LORELAB_OUT`: what the job leaves; `out/metrics.json` `{ "dice": 0.912 }` = its results |
//!
//! The session is named by the job's id. L-Lab may be closed, the network may drop, this Mac may sleep:
//! the job goes on, and the next `job_status` reads the files. No session and no `exit` file = the
//! machine restarted or somebody killed it: [`JobState::Interrupted`], never `Done`.
//! Needs only `sh` and `tmux` there; nothing is installed.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct JobSpec {
    /// Letters, digits, `-` and `_` only: it is a folder and a tmux session name. Anything else is refused.
    pub id: String,
    /// The folder it runs in; empty = the home folder. A folder that is not there is refused.
    pub cwd: String,
    /// One shell command, as the author typed it.
    pub command: String,
    pub env: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum JobState {
    #[default]
    Running,
    /// Exit code 0.
    Done,
    /// Another exit code.
    Failed,
    /// The session is gone and the command never ended by itself.
    Interrupted,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct JobStatus {
    pub state: JobState,
    pub exit_code: Option<i32>,
    pub started_at: Option<String>,
    pub ended_at: Option<String>,
    /// The last lines of `out.log`.
    pub log: String,
    /// `out/metrics.json`, the numbers only.
    pub metrics: BTreeMap<String, f64>,
}

/// An id that is safe as a folder and a session name.
pub fn valid_id(id: &str) -> bool {
    !id.is_empty() && id.len() <= 80 && !id.starts_with('-') && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}
