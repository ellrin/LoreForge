//! The job methods of [`lb_core::HostBackend`] (contract: `lb_core::jobs`). This Mac and a Linux
//! machine over SSH run the same `sh` scripts.

use std::collections::BTreeMap;
use std::time::Duration;

use lb_core::jobs::{JobSpec, JobState, JobStatus, valid_id};
use lb_core::types::{HostConfig, HostKind};

use crate::{SystemHostBackend, shell_quote, shell_quote_path};

const TIMEOUT: Duration = Duration::from_secs(30);
const NOW: &str = "date -u +%Y-%m-%dT%H:%M:%SZ";
const NAP: &str = "{ sleep 0.1 2>/dev/null || sleep 1; }";

/// What tmux runs. The command gets a login bash (his usual PATH) in a child, so an interrupt
/// reaches it while this script lives on to write how it ended.
fn run_script(job: &JobSpec) -> Result<String, String> {
    let mut body = String::from("cd \"$HOME\"");
    if !job.cwd.trim().is_empty() {
        body.push_str(&format!(" && cd {}", shell_quote_path(&job.cwd)));
    }
    body.push_str(" || exit 1\nexport PYTHONUNBUFFERED=1\n");
    for (key, value) in &job.env {
        let name = !key.is_empty() && !key.starts_with(|c: char| c.is_ascii_digit()) && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_');
        if !name {
            return Err(format!("環境變數名稱不能用：{key}"));
        }
        body.push_str(&format!("export {key}={}\n", shell_quote(value)));
    }
    body.push_str(&job.command);
    body.push('\n');
    Ok(format!(
        "#!/bin/sh\n\
         trap : INT\n\
         D=$(cd \"$(dirname \"$0\")\" && pwd)\n\
         echo $$ > \"$D/pid\"\n\
         export LORELAB_OUT=\"$D/out\"\n\
         SH=$(command -v bash) || SH=sh\n\
         \"$SH\" -l -c {} >> \"$D/out.log\" 2>&1 < /dev/null\n\
         code=$?\n\
         {NOW} > \"$D/ended\"\n\
         echo \"$code\" > \"$D/exit.tmp\" && mv \"$D/exit.tmp\" \"$D/exit\"\n",
        shell_quote(&body)
    ))
}

/// What goes to the host: whatever his login shell there is, the script is for sh.
fn for_host(kind: HostKind, script: String) -> String {
    if kind == HostKind::LocalMac { script } else { format!("sh -c {}", shell_quote(&script)) }
}

fn parse_status(out: &str) -> Option<JobStatus> {
    let (_, rest) = out.split_once("__JOB__\n")?;
    let (head, rest) = rest.split_once("\n__METRICS__\n")?;
    let (metrics, log) = rest.split_once("\n__LOG__\n")?;
    let mut head = head.split('\n').map(str::trim);
    let mut next = || head.next().unwrap_or("");
    let (alive, exit, started, ended) = (next() == "1", next().parse::<i32>().ok(), next(), next());
    let state = match exit {
        Some(0) => JobState::Done,
        Some(_) => JobState::Failed,
        None if alive => JobState::Running,
        None => JobState::Interrupted,
    };
    let time = |t: &str| (!t.is_empty()).then(|| t.to_string());
    // a progress bar rewrites its line with `\r`: keep what a terminal would show
    let mut log: String = log.split_inclusive('\n').map(|l| l.trim_end_matches(['\r', '\n']).rsplit('\r').next().unwrap_or("").to_string() + if l.ends_with('\n') { "\n" } else { "" }).collect();
    let numbers = match metrics.trim() {
        "" => BTreeMap::new(),
        text => metric_numbers(text).unwrap_or_else(|| {
            log.push_str("[L-Lab] out/metrics.json 讀不懂，沒有取到數字\n");
            BTreeMap::new()
        }),
    };
    Some(JobStatus { state, exit_code: exit, started_at: time(started), ended_at: exit.and(time(ended)), log, metrics: numbers })
}

