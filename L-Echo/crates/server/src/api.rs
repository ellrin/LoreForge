//! The handlers (routes listed in `lib.rs`).

use axum::Json;
use axum::Router;
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use serde_json::{Value, json};

use crate::characters::{self, Character};
use crate::store::{self, SettingsPatch, WindowPatch, WindowState};
use crate::{AppState, DesktopEvent, Shared, chat, llm};

pub fn routes() -> Router<Shared> {
    Router::new()
        .route("/api/health", get(health))
        .route("/prefs.css", get(prefs_css))
        .route("/theme.css", get(theme_css))
        .route("/theme.js", get(theme_js))
        .route("/api/theme", get(theme_get).put(theme_put))
        .route("/api/window", get(window_get).put(window_put))
        .route("/api/settings", get(settings_get).put(settings_put))
        .route("/api/characters", get(characters_list).post(character_new))
        .route("/api/characters/import", post(character_import).layer(DefaultBodyLimit::max(80 << 20)))
        .route("/api/characters/{id}", get(character_get).put(character_put))
        .route("/api/characters/{id}/export", get(character_export))
        .route("/api/characters/{id}/theme", get(theme_get_song).put(theme_put_song).delete(theme_delete_song).layer(DefaultBodyLimit::max(32 << 20)))
        .route("/api/characters/{id}/{kind}/{state}", get(image_get).put(image_put).delete(image_delete).layer(DefaultBodyLimit::max(16 << 20)))
        .route("/api/chat", post(chat_post))
}

fn bad(status: StatusCode, msg: impl Into<String>) -> Response {
    (status, Json(json!({ "error": msg.into() }))).into_response()
}

fn no_store(msg: &str) -> Response {
    bad(StatusCode::SERVICE_UNAVAILABLE, format!("沒有 LoreForge 的 private 資料夾，無法{msg}"))
}

impl AppState {
    /// Change and write the window state (the page's PUT, the desktop app's moves).
    pub fn save_window(&self, p: &WindowPatch) -> Result<WindowState, String> {
        let dir = self.dir.as_ref().ok_or("沒有 private 資料夾")?;
        let _g = self.write.lock().unwrap_or_else(|e| e.into_inner());
        store::set_window(dir, p)
    }

    pub fn window(&self) -> WindowState {
        self.dir.as_deref().map(store::window).unwrap_or_default()
    }

    pub fn settings(&self) -> store::Settings {
        self.dir.as_deref().map(store::settings).unwrap_or_default()
    }

    /// The character to talk as: `wanted`, else the chosen one, else the first.
    pub fn character(&self, wanted: Option<&str>) -> Character {
        let chosen = self.settings().character;
        characters::pick(self.dir.as_deref(), wanted.or(chosen.as_deref()))
    }
}

async fn health(State(s): State<Shared>) -> Json<Value> {
    Json(json!({ "ok": true, "app": crate::config::APP, "character": s.character(None).id, "desktop": s.hook.is_some() }))
}

async fn prefs_css(State(s): State<Shared>) -> impl IntoResponse {
    ([(header::CONTENT_TYPE, "text/css; charset=utf-8"), (header::CACHE_CONTROL, "no-cache")], s.home.prefs().fonts.css())
}

/// The LoreForge themes (commons/ui/theme.css, the same file in every app), compiled in.
async fn theme_css() -> impl IntoResponse {
    ([(header::CONTENT_TYPE, "text/css; charset=utf-8"), (header::CACHE_CONTROL, "no-cache")], lore_home::theme::CSS)
}

/// commons/ui/theme.js with the shared choice in front (first paint has the theme).
async fn theme_js(State(s): State<Shared>) -> impl IntoResponse {
    ([(header::CONTENT_TYPE, "text/javascript; charset=utf-8"), (header::CACHE_CONTROL, "no-cache")], lore_home::theme::script(&s.home))
}

async fn theme_get(State(s): State<Shared>) -> Json<Value> {
    Json(json!({ "theme": s.home.theme() }))
}

