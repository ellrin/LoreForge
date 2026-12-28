//! The talk with an agent on a host, without any I/O: each CLI's command, what its log says, what a turn
//! is told, what a `lore` note does to a study, and what a host says about models and usage.

use chrono::DateTime;
use lb_core::remote::{AgentModel, AgentNote, AgentUsage, Chat, TurnState, UsageWindow};
use lb_core::types::*;
use lb_ssh::{shell_quote, shell_quote_path};
use serde_json::Value;
use std::collections::BTreeSet;

// ───────────────────────────── the command ─────────────────────────────

/// Appended, so the author's own PATH wins; without it a job's shell may not find a CLI installed in the home folder.
pub const PATH: &str = "export PATH=\"$PATH:/opt/homebrew/bin:/usr/local/bin:$HOME/.local/bin:$HOME/.cargo/bin:$HOME/.npm-global/bin\"";

pub struct Invocation<'a> {
    pub kind: AgentKind,
    pub model: &'a str,
    pub effort: &'a str,
    pub safety: AgentSafetyMode,
    /// The CLI's conversation to go on with; empty = a new one.
    pub session: &'a str,
    /// On the host, holding the prompt; removed as soon as it is open.
    pub prompt_file: &'a str,
}

/// A name that may go on a command line: one that reads as a flag could switch the safety off.
fn plain(s: &str) -> bool {
    s.len() <= 120 && s.starts_with(|c: char| c.is_ascii_alphanumeric()) && s.chars().all(|c| c.is_ascii_alphanumeric() || "._-:/[]@".contains(c))
}

/// The prompt comes from a file: inside the job's command it is quoted again at every hop and passes what ssh can carry.
/// No mode ever skips all permissions: an agent on the author's host must not run anything it likes unasked.
pub fn command(c: &Invocation) -> Result<String, String> {
    for (what, v) in [("模型", c.model), ("思考深度", c.effort), ("對話編號", c.session)] {
        if !v.is_empty() && !plain(v) {
            return Err(format!("{what}名稱不能用，請重新選一個"));
        }
    }
    let read_only = c.safety == AgentSafetyMode::PlanReadOnly;
    // `auto` = the CLI judges each command itself; with edits alone it refuses them, and no data can be processed
    let mode = |edits| match c.safety {
        AgentSafetyMode::PlanReadOnly => "plan",
        AgentSafetyMode::WorkspaceEdit => edits,
        AgentSafetyMode::FullWithConfirm => "auto",
    };
    let file = shell_quote_path(c.prompt_file);
    let flag = |a: &mut Vec<String>, name: &str, v: &str| {
        if !v.is_empty() {
            a.push(format!("{name} {}", shell_quote(v)));
        }
    };
    Ok(match c.kind {
        AgentKind::Claude => {
            let mut a = vec!["claude -p --output-format stream-json --verbose".to_string()];
            flag(&mut a, "--model", c.model);
            flag(&mut a, "--effort", c.effort);
            a.push(format!("--permission-mode {}", mode("acceptEdits")));
            flag(&mut a, "--resume", c.session);
            format!("{PATH}; {{ rm -f {file}; {}; }} < {file}", a.join(" "))
        }
        AgentKind::Codex => {
            // the study's folder need not be a git repository
            let mut a = vec![format!("codex exec --json --skip-git-repo-check --sandbox {}", if read_only { "read-only" } else { "workspace-write" })];
            flag(&mut a, "-m", c.model);
            if !c.effort.is_empty() {
                flag(&mut a, "-c", &format!("model_reasoning_effort={}", c.effort));
            }
            flag(&mut a, "resume", c.session);
            a.push("-".into());
            format!("{PATH}; {{ rm -f {file}; {}; }} < {file}", a.join(" "))
        }
        AgentKind::Agy => {
            // agy takes the prompt as the flag's value, not on stdin
            let mut a = vec![format!("agy -p=\"$p\" --output-format stream-json --mode {}", mode("accept-edits"))];
            flag(&mut a, "--model", c.model);
            // a model id that names its depth is refused together with --effort
            if !["-low", "-medium", "-high", "-xhigh", "-max"].iter().any(|s| c.model.ends_with(s)) {
                flag(&mut a, "--effort", c.effort);
            }
            flag(&mut a, "--conversation", c.session);
            format!("{PATH}; p=$(cat {file}) || exit 1; rm -f {file}; {}", a.join(" "))
        }
    })
}

// ───────────────────────────── the log ─────────────────────────────

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Reply {
    pub text: String,
    pub doing: Vec<String>,
    pub cli_session: String,
    pub tokens_in: u64,
    pub tokens_out: u64,
    /// Why it failed, in words the author can act on.
    pub error: String,
    /// The CLI said it was done (well or not).
    pub finished: bool,
    /// The last thing it printed that was not an event.
    pub last_words: String,
}

pub fn short_name(kind: AgentKind) -> &'static str {
    match kind {
        AgentKind::Claude => "Claude Code",
        AgentKind::Codex => "Codex",
        AgentKind::Agy => "agy",
    }
}

fn one_line(s: &str, max: usize) -> String {
    let line = s.trim().lines().next().unwrap_or("").trim();
    match line.char_indices().nth(max) {
        Some((i, _)) => format!("{}…", &line[..i]),
        None => line.to_string(),
    }
}

/// A known trouble in the CLI's own words.
fn explain(kind: AgentKind, said: &str) -> Option<String> {
    let low = said.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| low.contains(w));
    let (name, cli) = (short_name(kind), kind.cli_name());
    if has(&[&format!("{cli}: command not found"), &format!("{cli}: not found"), &format!("command not found: {cli}")]) {
        return Some(format!("這台主機沒有安裝 {name}，到 CLI 清單按一鍵安裝"));
    }
    if has(&["no conversation found", "no rollout found", "session not found"]) || (has(&["conversation"]) && has(&["not found"])) {
        return Some("接不回上一段對話，再送一次就會重新帶上紀錄".into());
    }
    if has(&["usage limit", "rate limit", "rate_limit", "quota", "limit reached", "hit your limit", "resource_exhausted", "resource has been exhausted", "too many requests"]) {
        return Some(format!("{name} 用量到上限了，等重置或換另一個 CLI"));
    }
    if has(&["not logged in", "/login", "invalid api key", "unauthorized", "authentication_error", "not authenticated", "unauthenticated", "token has expired", "sign in", "signed out", "login required"]) {
        let login = match kind {
            AgentKind::Claude => "claude auth login",
            AgentKind::Codex => "codex login --device-auth",
            AgentKind::Agy => "agy login",
        };
        return Some(format!("{name} 還沒登入，在終端機輸入 {login} 後再送一次"));
    }
    None
}

/// What one tool call is doing, in one line.
fn activity(tool: &str, input: &Value) -> String {
    let pick = |keys: &[&str]| keys.iter().find_map(|k| input[*k].as_str()).map(|s| one_line(s, 70)).unwrap_or_default();
    let path = pick(&["file_path", "path", "notebook_path", "AbsolutePath", "TargetFile", "FilePath"]);
    let low = tool.to_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| low.contains(w));
    let (verb, what) = if has(&["todo"]) {
        ("整理待辦", String::new())
    } else if has(&["edit", "write", "replace"]) {
        ("改", path)
    } else if has(&["read", "view"]) {
        ("讀", path)
    } else if has(&["bash", "command", "shell"]) {
        ("執行", pick(&["command", "CommandLine", "cmd"]))
    } else if has(&["grep", "glob", "search"]) {
        ("搜尋", pick(&["pattern", "query", "Query"]))
    } else {
        ("用", one_line(tool, 40))
    };
    format!("{verb} {what}").trim_end().to_string()
}

