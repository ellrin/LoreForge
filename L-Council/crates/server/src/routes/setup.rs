//! Package K: setting up a meeting (docs/l-council.md §5.3, §6.1 首頁): the topics, the suggested
//! seats (`lc-suggest`), the roles and their pictures, and creating the meeting with its 會前閱讀.
//!
//! Frozen: the handler names below and the JSON of each route as written in its comment. The
//! role files are read with [`lc_core::roles`] from `<data>/roles`.

use crate::Shared;
use crate::api::{ApiError, Body, Res};
use crate::llm::{self, Ask};
use axum::Json;
use axum::extract::{Path, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use lc_core::{Cloud, Error, Meeting, RoleKind, Seat, Topic, roles, text};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeMap;

/// A seat's name is at most this many characters (a role's `name`).
const NAME_MAX: usize = 4;
/// A meeting has this many experts, no fewer and no more.
const EXPERTS: std::ops::RangeInclusive<usize> = 2..=4;

/// `GET /api/topics` → `{"topics": [Topic]}`: the papers of L-Paper (`s.cx.paper.list()`).
pub async fn topics(State(s): State<Shared>) -> Res<Json<Value>> {
    match s.cx.paper.list().await {
        Ok(topics) => Ok(Json(json!({ "topics": topics }))),
        Err(Error::Unavailable(_)) => Err(ApiError::unavailable("連不到 L-Paper。請先打開 L-Paper，再重新整理。")),
        Err(e) => Err(e.into()),
    }
}

#[derive(Deserialize)]
pub struct SuggestIn {
    topic: Topic,
    #[serde(default)]
    purpose: String,
}

/// What the model is asked for: `{experts: [{name, field, why}]}`.
fn suggest_schema() -> Value {
    json!({
        "type": "object",
        "properties": {
            "experts": {
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": {
                        "name": {"type": "string"},
                        "field": {"type": "string"},
                        "why": {"type": "string"}
                    },
                    "required": ["name", "field"]
                }
            }
        },
        "required": ["experts"]
    })
}

const SUGGEST_SYSTEM: &str = "你是論文討論會的召集人。依論文的題目與作者的目的，建議 2 到 4 位領域專家來開會。\n\
規則：\n\
- 每位專家的領域彼此不同，不要重複。\n\
- name：這位專家的簡稱，最多 4 個字（例如「微氣候」）。\n\
- field：這位專家的領域，一個短語。\n\
- why：一句話，說明這個目的為什麼需要這個領域。\n\
- 全部用繁體中文，只回 JSON。";

/// The model's answer as the experts of the reply: entries without a name or a field are dropped,
/// a name is cut to its first [`NAME_MAX`] characters, a field already there is dropped, and at
/// most 4 are kept. May be fewer than 2; the caller says so.
fn clean_experts(answer: &Value) -> Vec<Value> {
    let text_of = |e: &Value, key: &str| e[key].as_str().map(|t| t.trim().to_string()).unwrap_or_default();
    let mut seen: Vec<String> = Vec::new();
    let mut out = Vec::new();
    for e in answer["experts"].as_array().into_iter().flatten() {
        let (name, field, why) = (text_of(e, "name"), text_of(e, "field"), text_of(e, "why"));
        if name.is_empty() || field.is_empty() {
            continue;
        }
        let key: String = field.chars().filter(|c| !c.is_whitespace()).flat_map(char::to_lowercase).collect();
        if seen.contains(&key) {
            continue;
        }
        seen.push(key);
        let name: String = name.chars().take(NAME_MAX).collect();
        out.push(json!({ "name": name, "field": field, "why": why }));
        if out.len() == *EXPERTS.end() {
            break;
        }
    }
    out
}

fn unprocessable(msg: impl Into<String>) -> ApiError {
    ApiError { status: StatusCode::UNPROCESSABLE_ENTITY, body: json!({ "error": msg.into() }) }
}

/// `POST /api/suggest` `{"topic": Topic, "purpose": "…"}` → `{"experts": [{"name": "微氣候",
/// "field": "都市微氣候", "why": "…", "cloud": {"model": "sonnet", "effort": "high"}}]}`: 2 to 4
/// experts, names of at most 4 characters. `cloud` is the expert role's own (the menu's starting
/// value, the default when the role file says nothing), the same for every expert.
pub async fn suggest(State(s): State<Shared>, Body(b): Body<SuggestIn>) -> Res<Json<Value>> {
    if b.topic.doc.trim().is_empty() {
        return Err(ApiError::bad("請先選一篇論文。"));
    }
    let title = if b.topic.title.trim().is_empty() { b.topic.doc.trim() } else { b.topic.title.trim() };
    let purpose = if b.purpose.trim().is_empty() { "（作者沒有寫）" } else { b.purpose.trim() };
    let ask = Ask::new(SUGGEST_SYSTEM, format!("論文：{title}\n目的：{purpose}")).json(suggest_schema());
    let answer = s.models.json(llm::task::SUGGEST, &ask).await.map_err(|e| ApiError::unavailable(format!("現在沒有可用的模型，請自己挑選專家。（{e}）")))?;
    let mut experts = clean_experts(&answer);
    if experts.len() < *EXPERTS.start() {
        return Err(unprocessable(format!("模型只建議了 {} 位專家，至少要 {} 位。請再試一次，或自己輸入專家。", experts.len(), EXPERTS.start())));
    }
    let cloud = serde_json::to_value(expert_cloud(&s)).unwrap_or(Value::Null);
    for e in &mut experts {
        e["cloud"] = cloud.clone();
    }
    Ok(Json(json!({ "experts": experts })))
}

/// The cloud model of the expert role (the one `roles::seats` makes every expert seat from), or
/// the default when there is no expert role.
fn expert_cloud(s: &Shared) -> Cloud {
    let (role_files, _) = roles::load(&s.data.join("roles"));
    role_files.into_iter().find(|r| r.kind == RoleKind::Expert).map(|r| r.cloud).unwrap_or_default()
}