async fn theme_put(State(s): State<Shared>, Json(b): Json<Value>) -> Response {
    match s.home.set_theme(b["theme"].as_str().unwrap_or_default()) {
        Ok(t) => Json(json!({ "theme": t })).into_response(),
        Err(e) => bad(StatusCode::BAD_REQUEST, e.to_string()),
    }
}

async fn window_get(State(s): State<Shared>) -> Json<WindowState> {
    Json(s.window())
}

/// `{ x?, y?, expanded?, w?, h? }`: what changes. `expanded` also opens / closes the desktop panel; `w` / `h` (the open window's size) resize it.
async fn window_put(State(s): State<Shared>, body: Option<Json<WindowPatch>>) -> Response {
    let Some(Json(p)) = body else { return bad(StatusCode::BAD_REQUEST, "要送 { x, y, expanded }") };
    if s.dir.is_none() {
        return no_store("記住位置");
    }
    match s.save_window(&p) {
        Ok(w) => {
            if let Some(e) = p.expanded {
                // opened by hand (the bubble, the shortcut): still never over the main area of the app in front
                if e && let Some(r) = s.focus.current() {
                    crate::focus::seat(&s, &r, true);
                }
                s.tell(DesktopEvent::Expanded(e));
            } else if p.w.is_some() || p.h.is_some() {
                let (w, h) = w.size();
                s.tell(DesktopEvent::Size(w, h));
            }
            Json(w).into_response()
        }
        Err(e) => bad(StatusCode::BAD_REQUEST, e),
    }
}

async fn settings_get(State(s): State<Shared>) -> Json<store::Settings> {
    Json(s.settings())
}

/// `{ character?, shortcut? }`; the character must exist ("" = the first one).
async fn settings_put(State(s): State<Shared>, body: Option<Json<SettingsPatch>>) -> Response {
    let Some(Json(p)) = body else { return bad(StatusCode::BAD_REQUEST, "要送 { character, shortcut }") };
    let Some(dir) = s.dir.clone() else { return no_store("儲存設定") };
    if let Some(id) = p.character.as_deref().map(str::trim).filter(|c| !c.is_empty())
        && let Err(e) = characters::load(&dir, id)
    {
        return bad(StatusCode::BAD_REQUEST, format!("沒有這個人物：{id}（{}）", e.lines().next().unwrap_or("")));
    }
    let r = {
        let _g = s.write.lock().unwrap_or_else(|e| e.into_inner());
        store::set_settings(&dir, &p)
    };
    match r {
        Ok(st) => {
            if p.shortcut.is_some() {
                s.tell(DesktopEvent::Shortcut(st.shortcut.clone()));
            }
            Json(st).into_response()
        }
        Err(e) => bad(StatusCode::BAD_REQUEST, e),
    }
}

async fn characters_list(State(s): State<Shared>) -> Json<Value> {
    let mut list = s.dir.as_deref().map(characters::list).unwrap_or_default();
    if list.is_empty() {
        list.push(Character::builtin());
    }
    let chains: serde_json::Map<String, Value> = characters::STATES.iter().map(|st| (st.to_string(), json!(characters::chain(st)))).collect();
    Json(json!({ "characters": list, "current": s.character(None).id, "states": characters::STATES, "chains": chains }))
}

fn store_dir(s: &Shared) -> Result<std::path::PathBuf, Response> {
    s.dir.clone().ok_or_else(|| no_store("儲存人物"))
}

async fn character_get(State(s): State<Shared>, Path(id): Path<String>) -> Response {
    let Some(dir) = s.dir.as_deref() else { return bad(StatusCode::NOT_FOUND, "沒有這個人物") };
    match characters::detail(dir, &id) {
        Ok(d) => Json(d).into_response(),
        Err(e) => bad(StatusCode::NOT_FOUND, e),
    }
}

