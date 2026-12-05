//! Package V: the seats' voices (docs/l-council.md §0b 語音的做法), over `lore-voice`: a speech is
//! handed over piece by piece and spoken with the seat's own system voice; one seat at a time;
//! silence the moment the author talks; nothing is spoken while 「出聲」 is off.
//!
//! Frozen: the name [`VoiceMouth`], [`VoiceMouth::new`], `impl lc_core::Mouth for VoiceMouth`, and
//! the two handlers (they use `s.cx.mouth`).
//!
//! How the page hears it: the voice of this meeting is the same [`lore_voice::Voice`] the shared
//! `/api/voice/events` stream reports on (build the mouth from a clone of `AppState::voice`), so
//! every sentence a seat says comes out there as `speaking`, `speak_started`, `word` (`id`,
//! `start`, `len` inside that sentence), `speak_finished` (`cancelled` when it was stopped).
//! While the switch is off nothing is handed to the voice, so no such event comes out at all and
//! the page shows the words only.

use crate::Shared;
use crate::api::{ApiError, Body, Res};
use axum::Json;
use axum::extract::State;
use lc_core::{Mouth, Seat};
use serde_json::{Value, json};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard};

/// The language of every seat (the author writes in Traditional Chinese).
const LANGUAGE: &str = "zh-TW";

/// [`Mouth`] over a system voice: one [`lore_voice::Speaker`] at a time, the one of the seat that
/// is speaking now.
pub struct VoiceMouth {
    voice: lore_voice::Voice,
    /// The 「出聲」 switch (starts on; lives in memory).
    on: AtomicBool,
    /// The speech in progress; `None` = nobody is handing over words (nothing begun, the
    /// switch is off, there is no voice, it was finished or it was stopped).
    speaker: Mutex<Option<lore_voice::Speaker>>,
}

impl VoiceMouth {
    pub fn new(voice: lore_voice::Voice) -> VoiceMouth {
        VoiceMouth { voice, on: AtomicBool::new(true), speaker: Mutex::new(None) }
    }