/// `GET /api/roles` → `{"roles": [Role], "warnings": ["…"]}`.
pub async fn roles(State(s): State<Shared>) -> Res<Json<Value>> {
    let (roles, warnings) = roles::load(&s.data.join("roles"));
    Ok(Json(json!({ "roles": roles, "warnings": warnings })))
}

/// The content type of a picture by its extension.
fn mime_of(path: &std::path::Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()).map(|e| e.to_ascii_lowercase()).as_deref() {
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("webp") => "image/webp",
        _ => "application/octet-stream",
    }
}

/// `GET /api/roles/{id}/picture` → the role's own picture as it is; 404 when it has none (the
/// page then draws the default icon of the kind).
pub async fn picture(State(s): State<Shared>, Path(id): Path<String>) -> Res<Response> {
    let path = roles::picture(&s.data.join("roles"), &id).ok_or_else(|| ApiError::not_found(format!("角色 {id} 沒有自訂的圖")))?;
    let bytes = tokio::fs::read(&path).await.map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => ApiError::not_found(format!("角色 {id} 沒有自訂的圖")),
        _ => ApiError::internal(format!("讀不到角色 {id} 的圖：{e}")),
    })?;
    Ok(([(header::CONTENT_TYPE, mime_of(&path)), (header::CACHE_CONTROL, "no-cache")], bytes).into_response())
}

#[derive(Deserialize)]
pub struct ExpertIn {
    name: String,
    #[serde(default)]
    field: String,
    /// The cloud model of this expert's seat; a missing key of it is the default, a missing
    /// `cloud` leaves the expert role's own.
    #[serde(default)]
    cloud: Option<Cloud>,
}

#[derive(Deserialize)]
pub struct CreateIn {
    topic: Topic,
    #[serde(default)]
    purpose: String,
    experts: Vec<ExpertIn>,
    /// The cloud model of a seat by seat id (`scribe`, `search`, `user`, `echo`, `expert-1`…).
    #[serde(default)]
    clouds: BTreeMap<String, Cloud>,
}

/// Puts the cloud models the author chose into the seats' roles: first each expert's own
/// `cloud`, then `clouds` by seat id (which wins when both name one seat). A seat id the meeting
/// does not have, or a cloud that cannot be one, is a 400 that names it; the seats are only
/// meant to be used when this returns `Ok`.
fn choose_clouds(seats: &mut [Seat], experts: &[ExpertIn], clouds: &BTreeMap<String, Cloud>) -> Result<(), ApiError> {
    let mut chosen: Vec<(String, Cloud)> = Vec::new();
    for (i, e) in experts.iter().enumerate() {
        if let Some(c) = &e.cloud {
            chosen.push((format!("expert-{}", i + 1), c.clone()));
        }
    }
    chosen.extend(clouds.iter().map(|(id, c)| (id.clone(), c.clone())));
    for (id, cloud) in chosen {
        let Some(seat) = seats.iter_mut().find(|x| x.id == id) else {
            let ids: Vec<&str> = seats.iter().map(|x| x.id.as_str()).collect();
            return Err(ApiError::bad(format!("這場會議沒有「{id}」這個座位。座位有：{}。", ids.join("、"))));
        };
        let cloud = Cloud { model: cloud.model.trim().to_string(), ..cloud };
        if !cloud.valid() {
            return Err(ApiError::bad(format!("{} 的雲端模型寫錯了：{}", seat.role.name, roles::CLOUD_ALLOWED)));
        }
        seat.role.cloud = cloud;
    }
    Ok(())
}