/// `{ name?, persona?, voice?, voice_rate?, voice_pitch?, theme_loop?, theme_volume?, profile? }`
async fn character_put(State(s): State<Shared>, Path(id): Path<String>, body: Option<Json<characters::MetaPatch>>) -> Response {
    let Some(Json(p)) = body else { return bad(StatusCode::BAD_REQUEST, "要送 { name, persona, voice }") };
    let dir = match store_dir(&s) { Ok(d) => d, Err(r) => return r };
    let _g = s.write.lock().unwrap_or_else(|e| e.into_inner());
    match characters::save_meta(&dir, &id, &p) {
        Ok(d) => Json(d).into_response(),
        Err(e) => bad(StatusCode::BAD_REQUEST, e),
    }
}

/// `{ name }`: a new character, a copy of the public example's.
async fn character_new(State(s): State<Shared>, body: Option<Json<Value>>) -> Response {
    let name = body.as_ref().and_then(|b| b["name"].as_str()).unwrap_or_default().to_string();
    let dir = match store_dir(&s) { Ok(d) => d, Err(r) => return r };
    let template = s.home.example_dir(crate::config::APP).and_then(|d| characters::example_template(&d));
    let _g = s.write.lock().unwrap_or_else(|e| e.into_inner());
    match characters::create(&dir, template.as_deref(), &name) {
        Ok(d) => (StatusCode::CREATED, Json(d)).into_response(),
        Err(e) => bad(StatusCode::BAD_REQUEST, e),
    }
}

/// The theme song, with byte ranges (the WebView's audio player asks for them).
async fn theme_get_song(State(s): State<Shared>, Path(id): Path<String>, req: axum::extract::Request) -> Response {
    let Some((path, mime)) = s.dir.as_deref().and_then(|d| characters::theme(d, &id)) else { return bad(StatusCode::NOT_FOUND, "沒有主題曲") };
    use tower::ServiceExt;
    match tower_http::services::ServeFile::new(&path).oneshot(req).await {
        Ok(mut r) => {
            r.headers_mut().insert(header::CONTENT_TYPE, axum::http::HeaderValue::from_static(mime));
            r.headers_mut().insert(header::CACHE_CONTROL, axum::http::HeaderValue::from_static("no-cache"));
            r.into_response()
        }
        Err(e) => bad(StatusCode::NOT_FOUND, e.to_string()),
    }
}

/// The body is the song itself.
async fn theme_put_song(State(s): State<Shared>, Path(id): Path<String>, body: Bytes) -> Response {
    let dir = match store_dir(&s) { Ok(d) => d, Err(r) => return r };
    let _g = s.write.lock().unwrap_or_else(|e| e.into_inner());
    match characters::save_theme(&dir, &id, &body) {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => bad(StatusCode::BAD_REQUEST, e),
    }
}

async fn theme_delete_song(State(s): State<Shared>, Path(id): Path<String>) -> Response {
    let dir = match store_dir(&s) { Ok(d) => d, Err(r) => return r };
    let _g = s.write.lock().unwrap_or_else(|e| e.into_inner());
    match characters::remove_theme(&dir, &id) {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => bad(StatusCode::NOT_FOUND, e),
    }
}

async fn character_export(State(s): State<Shared>, Path(id): Path<String>) -> Response {
    let Some(dir) = s.dir.as_deref() else { return bad(StatusCode::NOT_FOUND, "沒有這個人物") };
    match characters::export(dir, &id) {
        Ok(zip) => ([(header::CONTENT_TYPE, "application/zip".to_string()), (header::CONTENT_DISPOSITION, format!("attachment; filename=\"{id}.zip\""))], zip).into_response(),
        Err(e) => bad(StatusCode::NOT_FOUND, e),
    }
}

/// The body is a zip (see [`characters::import`]).
async fn character_import(State(s): State<Shared>, body: Bytes) -> Response {
    let dir = match store_dir(&s) { Ok(d) => d, Err(r) => return r };
    let _g = s.write.lock().unwrap_or_else(|e| e.into_inner());
    match characters::import(&dir, &body) {
        Ok(d) => (StatusCode::CREATED, Json(d)).into_response(),
        Err(e) => bad(StatusCode::BAD_REQUEST, e),
    }
}

