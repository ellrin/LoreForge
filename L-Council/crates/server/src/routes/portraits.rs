//! Private reusable portraits. No portrait bytes, names or paths enter the meeting
//! schema, preparation context, event stream or provider requests.
use crate::{
    Shared,
    api::{ApiError, Body, Res},
};
use axum::{
    Json,
    extract::{Path, State},
    http::header,
    response::{IntoResponse, Response},
};
use base64::{Engine, engine::general_purpose::STANDARD};
use image::{ImageDecoder, ImageFormat, ImageReader, Limits};
use rand::seq::SliceRandom;
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{fs, io::Cursor, path::PathBuf};

#[derive(Deserialize)]
pub struct Upload {
    pub data_url: String,
}

fn pool(s: &Shared) -> PathBuf {
    s.data.join("portraits")
}
fn valid(id: &str) -> bool {
    id.len() == 64
        && id
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
fn path(s: &Shared, id: &str) -> Res<PathBuf> {
    if !valid(id) {
        return Err(ApiError::bad("頭像編號無效"));
    }
    Ok(pool(s).join(format!("{id}.png")))
}
fn ids(s: &Shared) -> Res<Vec<String>> {
    let dir = pool(s);
    if !dir.exists() {
        return Ok(Vec::new());
    }
    let mut names = Vec::new();
    for entry in fs::read_dir(dir).map_err(|_| ApiError::internal("無法讀取頭像庫"))? {
        let Ok(e) = entry else { continue };
        if !e.file_type().is_ok_and(|t| t.is_file()) {
            continue;
        }
        let name = e.file_name();
        if let Some(key) = name
            .to_str()
            .and_then(|n| n.strip_suffix(".png"))
            .filter(|k| valid(k))
        {
            names.push(key.into());
        }
    }
    names.sort();
    Ok(names)
}

fn canonical(input: &str) -> Res<Vec<u8>> {
    const MAX: usize = 5 * 1024 * 1024;
    let bad = || ApiError::bad("請選擇可讀取的 PNG、JPEG 或 WebP 圖片（最大 5 MB、每邊 4096 px）");
    let (meta, data) = input.split_once(',').ok_or_else(bad)?;
    let fmt = match meta {
        "data:image/png;base64" => ImageFormat::Png,
        "data:image/jpg;base64" | "data:image/jpeg;base64" => ImageFormat::Jpeg,
        "data:image/webp;base64" => ImageFormat::WebP,
        _ => return Err(bad()),
    };
    if data.len() > MAX.div_ceil(3) * 4 {
        return Err(bad());
    }
    let bytes = STANDARD.decode(data).map_err(|_| bad())?;
    if bytes.len() > MAX || image::guess_format(&bytes).ok() != Some(fmt) {
        return Err(bad());
    }
    let mut rd = ImageReader::with_format(Cursor::new(bytes), fmt);
    let mut limits = Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    limits.max_alloc = Some(96 * 1024 * 1024);
    rd.limits(limits);
    let mut decoder = rd.into_decoder().map_err(|_| bad())?;
    let rotation = decoder.orientation().ok();
    let mut image = image::DynamicImage::from_decoder(decoder).map_err(|_| bad())?;
    if let Some(o) = rotation {
        image.apply_orientation(o);
    }
    if image.width().max(image.height()) > 512 {
        image = image.thumbnail(512, 512);
    }
    let mut out = Cursor::new(Vec::new());
    image
        .to_rgba8()
        .write_to(&mut out, ImageFormat::Png)
        .map_err(|_| bad())?;
    Ok(out.into_inner())
}

pub async fn decode(input: Upload) -> Res<Vec<u8>> {
    tokio::task::spawn_blocking(move || canonical(&input.data_url))
        .await
        .map_err(|_| ApiError::internal("無法轉換頭像"))?
}
pub async fn list(State(s): State<Shared>) -> Res<Json<Value>> {
    Ok(Json(json!({"ids":ids(&s)?})))
}
pub async fn add(State(s): State<Shared>, Body(input): Body<Upload>) -> Res<Json<Value>> {
    let bytes = decode(input).await?;
    let id = hex::encode(Sha256::digest(&bytes));
    lore_jobs::write_atomic(&path(&s, &id)?, &bytes)
        .map_err(|_| ApiError::internal("無法儲存頭像"))?;
    Ok(Json(json!({"id":id})))
}
pub async fn get(State(s): State<Shared>, Path(id): Path<String>) -> Res<Response> {
    let file = path(&s, &id)?;
    if !file.symlink_metadata().is_ok_and(|m| m.is_file()) {
        return Err(ApiError::not_found("找不到頭像"));
    }
    let bytes = tokio::fs::read(file)
        .await
        .map_err(|_| ApiError::not_found("找不到頭像"))?;
    Ok((
        [
            (header::CONTENT_TYPE, "image/png"),
            (header::CACHE_CONTROL, "private, no-store"),
        ],
        bytes,
    )
        .into_response())
}
pub async fn remove(State(s): State<Shared>, Path(id): Path<String>) -> Res<Json<Value>> {
    tokio::fs::remove_file(path(&s, &id)?)
        .await
        .map_err(|_| ApiError::not_found("找不到頭像"))?;
    Ok(Json(json!({"ok":true})))
}

/// Run once, after the meeting and final seat IDs exist. Old meetings keep
/// their individual copies when the user changes or removes a library item.
pub(super) fn assign(s: &Shared, meeting: &lc_core::Meeting) -> std::io::Result<()> {
    let mut choices = ids(s).map_err(|_| std::io::Error::other("無法讀取頭像庫"))?;
    if choices.is_empty() {
        return Ok(());
    }
    let mut seats: Vec<_> = meeting
        .seats
        .iter()
        .filter(|seat| seat.role.kind == lc_core::RoleKind::Expert)
        .collect();
    choices.shuffle(&mut rand::rng());
    seats.shuffle(&mut rand::rng());
    let mut photos = choices.into_iter();
    for seat in seats {
        let dir = s
            .data
            .join("meetings")
            .join(&meeting.id)
            .join("seats")
            .join(&seat.id);
        if ["png", "webp", "jpg", "jpeg"]
            .iter()
            .any(|ext| dir.join(format!("avatar.{ext}")).exists())
        {
            continue;
        }
        let Some(id) = photos.next() else { break };
        let bytes = fs::read(pool(s).join(format!("{id}.png")))?;
        lore_jobs::write_atomic(&dir.join("avatar.png"), &bytes)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testkit::{Kit, call, call_raw};
    use axum::http::StatusCode;
    use lc_core::sample;

    fn png(value: u8) -> Value {
        let mut bytes = Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(3, 3, image::Rgba([value, 130, 90, 255]))
            .write_to(&mut bytes, ImageFormat::Png)
            .unwrap();
        json!({"data_url":format!("data:image/png;base64,{}",STANDARD.encode(bytes.into_inner()))})
    }

    #[tokio::test]
    async fn library_persists_and_seats_keep_distinct_copies() {
        let kit = Kit::new();
        let app = kit.app();
        let m = sample::meeting();
        let mut expected = Vec::new();
        for i in [1, 2, 3, 3] {
            let (status, response) = call(&app, "POST", "/api/portraits", Some(png(i))).await;
            assert_eq!(status, StatusCode::OK);
            let uri = format!("/api/portraits/{}", response["id"].as_str().unwrap());
            let (status, png) = call_raw(&app, "GET", &uri, None).await;
            assert_eq!(status, StatusCode::OK);
            expected.push(png);
        }
        let (_, v) = call(&kit.app(), "GET", "/api/portraits", None).await;
        let stored = v["ids"].as_array().unwrap();
        assert_eq!(stored.len(), 3);
        assign(&kit.shared, &m).unwrap();
        let seats = kit.shared.data.join("meetings").join(&m.id).join("seats");
        let copies = || {
            m.seats
                .iter()
                .filter_map(|s| {
                    let avatar = seats.join(&s.id).join("avatar.png");
                    if s.role.kind != lc_core::RoleKind::Expert {
                        assert!(!avatar.exists());
                    }
                    fs::read(avatar).ok()
                })
                .collect::<Vec<_>>()
        };
        let first = copies();
        assert_eq!(first.len(), 3);
        for key in stored {
            let uri = format!("/api/portraits/{}", key.as_str().unwrap());
            assert_eq!(call(&app, "DELETE", &uri, None).await.0, StatusCode::OK);
            assert_eq!(call(&app, "GET", &uri, None).await.0, StatusCode::NOT_FOUND);
        }
        assert_eq!(first, copies());
        expected.truncate(3);
        expected.sort();
        let mut got = copies();
        got.sort();
        assert_eq!(got, expected);
        assert_eq!(
            call(&app, "DELETE", "/api/portraits/invalid", None).await.0,
            StatusCode::BAD_REQUEST
        );
    }

    #[tokio::test]
    async fn sparse_library_never_overwrites_a_manual_choice_and_bad_input_is_atomic() {
        let kit = Kit::new();
        let app = kit.app();
        let m = sample::meeting();
        let uri = format!("/api/meetings/{}/seats/expert-1/picture", m.id);
        assert_eq!(
            call(&app, "POST", &uri, Some(png(4))).await.0,
            StatusCode::OK
        );
        let before = call_raw(&app, "GET", &uri, None).await.1;
        assert_eq!(
            call(
                &app,
                "POST",
                &uri.replace("expert-1", "expert-9"),
                Some(png(5))
            )
            .await
            .0,
            StatusCode::NOT_FOUND
        );
        for bad in [
            "data:image/png;base64,YWJj",
            "data:image/svg+xml;base64,eA==",
            "data:image/png;base64,",
        ] {
            assert_eq!(
                call(&app, "POST", &uri, Some(json!({"data_url":bad})))
                    .await
                    .0,
                StatusCode::BAD_REQUEST
            );
        }
        call(&app, "POST", "/api/portraits", Some(png(1))).await;
        assign(&kit.shared, &m).unwrap();
        assert_eq!(call_raw(&app, "GET", &uri, None).await.1, before);
        let dir = kit.shared.data.join("meetings").join(&m.id).join("seats");
        assert_eq!(
            m.seats
                .iter()
                .filter(|s| dir.join(&s.id).join("avatar.png").exists())
                .count(),
            2
        );
    }
}
