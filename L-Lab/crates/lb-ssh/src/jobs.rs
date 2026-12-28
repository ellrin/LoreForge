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

/// A value under such a name stays out of the results, which are committed and copied to the Mac.
fn secret(name: &str) -> bool {
    let name = name.to_ascii_uppercase();
    ["KEY", "TOKEN", "SECRET", "PASS"].iter().any(|word| name.contains(word))
}

/// `NAME=value` typed into the command itself, for a secret name.
fn mask_typed(command: &str) -> String {
    let (mut out, mut rest) = (String::new(), command);
    while let Some(at) = rest.find('=') {
        let (head, value) = rest.split_at(at + 1);
        out.push_str(head);
        let before = &head[..at];
        let name = &before[before.trim_end_matches(|c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-').len()..];
        rest = value;
        if !secret(name) || value.starts_with('=') {
            continue;
        }
        let mut quote = None;
        let end = value.char_indices().find(|&(_, c)| match quote {
            Some(q) => {
                if c == q {
                    quote = None;
                }
                false
            }
            None if c == '\'' || c == '"' => {
                quote = Some(c);
                false
            }
            None => c.is_whitespace() || matches!(c, ';' | '&' | '|' | ')'),
        });
        let end = end.map_or(value.len(), |e| e.0);
        if end > 0 {
            out.push_str("***");
        }
        rest = &value[end..];
    }
    out + rest
}

/// The shell the job itself runs: its folder, its variables, its command.
fn body(job: &JobSpec, masked: bool) -> Result<String, String> {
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
        let value = if masked && secret(key) { "***" } else { value };
        body.push_str(&format!("export {key}={}\n", shell_quote(value)));
    }
    if masked {
        body.push_str(&mask_typed(&job.command));
    } else {
        body.push_str(&job.command);
    }
    body.push('\n');
    Ok(body)
}

/// Copies one batch of `out/` into the results: `$1` the job's folder, `$2` the target, then the files.
/// Up to 5 MB each and 50 MB together; everything else is named in `big.tsv`.
const COPY_OUT: &str = r#"D=$1; T=$2; shift 2
total=$(cat "$D/results.total") || exit 1
for f do
  rel=${f#"$D"/}
  to=$T/$rel
  [ "$rel" = out/metrics.json ] && to=$T/metrics.json
  size=0
  [ -f "$f" ] && size=$(wc -c 2>/dev/null < "$f" | tr -d ' ')
  size=${size:-0}
  if [ -f "$f" ] && [ ! -L "$f" ] && [ "${f##*/}" != .git ] && [ "$size" -le 5242880 ] && [ $((total + size)) -le 52428800 ]; then
    mkdir -p "${to%/*}" || exit 1
    if cp "$f" "$to"; then total=$((total + size)); continue; fi
    rm -f "$to"
  fi
  printf '%s\t%s\t%s\n' "$(printf '%s' "$rel" | tr '\t\n' '  ')" "$size" "$(printf '%s' "$f" | tr '\t\n' '  ')" >> "$T/big.tsv" || exit 1
done
echo "$total" > "$D/results.total""#;

/// After a job ended: its results become one commit in the study's repository next to the jobs folder
/// (`results/<study>`). Whatever goes wrong here is written to `results.err`, never into the run's result.
fn collect_script(job: &JobSpec, study: &str) -> Result<String, String> {
    let id = &job.id;
    Ok(format!(
        "(\n\
         set -e\n\
         command -v git >/dev/null 2>&1 || {{ echo '主機沒有 git，請先安裝（Linux：sudo apt install git）'; exit 1; }}\n\
         unset GIT_DIR GIT_WORK_TREE GIT_INDEX_FILE GIT_OBJECT_DIRECTORY\n\
         export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1\n\
         R=$(dirname \"$(dirname \"$D\")\")/results/{study}\n\
         mkdir -p \"$R\"\n\
         L=$R.lock\n\
         until_=$(($(date +%s) + 120))\n\
         while ! mkdir \"$L\" 2>/dev/null; do\n\
         if [ -n \"$(find \"$L\" -maxdepth 0 -mmin +10 2>/dev/null)\" ]; then rmdir \"$L\" 2>/dev/null || :; fi\n\
         [ \"$(date +%s)\" -lt \"$until_\" ] || {{ echo \"結果資料夾一直被占用，請刪掉主機上的 $L\"; exit 1; }}\n\
         {NAP}\n\
         done\n\
         trap 'rmdir \"$L\"' 0\n\
         if [ ! -f \"$R/.git/HEAD\" ]; then git init -q \"$R\"; git --git-dir=\"$R/.git\" symbolic-ref HEAD refs/heads/main; fi\n\
         find \"$R/.git\" -name '*.lock' -type f -exec rm -f {{}} +\n\
         T=$R/runs/{id}\n\
         rm -rf \"$T\"\n\
         mkdir -p \"$T\"\n\
         tail -c 2097152 \"$D/out.log\" > \"$T/out.log\"\n\
         cp \"$D/ended\" \"$D/exit\" \"$T/\"\n\
         printf '%s' {masked} > \"$T/run.sh\"\n\
         echo 0 > \"$D/results.total\"\n\
         if [ -d \"$D/out\" ]; then find \"$D/out\" \\( -name .git -prune -o -type f -o -type l \\) -exec sh -c {copy} sh \"$D\" \"$T\" {{}} +; fi\n\
         cd \"$R\"\n\
         g() {{ git --git-dir=\"$R/.git\" --work-tree=\"$R\" -c user.name=L-Lab -c user.email=l-lab@localhost -c core.autocrlf=false -c core.hooksPath=/dev/null -c commit.gpgsign=false \"$@\"; }}\n\
         g add -A -f -- runs/{id}\n\
         g commit -q --no-verify -m {id}\n\
         ) > \"$D/results.tmp\" 2>&1 < /dev/null\n\
         if [ $? = 0 ]; then rm -f \"$D/results.tmp\"; : > \"$D/collected\"; else mv \"$D/results.tmp\" \"$D/results.err\"; fi\n\
         rm -f \"$D/results.total\"\n",
        masked = shell_quote(&format!("#!/bin/sh\n{}", body(job, true)?)),
        copy = shell_quote(COPY_OUT),
    ))
}

/// What tmux runs. The command gets a login bash (his usual PATH) in a child, so an interrupt
/// reaches it while this script lives on to write how it ended.
fn run_script(job: &JobSpec) -> Result<String, String> {
    // without a study there is nowhere to keep the results
    let study = job.env.get("LORELAB_STUDY").filter(|s| valid_id(s));
    let (mark, deaf, collect) = match study {
        Some(study) => (
            format!("echo {study} > \"$D/results.study\"\n"),
            // stopping a job ends its tmux session once `exit` is there: the hangup must not cut the collecting off
            "trap '' HUP INT TERM\n",
            collect_script(job, study)?,
        ),
        None => (String::new(), "", String::new()),
    };
    Ok(format!(
        "#!/bin/sh\n\
         trap : INT\n\
         D=$(cd \"$(dirname \"$0\")\" && pwd)\n\
         {mark}\
         echo $$ > \"$D/pid\"\n\
         export LORELAB_OUT=\"$D/out\"\n\
         SH=$(command -v bash) || SH=sh\n\
         \"$SH\" -l -c {} >> \"$D/out.log\" 2>&1 < /dev/null\n\
         code=$?\n\
         {deaf}\
         {NOW} > \"$D/ended\"\n\
         echo \"$code\" > \"$D/exit.tmp\" && mv \"$D/exit.tmp\" \"$D/exit\"\n\
         {collect}",
        shell_quote(&body(job, false)?)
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
    /// Where `git fetch` on this Mac finds a folder of a host: (`GIT_SSH_COMMAND`, address). Connects
    /// with the same options as every other command to that host.
    pub fn git_source(&self, host: &HostConfig, path: &str) -> (Option<String>, String) {
        if host.kind == HostKind::LocalMac {
            return (None, self.expand_tilde(path).to_string_lossy().into_owned());
        }
        let mut args = self.ssh_args(host);
        let target = args.pop().unwrap_or_default();
        let ssh = args.iter().fold("ssh".to_string(), |line, a| line + " " + &shell_quote(a));
        // an IPv6 address has colons of its own
        let target = if target.contains(':') { format!("[{target}]") } else { target };
        (Some(ssh), format!("{target}:{}", path.strip_prefix("~/").unwrap_or(path)))
    }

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

    fn tmux_bin() -> Option<&'static str> {
        ["/opt/homebrew/bin/tmux", "/usr/local/bin/tmux", "/usr/bin/tmux"].into_iter().find(|p| std::path::Path::new(p).exists())
    }

    /// A host that is a temp folder of this Mac: jobs in `jobs/`, so results in `results/`.
    struct Lab {
        dir: tempfile::TempDir,
        socket: String,
        b: SystemHostBackend,
        host: HostConfig,
    }

    impl Lab {
        fn new(name: &str) -> Option<Lab> {
            tmux_bin()?;
            let dir = tempfile::tempdir().unwrap();
            let socket = format!("lab-res-{name}-{}", std::process::id());
            let b = SystemHostBackend::with_ssh_dir(dir.path().join("ssh")).with_jobs(dir.path().join("jobs").to_string_lossy(), &socket);
            let host = HostConfig { kind: HostKind::LocalMac, ..lb_core::fake::sample_hosts()[0].clone() };
            Some(Lab { dir, socket, b, host })
        }
        async fn start(&self, id: &str, command: &str, env: &[(&str, &str)]) {
            let env = env.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
            let job = JobSpec { id: id.into(), cwd: self.dir.path().to_string_lossy().into(), command: command.into(), env };
            self.b.start_job(&self.host, &job).await.unwrap();
        }
        async fn file(&self, rel: &str) {
            let at = self.dir.path().join(rel);
            for _ in 0..300 {
                if at.exists() {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(100)).await;
            }
            let err = std::fs::read_to_string(at.with_file_name("results.err")).unwrap_or_default();
            panic!("never came: {rel} {err}");
        }
        fn git(&self, args: &[&str]) -> String {
            let repo = self.dir.path().join("results/s1");
            let out = std::process::Command::new("git").arg("-C").arg(repo).args(args).output().unwrap();
            assert!(out.status.success(), "{args:?} {}", String::from_utf8_lossy(&out.stderr));
            String::from_utf8_lossy(&out.stdout).into_owned()
        }
    }

    impl Drop for Lab {
        fn drop(&mut self) {
            let _ = std::process::Command::new(tmux_bin().unwrap()).args(["-L", &self.socket, "kill-server"]).output();
        }
    }

    #[test]
    fn secret_values_are_masked_in_what_is_kept() {
        let typed = "API_TOKEN=abc123 HF_KEY='a b' python t.py --password=\"x y\";echo $API_TOKEN lr=0.1 if [ $KEY == 1 ]";
        assert_eq!(mask_typed(typed), "API_TOKEN=*** HF_KEY=*** python t.py --password=***;echo $API_TOKEN lr=0.1 if [ $KEY == 1 ]");
        let job = JobSpec { id: "j".into(), cwd: String::new(), command: "true".into(), env: [("my_secret".to_string(), "s3cr".to_string()), ("SEED".to_string(), "7".to_string()), ("LORELAB_STUDY".to_string(), "s1".to_string())].into() };
        let kept = body(&job, true).unwrap();
        assert!(!kept.contains("s3cr") && kept.contains("export my_secret='***'") && kept.contains("export SEED='7'"), "{kept}");
        assert!(run_script(&job).unwrap().contains("results/s1"));
        let without = JobSpec { env: Default::default(), ..job };
        assert!(!run_script(&without).unwrap().contains("results"));
    }

    #[tokio::test]
    async fn the_results_of_an_ended_job_are_committed_with_big_files_only_named() {
        let Some(t) = Lab::new("keep") else { return };
        let cmd = "echo hello; cd \"$LORELAB_OUT\"; echo '{\"dice\": 0.9}' > metrics.json; mkdir 'sub dir'; echo fig > \"sub dir/it's a.txt\"; echo x > .gitignore; \
                   dd if=/dev/zero of=model.bin bs=1048576 count=6 2>/dev/null; ln -s /etc/hosts link; mkdir -p repo/.git; echo h > repo/.git/HEAD; exit 3";
        t.start("lab_a", cmd, &[("LORELAB_STUDY", "s1"), ("WANDB_API_KEY", "topsecret")]).await;
        t.file("jobs/lab_a/collected").await;
        let s = t.b.job_status(&t.host, "lab_a", 20).await.unwrap();
        assert_eq!((s.state, s.exit_code), (JobState::Failed, Some(3)));
        let mut kept: Vec<String> = t.git(&["ls-files", "-z"]).split_terminator('\0').map(str::to_string).collect();
        kept.sort();
        let want = ["big.tsv", "ended", "exit", "metrics.json", "out.log", "out/.gitignore", "out/sub dir/it's a.txt", "run.sh"];
        assert_eq!(kept, want.map(|f| format!("runs/lab_a/{f}")));
        let run = t.dir.path().join("results/s1/runs/lab_a");
        assert!(std::fs::read_to_string(run.join("out.log")).unwrap().contains("hello"));
        let script = std::fs::read_to_string(run.join("run.sh")).unwrap();
        assert!(script.contains("WANDB_API_KEY='***'") && !script.contains("topsecret") && script.contains("echo hello"), "{script}");
        let big = std::fs::read_to_string(run.join("big.tsv")).unwrap();
        let mut named: Vec<Vec<&str>> = big.lines().map(|l| l.split('\t').collect()).collect();
        named.sort();
        assert_eq!(named.iter().map(|r| r[0]).collect::<Vec<_>>(), ["out/link", "out/model.bin", "out/repo/.git"]);
        assert_eq!(named[1][1], "6291456");
        assert!(named[1][2].ends_with("/jobs/lab_a/out/model.bin") && std::path::Path::new(named[1][2]).exists(), "{big}");
        assert_eq!(t.git(&["log", "--format=%an %ae %s"]), "L-Lab l-lab@localhost lab_a\n");
    }

    #[tokio::test]
    async fn jobs_ending_together_are_all_kept_and_a_stopped_one_too() {
        let Some(t) = Lab::new("two") else { return };
        // a lock left by a machine that went off must not block every later run
        std::fs::create_dir_all(t.dir.path().join("results/s1.lock")).unwrap();
        assert!(std::process::Command::new("touch").args(["-t", "202001010000"]).arg(t.dir.path().join("results/s1.lock")).status().unwrap().success());
        let wait = "while [ ! -f go ]; do sleep 0.1; done; echo done";
        for id in ["lab_1", "lab_2", "lab_3"] {
            t.start(id, wait, &[("LORELAB_STUDY", "s1")]).await;
        }
        std::fs::write(t.dir.path().join("go"), "").unwrap();
        for id in ["lab_1", "lab_2", "lab_3"] {
            t.file(&format!("jobs/{id}/collected")).await;
        }
        // stopping ends the tmux session right after `exit` appears
        let big = "trap 'exit 0' INT; i=0; while [ $i -lt 40 ]; do echo $i > \"$LORELAB_OUT/$i\"; i=$((i+1)); done; echo go; while true; do sleep 1; done";
        t.start("lab_stop", big, &[("LORELAB_STUDY", "s1")]).await;
        for _ in 0..100 {
            if t.b.job_status(&t.host, "lab_stop", 5).await.unwrap().log.contains("go") {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        t.b.stop_job(&t.host, "lab_stop").await.unwrap();
        t.file("jobs/lab_stop/collected").await;
        let mut log: Vec<String> = t.git(&["log", "--format=%s"]).lines().map(str::to_string).collect();
        log.sort();
        assert_eq!(log, ["lab_1", "lab_2", "lab_3", "lab_stop"]);
        assert_eq!(t.git(&["status", "--porcelain"]), "");
        assert!(!t.dir.path().join("results/s1.lock").exists());
    }

    #[tokio::test]
    async fn a_failing_git_leaves_the_run_as_it_ended_and_says_why() {
        let Some(t) = Lab::new("bad") else { return };
        std::fs::write(t.dir.path().join("results"), "a file, not a folder").unwrap();
        t.start("lab_x", "echo fine", &[("LORELAB_STUDY", "s1")]).await;
        t.file("jobs/lab_x/results.err").await;
        let s = t.b.job_status(&t.host, "lab_x", 20).await.unwrap();
        assert_eq!((s.state, s.exit_code, s.log.as_str()), (JobState::Done, Some(0), "fine\n"));
        assert!(!std::fs::read_to_string(t.dir.path().join("jobs/lab_x/results.err")).unwrap().trim().is_empty());
        assert!(!t.dir.path().join("jobs/lab_x/collected").exists());
        t.start("lab_none", "echo no study", &[]).await;
        t.file("jobs/lab_none/exit").await;
        assert!(!t.dir.path().join("jobs/lab_none/results.study").exists());
    }

    #[test]
    fn git_reaches_a_host_with_the_options_every_command_uses() {
        let b = SystemHostBackend::with_ssh_dir("unused".into());
        let mut host = lb_core::fake::sample_hosts()[1].clone();
        (host.kind, host.address, host.user, host.port, host.jump_host, host.ssh_key_path) = (HostKind::GpuServer, "gpu.invalid".into(), "ellrin".into(), 2222, String::new(), String::new());
        let (ssh, url) = b.git_source(&host, "~/.lorelab/results/s1");
        assert_eq!(url, "ellrin@gpu.invalid:.lorelab/results/s1");
        let shared: String = crate::mux::args().iter().map(|a| format!(" {}", shell_quote(a))).collect();
        assert_eq!(ssh.unwrap(), format!("ssh '-o' 'BatchMode=yes' '-o' 'ConnectTimeout=6' '-o' 'StrictHostKeyChecking=accept-new'{shared} '-p' '2222'"));
        host.kind = HostKind::LocalMac;
        assert_eq!(b.git_source(&host, "/tmp/r"), (None, "/tmp/r".to_string()));
    }
}
