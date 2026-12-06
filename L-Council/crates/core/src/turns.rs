//! Package B2: turn taking and raised hands (docs/l-council.md §0b 輪流與舉手), a state machine
//! with no model and no file in it.
//!
//! Frozen: the name [`Machine`], [`Machine::new`], and `impl crate::Turns for Machine`.
//!
//! The rule: after the author speaks, every seat that may speak first (`role.speaks_first`) is
//! asked for one line at once. When the lines are back, one speaks in full ([`first_to_speak`]: the
//! seat the author addressed, else the one that spoke least recently, ties in table order); the
//! next three (table order) show their line and wait until the author points at them. Pointing at any seat
//! makes that seat answer. One seat speaks at a time: a second `Speak` never follows a first without
//! a `Stop`, or a `Said`/`Failed` event for the first, in between.

use crate::types::{Command, Hand, Seat, SeatId, TurnEvent, TurnState};
use crate::Turns;
use std::collections::HashMap;

/// How long the first word waits for the other seats' hands once one hand is up (the conductor
/// asks every seat at once and stops waiting this long after the first line arrived; a seat that
/// has not answered by then does not take part in this round). Four seconds: the local model answers
/// the seats one after another (2 to 6 s apart in a real meeting, 2026-12-06), so a shorter wait
/// would leave every round to whoever is asked first.
pub const HAND_GRACE_MS: u64 = 4000;

/// Which of the raised hands (in table order) speaks first: the seat the author addressed, if
/// it raised a hand; else the one that spoke least recently (`spoke` counts speeches: a seat that
/// never spoke has 0), the first of them in table order when several are equal. A report hand
/// (a seat that looked something up) is never chosen here: only the author picks it. Returns the
/// index into `raised`.
pub fn first_to_speak(raised: &[Hand], addressed: Option<&str>, spoke: &HashMap<SeatId, u64>) -> usize {
    if let Some(at) = addressed.and_then(|a| raised.iter().position(|h| h.seat == a)) {
        return at;
    }
    let mut best = 0;
    for (i, h) in raised.iter().enumerate() {
        if spoke.get(&h.seat).copied().unwrap_or(0) < spoke.get(&raised[best].seat).copied().unwrap_or(0) {
            best = i;
        }
    }
    best
}

/// At most this many raised hands wait (the scribe's hand is shown in addition).
const WAITING_MAX: usize = 3;

/// [`crate::Turns`] for one meeting.
pub struct Machine {
    seats: Vec<Seat>,
    /// The seat whose speech is in progress.
    speaking: Option<SeatId>,
    /// The scribe's hand (a contradiction), shown in front of the others.
    scribe: Option<Hand>,
    /// The hands waiting for the author, in table order, at most [`WAITING_MAX`].
    waiting: Vec<Hand>,
    /// The hands of seats that went to look something up and now report (one per seat). They
    /// stay up whatever the author says, until the seat is picked or asked: a report-back never
    /// cuts into the author, and what he says next does not make it vanish.
    reports: Vec<Hand>,
    /// Lines were asked for and are not back yet.
    asking: bool,
    /// When each seat last started to speak: a counter that goes up at every speech.
    spoke: HashMap<SeatId, u64>,
    clock: u64,
    /// The seat the author spoke to last; forgotten when he speaks to the room again.
    addressed: Option<SeatId>,
    /// The seat the author cut off (`Interrupted`) and who has not spoken since: what he says next
    /// is taken as a correction to it, so it answers first (see [`Machine::author_said_to_all`]).
    cut: Option<SeatId>,
}

impl Machine {
    pub fn new(seats: &[Seat]) -> Machine {
        Machine { seats: seats.to_vec(), speaking: None, scribe: None, waiting: Vec::new(), reports: Vec::new(), asking: false, spoke: HashMap::new(), clock: 0, addressed: None, cut: None }
    }

    fn known(&self, seat: &str) -> bool {
        self.seats.iter().any(|s| s.id == seat)
    }

    fn is_speaking(&self, seat: &str) -> bool {
        self.speaking.as_deref() == Some(seat)
    }

    /// The raised hands as the page shows them: the scribe's first.
    fn shown(&self) -> Vec<Hand> {
        self.scribe.iter().chain(self.reports.iter()).chain(self.waiting.iter()).cloned().collect()
    }

    /// Takes the raised hand of a seat away (one hand per seat).
    fn take_hand(&mut self, seat: &str) -> Option<Hand> {
        if self.scribe.as_ref().is_some_and(|h| h.seat == seat) {
            return self.scribe.take();
        }
        if let Some(at) = self.reports.iter().position(|h| h.seat == seat) {
            return Some(self.reports.remove(at));
        }
        let at = self.waiting.iter().position(|h| h.seat == seat)?;
        Some(self.waiting.remove(at))
    }

    /// Cuts the speech in progress, if any.
    fn stop(&mut self, out: &mut Vec<Command>) {
        if let Some(seat) = self.speaking.take() {
            out.push(Command::Stop { seat });
        }
    }

    /// Takes every raised hand down except the reports of seats that looked something up,
    /// telling the page only when something was shown.
    fn lower_hands(&mut self, out: &mut Vec<Command>) {
        let was_shown = self.scribe.is_some() || !self.waiting.is_empty();
        self.scribe = None;
        self.waiting.clear();
        if was_shown {
            out.push(Command::Hands { hands: self.shown() });
        }
    }

