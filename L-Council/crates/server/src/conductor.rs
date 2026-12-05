//! Package B4: the conductor. It is [`lc_core::Room`] for real: it keeps one turn machine per
//! open meeting ([`lc_core::Ctx::turns`]), feeds it what happens, and carries out the commands it
//! answers with, through the seams of [`lc_core::Ctx`] only (store, speaker, ghost, mouth, emit).
//! What the scribe, the search person, echo and the user expert do is the desk's (`crate::desk`).
//!
//! Frozen: the name [`Conductor`], [`Conductor::new`], and `impl lc_core::Room for Conductor`.

use lc_core::Ctx;
use std::sync::Arc;

pub struct Conductor {
    #[allow(dead_code)]
    cx: Ctx,
}

impl Conductor {
    pub fn new(cx: Ctx) -> Arc<Conductor> {
        Arc::new(Conductor { cx })
    }
}