/// The top-level numbers of a JSON object; `None` = not one. (This crate has no JSON library.)
fn metric_numbers(text: &str) -> Option<BTreeMap<String, f64>> {
    fn string(c: &mut std::str::Chars) -> Option<String> {
        let mut units: Vec<u16> = Vec::new();
        loop {
            let ch = match c.next()? {
                '"' => return Some(String::from_utf16_lossy(&units)),
                '\\' => match c.next()? {
                    'u' => {
                        let hex: String = c.by_ref().take(4).collect();
                        units.push(u16::from_str_radix(&hex, 16).ok()?);
                        continue;
                    }
                    'n' => '\n',
                    't' => '\t',
                    'r' => '\r',
                    other => other,
                },
                other => other,
            };
            units.extend_from_slice(ch.encode_utf16(&mut [0; 2]));
        }
    }
    let mut c = text.trim().strip_prefix('{')?.strip_suffix('}')?.chars();
    let mut out = BTreeMap::new();
    loop {
        let key = match c.find(|ch| !ch.is_whitespace() && *ch != ',') {
            None => return Some(out),
            Some('"') => string(&mut c)?,
            Some(_) => return None,
        };
        if c.find(|ch| !ch.is_whitespace())? != ':' {
            return None;
        }
        let (mut depth, mut value) = (0i32, String::new());
        while let Some(ch) = c.next() {
            match ch {
                ',' if depth == 0 => break,
                '"' => {
                    string(&mut c)?;
                    value.push('"');
                    continue;
                }
                '{' | '[' => depth += 1,
                '}' | ']' => depth -= 1,
                _ => {}
            }
            value.push(ch);
        }
        if depth != 0 || value.trim().is_empty() {
            return None;
        }
        if let Ok(n) = value.trim().parse::<f64>() {
            if n.is_finite() {
                out.insert(key, n);
            }
        }
    }
}

impl SystemHostBackend {
    fn tmux_fn(&self) -> String {
        let socket = self.tmux_socket.as_deref().map(|s| format!("-L {} ", shell_quote(s))).unwrap_or_default();
        format!("t() {{ tmux {socket}\"$@\"; }}\n")
    }

    /// `D` = the job's folder, plus `t` (tmux) and `mine` (is `$p` still this job's script).
    fn job_head(&self, id: &str) -> String {
        format!(
            "{}D={}/{id}\n[ -d \"$D\" ] || exit 3\np=$(cat \"$D/pid\" 2>/dev/null)\n\
             mine() {{ [ -n \"$p\" ] && ps -ww -p \"$p\" -o command= 2>/dev/null | grep -qF '/{id}/run.sh'; }}\n",
            self.tmux_fn(),
            shell_quote_path(&self.jobs_dir)
        )
    }

    fn start_script(&self, job: &JobSpec) -> Result<String, String> {
        if !valid_id(&job.id) {
            return Err(format!("工作編號不能用：{}", job.id));
        }
        if job.command.trim().is_empty() {
            return Err("請輸入要執行的指令".into());
        }
        let cwd = match job.cwd.trim() {
            "" => String::new(),
            d => format!(" && cd {}", shell_quote_path(d)),
        };
        let id = &job.id;
        Ok(format!(
            "{tmux}command -v tmux >/dev/null 2>&1 || exit 4\n\
             (cd \"$HOME\"{cwd}) >/dev/null 2>&1 || exit 3\n\
             J={jobs}\n\
             mkdir -p \"$J\" && J=$(cd \"$J\" && pwd) || exit 5\n\
             D=\"$J\"/{id}\n\
             mkdir \"$D\" 2>/dev/null || {{ [ -e \"$D\" ] && exit 6; exit 5; }}\n\
             mkdir \"$D/out\" && printf '%s' {run} > \"$D/run.sh\" && : > \"$D/out.log\" && {NOW} > \"$D/started\" || {{ rm -rf \"$D\"; exit 5; }}\n\
             Q=$(printf '%s' \"$D/run.sh\" | sed \"s/'/'\\\\\\\\''/g\")\n\
             t new-session -d -s {id} \"exec sh '$Q'\" || {{ rm -rf \"$D\"; exit 7; }}\n\
             i=0; while [ $i -lt 100 ]; do [ -s \"$D/pid\" ] && exit 0; {NAP}; i=$((i+1)); done\n\
             t kill-session -t ={id} 2>/dev/null; rm -rf \"$D\"; exit 7\n",
            tmux = self.tmux_fn(),
            jobs = shell_quote_path(&self.jobs_dir),
            run = shell_quote(&run_script(job)?),
        ))
    }

