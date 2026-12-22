//! Running an experiment for real, and the experiments of a piece of research.
//!
//! | route | body → answer |
//! |---|---|
//! | `POST /api/research/{pid}/study` | `{}` → `StudyBundle` |
//! | `POST /api/studies/{sid}/experiments/{eid}/start` | `{ host_id, command, cwd?, seed?, config? }` → `RunRecord` |
//! | `POST /api/studies/{sid}/runs/{rid}/refresh` | → `RunRecord` |
//! | `POST /api/studies/{sid}/runs/{rid}/stop` | → `RunRecord` |
//! | `GET /api/studies/{sid}/runs/{rid}/log?lines=200` | → `{ text, state, exit_code }` |
//! | `GET /api/runs/live` | → `{ runs: [{ study, experiment, run }] }`, each refreshed |
//!
//! `study`: a new study named after the research (summary = its question, `chron_project_id` = `pid`), linked
//! (`app: "lb"`, `key` = the study id, stage `experiment`, `url` = `lore-lb://study/<id>`). Called again: the
//! linked study, not a second one.
//!
//! `start`: [`lb_core::HostBackend::start_job`]; only when it says the job started is a run written
//! (`running`, `tmux_session` = the job id, `started_at`, `git_sha` and `git_dirty` of `cwd` when it is a
//! repository). It failed → 502 with the host's words and no run. `command` empty → 400.
//!
//! `refresh`: [`lb_core::HostBackend::job_status`] → `status`, `ended_at`, `log_excerpt` (last 40 lines),
//! `final_metrics` (the job's `metrics.json`), `anomaly` (「中斷：…」, 「結束碼 1」). The host cannot be reached →
//! the run stays `running` and `anomaly` says so: not knowing is not a failure. A run that ended is not
//! asked again. When a run ends and the study has a `chron_project_id` that is a research:
//! `Research::report(Stage::Experiment)`, `items` = the study's experiments (done = has a finished run),
//! `text` = 「E2 跑完了：Dice 0.912」 or 「E2 中斷了」.
//!
//! No route ever answers that something ran, was sent or was saved when it was not.

use axum::Router;

use crate::Shared;

pub fn routes() -> Router<Shared> {
    Router::new()
}
