use std::net::SocketAddr;
use std::path::PathBuf;

use axum::extract::{Path as AxumPath, Query};
use axum::routing::get;
use axum::{Json, Router};
use crs_core::facilities::{default_campus_map, default_course_plan_steps};
use crs_server::{AppState, build_router_with_assets};
use serde::Deserialize;

#[derive(Deserialize)]
struct RoadQuery {
    course: Option<String>,
}

async fn get_campus_map() -> Json<crs_core::CampusMap> {
    Json(default_campus_map())
}

async fn get_campus_roads(Query(q): Query<RoadQuery>) -> Json<crs_core::RoadGraph> {
    let mut map = default_campus_map();
    if let Some(course_id) = q.course.as_deref() {
        let plan = default_course_plan_steps(course_id);
        let route_edges: Vec<String> = plan
            .building_route_ids
            .iter()
            .filter_map(|bid| map.buildings.iter().find(|b| b.id == *bid))
            .map(|b| b.road_edge_id.clone())
            .collect();
        map.road_graph.active_course_edge_ids = route_edges;
    }
    Json(map.road_graph)
}

async fn get_course_steps(AxumPath(id): AxumPath<String>) -> Json<crs_core::CoursePlanResponse> {
    Json(default_course_plan_steps(&id))
}

#[tokio::main]
async fn main() {
    let mut port: u16 = 7910;
    let mut mock_mode = false;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--mock" => mock_mode = true,
            "--port" => {
                if let Some(p) = args.next().and_then(|s| s.parse::<u16>().ok()) {
                    port = p;
                }
            }
            _ => {}
        }
    }

    let manifest_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let mut home = lore_home::Home::discover(&manifest_dir);
    // trying things out never touches the learner's own data
    if mock_mode && std::env::var_os("LOREFORGE_PRIVATE").is_none_or(|v| v.is_empty()) {
        home.private = Some(std::env::temp_dir().join("l-course-mock"));
    }
    let store_dir = home
        .seed_app("LoreCourse")
        .ok()
        .flatten()
        .or_else(|| home.app_dir("LoreCourse"))
        .unwrap_or_else(|| dirs::data_dir().unwrap_or_else(std::env::temp_dir).join("LoreCourse"));
    let member_id = home
        .prefs()
        .profile
        .id
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| "ellrin".into());

    let packs_dir = crs_server::packs_dir(&store_dir, PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../packs"));
    let log_dir = dirs::cache_dir()
        .unwrap_or_else(|| PathBuf::from("/tmp"))
        .join("LoreForge/course/logs");

    let data = store_dir.clone();
    let state = AppState::new(store_dir, packs_dir, log_dir, member_id, mock_mode).with_home(home);
    crs_server::start_background(&state);
    // the built page (`npm run build`), so one command shows the app; `npm run dev` for working on it
    let campus_routes = Router::new()
        .route("/api/campus/map", get(get_campus_map))
        .route("/api/campus/roads", get(get_campus_roads))
        .route("/api/courses/{id}/steps", get(get_course_steps));
    let campus_routes = lore_shell::guard::this_machine_only(campus_routes);
    let app = build_router_with_assets(
        state,
        Some(manifest_dir.join("../../web/dist")),
        Some(manifest_dir.join("../../docs/art/assets")),
    )
    .merge(campus_routes);
    let addr = SocketAddr::from(([127, 0, 0, 1], port));
    let listener = tokio::net::TcpListener::bind(addr).await.expect("bind 127.0.0.1");
    println!("L-Course server listening on http://{addr} (mock={mock_mode}), data in {}", data.display());
    if !mock_mode {
        lore_home::ports::register("crs", port);
    }
    axum::serve(listener, app).await.expect("serve axum");
}