#[derive(Default)]
struct Seeing {
    reply: Reply,
    /// The words of an end that was not well.
    failure: Option<String>,
    /// Error events that did not end the turn by themselves.
    said: String,
    last_answer: String,
    items: BTreeSet<String>,
}

impl Seeing {
    fn doing(&mut self, line: String) {
        if !line.is_empty() && self.reply.doing.last() != Some(&line) {
            self.reply.doing.push(line);
        }
    }

    fn paragraph(&mut self, t: &str) {
        if !t.trim().is_empty() {
            if !self.reply.text.is_empty() {
                self.reply.text.push_str("\n\n");
            }
            self.reply.text.push_str(t.trim());
        }
    }

    fn claude(&mut self, v: &Value) {
        if let Some(id) = v["session_id"].as_str() {
            self.reply.cli_session = id.into();
        }
        match v["type"].as_str() {
            // a sub-agent's words are not the answer
            Some("assistant") if v["parent_tool_use_id"].is_null() => {
                for part in v["message"]["content"].as_array().into_iter().flatten() {
                    match part["type"].as_str() {
                        Some("text") => self.paragraph(part["text"].as_str().unwrap_or("")),
                        Some("tool_use") => self.doing(activity(part["name"].as_str().unwrap_or(""), &part["input"])),
                        _ => {}
                    }
                }
            }
            Some("result") => {
                self.reply.finished = true;
                let u = &v["usage"];
                let n = |k: &str| u[k].as_u64().unwrap_or(0);
                self.reply.tokens_in = n("input_tokens") + n("cache_creation_input_tokens") + n("cache_read_input_tokens");
                self.reply.tokens_out = n("output_tokens");
                let text = v["result"].as_str().unwrap_or("");
                if v["is_error"].as_bool() == Some(true) || v["subtype"].as_str().is_some_and(|s| s != "success") {
                    let errors: Vec<&str> = v["errors"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
                    let words = [text, &errors.join("；"), v["subtype"].as_str().unwrap_or("")].into_iter().find(|s| !s.is_empty()).unwrap_or("").to_string();
                    self.failure = Some(words);
                } else {
                    self.last_answer = text.into();
                }
            }
            _ => {}
        }
    }

    fn codex(&mut self, v: &Value) {
        let event = v["type"].as_str().unwrap_or("");
        match event {
            "thread.started" => self.reply.cli_session = v["thread_id"].as_str().unwrap_or("").into(),
            "item.started" | "item.completed" => {
                let item = &v["item"];
                let done = event == "item.completed";
                match item["type"].as_str() {
                    Some("agent_message") if done => self.paragraph(item["text"].as_str().unwrap_or("")),
                    Some(kind @ ("command_execution" | "file_change" | "mcp_tool_call" | "web_search")) => {
                        // said when it starts; its end says it again
                        if item["id"].as_str().is_some_and(|id| !self.items.insert(id.into())) {
                            return;
                        }
                        match kind {
                            "command_execution" => self.doing(activity("command", item)),
                            "file_change" => {
                                for c in item["changes"].as_array().into_iter().flatten() {
                                    self.doing(activity("edit", c));
                                }
                            }
                            "mcp_tool_call" => self.doing(activity(item["tool"].as_str().unwrap_or("工具"), item)),
                            _ => self.doing(activity("search", item)),
                        }
                    }
                    _ => {}
                }
            }
            "turn.completed" => {
                self.reply.finished = true;
                self.reply.tokens_in = v["usage"]["input_tokens"].as_u64().unwrap_or(0);
                self.reply.tokens_out = v["usage"]["output_tokens"].as_u64().unwrap_or(0);
            }
            "turn.failed" => {
                self.reply.finished = true;
                self.failure = Some(v["error"]["message"].as_str().unwrap_or("turn failed").into());
            }
            "error" => {
                self.said.push_str(v["message"].as_str().unwrap_or(""));
                self.said.push('\n');
            }
            _ => {}
        }
    }

    /// agy documents `init`, `step_update` and `result` with a `step_type`, not the fields: read tolerantly.
    fn agy(&mut self, v: &Value) {
        let kind = v["type"].as_str().or_else(|| v["event"].as_str()).or_else(|| ["init", "step_update", "result"].into_iter().find(|k| v[*k].is_object())).unwrap_or("");
        let body = if v[kind].is_object() { &v[kind] } else { v };
        for key in ["conversation_id", "conversationId"] {
            if let Some(id) = body[key].as_str().or_else(|| v[key].as_str()) {
                self.reply.cli_session = id.into();
            }
        }
        match kind {
            "step_update" => {
                let step = body["step_type"].as_str().unwrap_or("").to_lowercase();
                let tool = body["tool_name"].as_str().or_else(|| body["tool"].as_str()).or_else(|| body["tool"]["name"].as_str());
                if let Some(tool) = tool {
                    let input = ["tool_args", "arguments", "parameters", "input"].iter().map(|k| &body[*k]).find(|v| v.is_object()).unwrap_or(&body["tool"]["args"]);
                    self.doing(activity(tool, input));
                } else if !["tool", "think", "reason", "user", "input", "system"].iter().any(|w| step.contains(w)) {
                    let delta = ["text_delta", "delta", "text", "content"].iter().find_map(|k| body[*k].as_str().or_else(|| body[*k]["text"].as_str()));
                    self.reply.text.push_str(delta.unwrap_or(""));
                }
            }
            "result" => {
                self.reply.finished = true;
                self.reply.tokens_in = body["usage"]["input_tokens"].as_u64().unwrap_or(0);
                self.reply.tokens_out = body["usage"]["output_tokens"].as_u64().unwrap_or(0);
                let response = body["response"].as_str().unwrap_or("");
                if body["status"].as_str().is_some_and(|s| !s.eq_ignore_ascii_case("success")) {
                    let words = body["error"].as_str().or_else(|| body["error"]["message"].as_str()).filter(|s| !s.is_empty());
                    self.failure = Some(words.unwrap_or(if response.is_empty() { body["status"].as_str().unwrap_or("") } else { response }).into());
                } else {
                    self.last_answer = response.into();
                }
            }
            _ => {}
        }
    }
}

/// The job's log: JSON lines, possibly cut at either end, mixed with plain stderr.
pub fn parse_log(kind: AgentKind, log: &str) -> Reply {
    let mut s = Seeing::default();
    let mut plain_lines = Vec::new();
    for line in log.lines().map(str::trim).filter(|l| !l.is_empty()) {
        match serde_json::from_str::<Value>(line) {
            Ok(v) if v.is_object() => match kind {
                AgentKind::Claude => s.claude(&v),
                AgentKind::Codex => s.codex(&v),
                AgentKind::Agy => s.agy(&v),
            },
            // half an event holds whatever a file it read said: not the CLI's own words
            _ if !line.starts_with('{') && !line.ends_with('}') => plain_lines.push(line),
            _ => {}
        }
    }
    let Seeing { mut reply, failure, said, last_answer, .. } = s;
    // agy's deltas may be cut at the start: its result has the whole answer
    if !last_answer.trim().is_empty() && (kind == AgentKind::Agy || reply.text.is_empty()) {
        reply.text = last_answer.trim().into();
    }
    reply.last_words = one_line(plain_lines.last().copied().unwrap_or(""), 160);
    let plain_said = plain_lines.join("\n");
    if let Some(words) = failure {
        let all = format!("{words}\n{said}{plain_said}");
        reply.error = explain(kind, &all).unwrap_or_else(|| format!("{} 出錯：{}。看下方終端或再送一次", short_name(kind), one_line(&words, 160)));
    } else if !reply.finished {
        reply.error = explain(kind, &format!("{said}{plain_said}")).unwrap_or_default();
    }
    reply
}

// ───────────────────────────── what a turn is told ─────────────────────────────

/// About this much is sent with a turn; more and the CLIs slow down, and agy's one argument overflows.
const BUDGET: usize = 40_000;

/// Sent every turn to every CLI: none of their own memories is relied on, and a reason nobody wrote down is lost.
const RULE: &str = r#"You work on this study for its author, in the current folder. Answer in Traditional Chinese (Taiwan).

## Record rule
This study keeps WHY its data, settings and experiments changed. After you change any of them, end your answer with one fenced block marked `lore` holding JSON:
```lore
{"steps":[{"what":"…","why":"…","observed":"…","changed":"…","about":"data","exp_id":null}],"blocks":[{"id":"data","kind":"data","title":"…","fields":[{"label":"…","value":"…","form":""}]}],"progress":"…"}
```
- `why` is the author's own words from this conversation. Never invent or guess a reason; if there is none, leave it "".
- Before you delete data or change how results are measured: if the author gave no reason for it, ASK first and do nothing yet.
- Numbers of experiments come from the runs. Never type them into blocks.
- `blocks` has the fields of a block: `id` and `kind` as listed below (a new block: a new id, kind `custom`); `form` is "" for text, "equation" for LaTeX, "path" for where something lies. `about` = the block's kind.
- `progress`: what is under way, agreed but not done yet, and next.
"#;

/// What the previous turn was told, so a resumed conversation is sent only what changed.
pub struct Told<'a> {
    pub timeline: &'a [TimelineRecord],
    pub blocks: &'a [Block],
    pub results: &'a str,
    pub progress: &'a str,
}