async fn image_get(State(s): State<Shared>, Path((id, kind, state)): Path<(String, String, String)>) -> Response {
    let found = s.dir.as_deref().and_then(|d| match kind.as_str() {
        characters::AVATAR => characters::avatar(d, &id, &state),
        characters::FULL => characters::full_body(d, &id, &state),
        _ => None,
    });
    picture(found).await
}

/// The body is the picture itself (png, jpg, webp or svg).
async fn image_put(State(s): State<Shared>, Path((id, kind, state)): Path<(String, String, String)>, body: Bytes) -> Response {
    let dir = match store_dir(&s) { Ok(d) => d, Err(r) => return r };
    let _g = s.write.lock().unwrap_or_else(|e| e.into_inner());
    match characters::save_image(&dir, &id, &kind, &state, &body) {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => bad(StatusCode::BAD_REQUEST, e),
    }
}

async fn image_delete(State(s): State<Shared>, Path((id, kind, state)): Path<(String, String, String)>) -> Response {
    let dir = match store_dir(&s) { Ok(d) => d, Err(r) => return r };
    let _g = s.write.lock().unwrap_or_else(|e| e.into_inner());
    match characters::remove_image(&dir, &id, &kind, &state) {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => bad(StatusCode::NOT_FOUND, e),
    }
}

