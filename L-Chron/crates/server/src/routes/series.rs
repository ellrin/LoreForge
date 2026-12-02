//! `/api/projects/{pid}/series*`: definitions, points, buckets.

use crate::api::*;
use crate::Shared;
use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use lore_chron::aggregate;
use lore_chron::types::*;
use chrono::{Duration, NaiveDate};
use serde::Deserialize;

/// Points and buckets without a range cover this many days back.
pub const DEFAULT_DAYS: i64 = 90;

pub async fn get_defs(State(s): State<Shared>, p: P) -> Res<Json<Vec<SeriesDef>>> {
    Ok(Json(s.store()?.series_defs(p.pid())?))
}

pub async fn put_defs(State(s): State<Shared>, p: P, Body(mut defs): Body<Vec<SeriesDef>>) -> Res<Json<Vec<SeriesDef>>> {
    for d in &mut defs {
        if d.id.is_empty() {
            d.id = lore_chron::ids::new(lore_chron::ids::SERIES);
        } else if !lore_chron::ids::valid(&d.id) {
            return Err(ApiError::bad(format!("編號不對：{}", d.id)));
        }
        if d.name.trim().is_empty() {
            return Err(ApiError::bad("數值要有名稱"));
        }
    }
    let pid = p.pid().to_string();
    let out = s
        .write(move |store| {
            store.project(&pid)?;
            store.put_series_defs(&pid, &defs)?;
            Ok(defs)
        })
        .await?;
    Ok(Json(out))
}

#[derive(Deserialize)]
pub struct RangeQ {
    from: Option<NaiveDate>,
    to: Option<NaiveDate>,
    period: Option<Period>,
}

fn range(q: &RangeQ) -> (NaiveDate, NaiveDate) {
    let to = q.to.unwrap_or_else(today);
    (q.from.unwrap_or(to - Duration::days(DEFAULT_DAYS)), to)
}

fn def_of(store: &lore_chron::store::Store, pid: &str, sid: &str) -> Res<SeriesDef> {
    store.series_defs(pid)?.into_iter().find(|d| d.id == sid).ok_or_else(|| ApiError::not_found(format!("找不到這個數值：{sid}")))
}

pub async fn points(State(s): State<Shared>, p: P, Q(q): Q<RangeQ>) -> Res<Json<Vec<Point>>> {
    let store = s.store()?;
    def_of(&store, p.pid(), p.get("sid"))?;
    let (from, to) = range(&q);
    Ok(Json(store.points(p.pid(), p.get("sid"), from, to)?))
}

pub async fn add_point(State(s): State<Shared>, p: P, Body(pt): Body<Point>) -> Res<StatusCode> {
    let (pid, sid) = (p.pid().to_string(), p.get("sid").to_string());
    let s2 = s.clone();
    s.write(move |store| {
        let def = store.series_defs(&pid)?.into_iter().find(|d| d.id == sid).ok_or_else(|| lore_chron::Error::NotFound(format!("這個數值：{sid}")))?;
        let ok = matches!((&def.kind, &pt.value), (SeriesKind::Set, lore_chron::types::Value::Names(_)) | (SeriesKind::Number | SeriesKind::Count, lore_chron::types::Value::Number(_)));
        if !ok {
            return Err(lore_chron::Error::Invalid("數值的種類和這個數值不合".into()));
        }
        store.add_point(&pid, &sid, &pt)?;
        super::entries::refresh_done(&s2, store, &pid);
        Ok(())
    })
    .await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn buckets(State(s): State<Shared>, p: P, Q(q): Q<RangeQ>) -> Res<Json<Vec<Bucket>>> {
    let store = s.store()?;
    let def = def_of(&store, p.pid(), p.get("sid"))?;
    let (from, to) = range(&q);
    let period = q.period.unwrap_or(def.period);
    // whole buckets: read from the start of the first one
    let pts = store.points(p.pid(), &def.id, aggregate::period_start(from, period), aggregate::period_end(to, period))?;
    Ok(Json(aggregate::buckets(&def, &pts, from, to, period)))
}
