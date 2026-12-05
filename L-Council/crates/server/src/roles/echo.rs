//! Package J2: echo: one rewrite at a time, written into the paper only after the author agrees;
//! 不要 writes nothing; 退回 leaves the paper as it was.
//!
//! Frozen: the name [`Echo`], [`Echo::new`], and `impl lc_core::Editor for Echo`.
//!
//! echo keeps no state of its own: the proposals of the meeting come in as `open`, the one being
//! decided comes in as `p`. Every write goes through the [`Paper`] seam (L-Paper's own routes); a
//! refusal or a conflict of L-Paper is passed on as it is and nothing is saved anywhere else.

use async_trait::async_trait;
use lc_core::{Decision, Editor, Error, Paper, Proposal, ProposalState, Result, Rewrite};
use std::sync::Arc;

pub struct Echo {
    paper: Arc<dyn Paper>,
}

impl Echo {
    pub fn new(paper: Arc<dyn Paper>) -> Echo {
        Echo { paper }
    }
}

/// Why a proposal in this state cannot be decided again (the author sees it).
fn already(p: &Proposal) -> Error {
    match p.state {
        ProposalState::Stale => Error::Invalid("這一處已經過期，請重新讀取這一段再改".into()),
        _ => Error::Invalid("這一處已經決定過了".into()),
    }
}

#[async_trait]
impl Editor for Echo {
    async fn propose(&self, r: &Rewrite, open: &[Proposal]) -> Result<Proposal> {
        if r.instruction.trim().is_empty() {
            return Err(Error::Invalid("請說要怎麼改這一段".into()));
        }
        if open.iter().any(|p| p.state == ProposalState::Open) {
            return Err(Error::Conflict("請先決定上一處改寫，再改下一處".into()));
        }
        self.paper.propose(r).await
    }