    fn status_script(&self, id: &str, lines: usize) -> String {
        format!(
            "{}alive=0\nt has-session -t ={id} 2>/dev/null && alive=1\n\
             mine && alive=1\n\
             [ $alive = 1 ] || command -v tmux >/dev/null 2>&1 || [ -f \"$D/exit\" ] || exit 4\n\
             printf '__JOB__\\n%s\\n%s\\n%s\\n%s\\n__METRICS__\\n' \"$alive\" \"$(cat \"$D/exit\" 2>/dev/null)\" \"$(cat \"$D/started\" 2>/dev/null)\" \"$(cat \"$D/ended\" 2>/dev/null)\"\n\
             head -c 65536 \"$D/out/metrics.json\" 2>/dev/null\n\
             printf '\\n__LOG__\\n'\n\
             tail -c 200000 \"$D/out.log\" 2>/dev/null | tail -n {lines}\n",
            self.job_head(id)
        )
    }

    fn stop_script(&self, id: &str) -> String {
        format!(
            "{}[ -f \"$D/exit\" ] && exit 0\n\
             if mine; then\n\
             kill -2 -\"$p\" 2>/dev/null\n\
             i=0; while [ $i -lt 100 ] && [ ! -f \"$D/exit\" ] && mine; do {NAP}; i=$((i+1)); done\n\
             t kill-session -t ={id} 2>/dev/null\n\
             [ -f \"$D/exit\" ] && exit 0\n\
             kill -9 -\"$p\" 2>/dev/null; sleep 1\n\
             mine && exit 8\n\
             else\n\
             t has-session -t ={id} 2>/dev/null && {{ t kill-session -t ={id} || exit 8; }}\n\
             fi\n\
             exit 0\n",
            self.job_head(id)
        )
    }