    /// The seat speaks now. The caller has stopped any other speaker.
    fn start(&mut self, out: &mut Vec<Command>, seat: SeatId, line: Option<String>) {
        self.speaking = Some(seat.clone());
        self.cut = None;
        self.clock += 1;
        self.spoke.insert(seat.clone(), self.clock);
        out.push(Command::Turn { seat: Some(seat.clone()) });
        out.push(Command::Speak { seat, line });
    }

    /// The author spoke to the room: every seat that may speak first is asked for a line.
    fn author_said_to_all(&mut self) -> Vec<Command> {
        let mut out = Vec::new();
        let cut = self.speaking.is_some();
        // the seat his words cut off (he spoke over it, or cut it with an interrupt just before) is
        // the one he is correcting: it answers first when it raised a hand, as if he had named it
        let cut_off = self.speaking.clone().or_else(|| self.cut.take());
        self.cut = None;
        self.addressed = None;
        self.stop(&mut out);
        self.addressed = cut_off.filter(|s| self.known(s));
        self.lower_hands(&mut out);
        // a seat that has its report up has something to say already: it is not asked again
        let asked: Vec<SeatId> = self.seats.iter().filter(|s| s.role.speaks_first && !self.reports.iter().any(|h| h.seat == s.id)).map(|s| s.id.clone()).collect();
        if asked.is_empty() {
            self.asking = false;
            out.push(Command::Note);
            out.push(Command::Turn { seat: None });
        } else {
            self.asking = true;
            // nobody speaks while the hands are asked: the page must not go on showing the cut seat
            if cut {
                out.push(Command::Turn { seat: None });
            }
            out.push(Command::AskHands { seats: asked });
        }
        out
    }

    /// The author spoke to one seat: it answers alone, nobody is asked.
    fn author_said_to(&mut self, seat: SeatId) -> Vec<Command> {
        if !self.known(&seat) {
            return Vec::new();
        }
        let mut out = Vec::new();
        self.addressed = Some(seat.clone());
        self.stop(&mut out);
        // asked directly, the seat reports in its answer: its hand goes down with the others
        let had_report = self.reports.iter().any(|h| h.seat == seat);
        self.reports.retain(|h| h.seat != seat);
        let told = out.len();
        self.lower_hands(&mut out);
        if had_report && out.len() == told {
            out.push(Command::Hands { hands: self.shown() });
        }
        self.asking = false;
        self.start(&mut out, seat, None);
        out
    }

    /// The asked seats answered: one line speaks ([`first_to_speak`]), the next few wait.
    fn hands_back(&mut self, hands: Vec<Hand>) -> Vec<Command> {
        if !self.asking {
            return Vec::new();
        }
        self.asking = false;
        // Known seats only, one hand each, in table order.
        let mut raised: Vec<Hand> = self.seats.iter().filter(|s| !self.reports.iter().any(|h| h.seat == s.id)).filter_map(|s| hands.iter().find(|h| h.seat == s.id).cloned()).collect();
        let mut out = Vec::new();
        if raised.is_empty() {
            out.push(Command::Note);
            out.push(Command::Turn { seat: None });
            return out;
        }
        let before = self.shown();
        // A newer hand of the same seat replaces the scribe's earlier one.
        if self.scribe.as_ref().is_some_and(|s| raised.iter().any(|h| h.seat == s.seat)) {
            self.scribe = None;
        }
        // Nobody speaks while lines are asked for; stopping here only guards the one-speaker rule.
        self.stop(&mut out);
        let first = raised.remove(first_to_speak(&raised, self.addressed.as_deref(), &self.spoke));
        raised.truncate(WAITING_MAX);
        self.waiting = raised;
        self.start(&mut out, first.seat, Some(first.line));
        let after = self.shown();
        if !self.waiting.is_empty() || after != before {
            out.push(Command::Hands { hands: after });
        }
        out
    }

    /// The author pointed at a seat: it answers, with its line when it had a hand up.
    fn picked(&mut self, seat: SeatId) -> Vec<Command> {
        if !self.known(&seat) || self.is_speaking(&seat) {
            return Vec::new();
        }
        let mut out = Vec::new();
        self.stop(&mut out);
        self.asking = false;
        match self.take_hand(&seat) {
            Some(hand) => {
                out.push(Command::Hands { hands: self.shown() });
                self.start(&mut out, seat, Some(hand.line));
            }
            None => self.start(&mut out, seat, None),
        }
        out
    }

    /// A seat reports what it looked up: its hand goes up (in front of the waiting ones, after the
    /// scribe's). Nobody is cut off and nobody is asked; a newer report of the seat replaces the older.
    fn raised(&mut self, hand: Hand) -> Vec<Command> {
        if !self.known(&hand.seat) {
            return Vec::new();
        }
        self.waiting.retain(|h| h.seat != hand.seat);
        self.reports.retain(|h| h.seat != hand.seat);
        self.reports.push(hand);
        vec![Command::Hands { hands: self.shown() }]
    }