pub struct Ask<'a> {
    pub kind: AgentKind,
    pub safety: AgentSafetyMode,
    pub prompt: &'a str,
    pub block_id: &'a str,
    /// Where the whole timeline was written on the host; `None` = it could not be.
    pub timeline_file: Option<&'a str>,
    /// The CLI goes on with its own conversation.
    pub resume: bool,
    pub told: Option<Told<'a>>,
}

/// Only the conversation of the turn just before, on the same CLI and host, is gone on with: after a
/// switch or a failure the CLI's memory lacks what happened, and the transcript is sent instead.
pub fn session_to_resume<'a>(chat: &'a Chat, kind: AgentKind, host_id: &str) -> Option<&'a str> {
    let last = chat.turns.last()?;
    let same = last.kind == kind && last.host_id == host_id && matches!(last.state, TurnState::Done | TurnState::Stopped);
    (same && !last.cli_session.is_empty()).then_some(last.cli_session.as_str())
}

/// The experiments' results as they stand, one line each.
pub fn results(bundle: &StudyBundle) -> String {
    let stats = lb_core::stats::summarize_study(bundle, None);
    let line = |e: &lb_core::stats::ExperimentStats| {
        let delta = e.vs_baseline.as_ref().map(|d| format!(" (vs baseline {})", d.formatted_delta)).unwrap_or_default();
        format!("- {} {}: {}{delta} [{:?}]\n", e.exp_id, e.title, e.primary_display, e.status)
    };
    stats.experiments.iter().map(line).collect()
}

fn block_text(b: &Block) -> String {
    let state = if b.state == "draft" { ", draft not yet confirmed by the author" } else { "" };
    let mut out = format!("### {} (id `{}`, kind {}{state})\n", b.title, b.id, b.kind);
    for f in &b.fields {
        let form = if f.form.is_empty() { String::new() } else { format!(" [{}]", f.form) };
        out.push_str(&format!("- {}{form}: {}\n", f.label, f.value));
    }
    out
}

fn step_text(t: &TimelineRecord) -> String {
    let mut head = vec![t.at.chars().take(10).collect::<String>(), t.by.clone(), t.about.clone(), t.exp_id.clone().unwrap_or_default()];
    head.retain(|s| !s.is_empty());
    let mut out = format!("{}. [{}] {}", t.step, head.join(" · "), t.what);
    for (label, value) in [("saw", &t.observed), ("changed", &t.changed)] {
        if !value.is_empty() {
            out.push_str(&format!("; {label}: {value}"));
        }
    }
    let why = if t.why.is_empty() { "(the author gave no reason)" } else { &t.why };
    format!("{out}; why: {why}\n")
}

/// The whole timeline, for the file on the host.
pub fn timeline_markdown(bundle: &StudyBundle) -> String {
    let mut out = format!("# 時間軸：{}\n", bundle.study.name);
    for t in &bundle.timeline {
        out.push_str(&format!("\n## {}. {}\n", t.step, t.what));
        let why = if t.why.is_empty() { "作者沒有說" } else { &t.why };
        let exp = t.exp_id.as_deref().unwrap_or("");
        for (label, value) in [("時間", t.at.as_str()), ("執行", &t.by), ("關於", &t.about), ("實驗", exp), ("理由", why), ("看到", &t.observed), ("之後改", &t.changed)] {
            if !value.is_empty() {
                out.push_str(&format!("- {label}：{value}\n"));
            }
        }
    }
    out
}

/// agy takes the prompt as one argument, so its size counts in bytes.
fn size(kind: AgentKind, s: &str) -> usize {
    let chars = s.chars().count();
    if kind == AgentKind::Agy { chars.max(s.len() / 3) } else { chars }
}

/// Keep the start (`keep_end` false) or the end of `s`, at most `room` big.
fn cut(kind: AgentKind, s: &str, room: usize, keep_end: bool) -> String {
    let (mut used, mut bytes, mut out) = (0usize, 0usize, Vec::new());
    let chars: Box<dyn Iterator<Item = char>> = if keep_end { Box::new(s.chars().rev()) } else { Box::new(s.chars()) };
    for c in chars {
        used += 1;
        bytes += c.len_utf8();
        if used > room || (kind == AgentKind::Agy && bytes / 3 > room) {
            break;
        }
        out.push(c);
    }
    if keep_end {
        out.reverse();
    }
    out.into_iter().collect()
}

fn changes(bundle: &StudyBundle, chat: &Chat, told: &Told, now: &str) -> String {
    let mut out = String::from("## Changed since your last answer\n");
    let start = out.len();
    let steps: String = bundle.timeline.iter().filter(|t| !told.timeline.contains(t)).map(step_text).collect();
    if !steps.is_empty() {
        out.push_str(&format!("Timeline entries, new or edited:\n{steps}"));
    }
    for b in bundle.blocks.iter().filter(|b| !DRAWN_BLOCKS.contains(&b.kind.as_str()) && !told.blocks.contains(b)) {
        out.push_str(&block_text(b));
    }
    for b in told.blocks.iter().filter(|b| !bundle.blocks.iter().any(|n| n.id == b.id)) {
        out.push_str(&format!("The author removed the block `{}`.\n", b.id));
    }
    if now != told.results {
        out.push_str(&format!("Experiment results now:\n{now}"));
    }
    if chat.progress != told.progress {
        out.push_str(&format!("Progress now: {}\n", chat.progress));
    }
    if out.len() == start {
        out.push_str("Nothing.\n");
    }
    out
}

fn study_text(bundle: &StudyBundle, chat: &Chat, now: &str, steps: usize) -> String {
    let mut out = format!("## Study: {}\n{}\n", bundle.study.name, bundle.study.summary);
    out.push_str("\n## Blocks\n");
    for b in bundle.blocks.iter().filter(|b| !DRAWN_BLOCKS.contains(&b.kind.as_str())) {
        out.push_str(&block_text(b));
    }
    out.push_str("\n## Latest timeline entries\n");
    let from = bundle.timeline.len().saturating_sub(steps);
    out.extend(bundle.timeline[from..].iter().map(step_text));
    out.push_str(&format!("\n## Experiment results\n{now}"));
    if !chat.progress.is_empty() {
        out.push_str(&format!("\n## Progress\n{}\n", chat.progress));
    }
    out
}