    /// Run one of the job scripts; what it printed, or why not in words for the author.
    async fn job_sh(&self, host: &HostConfig, script: String) -> Result<String, String> {
        let script = for_host(host.kind, script);
        let (code, out, err) = self.run_on_host(host, &script, TIMEOUT).await.map_err(|e| format!("連不上「{}」：{e}", host.name))?;
        let why = err.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with("Warning:")).last().unwrap_or("");
        match code {
            0 => Ok(out),
            3 => Err("找不到資料夾或這個工作的紀錄，請確認路徑".into()),
            4 => Err(format!("「{}」找不到 tmux，請先安裝（Linux：sudo apt install tmux）", host.name)),
            5 => Err(format!("「{}」寫不進工作資料夾，請檢查權限和磁碟空間 {why}", host.name)),
            6 => Err("已經有同一個編號的工作".into()),
            7 => Err(format!("tmux 沒有把工作啟動起來 {why}")),
            8 => Err(format!("停不下來，請到「{}」用 tmux ls 查看", host.name)),
            _ => Err(format!("連不上「{}」：{why}（exit {code}）", host.name)),
        }
    }

    pub(crate) async fn job_start(&self, host: &HostConfig, job: &JobSpec) -> Result<(), String> {
        let script = self.start_script(job)?;
        self.job_sh(host, script).await.map(drop)
    }

    pub(crate) async fn job_read(&self, host: &HostConfig, id: &str, lines: usize) -> Result<JobStatus, String> {
        if !valid_id(id) {
            return Err(format!("工作編號不能用：{id}"));
        }
        let out = self.job_sh(host, self.status_script(id, lines)).await?;
        parse_status(&out).ok_or_else(|| format!("看不懂「{}」回的內容", host.name))
    }

    pub(crate) async fn job_stop(&self, host: &HostConfig, id: &str) -> Result<(), String> {
        if !valid_id(id) {
            return Err(format!("工作編號不能用：{id}"));
        }
        self.job_sh(host, self.stop_script(id)).await.map(drop)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lb_core::traits::HostBackend;

    #[test]
    fn script_text_quotes_cwd_env_and_command() {
        let job = JobSpec { id: "j".into(), cwd: "~/my work/$x".into(), command: "echo 'a b'\necho \"$HOME\"".into(), env: [("V".to_string(), "it's $HOME\nnext".to_string())].into() };
        let s = run_script(&job).unwrap();
        // the whole body is one quoted word, so its own quotes are escaped once more
        assert!(s.contains(&shell_quote(&format!("cd \"$HOME\" && cd \"$HOME\"/'my work/$x' || exit 1\nexport PYTHONUNBUFFERED=1\nexport V={}\necho 'a b'\necho \"$HOME\"\n", shell_quote("it's $HOME\nnext")))), "{s}");
        let bad = JobSpec { env: [("A;B".to_string(), String::new())].into(), ..job };
        assert!(run_script(&bad).is_err());
    }

    #[test]
    fn reads_numbers_from_metrics_and_nothing_from_a_broken_file() {
        let m = metric_numbers(r#"{ "dice": 0.912, "note": "a,}", "nested": {"x": [1, 2]}, "\u640d\u5931": 1e-3, "nan": NaN }"#).unwrap();
        assert_eq!(m.into_iter().collect::<Vec<_>>(), [("dice".to_string(), 0.912), ("損失".to_string(), 0.001)]);
        for bad in ["[1]", "{\"a\": ", "{\"a\" 1}", "{a: 1}"] {
            assert!(metric_numbers(bad).is_none(), "{bad}");
        }
        let s = parse_status("noise\n__JOB__\n0\n\nT1\n\n__METRICS__\n{oops\n__LOG__\n10%\r90%\n").unwrap();
        assert_eq!((s.state, s.ended_at), (JobState::Interrupted, None));
        assert!(s.log.starts_with("90%\n") && s.log.contains("讀不懂"), "{}", s.log);
    }

    #[tokio::test]
    async fn awkward_paths_and_values_arrive_as_typed_and_a_stubborn_job_is_killed() {
        if std::process::Command::new("sh").args(["-c", "command -v tmux || test -x /opt/homebrew/bin/tmux"]).output().map_or(true, |o| !o.status.success()) {
            return;
        }
        let dir = tempfile::tempdir().unwrap();
        let socket = format!("lab-unit-{}", std::process::id());
        let work = dir.path().join("it's a $HOME\nfolder");
        std::fs::create_dir_all(&work).unwrap();
        let b = SystemHostBackend::with_ssh_dir(dir.path().join("ssh")).with_jobs(dir.path().join("j o'b $s").to_string_lossy(), &socket);
        let host = HostConfig { kind: HostKind::LocalMac, ..lb_core::fake::sample_hosts()[0].clone() };
        let value = "a 'b' \"c\" $(echo no)\nd";
        let job = JobSpec { id: "odd".into(), cwd: work.to_string_lossy().into(), command: "printf '%s|' \"$V\"; basename \"$PWD\" | head -n 1\ntrap '' INT HUP; echo ready; while true; do sleep 1; done".into(), env: [("V".to_string(), value.to_string())].into() };
        let started = b.start_job(&host, &job).await;
        let mut log = String::new();
        for _ in 0..100 {
            log = b.job_status(&host, "odd", 20).await.map(|s| s.log).unwrap_or_default();
            if log.contains("ready") {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        let stopped = b.stop_job(&host, "odd").await;
        let after = b.job_status(&host, "odd", 20).await;
        let tmux = ["/opt/homebrew/bin/tmux", "/usr/local/bin/tmux", "/usr/bin/tmux"].into_iter().find(|p| std::path::Path::new(p).exists()).unwrap_or("tmux");
        let _ = std::process::Command::new(tmux).args(["-L", &socket, "kill-server"]).output();
        assert_eq!((started, stopped), (Ok(()), Ok(())));
        assert!(log.contains(value) && log.contains("it's a $HOME"), "{log}");
        assert_eq!(after.unwrap().state, JobState::Interrupted);
    }

    #[test]
    fn a_remote_login_shell_hands_the_script_on_unchanged() {
        let script = "printf '%s|' 'it'\\''s $HOME' \"a b\"\necho done".to_string();
        // ssh gives the line to the login shell there
        let out = std::process::Command::new("sh").args(["-c", &for_host(HostKind::GpuServer, script)]).output().unwrap();
        assert_eq!(String::from_utf8_lossy(&out.stdout), "it's $HOME|a b|done\n");
    }

    #[tokio::test]
    async fn an_unreachable_host_is_an_error() {
        let b = SystemHostBackend::with_ssh_dir("unused".into());
        let mut host = lb_core::fake::sample_hosts()[1].clone();
        host.address = String::new();
        assert!(b.job_status(&host, "j", 5).await.unwrap_err().contains("連不上"));
        assert!(b.stop_job(&host, "a b").await.is_err());
    }
}
