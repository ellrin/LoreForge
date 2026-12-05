//! Package F: 會前閱讀, a `lore-jobs` job (docs/l-council.md §1, §2 rows 7–8): search words per
//! expert → find papers → rank → download → hand to L-Reader → notes → the first buffer of each
//! expert seat (the paper under discussion first). Every stage can be resumed; what could not be
//! found or downloaded is listed in the job, never dropped silently.
//!
//! Frozen: [`pipeline`]. The job's params are `{"meeting": "<id>"}`.

use crate::PrepDeps;
use lore_jobs::{Pipeline, StageCx, StageError, StageFuture, StageSpec};
use std::sync::Arc;

struct Prep {
    #[allow(dead_code)]
    deps: PrepDeps,
}

impl Pipeline for Prep {
    fn stages(&self) -> &'static [StageSpec] {
        &[]
    }
    fn run<'a>(&'a self, _cx: &'a StageCx, stage: &'static str) -> StageFuture<'a> {
        Box::pin(async move { Err(StageError::new(501, format!("會前閱讀還沒做好（{stage}）"))) })
    }
}

pub fn pipeline(deps: PrepDeps) -> Arc<dyn Pipeline> {
    Arc::new(Prep { deps })
}
