//! What the page and the server say to each other about work on a host: the talk with an agent, the
//! terminals, the CLIs there, and the results that come back. Shapes only; frozen, so the parts that use
//! them can be built apart from each other.

use crate::types::{AgentKind, AgentSafetyMode, Block, TimelineRecord};
use serde::{Deserialize, Serialize};

// ── the talk with an agent ──────────────────────────────

/// One study's talk, whoever answered. Kept in `<local_dir>/chats/<study>.json`: the memory belongs to the
/// study, not to a vendor, so the author can go from agy to Claude Code without telling it all again.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Chat {
    pub turns: Vec<ChatTurn>,
    /// What is going on now: under way, agreed but not done, next. Only the latest; replaced by each turn that says one.
    pub progress: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TurnState {
    #[default]
    Running,
    Done,
    Failed,
    Stopped,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChatTurn {
    /// Also the id of the job on the host.
    pub id: String,
    pub host_id: String,
    pub kind: AgentKind,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub effort: String,
    #[serde(default)]
    pub safety: AgentSafetyMode,
    pub prompt: String,
    #[serde(default)]
    pub state: TurnState,
    /// The answer so far, without the `lore` block.
    #[serde(default)]
    pub text: String,
    /// What it is doing, one short line each (「改 train.py」).
    #[serde(default)]
    pub doing: Vec<String>,
    /// Why it failed, in words the author can act on.
    #[serde(default)]
    pub error: String,
    /// The CLI's own conversation id, to go on with the same one.
    #[serde(default)]
    pub cli_session: String,
    #[serde(default)]
    pub tokens_in: u64,
    #[serde(default)]
    pub tokens_out: u64,
    pub started_at: String,
    #[serde(default)]
    pub ended_at: String,
    /// What it handed in; already written to the study.
    #[serde(default)]
    pub note: AgentNote,
}

/// What every agent hands in at the end of its answer, in a fenced block marked `lore` (JSON). The same for
/// all three CLIs: none of their own memories is relied on.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentNote {
    /// What was done, and the author's reason in the author's words; an unknown reason stays empty.
    pub steps: Vec<TimelineRecord>,
    /// Blocks to add or fill in; they arrive as `draft`.
    pub blocks: Vec<Block>,
    pub progress: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChatSend {
    pub host_id: String,
    pub kind: AgentKind,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub effort: String,
    #[serde(default)]
    pub safety: AgentSafetyMode,
    pub prompt: String,
    /// The block the author asked it to fill in.
    #[serde(default)]
    pub block_id: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentModel {
    pub id: String,
    pub label: String,
    /// Empty = the depth cannot be chosen.
    #[serde(default)]
    pub efforts: Vec<String>,
}

/// How much of the plan is used. Only what the CLI itself reports: never an estimate.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AgentUsage {
    pub windows: Vec<UsageWindow>,
    /// Why there is nothing to show, and what to do instead; empty when there is.
    pub note: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UsageWindow {
    /// 「5 小時」, 「每週」.
    pub label: String,
    pub used_percent: f64,
    /// RFC 3339.
    pub resets_at: String,
}

// ── the CLIs on a host ──────────────────────────────

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CliMatch {
    /// The host's is the Mac's version.
    Same,
    /// On the host, another version.
    Differs,
    /// On the Mac, not on the host.
    Missing,
    /// Not on this Mac either: nothing to align with.
    NotHere,
    #[default]
    Unknown,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct HostCli {
    /// `claude`, `codex`, `agy`; later also a service on the host (a local model), so a string.
    pub id: String,
    pub name: String,
    pub here: String,
    pub there: String,
    pub matches: CliMatch,
    /// `None` = cannot be told (agy).
    pub signed_in: Option<bool>,
    /// A copy is running on the host: it is not replaced now.
    pub busy: bool,
    /// The exact version of the Mac can be installed; else only the newest.
    pub exact: bool,
    /// Typed into a terminal of L-Lab on that host to sign in.
    pub login: String,
    pub note: String,
}

/// One press of 一鍵安裝: a job on the host, asked about until every row has ended.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct CliInstall {
    pub job: String,
    pub running: bool,
    /// Per CLI id: empty while it runs, `ok`, or what went wrong and what to do.
    pub rows: std::collections::BTreeMap<String, String>,
    pub log: String,
}

// ── terminals ──────────────────────────────

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TermTab {
    pub id: String,
    pub host_id: String,
    pub title: String,
    /// The tmux session it lives in, there after L-Lab is closed; empty = it ends with the tab.
    pub session: String,
    pub alive: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct TermOpen {
    pub host_id: String,
    pub cwd: String,
    /// Take up this session again; empty = a new one.
    pub session: String,
    /// Typed in once it is open (a sign-in command); the author sees it and it runs.
    pub run: String,
    pub cols: u16,
    pub rows: u16,
}

// ── results that come back ──────────────────────────────

/// What a sync brought, or why it did not.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ResultSync {
    pub at: String,
    pub commit: String,
    /// Runs whose files are new here.
    pub runs: Vec<String>,
    /// One line each, what could not be brought and what to do.
    pub problems: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ResultFile {
    pub path: String,
    pub bytes: u64,
    /// `false` = too big to come along: it is on the host at `there`.
    pub here: bool,
    pub there: String,
}