/// The last six turns as they were said, within `room`; the oldest go first and that is said.
fn transcript(chat: &Chat, kind: AgentKind, room: usize) -> String {
    let all = &chat.turns;
    let mut kept: Vec<String> = Vec::new();
    let mut used = 200;
    for t in all.iter().rev().take(6) {
        let mut one = format!("### Author\n{}\n### {}\n{}\n", t.prompt, t.kind.cli_name(), t.text);
        if !t.error.is_empty() {
            one.push_str(&format!("(this turn failed: {})\n", t.error));
        }
        let n = size(kind, &one);
        if used + n > room {
            if kept.is_empty() && room > used + 500 {
                kept.push(format!("(the start of this turn is cut)\n…{}", cut(kind, &one, room - used, true)));
            }
            break;
        }
        used += n;
        kept.push(one);
    }
    if all.is_empty() {
        return String::new();
    }
    let dropped = all.len().min(6) - kept.len();
    let note = if dropped > 0 { format!("({dropped} of the older turns are left out to stay short.)\n") } else { String::new() };
    kept.reverse();
    format!("## The conversation so far, word for word\n{note}{}", kept.concat())
}

/// The whole prompt of a turn. The author's own words are never cut.
pub fn prompt_for(bundle: &StudyBundle, chat: &Chat, ask: &Ask) -> String {
    let kind = ask.kind;
    let mut head = RULE.to_string();
    if ask.safety == AgentSafetyMode::PlanReadOnly {
        head.push_str("This turn is read-only: read and plan, change nothing.\n");
    }
    let mut tail = match ask.timeline_file {
        Some(f) => format!("\n## The whole timeline\nRead `{f}` when you need what happened earlier.\n"),
        None => "\n## The whole timeline\nIt could not be written to this host: only what is above is known.\n".into(),
    };
    if let Some(b) = bundle.blocks.iter().find(|b| b.id == ask.block_id) {
        tail.push_str(&format!("\nThe author asks you to fill in the block \"{}\" (id `{}`, kind {}). Hand it in under `blocks` with the same id.\n", b.title, b.id, b.kind));
    }
    tail.push_str(&format!("\n## The author says\n{}\n", ask.prompt.replace('\0', "")));
    let room = BUDGET.saturating_sub(size(kind, &head) + size(kind, &tail));

    let now = results(bundle);
    let resumed = ask.told.as_ref().filter(|_| ask.resume);
    let mut steps = 20;
    let mut study = match resumed {
        Some(told) => changes(bundle, chat, told, &now),
        None => study_text(bundle, chat, &now, steps),
    };
    while resumed.is_none() && steps > 0 && size(kind, &study) > room {
        steps -= 1;
        study = study_text(bundle, chat, &now, steps);
    }
    if size(kind, &study) > room {
        study = format!("{}\n(The rest is cut to stay short; read the files.)\n", cut(kind, &study, room.saturating_sub(80), false));
    }
    let past = if ask.resume { String::new() } else { transcript(chat, kind, room.saturating_sub(size(kind, &study))) };
    format!("{head}\n{study}{past}{tail}")
}

// ───────────────────────────── the note ─────────────────────────────

/// The answer without its last fenced `lore` block, that block's body, and how many came before it.
/// A block still being written is cut off too.
pub fn split_lore(text: &str) -> (String, Option<String>, usize) {
    let lines: Vec<&str> = text.lines().collect();
    let mut found: Vec<(usize, usize)> = Vec::new();
    let mut i = 0;
    while i < lines.len() {
        let open = lines[i].trim();
        if open == "```lore" || open.starts_with("```lore ") {
            let end = (i + 1..lines.len()).find(|&j| lines[j].trim().starts_with("```")).unwrap_or(lines.len());
            found.push((i, end));
            i = end;
        }
        i += 1;
    }
    let Some(&(start, end)) = found.last() else {
        return (text.to_string(), None, 0);
    };
    let after = lines.get(end + 1..).unwrap_or_default();
    let shown = [&lines[..start], after].concat().join("\n").trim().to_string();
    (shown, Some(lines[start + 1..end].join("\n")), found.len() - 1)
}

fn word(v: &Value) -> String {
    match v {
        Value::String(s) => s.trim().to_string(),
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        _ => String::new(),
    }
}

/// What can be read of a note, and a line for each part that cannot; `None` = none of it.
pub fn parse_note(body: &str) -> Option<(AgentNote, Vec<String>)> {
    let v: Value = serde_json::from_str(body.trim()).ok()?;
    let o = v.as_object()?;
    let mut note = AgentNote { progress: o.get("progress").map(word).unwrap_or_default(), ..Default::default() };
    let mut problems = Vec::new();
    let list = |key: &str, problems: &mut Vec<String>| match o.get(key) {
        Some(Value::Array(a)) => a.clone(),
        Some(Value::Null) | None => vec![],
        Some(_) => {
            problems.push(format!("紀錄裡的 {key} 格式不對，沒有寫進研究"));
            vec![]
        }
    };
    for s in list("steps", &mut problems) {
        let what = word(&s["what"]);
        if what.is_empty() {
            problems.push("有一筆時間軸沒寫做了什麼，沒有收".into());
            continue;
        }
        let some = |k: &str| Some(word(&s[k])).filter(|x| !x.is_empty());
        note.steps.push(TimelineRecord {
            what,
            why: word(&s["why"]),
            observed: word(&s["observed"]),
            changed: word(&s["changed"]),
            about: word(&s["about"]),
            exp_id: some("exp_id"),
            ..Default::default()
        });
    }
    for b in list("blocks", &mut problems) {
        let (id, title) = (word(&b["id"]), word(&b["title"]));
        if id.is_empty() && title.is_empty() {
            problems.push("有一個區塊沒有 id 也沒有名稱，沒有收".into());
            continue;
        }
        let fields = b["fields"].as_array().into_iter().flatten().filter_map(|f| {
            let label = word(&f["label"]);
            (!label.is_empty()).then(|| BlockField { label, value: word(&f["value"]), form: word(&f["form"]), ..Default::default() })
        });
        note.blocks.push(Block {
            id,
            kind: word(&b["kind"]),
            title,
            wide: b["wide"].as_bool().unwrap_or(false),
            fields: fields.collect(),
            ..Default::default()
        });
    }
    Some((note, problems))
}

/// What the author has said yes to: it has content and is no agent's draft.
pub fn confirmed(b: &Block) -> bool {
    b.state != "draft" && b.fields.iter().any(|f| !f.value.trim().is_empty())
}

fn fill(into: &mut Block, from: &Block) {
    if !from.title.is_empty() {
        into.title = from.title.clone();
    }
    for f in &from.fields {
        match into.fields.iter_mut().find(|x| x.label == f.label) {
            Some(x) if !f.value.is_empty() => {
                x.value = f.value.clone();
                if !f.form.is_empty() {
                    x.form = f.form.clone();
                }
            }
            Some(_) => {}
            None => into.fields.push(f.clone()),
        }
    }
    into.state = "draft".into();
}

fn free_id(blocks: &[Block], stem: &str) -> String {
    (2..).map(|n| format!("{stem}_{n}")).find(|id| !blocks.iter().any(|b| &b.id == id)).unwrap()
}