/// `POST /api/meetings` `{"topic": Topic, "purpose": "…", "experts": [{"name", "field", "cloud"?:
/// {"model", "effort"}}], "clouds"?: {"<seat id>": {"model", "effort"}}}` →
/// `{"meeting": Meeting, "job": "<id>"}`: the meeting is created in the store with its seats
/// ([`lc_core::roles::seats`]) and its 會前閱讀 job is started (`s.jobs`, params `{"meeting": id}`).
///
/// Every seat's `role.cloud` is what the author chose here: an expert's `cloud`, or the seat's
/// entry in `clouds`; with neither, the role file's own (Sonnet, high when it says nothing). A
/// `cloud` that lacks a key has the default for it. A seat id that is not in the meeting, or a
/// cloud that is not a model name with `low`, `medium` or `high`, is a 400 and nothing is made.
pub async fn create(State(s): State<Shared>, Body(b): Body<CreateIn>) -> Res<Json<Value>> {
    if b.topic.doc.trim().is_empty() {
        return Err(ApiError::bad("請先選一篇論文。"));
    }
    if !EXPERTS.contains(&b.experts.len()) {
        return Err(ApiError::bad(format!("專家要 {} 到 {} 位。", EXPERTS.start(), EXPERTS.end())));
    }
    let experts: Vec<(String, String)> = b.experts.iter().map(|e| (e.name.trim().to_string(), e.field.trim().to_string())).collect();
    if experts.iter().any(|(name, _)| !(1..=NAME_MAX).contains(&name.chars().count())) {
        return Err(ApiError::bad(format!("專家的名字要 1 到 {NAME_MAX} 個字。")));
    }

    let (role_files, _) = roles::load(&s.data.join("roles"));
    let mut seats = roles::seats(&role_files, &experts);
    if seats.iter().filter(|x| x.role.kind == RoleKind::Expert).count() != experts.len() {
        return Err(ApiError::conflict("找不到專家角色（roles 資料夾裡沒有 kind 是 expert 的角色）。請先補上。"));
    }
    if let Some(dup) = seats.iter().enumerate().find(|(i, x)| seats[..*i].iter().any(|y| y.id == x.id)).map(|(_, x)| x.id.clone()) {
        return Err(ApiError::conflict(format!("兩個座位的代號重複：{dup}。請改角色資料夾的名稱。")));
    }
    choose_clouds(&mut seats, &b.experts, &b.clouds)?;

    let id = text::new_id("m");
    let title = if b.topic.title.trim().is_empty() { b.topic.doc.trim() } else { b.topic.title.trim() };
    let job = s.jobs.create(json!({ "meeting": id }), true, title).map_err(|e| ApiError::internal(format!("無法建立會前閱讀：{e}")))?;
    // `Jobs::create` runs the job at once, but its first stage reads the meeting, which is not
    // stored yet: hold it until the meeting is there, then run it from the start.
    s.jobs.stop(&job).await;
    let meeting = Meeting { id, topic: b.topic, purpose: b.purpose.trim().to_string(), seats, created: text::now(), prep: Some(job.id.clone()) };
    if let Err(e) = s.cx.store.create(&meeting) {
        if let Err(why) = s.jobs.delete(&job) {
            eprintln!("lc-server: 會前閱讀 {} 沒有刪掉：{why}", job.id);
        }
        return Err(e.into());
    }
    s.jobs.start(&job);
    Ok(Json(json!({ "meeting": meeting, "job": job.id })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llm::Models;
    use crate::testkit::{Kit, call};
    use async_trait::async_trait;
    use lc_core::fake::Fakes;
    use lc_core::*;
    use std::sync::Arc;

    /// Role folders of the five kinds (and a picture for the expert) in the kit's data folder.
    fn write_roles(kit: &Kit) {
        let dir = kit.shared.data.join("roles");
        for (id, toml) in [
            ("scribe", "name = \"書記\"\nkind = \"scribe\"\n"),
            ("search", "name = \"搜尋\"\nkind = \"search\"\nweb = true\n"),
            ("expert", "name = \"專家\"\nkind = \"expert\"\ntraits = \"從自己的領域看，先講最重要的一點。\"\n"),
            ("user", "name = \"使用者\"\nkind = \"user\"\n"),
            ("echo", "name = \"echo\"\nkind = \"echo\"\nedits = true\n"),
        ] {
            std::fs::create_dir_all(dir.join(id)).unwrap();
            std::fs::write(dir.join(id).join("role.toml"), toml).unwrap();
        }
    }

    /// A request with its headers kept (the kit's helpers keep only status and body).
    async fn raw(app: &axum::Router, uri: &str) -> (StatusCode, axum::http::HeaderMap, Vec<u8>) {
        use tower::ServiceExt;
        let res = app.clone().oneshot(axum::http::Request::get(uri).body(axum::body::Body::empty()).unwrap()).await.unwrap();
        let (status, headers) = (res.status(), res.headers().clone());
        (status, headers, axum::body::to_bytes(res.into_body(), 1 << 20).await.unwrap().to_vec())
    }

    fn topic() -> Value {
        json!({"app": "pc", "doc": "street-trees", "title": "行道樹對街道氣溫的影響"})
    }

    /// L-Paper is not open.
    struct NoPaper;

    #[async_trait]
    impl Paper for NoPaper {
        async fn figure(&self, _: &str, _: &str) -> lc_core::Result<lc_core::Picture> {
            Err(Error::Unavailable("連不上".into()))
        }
        async fn list(&self) -> lc_core::Result<Vec<Topic>> {
            Err(Error::Unavailable("連不上".into()))
        }
        async fn read(&self, _: &str) -> lc_core::Result<PaperDoc> {
            Err(Error::Unavailable("連不上".into()))
        }
        async fn propose(&self, _: &Rewrite) -> lc_core::Result<Proposal> {
            Err(Error::Unavailable("連不上".into()))
        }
        async fn apply(&self, _: &str, _: &Proposal) -> lc_core::Result<Proposal> {
            Err(Error::Unavailable("連不上".into()))
        }
        async fn undo(&self, _: &str, _: &Proposal) -> lc_core::Result<Proposal> {
            Err(Error::Unavailable("連不上".into()))
        }
    }

    // ── topics, roles, pictures ──

    #[tokio::test]
    async fn topics_come_from_l_paper() {
        let kit = Kit::new();
        let (status, body) = call(&kit.app(), "GET", "/api/topics", None).await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(body["topics"], json!([topic()]));

        let down = Kit::build(Fakes::new(), Models::scripted(&[]), |mut d| {
            d.cx.paper = Arc::new(NoPaper);
            d
        });
        let (status, body) = call(&down.app(), "GET", "/api/topics", None).await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert!(body["error"].as_str().unwrap().contains("打開 L-Paper"), "{body}");
    }

    #[tokio::test]
    async fn roles_are_listed_with_what_was_left_out() {
        let kit = Kit::new();
        // no roles folder at all: nothing, and nothing to warn about
        let (status, body) = call(&kit.app(), "GET", "/api/roles", None).await;
        assert_eq!((status, &body["roles"], &body["warnings"]), (StatusCode::OK, &json!([]), &json!([])));

        write_roles(&kit);
        let dir = kit.shared.data.join("roles");
        std::fs::create_dir_all(dir.join("long")).unwrap();
        std::fs::write(dir.join("long").join("role.toml"), "name = \"名字太長了\"\nkind = \"user\"\n").unwrap();
        std::fs::write(dir.join("expert").join("picture.png"), b"png").unwrap();
        let (status, body) = call(&kit.app(), "GET", "/api/roles", None).await;
        assert_eq!(status, StatusCode::OK);
        let ids: Vec<&str> = body["roles"].as_array().unwrap().iter().map(|r| r["id"].as_str().unwrap()).collect();
        assert_eq!(ids, ["echo", "expert", "scribe", "search", "user"]);
        let expert = &body["roles"][1];
        assert_eq!((expert["name"].as_str(), expert["kind"].as_str(), expert["picture"].as_str()), (Some("專家"), Some("expert"), Some("picture.png")));
        assert!(body["roles"][0].get("picture").is_none(), "a role without a picture has no picture field");
        assert_eq!(body["roles"][3]["web"], true);
        assert!(body["roles"].as_array().unwrap().iter().all(|r| r["cloud"] == json!({"model": "sonnet", "effort": "high"})), "every role carries its cloud: {body}");
        let warnings = body["warnings"].as_array().unwrap();
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        assert!(warnings[0].as_str().unwrap().contains("long"));
    }

    #[tokio::test]
    async fn a_role_without_a_picture_is_404_and_with_one_is_served() {
        let kit = Kit::new();
        write_roles(&kit);
        let dir = kit.shared.data.join("roles");
        let bytes = [0x89u8, b'P', b'N', b'G', 0, 1, 2, 255];
        std::fs::write(dir.join("expert").join("picture.png"), bytes).unwrap();
        std::fs::write(dir.join("echo").join("picture.webp"), b"RIFFxxxxWEBP").unwrap();
        std::fs::write(dir.join("user").join("picture.jpeg"), b"jpeg").unwrap();
        let app = kit.app();

        let (status, headers, body) = raw(&app, "/api/roles/expert/picture").await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(headers[header::CONTENT_TYPE], "image/png");
        assert_eq!(headers[header::CACHE_CONTROL], "no-cache");
        assert_eq!(body, bytes, "the picture is served as it is");
        assert_eq!(raw(&app, "/api/roles/echo/picture").await.1[header::CONTENT_TYPE], "image/webp");
        assert_eq!(raw(&app, "/api/roles/user/picture").await.1[header::CONTENT_TYPE], "image/jpeg");

        // no picture, no such role, an id that is not an id
        for uri in ["/api/roles/scribe/picture", "/api/roles/nobody/picture", "/api/roles/Expert/picture", "/api/roles/..%2Fexpert/picture", "/api/roles/-x/picture"] {
            let (status, body) = call(&app, "GET", uri, None).await;
            assert_eq!(status, StatusCode::NOT_FOUND, "{uri}");
            assert!(body["error"].is_string(), "{uri}: {body}");
        }
    }

    // ── suggest ──

    fn reply(experts: &[(&str, &str)]) -> String {
        json!({"experts": experts.iter().map(|(n, f)| json!({"name": n, "field": f, "why": "因為需要"})).collect::<Vec<_>>()}).to_string()
    }

    fn suggest_body() -> Value {
        json!({"topic": topic(), "purpose": "投稿前把論點再檢查一次"})
    }

    fn kit_suggesting(replies: &[&str]) -> Kit {
        Kit::with(Fakes::new(), Models::scripted(&[(llm::task::SUGGEST, replies)]))
    }

    #[tokio::test]
    async fn suggest_gives_two_to_four_experts_with_short_names() {
        let five = reply(&[("微氣候", "都市微氣候"), ("植物", "植物生理"), ("設計", "都市設計"), ("統計", "空間統計"), ("健康", "公共衛生")]);
        let kit = kit_suggesting(&[&five]);
        let (status, body) = call(&kit.app(), "POST", "/api/suggest", Some(suggest_body())).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let experts = body["experts"].as_array().unwrap();
        assert_eq!(experts.len(), 4, "more than four: the first four");
        assert_eq!(experts[0], json!({"name": "微氣候", "field": "都市微氣候", "why": "因為需要", "cloud": {"model": "sonnet", "effort": "high"}}));
        assert_eq!(experts[3]["name"], "統計");
        assert!(experts.iter().all(|e| e["name"].as_str().unwrap().chars().count() <= 4));

        // one call, on the right task, in JSON, asking for 2 to 4 experts with the topic and purpose
        let sent = kit.shared.models.sent();
        assert_eq!(sent.len(), 1);
        let (task, ask) = &sent[0];
        assert_eq!(task, llm::task::SUGGEST);
        assert!(ask.schema.as_ref().unwrap()["properties"]["experts"].is_object());
        assert!(ask.system.contains("2 到 4") && ask.system.contains("4 個字"), "{}", ask.system);
        assert!(ask.user.contains("行道樹對街道氣溫的影響") && ask.user.contains("投稿前把論點再檢查一次"), "{}", ask.user);

        // two and three are fine as they are
        let kit = kit_suggesting(&[&reply(&[("微氣候", "都市微氣候"), ("植物", "植物生理")])]);
        let (status, body) = call(&kit.app(), "POST", "/api/suggest", Some(suggest_body())).await;
        assert_eq!((status, body["experts"].as_array().unwrap().len()), (StatusCode::OK, 2));
    }

    #[tokio::test]
    async fn a_long_name_is_cut_and_a_thin_answer_is_refused() {
        // padded, long, without a name, without a field, a repeated field (any case, any spacing)
        let messy = json!({"experts": [
            {"name": "  微氣候與熱環境  ", "field": " 都市微氣候 ", "why": " 看溫度 "},
            {"name": "", "field": "植物生理", "why": "x"},
            {"name": "植物", "field": "   ", "why": "x"},
            {"name": "重複", "field": "都市  微氣候", "why": "x"},
            {"name": "Heat", "field": "Urban Heat", "why": "x"},
            {"name": "HEAT2", "field": "urban heat", "why": "x"},
            {"name": "設計", "field": "都市設計"}
        ]})
        .to_string();
        let kit = kit_suggesting(&[&messy]);
        let (status, body) = call(&kit.app(), "POST", "/api/suggest", Some(suggest_body())).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        assert_eq!(
            body["experts"],
            json!([
                {"name": "微氣候與", "field": "都市微氣候", "why": "看溫度", "cloud": {"model": "sonnet", "effort": "high"}},
                {"name": "Heat", "field": "Urban Heat", "why": "x", "cloud": {"model": "sonnet", "effort": "high"}},
                {"name": "設計", "field": "都市設計", "why": "", "cloud": {"model": "sonnet", "effort": "high"}}
            ])
        );

        // an answer that does not fit the shape at all: no usable model, said as such
        let kit = kit_suggesting(&[&json!({"experts": [{"name": 7, "field": "數字"}]}).to_string()]);
        let (status, body) = call(&kit.app(), "POST", "/api/suggest", Some(suggest_body())).await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE, "{body}");
        assert!(body["error"].as_str().unwrap().contains("自己挑選專家"));

        // fewer than two left: refused, and the line says what to do
        for thin in [reply(&[("微氣候", "都市微氣候")]), reply(&[("微氣候", "都市微氣候"), ("重複", "都市微氣候")]), reply(&[])] {
            let kit = kit_suggesting(&[&thin]);
            let (status, body) = call(&kit.app(), "POST", "/api/suggest", Some(suggest_body())).await;
            assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{thin}");
            let line = body["error"].as_str().unwrap();
            assert!(line.contains("再試一次") && line.contains("自己輸入"), "{line}");
        }

        // no paper chosen
        let kit = kit_suggesting(&[&reply(&[("甲", "一"), ("乙", "二")])]);
        let body = json!({"topic": {"app": "pc", "doc": "  ", "title": ""}, "purpose": "x"});
        assert_eq!(call(&kit.app(), "POST", "/api/suggest", Some(body)).await.0, StatusCode::BAD_REQUEST);
        assert!(kit.shared.models.sent().is_empty(), "no model call without a paper");
    }

    #[tokio::test]
    async fn without_a_model_it_says_to_pick_by_hand() {
        let kit = Kit::new();
        let (status, body) = call(&kit.app(), "POST", "/api/suggest", Some(suggest_body())).await;
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert!(body["error"].as_str().unwrap().contains("自己挑選專家"), "{body}");
    }

    // ── create ──

    fn create_body() -> Value {
        json!({"topic": topic(), "purpose": "  投稿前把論點再檢查一次 ", "experts": [
            {"name": "微氣候", "field": "都市微氣候"}, {"name": " 植物 ", "field": "植物生理"}, {"name": "設計", "field": "都市設計"}]})
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn creating_a_meeting_stores_it_and_starts_its_reading() {
        let kit = Kit::with(Fakes::new(), Models::scripted(&[]));
        write_roles(&kit);
        let (status, body) = call(&kit.app(), "POST", "/api/meetings", Some(create_body())).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let (m, job) = (&body["meeting"], body["job"].as_str().unwrap());
        let id = m["id"].as_str().unwrap();
        assert!(text::valid_id(id) && id.starts_with('m'), "{id}");
        assert_eq!(m["topic"], topic());
        assert_eq!(m["purpose"], "投稿前把論點再檢查一次");
        assert!(m["created"].as_str().unwrap().ends_with('Z'));
        assert_eq!(m["prep"], job);
        let seats: Vec<(&str, &str, &str)> = m["seats"].as_array().unwrap().iter().map(|x| (x["id"].as_str().unwrap(), x["role"]["name"].as_str().unwrap(), x["field"].as_str().unwrap())).collect();
        assert_eq!(
            seats,
            [("scribe", "書記", ""), ("search", "搜尋", ""), ("expert-1", "微氣候", "都市微氣候"), ("expert-2", "植物", "植物生理"), ("expert-3", "設計", "都市設計"), ("user", "使用者", ""), ("echo", "echo", "")]
        );
        assert_eq!(m["seats"][2]["role"]["traits"], "從自己的領域看，先講最重要的一點。", "an expert seat is made from the expert role");

        // the store has the same meeting
        let stored = kit.fakes.store.meeting(id).unwrap();
        assert_eq!(serde_json::to_value(&stored).unwrap(), *m);
        // the job is there with the meeting's id, titled with the paper's title
        let j = kit.shared.jobs.get(job).expect("the job exists");
        let meta = j.meta();
        assert_eq!((meta.params, meta.title.as_str(), meta.direct), (json!({"meeting": id}), "行道樹對街道氣溫的影響", true));
        assert_eq!(kit.shared.jobs.list().len(), 1);
        // and the page can ask how it goes
        let (status, view) = call(&kit.app(), "GET", &format!("/api/jobs/{job}"), None).await;
        assert_eq!(status, StatusCode::OK, "{view}");

        // a second meeting is another meeting with another job
        let (_, again) = call(&kit.app(), "POST", "/api/meetings", Some(create_body())).await;
        assert_ne!(again["meeting"]["id"], m["id"]);
        assert_ne!(again["job"], body["job"]);
        assert_eq!(kit.fakes.store.meetings().unwrap().len(), 2);
    }

    #[tokio::test]
    async fn a_meeting_needs_a_topic_and_two_to_four_experts() {
        let kit = Kit::with(Fakes::new(), Models::scripted(&[]));
        write_roles(&kit);
        let app = kit.app();
        let e = |n: &str| json!({"name": n, "field": "領域"});
        let with = |experts: Vec<Value>| json!({"topic": topic(), "purpose": "p", "experts": experts});
        let bad = [
            ("no paper", json!({"topic": {"app": "pc", "doc": "", "title": "x"}, "purpose": "p", "experts": [e("甲"), e("乙")]})),
            ("blank paper", json!({"topic": {"app": "pc", "doc": "  ", "title": "x"}, "purpose": "p", "experts": [e("甲"), e("乙")]})),
            ("no topic", json!({"purpose": "p", "experts": [e("甲"), e("乙")]})),
            ("no experts", with(vec![])),
            ("one expert", with(vec![e("甲")])),
            ("five experts", with(vec![e("一"), e("二"), e("三"), e("四"), e("五")])),
            ("empty name", with(vec![e("甲"), e("")])),
            ("blank name", with(vec![e("甲"), e("  ")])),
            ("name of five characters", with(vec![e("甲"), e("五個字的名")])),
            ("not json", json!("hello")),
        ];
        for (what, body) in bad {
            let (status, reply) = call(&app, "POST", "/api/meetings", Some(body)).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{what}: {reply}");
            assert!(reply["error"].is_string(), "{what}");
        }
        assert!(kit.fakes.store.meetings().unwrap().is_empty(), "nothing was stored");
        assert!(kit.shared.jobs.list().is_empty(), "no job was made");

        // two and four are fine; a name of four characters too
        for experts in [vec![e("甲"), e("四個中文")], vec![e("一"), e("二"), e("三"), e("四")]] {
            let (status, reply) = call(&app, "POST", "/api/meetings", Some(with(experts))).await;
            assert_eq!(status, StatusCode::OK, "{reply}");
        }
        assert_eq!(kit.fakes.store.meetings().unwrap().len(), 2);

        // without an expert role the experts cannot sit: said, and nothing is made
        let bare = Kit::with(Fakes::new(), Models::scripted(&[]));
        let (status, reply) = call(&bare.app(), "POST", "/api/meetings", Some(create_body())).await;
        assert_eq!(status, StatusCode::CONFLICT, "{reply}");
        assert!(reply["error"].as_str().unwrap().contains("專家角色"));
        assert!(bare.fakes.store.meetings().unwrap().is_empty() && bare.shared.jobs.list().is_empty());
    }

    // ── the cloud model of each role ──

    /// The expert role file says this about the cloud (instead of nothing).
    fn expert_role_with(kit: &Kit, cloud: &str) {
        std::fs::write(kit.shared.data.join("roles/expert/role.toml"), format!("name = \"專家\"\nkind = \"expert\"\ntraits = \"從自己的領域看，先講最重要的一點。\"\n\n[cloud]\n{cloud}")).unwrap();
    }

    /// `(seat id, model, effort)` of every seat of a created meeting.
    fn clouds_of(meeting: &Value) -> Vec<(String, String, String)> {
        meeting["seats"].as_array().unwrap().iter().map(|x| (x["id"].as_str().unwrap().to_string(), x["role"]["cloud"]["model"].as_str().unwrap().to_string(), x["role"]["cloud"]["effort"].as_str().unwrap().to_string())).collect()
    }

    fn cloud_of(meeting: &Value, seat: &str) -> (String, String) {
        let (_, model, effort) = clouds_of(meeting).into_iter().find(|(id, _, _)| id == seat).unwrap_or_else(|| panic!("no seat {seat}"));
        (model, effort)
    }

    fn pair(model: &str, effort: &str) -> (String, String) {
        (model.to_string(), effort.to_string())
    }

    fn nothing_was_made(kit: &Kit) {
        assert!(kit.fakes.store.meetings().unwrap().is_empty(), "nothing was stored");
        assert!(kit.shared.jobs.list().is_empty(), "no job was made");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn each_expert_s_model_is_the_one_chosen() {
        let kit = Kit::with(Fakes::new(), Models::scripted(&[]));
        write_roles(&kit);
        // what the expert role file says is what an expert without a choice gets
        expert_role_with(&kit, "model = \"haiku\"\neffort = \"medium\"\n");
        let body = json!({"topic": topic(), "purpose": "p", "experts": [
            {"name": "熱傳", "field": "熱傳", "cloud": {"model": "opus", "effort": "high"}},
            {"name": "植物", "field": "植物生理", "cloud": {"model": " claude-sonnet-4.5 ", "effort": "low"}},
            {"name": "設計", "field": "都市設計"},
            {"name": "統計", "field": "空間統計", "cloud": {"model": "opus"}}]});
        let (status, reply) = call(&kit.app(), "POST", "/api/meetings", Some(body)).await;
        assert_eq!(status, StatusCode::OK, "{reply}");
        let m = &reply["meeting"];
        assert_eq!(cloud_of(m, "expert-1"), pair("opus", "high"));
        assert_eq!(cloud_of(m, "expert-2"), pair("claude-sonnet-4.5", "low"), "the model name is stored trimmed");
        assert_eq!(cloud_of(m, "expert-3"), pair("haiku", "medium"), "no choice: the expert role's own");
        assert_eq!(cloud_of(m, "expert-4"), pair("opus", "high"), "a model without an effort: the default effort");
        // the seats that were not asked about keep what their role files say (nothing: the default)
        for seat in ["scribe", "search", "user", "echo"] {
            assert_eq!(cloud_of(m, seat), pair("sonnet", "high"), "{seat}");
        }
        // the stored meeting is the same
        let id = m["id"].as_str().unwrap();
        assert_eq!(serde_json::to_value(kit.fakes.store.meeting(id).unwrap()).unwrap(), *m);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn the_scribe_and_the_search_person_get_theirs() {
        let kit = Kit::with(Fakes::new(), Models::scripted(&[]));
        write_roles(&kit);
        let body = json!({"topic": topic(), "purpose": "p",
            "experts": [{"name": "熱傳", "field": "熱傳"}, {"name": "植物", "field": "植物生理", "cloud": {"model": "haiku", "effort": "low"}}],
            "clouds": {"scribe": {"model": "haiku", "effort": "low"}, "search": {"model": "opus", "effort": "high"}, "echo": {"effort": "medium"}, "expert-1": {"model": "opus", "effort": "medium"}, "expert-2": {"model": "opus", "effort": "high"}}});
        let (status, reply) = call(&kit.app(), "POST", "/api/meetings", Some(body)).await;
        assert_eq!(status, StatusCode::OK, "{reply}");
        let m = &reply["meeting"];
        assert_eq!(cloud_of(m, "scribe"), pair("haiku", "low"));
        assert_eq!(cloud_of(m, "search"), pair("opus", "high"));
        assert_eq!(cloud_of(m, "echo"), pair("sonnet", "medium"), "a missing model is the default");
        assert_eq!(cloud_of(m, "user"), pair("sonnet", "high"), "a seat not named keeps the default");
        assert_eq!(cloud_of(m, "expert-1"), pair("opus", "medium"), "a seat id is accepted for an expert too");
        assert_eq!(cloud_of(m, "expert-2"), pair("opus", "high"), "and it wins over the expert's own cloud when both are there");
        let stored = kit.fakes.store.meeting(m["id"].as_str().unwrap()).unwrap();
        let of = |id: &str| stored.seats.iter().find(|x| x.id == id).unwrap().role.cloud.clone();
        assert_eq!(of("scribe"), Cloud { model: "haiku".into(), effort: "low".into() });
        assert_eq!(of("search"), Cloud { model: "opus".into(), effort: "high".into() });
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn no_choice_means_sonnet_high() {
        let kit = Kit::with(Fakes::new(), Models::scripted(&[]));
        write_roles(&kit);
        let (status, reply) = call(&kit.app(), "POST", "/api/meetings", Some(create_body())).await;
        assert_eq!(status, StatusCode::OK, "{reply}");
        let all = clouds_of(&reply["meeting"]);
        assert_eq!(all.len(), 7);
        assert!(all.iter().all(|(_, model, effort)| model == "sonnet" && effort == "high"), "{all:?}");
        // an empty `clouds`, an empty `cloud`, a null one: the same
        let body = json!({"topic": topic(), "purpose": "p", "clouds": {}, "experts": [{"name": "甲", "field": "一", "cloud": {}}, {"name": "乙", "field": "二", "cloud": null}]});
        let (status, reply) = call(&kit.app(), "POST", "/api/meetings", Some(body)).await;
        assert_eq!(status, StatusCode::OK, "{reply}");
        assert!(clouds_of(&reply["meeting"]).iter().all(|(_, model, effort)| model == "sonnet" && effort == "high"));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_choice_for_a_seat_that_is_not_there_is_refused() {
        let kit = Kit::with(Fakes::new(), Models::scripted(&[]));
        write_roles(&kit);
        let two = |clouds: Value| json!({"topic": topic(), "purpose": "p", "experts": [{"name": "甲", "field": "一"}, {"name": "乙", "field": "二"}], "clouds": clouds});
        let opus = json!({"model": "opus", "effort": "high"});
        for (what, seat) in [("a third expert", "expert-3"), ("no such seat", "boss"), ("the role kind, not the seat", "expert"), ("a seat id with a space", "scribe "), ("an empty id", "")] {
            let (status, reply) = call(&kit.app(), "POST", "/api/meetings", Some(two(json!({"scribe": opus, seat: opus})))).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{what}: {reply}");
            let line = reply["error"].as_str().unwrap();
            assert!(line.contains(&format!("「{seat}」")), "{what}: the line names the seat: {line}");
            assert!(line.contains("expert-2") && line.contains("scribe"), "{what}: and says which seats there are: {line}");
        }
        nothing_was_made(&kit);
        // a seat of the meeting is fine
        let (status, reply) = call(&kit.app(), "POST", "/api/meetings", Some(two(json!({"expert-2": opus})))).await;
        assert_eq!(status, StatusCode::OK, "{reply}");
        // clouds that is not an object at all
        let (status, _) = call(&kit.app(), "POST", "/api/meetings", Some(two(json!(["scribe"])))).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn a_model_name_that_cannot_be_one_is_refused() {
        let kit = Kit::with(Fakes::new(), Models::scripted(&[]));
        write_roles(&kit);
        let with_expert = |cloud: Value| json!({"topic": topic(), "purpose": "p", "experts": [{"name": "熱傳", "field": "熱傳", "cloud": cloud}, {"name": "乙", "field": "二"}]});
        let with_seat = |seat: &str, cloud: Value| json!({"topic": topic(), "purpose": "p", "experts": [{"name": "甲", "field": "一"}, {"name": "乙", "field": "二"}], "clouds": {seat: cloud}});
        let bad = [
            ("an expert's effort", "熱傳", with_expert(json!({"model": "opus", "effort": "extreme"}))),
            ("an expert's effort in capitals", "熱傳", with_expert(json!({"effort": "High"}))),
            ("an expert's model with a space", "熱傳", with_expert(json!({"model": "my model"}))),
            ("an expert's model with a colon", "熱傳", with_expert(json!({"model": "claude:opus"}))),
            ("an expert's empty model", "熱傳", with_expert(json!({"model": "  "}))),
            ("the scribe's model", "書記", with_seat("scribe", json!({"model": "a/b", "effort": "low"}))),
            ("the search person's effort", "搜尋", with_seat("search", json!({"effort": ""}))),
            ("echo's model", "echo", with_seat("echo", json!({"model": ""}))),
            ("an expert by seat id", "乙", with_seat("expert-2", json!({"effort": "max"}))),
        ];
        for (what, who, body) in bad {
            let (status, reply) = call(&kit.app(), "POST", "/api/meetings", Some(body)).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{what}: {reply}");
            let line = reply["error"].as_str().unwrap();
            assert!(line.starts_with(&format!("{who} 的雲端模型寫錯了")), "{what}: {line}");
            assert!(line.contains("haiku、sonnet、opus") && line.contains("low、medium、high"), "{what}: the line says what is allowed: {line}");
        }
        nothing_was_made(&kit);
        // a value of the wrong type is a bad body, not a stored meeting either
        for cloud in [json!("opus"), json!({"model": 3}), json!({"effort": ["high"]})] {
            let (status, reply) = call(&kit.app(), "POST", "/api/meetings", Some(with_expert(cloud.clone()))).await;
            assert_eq!(status, StatusCode::BAD_REQUEST, "{cloud}: {reply}");
        }
        nothing_was_made(&kit);
        // names that are fine: aliases, ids with dots and dashes
        for model in ["haiku", "sonnet", "opus", "claude-opus-4.5", "model_1"] {
            let (status, reply) = call(&kit.app(), "POST", "/api/meetings", Some(with_expert(json!({"model": model, "effort": "medium"})))).await;
            assert_eq!(status, StatusCode::OK, "{model}: {reply}");
        }
    }

    #[tokio::test]
    async fn the_suggested_experts_carry_their_default_model() {
        let three = reply(&[("微氣候", "都市微氣候"), ("植物", "植物生理"), ("設計", "都市設計")]);
        // no roles folder: the default
        let kit = kit_suggesting(&[&three]);
        let (status, body) = call(&kit.app(), "POST", "/api/suggest", Some(suggest_body())).await;
        assert_eq!(status, StatusCode::OK, "{body}");
        let experts = body["experts"].as_array().unwrap();
        assert_eq!(experts.len(), 3);
        assert!(experts.iter().all(|e| e["cloud"] == json!({"model": "sonnet", "effort": "high"})), "{body}");

        // the expert role says nothing about it: the default
        write_roles(&kit);
        let (_, body) = call(&kit.app(), "POST", "/api/suggest", Some(suggest_body())).await;
        assert!(body["experts"].as_array().unwrap().iter().all(|e| e["cloud"] == json!({"model": "sonnet", "effort": "high"})), "{body}");

        // the expert role says its own: that is what the menu starts from, and what a seat gets without a choice
        expert_role_with(&kit, "model = \"opus\"\neffort = \"low\"\n");
        let (_, body) = call(&kit.app(), "POST", "/api/suggest", Some(suggest_body())).await;
        assert!(body["experts"].as_array().unwrap().iter().all(|e| e["cloud"] == json!({"model": "opus", "effort": "low"})), "{body}");
        assert_eq!(body["experts"][0]["name"], "微氣候", "the rest of an expert is as it was");
        let (_, roles) = call(&kit.app(), "GET", "/api/roles", None).await;
        let expert = roles["roles"].as_array().unwrap().iter().find(|r| r["id"] == "expert").unwrap();
        assert_eq!(expert["cloud"], json!({"model": "opus", "effort": "low"}), "GET /api/roles has it whole");
    }

    /// A store that says no to a new meeting and does everything else as the memory store does.
    struct NoNewMeeting(Arc<lc_core::fake::MemStore>);

    impl Store for NoNewMeeting {
        fn put_brief(&self, id: &str, seat: &str, b: lc_core::Brief) -> lc_core::Result<lc_core::Brief> {
            self.0.put_brief(id, seat, b)
        }
        fn briefs(&self, id: &str, seat: &str) -> lc_core::Result<Vec<lc_core::Brief>> {
            self.0.briefs(id, seat)
        }
        fn view(&self, id: &str) -> lc_core::Result<Option<lc_core::View>> {
            self.0.view(id)
        }
        fn put_view(&self, id: &str, v: &lc_core::View) -> lc_core::Result<()> {
            self.0.put_view(id, v)
        }
        fn create(&self, _: &Meeting) -> lc_core::Result<()> {
            Err(Error::Conflict("存不進去".into()))
        }
        fn meetings(&self) -> lc_core::Result<Vec<Meeting>> {
            self.0.meetings()
        }
        fn meeting(&self, id: &str) -> lc_core::Result<Meeting> {
            self.0.meeting(id)
        }
        fn append_utterance(&self, id: &str, u: Utterance) -> lc_core::Result<Utterance> {
            self.0.append_utterance(id, u)
        }
        fn log(&self, id: &str) -> lc_core::Result<Vec<Utterance>> {
            self.0.log(id)
        }
        fn append_part(&self, id: &str, seat: &str, part: BufferPart) -> lc_core::Result<BufferPart> {
            self.0.append_part(id, seat, part)
        }
        fn buffer(&self, id: &str, seat: &str) -> lc_core::Result<Vec<BufferPart>> {
            self.0.buffer(id, seat)
        }
        fn replace_buffer(&self, id: &str, seat: &str, parts: &[BufferPart]) -> lc_core::Result<()> {
            self.0.replace_buffer(id, seat, parts)
        }
        fn put_query(&self, id: &str, q: &Query) -> lc_core::Result<()> {
            self.0.put_query(id, q)
        }
        fn queries(&self, id: &str) -> lc_core::Result<Vec<Query>> {
            self.0.queries(id)
        }
        fn minutes(&self, id: &str) -> lc_core::Result<Minutes> {
            self.0.minutes(id)
        }
        fn put_minutes(&self, id: &str, m: &Minutes) -> lc_core::Result<()> {
            self.0.put_minutes(id, m)
        }
        fn parked(&self, id: &str) -> lc_core::Result<Vec<Parked>> {
            self.0.parked(id)
        }
        fn put_parked(&self, id: &str, p: &[Parked]) -> lc_core::Result<()> {
            self.0.put_parked(id, p)
        }
        fn proposals(&self, id: &str) -> lc_core::Result<Vec<Proposal>> {
            self.0.proposals(id)
        }
        fn put_proposal(&self, id: &str, p: &Proposal) -> lc_core::Result<()> {
            self.0.put_proposal(id, p)
        }
        fn warnings(&self, id: &str) -> Vec<String> {
            self.0.warnings(id)
        }
    }

    #[tokio::test]
    async fn a_store_that_refuses_leaves_no_job_behind() {
        let fakes = Fakes::new();
        let store = fakes.store.clone();
        let kit = Kit::build(fakes, Models::scripted(&[]), move |mut d| {
            d.cx.store = Arc::new(NoNewMeeting(store));
            d
        });
        write_roles(&kit);
        let (status, body) = call(&kit.app(), "POST", "/api/meetings", Some(create_body())).await;
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
        assert_eq!(body["error"], "存不進去");
        assert!(kit.shared.jobs.list().is_empty(), "the job was taken away");
        let leftovers = std::fs::read_dir(kit.shared.cache.join("jobs")).map(|d| d.count()).unwrap_or(0);
        assert_eq!(leftovers, 0, "and its folder");
    }

    #[test]
    fn cleaning_keeps_the_first_of_a_field_and_cuts_names() {
        let v = json!({"experts": [{"name": "一二三四五", "field": "甲"}, {"name": "x", "field": "乙"}, {"name": "y", "field": "丙"}, {"name": "z", "field": "丁"}, {"name": "w", "field": "戊"}]});
        let out = clean_experts(&v);
        assert_eq!(out.len(), 4);
        assert_eq!(out[0]["name"], "一二三四");
        assert!(clean_experts(&json!({})).is_empty() && clean_experts(&json!({"experts": [1, null, "x"]})).is_empty());
    }
}
