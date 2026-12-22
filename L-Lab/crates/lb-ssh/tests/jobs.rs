//! Acceptance: runs that outlive the app, with the real tmux on a server of its own in a temporary
//! folder (`lb_core::jobs` holds the contract). Written before the code; do not change. Without tmux on
//! this machine every test ends at once and says so.

use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

use lb_core::jobs::{JobSpec, JobState, JobStatus};
use lb_core::traits::HostBackend;
use lb_core::types::HostConfig;
use lb_ssh::SystemHostBackend;

struct T {
    dir: tempfile::TempDir,
    socket: String,
    host: HostConfig,
}

fn tmux() -> Option<&'static str> {
    ["/opt/homebrew/bin/tmux", "/usr/local/bin/tmux", "/usr/bin/tmux"].into_iter().find(|p| Path::new(p).exists())
}

impl T {
    fn new(name: &str) -> Option<T> {
        if tmux().is_none() {
            eprintln!("no tmux here: skipped");
            return None;
        }
        let dir = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(dir.path().join("work place")).unwrap();
        let host = serde_json::from_str(r#"{ "id": "mac", "name": "這台", "kind": "local_mac" }"#).unwrap();
        Some(T { dir, socket: format!("lab-test-{name}-{}", std::process::id()), host })
    }
    /// A new one each time: like the app started again.
    fn backend(&self) -> SystemHostBackend {
        SystemHostBackend::with_ssh_dir(self.dir.path().join("ssh")).with_jobs(self.dir.path().join("my jobs").to_string_lossy(), &self.socket)
    }
    fn job(&self, id: &str, command: &str) -> JobSpec {
        JobSpec { id: id.into(), cwd: self.dir.path().join("work place").to_string_lossy().into(), command: command.into(), env: [("GREETING".to_string(), "it's \"me\" $HOME".to_string())].into() }
    }
    async fn until(&self, id: &str, done: impl Fn(&JobStatus) -> bool) -> JobStatus {
        let start = Instant::now();
        loop {
            let s = self.backend().job_status(&self.host, id, 40).await.unwrap();
            if done(&s) {
                return s;
            }
            assert!(start.elapsed() < Duration::from_secs(20), "still {s:?}");
            tokio::time::sleep(Duration::from_millis(150)).await;
        }
    }
}

impl Drop for T {
    fn drop(&mut self) {
        let _ = Command::new(tmux().unwrap()).args(["-L", &self.socket, "kill-server"]).output();
    }
}

#[tokio::test]
#[ignore = "package L-Lab"]
async fn a_job_runs_in_its_folder_with_its_words_and_leaves_its_results() {
    let Some(t) = T::new("ok") else { return };
    let cmd = "pwd; echo \"$GREETING\"; echo oops >&2; echo '{\"dice\": 0.912, \"note\": \"x\"}' > \"$LORELAB_OUT/metrics.json\"; for i in 1 2 3; do echo line $i; done";
    t.backend().start_job(&t.host, &t.job("run_1", cmd)).await.unwrap();
    let s = t.until("run_1", |s| s.state != JobState::Running).await;
    assert_eq!((s.state, s.exit_code), (JobState::Done, Some(0)), "{s:?}");
    assert!(s.log.contains("work place") && s.log.contains("it's \"me\" $HOME") && s.log.contains("oops") && s.log.trim_end().ends_with("line 3"), "{}", s.log);
    assert_eq!(s.metrics.into_iter().collect::<Vec<_>>(), [("dice".to_string(), 0.912)]);
    let (a, b) = (s.started_at.unwrap(), s.ended_at.unwrap());
    assert!(a.contains('T') && a <= b, "{a} {b}");
    let two = t.backend().job_status(&t.host, "run_1", 2).await.unwrap();
    assert_eq!(two.log.trim_end(), "line 2\nline 3");
}

#[tokio::test]
#[ignore = "package L-Lab"]
async fn it_goes_on_without_the_app_and_a_failure_is_a_failure() {
    let Some(t) = T::new("on") else { return };
    // `backend()` is made anew for every call: nothing is kept in the app
    t.backend().start_job(&t.host, &t.job("slow", "echo start; sleep 2; echo end; exit 3")).await.unwrap();
    let s = t.until("slow", |s| s.log.contains("start")).await;
    assert_eq!((s.state, s.exit_code, s.ended_at), (JobState::Running, None, None));
    assert!(t.backend().start_job(&t.host, &t.job("slow", "echo again")).await.is_err(), "the same id twice");
    let s = t.until("slow", |s| s.state != JobState::Running).await;
    assert_eq!((s.state, s.exit_code, s.log.contains("end")), (JobState::Failed, Some(3), true));
}

#[tokio::test]
#[ignore = "package L-Lab"]
async fn a_lost_session_is_an_interruption_and_stop_gives_time_to_save() {
    let Some(t) = T::new("lost") else { return };
    t.backend().start_job(&t.host, &t.job("lost", "echo here; sleep 60")).await.unwrap();
    t.until("lost", |s| s.log.contains("here")).await;
    // the machine restarted: its tmux server is gone, the files are not
    Command::new(tmux().unwrap()).args(["-L", &t.socket, "kill-server"]).output().unwrap();
    let s = t.until("lost", |s| s.state != JobState::Running).await;
    assert_eq!((s.state, s.exit_code, s.log.contains("here")), (JobState::Interrupted, None, true));
    t.backend().start_job(&t.host, &t.job("stop", "trap 'echo saved; exit 0' INT; echo go; while true; do sleep 1; done")).await.unwrap();
    t.until("stop", |s| s.log.contains("go")).await;
    t.backend().stop_job(&t.host, "stop").await.unwrap();
    let s = t.until("stop", |s| s.state != JobState::Running).await;
    assert!(s.log.contains("saved"), "it had time to save: {}", s.log);
}

#[tokio::test]
#[ignore = "package L-Lab"]
async fn what_cannot_start_is_refused() {
    let Some(t) = T::new("no") else { return };
    let b = t.backend();
    for id in ["", "a b", "../x", "a;b", "-x"] {
        assert!(b.start_job(&t.host, &t.job(id, "echo x")).await.is_err(), "{id:?}");
    }
    assert!(b.start_job(&t.host, &t.job("empty", "  ")).await.is_err());
    let mut gone = t.job("gone", "echo x");
    gone.cwd = t.dir.path().join("nowhere").to_string_lossy().into();
    assert!(b.start_job(&t.host, &gone).await.is_err(), "a folder that is not there");
    assert!(b.job_status(&t.host, "never", 10).await.is_err());
}