/// Write a note into the study. Entries carry the turn's id, so the same turn read twice is written once.
/// Returns what was written, and a line for each part refused.
pub fn apply_note(bundle: &mut StudyBundle, note: &AgentNote, turn: &str, by: &str, now: &str) -> (AgentNote, Vec<String>) {
    let ours = |extra: &std::collections::BTreeMap<String, Value>| extra.get("turn").and_then(Value::as_str) == Some(turn);
    let tag = || [("turn".to_string(), Value::from(turn))].into();
    let mut done = AgentNote { progress: note.progress.clone(), ..Default::default() };
    let mut problems = Vec::new();

    done.steps = bundle.timeline.iter().filter(|t| ours(&t.extra)).cloned().collect();
    if done.steps.is_empty() {
        for s in &note.steps {
            let mut s = s.clone();
            s.step = bundle.timeline.iter().map(|t| t.step).max().unwrap_or(0) + 1;
            s.at = now.into();
            s.by = by.into();
            s.extra = tag();
            s.exp_id = s.exp_id.filter(|id| bundle.experiments.iter().any(|e| &e.id == id));
            bundle.timeline.push(s.clone());
            done.steps.push(s);
        }
    }

    done.blocks = bundle.blocks.iter().filter(|b| ours(&b.extra)).cloned().collect();
    if !done.blocks.is_empty() {
        return (done, problems);
    }
    for b in &note.blocks {
        let id_ok = !b.id.is_empty() && b.id.chars().count() <= 64 && b.id.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '-');
        let at = bundle.blocks.iter().position(|x| x.id == b.id);
        let drawn = |kind: &str| DRAWN_BLOCKS.contains(&kind);
        if drawn(&b.kind) || drawn(&b.id) || at.is_some_and(|i| drawn(&bundle.blocks[i].kind)) {
            let name = if b.title.is_empty() { &b.id } else { &b.title };
            problems.push(format!("「{name}」是研究自己畫出來的區塊，不能寫入"));
            continue;
        }
        // said again as it stands: nothing to decide, no second copy
        let same = |x: &Block| (b.title.is_empty() || b.title == x.title) && b.fields.iter().all(|f| f.value.is_empty() || x.fields.iter().any(|o| o.label == f.label && o.value == f.value));
        if at.is_some_and(|i| confirmed(&bundle.blocks[i]) && same(&bundle.blocks[i])) {
            continue;
        }
        let written = match at {
            Some(i) if confirmed(&bundle.blocks[i]) => {
                // an earlier draft still waiting beside it is brought up to date, not piled upon
                let beside = bundle.blocks.iter().position(|x| x.state == "draft" && x.extra.get("beside").and_then(Value::as_str) == Some(b.id.as_str()));
                let i = beside.unwrap_or_else(|| {
                    let mut new = bundle.blocks[i].clone();
                    new.id = free_id(&bundle.blocks, &b.id);
                    new.fields.iter_mut().for_each(|f| f.value.clear());
                    // the same labels, the new values: the author compares the two
                    new.fields.retain(|f| b.fields.iter().any(|x| x.label == f.label));
                    new.extra = [("beside".to_string(), Value::from(b.id.as_str()))].into();
                    bundle.blocks.insert(i + 1, new);
                    i + 1
                });
                fill(&mut bundle.blocks[i], b);
                i
            }
            Some(i) => {
                fill(&mut bundle.blocks[i], b);
                i
            }
            None => {
                let kind = if b.kind.is_empty() { "custom".to_string() } else { b.kind.clone() };
                let id = if id_ok { b.id.clone() } else { free_id(&bundle.blocks, "note") };
                let title = if b.title.is_empty() { id.clone() } else { b.title.clone() };
                bundle.blocks.push(Block { id, kind, title, state: "draft".into(), ..b.clone() });
                bundle.blocks.len() - 1
            }
        };
        bundle.blocks[written].extra.insert("turn".into(), turn.into());
        done.blocks.push(bundle.blocks[written].clone());
    }
    (done, problems)
}

// ───────────────────────────── models and usage ─────────────────────────────

fn model(id: &str, label: &str, efforts: &[&str]) -> AgentModel {
    AgentModel { id: id.into(), label: label.into(), efforts: efforts.iter().map(|s| (*s).into()).collect() }
}

const EFFORTS: [&str; 5] = ["low", "medium", "high", "xhigh", "max"];

/// Claude Code cannot list models: its aliases.
pub fn claude_models() -> Vec<AgentModel> {
    [("opus", "Opus"), ("sonnet", "Sonnet"), ("haiku", "Haiku"), ("fable", "Fable")].map(|(id, label)| model(id, label, &EFFORTS)).into()
}

/// `agy models`: `<id>\t<label>` lines.
pub fn agy_models(out: &str) -> Vec<AgentModel> {
    let line = |l: &str| {
        let (id, label) = l.trim().split_once('\t')?;
        let fixed = ["-low", "-medium", "-high", "-xhigh", "-max"].iter().any(|s| id.ends_with(s));
        plain(id).then(|| model(id, label.trim(), if fixed { &[] } else { &EFFORTS }))
    };
    out.lines().filter_map(line).collect()
}

/// Codex's `models_cache.json`: what it lists, best first.
pub fn codex_models(json: &str) -> Vec<AgentModel> {
    let v: Value = serde_json::from_str(json).unwrap_or_default();
    let mut list: Vec<&Value> = v["models"].as_array().into_iter().flatten().filter(|m| m["visibility"] == "list").collect();
    list.sort_by_key(|m| m["priority"].as_i64().unwrap_or(i64::MAX));
    let one = |m: &Value| {
        let id = m["slug"].as_str().filter(|s| plain(s))?;
        let efforts: Vec<&str> = m["supported_reasoning_levels"].as_array().into_iter().flatten().filter_map(|e| e["effort"].as_str().or_else(|| e.as_str())).filter(|s| plain(s)).collect();
        Some(model(id, m["display_name"].as_str().unwrap_or(id), &efforts))
    };
    list.into_iter().filter_map(one).collect()
}

fn time(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.as_i64().and_then(|s| DateTime::from_timestamp(s, 0)).map(|t| t.to_rfc3339()).unwrap_or_default(),
        _ => String::new(),
    }
}

fn agy_walk(v: &Value, group: &str, usage: &mut AgentUsage, silent: &mut bool) {
    match v {
        Value::Array(a) => a.iter().for_each(|x| agy_walk(x, group, usage, silent)),
        Value::Object(o) => {
            let pick = |keys: &[&str]| keys.iter().find_map(|k| o.get(*k));
            let num = |keys: &[&str]| pick(keys).and_then(Value::as_f64);
            let name = pick(&["display_name", "displayName", "name", "label", "window"]).map(word).unwrap_or_default();
            let used = num(&["used_percent", "usedPercent", "used_percentage"])
                .or_else(|| num(&["remaining_percentage", "remainingPercentage", "remaining_percent"]).map(|r| 100.0 - r))
                .or_else(|| num(&["remaining_fraction", "remainingFraction"]).map(|r| (1.0 - r) * 100.0));
            let resets = pick(&["reset_time", "resetTime", "resets_at", "resetsAt"]).map(time).unwrap_or_default();
            let label = [group, name.as_str()].into_iter().filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" · ");
            match used {
                Some(used) => usage.windows.push(UsageWindow { label, used_percent: (used * 10.0).round() / 10.0, resets_at: resets }),
                // a bucket that names a reset but no amount: not guessed
                None if !resets.is_empty() => *silent = true,
                None => {}
            }
            let inner = if used.is_none() && !name.is_empty() { name.as_str() } else { group };
            o.values().filter(|x| x.is_object() || x.is_array()).for_each(|x| agy_walk(x, inner, usage, silent));
        }
        _ => {}
    }
}

/// `agy usage --json`.
pub fn agy_usage(out: &str) -> AgentUsage {
    let mut usage = AgentUsage::default();
    let mut silent = false;
    let from = out.find(['{', '[']).unwrap_or(out.len());
    if let Some(Ok(v)) = serde_json::Deserializer::from_str(&out[from..]).into_iter::<Value>().next() {
        agy_walk(&v, "", &mut usage, &mut silent);
    }
    if usage.windows.is_empty() {
        usage.note = "讀不到 agy 的用量，請在終端機輸入 agy usage".into();
    } else if silent {
        usage.note = "有些額度 agy 沒有給數字，請在終端機輸入 agy usage".into();
    }
    usage
}