    /// The scribe found a contradiction: its hand goes in front of the others, nobody is cut off.
    fn scribe_hand(&mut self, hand: Hand) -> Vec<Command> {
        if !self.known(&hand.seat) {
            return Vec::new();
        }
        // One hand per seat: the newer one replaces an older hand of that seat.
        self.waiting.retain(|h| h.seat != hand.seat);
        self.scribe = Some(hand);
        vec![Command::Hands { hands: self.shown() }]
    }
}

impl Turns for Machine {
    fn step(&mut self, ev: TurnEvent) -> Vec<Command> {
        match ev {
            TurnEvent::AuthorSaid { to: None } => self.author_said_to_all(),
            TurnEvent::AuthorSaid { to: Some(seat) } => self.author_said_to(seat),
            TurnEvent::Hands { hands } => self.hands_back(hands),
            TurnEvent::Picked { seat } => self.picked(seat),
            TurnEvent::Said { seat } => {
                if !self.is_speaking(&seat) {
                    return Vec::new();
                }
                self.speaking = None;
                vec![Command::Ghost { seat }, Command::Note, Command::Turn { seat: None }]
            }
            TurnEvent::Failed { seat } => {
                if !self.is_speaking(&seat) {
                    return Vec::new();
                }
                self.speaking = None;
                vec![Command::Turn { seat: None }]
            }
            TurnEvent::Interrupted => match self.speaking.take() {
                Some(seat) => {
                    self.cut = Some(seat.clone());
                    vec![Command::Stop { seat }, Command::Turn { seat: None }]
                }
                None => Vec::new(),
            },
            TurnEvent::ScribeHand { hand } => self.scribe_hand(hand),
            TurnEvent::Raised { hand } => self.raised(hand),
        }
    }