async fn picture(found: Option<(std::path::PathBuf, &'static str)>) -> Response {
    let Some((path, mime)) = found else { return bad(StatusCode::NOT_FOUND, "沒有這張人物圖") };
    match tokio::fs::read(&path).await {
        Ok(bytes) => ([(header::CONTENT_TYPE, mime), (header::CACHE_CONTROL, "no-cache"), (header::CONTENT_SECURITY_POLICY, "default-src 'none'; style-src 'unsafe-inline'; sandbox")], bytes).into_response(),
        Err(e) => bad(StatusCode::NOT_FOUND, e.to_string()),
    }
}

async fn chat_post(State(s): State<Shared>, body: Option<Json<chat::ChatBody>>) -> Response {
    let Some(Json(b)) = body else { return bad(StatusCode::BAD_REQUEST, "要送 { messages, character }") };
    let last = b.messages.iter().rev().find(|t| t.role == "user").map(|t| t.text.trim().to_string()).unwrap_or_default();
    // 朗讀回覆: the reply is spoken sentence by sentence as it streams (a new reply stops the old one)
    let speaker_for = |c: &crate::characters::Character| {
        (b.speak && s.voice.available()).then(|| {
            s.voice.stop_speaking();
            s.voice.speaker_from(crate::voice::template(c))
        })
    };
    // 「好」 to the offer the page still shows: the app is opened, no model is asked
    if let Some(p) = b.open.as_ref().filter(|_| crate::open::answer(&last) == Some(true)) {
        return match crate::open::go(&s, p).await {
            Ok(name) => chat::fixed(vec![("opened", json!({ "app": p.app, "name": name }))], format!("{name} 開了。"), speaker_for(&s.character(b.character.as_deref()))).into_response(),
            Err(e) => bad(StatusCode::INTERNAL_SERVER_ERROR, e),
        };
    }
    // a sentence that means another Lore app: L-Echo asks whether to open it (a sentence for a
    // function of the app in front only when it names the app; such a turn is not handed to that app;
    // the same for a turn about selected text and for the answer to a quiz)
    let about_else = b.app.is_some() || b.selection.as_ref().is_some_and(|x| !x.text.trim().is_empty()) || b.kb.as_ref().is_some_and(|k| k.quiz.is_some());
    let said: Vec<String> = b.messages.iter().filter(|t| t.role == "user").map(|t| t.text.trim().to_string()).filter(|t| !t.is_empty()).collect();
    let offer = crate::open::plan(&s, &said, &b.asked, about_else).await;
    // his cards, not the document in front: 「考我一張卡」 after reading a paper went to the paper's helper
    let cards = b.kb.as_ref().is_some_and(|k| k.quiz.is_some()) || crate::kbctx::names_cards(&last);
    if let (None, Some(app)) = (&offer, b.app.as_ref().filter(|_| !cards)) {
        return app_chat(&s, &b, &app.function).await;
    }
    let focus_now = s.focus.current();
    let messages = match chat::transcript_for_app(&b.messages, focus_now.as_ref().map(|f| f.app.as_str())) {
        Ok(m) => m,
        Err(e) => return bad(StatusCode::BAD_REQUEST, e),
    };
    let character = s.character(b.character.as_deref());
    // the author's files (L-Shelf, while it runs): a turn that carries a file a cloud model may not
    // read (anything but papers and slides) is answered on this machine when a local model can
    // a Word or text file's name goes to no model: the question in fixed words
    if let Some(o) = offer.as_ref().filter(|o| o.private) {
        return chat::fixed(vec![("open", json!(o))], o.ask.clone(), speaker_for(&character)).into_response();
    }
    let found = if offer.is_none() && s.shelf.load(std::sync::atomic::Ordering::Relaxed) { crate::shelfctx::lookup(&last).await } else { None };
    let mut route = match s.llm.route(llm::TASK_CHAT, b.engine.as_deref()).await {
        Ok(r) => r,
        // no model: the question in fixed words, the button still works
        Err(_) if offer.is_some() => {
            let o = offer.expect("checked");
            let ask = o.ask.clone();
            return chat::fixed(vec![("open", json!(o))], ask, speaker_for(&character)).into_response();
        }
        Err(payload) => return (StatusCode::SERVICE_UNAVAILABLE, Json(payload)).into_response(),
    };
    // only a model on this machine may get the names of files a cloud model may not read
    let is_local = |r: &lore_llm::Route| !llm::is_cloud(&r.model);
    // papers and slide decks may go to a cloud model (author, 2026-11-13); anything else found → local
    if found.as_ref().is_some_and(|f| !f.cloud_ok()) && !is_local(&route) && let Ok(r) = s.llm.route(llm::TASK_CHAT, Some("local")).await {
        route = r;
    }
    // L-Chron's numbers for a question about progress / today / deadlines: project and milestone
    // names may go to a cloud model too (author, 2026-12-02)
    // (「確認 xx 時程」 answers from them first, whatever its other words)
    let today = if offer.as_ref().is_some_and(|o| o.progress) { crate::chronctx::today_context(&s).await } else { crate::chronctx::context_for(&s, &last).await };
    // an offer turn is about the app, not about his cards
    let kb = offer.is_none().then(|| crate::kbctx::Pre::new(&s, &b.messages, b.kb.clone()));
    let speaker = speaker_for(&character);
    let local = is_local(&route);
    let shelf = found.map(|f| crate::shelfctx::Pre::new(f, local));
    let paper = if offer.is_none()
        && b.kb.as_ref().is_none_or(|k| k.quiz.is_none())
        && focus_now.as_ref().is_none_or(|f| !f.functions.iter().any(|x| x.kind == lore_shell::focus::Kind::Talk))
    {
        crate::paper::request(&s, &messages, b.selection.as_ref())
    } else { None };
    let mut req = paper.unwrap_or_else(|| chat::request(&character, chat::with_selection(messages, b.selection.as_ref())));
    if let Some(note) = chat::transition_note(
        &b.messages,
        focus_now.as_ref().map(|f| f.app.as_str()),
        focus_now.as_ref().map(|f| f.name.as_str()),
        focus_now.as_ref().map(|f| f.title.as_str()),
    ) {
        req.system.push_str("\n\n");
        req.system.push_str(&note);
    }
    if !today.is_empty() {
        req.system.push_str("\n\n");
        req.system.push_str(&today);
    }
    // where the research stands, when the turn is about one
    let (st, meant, sentences) = (s.clone(), offer.as_ref().and_then(|o| o.research.clone()), said);
    let line = tokio::task::spawn_blocking(move || match meant {
        Some(pid) => crate::research::line_of(&st, &pid),
        None => crate::research::line(&st, &sentences),
    });
    if let Ok(Some(line)) = line.await {
        req.system.push_str("\n\n");
        req.system.push_str(&line);
    }
    if let Some(o) = &offer {
        req.system.push_str("\n\n");
        req.system.push_str(&o.note(o.progress && !today.is_empty()));
    }
    chat::stream_as(route, req, kb, shelf, speaker, None, false, None, offer).into_response()
}

/// A turn for a function of the app in front: its brief replaces the page's transcript, the
/// selection block and the brevity rule; the finished reply goes back to the app.
async fn app_chat(s: &Shared, b: &chat::ChatBody, function: &str) -> Response {
    if b.messages.iter().any(|t| t.text.trim().chars().count() > chat::MAX_CHARS) {
        return bad(StatusCode::BAD_REQUEST, format!("訊息太長（最多 {} 字）", chat::MAX_CHARS));
    }
    let question = b.messages.iter().rev().find(|t| t.role == "user").map(|t| t.text.trim().to_string()).unwrap_or_default();
    // the selection counts only when the app in front handed it over
    let front = s.focus.current().map(|r| r.app);
    let same = front.is_some() && s.selection.current().map(|r| r.app) == front;
    let selection = if same { b.selection.as_ref() } else { None };
    let (report, mut brief) = match crate::focus::brief(s, function, selection, &question).await {
        Ok(x) => x,
        Err(r) => return crate::focus::refusal(r),
    };
    // an app that keeps no turns: without these 「考我」 was followed by an answer L-Echo could not place
    if brief.persona && brief.history.is_empty() {
        brief.history = chat::same_document(&b.messages, &report.app, &report.title);
    }
    let character = s.character(b.character.as_deref());
    let mut req = match chat::app_request(&character, &brief) {
        Ok(r) => r,
        Err(e) => return bad(StatusCode::BAD_REQUEST, e),
    };
    if let Some(note) = chat::cross_app_note(&b.messages, &report.app, &report.name, &report.title) {
        req.system.push_str("\n\n");
        req.system.push_str(&note);
    }
    let route = match s.llm.route(llm::TASK_CHAT, b.engine.as_deref()).await {
        Ok(r) => r,
        Err(payload) => return (StatusCode::SERVICE_UNAVAILABLE, Json(payload)).into_response(),
    };
    let speaker = (b.speak && s.voice.available()).then(|| {
        s.voice.stop_speaking();
        s.voice.speaker_from(crate::voice::template(&character))
    });
    let state = s.clone();
    // a newer draft replaces the one still waiting; a question he asks meanwhile leaves it (the
    // box with his changes is still on screen, and 存成註記 must still find it)
    let draft = brief.draft;
    if draft {
        s.focus.drop_pending();
    }
    // a draft waits for his confirmation (`POST /api/focus/keep`), never handed back by itself; so
    // does a reply the model began with the brief's mark (he asked, in any words, for something to
    // be kept): it is then kept under the brief's `draft_record`
    let mark = Some(brief.draft_mark.clone()).filter(|m| !m.trim().is_empty() && !draft);
    let (plain, marked) = (brief.record.clone(), if brief.draft_record.is_null() { brief.record.clone() } else { brief.draft_record.clone() });
    let (function, message) = (function.to_string(), brief.message.clone());
    let after: chat::After = Box::new(move |engine, answer, is_draft| {
        if is_draft {
            state.focus.drop_pending();
            state.focus.hold(crate::focus::Pending { report, function, record: if draft { plain } else { marked }, message, engine });
        } else {
            let done = lore_shell::focus::TurnDone { function, doc: report.doc.clone(), record: plain, question: message, answer, engine };
            tokio::spawn(async move { state.focus.record(report, done).await });
        }
    });
    // L-Echo's own knowledge-base step (cards in the prompt, 記住這個, 考我) is not part of an app's turn: the app's rules stand alone
    chat::stream_as(route, req, None, None, speaker, Some(after), draft, mark, None).into_response()
}