    fn speaker(&self) -> MutexGuard<'_, Option<lore_voice::Speaker>> {
        self.speaker.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl Mouth for VoiceMouth {
    fn begin(&self, seat: &Seat) {
        let mut cur = self.speaker();
        let had = match cur.take() {
            Some(mut old) => {
                old.cancel();
                true
            }
            None => false,
        };
        let on = self.on();
        // whoever is heard stops now, also what they had queued already (a speech that was
        // finished is gone from here but may still be playing)
        if (had || on) && self.voice.speaking() {
            self.voice.stop_speaking();
        }
        if on && self.voice.available() {
            *cur = Some(self.voice.speaker(&seat.role.voice, lore_voice::clamp_rate(seat.role.voice_rate), LANGUAGE));
        }
    }

    fn push(&self, piece: &str) {
        if let Some(sp) = self.speaker().as_mut() {
            // (where each sentence lies in the text is not needed here)
            sp.push(piece);
        }
    }

    fn finish(&self) {
        // the speech is complete: what is queued plays to its end, nothing more is taken in
        if let Some(mut sp) = self.speaker().take() {
            sp.finish();
        }
    }

    fn stop(&self) {
        let mut cur = self.speaker();
        if let Some(mut sp) = cur.take() {
            sp.cancel();
        }
        // under the lock: a push that waited for it finds no speaker and queues nothing after this
        self.voice.stop_speaking();
    }

    fn set_on(&self, on: bool) {
        self.on.store(on, Ordering::SeqCst);
        if !on {
            self.stop();
        }
    }

    fn on(&self) -> bool {
        self.on.load(Ordering::SeqCst)
    }
}

/// `GET /api/aloud` → `{"on": true}`.
pub async fn aloud_get(State(s): State<Shared>) -> Res<Json<Value>> {
    Ok(Json(json!({ "on": s.cx.mouth.on() })))
}

/// `PUT /api/aloud` `{"on": false}` → `{"on": false}`; turning it off stops whoever is speaking.
/// A body without `on` (or an `on` that is not true or false) is a 400.
pub async fn aloud_put(State(s): State<Shared>, Body(body): Body<Value>) -> Res<Json<Value>> {
    let Some(on) = body.get("on").and_then(Value::as_bool) else {
        return Err(ApiError::bad("請給 on：true 或 false"));
    };
    s.cx.mouth.set_on(on);
    // kept for the next start (a test state keeps nothing on disk)
    if !s.isolated {
        if let Err(e) = lore_jobs::write_atomic(&aloud_file(&s.cache), if on { b"on" } else { b"off" }) {
            eprintln!("lc-server: 出聲 not kept: {e}");
        }
    }
    Ok(Json(json!({ "on": s.cx.mouth.on() })))
}

/// Where the 「出聲」 switch is kept between starts: this machine's choice, not the author's data.
pub fn aloud_file(cache: &std::path::Path) -> std::path::PathBuf {
    cache.join("aloud")
}

/// The switch as it was left (on when never set).
pub fn aloud_kept(cache: &std::path::Path) -> bool {
    std::fs::read_to_string(aloud_file(cache)).map(|t| t.trim() != "off").unwrap_or(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llm::Models;
    use crate::testkit::{Kit, call};
    use axum::http::StatusCode;
    use lc_core::fake::Fakes;
    use lore_voice::fake::{Call, FakeBackend, FakeControl};
    use lore_voice::{Event, Voice};
    use std::sync::Arc;
    use tokio::sync::broadcast::Receiver;

    /// A mouth over the fake engine (nothing is played, nothing finishes by itself).
    fn mouth() -> (VoiceMouth, FakeControl, Voice) {
        let (fake, ctl) = FakeBackend::new();
        let voice = Voice::new(Box::new(fake));
        (VoiceMouth::new(voice.clone()), ctl, voice)
    }

    /// A seat of the sample meeting that speaks with `voice` at `rate`.
    fn seat(id: &str, voice: &str, rate: f64) -> Seat {
        let mut s = lc_core::sample::meeting().seats.into_iter().find(|s| s.id == id).expect("a sample seat");
        s.role.voice = voice.into();
        s.role.voice_rate = rate;
        s
    }

    /// What the engine was asked to say, in order: `("", text)` for a sentence, `("stop", "")` for a stop.
    fn heard(ctl: &FakeControl) -> Vec<(String, String)> {
        ctl.calls()
            .into_iter()
            .filter_map(|c| match c {
                Call::Speak(_, r) => Some((r.voice, r.text)),
                Call::StopSpeaking => Some(("stop".into(), String::new())),
                _ => None,
            })
            .collect()
    }

    fn sentences(ctl: &FakeControl) -> Vec<String> {
        ctl.calls().into_iter().filter_map(|c| if let Call::Speak(_, r) = c { Some(r.text) } else { None }).collect()
    }

    fn requests(ctl: &FakeControl) -> Vec<lore_voice::SpeakRequest> {
        ctl.calls().into_iter().filter_map(|c| if let Call::Speak(_, r) = c { Some(r) } else { None }).collect()
    }

    fn drain(rx: &mut Receiver<Event>) -> Vec<Event> {
        let mut v = vec![];
        while let Ok(e) = rx.try_recv() {
            v.push(e);
        }
        v
    }

    // ── step 1: a speech, a seat's own voice ───────────────

    #[test]
    fn a_speech_is_pushed_piece_by_piece_and_finished() {
        let (m, ctl, voice) = mouth();
        assert!(m.on(), "the switch starts on");
        m.begin(&seat("expert-1", "", 1.0));
        m.push("嗯，");
        m.push("這題");
        assert!(sentences(&ctl).is_empty(), "no sentence is complete yet");
        m.push("不難。先看");
        assert_eq!(sentences(&ctl), vec!["嗯，這題不難。"]);
        m.push("定義吧！最後");
        m.push("一句");
        assert_eq!(sentences(&ctl), vec!["嗯，這題不難。", "先看定義吧！"], "the unfinished tail waits");
        m.finish();
        assert_eq!(sentences(&ctl), vec!["嗯，這題不難。", "先看定義吧！", "最後一句"], "finish speaks the rest");
        assert!(voice.speaking(), "it plays on after finish");
        // a stray piece after the speech was finished is not taken in
        m.push("多餘。");
        m.finish();
        assert_eq!(sentences(&ctl).len(), 3);
        // finish without a speech, and push without one: nothing
        let (m2, ctl2, _) = mouth();
        m2.push("沒人在講。");
        m2.finish();
        assert!(ctl2.calls().is_empty());
    }

    #[test]
    fn each_seat_uses_its_own_voice_and_rate() {
        let (m, ctl, _) = mouth();
        for (id, voice, rate, text) in [
            ("expert-1", "fake.zh-TW.c", 0.8, "甲說。"),
            ("expert-2", "fake.zh-TW.d", 9.0, "乙說。"),
            ("scribe", "", 1.0, "丙說。"),
            ("user", "fake.zh-TW.c", f64::NAN, "丁說。"),
            ("echo", "", 0.01, "戊說。"),
        ] {
            m.begin(&seat(id, voice, rate));
            m.push(text);
            m.finish();
        }
        let r = requests(&ctl);
        assert_eq!(r.iter().map(|r| r.text.as_str()).collect::<Vec<_>>(), vec!["甲說。", "乙說。", "丙說。", "丁說。", "戊說。"]);
        assert_eq!(r.iter().map(|r| r.voice.as_str()).collect::<Vec<_>>(), vec!["fake.zh-TW.c", "fake.zh-TW.d", "", "fake.zh-TW.c", ""]);
        // lore-voice's own limits: 0.5 to 2.0, a rate that is not a number is 1.0
        assert_eq!(r.iter().map(|r| r.rate).collect::<Vec<_>>(), vec![0.8, lore_voice::RATE.1, 1.0, 1.0, lore_voice::RATE.0]);
        assert!(r.iter().all(|r| r.language == "zh-TW"));
    }

    // ── step 2: one at a time, stop, the switch ────────────

    #[test]
    fn one_seat_at_a_time() {
        let (m, ctl, voice) = mouth();
        let mut rx = voice.subscribe();
        m.begin(&seat("expert-1", "", 1.0));
        m.push("甲的一句。甲沒講完");
        let first = voice.speaking();
        assert!(first);
        // the next seat begins: the first is cut at once, its unfinished tail is never spoken
        m.begin(&seat("expert-2", "", 1.0));
        assert!(!voice.speaking(), "the first one's queue is dropped");
        m.push("乙的一句。");
        m.push("乙的尾巴");
        m.finish();
        assert!(voice.speaking());
        assert_eq!(
            heard(&ctl),
            vec![
                ("".to_string(), "甲的一句。".to_string()),
                ("stop".to_string(), String::new()),
                ("".to_string(), "乙的一句。".to_string()),
                ("".to_string(), "乙的尾巴".to_string()),
            ]
        );
        // what the page hears: the first sentence was cancelled, then the second seat's came
        let ev = drain(&mut rx);
        assert!(ev.contains(&Event::SpeakFinished { id: 1, cancelled: true }), "{ev:?}");
        assert_eq!(ev.iter().filter(|e| **e == Event::Speaking { on: false }).count(), 1, "{ev:?}");
        assert!(ev.iter().filter(|e| **e == Event::Speaking { on: true }).count() == 2, "{ev:?}");
        // a speech that was finished is still playing when the next seat begins: it is cut too
        m.begin(&seat("expert-3", "", 1.0));
        assert!(!voice.speaking());
        assert_eq!(heard(&ctl).last(), Some(&("stop".to_string(), String::new())));
        m.push("丙的一句。");
        m.finish();
        assert_eq!(sentences(&ctl), vec!["甲的一句。", "乙的一句。", "乙的尾巴", "丙的一句。"]);
    }

    #[test]
    fn stop_silences_at_once() {
        let (m, ctl, voice) = mouth();
        let mut rx = voice.subscribe();
        m.begin(&seat("expert-1", "", 1.0));
        m.push("第一句。第二句。還有半句");
        assert!(voice.speaking());
        m.stop();
        assert!(!voice.speaking());
        assert!(ctl.calls().contains(&Call::StopSpeaking));
        let ev = drain(&mut rx);
        assert!(ev.contains(&Event::SpeakFinished { id: 1, cancelled: true }) && ev.contains(&Event::SpeakFinished { id: 2, cancelled: true }), "{ev:?}");
        assert_eq!(ev.last(), Some(&Event::Speaking { on: false }));
        // nothing more is taken in, not even the tail that was waiting
        m.push("之後的句子。");
        m.finish();
        assert_eq!(sentences(&ctl), vec!["第一句。", "第二句。"]);
        assert!(m.on(), "stop is not the switch");
        // the next speech speaks again
        m.begin(&seat("expert-1", "", 1.0));
        m.push("新的一句。");
        m.finish();
        assert_eq!(sentences(&ctl).last().map(String::as_str), Some("新的一句。"));
        // stop works whatever the switch says: something queued elsewhere is silenced too
        m.set_on(false);
        voice.speak(&lore_voice::SpeakRequest { text: "別處的聲音".into(), ..Default::default() }).expect("speak");
        assert!(voice.speaking());
        m.stop();
        assert!(!voice.speaking());
    }

    #[test]
    fn off_means_silent_and_turning_it_off_stops_the_speaker() {
        let (m, ctl, voice) = mouth();
        m.begin(&seat("expert-1", "", 1.0));
        m.push("在說的一句。還沒完");
        assert!(voice.speaking());
        let mut rx = voice.subscribe();
        m.set_on(false);
        assert!(!m.on());
        assert!(!voice.speaking(), "turning it off stops whoever is speaking");
        assert!(drain(&mut rx).contains(&Event::Speaking { on: false }));
        // the speech in progress goes on being handed over but nothing is said
        m.push("後面的一句。");
        m.finish();
        assert_eq!(sentences(&ctl), vec!["在說的一句。"]);
        // off: a new speech says nothing, and does not touch the engine at all
        let before = ctl.calls().len();
        m.begin(&seat("expert-2", "", 1.0));
        m.push("關著的時候。");
        m.finish();
        assert_eq!(ctl.calls().len(), before);
        // turning it on does not restart anything; the next begin speaks
        m.set_on(true);
        assert!(m.on());
        m.push("開了之後的尾巴。");
        m.finish();
        assert_eq!(ctl.calls().len(), before, "nothing restarts by itself");
        m.begin(&seat("expert-2", "", 1.0));
        m.push("這次會出聲。");
        m.finish();
        assert_eq!(sentences(&ctl).last().map(String::as_str), Some("這次會出聲。"));
        // turning it off twice is harmless
        m.set_on(false);
        m.set_on(false);
        assert!(!m.on() && !voice.speaking());
    }

    // ── step 3: no voice at all ────────────────────────────

    #[test]
    fn without_a_voice_nothing_fails() {
        let voice = Voice::unavailable("這裡沒有語音");
        let m = VoiceMouth::new(voice.clone());
        assert!(m.on(), "the switch is still the author's");
        m.begin(&seat("expert-1", "fake.zh-TW.c", 1.2));
        m.push("沒有聲音。還是不會錯");
        m.finish();
        m.stop();
        m.begin(&seat("expert-2", "", 1.0));
        m.push("再來一次。");
        assert!(!voice.speaking());
        m.set_on(false);
        assert!(!m.on());
        m.begin(&seat("expert-1", "", 1.0));
        m.push("關著。");
        m.finish();
        m.set_on(true);
        assert!(m.on());
        m.stop();
    }

    // ── step 4: the switch over HTTP ───────────────────────

    fn kit_with(mouth: Arc<VoiceMouth>) -> Kit {
        Kit::build(Fakes::new(), Models::scripted(&[]), |mut d| {
            d.cx.mouth = mouth;
            d
        })
    }

    #[tokio::test]
    async fn the_switch_reads_and_writes() {
        let (m, ctl, voice) = mouth();
        let m = Arc::new(m);
        let kit = kit_with(m.clone());
        let app = kit.app();
        assert_eq!(call(&app, "GET", "/api/aloud", None).await, (StatusCode::OK, json!({ "on": true })));
        // someone is speaking; turning it off stops them and the answer says so
        m.begin(&seat("expert-1", "", 1.0));
        m.push("正在說的一句。還有後面");
        assert!(voice.speaking());
        assert_eq!(call(&app, "PUT", "/api/aloud", Some(json!({ "on": false }))).await, (StatusCode::OK, json!({ "on": false })));
        assert!(!m.on() && !voice.speaking());
        assert!(ctl.calls().contains(&Call::StopSpeaking));
        assert_eq!(call(&app, "GET", "/api/aloud", None).await, (StatusCode::OK, json!({ "on": false })));
        // and on again
        assert_eq!(call(&app, "PUT", "/api/aloud", Some(json!({ "on": true }))).await, (StatusCode::OK, json!({ "on": true })));
        assert!(m.on());
        assert_eq!(call(&app, "GET", "/api/aloud", None).await, (StatusCode::OK, json!({ "on": true })));
    }

    #[tokio::test]
    async fn a_body_without_on_is_refused() {
        let (m, _, _) = mouth();
        let m = Arc::new(m);
        let kit = kit_with(m.clone());
        let app = kit.app();
        for body in [json!({}), json!({ "off": true }), json!({ "on": "yes" }), json!({ "on": null }), json!([true])] {
            let (status, v) = call(&app, "PUT", "/api/aloud", Some(body.clone())).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
            assert!(v["error"].as_str().is_some_and(|e| !e.is_empty()), "{v}");
        }
        // no body at all
        let (status, _) = call(&app, "PUT", "/api/aloud", None).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(m.on(), "a refused request changes nothing");
        // the same over the default (fake) mouth the kit starts with
        let plain = Kit::new();
        assert_eq!(call(&plain.app(), "PUT", "/api/aloud", Some(json!({}))).await.0, StatusCode::BAD_REQUEST);
        assert_eq!(call(&plain.app(), "GET", "/api/aloud", None).await, (StatusCode::OK, json!({ "on": true })));
    }
}