    fn state(&self) -> TurnState {
        TurnState { speaking: self.speaking.clone(), hands: self.shown(), asking: self.asking }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sample;

    fn machine() -> Machine {
        Machine::new(&sample::meeting().seats)
    }

    /// The seven sample seats, all of them allowed to speak first.
    fn everyone_may_speak_first() -> Vec<Seat> {
        sample::meeting().seats.into_iter().map(|mut s| {
            s.role.speaks_first = true;
            s
        }).collect()
    }

    fn hand(seat: &str, line: &str) -> Hand {
        Hand { seat: seat.into(), line: line.into() }
    }

    fn author(to: Option<&str>) -> TurnEvent {
        TurnEvent::AuthorSaid { to: to.map(String::from) }
    }

    fn picked(seat: &str) -> TurnEvent {
        TurnEvent::Picked { seat: seat.into() }
    }

    fn said(seat: &str) -> TurnEvent {
        TurnEvent::Said { seat: seat.into() }
    }

    fn failed(seat: &str) -> TurnEvent {
        TurnEvent::Failed { seat: seat.into() }
    }

    fn lines(pairs: &[(&str, &str)]) -> Vec<Hand> {
        pairs.iter().map(|(s, l)| hand(s, l)).collect()
    }

    fn turn(seat: Option<&str>) -> Command {
        Command::Turn { seat: seat.map(String::from) }
    }

    fn speak(seat: &str, line: Option<&str>) -> Command {
        Command::Speak { seat: seat.into(), line: line.map(String::from) }
    }

    fn stop(seat: &str) -> Command {
        Command::Stop { seat: seat.into() }
    }

    fn show(pairs: &[(&str, &str)]) -> Command {
        Command::Hands { hands: lines(pairs) }
    }

    fn experts() -> Command {
        Command::AskHands { seats: vec!["expert-1".into(), "expert-2".into(), "expert-3".into()] }
    }

    /// The author spoke, all three experts have a line: expert-1 speaks, expert-2 and 3 wait.
    fn three_lines(m: &mut Machine) -> Vec<Command> {
        m.step(author(None));
        m.step(TurnEvent::Hands { hands: lines(&[("expert-1", "a"), ("expert-2", "b"), ("expert-3", "c")]) })
    }

    // ── step 1 ──

    #[test]
    fn after_the_author_every_expert_is_asked_at_once() {
        let mut m = machine();
        assert_eq!(m.step(author(None)), vec![experts()]);
        let st = m.state();
        assert!(st.asking);
        assert_eq!(st.speaking, None);
        assert!(st.hands.is_empty());

        // A speaker is cut off and shown hands are taken down first.
        let mut m = machine();
        three_lines(&mut m);
        // … and the page is told that nobody speaks while the lines are asked for.
        assert_eq!(m.step(author(None)), vec![stop("expert-1"), show(&[]), turn(None), experts()]);
        let st = m.state();
        assert!(st.asking && st.speaking.is_none() && st.hands.is_empty());

        // A second message while still asking asks again.
        let mut m = machine();
        m.step(author(None));
        assert_eq!(m.step(author(None)), vec![experts()]);
        assert!(m.state().asking);

        // Without a seat that may speak first nobody is asked: the minutes, then the author's turn.
        let mut seats = sample::meeting().seats;
        seats.iter_mut().for_each(|s| s.role.speaks_first = false);
        let mut m = Machine::new(&seats);
        assert_eq!(m.step(author(None)), vec![Command::Note, turn(None)]);
        assert!(!m.state().asking);
    }

    /// A round in which these seats raise a hand; the first to speak is the speaker, the speech is over.
    fn round(m: &mut Machine, seats: &[&str]) -> String {
        m.step(author(None));
        let hands: Vec<Hand> = seats.iter().map(|s| hand(s, "我有話")).collect();
        let cmds = m.step(TurnEvent::Hands { hands });
        let first = cmds.iter().find_map(|c| if let Command::Speak { seat, .. } = c { Some(seat.clone()) } else { None }).expect("somebody speaks");
        m.step(said(&first));
        first
    }

    #[test]
    fn the_seat_that_spoke_least_recently_speaks_first() {
        let mut m = machine();
        // nobody has spoken: the table order decides, as it always did
        assert_eq!(round(&mut m, &["expert-1", "expert-2", "expert-3"]), "expert-1");
        // the one that has not spoken yet comes next, then the next one, then the first again
        assert_eq!(round(&mut m, &["expert-1", "expert-2", "expert-3"]), "expert-2");
        assert_eq!(round(&mut m, &["expert-1", "expert-2", "expert-3"]), "expert-3");
        assert_eq!(round(&mut m, &["expert-1", "expert-2", "expert-3"]), "expert-1");
        // only the seats that raised a hand are compared: expert-2 spoke before expert-3 did
        assert_eq!(round(&mut m, &["expert-2", "expert-3"]), "expert-2");
        // the others still wait for the author, in table order
        m.step(author(None));
        let cmds = m.step(TurnEvent::Hands { hands: lines(&[("expert-1", "a"), ("expert-2", "b"), ("expert-3", "c")]) });
        assert_eq!(cmds, vec![turn(Some("expert-3")), speak("expert-3", Some("c")), show(&[("expert-1", "a"), ("expert-2", "b")])]);
        // a seat the author picked has spoken now: it is the most recent
        m.step(said("expert-3"));
        m.step(picked("expert-1"));
        m.step(said("expert-1"));
        assert_eq!(round(&mut m, &["expert-1", "expert-2", "expert-3"]), "expert-2");
    }

    /// expert-1 is speaking (it spoke first: nobody had spoken yet) and the others spoke less recently than it will have.
    fn expert_1_speaks(m: &mut Machine) {
        m.step(author(None));
        let cmds = m.step(TurnEvent::Hands { hands: lines(&[("expert-1", "a")]) });
        assert!(cmds.contains(&speak("expert-1", Some("a"))));
    }

    #[test]
    fn the_seat_that_was_cut_off_answers_the_correction_first() {
        let all = lines(&[("expert-1", "我來更正"), ("expert-2", "b"), ("expert-3", "c")]);
        // he speaks over it: the same event stops it and asks for hands, and it answers first
        // although the others spoke less recently
        let mut m = machine();
        expert_1_speaks(&mut m);
        let cmds = m.step(author(None));
        assert_eq!(cmds[0], stop("expert-1"));
        let cmds = m.step(TurnEvent::Hands { hands: all.clone() });
        assert!(cmds.contains(&speak("expert-1", Some("我來更正"))), "{cmds:?}");
        // he cuts it first and speaks after: the same
        let mut m = machine();
        expert_1_speaks(&mut m);
        assert_eq!(m.step(TurnEvent::Interrupted), vec![stop("expert-1"), turn(None)]);
        m.step(author(None));
        let cmds = m.step(TurnEvent::Hands { hands: all.clone() });
        assert!(cmds.contains(&speak("expert-1", Some("我來更正"))), "{cmds:?}");
        // only for that one sentence: the next one is back to the one that spoke least recently
        m.step(said("expert-1"));
        m.step(author(None));
        let cmds = m.step(TurnEvent::Hands { hands: all.clone() });
        assert!(cmds.contains(&speak("expert-2", Some("b"))), "{cmds:?}");
        // a cut seat that did not raise a hand changes nothing: the rule is the old one
        let mut m = machine();
        expert_1_speaks(&mut m);
        m.step(TurnEvent::Interrupted);
        m.step(author(None));
        let cmds = m.step(TurnEvent::Hands { hands: lines(&[("expert-2", "b"), ("expert-3", "c")]) });
        assert!(cmds.contains(&speak("expert-2", Some("b"))), "{cmds:?}");
    }

    #[test]
    fn a_cut_in_addressed_to_another_seat_goes_to_that_seat() {
        let mut m = machine();
        expert_1_speaks(&mut m);
        m.step(TurnEvent::Interrupted);
        let cmds = m.step(author(Some("expert-3")));
        assert!(cmds.contains(&speak("expert-3", None)), "{cmds:?}");
        // the cut is forgotten: when he then speaks to the room, expert-1 has no claim
        m.step(said("expert-3"));
        m.step(author(None));
        let cmds = m.step(TurnEvent::Hands { hands: lines(&[("expert-1", "a"), ("expert-2", "b"), ("expert-3", "c")]) });
        assert!(cmds.contains(&speak("expert-2", Some("b"))), "{cmds:?}");
    }

    #[test]
    fn a_seat_the_author_addressed_speaks_first() {
        let raised = lines(&[("expert-1", "a"), ("expert-2", "b"), ("expert-3", "c")]);
        let spoke: HashMap<SeatId, u64> = [("expert-2".to_string(), 1), ("expert-3".to_string(), 2)].into();
        assert_eq!(first_to_speak(&raised, None, &spoke), 0, "expert-1 never spoke");
        assert_eq!(first_to_speak(&raised, Some("expert-3"), &spoke), 2, "the addressed seat goes before the one that rested longest");
        assert_eq!(first_to_speak(&raised, Some("expert-9"), &spoke), 0, "an addressed seat that raised no hand changes nothing");
        // in the machine: the seat the author spoke to last, when it is among the hands. The author
        // speaking to one seat makes it answer alone and no hands are asked, and speaking to the room
        // forgets who was addressed: no event sequence leads here today, the rule is for the one that will
        let mut m = machine();
        m.step(author(None));
        m.addressed = Some("expert-3".into());
        let cmds = m.step(TurnEvent::Hands { hands: raised });
        assert_eq!(cmds[1], speak("expert-3", Some("c")));
        m.step(said("expert-3"));
        m.step(author(Some("expert-2")));
        assert_eq!(m.addressed.as_deref(), Some("expert-2"));
        m.step(said("expert-2"));
        m.step(author(None));
        assert_eq!(m.addressed, None);
        // a report hand is not chosen: only the author picks it
        let mut m = machine();
        m.step(TurnEvent::Raised { hand: hand("expert-1", "查到了：數字") });
        m.step(author(None));
        let cmds = m.step(TurnEvent::Hands { hands: lines(&[("expert-2", "b"), ("expert-3", "c")]) });
        assert_eq!(cmds[1], speak("expert-2", Some("b")));
        assert!(m.state().hands.iter().any(|h| h.seat == "expert-1"), "the report is still up");
    }

    #[test]
    fn the_first_hand_speaks_and_the_rest_wait() {
        let mut m = machine();
        m.step(author(None));
        // Handed in any order: the table order decides who is first.
        let cmds = m.step(TurnEvent::Hands { hands: lines(&[("expert-3", "c"), ("expert-1", "a"), ("expert-2", "b")]) });
        assert_eq!(cmds, vec![turn(Some("expert-1")), speak("expert-1", Some("a")), show(&[("expert-2", "b"), ("expert-3", "c")])]);
        let st = m.state();
        assert_eq!(st.speaking.as_deref(), Some("expert-1"));
        assert_eq!(st.hands, lines(&[("expert-2", "b"), ("expert-3", "c")]));
        assert!(!st.asking);

        // A lone hand speaks and nothing waits: no `Hands` command.
        let mut m = machine();
        m.step(author(None));
        let cmds = m.step(TurnEvent::Hands { hands: lines(&[("expert-2", "b")]) });
        assert_eq!(cmds, vec![turn(Some("expert-2")), speak("expert-2", Some("b"))]);
        assert!(m.state().hands.is_empty());
    }

    #[test]
    fn everyone_passing_gives_the_turn_back() {
        let mut m = machine();
        m.step(author(None));
        assert_eq!(m.step(TurnEvent::Hands { hands: Vec::new() }), vec![Command::Note, turn(None)]);
        let st = m.state();
        assert!(!st.asking && st.speaking.is_none() && st.hands.is_empty());

        // Hands of seats that are not at the table do not count.
        let mut m = machine();
        m.step(author(None));
        let cmds = m.step(TurnEvent::Hands { hands: lines(&[("stranger", "x")]) });
        assert_eq!(cmds, vec![Command::Note, turn(None)]);
        assert!(!m.state().asking);
    }

    #[test]
    fn at_most_three_hands_wait() {
        let mut m = Machine::new(&everyone_may_speak_first());
        let ask = m.step(author(None));
        assert_eq!(ask.len(), 1);
        if let Command::AskHands { seats } = &ask[0] {
            assert_eq!(seats.len(), 7);
        } else {
            panic!("expected AskHands, got {ask:?}");
        }
        let all: Vec<Hand> = ["scribe", "search", "expert-1", "expert-2", "expert-3", "user", "echo"].iter().map(|s| hand(s, &format!("line {s}"))).collect();
        let cmds = m.step(TurnEvent::Hands { hands: all });
        assert_eq!(
            cmds,
            vec![turn(Some("scribe")), speak("scribe", Some("line scribe")), show(&[("search", "line search"), ("expert-1", "line expert-1"), ("expert-2", "line expert-2")])]
        );
        assert_eq!(m.state().hands.len(), 3);
    }

    // ── step 2 ──

    #[test]
    fn a_finished_speech_updates_that_seat_and_gives_the_turn_back() {
        let mut m = machine();
        three_lines(&mut m);
        let cmds = m.step(said("expert-1"));
        assert_eq!(cmds, vec![Command::Ghost { seat: "expert-1".into() }, Command::Note, turn(None)]);
        let st = m.state();
        assert_eq!(st.speaking, None);
        // The raised hands stay raised.
        assert_eq!(st.hands, lines(&[("expert-2", "b"), ("expert-3", "c")]));
    }

    #[test]
    fn a_failed_speech_gives_the_turn_back_without_an_update() {
        let mut m = machine();
        three_lines(&mut m);
        let cmds = m.step(failed("expert-1"));
        assert_eq!(cmds, vec![turn(None)]);
        let st = m.state();
        assert_eq!(st.speaking, None);
        assert_eq!(st.hands.len(), 2);
    }

    #[test]
    fn picking_a_hand_lets_it_speak_with_its_line() {
        let mut m = machine();
        three_lines(&mut m);
        m.step(said("expert-1"));
        let cmds = m.step(picked("expert-3"));
        assert_eq!(cmds, vec![show(&[("expert-2", "b")]), turn(Some("expert-3")), speak("expert-3", Some("c"))]);
        let st = m.state();
        assert_eq!(st.speaking.as_deref(), Some("expert-3"));
        assert_eq!(st.hands, lines(&[("expert-2", "b")]));

        // While another seat speaks, that one is cut off first.
        let mut m = machine();
        three_lines(&mut m);
        let cmds = m.step(picked("expert-2"));
        assert_eq!(cmds, vec![stop("expert-1"), show(&[("expert-3", "c")]), turn(Some("expert-2")), speak("expert-2", Some("b"))]);
        assert_eq!(m.state().speaking.as_deref(), Some("expert-2"));
    }

    #[test]
    fn picking_any_seat_makes_it_answer() {
        let mut m = machine();
        let cmds = m.step(picked("search"));
        assert_eq!(cmds, vec![turn(Some("search")), speak("search", None)]);
        assert_eq!(m.state().speaking.as_deref(), Some("search"));

        // Picking another seat cuts the first one off; raised hands stay.
        let mut m = machine();
        three_lines(&mut m);
        let cmds = m.step(picked("user"));
        assert_eq!(cmds, vec![stop("expert-1"), turn(Some("user")), speak("user", None)]);
        assert_eq!(m.state().hands.len(), 2);

        // Picking while the lines are still asked for ends the asking.
        let mut m = machine();
        m.step(author(None));
        let cmds = m.step(picked("expert-2"));
        assert_eq!(cmds, vec![turn(Some("expert-2")), speak("expert-2", None)]);
        assert!(!m.state().asking);
        assert!(m.step(TurnEvent::Hands { hands: lines(&[("expert-1", "late")]) }).is_empty());
    }

    // ── step 3 ──

    #[test]
    fn a_named_seat_answers_alone() {
        let mut m = machine();
        assert_eq!(m.step(author(Some("echo"))), vec![turn(Some("echo")), speak("echo", None)]);
        let st = m.state();
        assert_eq!(st.speaking.as_deref(), Some("echo"));
        assert!(!st.asking);

        // A speaker is cut off, shown hands are taken down, nobody is asked.
        let mut m = machine();
        three_lines(&mut m);
        let cmds = m.step(author(Some("search")));
        assert_eq!(cmds, vec![stop("expert-1"), show(&[]), turn(Some("search")), speak("search", None)]);
        let st = m.state();
        assert!(st.hands.is_empty() && !st.asking);

        // It also ends a round of asking.
        let mut m = machine();
        m.step(author(None));
        m.step(author(Some("expert-3")));
        assert!(!m.state().asking);
        assert!(m.step(TurnEvent::Hands { hands: lines(&[("expert-1", "late")]) }).is_empty());
    }

    #[test]
    fn an_interruption_stops_the_speaker() {
        let mut m = machine();
        three_lines(&mut m);
        let cmds = m.step(TurnEvent::Interrupted);
        assert_eq!(cmds, vec![stop("expert-1"), turn(None)]);
        let st = m.state();
        assert_eq!(st.speaking, None);
        assert_eq!(st.hands.len(), 2);
        // The cut speech's own end arrives late: nothing happens.
        assert!(m.step(said("expert-1")).is_empty());
        assert!(m.step(failed("expert-1")).is_empty());
        // Nobody speaks: nothing to interrupt.
        assert!(m.step(TurnEvent::Interrupted).is_empty());
    }

    #[test]
    fn the_scribe_hand_joins_in_front() {
        let mut m = machine();
        three_lines(&mut m);
        let cmds = m.step(TurnEvent::ScribeHand { hand: hand("scribe", "第二段和第四段不一致") });
        assert_eq!(cmds, vec![show(&[("scribe", "第二段和第四段不一致"), ("expert-2", "b"), ("expert-3", "c")])]);
        // The speaker is not cut off.
        assert_eq!(m.state().speaking.as_deref(), Some("expert-1"));
        assert_eq!(m.state().hands.len(), 3);

        // A newer scribe hand replaces the older one.
        let cmds = m.step(TurnEvent::ScribeHand { hand: hand("scribe", "新的") });
        assert_eq!(cmds, vec![show(&[("scribe", "新的"), ("expert-2", "b"), ("expert-3", "c")])]);

        // Picking it makes the scribe speak with that line.
        let cmds = m.step(picked("scribe"));
        assert_eq!(cmds, vec![stop("expert-1"), show(&[("expert-2", "b"), ("expert-3", "c")]), turn(Some("scribe")), speak("scribe", Some("新的"))]);

        // The next message takes it down with the others.
        m.step(TurnEvent::ScribeHand { hand: hand("scribe", "又一個") });
        assert_eq!(m.step(author(None)), vec![stop("scribe"), show(&[]), turn(None), experts()]);

        // A scribe hand raised while lines are asked for stays in front of what comes back.
        let mut m = machine();
        m.step(author(None));
        m.step(TurnEvent::ScribeHand { hand: hand("scribe", "矛盾") });
        let cmds = m.step(TurnEvent::Hands { hands: lines(&[("expert-1", "a"), ("expert-2", "b")]) });
        assert_eq!(cmds, vec![turn(Some("expert-1")), speak("expert-1", Some("a")), show(&[("scribe", "矛盾"), ("expert-2", "b")])]);
    }

    #[test]
    fn late_hands_and_unknown_seats_change_nothing() {
        let mut m = machine();
        // Hands nobody asked for.
        assert!(m.step(TurnEvent::Hands { hands: lines(&[("expert-1", "a")]) }).is_empty());
        assert_eq!(m.state(), TurnState::default());
        // Unknown seats.
        assert!(m.step(author(Some("stranger"))).is_empty());
        assert!(m.step(picked("stranger")).is_empty());
        assert!(m.step(TurnEvent::ScribeHand { hand: hand("stranger", "x") }).is_empty());
        assert_eq!(m.state(), TurnState::default());
        // Said or failed for a seat that does not speak.
        assert!(m.step(said("expert-1")).is_empty());
        assert!(m.step(failed("expert-1")).is_empty());
        assert!(m.step(TurnEvent::Interrupted).is_empty());

        let mut m = machine();
        three_lines(&mut m);
        let before = m.state();
        // Said or failed for a seat other than the speaker, picking the speaker.
        assert!(m.step(said("expert-2")).is_empty());
        assert!(m.step(failed("user")).is_empty());
        assert!(m.step(picked("expert-1")).is_empty());
        // Late hands after the round was answered.
        assert!(m.step(TurnEvent::Hands { hands: lines(&[("expert-2", "again")]) }).is_empty());
        assert_eq!(m.state(), before);

        // Unknown seats inside the answer are dropped, the known ones still count.
        let mut m = machine();
        m.step(author(None));
        let cmds = m.step(TurnEvent::Hands { hands: lines(&[("stranger", "x"), ("expert-2", "b"), ("expert-2", "twice")]) });
        assert_eq!(cmds, vec![turn(Some("expert-2")), speak("expert-2", Some("b"))]);
    }

    // ── step 4 ──

    /// A tiny fixed-seed generator (xorshift), so the run is the same every time.
    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        fn below(&mut self, n: usize) -> usize {
            (self.next() % n as u64) as usize
        }
    }