/// The `"rate_limits":{…}` of Codex's latest session, and nothing else from it.
pub fn codex_usage(found: &str) -> AgentUsage {
    let mut usage = AgentUsage::default();
    let v: Value = found.trim().strip_prefix("\"rate_limits\":").and_then(|s| serde_json::from_str(s).ok()).unwrap_or_default();
    for key in ["primary", "secondary"] {
        let w = &v[key];
        let Some(used) = w["used_percent"].as_f64() else { continue };
        let label = match w["window_minutes"].as_u64() {
            Some(10080) => "每週".to_string(),
            Some(m) if m > 0 && m % 1440 == 0 => format!("{} 天", m / 1440),
            Some(m) if m > 0 && m % 60 == 0 => format!("{} 小時", m / 60),
            Some(m) => format!("{m} 分鐘"),
            None => key.to_string(),
        };
        usage.windows.push(UsageWindow { label, used_percent: used, resets_at: time(&w["resets_at"]) });
    }
    if usage.windows.is_empty() {
        usage.note = "這台主機還沒有 Codex 的用量紀錄，用 Codex 送一句後再看".into();
    }
    usage
}

#[cfg(test)]
mod tests {
    use super::*;
    use lb_core::remote::ChatTurn;
    use serde_json::json;

    fn call(kind: AgentKind) -> Invocation<'static> {
        Invocation { kind, model: "m-1", effort: "high", safety: AgentSafetyMode::WorkspaceEdit, session: "", prompt_file: "~/.lorelab/prompts/t.md" }
    }

    #[test]
    fn command_lines_are_exact_and_never_skip_permissions() {
        let file = "\"$HOME\"/'.lorelab/prompts/t.md'";
        let line = |c: Invocation| command(&c).unwrap().strip_prefix(&format!("{PATH}; ")).unwrap().to_string();
        let read = AgentSafetyMode::PlanReadOnly;
        assert_eq!(line(call(AgentKind::Claude)), format!("{{ rm -f {file}; claude -p --output-format stream-json --verbose --model 'm-1' --effort 'high' --permission-mode acceptEdits; }} < {file}"));
        assert_eq!(
            line(Invocation { safety: read, session: "s-1", model: "", effort: "", ..call(AgentKind::Claude) }),
            format!("{{ rm -f {file}; claude -p --output-format stream-json --verbose --permission-mode plan --resume 's-1'; }} < {file}")
        );
        assert_eq!(line(call(AgentKind::Codex)), format!("{{ rm -f {file}; codex exec --json --skip-git-repo-check --sandbox workspace-write -m 'm-1' -c 'model_reasoning_effort=high' -; }} < {file}"));
        assert_eq!(
            line(Invocation { safety: read, session: "s-1", model: "", effort: "", ..call(AgentKind::Codex) }),
            format!("{{ rm -f {file}; codex exec --json --skip-git-repo-check --sandbox read-only resume 's-1' -; }} < {file}")
        );
        assert_eq!(line(call(AgentKind::Agy)), format!("p=$(cat {file}) || exit 1; rm -f {file}; agy -p=\"$p\" --output-format stream-json --mode accept-edits --model 'm-1' --effort 'high'"));
        assert_eq!(
            line(Invocation { safety: read, session: "c-1", model: "g-9-high", ..call(AgentKind::Agy) }),
            format!("p=$(cat {file}) || exit 1; rm -f {file}; agy -p=\"$p\" --output-format stream-json --mode plan --model 'g-9-high' --conversation 'c-1'")
        );
        for kind in AgentKind::all() {
            let full = command(&Invocation { safety: AgentSafetyMode::FullWithConfirm, ..call(kind) }).unwrap();
            assert!(!full.contains("dangerous") && !full.contains("bypass"), "{full}");
            for bad in ["--dangerously-skip-permissions", "a b", "x;rm", "$(x)", "it's"] {
                assert!(command(&Invocation { model: bad, ..call(kind) }).is_err(), "{bad}");
                assert!(command(&Invocation { session: bad, ..call(kind) }).is_err(), "{bad}");
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn an_awkward_prompt_reaches_each_cli_as_written() {
        use std::os::unix::fs::PermissionsExt;
        let prompt = "it's \"quoted\" `tick` $(touch PWNED) ${HOME}\nLORE_PROMPT\nEOF\n-n \\ 中文";
        for kind in AgentKind::all() {
            let dir = tempfile::tempdir().unwrap();
            let bin = dir.path().join(kind.cli_name());
            // agy reads its `-p=` value, the others stdin
            std::fs::write(&bin, "#!/bin/sh\ncase \"$1\" in -p=*) printf '%s' \"${1#-p=}\" > got ;; *) cat > got ;; esac\nexit 7\n").unwrap();
            std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o700)).unwrap();
            let file = dir.path().join("p'r ompt.md");
            std::fs::write(&file, prompt).unwrap();
            let line = command(&Invocation { prompt_file: file.to_str().unwrap(), ..call(kind) }).unwrap();
            let path = format!("{}:/usr/bin:/bin", dir.path().display());
            let out = std::process::Command::new("sh").args(["-c", &line]).env("PATH", path).current_dir(dir.path()).output().unwrap();
            assert_eq!(out.status.code(), Some(7), "{kind:?}: {}", String::from_utf8_lossy(&out.stderr));
            assert_eq!(std::fs::read_to_string(dir.path().join("got")).unwrap(), prompt, "{kind:?}");
            assert!(!file.exists() && !dir.path().join("PWNED").exists(), "{kind:?}");
        }
    }

    fn lines(v: &[Value]) -> String {
        v.iter().map(Value::to_string).collect::<Vec<_>>().join("\n")
    }

    #[test]
    fn claude_log_gives_text_doing_session_and_tokens() {
        let log = format!(
            "tent\":\"the rate limit in a file it read\"}}]}}\nsome warning on stderr\n{}\n{{\"type\":\"assist",
            lines(&[
                json!({"type":"system","subtype":"init","session_id":"s-1"}),
                json!({"type":"assistant","message":{"content":[{"type":"text","text":"先看資料。"},{"type":"tool_use","name":"Read","input":{"file_path":"a.py"}}]},"session_id":"s-1"}),
                json!({"type":"user","message":{"content":[{"type":"tool_result","content":"quota"}]}}),
                json!({"type":"assistant","message":{"content":[{"type":"tool_use","name":"Edit","input":{"file_path":"train.py"}},{"type":"tool_use","name":"Bash","input":{"command":"ls\n-la"}}]}}),
                json!({"type":"assistant","message":{"content":[{"type":"text","text":"改好了。"}]}}),
                json!({"type":"future_event","x":1}),
                json!({"type":"result","subtype":"success","is_error":false,"result":"改好了。","session_id":"s-1","usage":{"input_tokens":5,"cache_read_input_tokens":100,"output_tokens":9}}),
            ])
        );
        let r = parse_log(AgentKind::Claude, &log);
        assert_eq!(r.text, "先看資料。\n\n改好了。");
        assert_eq!(r.doing, ["讀 a.py", "改 train.py", "執行 ls"]);
        assert_eq!((r.cli_session.as_str(), r.tokens_in, r.tokens_out, r.error.as_str(), r.finished), ("s-1", 105, 9, "", true));
        // the start fell out of the tail: the result still has the answer
        let tail = lines(&[json!({"type":"result","subtype":"success","result":"整段回覆","session_id":"s-1"})]);
        assert_eq!(parse_log(AgentKind::Claude, &tail).text, "整段回覆");
    }

    #[test]
    fn codex_log_gives_text_doing_session_and_tokens() {
        let log = format!(
            "Reading prompt from stdin...\n{}",
            lines(&[
                json!({"type":"thread.started","thread_id":"t-1"}),
                json!({"type":"turn.started"}),
                json!({"type":"item.started","item":{"id":"i0","type":"command_execution","command":"pytest -q"}}),
                json!({"type":"item.completed","item":{"id":"i0","type":"command_execution","command":"pytest -q","exit_code":0}}),
                json!({"type":"item.completed","item":{"id":"i1","type":"file_change","changes":[{"path":"a.py","kind":"update"}]}}),
                json!({"type":"item.completed","item":{"id":"i2","type":"reasoning","text":"hmm"}}),
                json!({"type":"error","message":"Reconnecting... 1/5"}),
                json!({"type":"item.completed","item":{"id":"i3","type":"agent_message","text":"做好了"}}),
                json!({"type":"turn.completed","usage":{"input_tokens":20,"output_tokens":3}}),
            ])
        );
        let r = parse_log(AgentKind::Codex, &log);
        assert_eq!((r.text.as_str(), r.cli_session.as_str(), r.tokens_in, r.tokens_out, r.error.as_str()), ("做好了", "t-1", 20, 3, ""));
        assert_eq!(r.doing, ["執行 pytest -q", "改 a.py"]);
    }

    #[test]
    fn agy_log_is_read_whatever_shape_its_events_take() {
        let flat = lines(&[
            json!({"type":"init","conversation_id":"c-1"}),
            json!({"type":"step_update","step_type":"tool_call","tool_name":"write_to_file","tool_args":{"TargetFile":"a.py"}}),
            json!({"type":"step_update","step_type":"thinking","text":"不要顯示"}),
            json!({"type":"step_update","step_type":"planner_response","text_delta":"好"}),
            json!({"type":"step_update","step_type":"planner_response","text_delta":"了"}),
        ]);
        let r = parse_log(AgentKind::Agy, &flat);
        assert_eq!((r.text.as_str(), r.cli_session.as_str(), r.finished), ("好了", "c-1", false));
        assert_eq!(r.doing, ["改 a.py"]);
        let nested = lines(&[json!({"result":{"conversation_id":"c-2","status":"SUCCESS","response":"全部回覆","usage":{"input_tokens":7,"output_tokens":2}}})]);
        let r = parse_log(AgentKind::Agy, &format!("{flat}\n{nested}"));
        assert_eq!((r.text.as_str(), r.cli_session.as_str(), r.tokens_in, r.tokens_out), ("全部回覆", "c-2", 7, 2));
    }

    #[test]
    fn a_failure_says_what_to_do() {
        let why = |kind, log: &str| parse_log(kind, log).error;
        for kind in AgentKind::all() {
            let cli = kind.cli_name();
            assert!(why(kind, &format!("bash: line 1: {cli}: command not found")).contains("一鍵安裝"), "{cli}");
            assert!(why(kind, &format!("/bin/sh: 1: {cli}: not found")).contains("一鍵安裝"), "{cli}");
        }
        let claude = lines(&[json!({"type":"result","subtype":"success","is_error":true,"result":"Invalid API key · Please run /login"})]);
        assert!(why(AgentKind::Claude, &claude).contains("claude auth login"));
        let codex = lines(&[json!({"type":"turn.failed","error":{"message":"You've hit your usage limit. Upgrade to Pro"}})]);
        assert!(why(AgentKind::Codex, &codex).contains("用量到上限"));
        assert!(why(AgentKind::Codex, "Error: Not logged in").contains("codex login"));
        let agy = lines(&[json!({"type":"result","status":"ERROR","error":"RESOURCE_EXHAUSTED (code 429)"})]);
        assert!(why(AgentKind::Agy, &agy).contains("用量到上限"));
        assert!(why(AgentKind::Agy, "Error: conversation \"c-9\" not found").contains("接不回"));
        let other = lines(&[json!({"type":"result","subtype":"error_max_turns","is_error":true})]);
        assert!(why(AgentKind::Claude, &other).contains("error_max_turns"));
        let r = parse_log(AgentKind::Claude, "Traceback: boom");
        assert_eq!((r.error.as_str(), r.last_words.as_str()), ("", "Traceback: boom"));
    }

    fn study() -> StudyBundle {
        let mut b = lb_core::fake::sample_study_bundle();
        (b.blocks, b.timeline) = (default_blocks(), b.timeline.split_off(5));
        b.timeline.iter_mut().zip(1..).for_each(|(t, n)| (t.step, t.why) = (n, String::new()));
        b
    }

    fn turn(kind: AgentKind, host: &str, prompt: &str, text: &str) -> ChatTurn {
        ChatTurn {
            id: "t".into(),
            host_id: host.into(),
            kind,
            model: String::new(),
            effort: String::new(),
            safety: Default::default(),
            prompt: prompt.into(),
            state: TurnState::Done,
            text: text.into(),
            doing: vec![],
            error: String::new(),
            cli_session: "s-1".into(),
            tokens_in: 0,
            tokens_out: 0,
            started_at: String::new(),
            ended_at: String::new(),
            note: Default::default(),
        }
    }

    fn ask(kind: AgentKind) -> Ask<'static> {
        Ask { kind, safety: Default::default(), prompt: "把驗證集重切", block_id: "", timeline_file: Some("~/w/.lorelab/timeline.md"), resume: false, told: None }
    }

    #[test]
    fn a_new_cli_is_told_everything_and_the_last_six_turns() {
        let mut b = study();
        b.timeline[0].why = "細邊緣太差".into();
        b.blocks[0].fields[0].value = "胸部影像".into();
        let turns = (1..=8).map(|n| turn(AgentKind::Agy, "gpu-01", &format!("第{n}句"), &format!("回{n}"))).collect();
        let chat = Chat { turns, progress: "E3 待跑".into() };
        assert_eq!(session_to_resume(&chat, AgentKind::Claude, "gpu-01"), None);
        assert_eq!(session_to_resume(&chat, AgentKind::Agy, "nas-01"), None);
        assert_eq!(session_to_resume(&chat, AgentKind::Agy, "gpu-01"), Some("s-1"));
        let p = prompt_for(&b, &chat, &Ask { block_id: "test", ..ask(AgentKind::Claude) });
        for part in [&b.study.summary, "胸部影像", "why: 細邊緣太差", "why: (the author gave no reason)", "E3 待跑", "- E1 ", "第3句", "回8", "~/w/.lorelab/timeline.md", "id `test`", "ASK first", "把驗證集重切", "```lore"] {
            assert!(p.contains(part), "{part}\n{p}");
        }
        assert!(!p.contains("第2句") && !p.contains("left out"), "{p}");
        let none = prompt_for(&b, &chat, &Ask { timeline_file: None, safety: AgentSafetyMode::PlanReadOnly, ..ask(AgentKind::Claude) });
        assert!(none.contains("could not be written") && none.contains("read-only"));
    }

    #[test]
    fn a_long_talk_drops_the_oldest_first_and_says_so() {
        let turns = (1..=6).map(|n| turn(AgentKind::Codex, "gpu-01", &format!("第{n}句"), &"長".repeat(9_000))).collect();
        let chat = Chat { turns, progress: String::new() };
        let p = prompt_for(&study(), &chat, &ask(AgentKind::Claude));
        assert!(p.chars().count() <= 40_000, "{}", p.chars().count());
        assert!(p.contains("第6句") && p.contains("第4句") && !p.contains("第1句") && p.contains("left out"));
        let agy = prompt_for(&study(), &chat, &ask(AgentKind::Agy));
        assert!(agy.len() <= 123_000, "{}", agy.len());
        let huge = Chat { turns: vec![turn(AgentKind::Codex, "gpu-01", "大", &format!("{}結尾", "長".repeat(90_000)))], progress: String::new() };
        let p = prompt_for(&study(), &huge, &ask(AgentKind::Claude));
        assert!(p.chars().count() <= 40_100 && p.contains("結尾") && p.contains("is cut"));
    }

    #[test]
    fn a_resumed_talk_is_sent_only_what_changed() {
        let before = study();
        let mut b = study();
        b.timeline.push(TimelineRecord { step: 3, what: "刪掉模糊影像".into(), why: "標不準".into(), ..Default::default() });
        b.blocks[0].fields[0].value = "新內容".into();
        let now = results(&before);
        let chat = Chat { turns: vec![turn(AgentKind::Claude, "gpu-01", "舊的話", "舊回覆")], progress: "下一步".into() };
        let told = || Told { timeline: &before.timeline, blocks: &before.blocks, results: &now, progress: "" };
        let p = prompt_for(&b, &chat, &Ask { resume: true, told: Some(told()), ..ask(AgentKind::Claude) });
        assert!(p.contains("刪掉模糊影像") && p.contains("新內容") && p.contains("下一步") && p.contains("ASK first"), "{p}");
        for gone in ["舊的話", "舊回覆", "細小邊緣", "id `test`", "Experiment results"] {
            assert!(!p.contains(gone), "{gone}\n{p}");
        }
        let same = prompt_for(&before, &Chat::default(), &Ask { resume: true, told: Some(told()), ..ask(AgentKind::Claude) });
        assert!(same.contains("last answer\nNothing."), "{same}");
    }

    #[test]
    fn the_last_lore_block_is_cut_out_and_read_tolerantly() {
        let text = "好。\n```lore\n{\"old\":1}\n```\n再來\n```lore\n{\"steps\":[{\"what\":\"重切\",\"why\":null,\"exp_id\":null,\"by\":\"author\",\"step\":99},{\"why\":\"x\"}],\"blocks\":[{\"id\":\"data\",\"fields\":[{\"label\":\"數量\",\"value\":1200}]}],\"progress\":\"跑 E3\"}\n```\n完";
        let (shown, body, earlier) = split_lore(text);
        assert_eq!((shown.as_str(), earlier), ("好。\n```lore\n{\"old\":1}\n```\n再來\n完", 1));
        let (note, problems) = parse_note(&body.unwrap()).unwrap();
        assert_eq!((note.steps.len(), note.blocks[0].fields[0].value.as_str(), note.progress.as_str(), problems.len()), (1, "1200", "跑 E3", 1));
        assert_eq!((note.steps[0].by.as_str(), note.steps[0].step), ("", 0));
        assert_eq!(split_lore("寫到一半\n```lore\n{\"st").0, "寫到一半");
        assert!(parse_note("{oops").is_none() && parse_note("[1]").is_none());
    }

    #[test]
    fn a_note_never_overwrites_what_the_author_confirmed_and_is_written_once() {
        let mut b = study();
        b.blocks[0].fields[0].value = "作者寫的".into();
        let block = |id: &str, kind: &str, value: &str| Block { id: id.into(), kind: kind.into(), fields: vec![BlockField { label: "內容".into(), value: value.into(), ..Default::default() }], ..Default::default() };
        let note = AgentNote {
            steps: vec![TimelineRecord { what: "重切".into(), by: "author".into(), exp_id: Some("E9".into()), ..Default::default() }],
            blocks: vec![block("data", "data", "新的"), block("test", "test", "100 張"), block("prep", "", "resize"), block("timeline", "timeline", "x"), block("y", "experiments", "1")],
            progress: String::new(),
        };
        let (done, problems) = apply_note(&mut b, &note, "t1", "codex", "2026-12-28T00:00:00Z");
        assert_eq!(problems.len(), 2, "{problems:?}");
        let s = b.timeline.last().unwrap();
        assert_eq!((s.step, s.by.as_str(), s.at.as_str(), s.exp_id.as_deref()), (3, "codex", "2026-12-28T00:00:00Z", None));
        let get = |id: &str| b.blocks.iter().find(|x| x.id == id).unwrap().clone();
        assert_eq!((get("data").fields[0].value.as_str(), get("data").state.as_str()), ("作者寫的", ""));
        assert_eq!((get("data_2").fields[0].value.as_str(), get("data_2").state.as_str(), get("data_2").title.as_str()), ("新的", "draft", "資料集"));
        assert_eq!(b.blocks[1].id, "data_2");
        // an empty block is filled in place, its other labels kept
        assert_eq!((get("test").fields.len(), get("test").state.as_str()), (2, "draft"));
        assert_eq!((get("prep").kind.as_str(), get("prep").title.as_str()), ("custom", "prep"));
        assert_eq!(done.blocks.len(), 3);
        let n = b.blocks.len();
        let echo = AgentNote { blocks: vec![block("data", "data", "作者寫的")], ..Default::default() };
        assert!(apply_note(&mut b.clone(), &echo, "t9", "claude", "").0.blocks.is_empty());
        assert_eq!(b.blocks.len(), n);

        let (timeline, blocks) = (b.timeline.clone(), b.blocks.clone());
        let (again, _) = apply_note(&mut b, &note, "t1", "codex", "2026-12-29T00:00:00Z");
        assert_eq!((again.steps, &b.timeline, &b.blocks), (done.steps, &timeline, &blocks));
        // the next turn's answer to the same confirmed block updates the waiting draft
        let next = AgentNote { blocks: vec![block("data", "data", "更新")], ..Default::default() };
        apply_note(&mut b, &next, "t2", "claude", "2026-12-29T00:00:00Z");
        assert_eq!(b.blocks.len(), blocks.len());
        assert_eq!(b.blocks[1].fields[0].value, "更新");
    }

    #[test]
    fn models_and_usage_are_only_what_the_cli_says() {
        let agy = agy_models("Fetching available models...\ng-9\tNine\ng-9-high\tNine (High)\n");
        assert_eq!((agy.len(), agy[0].efforts.len(), agy[1].efforts.len()), (2, 5, 0));
        assert_eq!(claude_models().len(), 4);
        let cache = json!({"models":[{"slug":"b","display_name":"B","visibility":"list","priority":2,"supported_reasoning_levels":[{"effort":"low"}]},{"slug":"a","visibility":"list","priority":1},{"slug":"h","visibility":"hide"}]});
        let codex = codex_models(&cache.to_string());
        assert_eq!(codex.iter().map(|m| (m.id.as_str(), m.label.as_str(), m.efforts.len())).collect::<Vec<_>>(), [("a", "a", 0), ("b", "B", 1)]);
        assert!(codex_models("").is_empty());

        let u = codex_usage("\"rate_limits\":{\"primary\":{\"used_percent\":12.5,\"window_minutes\":300,\"resets_at\":1798000000},\"secondary\":{\"used_percent\":40,\"window_minutes\":10080},\"credits\":null}\n");
        assert_eq!(u.windows.iter().map(|w| (w.label.as_str(), w.used_percent)).collect::<Vec<_>>(), [("5 小時", 12.5), ("每週", 40.0)]);
        assert!(u.windows[0].resets_at.starts_with("2026-12-") && u.note.is_empty());
        assert!(!codex_usage("").note.is_empty());

        let out = json!({"groups":[{"display_name":"Gemini","buckets":[{"window":"weekly","remaining_fraction":0.75,"reset_time":"2027-01-01T00:00:00Z"},{"window":"5h","reset_time":"x"}]}]});
        let u = agy_usage(&format!("warning\n{out}\n"));
        assert_eq!((u.windows.len(), u.windows[0].label.as_str(), u.windows[0].used_percent), (1, "Gemini · weekly", 25.0));
        assert!(u.note.contains("沒有給數字"));
        assert!(agy_usage("Not signed in").windows.is_empty() && !agy_usage("{}").note.is_empty());
    }
}
