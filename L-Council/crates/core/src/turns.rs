//! Package B2: turn taking and raised hands (docs/l-council.md §0b 輪流與舉手), a state machine
//! with no model and no file in it.
//!
//! Frozen: the name [`Machine`], [`Machine::new`], and `impl crate::Turns for Machine`.

use crate::types::Seat;

/// [`crate::Turns`] for one meeting.
pub struct Machine {
    #[allow(dead_code)]
    seats: Vec<Seat>,
}

impl Machine {
    pub fn new(seats: &[Seat]) -> Machine {
        Machine { seats: seats.to_vec() }
    }
}