    fn random_event(rng: &mut Rng, speaking: Option<&str>, ids: &[String]) -> TurnEvent {
        let seat = |rng: &mut Rng| ids[rng.below(ids.len())].clone();
        match rng.below(11) {
            0 | 1 => TurnEvent::AuthorSaid { to: None },
            2 => TurnEvent::AuthorSaid { to: Some(seat(rng)) },
            3 | 4 => {
                let n = rng.below(ids.len() + 2);
                TurnEvent::Hands { hands: (0..n).map(|i| hand(&seat(rng), &format!("line {i}"))).collect() }
            }
            5 | 6 => TurnEvent::Picked { seat: seat(rng) },
            7 | 8 => {
                // Mostly the seat that speaks, sometimes any seat.
                let s = match speaking {
                    Some(s) if rng.below(10) < 7 => s.to_string(),
                    _ => seat(rng),
                };
                if rng.below(2) == 0 { TurnEvent::Said { seat: s } } else { TurnEvent::Failed { seat: s } }
            }
            9 => TurnEvent::Interrupted,
            _ => TurnEvent::ScribeHand { hand: hand(&seat(rng), "contradiction") },
        }
    }

    #[test]
    fn never_two_speakers_at_once() {
        let meeting = sample::meeting();
        let mut ids: Vec<String> = meeting.seats.iter().map(|s| s.id.clone()).collect();
        ids.push("stranger".into());
        let (mut speeches, mut stops, mut raised_seen) = (0usize, 0usize, 0usize);

        for (run, seed) in [0x9E37_79B9_7F4A_7C15u64, 0xD1B5_4A32_D192_ED03, 0x2545_F491_4F6C_DD1D, 0x1234_5678_9ABC_DEF1].into_iter().enumerate() {
            // The second run lets every seat raise a hand, so more than three can come back.
            let seats = if run % 2 == 1 { everyone_may_speak_first() } else { meeting.seats.clone() };
            let mut m = Machine::new(&seats);
            let mut rng = Rng(seed);
            // What an outside observer knows from the commands and events alone.
            let mut open: Option<String> = None;
            let mut sent: Vec<Hand> = Vec::new();

            for step in 0..2_500 {
                let ev = random_event(&mut rng, open.as_deref(), &ids);
                let at = format!("run {run} step {step}: {ev:?}");
                let open_before = open.clone();
                let mut late = false;
                if let TurnEvent::Said { seat } | TurnEvent::Failed { seat } = &ev {
                    if open.as_deref() == Some(seat.as_str()) {
                        open = None;
                    } else {
                        late = true;
                    }
                }
                let cmds = m.step(ev.clone());
                assert!(!late || cmds.is_empty(), "{at}: a speech that is not in progress ended ({cmds:?})");

                let mut prev: Option<&Command> = None;
                for c in &cmds {
                    match c {
                        Command::Stop { seat } => {
                            assert_eq!(open.as_deref(), Some(seat.as_str()), "{at}: stopped a seat that was not speaking ({cmds:?})");
                            open = None;
                            stops += 1;
                        }
                        Command::Speak { seat, .. } => {
                            assert_eq!(open, None, "{at}: {seat} speaks while {open:?} still does ({cmds:?})");
                            assert_eq!(prev, Some(&Command::Turn { seat: Some(seat.clone()) }), "{at}: speech without its turn ({cmds:?})");
                            open = Some(seat.clone());
                            speeches += 1;
                        }
                        Command::Hands { hands } => sent = hands.clone(),
                        _ => {}
                    }
                    prev = Some(c);
                }
                if matches!(ev, TurnEvent::Interrupted) {
                    // Cut off exactly the speaker there was.
                    match &open_before {
                        Some(seat) => assert_eq!(cmds, vec![stop(seat), turn(None)], "{at}"),
                        None => assert!(cmds.is_empty(), "{at}"),
                    }
                }

                let st = m.state();
                assert_eq!(st.speaking, open, "{at}: the machine and the commands disagree on who speaks");
                assert_eq!(st.hands, sent, "{at}: raised hands changed without being sent");
                assert!(!(st.asking && st.speaking.is_some()), "{at}: lines asked for while a seat speaks");
                assert!(st.hands.len() <= WAITING_MAX + 1, "{at}: more hands than allowed");
                for (i, h) in st.hands.iter().enumerate() {
                    assert!(seats.iter().any(|s| s.id == h.seat), "{at}: a hand of an unknown seat");
                    assert!(st.hands[..i].iter().all(|o| o.seat != h.seat), "{at}: two hands of one seat");
                }
                raised_seen += st.hands.len();
            }
        }
        // The generator reached the interesting states.
        assert!(speeches > 300, "only {speeches} speeches");
        assert!(stops > 100, "only {stops} stops");
        assert!(raised_seen > 1_000, "hands were rarely up: {raised_seen}");
    }