    async fn decide(&self, doc: &str, p: &Proposal, d: Decision) -> Result<Proposal> {
        match d {
            Decision::Agree => {
                if p.state != ProposalState::Open {
                    return Err(already(p));
                }
                if !p.ok {
                    let why = if p.problems.is_empty() { "沒通過檢查".to_string() } else { p.problems.join("；") };
                    return Err(Error::Invalid(format!("這一處改寫沒通過檢查：{why}。請換個說法再改")));
                }
                self.paper.apply(doc, p).await
            }
            Decision::Reject => {
                if p.state != ProposalState::Open {
                    return Err(already(p));
                }
                Ok(Proposal { state: ProposalState::Rejected, ..p.clone() })
            }
            Decision::Undo => {
                if p.state != ProposalState::Applied {
                    return Err(Error::Invalid("這一處還沒寫進論文，不能退回".into()));
                }
                self.paper.undo(doc, p).await
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lc_core::fake::DeskPaper;
    use lc_core::{sample, PaperDoc, Preset, Topic};
    use std::sync::Mutex;

    /// A [`DeskPaper`] that writes down which of its seams were called.
    struct Spy {
        inner: Arc<DeskPaper>,
        calls: Mutex<Vec<&'static str>>,
    }

    impl Spy {
        fn new() -> Arc<Spy> {
            Arc::new(Spy { inner: Arc::new(DeskPaper::default()), calls: Mutex::new(Vec::new()) })
        }
        fn calls(&self) -> Vec<&'static str> {
            self.calls.lock().unwrap().clone()
        }
        fn note(&self, what: &'static str) {
            self.calls.lock().unwrap().push(what);
        }
        fn writes(&self) -> usize {
            *self.inner.writes.lock().unwrap()
        }
        fn doc(&self) -> PaperDoc {
            self.inner.doc.lock().unwrap().clone()
        }
    }

    #[async_trait]
    impl Paper for Spy {
        async fn figure(&self, doc: &str, file: &str) -> Result<lc_core::Picture> {
            self.inner.figure(doc, file).await
        }
        async fn list(&self) -> Result<Vec<Topic>> {
            self.note("list");
            self.inner.list().await
        }
        async fn read(&self, doc: &str) -> Result<PaperDoc> {
            self.note("read");
            self.inner.read(doc).await
        }
        async fn propose(&self, r: &Rewrite) -> Result<Proposal> {
            self.note("propose");
            self.inner.propose(r).await
        }
        async fn apply(&self, doc: &str, p: &Proposal) -> Result<Proposal> {
            self.note("apply");
            self.inner.apply(doc, p).await
        }
        async fn undo(&self, doc: &str, p: &Proposal) -> Result<Proposal> {
            self.note("undo");
            self.inner.undo(doc, p).await
        }
    }

    fn rewrite(instruction: &str) -> Rewrite {
        let anchor = sample::paper().anchor("intro.tex", 0).unwrap();
        Rewrite { doc: "street-trees".into(), anchor, instruction: instruction.into(), preset: Preset::Plain, seat: "echo".into() }
    }

    fn desk() -> (Arc<Spy>, Echo) {
        let spy = Spy::new();
        let echo = Echo::new(spy.clone());
        (spy, echo)
    }

    // ── step 1: proposing ──────────────────────────────

    #[tokio::test]
    async fn one_rewrite_at_a_time() {
        let (spy, echo) = desk();
        let first = echo.propose(&rewrite("短一點"), &[]).await.unwrap();
        assert_eq!((first.state, first.seat.as_str()), (ProposalState::Open, "echo"));

        // an open one is in the way, however many are around it
        let applied = Proposal { state: ProposalState::Applied, id: "old".into(), ..first.clone() };
        let err = echo.propose(&rewrite("再短一點"), &[applied.clone(), first.clone()]).await.unwrap_err();
        assert!(matches!(err, Error::Conflict(ref m) if m.contains("先決定")), "{err:?}");
        assert_eq!(spy.calls(), ["propose"], "the second ask did not reach the paper");

        // once it is decided (or was decided before), the next one can be asked
        for state in [ProposalState::Applied, ProposalState::Rejected, ProposalState::Undone, ProposalState::Stale] {
            let done = Proposal { state, ..first.clone() };
            echo.propose(&rewrite("再短一點"), &[done]).await.unwrap();
        }
        assert_eq!(spy.calls().len(), 5);
    }

    #[tokio::test]
    async fn an_instruction_is_needed() {
        let (spy, echo) = desk();
        for blank in ["", "   ", "\n\t "] {
            let err = echo.propose(&rewrite(blank), &[]).await.unwrap_err();
            assert!(matches!(err, Error::Invalid(ref m) if m.contains("怎麼改")), "{err:?}");
        }
        assert!(spy.calls().is_empty(), "the paper was not asked");
        assert_eq!(spy.writes(), 0);
    }

    #[tokio::test]
    async fn proposing_writes_nothing() {
        let (spy, echo) = desk();
        let p = echo.propose(&rewrite("短一點"), &[]).await.unwrap();
        assert_eq!(p.state, ProposalState::Open);
        assert!(p.change.is_none());
        assert_eq!(spy.writes(), 0);
        assert_eq!(spy.doc(), sample::paper());
        // a paragraph that changed before the ask is the paper's conflict, passed on
        spy.inner.edit_outside("intro.tex", 0, "別處先改過的一段。");
        let err = echo.propose(&rewrite("短一點"), &[]).await.unwrap_err();
        assert!(matches!(err, Error::Conflict(_)), "{err:?}");
        assert_eq!(spy.writes(), 0);
    }

    // ── step 2: agreeing and rejecting ─────────────────

    #[tokio::test]
    async fn agreeing_writes_exactly_once() {
        let (spy, echo) = desk();
        let p = echo.propose(&rewrite("短一點"), &[]).await.unwrap();
        let applied = echo.decide("street-trees", &p, Decision::Agree).await.unwrap();
        assert_eq!(applied.state, ProposalState::Applied);
        assert!(applied.change.is_some(), "the change id is what 退回 names");
        assert_eq!(spy.writes(), 1);
        assert_eq!(spy.doc().paragraph(&applied.anchor), None, "the old anchor no longer fits");
        let written = spy.doc();
        assert_eq!(written.section("intro.tex").unwrap().paragraphs[0], p.after);
        // asking again with the old, still `Open` copy is the paper's conflict: nothing more is written
        let err = echo.decide("street-trees", &p, Decision::Agree).await.unwrap_err();
        assert!(matches!(err, Error::Conflict(_)), "{err:?}");
        assert_eq!(spy.writes(), 1);
    }

    #[tokio::test]
    async fn rejecting_never_calls_the_paper() {
        let (spy, echo) = desk();
        let p = echo.propose(&rewrite("短一點"), &[]).await.unwrap();
        let before = spy.calls();
        let rejected = echo.decide("street-trees", &p, Decision::Reject).await.unwrap();
        assert_eq!(rejected.state, ProposalState::Rejected);
        assert_eq!((rejected.id.as_str(), rejected.after.as_str(), rejected.change.clone()), (p.id.as_str(), p.after.as_str(), None));
        assert_eq!(spy.calls(), before, "no call at all after the rejection");
        assert_eq!(spy.writes(), 0);
        assert_eq!(spy.doc(), sample::paper());
        // a rejected one can be proposed over: it no longer blocks the next
        echo.propose(&rewrite("換個說法"), &[rejected]).await.unwrap();
    }

    #[tokio::test]
    async fn a_rewrite_that_failed_the_checks_cannot_be_applied() {
        let (spy, echo) = desk();
        let mut p = echo.propose(&rewrite("短一點"), &[]).await.unwrap();
        p.ok = false;
        p.problems = vec!["第 2 句用了冒號".into(), "「樹冠」沒照對照表".into()];
        let before = spy.calls();
        let err = echo.decide("street-trees", &p, Decision::Agree).await.unwrap_err();
        assert!(matches!(err, Error::Invalid(ref m) if m.contains("第 2 句用了冒號") && m.contains("沒照對照表")), "{err:?}");
        assert_eq!(spy.calls(), before, "the paper was not called");
        assert_eq!(spy.writes(), 0);
        // without a list of problems it still says so
        p.problems.clear();
        let err = echo.decide("street-trees", &p, Decision::Agree).await.unwrap_err();
        assert!(matches!(err, Error::Invalid(ref m) if m.contains("沒通過檢查")), "{err:?}");
        // the author can still say 不要
        let rejected = echo.decide("street-trees", &p, Decision::Reject).await.unwrap();
        assert_eq!(rejected.state, ProposalState::Rejected);
    }

    #[tokio::test]
    async fn deciding_twice_is_an_error() {
        let (spy, echo) = desk();
        let p = echo.propose(&rewrite("短一點"), &[]).await.unwrap();
        let rejected = echo.decide("street-trees", &p, Decision::Reject).await.unwrap();
        let applied_first = {
            let q = echo.propose(&rewrite("短一點"), &[rejected.clone()]).await.unwrap();
            echo.decide("street-trees", &q, Decision::Agree).await.unwrap()
        };
        let calls = spy.calls();
        let writes = spy.writes();
        // nothing that is no longer `Open` can be agreed or rejected
        for done in [&rejected, &applied_first] {
            for d in [Decision::Agree, Decision::Reject] {
                let err = echo.decide("street-trees", done, d).await.unwrap_err();
                assert!(matches!(err, Error::Invalid(ref m) if m.contains("決定過")), "{:?} {d:?}: {err:?}", done.state);
            }
        }
        let stale = Proposal { state: ProposalState::Stale, ..rejected.clone() };
        for d in [Decision::Agree, Decision::Reject] {
            let err = echo.decide("street-trees", &stale, d).await.unwrap_err();
            assert!(matches!(err, Error::Invalid(ref m) if m.contains("過期")), "{err:?}");
        }
        assert_eq!(spy.calls(), calls, "the paper was never called for these");
        assert_eq!(spy.writes(), writes);
    }

    // ── step 3: undo and the paper's own answers ───────

    #[tokio::test]
    async fn undo_leaves_the_paper_as_it_was() {
        let (spy, echo) = desk();
        let p = echo.propose(&rewrite("短一點"), &[]).await.unwrap();
        let applied = echo.decide("street-trees", &p, Decision::Agree).await.unwrap();
        assert_ne!(spy.doc(), sample::paper());
        let undone = echo.decide("street-trees", &applied, Decision::Undo).await.unwrap();
        assert_eq!(undone.state, ProposalState::Undone);
        assert_eq!(spy.doc(), sample::paper(), "the paper is as it was");
        // only an applied one can be taken back
        for state in [ProposalState::Open, ProposalState::Rejected, ProposalState::Undone, ProposalState::Stale] {
            let not_applied = Proposal { state, ..undone.clone() };
            let before = spy.calls();
            let err = echo.decide("street-trees", &not_applied, Decision::Undo).await.unwrap_err();
            assert!(matches!(err, Error::Invalid(_)), "{state:?}: {err:?}");
            assert_eq!(spy.calls(), before);
        }
        // an undone one is not in the way of the next
        echo.propose(&rewrite("短一點"), &[undone]).await.unwrap();
    }

    #[tokio::test]
    async fn a_paragraph_changed_elsewhere_is_a_conflict_and_nothing_is_written() {
        let (spy, echo) = desk();
        let p = echo.propose(&rewrite("短一點"), &[]).await.unwrap();
        spy.inner.edit_outside("intro.tex", 0, "作者在別處改過的一段。");
        let outside = spy.doc();
        let before = spy.calls();
        let err = echo.decide("street-trees", &p, Decision::Agree).await.unwrap_err();
        assert!(matches!(err, Error::Conflict(_)), "{err:?}");
        assert_eq!(spy.calls().len(), before.len() + 1, "one try, no other way round");
        assert_eq!(spy.calls().last(), Some(&"apply"));
        assert_eq!(spy.writes(), 0);
        assert_eq!(spy.doc(), outside, "the outside edit is untouched");
        // taking back an applied one whose paragraph changed since is the paper's conflict too
        let (spy2, echo2) = desk();
        let q = echo2.propose(&rewrite("短一點"), &[]).await.unwrap();
        let applied = echo2.decide("street-trees", &q, Decision::Agree).await.unwrap();
        spy2.inner.edit_outside("intro.tex", 0, "之後又被改過。");
        let after_edit = spy2.doc();
        let err = echo2.decide("street-trees", &applied, Decision::Undo).await.unwrap_err();
        assert!(matches!(err, Error::Conflict(_)), "{err:?}");
        assert_eq!(spy2.doc(), after_edit);
    }

    #[tokio::test]
    async fn a_refusal_is_passed_on_and_nothing_else_is_tried() {
        let (spy, echo) = desk();
        let p = echo.propose(&rewrite("短一點"), &[]).await.unwrap();
        spy.inner.refuse(true);
        let before = spy.calls();
        let err = echo.decide("street-trees", &p, Decision::Agree).await.unwrap_err();
        assert!(matches!(err, Error::Refused(ref m) if m == "L-Paper 拒絕了這次寫入"), "{err:?}");
        assert_eq!(spy.calls().len(), before.len() + 1);
        assert_eq!(spy.calls().last(), Some(&"apply"), "one apply and nothing after it");
        assert_eq!(spy.writes(), 0);
        assert_eq!(spy.doc(), sample::paper());
        // the same for 退回 of something applied before the refusal began
        spy.inner.refuse(false);
        let applied = echo.decide("street-trees", &p, Decision::Agree).await.unwrap();
        let written = spy.doc();
        spy.inner.refuse(true);
        let before = spy.calls();
        let err = echo.decide("street-trees", &applied, Decision::Undo).await.unwrap_err();
        assert!(matches!(err, Error::Refused(_)), "{err:?}");
        assert_eq!(spy.calls().len(), before.len() + 1);
        assert_eq!(spy.calls().last(), Some(&"undo"));
        assert_eq!(spy.doc(), written, "the paper stays as it was written");
    }
}
