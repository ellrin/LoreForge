//! Package V: the seats' voices (docs/l-council.md §0b 語音的做法), over `lore-voice`: a speech is
//! handed over piece by piece and spoken with the seat's own system voice; one seat at a time;
//! silence the moment the author talks; nothing is spoken while 「出聲」 is off.
//!
//! Frozen: the name [`VoiceMouth`], [`VoiceMouth::new`], `impl lc_core::Mouth for VoiceMouth`, and
//! the two handlers (they use `s.cx.mouth`).

use crate::Shared;
use crate::api::{ApiError, Res};
use axum::Json;
use axum::extract::State;
use serde_json::Value;

pub struct VoiceMouth {
    #[allow(dead_code)]
    voice: lore_voice::Voice,
}

impl VoiceMouth {
    pub fn new(voice: lore_voice::Voice) -> VoiceMouth {
        VoiceMouth { voice }
    }
}

/// `GET /api/aloud` → `{"on": true}`.
pub async fn aloud_get(State(_s): State<Shared>) -> Res<Json<Value>> {
    Err(ApiError::todo())
}

/// `PUT /api/aloud` `{"on": false}` → `{"on": false}`; turning it off stops whoever is speaking.
pub async fn aloud_put(State(_s): State<Shared>) -> Res<Json<Value>> {
    Err(ApiError::todo())
}