    // ── a seat reports what it looked up ──

    fn raise(m: &mut Machine, seat: &str, line: &str) -> Vec<Command> {
        m.step(TurnEvent::Raised { hand: hand(seat, line) })
    }

    #[test]
    fn a_report_raises_a_hand_and_cuts_nobody_off() {
        let mut m = machine();
        three_lines(&mut m);
        // expert-1 is speaking, 2 and 3 wait: the report of the user expert comes in
        let cmds = raise(&mut m, "user", "查到了：甲");
        assert_eq!(cmds, vec![show(&[("user", "查到了：甲"), ("expert-2", "b"), ("expert-3", "c")])]);
        let st = m.state();
        assert_eq!(st.speaking.as_deref(), Some("expert-1"), "nobody was cut off");
        // a newer report of the same seat replaces the older; an unknown seat is nothing
        assert_eq!(raise(&mut m, "user", "沒查到：乙").len(), 1);
        assert_eq!(m.state().hands.iter().filter(|h| h.seat == "user").count(), 1);
        assert!(raise(&mut m, "stranger", "查到了：x").is_empty());
    }

    #[test]
    fn a_report_stays_up_while_the_author_speaks_again() {
        let mut m = machine();
        three_lines(&mut m);
        m.step(said("expert-1"));
        raise(&mut m, "expert-2", "查到了：甲");
        // the author speaks to the room: the waiting hands go down, the report stays, and its
        // seat is not asked again for a line
        let cmds = m.step(author(None));
        assert_eq!(cmds, vec![show(&[("expert-2", "查到了：甲")]), Command::AskHands { seats: vec!["expert-1".into(), "expert-3".into()] }]);
        // nobody else has a line: the report is still up and nobody speaks
        let cmds = m.step(TurnEvent::Hands { hands: Vec::new() });
        assert_eq!(cmds, vec![Command::Note, turn(None)]);
        assert_eq!(m.state().hands, lines(&[("expert-2", "查到了：甲")]));
        // a hand of the others that does come speaks as always, the report still up
        m.step(author(None));
        let cmds = m.step(TurnEvent::Hands { hands: lines(&[("expert-3", "c")]) });
        assert_eq!(cmds, vec![turn(Some("expert-3")), speak("expert-3", Some("c"))], "the page already shows the report");
        assert_eq!(m.state().hands, lines(&[("expert-2", "查到了：甲")]));
    }

    #[test]
    fn a_report_speaks_when_its_seat_is_picked_or_asked() {
        let mut m = machine();
        m.step(author(None));
        m.step(TurnEvent::Hands { hands: Vec::new() });
        raise(&mut m, "expert-2", "查到了：甲");
        let cmds = m.step(picked("expert-2"));
        assert_eq!(cmds, vec![show(&[]), turn(Some("expert-2")), speak("expert-2", Some("查到了：甲"))]);
        assert!(m.state().hands.is_empty());
        // asked directly, the hand goes down with the answer
        let mut m = machine();
        raise(&mut m, "expert-2", "沒查到：乙");
        let cmds = m.step(author(Some("expert-2")));
        assert_eq!(cmds, vec![show(&[]), turn(Some("expert-2")), speak("expert-2", None)]);
    }
}
